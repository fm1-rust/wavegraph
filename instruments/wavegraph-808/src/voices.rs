//! Persistent voice models. Only initialization and knob changes need division.

use core::f32::consts::TAU;
use wavegraph_core::{Port, Process, ProcessContext};
use wavegraph_monosynth::percussion::{BandPass, DampedResonator, LfsrNoise};
use wavegraph_sample::FromSample;

// Maximum drive on a retrigger, including the kit's shared accent.
const PULSE_LIMIT: f32 = 1.25;

#[derive(Clone, Copy, Debug)]
pub(super) struct Clock(f32);

impl Clock {
    #[allow(
        clippy::cast_precision_loss,
        reason = "Coefficients use single-precision Hz."
    )]
    pub(super) fn new(numerator: u32, denominator: u32) -> Option<Self> {
        let hz = numerator as f32 / denominator as f32;
        (1_000.0..=384_000.0).contains(&hz).then_some(Self(hz))
    }

    fn decay(self, seconds: f32) -> f32 {
        1.0 - 1.0 / (1.0 + self.0 * seconds)
    }

    fn resonator(self, hz: f32, seconds: f32) -> DampedResonator {
        DampedResonator::new((TAU * hz / self.0).min(1.75), self.decay(seconds))
    }

    fn lowpass(self, hz: f32) -> f32 {
        let omega = TAU * hz;
        omega / (self.0 + omega)
    }
}

pub(super) fn unit(value: u8) -> f32 {
    f32::from(value.min(127)) * (1.0 / 127.0)
}

impl super::Tr808 {
    pub(super) fn set_amplitude(&mut self, voice: super::Voice, amplitude: f32) {
        use super::Voice;
        let level = match voice {
            Voice::Kick => &mut self.kick.level,
            Voice::Snare => &mut self.snare.level,
            Voice::ClosedHat => &mut self.closed.level,
            Voice::OpenHat => &mut self.open.level,
            Voice::Clap => &mut self.clap.level,
            Voice::Cowbell => &mut self.cowbell.level,
        };
        *level = amplitude;
    }
}

#[inline]
#[allow(
    clippy::cast_possible_truncation,
    reason = "Saturating conversion to output PCM."
)]
fn pcm(value: f32) -> i16 {
    value as i16
}

/// Pulse-excited bass drum, with separate body decay and transient tone.
#[derive(Clone, Copy, Debug)]
pub struct BassDrum {
    clock: Clock,
    body: DampedResonator,
    bend: f32,
    click: f32,
    bend_decay: f32,
    click_decay: f32,
    tone: f32,
    level: f32,
    active: bool,
}

impl BassDrum {
    /// Construct at a rational sample rate between 1 and 384 kHz.
    #[must_use]
    pub fn new(numerator: u32, denominator: u32) -> Option<Self> {
        Some(Self::from_clock(Clock::new(numerator, denominator)?))
    }

    pub(super) fn from_clock(clock: Clock) -> Self {
        let controls = super::Controls::INITIAL;
        Self {
            clock,
            body: clock.resonator(51.0, Self::decay_seconds(controls.kick_decay)),
            bend: 0.0,
            click: 0.0,
            bend_decay: clock.decay(0.004),
            click_decay: clock.decay(0.0012),
            tone: unit(controls.kick_tone),
            level: 1.0,
            active: false,
        }
    }

    fn decay_seconds(value: u8) -> f32 {
        0.042 + 0.245 * unit(value)
    }

    /// Adjust the brightness of the attack pulse.
    pub fn set_tone(&mut self, value: u8) {
        self.tone = unit(value);
    }
    /// Adjust the body's decay time constant from 42 to 287 ms.
    pub fn set_decay(&mut self, value: u8) {
        self.body
            .set_decay(self.clock.decay(Self::decay_seconds(value)));
    }
    /// Set the dry voice level (127 is unity).
    pub fn set_level(&mut self, value: u8) {
        self.level = unit(value);
    }
    /// Excite the resonator at its current phase with a MIDI velocity.
    pub fn trigger(&mut self, velocity: u8) {
        self.excite(unit(velocity));
    }

    pub(super) fn excite(&mut self, strength: f32) {
        if strength > 0.0 {
            self.body.excite(strength, PULSE_LIMIT);
            self.bend = strength * 2.6;
            self.click = strength * (0.035 + 0.32 * self.tone);
            self.active = true;
        }
    }

    /// Whether the drum is ringing.
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.active
    }
    /// Silence the resonator and attack.
    pub fn stop(&mut self) {
        self.body.stop();
        self.bend = 0.0;
        self.click = 0.0;
        self.active = false;
    }
    /// Render one signed PCM16 sample.
    #[inline]
    pub fn next_frame(&mut self) -> i16 {
        if !self.active {
            return 0;
        }
        let sample = self.body.next_frame(1.0 + self.bend) + self.click;
        self.bend *= self.bend_decay;
        self.click *= self.click_decay;
        if self.body.is_quiet(0.00006) {
            self.stop();
        }
        pcm(sample * (16_000.0 * self.level))
    }
}

/// Two pitched snare resonators and an independently enveloped noise path.
#[derive(Clone, Copy, Debug)]
pub struct SnareDrum {
    shells: [DampedResonator; 2],
    tone: f32,
    snappy: f32,
    level: f32,
    noise: LfsrNoise,
    low: f32,
    low_step: f32,
    wires: f32,
    decay: f32,
}

impl SnareDrum {
    /// Construct at a rational sample rate between 1 and 384 kHz.
    #[must_use]
    pub fn new(numerator: u32, denominator: u32) -> Option<Self> {
        Some(Self::from_clock(Clock::new(numerator, denominator)?))
    }

    pub(super) fn from_clock(clock: Clock) -> Self {
        Self {
            shells: [clock.resonator(180.0, 0.044), clock.resonator(330.0, 0.033)],
            tone: unit(super::Controls::INITIAL.snare_tone),
            snappy: unit(super::Controls::INITIAL.snappy),
            level: 1.0,
            noise: LfsrNoise::new(0xb27a_c189),
            low: 0.0,
            low_step: clock.lowpass(1_900.0),
            wires: 0.0,
            decay: clock.decay(0.060),
        }
    }

    /// Balance the lower and upper drum resonances.
    pub fn set_tone(&mut self, value: u8) {
        self.tone = unit(value);
    }
    /// Set the snare-wire noise level independently of the body.
    pub fn set_snappy(&mut self, value: u8) {
        self.snappy = unit(value);
    }
    /// Set the dry voice level (127 is unity).
    pub fn set_level(&mut self, value: u8) {
        self.level = unit(value);
    }
    /// Excite both shells and the wires with a MIDI velocity.
    pub fn trigger(&mut self, velocity: u8) {
        self.excite(unit(velocity));
    }

    pub(super) fn excite(&mut self, strength: f32) {
        if strength > 0.0 {
            for shell in &mut self.shells {
                shell.excite(strength, PULSE_LIMIT);
            }
            self.wires = strength;
        }
    }

    /// Whether the snare is ringing.
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.wires > 0.0
    }
    /// Silence both pitched and noise components.
    pub fn stop(&mut self) {
        for shell in &mut self.shells {
            shell.stop();
        }
        self.wires = 0.0;
        self.low = 0.0;
    }
    /// Render one signed PCM16 sample.
    #[inline]
    pub fn next_frame(&mut self) -> i16 {
        if !self.is_active() {
            return 0;
        }
        let noise = self.noise.next_frame();
        self.low += self.low_step * (noise - self.low);
        let low = self.shells[0].next_frame(1.0);
        let high = self.shells[1].next_frame(1.0);
        let shell = low + self.tone * (high - low);
        let wire = (noise - self.low) * self.wires * self.snappy;
        self.wires *= self.decay;
        if self.wires < 0.00004 {
            self.stop();
        }
        pcm((6_700.0 * shell + 7_100.0 * wire) * self.level)
    }
}

/// Band-limited noise with a train of short bursts and a longer diffuse tail.
#[derive(Clone, Copy, Debug)]
pub struct HandClap {
    filter: BandPass,
    noise: LfsrNoise,
    burst: f32,
    tail: f32,
    strength: f32,
    burst_decay: f32,
    tail_decay: f32,
    spacing: u32,
    until_burst: u32,
    bursts_left: u8,
    level: f32,
}

impl HandClap {
    /// Construct at a rational sample rate between 1 and 384 kHz.
    #[must_use]
    pub fn new(numerator: u32, denominator: u32) -> Option<Self> {
        Some(Self::from_clock(Clock::new(numerator, denominator)?))
    }

    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "Ten milliseconds at the supported sample rates fits in u32."
    )]
    pub(super) fn from_clock(clock: Clock) -> Self {
        Self {
            filter: BandPass::new(clock.0, 1_000.0, 1.8),
            noise: LfsrNoise::new(0x81c4_703b),
            burst: 0.0,
            tail: 0.0,
            strength: 0.0,
            burst_decay: clock.decay(0.0025),
            tail_decay: clock.decay(0.072),
            spacing: (clock.0 * 0.010 + 0.5) as u32,
            until_burst: 0,
            bursts_left: 0,
            level: 1.0,
        }
    }

    /// Set the dry voice level (127 is unity).
    pub fn set_level(&mut self, value: u8) {
        self.level = unit(value);
    }

    /// Start the burst train at the given MIDI velocity.
    pub fn trigger(&mut self, velocity: u8) {
        self.excite(unit(velocity));
    }

    pub(super) fn excite(&mut self, strength: f32) {
        if strength > 0.0 {
            self.strength = strength;
            self.burst = strength;
            self.tail = 0.24 * strength;
            self.bursts_left = 3;
            self.until_burst = self.spacing;
        }
    }

    /// Whether the clap is sounding.
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.tail > 0.0
    }

    /// Silence the bursts and their tail.
    pub fn stop(&mut self) {
        self.burst = 0.0;
        self.tail = 0.0;
        self.bursts_left = 0;
        self.filter.clear();
    }

    /// Render one signed PCM16 sample.
    #[inline]
    #[allow(
        clippy::arithmetic_side_effects,
        reason = "The burst counter and spacing are positive here."
    )]
    pub fn next_frame(&mut self) -> i16 {
        if !self.is_active() {
            return 0;
        }
        if self.bursts_left != 0 {
            if self.until_burst == 0 {
                self.burst = self.strength;
                self.bursts_left -= 1;
                self.until_burst = self.spacing;
            }
            self.until_burst -= 1;
        }
        let band = self.filter.next_frame(self.noise.next_frame());
        let sample = pcm(band * (self.burst + self.tail) * (13_000.0 * self.level));
        self.burst *= self.burst_decay;
        self.tail *= self.tail_decay;
        if self.tail < 0.00004 {
            self.stop();
        }
        sample
    }
}

/// Free-running bank of six rectangular oscillators shared by the hats and cowbell.
#[derive(Clone, Copy, Debug)]
pub struct Metal {
    phases: [u32; 6],
    steps: [u32; 6],
    cowbell_outlet: bool,
}

impl Metal {
    /// Construct at a rational sample rate between 1 and 384 kHz.
    #[must_use]
    pub fn new(numerator: u32, denominator: u32) -> Option<Self> {
        Some(Self::from_clock(Clock::new(numerator, denominator)?))
    }

    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "Each positive phase step is less than half a cycle."
    )]
    pub(super) fn from_clock(clock: Clock) -> Self {
        Self {
            phases: [
                0,
                0x35a0_0000,
                0x7130_0000,
                0x89f0_0000,
                0xbe10_0000,
                0xe330_0000,
            ],
            steps: [205.0, 369.6, 304.4, 522.7, 800.0, 540.5]
                .map(|hz| ((hz / clock.0).min(0.49) * 4_294_967_296.0 + 0.5) as u32),
            cowbell_outlet: false,
        }
    }

    /// Expose the 800 and 540.5 Hz pair on a second signal outlet for a cowbell.
    #[must_use]
    pub fn with_cowbell_outlet(mut self) -> Self {
        self.cowbell_outlet = true;
        self
    }

    /// Read the bipolar mix of the two cowbell oscillators at the current frame.
    #[inline]
    #[must_use]
    #[allow(clippy::arithmetic_side_effects, reason = "Sum of two sign bits.")]
    pub fn cowbell_tap(&self) -> f32 {
        let high = u8::from(self.phases[4] >= 1 << 31) + u8::from(self.phases[5] >= 1 << 31);
        // All three tap levels are exact on signed fixed-point signal buses.
        f32::from(high) * 0.5 - 0.5
    }

    /// Advance through a silent interval without synthesizing it.
    pub fn advance(&mut self, frames: u32) {
        for (phase, &step) in self.phases.iter_mut().zip(&self.steps) {
            *phase = phase.wrapping_add(step.wrapping_mul(frames));
        }
    }

    /// Render the metallic excitation shared by both hats.
    #[inline]
    #[allow(
        clippy::arithmetic_side_effects,
        reason = "Sum of six individual sign bits."
    )]
    pub fn next_frame(&mut self) -> f32 {
        let mut high = 0_u8;
        for (phase, &step) in self.phases.iter_mut().zip(&self.steps) {
            *phase = phase.wrapping_add(step);
            high += u8::from(*phase >= 1 << 31);
        }
        f32::from(high) * 0.25 - 0.75
    }
}

impl<M, S: FromSample<f32>> Process<M, S> for Metal {
    fn inlets(&self) -> &[Port] {
        &[]
    }
    fn outlets(&self) -> &[Port] {
        if self.cowbell_outlet {
            &[Port::Signal; 2]
        } else {
            &[Port::Signal]
        }
    }
    fn process(&mut self, cx: &mut ProcessContext<'_, '_, M, S>) {
        let (hat, bell) = cx.outputs.split_at_mut(1);
        if let Some(bell) = bell.first_mut() {
            for (hat, bell) in hat[0][..cx.frames].iter_mut().zip(bell.iter_mut()) {
                *hat = S::from_sample_(self.next_frame());
                *bell = S::from_sample_(self.cowbell_tap());
            }
        } else {
            for out in &mut hat[0][..cx.frames] {
                *out = S::from_sample_(self.next_frame());
            }
        }
    }
}

/// Cowbell envelope and band-pass. Feed its signal inlet from the two-oscillator metal tap.
#[derive(Clone, Copy, Debug)]
pub struct Cowbell {
    filter: BandPass,
    strike: f32,
    tail: f32,
    strike_decay: f32,
    tail_decay: f32,
    level: f32,
}

impl Cowbell {
    /// Construct at a rational sample rate between 1 and 384 kHz.
    #[must_use]
    pub fn new(numerator: u32, denominator: u32) -> Option<Self> {
        Some(Self::from_clock(Clock::new(numerator, denominator)?))
    }

    pub(super) fn from_clock(clock: Clock) -> Self {
        Self {
            filter: BandPass::new(clock.0, 1_000.0, 1.0),
            strike: 0.0,
            tail: 0.0,
            strike_decay: clock.decay(0.008),
            tail_decay: clock.decay(0.065),
            level: 1.0,
        }
    }

    /// Set the dry voice level (127 is unity).
    pub fn set_level(&mut self, value: u8) {
        self.level = unit(value);
    }

    /// Retrigger the short strike and longer ring at the given velocity.
    pub fn trigger(&mut self, velocity: u8) {
        self.excite(unit(velocity));
    }

    pub(super) fn excite(&mut self, strength: f32) {
        if strength > 0.0 {
            self.strike = 0.60 * strength;
            self.tail = 0.40 * strength;
        }
    }

    /// Whether the cowbell is ringing.
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.tail > 0.0
    }

    /// Silence the cowbell and clear the filter memory.
    pub fn stop(&mut self) {
        self.strike = 0.0;
        self.tail = 0.0;
        self.filter.clear();
    }

    /// Render one signed PCM16 sample from [the metal pair](Metal::cowbell_tap).
    #[inline]
    pub fn next_frame(&mut self, pair: f32) -> i16 {
        if !self.is_active() {
            return 0;
        }
        let band = self.filter.next_frame(pair * (self.strike + self.tail));
        self.strike *= self.strike_decay;
        self.tail *= self.tail_decay;
        if self.tail < 0.00004 {
            self.stop();
        }
        pcm(band * (27_000.0 * self.level))
    }
}

/// Hat envelope and filter. Feed the signal inlet from a shared [`Metal`].
#[derive(Clone, Copy, Debug)]
pub struct HiHat {
    decay: f32,
    choke_decay: f32,
    release: f32,
    envelope: f32,
    level: f32,
    lows: [f32; 2],
    low_step: f32,
}

impl HiHat {
    /// Construct a closed hat at a rational sample rate between 1 and 384 kHz.
    #[must_use]
    pub fn closed(numerator: u32, denominator: u32) -> Option<Self> {
        Some(Self::from_clock(Clock::new(numerator, denominator)?, false))
    }
    /// Construct an open hat at a rational sample rate between 1 and 384 kHz.
    #[must_use]
    pub fn open(numerator: u32, denominator: u32) -> Option<Self> {
        Some(Self::from_clock(Clock::new(numerator, denominator)?, true))
    }

    pub(super) fn from_clock(clock: Clock, open: bool) -> Self {
        let decay = clock.decay(if open { 0.105 } else { 0.019 });
        Self {
            decay,
            choke_decay: clock.decay(0.0025),
            release: decay,
            envelope: 0.0,
            level: 1.0,
            lows: [0.0; 2],
            low_step: clock.lowpass(5_400.0),
        }
    }

    /// Set the dry voice level (127 is unity).
    pub fn set_level(&mut self, value: u8) {
        self.level = unit(value);
    }
    /// Strike the hat at a MIDI velocity, leaving the metal source free-running.
    pub fn trigger(&mut self, velocity: u8) {
        self.excite(unit(velocity));
    }

    pub(super) fn excite(&mut self, strength: f32) {
        if strength > 0.0 {
            self.envelope = strength;
            self.release = self.decay;
        }
    }

    /// Quickly damp the remaining open-hat tail.
    pub fn choke(&mut self) {
        self.release = self.choke_decay;
    }
    /// Whether the envelope is running.
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.envelope > 0.0
    }
    /// Silence the hat and clear its filter memory.
    pub fn stop(&mut self) {
        self.envelope = 0.0;
        self.lows = [0.0; 2];
    }
    /// Render one signed PCM16 sample from the shared metal input.
    #[inline]
    pub fn next_frame(&mut self, mut metal: f32) -> i16 {
        if !self.is_active() {
            return 0;
        }
        for low in &mut self.lows {
            *low += self.low_step * (metal - *low);
            metal -= *low;
        }
        let sample = pcm(metal * self.envelope * (33_000.0 * self.level));
        self.envelope *= self.release;
        if self.envelope < 0.00005 {
            self.stop();
        }
        sample
    }
}

// Standalone children and the kit share their per-frame voice implementations.
macro_rules! drum_process {
    ($voice:ty, $inlets:expr, |$drum:ident, $cx:ident, $frame:ident| $sample:expr) => {
        impl<S: Copy + FromSample<i16>> Process<u8, S> for $voice
        where
            f32: FromSample<S>,
        {
            fn inlets(&self) -> &[Port] {
                $inlets
            }
            fn outlets(&self) -> &[Port] {
                &[Port::Signal]
            }
            fn process(&mut self, $cx: &mut ProcessContext<'_, '_, u8, S>) {
                let $drum = self;
                let mut start = 0;
                for event in $cx.events {
                    for $frame in start..event.frame {
                        $cx.outputs[0][$frame] = S::from_sample_($sample);
                    }
                    $drum.trigger(event.message);
                    start = event.frame;
                }
                for $frame in start..$cx.frames {
                    $cx.outputs[0][$frame] = S::from_sample_($sample);
                }
            }
        }
    };
}
drum_process!(BassDrum, &[Port::Message], |drum, cx, frame| drum
    .next_frame());
drum_process!(SnareDrum, &[Port::Message], |drum, cx, frame| drum
    .next_frame());
drum_process!(HandClap, &[Port::Message], |clap, cx, frame| clap
    .next_frame());
drum_process!(HiHat, &[Port::Message, Port::Signal], |hat, cx, frame| hat
    .next_frame(f32::from_sample_(cx.inputs[0][frame])));
drum_process!(
    Cowbell,
    &[Port::Message, Port::Signal],
    |bell, cx, frame| bell.next_frame(f32::from_sample_(cx.inputs[0][frame]))
);
