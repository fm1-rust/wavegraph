//! Scalar math used by the oscillator, filter, envelopes, and plate.
//!
//! Frequencies are in Hz, oscillator phase is in turns, and filter time
//! constants are in seconds. The short approximations below keep those
//! calculations available on the instrument's `no_std` targets.

pub(crate) fn clamp(x: f32, lo: f32, hi: f32) -> f32 {
    if x < lo {
        lo
    } else if x > hi {
        hi
    } else {
        x
    }
}

/// Evaluate `2^x` over the pitch and gain range used by the voice.
pub(crate) fn fast_exp2(mut x: f32) -> f32 {
    x = clamp(x, -30.0, 30.0);

    // Floats around 1.5 * 2^23 are one integer apart. Adding the bias rounds
    // to the nearest octave and leaves that signed offset in the low bits.
    const BIAS: f32 = 12_582_912.0;
    let biased = x + BIAS;
    let integral = biased - BIAS;

    // Write x = n + f with integer n = floor(x) and 0 <= f < 1.
    // If rounding selected the upper integer, start f one octave lower.
    let below = x < integral;
    let f = if below {
        x - (integral - 1.0)
    } else {
        x - integral
    };

    // For the fractional octave use the first five Taylor terms of
    // exp(f * ln(2)). The remaining factor 2^n is exact in this range.
    let p = 1.0 + f * (core::f32::consts::LN_2 + f * (0.2402265 + f * (0.0555041 + f * 0.0096181)));

    // The shift discards the bias's upper bits. Step down if rounding went up.
    let exponent = biased
        .to_bits()
        .wrapping_add(127)
        .wrapping_sub(u32::from(below));
    p * f32::from_bits(exponent << 23)
}

// Odd numerator and even denominator of a rational approximation of tan(y).
// Keep the terms separate to form the trapezoidal coefficient directly.
fn tan_terms(y: f32) -> (f32, f32) {
    let z = y * y;
    let p = 135_135.0 + z * (-17_325.0 + z * (378.0 - z));
    let q = 135_135.0 + z * (-62_370.0 + z * (3_150.0 - 28.0 * z));
    (y * p, q)
}

// For a pole at f Hz and an internal update rate F Hz, the trapezoidal
// one-pole uses h = tan(x), where x = pi * f / F. Solving for the current
// output gives the coefficient G = h / (1 + h) used in DiodeLadder::stage.
// tan_terms approximates h as p/q, so G = p/(p + q). This saves a division
// and keeps G bounded over the ladder's working range, 0 <= x <= 0.45*pi.
pub(crate) fn ladder_coefficient(x: f32) -> f32 {
    let (p, q) = tan_terms(x);
    p / (p + q)
}

/// Odd soft clip with unit slope at zero. At x = 3 the rational curve
/// reaches one with zero slope, so extending it flat leaves a smooth join.
pub(crate) fn fast_tanh(x: f32) -> f32 {
    if x.abs() > 3.0 {
        return 1.0_f32.copysign(x);
    }

    let x2 = x * x;
    x * (27.0 + x2) / (27.0 + 9.0 * x2)
}

/// Equal temperament relative to A4 (MIDI 69, 440 Hz). A fractional note
/// lets glide follow the same pitch law between chromatic steps.
pub(crate) fn midi_to_hz(note: f32) -> f32 {
    440.0 * fast_exp2((note - 69.0) * (1.0 / 12.0))
}

/// Convert a continuous first-order time constant into the fraction of a
/// step covered in one sample. With `state += (target - state) * coef`, the
/// remaining error after n frames is its initial value times
/// `exp(-n / (seconds * sr))`. One time constant leaves about 37%.
pub(crate) fn tau_to_coef(seconds: f32, sr: f32) -> f32 {
    if seconds <= 0.0 {
        return 1.0;
    }

    1.0 - decay_exp(-1.0 / (seconds * sr))
}

// The upstream envelope subtracts this exponential from one in f32. Keep
// that rounding step: it determines the sample at which a release ends.
pub(crate) fn decay_exp(x: f32) -> f32 {
    if x >= -0.0625 {
        return micromath::F32Ext::exp(x);
    }

    // Short filter time constants need a more accurate result than one
    // micromath exponential over the full argument. exp(x) = exp(x/8)^8.
    let eighth = micromath::F32Ext::exp(x * 0.125);
    let quarter = eighth * eighth;
    let half = quarter * quarter;
    half * half
}

// CHOMPI's plate uses a low-frequency sine to modulate the delay tap.
// Wrap the phase to one turn and fold it into signed half-cycles.
pub(crate) fn fast_sin(mut phase: f32) -> f32 {
    phase -= micromath::F32Ext::floor(phase);
    let t = if phase < 0.5 {
        2.0 * phase
    } else {
        2.0 * phase - 2.0
    };

    // The parabola has its extrema at t = +/-0.5. A correction proportional
    // to y*|y| - y improves its shape while preserving those peaks and zeros.
    let y = 4.0 * t * (1.0 - t.abs());
    0.225 * (y * y.abs() - y) + y
}

#[cfg(test)]
mod tests {
    use super::tau_to_coef;
    use micromath::F32Ext;

    #[test]
    fn fast_exp2_preserves_octaves_and_fraction_around_rounding_boundaries() {
        for i in -960_i16..=960 {
            let boundary = f32::from(i) / 32.0;
            for x in [boundary.next_down(), boundary, boundary.next_up()] {
                let v = x.clamp(-30.0, 30.0);
                let octave = v.floor();
                let f = v - octave;
                let p = 1.0
                    + f * (core::f32::consts::LN_2
                        + f * (0.2402265 + f * (0.0555041 + f * 0.0096181)));
                assert_eq!(super::fast_exp2(x).to_bits(), (p * octave.exp2()).to_bits());
            }
        }
    }

    #[test]
    fn envelope_time_constants() {
        for rate in [44_100.0, 24_000_000.0 / 544.0, 48_000.0, 96_000.0] {
            for seconds in [0.0015, 0.002, 0.004, 0.012, 0.2 / 4.6, 1.34] {
                let actual = tau_to_coef(seconds, rate);
                let reference = 1.0 - (-1.0 / (seconds * rate)).exp();
                assert_eq!(
                    actual.to_bits(),
                    reference.to_bits(),
                    "{seconds}s at {rate} Hz"
                );
            }
        }
    }

    #[test]
    fn cutoff_in_octaves() {
        for i in 1..=32_000u16 {
            let x = f32::from(i);
            assert!((F32Ext::log2(x) - x.log2()).abs() < 2e-6);
        }
        assert_eq!(F32Ext::log2(f32::from_bits(1)), -149.0);
        assert_eq!(F32Ext::log2(0.0), f32::NEG_INFINITY);
    }

    #[test]
    fn ladder_prewarp_error() {
        // The ladder clamps each pole to at most 0.45 times its internal
        // sample rate. Include a near-zero input from the 96 kHz sweep.
        let upper = 0.45 * core::f32::consts::PI;
        let sweep = (1..=8192u16).map(|i| upper * f32::from(i) / 8192.0);
        for x in core::iter::once(f32::from_bits(0x392c_2fcb)).chain(sweep) {
            let exact = x.tan();
            let reference = exact / (1.0 + exact);
            let error = (super::ladder_coefficient(x) - reference).abs();
            assert!(error <= 2e-7 && error / reference <= 4e-7, "x = {x}");
        }
    }
}
