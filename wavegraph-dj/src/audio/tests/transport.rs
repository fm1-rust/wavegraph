use super::*;

#[test]
fn main_cue_sets_auditions_latches_and_survives_rewind() {
    let state = Shared::default();
    let mut storage = Default::default();
    let mut g = Graph::new(&mut storage);
    let send = |g: &mut Graph<'_>, action| g.apply(Command::Deck(1, action), &state);
    send(&mut g, Transport::Load(fixture(&[[400, -400]; 2048]), None));
    send(&mut g, Transport::Seek(321));
    send(&mut g, Transport::Cue(true));
    send(&mut g, Transport::Cue(true)); // Duplicate Note On while setting.
    assert_eq!((g.decks[1].cue_point, g.decks[1].playing), (321, false));
    send(&mut g, Transport::Cue(false));
    send(&mut g, Transport::Cue(true));
    let first = render_block(&mut g, &state);
    assert!(g.decks[1].playing && first[0][0] > 0);
    send(&mut g, Transport::Cue(false));
    assert_eq!((g.decks[1].frame, g.decks[1].playing), (321, false));
    send(&mut g, Transport::Cue(true));
    send(&mut g, Transport::TogglePlayback);
    send(&mut g, Transport::Cue(false));
    render_block(&mut g, &state);
    assert!(g.decks[1].playing && g.decks[1].frame > 321);
    send(&mut g, Transport::Cue(true));
    send(&mut g, Transport::Cue(false));
    assert_eq!((g.decks[1].frame, g.decks[1].playing), (321, false));
    send(&mut g, Transport::Cue(true));
    send(&mut g, Transport::Rewind); // Cancel a held audition.
    send(&mut g, Transport::Cue(false));
    assert_eq!(
        (g.decks[1].frame, g.decks[1].playing, g.decks[1].cue_point),
        (0, false, 321)
    );
    send(&mut g, Transport::TogglePlayback);
    send(&mut g, Transport::Cue(true));
    assert_eq!((g.decks[1].frame, g.decks[1].playing), (321, false));
    g.apply(Command::InstantDouble(1), &state);
    assert_eq!(g.decks[0].cue_point, 321);
    send(&mut g, Transport::Load(fixture(&[[1, 1]; 24]), None));
    send(&mut g, Transport::Cue(false));
    assert_eq!(g.decks[1].cue_point, 0);
    assert_eq!(g.decks[0].cue_point, 321);
}

#[test]
fn platter_renders_signed_pcm_across_pages_and_respects_play_pause() {
    let state = Shared::default();
    let mut storage = Default::default();
    let mut g = Graph::new(&mut storage);
    let ramp: Vec<_> = (0..8192_i16).map(|i| [i, -i]).collect();
    let send = |g: &mut Graph<'_>, action| g.apply(Command::Deck(0, action), &state);
    send(&mut g, Transport::Load(fixture(&ramp), None));
    g.apply(Command::Fade(0), &state);
    send(&mut g, Transport::Seek(2208));
    send(&mut g, Transport::TogglePlayback);
    send(&mut g, Transport::Jog(Jog::Touch(true), false));
    assert_eq!(render_block(&mut g, &state), [[0; 2]; FRAMES]);
    send(&mut g, Transport::Jog(Jog::Top(-1), false));
    let reverse: Vec<_> = (0..3).flat_map(|_| render_block(&mut g, &state)).collect();
    assert_eq!(reverse[0], [2208 << 8, -2208 << 8]);
    assert!(
        reverse
            .windows(2)
            .all(|w| w[1][0] < w[0][0] && w[1][1] > w[0][1])
    );
    assert_eq!(g.decks[0].frame, 1888);
    assert_eq!(render_block(&mut g, &state), [[0; 2]; FRAMES]);
    send(&mut g, Transport::Jog(Jog::Touch(false), true));
    assert_eq!(render_block(&mut g, &state)[0], [1888 << 8, -1888 << 8]);
    send(&mut g, Transport::TogglePlayback);
    let paused = g.decks[0].frame;
    send(&mut g, Transport::Jog(Jog::Ring(1), false));
    assert!(
        render_block(&mut g, &state)
            .windows(2)
            .all(|w| w[1][0] > w[0][0])
    );
    send(&mut g, Transport::Cue(true)); // Catch the last tick before the ramp finishes.
    assert_eq!(g.decks[0].cue_point, paused.saturating_add(80));
    assert!(!g.decks[0].playing);
    send(&mut g, Transport::Jog(Jog::Top(i8::MIN), true));
    for _ in 0..3 {
        render_block(&mut g, &state);
    }
    assert_eq!(g.decks[0].frame, 0);
    send(&mut g, Transport::Jog(Jog::Top(i8::MAX), true));
    for _ in 0..3 {
        render_block(&mut g, &state);
    }
    assert_eq!((g.decks[0].frame, g.decks[0].playing), (ramp.len(), false));
}

#[test]
fn rim_bends_at_both_fader_limits_and_releases_on_the_audio_clock() {
    let state = Shared::default();
    let mut storage = Default::default();
    let mut g = Graph::new(&mut storage);
    for locked in [false, true] {
        for (midi, ticks, offset) in [(0, -8, -800), (127, 8, 800)] {
            let pitch = Pitch::from_midi(midi);
            assert_eq!(pitch.basis_points(), offset);
            assert_eq!(Pitch::from_midi(64), Pitch::default());
            g.apply(
                Command::Deck(0, Transport::Load(fixture(&[[100, -100]; 20_000]), None)),
                &state,
            );
            g.apply(Command::KeyLock(0, locked), &state);
            g.apply(Command::Pitch(0, pitch), &state);
            g.apply(Command::Deck(0, Transport::TogglePlayback), &state);
            g.apply(
                Command::Deck(0, Transport::Jog(Jog::Ring(ticks), false)),
                &state,
            );
            assert_eq!(g.decks[0].frame, 0);
            render_block(&mut g, &state);
            let base = pitch.source_frames(FRAMES);
            assert!(if ticks > 0 {
                g.decks[0].frame > base
            } else {
                g.decks[0].frame < base
            });
            for _ in 0..64 {
                render_block(&mut g, &state);
            }
            assert_eq!(g.fx[0].pitch, pitch);
            assert_eq!(g.decks[0].pitch, pitch);
            assert_eq!(g.decks[0].key_lock, locked);
            assert_eq!(g.decks[1].frame, 0);
        }
    }
}

#[test]
fn searching_a_progressive_clip_stays_on_published_pcm() {
    let state = Shared::default();
    let mut storage = Default::default();
    let mut g = Graph::new(&mut storage);
    let (mut writer, clip) = Clip::channel();
    writer
        .append(pack(&[[123, -123]; CHUNK_FRAMES]))
        .expect("first PCM page");
    let send = |g: &mut Graph<'_>, action| g.apply(Command::Deck(0, action), &state);
    send(&mut g, Transport::Load(clip, None));
    send(&mut g, Transport::Seek(usize::MAX));
    send(&mut g, Transport::Cue(true));
    send(&mut g, Transport::Cue(false));
    assert_eq!((state.position(0).cue, g.decks[0].frame), (Some(0), 0));
    send(&mut g, Transport::TogglePlayback);
    send(&mut g, Transport::Jog(Jog::Touch(true), false));
    send(&mut g, Transport::Jog(Jog::Top(63), true));
    for _ in 0..3 {
        render_block(&mut g, &state);
    }
    assert_eq!(g.decks[0].frame, CHUNK_FRAMES);
    writer
        .append(pack(&[[456, -456]; 64]))
        .expect("final PCM page");
    drop(writer);
    assert_eq!(render_block(&mut g, &state), [[0; 2]; FRAMES]);
    send(&mut g, Transport::Jog(Jog::Touch(false), false));
    assert!(render_block(&mut g, &state)[0][0] > 0);
    assert_eq!(g.decks[0].frame, CHUNK_FRAMES + 64);
    assert!(!g.decks[0].playing);
}
