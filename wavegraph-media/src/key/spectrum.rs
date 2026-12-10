//! A 512-point Hann-windowed spectrum at roughly 2.4 kHz. Packing left and
//! right into one complex transform gives both channel powers without a
//! stereo downmix. Opposite-polarity bass therefore survives analysis.

use super::Chroma;

const N: usize = 512;

// One quarter of the unit circle. Advance by 2π/512 at compile time;
// the analysis kernel needs neither runtime trigonometry nor a math library.
#[allow(
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    reason = "A bounded rotation generates unit-length twiddles in f64, then rounds each to f32."
)]
const SINE: [f32; N / 4 + 1] = {
    let mut table = [0.; N / 4 + 1];
    let (mut x, mut y) = (1., 0.);
    let mut i = 0;
    while i < table.len() {
        table[i] = y as f32;
        (x, y) = (
            x * 0.999_924_701_839_144_5 - y * 0.012_271_538_285_719_925,
            y * 0.999_924_701_839_144_5 + x * 0.012_271_538_285_719_925,
        );
        i += 1;
    }
    table
};

// Upper boundaries of third-semitone bins starting at MIDI C1, relative
// to A4 = 440 Hz. Six octaves cover the analyzed passband at every PCM rate.
#[allow(
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    reason = "Six octaves of positive finite frequencies, rounded once at compile time."
)]
const UPPER_HZ: [f32; 36 * 6] = {
    let mut table = [0.; 36 * 6];
    let mut edge = 32.703_195_662_574_83 * 1.009_673_533_228_511;
    let mut i = 0;
    while i < table.len() {
        table[i] = edge as f32;
        edge *= 1.019_440_643_702_145;
        i += 1;
    }
    table
};

#[allow(
    clippy::arithmetic_side_effects,
    reason = "Twiddle indices are reduced modulo N and reflected into the quarter wave."
)]
fn sine(phase: usize) -> f32 {
    let i = phase % (N / 4);
    match (phase / (N / 4)) % 4 {
        0 => SINE[i],
        1 => SINE[N / 4 - i],
        2 => -SINE[i],
        _ => -SINE[N / 4 - i],
    }
}

/// Two integrators and two combs form a triangular anti-alias filter with
/// DC gain `stride²`. Modular arithmetic is exact here: the comb output is
/// bounded by `80² * 32768` even when the integrators wrap many times.
#[derive(Debug)]
struct Decimator {
    sum: i32,
    integral: i32,
    previous: i32,
    difference: i32,
}

impl Decimator {
    const ZERO: Self = Self {
        sum: 0,
        integral: 0,
        previous: 0,
        difference: 0,
    };

    fn push(&mut self, value: i16) {
        self.sum = self.sum.wrapping_add(i32::from(value));
        self.integral = self.integral.wrapping_add(self.sum);
    }

    fn output(&mut self) -> i32 {
        let diff = self.integral.wrapping_sub(self.previous);
        let value = diff.wrapping_sub(self.difference);
        self.previous = self.integral;
        self.difference = diff;
        value
    }
}

#[derive(Debug)]
pub(super) struct Spectrum {
    data: [[f32; 2]; N],
    channels: [Decimator; 2],
    stride: u32,
    phase: u32,
    len: usize,
    bin_hz: f32,
    scale: f32,
}

#[allow(
    clippy::arithmetic_side_effects,
    clippy::cast_precision_loss,
    reason = "The validated input rate gives a stride of 3..=80. Window, pitch and butterfly indices are bounded by the fixed transform size."
)]
impl Spectrum {
    pub(super) const fn new(rate: u32) -> Self {
        let stride = (rate + 1200) / 2400;
        Self {
            data: [[0.; 2]; N],
            channels: [Decimator::ZERO; 2],
            stride,
            phase: 0,
            len: 0,
            bin_hz: rate as f32 / (stride as f32 * N as f32),
            scale: 1. / ((stride * stride) as f32 * N as f32),
        }
    }

    pub(super) fn push(&mut self, [l, r]: [i16; 2]) -> bool {
        self.channels[0].push(l);
        self.channels[1].push(r);
        self.phase += 1;
        if self.phase != self.stride {
            return false;
        }
        self.phase = 0;
        let hann = 0.5 * (1. - sine(self.len + N / 4));
        let gain = self.scale * hann;
        let frame = [
            self.channels[0].output() as f32 * gain,
            self.channels[1].output() as f32 * gain,
        ];
        self.write(frame);
        self.len == N
    }

    fn write(&mut self, frame: [f32; 2]) {
        // Bit-reversed input lets the transform operate in place.
        self.data[self.len.reverse_bits() >> (usize::BITS - N.ilog2())] = frame;
        self.len += 1;
    }

    pub(super) fn pad_tail(&mut self) -> bool {
        if self.len < N / 2 {
            return false;
        }
        while self.len < N {
            self.write([0.; 2]);
        }
        true
    }

    fn transform(&mut self) {
        let mut width = 2;
        while width <= N {
            let step = N / width;
            for block in self.data.chunks_exact_mut(width) {
                let (a, b) = block.split_at_mut(width / 2);
                for (i, (a, b)) in a.iter_mut().zip(b).enumerate() {
                    let phase = i * step;
                    let (cos, sin) = (sine(phase + N / 4), sine(phase));
                    let re = cos * b[0] + sin * b[1];
                    let im = cos * b[1] - sin * b[0];
                    *b = [a[0] - re, a[1] - im];
                    *a = [a[0] + re, a[1] + im];
                }
            }
            width *= 2;
        }
    }

    #[allow(
        clippy::cast_sign_loss,
        clippy::cast_possible_truncation,
        reason = "Normalized, Hann-windowed stereo power fits u32. Sub-unit energy is below the PCM noise floor."
    )]
    pub(super) fn accumulate(&mut self, track: &mut Chroma) -> bool {
        self.len = 0;
        self.transform();
        // The summed powers of the mirrored complex bins equal twice the
        // summed left/right powers. Reuse the lower half for magnitudes.
        let mut sum = 0.;
        let mut peak = 0f32;
        for bin in 1..N / 2 {
            let [a, b] = self.data[bin];
            let [c, d] = self.data[N - bin];
            let mag = ((a * a + b * b + c * c + d * d) as u32).isqrt() as f32;
            self.data[bin][0] = mag;
            peak = peak.max(mag);
            sum += mag;
        }
        if peak < 8. || peak < 0.03 * sum {
            return false;
        }
        let floor = (0.04 * peak).max(2. * sum / (N / 2) as f32);
        let mut notes = [0.; 36];
        let mut bass = [0.; 36];
        let mut mass = 0.;
        for bin in 2..N / 2 - 1 {
            let (l, m, r) = (
                self.data[bin - 1][0],
                self.data[bin][0],
                self.data[bin + 1][0],
            );
            if m <= floor || m <= l || m < r {
                continue;
            }
            // Three-bin Hann peak interpolation resolves notes between bins.
            let hz = self.bin_hz * (bin as f32 + 2. * (r - l) / (l + 2. * m + r));
            if !(38.0..=1100.0).contains(&hz) {
                continue;
            }
            let pitch = UPPER_HZ.partition_point(|&edge| edge < hz) % 36;
            let weight = m - floor;
            notes[pitch] += weight;
            if hz < 180. {
                bass[pitch] += weight;
            }
            mass += weight;
        }
        if mass == 0. {
            return false;
        }
        // Q16 votes give every tonal window equal weight throughout a long
        // recording. A full-scale bin takes over a million years to fill.
        let gain = 65_536. / mass;
        for i in 0..36 {
            track.notes[i] += u64::from((notes[i] * gain) as u32);
            track.bass[i] += u64::from((bass[i] * gain) as u32);
        }
        true
    }
}
