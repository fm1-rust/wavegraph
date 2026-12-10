//! Tonal fixtures exercise PCM and scheduler boundaries independently of file tags.
use core::{convert::Infallible, f64::consts::TAU, num::NonZeroUsize};
use wavegraph_media::{
    Analyzer,
    cursor::{AnalysisCursor, DecoderBlocks, Frame, PcmStep},
    key::{Key, KeyDetector, Mode},
};

fn frequency(midi: u8, cents: f64) -> f64 {
    440. * 2f64.powf((f64::from(midi) - 69. + cents / 100.) / 12.)
}

// A four-chord cadence, including a bass below the chord and percussive kicks.
// The pitched part is in one channel, both, or opposite polarity in stereo.
#[allow(
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    reason = "Fixture notes are below MIDI 75. The mix of tones and decaying kick fits PCM16."
)]
fn cadence(rate: u32, root: u8, mode: Mode, cents: f64, stereo: [f64; 2]) -> Vec<Frame> {
    let chords = match mode {
        Mode::Major => [[0, 4, 7], [5, 9, 12], [7, 11, 14], [0, 4, 7]],
        Mode::Minor => [[0, 3, 7], [5, 8, 12], [7, 10, 14], [0, 3, 7]],
    };
    let mut pcm = Vec::new();
    for intervals in chords {
        let tones = intervals.map(|n| frequency(48 + root + n, cents));
        for sample in 0..rate {
            let t = f64::from(sample) / f64::from(rate);
            let chord = tones
                .iter()
                .map(|hz| 3700. * (TAU * t * hz).sin())
                .sum::<f64>();
            let bass = 3900. * (TAU * t * tones[0] * 0.5).sin();
            let beat = t % 0.5;
            let kick = 7000. * (-beat * 48.).exp() * (TAU * 53. * beat).sin();
            let [l, r] = stereo.map(|gain| ((gain * (chord + bass) + kick) as i16).to_le_bytes());
            pcm.push([l[0], l[1], r[0], r[1]]);
        }
    }
    pcm
}

fn detect(pcm: &[Frame], hz: u32) -> Option<Key> {
    let mut detector = KeyDetector::new(hz)?;
    for slice in pcm.chunks(127) {
        detector.process(slice.as_flattened());
    }
    detector.finish();
    detector.estimate()
}

#[test]
fn all_24_transposed_cadences_get_their_camelot_label() {
    // Walk the wheel clockwise. Each pair shares a key signature.
    let minors = [8, 3, 10, 5, 0, 7, 2, 9, 4, 11, 6, 1];
    for (i, minor) in minors.into_iter().enumerate() {
        for (root, mode, ring) in [
            (minor, Mode::Minor, 'A'),
            ((minor + 3) % 12, Mode::Major, 'B'),
        ] {
            let key =
                detect(&cadence(8000, root, mode, 0., [1., 1.]), 8000).expect("tonal cadence");
            assert_eq!((key.tonic(), key.mode()), (root, mode));
            assert_eq!(key.camelot(), format!("{}{ring}", i + 1));
        }
    }
    assert!(Key::new(12, Mode::Minor).is_none());
}

#[test]
fn tuning_stereo_polarity_and_pcm_rate_do_not_change_the_key() {
    for (rate, cents, stereo) in [
        (8_001, -30., [0., 1.]),
        (44_100, 26., [1., -1.]),
        (48_000, -20., [1., 0.]),
        (192_000, 0., [1., 1.]),
    ] {
        let key = detect(&cadence(rate, 1, Mode::Minor, cents, stereo), rate);
        assert_eq!(key, Key::new(1, Mode::Minor), "rate={rate}, cents={cents}");
    }
}

#[test]
fn incremental_decoder_can_yield_and_resume_after_a_drum_intro() {
    let hz = 8_000;
    let mut pcm = vec![[0; 4]; 36_000];
    for beat in pcm.chunks_mut(4000) {
        for f in beat.iter_mut().take(16) {
            *f = [0, 90, 0, 90];
        }
    }
    let mut intro = KeyDetector::new(hz).expect("PCM rate");
    intro.process(pcm.as_flattened());
    assert_eq!(intro.estimate(), None);
    pcm.extend(cadence(hz, 3, Mode::Major, -9., [1., -1.]));
    let reference = detect(&pcm, hz);
    assert_eq!(reference, Key::new(3, Mode::Major));
    let mut blocks = pcm.chunks(239);
    let mut buffer = [[0; 4]; 239];
    let mut pending = false;
    let mut cursor = AnalysisCursor::new(DecoderBlocks::new(&mut buffer, |out: &mut [Frame]| {
        pending = !pending;
        Ok::<_, Infallible>(if pending {
            PcmStep::Pending
        } else if let Some(b) = blocks.next() {
            out[..b.len()].copy_from_slice(b);
            PcmStep::Ready(b.len())
        } else {
            PcmStep::End
        })
    }));
    let mut key = KeyDetector::new(hz).expect("PCM rate");
    let mut partial = None;
    let budget = NonZeroUsize::new(73).expect("budget");
    while cursor.step(&mut key, budget).expect("infallible decoder") != PcmStep::End {
        partial = partial.or(key.estimate());
    }
    assert!(partial.is_some());
    assert_eq!(key.estimate(), reference);
    key.finish();
    assert_eq!(key.estimate(), reference);
}

#[test]
fn predominant_key_survives_a_short_modulating_outro() {
    let am = cadence(8_000, 9, Mode::Minor, 0., [1., 1.]);
    let outro = cadence(8_000, 4, Mode::Major, 0., [1., 1.]);
    let mut key = KeyDetector::new(8_000).expect("rate");
    for _ in 0..4 {
        key.process(am.as_flattened());
    }
    key.process(outro.as_flattened());
    key.finish();
    assert_eq!(key.estimate(), Key::new(9, Mode::Minor));
}

#[test]
#[allow(clippy::cast_possible_truncation, reason = "The test tones fit PCM16.")]
fn silence_noise_a_drone_and_an_open_fifth_do_not_establish_a_mode() {
    assert!(KeyDetector::new(7999).is_none());
    assert!(KeyDetector::new(192_001).is_none());
    for fixture in 0..5 {
        let mut key = KeyDetector::new(16_000).expect("rate");
        let mut rng = 1u32;
        for i in 0..96_000 {
            let t = f64::from(i) / 16_000.;
            rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let sample = match fixture {
                0 => 0,
                1 => i16::from_le_bytes(rng.to_le_bytes()[2..].try_into().expect("two bytes")),
                2 => (16000. * (TAU * 220. * t).sin()) as i16,
                3 => (8000. * ((TAU * 220. * t).sin() + (TAU * 329.63 * t).sin())) as i16,
                _ => {
                    // A four-on-the-floor kick sweeps through pitches.
                    // The offbeat hat is a short burst of broadband noise.
                    let beat = t % 0.5;
                    let hat = (t + 0.25) % 0.5;
                    let noise = f64::from(i16::from_le_bytes(
                        rng.to_le_bytes()[2..].try_into().expect("two bytes"),
                    ));
                    (19000.
                        * (-beat * 26.).exp()
                        * (TAU * (46. * beat + 2. * (1. - (-beat * 40.).exp()))).sin()
                        + 0.20 * noise * (-hat * 70.).exp()) as i16
                }
            };
            key.push_frame([sample, sample]);
        }
        key.finish();
        assert_eq!(key.estimate(), None, "fixture {fixture}");
    }
    let mut short = KeyDetector::default();
    short.process(&[0; 128]);
    short.finish();
    assert_eq!(short.estimate(), None);
}
#[test]
fn imported_keys_match_the_detector_camelot_wheel() {
    for mode in [Mode::Minor, Mode::Major] {
        for tonic in 0..12 {
            let key = Key::new(tonic, mode).expect("pitch class");
            assert_eq!(Key::from_label(key.camelot()), Some(key));
            assert_eq!(Key::from_label(key.traditional()), Some(key));
        }
    }
    for (tag, expected) in [
        (" A minor ", "8A"),
        ("aM", "11B"),
        ("12b", "12B"),
        ("1m", "8A"),
        ("6d", "1B"),
        ("D♭ minor", "12A"),
        ("C#min", "12A"),
        ("B♯", "8B"),
        ("Cb major", "1B"),
    ] {
        assert_eq!(
            Key::from_label(tag).map(Key::camelot),
            Some(expected),
            "{tag}"
        );
    }
    for tag in ["", "0A", "13B", "0", "Am7", "A dorian", "Off Key"] {
        assert_eq!(Key::from_label(tag), None);
    }
}
