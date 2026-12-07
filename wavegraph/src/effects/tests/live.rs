use super::*;

#[test]
fn live_sends_are_independent_post_fader_taps_on_all_four_tracks() {
    let signal = I24::new_unchecked(1 << 18);
    let zero = I24::default();
    for track in 0..4u8 {
        let mut storage = EffectStorage::None;
        let mut fx = Effect::new(&node("mixer4", &[]), 44100, 122, &mut storage).expect("mixer");
        let mut inputs = [[zero; 6]; 4];
        inputs[usize::from(track)].fill(signal);
        let [mut dry, mut reverb, mut delay] = [[zero; 6]; 3];
        fx.process(&mut ProcessContext {
            frames: 6,
            inputs: &inputs.each_ref().map(|v| v.as_slice()),
            outputs: &mut [&mut dry, &mut reverb, &mut delay],
            events: &[
                event(
                    0,
                    Message::Effect(Edit::Send {
                        track: (track + 1) % 4,
                        delay: false,
                        level: 128,
                    }),
                ),
                event(
                    1,
                    Message::Effect(Edit::Send {
                        track,
                        delay: false,
                        level: 128,
                    }),
                ),
                event(
                    2,
                    Message::Effect(Edit::Send {
                        track,
                        delay: true,
                        level: 64,
                    }),
                ),
                event(3, Message::Effect(Edit::ChannelOn(track, false))),
                event(4, Message::Midi(MidiMessage::Control(16 + track, 32))),
                event(5, Message::Effect(Edit::ChannelOn(track, true))),
            ],
            emit: &mut Err,
        });
        let half = I24::new_unchecked(signal.inner() / 2);
        assert_eq!(dry, [signal, signal, signal, zero, zero, half]);
        assert_eq!(reverb, [zero, signal, signal, zero, zero, half]);
        assert_eq!(
            delay.map(I24::inner),
            [0, 0, half.inner(), 0, 0, half.inner() / 2]
        );
    }
}

#[test]
fn output_fader_scales_the_compressed_dry_mix_and_both_stereo_returns() {
    let mut storage = EffectStorage::new("master");
    let EffectStorage::Master(meter) = &storage else {
        unreachable!()
    };
    let meter = Rc::clone(meter);
    let mut fx = Effect::new(
        &node(
            "master",
            &[
                ("dynamics", "off"),
                ("reverb-pan", "-64"),
                ("delay-pan", "64"),
            ],
        ),
        44100,
        122,
        &mut storage,
    )
    .expect("master");
    let dry = [I24::new_unchecked(1 << 20); 640];
    let verb = [I24::new_unchecked(1 << 19); 640];
    let delay = [I24::new_unchecked(1 << 18); 640];
    let [mut left, mut right] = [[I24::default(); 640]; 2];
    let run =
        |fx: &mut Effect<'_>, left: &mut [I24], right: &mut [I24], events: &[Event<Message>]| {
            fx.process(&mut ProcessContext {
                frames: 640,
                inputs: &[&dry, &verb, &delay],
                outputs: &mut [left, right],
                events,
                emit: &mut Err,
            });
        };
    run(
        &mut fx,
        &mut left,
        &mut right,
        &[
            event(100, Message::Effect(Edit::Output(0))),
            event(300, Message::Effect(Edit::Output(64))),
        ],
    );
    for (out, full) in [
        (&left, dry[0].inner() + verb[0].inner()),
        (&right, dry[0].inner() + delay[0].inner()),
    ] {
        assert_eq!(out[99].inner(), full);
        assert!(out[100].inner() > 0 && out[100].inner() < full);
        assert!(out[228..300].iter().all(|s| s.inner() == 0));
        assert_eq!(out[639].inner(), full / 2);
    }
    let dynamics = Dynamics {
        threshold_db: -36,
        ratio_x2: 16,
        ..Dynamics::GLUE
    };
    run(
        &mut fx,
        &mut left,
        &mut right,
        &[
            event(0, Message::Effect(Edit::Output(0))),
            event(0, Message::Effect(Edit::Dynamics(dynamics, true))),
        ],
    );
    assert!(meter.get() > 0.1 && left[639].inner() == 0);
    run(
        &mut fx,
        &mut left,
        &mut right,
        &[event(0, Message::Effect(Edit::Dynamics(dynamics, false)))],
    );
    assert_eq!(meter.get(), 0.);
}

#[test]
fn each_live_insert_can_duck_from_any_wired_key_or_its_own_program() {
    use crate::rack::{Insert, Key, Slot};
    let signal = I24::new_unchecked(1 << 20);
    let zero = I24::default();
    let sources = [Key::Program, Key::External, Key::Key2, Key::Key3, Key::Key4];
    for slot in [Slot::First, Slot::Second] {
        for (i, key) in sources.into_iter().enumerate() {
            let mut storage = EffectStorage::None;
            let mut fx = Effect::new(&node("strip4", &[]), 8000, 122, &mut storage).expect("strip");
            let mut inputs = [[zero; 1024]; 5];
            inputs[0].fill(signal);
            inputs[i].fill(signal);
            let mut out = [zero; 1024];
            let insert = |key, enabled| {
                Message::Effect(Edit::Insert(
                    slot,
                    Insert::Compressor {
                        key,
                        enabled,
                        depth: 100,
                        split_hz: 180,
                    },
                ))
            };
            fx.process(&mut ProcessContext {
                frames: 1024,
                inputs: &inputs.each_ref().map(|v| v.as_slice()),
                outputs: &mut [&mut out],
                events: &[
                    event(256, insert(key, true)),
                    event(768, insert(key, false)),
                ],
                emit: &mut Err,
            });
            assert_eq!(out[255], signal);
            assert!(out[767].inner() < signal.inner(), "{slot:?} {key:?}");
            assert_eq!(out[1023], signal);
            let silent_key = if key == Key::External {
                Key::Key2
            } else {
                Key::External
            };
            // A silent detector leaves the compressor's 176/128 makeup gain.
            let mut fresh_storage = EffectStorage::None;
            let mut fresh =
                Effect::new(&node("strip4", &[]), 8000, 122, &mut fresh_storage).expect("strip");
            fresh.process(&mut ProcessContext {
                frames: 1024,
                inputs: &inputs.each_ref().map(|v| v.as_slice()),
                outputs: &mut [&mut out],
                events: &[event(0, insert(silent_key, true))],
                emit: &mut Err,
            });
            assert_eq!(out[1023].inner(), signal.inner() * 176 / 128);
        }
    }
}

#[test]
fn free_and_clocked_delay_edits_keep_tempo_and_use_the_full_live_range() {
    for (starting, ending, expected) in [
        (
            ("time-ms", "100"),
            DelayTime::Beats(BeatDivision::ONE.turn(4)),
            8000,
        ),
        (("beats", "1/16"), DelayTime::Milliseconds(1379), 1379),
    ] {
        let mut storage = EffectStorage::new("delay");
        let mut fx = Effect::new(
            &node("delay", &[starting, ("wet", "128"), ("feedback", "0")]),
            1000,
            120,
            &mut storage,
        )
        .expect("delay");
        let mut input = vec![I24::default(); expected + 201];
        input[200] = I24::new_unchecked(1 << 20);
        let mut out = vec![I24::default(); input.len()];
        fx.process(&mut ProcessContext {
            frames: input.len(),
            inputs: &[&input],
            outputs: &mut [&mut out],
            events: &[
                event(0, Message::Tempo(60)),
                event(20, Message::Effect(Edit::Time(ending))),
                event(100, Message::Tempo(30)),
            ],
            emit: &mut Err,
        });
        assert_eq!(
            out.iter().position(|s| s.inner() != 0),
            Some(200 + expected)
        );
    }
}

#[test]
fn swapping_each_insert_matches_binding_it_and_parameter_edits_keep_its_history() {
    use crate::rack::{Insert, Slot};
    let input: [I24; 512] =
        core::array::from_fn(|i| I24::new_unchecked(if i % 13 < 6 { 2 << 20 } else { -(1 << 19) }));
    for name in [
        "none",
        "saturator",
        "compressor",
        "phaser",
        "flanger",
        "chorus",
        "eq",
    ] {
        let mut initial_storage = EffectStorage::None;
        let mut live_storage = EffectStorage::None;
        let mut initial = Effect::new(
            &node("strip", &[("slot2", name)]),
            44100,
            122,
            &mut initial_storage,
        )
        .expect("factory insert");
        let mut live = Effect::new(
            &node("strip", &[("slot2", "phaser")]),
            44100,
            122,
            &mut live_storage,
        )
        .expect("live insert");
        let change = Message::Effect(Edit::Insert(
            Slot::Second,
            Insert::named(name).expect("catalog insert"),
        ));
        let render = |fx: &mut Effect<'_>, events: &[Event<Message>]| {
            let mut out = [I24::default(); 512];
            fx.process(&mut ProcessContext {
                frames: out.len(),
                inputs: &[&input, &input],
                outputs: &mut [&mut out],
                events,
                emit: &mut Err,
            });
            out
        };
        assert_eq!(
            render(&mut initial, &[]),
            render(&mut live, &[event(0, change), event(173, change)]),
            "{name}"
        );
    }
}
