//! Read the same build-validated factory clips as the FM-1. Timed events
//! preserve the performance; the step grid is an editable view of its onsets.

use wavegraph::{ClipEvent, MidiMessage, PatternClip, Step, TrackBank, TrackId};

pub(crate) use wavegraph_patterns::SLOT_NAMES as NAMES;
use wavegraph_patterns::{Bank, Clip, SLOTS};

/// Factory track order, also used by the FM-1 bank transfer format.
pub(crate) const TRACKS: [TrackId; 4] = [
    TrackId::new(1).expect("one-based track"),
    TrackId::new(2).expect("one-based track"),
    TrackId::new(3).expect("one-based track"),
    TrackId::new(4).expect("one-based track"),
];

pub(crate) fn banks() -> Vec<TrackBank> {
    TRACKS
        .into_iter()
        .zip(Bank::ACID_RACK)
        .enumerate()
        .map(|(row, (track, bank))| {
            let clips = (0..SLOTS)
                .map(|slot| unpack(bank.clip(slot).expect("compiled factory slot"), row))
                .collect();
            TrackBank { track, clips }
        })
        .collect()
}

pub(crate) fn lane_pitch(track: usize, note: u8) -> u8 {
    match track {
        2 => {
            wavegraph_808::Voice::from_midi_note(note).map_or(note, wavegraph_808::Voice::midi_note)
        }
        3 => {
            wavegraph_909::Voice::from_midi_note(note).map_or(note, wavegraph_909::Voice::midi_note)
        }
        _ => note,
    }
}

#[allow(
    clippy::arithmetic_side_effects,
    reason = "A build-validated clip has up to 128 distinct pitches and four bars of 128 ticks."
)]
fn unpack(source: Clip<'_>, track: usize) -> PatternClip {
    let step_count = usize::from(source.bars) * 16;
    let mut clip = PatternClip {
        steps: vec![Step::new(); step_count],
        slide: vec![false; step_count],
        events: Vec::with_capacity(source.events.len()),
    };
    let mut slide_in = false;
    for event in source.events {
        let tick = event.tick();
        let message = event.message();
        match message {
            MidiMessage::On(note) => {
                let step = usize::from(tick / 8);
                // A flammed or repeated voice occupies one pad on the grid.
                // Every strike and release still enters the timed clip below.
                if track < 2
                    || !clip.steps[step]
                        .iter()
                        .any(|n| lane_pitch(track, n.number) == lane_pitch(track, note.number))
                {
                    clip.steps[step]
                        .push(note)
                        .expect("at most six drum voices per step");
                }
                if slide_in {
                    // The MIDI slide controller is sampled at the destination.
                    // The rack editor shows the slide on the source step.
                    clip.slide[step.checked_sub(1).unwrap_or(step_count - 1)] = true;
                }
            }
            MidiMessage::Control(102, value) => slide_in = value >= 64,
            MidiMessage::Off(_) | MidiMessage::Control(..) => {}
        }
        clip.events.push(ClipEvent { tick, message });
    }
    clip
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn factory_rack_keeps_all_four_phrases_and_their_bar_counts() {
        let banks = banks();
        for bank in &banks {
            let steps: Vec<_> = bank.clips.iter().map(|clip| clip.steps.len()).collect();
            assert_eq!(
                steps,
                [
                    64, 32, 16, 32, 16, 16, 32, 16, 16, 16, 16, 16, 16, 16, 16, 16
                ]
            );
        }
        let low = &banks[0].clips[0];
        let high = &banks[1].clips[0];
        assert_eq!(low.steps[0][0].number, 38);
        assert_eq!(low.steps[0][0].velocity, 116);
        assert!(high.steps[0].is_empty());
        assert_eq!(high.steps[2][0].number, 57);
        // At tick 56 the bass slides A to C. Its A-off is delayed one tick
        // past the C-on. The editor marks the outgoing A and keeps C plain.
        assert!(low.slide[6]);
        assert!(!low.slide[7]);
        assert_eq!((low.steps[6][0].number, low.steps[7][0].number), (45, 48));
        assert!(
            low.events
                .iter()
                .any(|event| { event.tick == 57 && event.message == MidiMessage::Off(45) })
        );
        assert!(
            high.events
                .iter()
                .any(|event| matches!(event.message, MidiMessage::Control(20, 127)))
        );
        let bell = wavegraph_808::Voice::Cowbell.midi_note();
        assert!(banks[2].clips[0].events.iter().any(|event| {
            event.tick == 63 * 8 && matches!(event.message, MidiMessage::On(n) if n.number == bell)
        }));
        let hats = &banks[3].clips[4].steps[0];
        assert_eq!((hats[0].number, hats[1].number), (36, 42));
        assert!(banks[2].clips[4].steps[0].is_empty());
    }
}
