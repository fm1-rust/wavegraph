//! Exercise the deck reader at the real render quantum, including its source clock.

use super::*;

// A4 in the left channel and a 120 BPM pulse train in the right. Measuring
// each independently catches a changed readout with an unchanged audio rate.
#[test]
#[allow(
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    reason = "Bounded four-second fixture. A 12,000-count sinusoid fits in PCM16."
)]
fn tempo_moves_the_beats_and_key_lock_preserves_the_note() {
    use core::f64::consts::TAU;
    const RATE: u32 = 44_100;
    let samples: Vec<_> = (0..4 * RATE)
        .map(|i| {
            let tone = (12_000. * (f64::from(i) * TAU * 440. / f64::from(RATE)).sin()) as i16;
            let beat = if i % (RATE / 2) < 220 { 20_000 } else { 0 };
            [tone, beat]
        })
        .collect();
    for offset in [-800, 800] {
        for locked in [false, true] {
            let pitch = Pitch::new(offset);
            let mut deck = Deck {
                pcm: fixture(&samples),
                pitch,
                key_lock: locked,
                playing: true,
                ..Deck::default()
            };
            let extent = deck.pcm.extent();
            let length = pitch.crossing(samples.len(), 0);
            let mut scratch = [0; StereoStretcher::INPUT_FRAMES * FRAME_BYTES];
            let mut audio = Vec::with_capacity(length);
            while audio.len() < length {
                let mut left = [I24::default(); FRAMES];
                let mut right = left;
                let count = deck.render_pcm(
                    pitch,
                    extent,
                    &mut scratch,
                    &mut ProcessContext {
                        frames: FRAMES,
                        inputs: &[],
                        outputs: &mut [&mut left, &mut right],
                        events: &[],
                        emit: &mut Err,
                    },
                );
                assert_ne!(count, 0);
                audio.extend((0..count).map(|i| [left[i].inner(), right[i].inner()]));
                assert_eq!(deck.frame, pitch.source_frames(audio.len()));
            }
            assert_eq!(audio.len(), length);
            let middle = &audio[RATE as usize..2 * RATE as usize + 1];
            let hz = middle
                .windows(2)
                .filter(|w| w[0][0] <= 0 && w[1][0] > 0)
                .count();
            let expected = if locked {
                440
            } else {
                pitch.source_frames(440)
            };
            assert!(
                hz.abs_diff(expected) <= 2,
                "offset={offset} locked={locked} hz={hz}"
            );
            let mut attacks = Vec::new();
            for (i, sample) in audio.iter().enumerate() {
                if sample[1] > (10_000 << 8) && attacks.last().is_none_or(|&at| i - at > 2_000) {
                    attacks.push(i);
                }
            }
            assert_eq!(
                attacks.len(),
                8,
                "offset={offset} locked={locked}: {attacks:?}"
            );
            for (beat, at) in attacks.into_iter().enumerate() {
                let due = pitch.output_frames(beat * RATE as usize / 2);
                assert!(at.abs_diff(due) < 768, "beat {beat} at {at}, due {due}");
            }
        }
    }
}

// Resume from a streaming frontier identically to a fully decoded reference.
// Copy a playing grain mid-overlap, then discard its history on a new cue.
#[test]
#[allow(
    clippy::arithmetic_side_effects,
    reason = "The test clip contains three short PCM pages."
)]
fn streaming_double_resumes_in_phase_and_seek_discards_the_old_grain() {
    let samples: Vec<_> = (0..CHUNK_FRAMES * 3 + 9)
        .map(|n| {
            let v = i16::try_from((n % 161) * 128).expect("PCM16");
            [v, -v]
        })
        .collect();
    let state = Shared::default();
    let mut storage = Default::default();
    let mut graph = Graph::new(&mut storage);
    let (mut writer, streaming) = Clip::channel();
    writer
        .append(pack(&samples[..CHUNK_FRAMES]))
        .expect("first page");
    let pitch = Pitch::new(-537);
    for (id, clip) in [streaming, fixture(&samples)].into_iter().enumerate() {
        graph.apply(Command::Deck(id, Transport::Load(clip, None)), &state);
        graph.apply(Command::Pitch(id, pitch), &state);
        graph.apply(Command::KeyLock(id, true), &state);
        graph.apply(Command::Deck(id, Transport::TogglePlayback), &state);
    }
    while graph.decks[0].frame < pitch.source_frames(768) {
        render_block(&mut graph, &state);
    }
    graph.apply(Command::Deck(1, Transport::TogglePlayback), &state);
    let saved = (graph.decks[0].frame, graph.decks[0].fraction);
    assert_eq!(render_block(&mut graph, &state), [[0; 2]; FRAMES]);
    assert_eq!((graph.decks[0].frame, graph.decks[0].fraction), saved);
    assert!(graph.decks[0].playing);
    for page in samples[CHUNK_FRAMES..].chunks(CHUNK_FRAMES) {
        writer.append(pack(page)).expect("publish remainder");
    }
    drop(writer);
    graph.apply(Command::Deck(1, Transport::TogglePlayback), &state);
    render_block(&mut graph, &state);
    assert_eq!(
        graph.decks[0].stretcher.continuation(),
        graph.decks[1].stretcher.continuation()
    );
    graph.apply(Command::Deck(1, Transport::Seek(37)), &state);
    graph.apply(Command::KeyLock(1, false), &state);
    graph.apply(Command::InstantDouble(0), &state);
    assert!(graph.decks[1].key_lock);
    render_block(&mut graph, &state);
    assert_eq!(graph.decks[0].frame, graph.decks[1].frame);
    assert_eq!(
        graph.decks[0].stretcher.continuation(),
        graph.decks[1].stretcher.continuation()
    );

    let cue = CHUNK_FRAMES * 2 + 17;
    graph.apply(Command::Deck(0, Transport::Seek(cue)), &state);
    graph.apply(Command::Fade(0), &state);
    assert_eq!(
        render_block(&mut graph, &state)[0],
        samples[cue].map(|v| i32::from(v) << 8)
    );
    let position = (graph.decks[0].frame, graph.decks[0].fraction);
    let next = graph.decks[0].stretcher.continuation()[0];
    graph.apply(Command::Deck(0, Transport::TogglePlayback), &state);
    assert_eq!(render_block(&mut graph, &state), [[0; 2]; FRAMES]);
    assert_eq!((graph.decks[0].frame, graph.decks[0].fraction), position);
    graph.apply(Command::Deck(0, Transport::TogglePlayback), &state);
    assert_eq!(
        render_block(&mut graph, &state)[0],
        next.map(|v| i32::from(v) << 8)
    );
    graph.apply(Command::Deck(0, Transport::Seek(0)), &state);
    assert!(graph.decks[0].stretcher.continuation().is_empty());
}
