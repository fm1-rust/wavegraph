//! Exercise the plate used by the FM-1 bass patches.

use wavegraph_303::reverb::{LengthMismatch, Reverb, StereoFrame};

#[test]
fn storage_and_block_bounds() {
    let mut storage = vec![0.0; Reverb::FRAMES];
    assert!(Reverb::new(48_000.0, &mut storage[..100]).is_none());
    assert!(Reverb::new(96_000.0, &mut storage).is_none());
    assert!(Reverb::new(f32::MAX, &mut storage).is_none());
    let mut plate = Reverb::new(48_000.0, &mut storage).expect("48 kHz fits");
    assert_eq!(
        plate.process_add(&[1.0, 0.0], &mut [StereoFrame::default()]),
        Err(LengthMismatch)
    );
}

#[test]
fn storage_estimate_fits_exactly_at_supported_rates_and_room_sizes() {
    for rate in [1.0, 5_514.75, 29_761.0, 48_000.0] {
        for size in [0.0, 0.38, 1.0] {
            let len = Reverb::storage_frames(rate, size).expect("supported layout");
            let mut storage = vec![0.0; len];
            assert!(Reverb::with_max_size(rate, &mut storage, size).is_some());
            storage.pop();
            assert!(Reverb::with_max_size(rate, &mut storage, size).is_none());
        }
    }
}

#[test]
fn a_size_limited_plate_matches_the_full_tank_across_ring_wraps() {
    let rate = 8823.6;
    let mut full_memory = vec![0.0; Reverb::FRAMES];
    let mut small_memory = vec![0.0; 7424];
    let mut full = Reverb::new(rate, &mut full_memory).expect("reference tank");
    let mut small = Reverb::with_max_size(rate, &mut small_memory, 0.38).expect("fixed plate");
    full.set_size(0.38);
    small.set_size(1.0); // Clamped to the actual allocation.
    let mut peak = 0.0_f32;
    for block in 0..1000 {
        let mut input = [0.0; 17];
        if block == 0 || block == 400 {
            input[0] = 0.75;
        }
        let mut a = [StereoFrame::default(); 17];
        let mut b = a;
        full.process_add(&input, &mut a)
            .expect("one reference block");
        small
            .process_add(&input, &mut b)
            .expect("one compact block");
        for (reference, compact) in a.iter().zip(b) {
            assert_eq!(reference.left.to_bits(), compact.left.to_bits());
            assert_eq!(reference.right.to_bits(), compact.right.to_bits());
            peak = peak.max(compact.left.abs()).max(compact.right.abs());
        }
    }
    assert!(peak > 0.01);
}
