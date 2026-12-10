//! Streaming tempo regressions across decoder, page, and scheduler boundaries.

use core::{convert::Infallible, f64::consts::TAU, num::NonZeroUsize};
use wavegraph_media::{
    Analyzer,
    cursor::{AnalysisCursor, DecoderBlocks, Frame, PcmStep},
    tempo::{TempoDetector, TempoEstimate},
};

fn budget(n: usize) -> NonZeroUsize {
    NonZeroUsize::new(n).expect("nonzero test budget")
}

// A kick, offbeat hat, and sustained bass. The kick is out of phase
// between channels, as can happen in a stereo mix.
#[allow(
    clippy::cast_possible_truncation,
    reason = "The fixture mixes bounded PCM16 amplitudes."
)]
fn groove(hz: u32, bpm: f64, seconds: u32) -> Vec<Frame> {
    (0..hz.checked_mul(seconds).expect("short test fixture"))
        .map(|n| {
            let t = f64::from(n) / f64::from(hz);
            let beat = t * bpm / 60.0;
            let hit = beat.fract() * 60.0 / bpm;
            let offbeat = (beat + 0.5).fract() * 60.0 / bpm;
            let kick = 19_000.0 * (-hit * 37.0).exp() * (TAU * 73.0 * hit).sin();
            let hat = 5200.0 * (-offbeat * 100.0).exp() * (TAU * 3410.0 * offbeat).sin();
            let bass = 4500.0 * (TAU * 98.0 * t).sin();
            let [a, b] = ((kick + hat + bass) as i16).to_le_bytes();
            let [c, d] = ((-kick + hat - bass) as i16).to_le_bytes();
            [a, b, c, d]
        })
        .collect()
}

fn detect(pcm: &[Frame], rate: u32) -> Option<TempoEstimate> {
    let mut detector = TempoDetector::new(rate)?;
    detector.process(pcm.as_flattened());
    detector.finish();
    detector.estimate()
}

#[test]
fn slow_house_and_fast_pulses_survive_subdivisions_and_stereo_cancellation() {
    for (hz, tenths) in [
        (22_050, 750),
        (48_000, 875),
        (44_100, 1220),
        (32_000, 1285),
        (48_000, 1740),
    ] {
        let pcm = groove(hz, f64::from(tenths) / 10.0, 16);
        let estimate = detect(&pcm, hz).expect("regular groove").tenths();
        assert!(
            estimate.abs_diff(tenths) <= 5,
            "{hz} Hz: expected {tenths}, got {estimate}"
        );
    }
}

#[test]
fn insufficient_or_unpulsed_audio_has_no_tempo() {
    assert!(TempoDetector::new(0).is_none());
    assert!(TempoDetector::new(192_001).is_none());
    assert_eq!(detect(&groove(8_000, 128.0, 3), 8_000), None);
    let mut d = TempoDetector::default();
    let mut noise = 0u32;
    for _ in 0..441_000 {
        d.push_frame([0; 2]);
    }
    d.finish();
    assert_eq!(d.estimate(), None);
    let mut d = TempoDetector::default();
    for _ in 0..441_000 {
        noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let [_, _, a, b] = noise.to_le_bytes();
        d.push_frame([i16::from_le_bytes([a, b]); 2]);
    }
    d.finish();
    assert_eq!(d.estimate(), None);
}

#[test]
fn interrupted_decoder_yields_the_same_estimate_before_and_after_eof() {
    let hz = 12_505;
    let pcm = groove(hz, 127.5, 12);
    let mut packets = pcm.chunks(273);
    let mut scratch = [[0; 4]; 273];
    let mut wait = true;
    let source = DecoderBlocks::new(&mut scratch, |out: &mut [Frame]| -> Result<_, Infallible> {
        wait = !wait;
        if wait {
            return Ok(PcmStep::Pending);
        }
        let Some(packet) = packets.next() else {
            return Ok(PcmStep::End);
        };
        out[..packet.len()].copy_from_slice(packet);
        Ok(PcmStep::Ready(packet.len()))
    });
    let mut cursor = AnalysisCursor::new(source);
    let mut detector = TempoDetector::new(hz).expect("sample rate");
    let mut consumed = 0;
    let mut direct = TempoDetector::new(hz).expect("sample rate");
    let mut saw_estimate = false;
    for limit in [1, 128, 53, 192].into_iter().cycle() {
        match cursor
            .step(&mut detector, budget(limit))
            .expect("infallible")
        {
            PcmStep::Ready(n) => {
                assert!((1..=limit).contains(&n));
                direct.process(pcm[consumed..consumed + n].as_flattened());
                consumed += n;
                assert_eq!(detector.estimate(), direct.estimate());
                saw_estimate |= detector.estimate().is_some();
            }
            PcmStep::Pending => continue,
            PcmStep::End => break,
        }
    }
    assert!(saw_estimate);
    assert_eq!(consumed, pcm.len());
    direct.finish();
    assert_eq!(detector.estimate(), direct.estimate());
    assert_eq!(cursor.step(&mut detector, budget(1)), Ok(PcmStep::End));

    #[cfg(feature = "alloc")]
    {
        let mut memory = AnalysisCursor::new(pcm);
        let mut ram_detector = TempoDetector::new(hz).expect("sample rate");
        while memory.step(&mut ram_detector, budget(2048)) != Ok(PcmStep::End) {}
        assert_eq!(ram_detector.estimate(), detector.estimate());
    }
}

#[test]
fn decoder_cursor_preserves_frames_across_yields_errors_and_short_tail() {
    #[derive(Default)]
    struct Capture {
        bytes: Vec<u8>,
        ends: usize,
    }
    impl Analyzer for Capture {
        fn process(&mut self, pcm: &[u8]) {
            self.bytes.extend_from_slice(pcm);
        }
        fn finish(&mut self) {
            self.ends += 1;
        }
    }
    let mut buffer = [[0; 4]; 3];
    let mut calls = 0;
    let source = DecoderBlocks::new(&mut buffer, |out: &mut [Frame]| {
        calls += 1;
        match calls {
            1 => {
                out.copy_from_slice(&[[1; 4], [2; 4], [3; 4]]);
                Ok(PcmStep::Ready(3))
            }
            2 => Ok(PcmStep::Pending),
            3 => Err("temporarily unavailable"),
            4 => {
                out[0] = [4; 4];
                Ok(PcmStep::Ready(1))
            }
            _ => Ok(PcmStep::End),
        }
    });
    let mut cursor = AnalysisCursor::new(source);
    let mut pass = Capture::default();
    for expected in [
        Ok(PcmStep::Ready(2)),
        Ok(PcmStep::Ready(1)),
        Ok(PcmStep::Pending),
        Err("temporarily unavailable"),
        Ok(PcmStep::Ready(1)),
        Ok(PcmStep::End),
        Ok(PcmStep::End),
    ] {
        assert_eq!(cursor.step(&mut pass, budget(2)), expected);
    }
    assert_eq!(pass.bytes, [[1; 4], [2; 4], [3; 4], [4; 4]].as_flattened());
    assert_eq!(pass.ends, 1);
    assert_eq!(calls, 5);
}

#[test]
fn first_transient_finds_the_attack_in_stereo_across_analysis_chunks() {
    for rate in [8_000, 44_100, 192_000] {
        let mut detector = TempoDetector::new(rate).expect("valid rate");
        let anchor = 2301;
        for i in 0..anchor {
            // Low-level noise followed by a quiet precursor to the loud attack.
            let level = if i >= anchor - 5 { 950 } else { 115 };
            detector.push_frame(if i % 2 == 0 {
                [level, -level]
            } else {
                [-level, level]
            });
        }
        assert_eq!(detector.first_transient_frame(), None);
        // The first attack is hard-panned. Its strongest samples arrive later
        // and have opposite channel polarities.
        detector.push_frame([0, 18_000]);
        let stereo = [0x20, 0x4e, 0xe0, 0xb1];
        for block in [stereo; 1600].chunks(7) {
            detector.process(block.as_flattened());
        }
        assert_eq!(detector.first_transient_frame(), Some(anchor));
        for _ in 0..1000 {
            detector.push_frame([i16::MIN, i16::MAX]);
        }
        detector.finish();
        assert_eq!(detector.first_transient_frame(), Some(anchor));
    }
}

#[test]
fn first_transient_can_start_at_zero_or_in_the_last_frame() {
    let mut detector = TempoDetector::new(44_100).expect("valid rate");
    for _ in 0..17 {
        detector.push_frame([i16::MIN, i16::MAX]);
    }
    // The last short block at EOF can end before the lookahead does.
    detector.finish();
    assert_eq!(detector.first_transient_frame(), Some(0));

    let mut detector = TempoDetector::new(44_100).expect("valid rate");
    for _ in 0..10_003 {
        detector.push_frame([0; 2]);
    }
    detector.push_frame([10_000, 0]);
    detector.finish();
    assert_eq!(detector.first_transient_frame(), Some(10_003));
}

#[test]
fn quiet_background_without_an_attack_has_no_grid_origin() {
    let mut detector = TempoDetector::new(44_100).expect("valid rate");
    for i in 0..10_003 {
        detector.push_frame(if i % 2 == 0 { [500, -450] } else { [-360, 600] });
    }
    detector.finish();
    assert_eq!(detector.first_transient_frame(), None);
    assert_eq!(detector.estimate(), None);
}

#[test]
fn first_transient_is_stable_across_clean_drum_levels() {
    for level in [328_i16, 585, 3_277, 20_000] {
        let mut d = TempoDetector::default();
        for _ in 0..2000 {
            d.push_frame([0, 0]);
        }
        for i in 0..500 {
            let sample = if i < 48 { level } else { 0 };
            d.push_frame([sample, -sample]);
        }
        assert_eq!(d.first_transient_frame(), Some(2000), "peak {level}");
    }
}

#[test]
fn a_quiet_hit_can_lead_over_modest_background_noise() {
    let mut d = TempoDetector::default();
    for i in 0..4096 {
        let noise = if i % 3 == 0 { 95 } else { -85 };
        d.push_frame([noise, -noise]);
    }
    for i in 0..500 {
        let sample = if i < 36 { -360 } else { -85 };
        d.push_frame([sample, 90]);
    }
    assert_eq!(d.first_transient_frame(), Some(4096));
}

#[test]
#[allow(
    clippy::cast_possible_truncation,
    reason = "The ramped sine fixture stays inside PCM16."
)]
fn a_gradual_fade_does_not_supply_a_first_attack() {
    for hz in [55., 220., 440.] {
        let mut d = TempoDetector::default();
        for i in 0..44_100 {
            let x = f64::from(i);
            let sample = (x * 0.4 * (x * hz * TAU / 44_100.).sin()) as i16;
            d.push_frame([sample, -sample]);
        }
        d.finish();
        assert_eq!(d.first_transient_frame(), None, "{hz} Hz fade");
    }
}
