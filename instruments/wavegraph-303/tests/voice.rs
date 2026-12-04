//! Exercise the TB-303 voice through its instrument controls.

use wavegraph_303::{Message, Tb303, VoiceParams};

fn note_on(note: u8, accent: bool, slide: bool) -> Message {
    Message::NoteOn {
        note,
        accent,
        slide,
    }
}

#[test]
fn accent_slide_and_release() {
    let mut bass = Tb303::new(48_000.0);
    // Last dry sample of each 48-frame block in the CHOMPI x0x reference.
    for (message, expected) in [
        (note_on(36, true, false), -0.038_369_18),
        (note_on(43, false, true), -0.019_210_592),
        (Message::NoteOff(43), -0.000_839_297_2),
    ] {
        bass.apply(message);
        let mut block = [f32::NAN; 48];
        bass.render(&mut block);
        assert!((block[47] - expected).abs() < 2e-6);
    }
}

#[test]
fn vca_attack_and_filter_drive_shape_the_onset() {
    fn onset(attack_s: f32, filter_drive_db: f32) -> [f32; 512] {
        let mut voice = Tb303::new(48_000.0);
        voice.apply(Message::AttackSeconds(attack_s));
        voice.apply(Message::FilterDriveDb(filter_drive_db));
        let mut samples = [0.0; 512];
        voice.apply(note_on(48, false, false));
        voice.render(&mut samples);
        samples
    }

    let stock = onset(0.0015, 0.0);
    let slow = onset(0.06, 0.0);
    let driven = onset(0.0015, 24.0);
    let energy = |samples: &[f32]| samples.iter().map(|x| x * x).sum::<f32>();
    assert!(energy(&slow) < energy(&stock) * 0.05);
    assert!(energy(&driven) > energy(&stock));
    // A change in output volume alone would leave zero residual after gain matching.
    let gain = stock.iter().zip(&driven).map(|(a, b)| a * b).sum::<f32>() / energy(&stock);
    let residual: f32 = stock
        .iter()
        .zip(&driven)
        .map(|(a, b)| (gain * a - b).powi(2))
        .sum();
    assert!(residual > energy(&driven) * 0.01);
}

#[test]
fn odd_splits_preserve_the_control_clock() {
    let mut contiguous = Tb303::new(48_000.0);
    let mut split = Tb303::new(48_000.0);
    let mut a = [0.25; 257];
    let mut b = a;
    contiguous.apply(note_on(43, true, false));
    split.apply(note_on(43, true, false));
    contiguous.render(&mut a);
    for block in b.chunks_mut(7) {
        split.render(block);
    }
    assert_eq!(a.map(f32::to_bits), b.map(f32::to_bits));
}

#[test]
fn closely_spaced_accents_retain_charge_across_gates() {
    use wavegraph_303::envelopes::Envelopes;
    let params = VoiceParams {
        resonance: 1.0,
        accent: 1.0,
        ..VoiceParams::default()
    };
    for samples_per_ms in [4_u16, 48] {
        let ms = usize::from(samples_per_ms);
        let mut env = Envelopes::new(f32::from(samples_per_ms) * 1000.0);
        let mut previous_peak = 0.0;
        for _ in 0..3 {
            env.note_on(true, false);
            let mut peak = 0.0_f32;
            for _ in 0..56 {
                peak = peak.max(env.advance(&params, ms).accent_octaves);
            }
            assert!(peak > previous_peak && peak < 3.0);
            previous_peak = peak;
            env.note_off();
            let tail = env.advance(&params, 40 * ms);
            assert!(tail.accent_octaves > 0.0 && tail.accent_octaves < peak);
        }
        // A long rest discharges the sweep. The following plain note adds no charge.
        env.note_off();
        let faded = env.advance(&params, 4_000 * ms);
        env.note_on(false, false);
        assert!(faded.accent_octaves < 0.001);
        assert!(env.advance(&params, 96 * ms).accent_octaves <= faded.accent_octaves);
    }
}
