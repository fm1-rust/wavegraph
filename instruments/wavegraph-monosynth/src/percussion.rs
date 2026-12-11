//! Oscillators, resonators and noise sources for percussion synthesis.

use wavegraph_core::{Port, Process, ProcessContext};
use wavegraph_sample::FromSample;

/// Two-pole state-variable band-pass for coloring a percussion source.
#[derive(Clone, Copy, Debug)]
pub struct BandPass {
    band: f32,
    low: f32,
    a1: f32,
    a2: f32,
    a3: f32,
}

impl BandPass {
    /// Construct at rest with a positive sample rate, center frequency and Q.
    #[must_use]
    pub fn new(sample_rate: f32, hz: f32, q: f32) -> Self {
        let g = core::f32::consts::PI * hz / sample_rate;
        let a1 = 1.0 / (1.0 + g * (g + 1.0 / q));
        let a2 = g * a1;
        Self {
            band: 0.0,
            low: 0.0,
            a1,
            a2,
            a3: g * a2,
        }
    }

    /// Advance both integrators and return the band-pass output.
    #[inline]
    pub fn next_frame(&mut self, sample: f32) -> f32 {
        let input = sample - self.low;
        let band = self.a1 * self.band + self.a2 * input;
        let low = self.low + self.a2 * self.band + self.a3 * input;
        self.band = 2.0 * band - self.band;
        self.low = 2.0 * low - self.low;
        band
    }

    /// Clear the filter memory while retaining its tuning.
    pub fn clear(&mut self) {
        self.band = 0.0;
        self.low = 0.0;
    }
}

/// A damped quadrature resonator. A pulse adds to the current oscillation,
/// so successive strikes can reinforce or partially cancel the ringing tail.
#[derive(Clone, Copy, Debug)]
pub struct DampedResonator {
    x: f32,
    y: f32,
    step: f32,
    decay: f32,
}

impl DampedResonator {
    /// Start at rest. The nominal angular step is `TAU * hz / sample_rate`.
    /// The decay multiplies both components each frame (zero silences, one sustains).
    #[must_use]
    pub fn new(angular_step: f32, decay: f32) -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            step: angular_step,
            decay: decay.clamp(0.0, 1.0),
        }
    }

    /// Add a signed pulse, limiting the driven component to `±limit`.
    /// Use `f32::INFINITY` for linear excitation.
    #[inline]
    pub fn excite(&mut self, pulse: f32, limit: f32) {
        let limit = limit.max(0.0);
        self.x = (self.x + pulse).clamp(-limit, limit);
    }

    /// Change the per-frame decay multiplier while the resonator is ringing.
    #[inline]
    pub fn set_decay(&mut self, coefficient: f32) {
        self.decay = coefficient.clamp(0.0, 1.0);
    }

    /// Advance one frame at a multiple of the nominal pitch. At a fixed pitch
    /// the quadrature update is stable for `|angular_step * pitch| < 2`.
    #[inline]
    pub fn next_frame(&mut self, pitch: f32) -> f32 {
        let step = self.step * pitch;
        self.y += step * self.x;
        self.x = (self.x - step * self.y) * self.decay;
        self.y *= self.decay;
        self.y
    }

    /// Whether the sum of the absolute quadrature components is below `floor`.
    #[inline]
    #[must_use]
    pub fn is_quiet(&self, floor: f32) -> bool {
        self.x.abs() + self.y.abs() < floor
    }

    /// Silence both components immediately, preserving tuning and decay.
    #[inline]
    pub fn stop(&mut self) {
        self.x = 0.0;
        self.y = 0.0;
    }
}

/// Bipolar noise from a 32-bit Galois linear-feedback shift register.
#[derive(Clone, Copy, Debug)]
pub struct LfsrNoise {
    state: u32,
}

impl LfsrNoise {
    /// Start a repeatable sequence. A zero seed selects the sequence for one.
    #[must_use]
    pub fn new(seed: u32) -> Self {
        Self { state: seed.max(1) }
    }

    /// Advance the register and return the outgoing bit as -1 or +1.
    #[inline]
    pub fn next_frame(&mut self) -> f32 {
        let bit = self.state & 1;
        self.state = (self.state >> 1) ^ (bit.wrapping_neg() & 0x8020_0003);
        if bit == 0 { -1.0 } else { 1.0 }
    }
}

/// Retrigger a percussion tone on the addressed frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strike {
    /// Initial frequency above the fundamental, in multiples of that fundamental.
    pub bend: f32,
    /// Number of frames at full amplitude before the decay begins.
    pub hold_frames: u32,
}

/// A triangle oscillator with cubic rounding at the peaks. Reset begins at
/// the rising zero crossing, so a retrigger has a repeatable attack.
#[derive(Clone, Copy, Debug)]
pub struct RoundedTriangle {
    phase: f32,
    step: f32,
}

impl RoundedTriangle {
    /// Set the fundamental in cycles per sample (frequency / sample rate).
    #[must_use]
    pub fn new(cycles_per_sample: f32) -> Self {
        Self {
            phase: 0.25,
            step: cycles_per_sample.max(0.0),
        }
    }

    /// Restart at the rising zero crossing.
    pub fn reset(&mut self) {
        self.phase = 0.25;
    }

    /// Advance at the supplied multiple of the fundamental, limited to Nyquist.
    #[inline]
    pub fn next_frame(&mut self, pitch: f32) -> f32 {
        self.phase += (self.step * pitch).clamp(0.0, 0.5);
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        let triangle = 1.0 - 4.0 * (self.phase - 0.5).abs();
        triangle * (1.5 - 0.5 * triangle * triangle)
    }
}

/// A monophonic one-shot with independent pitch and amplitude decays.
/// The oscillator resets on every strike. No keyboard tuning table, filter,
/// or block buffer is required.
#[derive(Clone, Copy, Debug)]
pub struct SweptTone {
    oscillator: RoundedTriangle,
    level: f32,
    bend: f32,
    hold: u32,
    amp_decay: f32,
    pitch_decay: f32,
}

impl SweptTone {
    /// Configure the fundamental in cycles per sample and the two per-sample
    /// decay multipliers (zero is immediate, one sustains).
    #[must_use]
    pub fn new(cycles_per_sample: f32, amp_decay: f32, pitch_decay: f32) -> Self {
        Self {
            oscillator: RoundedTriangle::new(cycles_per_sample),
            level: 0.0,
            bend: 0.0,
            hold: 0,
            amp_decay: amp_decay.clamp(0.0, 1.0),
            pitch_decay: pitch_decay.clamp(0.0, 1.0),
        }
    }

    /// Start at full amplitude and `1 + bend` times the fundamental. The pitch
    /// falls immediately. The amplitude holds for the supplied frame count.
    pub fn trigger(&mut self, strike: Strike) {
        self.oscillator.reset();
        self.level = 1.0;
        self.bend = strike.bend.max(0.0);
        self.hold = strike.hold_frames;
    }

    /// Change the amplitude decay coefficient without restarting either envelope.
    pub fn set_amp_decay(&mut self, coefficient: f32) {
        self.amp_decay = coefficient.clamp(0.0, 1.0);
    }

    /// Change the fundamental in cycles per sample, preserving phase and both envelopes.
    pub fn set_frequency(&mut self, cycles_per_sample: f32) {
        self.oscillator.step = cycles_per_sample.max(0.0);
    }

    /// End the current strike immediately.
    pub fn stop(&mut self) {
        self.level = 0.0;
    }

    /// Whether the amplitude envelope is above the chosen cutoff (0..=1).
    #[must_use]
    pub fn is_active(&self, floor: f32) -> bool {
        self.level > floor
    }

    /// Advance the tone and return bipolar audio. Subtracting the supplied
    /// envelope floor brings the tail smoothly to zero. Below it the oscillator
    /// sleeps and returns `None`, so a composite can skip its other layers.
    #[inline]
    pub fn next_frame(&mut self, floor: f32) -> Option<f32> {
        if !self.is_active(floor) {
            return None;
        }
        let sample = self.oscillator.next_frame(1.0 + self.bend) * (self.level - floor);
        if self.hold == 0 {
            self.level *= self.amp_decay;
        } else {
            self.hold = self.hold.saturating_sub(1);
        }
        self.bend *= self.pitch_decay;
        Some(sample)
    }
}

impl<S: FromSample<f32>> Process<Strike, S> for SweptTone {
    fn inlets(&self) -> &[Port] {
        &[Port::Message]
    }
    fn outlets(&self) -> &[Port] {
        &[Port::Signal]
    }

    fn process(&mut self, cx: &mut ProcessContext<'_, '_, Strike, S>) {
        // One signed PCM16 count is the default tail cutoff for the graph node.
        let render = |tone: &mut Self, span: &mut [S]| {
            span.fill_with(|| S::from_sample_(tone.next_frame(1.0 / 32768.0).unwrap_or(0.0)));
        };
        let out = &mut cx.outputs[0];
        let mut start = 0;
        for event in cx.events {
            render(self, &mut out[start..event.frame]);
            self.trigger(event.message);
            start = event.frame;
        }
        render(self, &mut out[start..cx.frames]);
    }
}
