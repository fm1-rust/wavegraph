#![no_std]
#![forbid(unsafe_code)]
#![doc = include_str!("../README.md")]

mod analog;
#[cfg(feature = "catalog")]
mod catalog;
mod clap;
mod controls;
mod pattern;
#[cfg(feature = "catalog")]
pub use catalog::{INSTRUMENT, KitSound};

#[cfg(feature = "ui")]
pub mod ui;

pub use analog::{BassDrum, SnareDrum};
pub use clap::HandClap;
pub use controls::{Controls, Parameter, Setting};
use core::ops::Range;
pub use pattern::DEMO_PATTERN;
use wavegraph_core::{Port, Process, ProcessContext};
use wavegraph_sample::{FromSample, I24, types::i24};
use wavegraph_sampler::Sampler;

/// Send a voice to the message inlet to strike it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Voice {
    /// Bass drum.
    Kick,
    /// Snare drum.
    Snare,
    /// Hand clap.
    Clap,
    /// Closed hi-hat.
    ClosedHat,
    /// Open hi-hat.
    OpenHat,
    /// Ride cymbal.
    Ride,
}

impl Voice {
    /// The six voices in dry-outlet order.
    pub const ALL: [Self; 6] = [
        Self::Kick,
        Self::Snare,
        Self::Clap,
        Self::ClosedHat,
        Self::OpenHat,
        Self::Ride,
    ];

    /// This voice's dry signal outlet. Outlet zero carries the kit mix.
    #[must_use]
    pub const fn outlet(self) -> usize {
        (self as usize).saturating_add(1)
    }
}

// Match exhaustiveness checks that each patch outlet names a real voice and
// that every voice has a transmit key. This kit binds each key to one trigger.
macro_rules! midi_wiring {
    ($( $voice:ident => [$primary:literal $(, $alias:literal)*] ),+ $(,)?) => {
        impl Voice {
            /// The voice triggered by this MIDI key in `tr909.wg`.
            #[must_use]
            #[deny(unreachable_patterns)]
            pub const fn from_midi_note(note: u8) -> Option<Self> {
                match note {
                    $( $primary $(| $alias)* => Some(Self::$voice), )+
                    _ => None,
                }
            }

            /// Preferred MIDI key for transmitting a strike to an external kit.
            #[must_use]
            #[deny(unreachable_patterns)]
            pub const fn midi_note(self) -> u8 {
                match self { $( Self::$voice => $primary, )+ }
            }
        }
    }
}

include!(concat!(env!("OUT_DIR"), "/midi.rs"));

/// Mono s16le clips at the graph's playback rate. Empty clips are silent.
#[derive(Clone, Copy, Debug)]
pub struct Samples<'a> {
    /// Closed hi-hat recording.
    pub closed_hat: &'a [u8],
    /// Open hi-hat recording.
    pub open_hat: &'a [u8],
    /// Ride cymbal recording.
    pub ride: &'a [u8],
}

impl Samples<'static> {
    /// Fugue State Audio's CC0 `x0xproc1` kit at 44.1 kHz (148,124 bytes of PCM).
    pub const X0XPROC1: Self = Self {
        closed_hat: include_bytes!("../samples/closed-hat.s16le"),
        open_hat: include_bytes!("../samples/open-hat.s16le"),
        ride: include_bytes!("../samples/ride.s16le"),
    };
}

/// A hybrid drum kit with one mix and six independent voice outputs.
#[derive(Clone, Copy, Debug)]
pub struct Tr909<'a> {
    clock: analog::Clock,
    controls: Controls,
    closed_hat: Sampler<'a>,
    open_hat: Sampler<'a>,
    ride: Sampler<'a>,
    clap: HandClap,
    kick: BassDrum,
    snare: SnareDrum,
    gains: [u8; 6],
    // An open strike wins over a closed strike until audio time advances.
    opened_this_frame: bool,
}

impl<'a> Tr909<'a> {
    /// Borrow the three cymbal recordings and run the drum models at 44.1 kHz.
    /// Returns `None` for an incomplete PCM frame.
    #[must_use]
    pub fn new(samples: Samples<'a>) -> Option<Self> {
        Self::with_sample_rate(samples, 44_100, 1)
    }

    /// Use the factory x0xproc1 cymbals at their recorded pitch on an integer-Hz host clock.
    /// Returns `None` for a zero rate.
    #[cfg(feature = "resample")]
    #[must_use]
    pub fn factory_at_rate(hz: u32) -> Option<Self> {
        let samples = Samples::X0XPROC1;
        let cymbal = |bytes| Sampler::from_pcm16le_at_rate(bytes, 44_100, hz);
        Self::with_cymbals(
            [
                cymbal(samples.closed_hat)?,
                cymbal(samples.open_hat)?,
                cymbal(samples.ride)?,
            ],
            hz,
            1,
            100,
        )
    }

    /// Use a graph clock of `numerator / denominator` frames per second.
    /// Supply PCM at that rate. A zero clock or incomplete PCM frame returns `None`.
    #[must_use]
    pub fn with_sample_rate(
        samples: Samples<'a>,
        numerator: u32,
        denominator: u32,
    ) -> Option<Self> {
        Self::with_decay(samples, numerator, denominator, 100)
    }

    /// Construct at a rational sample rate with shorter modeled drum tails.
    /// `decay_percent` scales their amplitude decay times (100 is stock,
    /// larger values select 100). Pitch sweeps, clap burst timing and sampled
    /// cymbals keep their original timing.
    #[must_use]
    pub fn with_decay(
        samples: Samples<'a>,
        numerator: u32,
        denominator: u32,
        decay_percent: u8,
    ) -> Option<Self> {
        Self::with_cymbals(
            [
                Sampler::from_pcm16le(samples.closed_hat)?,
                Sampler::from_pcm16le(samples.open_hat)?,
                Sampler::from_pcm16le(samples.ride)?,
            ],
            numerator,
            denominator,
            decay_percent,
        )
    }

    /// Supply closed hat, open hat and ride players in that order. The clock and
    /// modeled drum decay have the same meaning as in [`Self::with_decay`].
    /// Returns `None` for a zero clock.
    #[must_use]
    pub fn with_cymbals(
        [mut closed_hat, mut open_hat, mut ride]: [Sampler<'a>; 3],
        numerator: u32,
        denominator: u32,
        decay_percent: u8,
    ) -> Option<Self> {
        let clock = analog::Clock::new(numerator, denominator)?;
        closed_hat.stop();
        open_hat.stop();
        ride.stop();
        let decay = f32::from(decay_percent.min(100)) / 100.0;
        Some(Self {
            clock,
            controls: Controls::with_decay(decay_percent),
            clap: HandClap::from_clock(clock, decay),
            kick: BassDrum::from_clock(clock, decay),
            snare: SnareDrum::from_clock(clock, decay),
            closed_hat,
            open_hat,
            ride,
            gains: [64; 6],
            opened_this_frame: false,
        })
    }

    /// Set kick, snare and clap amplitude decays independently, as percentages
    /// of their stock time constants. Updates preserve each sounding voice.
    pub fn set_decay(&mut self, percent: [u8; 3]) {
        let [kick, snare, clap] = percent.map(|p| p.min(100));
        self.apply_setting(Setting::KickDecay(kick));
        self.apply_setting(Setting::SnareDecay(snare));
        self.apply_setting(Setting::ClapDecay(clap));
    }

    /// Sound settings currently applied to the kit.
    #[must_use]
    pub fn controls(&self) -> Controls {
        self.controls
    }

    /// Apply a sound controller. CC 75 retains the original linked-decay mapping.
    pub fn control_change(&mut self, cc: u8, value: u8) {
        if cc == 75 {
            self.set_decay([controls::decay_from_midi(value); 3]);
        } else if let Some(parameter) = Parameter::from_cc(cc) {
            self.set_parameter(parameter, value);
        }
    }

    /// Adjust one dial from a seven-bit controller.
    pub fn set_parameter(&mut self, parameter: Parameter, value: u8) {
        self.apply_setting(parameter.from_midi(value));
    }

    /// Edit a sounding voice in native units while preserving its envelope.
    /// Returns false if the value lies outside the dial's range.
    pub fn apply_setting(&mut self, setting: Setting) -> bool {
        if !setting.is_valid() {
            return false;
        }
        match setting {
            Setting::KickTuneHz(hz) => {
                self.controls.kick_hz = hz;
                self.kick.set_frequency(self.clock, hz);
            }
            Setting::KickDecay(p) => {
                self.controls.decays[0] = p;
                self.kick.set_decay(self.clock, f32::from(p) / 100.0);
            }
            Setting::SnareDecay(p) => {
                self.controls.decays[1] = p;
                self.snare.set_decay(self.clock, f32::from(p) / 100.0);
            }
            Setting::ClapDecay(p) => {
                self.controls.decays[2] = p;
                self.clap.set_decay(self.clock, f32::from(p) / 100.0);
            }
        }
        true
    }

    /// Set a voice's output gain, including its ringing tail. Zero mutes,
    /// 64 is unity and 127 gives just under 6 dB of boost.
    pub fn set_gain(&mut self, voice: Voice, value: u8) {
        self.gains[voice as usize] = value.min(127);
    }

    /// Deliver a MIDI note-on at the current frame. One-shots play at their
    /// instrument level. Zero velocity, invalid data and unmapped keys are silent.
    pub fn note_on(&mut self, note: wavegraph_core::midi::Note) {
        if (1..=127).contains(&note.velocity)
            && let Some(voice) = Voice::from_midi_note(note.number)
        {
            self.trigger(voice);
        }
    }

    /// Strike a voice at the current audio frame.
    pub fn trigger(&mut self, voice: Voice) {
        match voice {
            Voice::Clap => self.clap.trigger(),
            Voice::Kick => self.kick.trigger(),
            Voice::Snare => self.snare.trigger(),
            Voice::OpenHat => {
                self.opened_this_frame = true;
                self.closed_hat.stop();
                self.open_hat.trigger();
            }
            Voice::ClosedHat => {
                if !self.opened_this_frame {
                    self.open_hat.stop();
                    self.closed_hat.trigger();
                }
            }
            Voice::Ride => self.ride.trigger(),
        }
    }

    /// Silence all voices immediately, including ringing cymbals.
    pub fn stop(&mut self) {
        self.closed_hat.stop();
        self.open_hat.stop();
        self.ride.stop();
        self.kick.stop();
        self.snare.stop();
        self.clap.stop();
        self.opened_this_frame = false;
    }

    /// Whether the voice's envelope or sample is still running. Choking a hat
    /// clears it immediately, even when another voice continues to ring.
    #[must_use]
    pub fn voice_active(&self, voice: Voice) -> bool {
        match voice {
            Voice::Kick => self.kick.is_active(),
            Voice::Snare => self.snare.is_active(),
            Voice::Clap => self.clap.is_active(),
            Voice::ClosedHat => self.closed_hat.is_active(),
            Voice::OpenHat => self.open_hat.is_active(),
            Voice::Ride => self.ride.is_active(),
        }
    }

    /// Advance every voice by one span, visiting the dry stems that were active
    /// at its start. The callback can mix each stem before the scratch is reused.
    /// An empty span preserves same-frame hi-hat choke ordering.
    #[inline(never)]
    pub fn render_active_stems(&mut self, scratch: &mut [i16], mut mix: impl FnMut(Voice, &[i16])) {
        for voice in Voice::ALL {
            if self.mix_stem(voice, scratch.iter_mut(), |out, pcm| *out = pcm) {
                mix(voice, scratch);
            }
        }
    }

    /// Advance one dry stem and mix it directly into the destination. Returns
    /// true if the voice was active at the start of a nonempty span. Call once
    /// for each voice over the same span before sending the next trigger.
    pub fn mix_stem<I: ExactSizeIterator>(
        &mut self,
        voice: Voice,
        output: I,
        mut mix: impl FnMut(I::Item, i16),
    ) -> bool {
        let gain = self.gains[voice as usize];
        self.mix_raw_stem(voice, output, |out, pcm| mix(out, scale(pcm, gain)))
    }

    #[inline(never)]
    fn mix_raw_stem<I: ExactSizeIterator>(
        &mut self,
        voice: Voice,
        output: I,
        mut mix: impl FnMut(I::Item, i16),
    ) -> bool {
        if output.len() == 0 {
            return false;
        }
        self.opened_this_frame = false;
        if !self.voice_active(voice) {
            return false;
        }
        match voice {
            Voice::Kick => output.for_each(|out| mix(out, self.kick.next_frame())),
            Voice::Snare => output.for_each(|out| mix(out, self.snare.next_frame())),
            Voice::Clap => output.for_each(|out| mix(out, self.clap.next_frame())),
            Voice::ClosedHat => self.closed_hat.mix_into(output, mix),
            Voice::OpenHat => self.open_hat.mix_into(output, mix),
            Voice::Ride => self.ride.mix_into(output, mix),
        }
        true
    }

    /// Render the rack mix with parallel kick drive and a separate clean kick
    /// for sidechaining. The kick fader follows the drive so it changes only
    /// the output level. The other five `trims` are in dry-outlet order, in
    /// units of 1/256, in addition to each voice's adjustable gain.
    ///
    /// # Panics
    /// Panics if the output buffers have different lengths.
    #[inline]
    #[allow(
        clippy::arithmetic_side_effects,
        reason = "PCM16 times a byte trim and a seven-bit gain fits i32. The six Q23 contributions fit the wide sum."
    )]
    pub fn render_driven_mix(&mut self, out: &mut [I24], key: &mut [I24], trims: [u8; 5]) {
        assert_eq!(out.len(), key.len());
        if !Voice::ALL.into_iter().any(|v| self.voice_active(v)) {
            out.fill(I24::default());
            key.fill(I24::default());
            return;
        }
        let q23 = |s: i32| I24::new_unchecked(s.clamp(i24::MIN.inner(), i24::MAX.inner()));
        let kick_gain = i32::from(self.gains[Voice::Kick as usize]) << 2;
        const CHUNK: usize = 128;
        for (out, key) in out.chunks_mut(CHUNK).zip(key.chunks_mut(CHUNK)) {
            let mut sum = [0_i32; CHUNK];
            let kick_frames = sum.iter_mut().zip(key.iter_mut());
            if !self.mix_raw_stem(Voice::Kick, kick_frames, |(total, key), pcm| {
                *key = q23(i32::from(pcm) * kick_gain);
                *total = BassDrum::parallel_drive(pcm) * kick_gain;
            }) {
                key.fill(I24::default());
            }
            for (&voice, trim) in Voice::ALL[1..].iter().zip(trims) {
                let gain = i32::from(self.gains[voice as usize]) * i32::from(trim);
                self.mix_raw_stem(voice, sum[..out.len()].iter_mut(), |total, pcm| {
                    *total += (i32::from(pcm) * gain) >> 6;
                });
            }
            for (out, s) in out.iter_mut().zip(sum) {
                *out = q23(s);
            }
        }
    }

    /// Advance all six voices one frame and return dry PCM in [`Voice::ALL`] order.
    #[inline]
    pub fn next_voices(&mut self) -> [i16; 6] {
        self.opened_this_frame = false;
        let pcm = [
            self.kick.next_frame(),
            self.snare.next_frame(),
            self.clap.next_frame(),
            self.closed_hat.next_frame(),
            self.open_hat.next_frame(),
            self.ride.next_frame(),
        ];
        core::array::from_fn(|i| scale(pcm[i], self.gains[i]))
    }

    /// Render only the mono mix, using the same gain as signal outlet zero.
    #[inline]
    pub fn next_mix_frame<S: FromSample<i32>>(&mut self) -> S {
        mix(&self.next_voices())
    }

    fn render<S: FromSample<i32>>(&mut self, outputs: &mut [&mut [S]], frames: Range<usize>) {
        let (mixed, stems) = outputs.split_at_mut(1);
        for frame in frames {
            let voices = self.next_voices();
            mixed[0][frame] = mix(&voices);
            for (pcm, stem) in voices.into_iter().zip(stems.iter_mut()) {
                stem[frame] = S::from_sample_(i32::from(pcm) << 16);
            }
        }
    }
}

#[inline]
#[allow(
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    reason = "A PCM16 sample times a seven-bit gain fits i32; clamp before narrowing."
)]
fn scale(pcm: i16, gain: u8) -> i16 {
    ((i32::from(pcm) * i32::from(gain)) >> 6).clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16
}

#[inline]
fn mix<S: FromSample<i32>>(voices: &[i16; 6]) -> S {
    let sum: i32 = voices.iter().copied().map(i32::from).sum();
    S::from_sample_(sum.saturating_mul(1 << 16))
}

impl<S: FromSample<i32>> Process<Voice, S> for Tr909<'_> {
    fn inlets(&self) -> &[Port] {
        &[Port::Message]
    }

    fn outlets(&self) -> &[Port] {
        &[Port::Signal; 7]
    }

    fn process(&mut self, cx: &mut ProcessContext<'_, '_, Voice, S>) {
        let mut start = 0;
        for event in cx.events {
            self.render(cx.outputs, start..event.frame);
            self.trigger(event.message);
            start = event.frame;
        }
        self.render(cx.outputs, start..cx.frames);
    }
}

// Each modeled voice can also occupy a graph node on its own. A unit message
// strikes it; the kit calls the same trigger and render methods for its stems.
macro_rules! impl_drum_process {
    ($($voice:ty),+) => {$(
        impl<S: FromSample<i16>> Process<(), S> for $voice {
            fn inlets(&self) -> &[Port] { &[Port::Message] }
            fn outlets(&self) -> &[Port] { &[Port::Signal] }

            fn process(&mut self, cx: &mut ProcessContext<'_, '_, (), S>) {
                let output = &mut cx.outputs[0];
                let mut start = 0;
                for event in cx.events {
                    for sample in &mut output[start..event.frame] {
                        *sample = S::from_sample_(self.next_frame());
                    }
                    self.trigger();
                    start = event.frame;
                }
                for sample in &mut output[start..cx.frames] {
                    *sample = S::from_sample_(self.next_frame());
                }
            }
        }
    )+};
}
impl_drum_process!(HandClap, BassDrum, SnareDrum);
