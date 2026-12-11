use crate::{Muffler, VoiceParams, overdrive::Overdrive, voice::Voice};
use wavegraph_core::{Port, Process, ProcessContext};
use wavegraph_sample::I24;

/// Oscillator shapes on the 303's waveform switch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Waveform {
    /// Rising sawtooth.
    Sawtooth,
    /// Pulse wave using the duty cycle in [`VoiceParams::pulse_width`].
    Square,
}

/// Destination of a bipolar modulation message. The stored panel settings remain
/// the center of the sweep, including when automation changes them mid-note.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Destination {
    /// Oscillator pitch, up to two semitones either side of the tuned pitch.
    Pitch,
    /// Filter cutoff, up to three octaves either side of the base cutoff.
    Cutoff,
    /// Filter resonance.
    Resonance,
    /// Filter envelope depth.
    EnvMod,
    /// Filter envelope decay time.
    Decay,
    /// VCA attack time.
    Attack,
    /// Accent amount.
    Accent,
    /// Drive into the ladder filter.
    FilterDrive,
    /// Post-VCA overdrive, independent of the oscillator's filter input gain.
    Overdrive,
}

impl Destination {
    /// Borrow the stored voice settings unless this destination needs an edited copy.
    #[inline(never)]
    fn apply<'a>(
        self,
        stored: &'a VoiceParams,
        effective: &'a mut Option<VoiceParams>,
        overdrive: &mut f32,
        amount: f32,
    ) -> &'a VoiceParams {
        if self == Self::Overdrive {
            *overdrive = (*overdrive + amount).clamp(0.0, 1.0);
            return stored;
        }
        let p = effective.insert(*stored);
        match self {
            Self::Pitch => p.tuning_st += 2.0 * amount,
            Self::Cutoff => {
                p.cutoff_hz =
                    (p.cutoff_hz * crate::dsp::fast_exp2(3.0 * amount)).clamp(62.0, 8000.0)
            }
            Self::Resonance => p.resonance = (p.resonance + amount).clamp(0.0, 1.0),
            Self::EnvMod => p.env_oct = (p.env_oct + 6.0 * amount).clamp(0.0, 6.0),
            Self::Decay => p.decay_s = (p.decay_s + 1.95 * amount).clamp(0.05, 2.0),
            Self::Attack => p.attack_s = (p.attack_s + 0.060 * amount).clamp(0.0, 0.060),
            Self::Accent => p.accent = (p.accent + amount).clamp(0.0, 1.0),
            Self::FilterDrive => {
                p.filter_drive_db = (p.filter_drive_db + 36.0 * amount).clamp(0.0, 36.0)
            }
            Self::Overdrive => {}
        }
        p
    }
}

/// Notes and panel changes for the 303's message inlet.
/// Out-of-range notes and controls are ignored.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Message {
    /// Open the gate on a MIDI note in 0..=127.
    NoteOn {
        /// MIDI note number.
        note: u8,
        /// Trigger the accent circuit.
        accent: bool,
        /// Glide from an open gate, carrying the envelopes across the change.
        slide: bool,
    },
    /// Release the gate if the held note has this MIDI note number.
    NoteOff(u8),
    /// Set the filter cutoff in Hz (positive and finite).
    CutoffHz(f32),
    /// Set the filter resonance in 0..=1.
    Resonance(f32),
    /// Set the filter envelope depth in octaves (finite).
    EnvOctaves(f32),
    /// Set the unaccented envelope decay in seconds (nonnegative and finite).
    DecaySeconds(f32),
    /// Set the VCA attack time constant in seconds (nonnegative and finite).
    AttackSeconds(f32),
    /// Set the oscillator gain into the resonant filter, in dB (0..=36).
    FilterDriveDb(f32),
    /// Select bass-preserving clipping after the VCA and before the overdrive.
    Muffler(Muffler),
    /// Set the compact post-VCA overdrive amount in 0..=1.
    /// Zero returns to exact dry bypass after a short crossfade. This is an
    /// approximation, independent of [`Self::FilterDriveDb`]'s filter input gain.
    Overdrive(f32),
    /// Set the accent amount in 0..=1.
    Accent(f32),
    /// Set the tuning offset in semitones (finite).
    TuningSemitones(f32),
    /// Replace the current modulation with a bipolar offset in -1..=1.
    /// Zero bypasses modulation on all destinations.
    Modulate(Destination, f32),
    /// Select the oscillator shape using the voice's existing crossfade.
    Waveform(Waveform),
    /// Reset the voice at a transport discontinuity, retaining the panel settings.
    Reset,
}

impl Message {
    /// Strike a MIDI note with WaveGraph's 303 velocity-to-accent convention.
    #[must_use]
    pub const fn note_on(note: wavegraph_core::midi::Note, slide: bool) -> Self {
        Self::NoteOn {
            note: note.number,
            accent: note.velocity >= 100,
            slide,
        }
    }

    pub(crate) fn is_valid(self) -> bool {
        match self {
            Self::NoteOn { note, .. } | Self::NoteOff(note) => note <= 127,
            Self::CutoffHz(hz) => hz.is_finite() && hz > 0.0,
            Self::Resonance(v) | Self::Accent(v) | Self::Overdrive(v) => (0.0..=1.0).contains(&v),
            Self::EnvOctaves(v) | Self::TuningSemitones(v) => v.is_finite(),
            Self::DecaySeconds(s) | Self::AttackSeconds(s) => s.is_finite() && s >= 0.0,
            Self::FilterDriveDb(db) => (0.0..=36.0).contains(&db),
            Self::Modulate(_, v) => (-1.0..=1.0).contains(&v),
            Self::Waveform(_) | Self::Muffler(_) | Self::Reset => true,
        }
    }
}

/// A monophonic 303 instrument with one message inlet and one signal outlet.
/// The outlet supports native `f32` and signed 24-bit PCM ([`I24`]).
///
/// The [diode ladder filter](crate#diode-ladder-filter) walkthrough traces
/// the original filter circuit through its four poles to the per-sample update.
#[derive(Debug)]
pub struct Tb303 {
    /// Panel settings and voice calibration. Send [`Message`]s to move panel
    /// controls at a particular frame during playback.
    pub params: VoiceParams,
    modulation: (Destination, f32),
    voice: Voice,
    held_note: Option<u8>,
    last_cycle_start: Option<usize>,
    suspend_idle: bool,
    output_gain: f32,
    overdrive_amount: f32,
    muffler: crate::muffler::Stage,
    overdrive: Overdrive,
}

impl Tb303 {
    /// Create a silent instrument for the host's physical sample rate in Hz.
    #[must_use]
    pub fn new(sample_rate: f32) -> Self {
        Self {
            params: VoiceParams::default(),
            modulation: (Destination::Pitch, 0.0),
            voice: Voice::new(sample_rate),
            held_note: None,
            last_cycle_start: None,
            suspend_idle: false,
            output_gain: 1.0,
            overdrive_amount: 0.0,
            muffler: crate::muffler::Stage::new(sample_rate),
            overdrive: Overdrive::new(sample_rate),
        }
    }

    /// Apply a note or control change at the current frame, without advancing time.
    pub fn apply(&mut self, message: Message) {
        if !message.is_valid() {
            return;
        }
        match message {
            Message::NoteOn {
                note,
                accent,
                slide,
            } => {
                self.voice.note_on(note, accent, slide);
                self.held_note = Some(note);
            }
            Message::NoteOff(note) if self.held_note == Some(note) => {
                self.voice.note_off();
                self.held_note = None;
            }
            Message::CutoffHz(hz) => self.params.cutoff_hz = hz,
            Message::Resonance(value) => self.params.resonance = value,
            Message::EnvOctaves(octaves) => self.params.env_oct = octaves,
            Message::DecaySeconds(seconds) => self.params.decay_s = seconds,
            Message::AttackSeconds(seconds) => self.params.attack_s = seconds,
            Message::FilterDriveDb(db) => self.params.filter_drive_db = db,
            Message::Muffler(mode) => self.muffler.select(mode),
            Message::Overdrive(amount) => self.overdrive_amount = amount,
            Message::Accent(value) => self.params.accent = value,
            Message::TuningSemitones(semitones) => self.params.tuning_st = semitones,
            Message::Modulate(target, value) => self.modulation = (target, value),
            Message::Waveform(shape) => self.params.waveform = shape,
            Message::Reset => {
                self.voice.reset();
                self.muffler.reset();
                self.overdrive.reset();
                self.held_note = None;
            }
            _ => {}
        }
    }

    /// Use the cheaper saturation curves at the stock stage drive of 0.75.
    /// The [diode ladder filter](crate#diode-ladder-filter) keeps the same
    /// four integrators and two updates per output sample. Changing the
    /// stage drive selects the direct curves and preserves the filter state.
    #[must_use]
    pub fn with_compact_ladder(mut self) -> Self {
        self.voice.use_compact_ladder();
        self
    }

    /// Let the oscillator and ladder sleep once the released VCA is below the Q23 floor.
    /// The accent circuit continues to discharge between notes.
    #[must_use]
    pub fn with_idle_suspension(mut self) -> Self {
        self.suspend_idle = true;
        self
    }

    /// Attenuate the voice after its filter, Muffler and overdrive, before output conversion.
    ///
    /// The default gain is `1.0`. A smaller gain reserves mixing headroom and
    /// avoids clipping a hot resonant voice at the [`I24`] rails; it leaves the
    /// filter drive and post-VCA overdrive unchanged. The same gain applies to
    /// native `f32` output. A gain of `0.0` mutes the output while the voice runs.
    ///
    /// # Panics
    /// Panics if `gain` is not finite or is outside `0.0..=1.0`.
    #[must_use]
    pub fn with_output_gain(mut self, gain: f32) -> Self {
        assert!(
            (0.0..=1.0).contains(&gain),
            "303 output gain must be finite and in 0.0..=1.0"
        );
        self.output_gain = gain;
        self
    }

    /// Selected Muffler position, including during a switch crossfade.
    #[must_use]
    pub fn muffler(&self) -> Muffler {
        self.muffler.mode
    }

    /// Stored post-VCA overdrive amount, before any modulation offset.
    #[must_use]
    pub fn overdrive(&self) -> f32 {
        self.overdrive_amount
    }

    /// Zero-based frame of the last oscillator wrap in the most recent process block,
    /// or `None` if the oscillator did not wrap.
    /// A scope can trigger here while displaying the filtered signal, including during slides.
    #[must_use]
    pub fn last_cycle_start(&self) -> Option<usize> {
        self.last_cycle_start
    }

    /// Fill a mono block with floating-point samples. To schedule changes within
    /// a block, use the WaveGraph [`Process`] implementation.
    pub fn render(&mut self, output: &mut [f32]) {
        self.process_block(output, &mut [], &[]);
    }

    // SAFETY: the FM-1 linker places .data in executable SRAM and startup copies it before use.
    #[cfg_attr(
        all(target_os = "none", feature = "fm1-ram-code"),
        allow(unsafe_code),
        unsafe(link_section = ".data.wavegraph_audio")
    )]
    #[allow(
        clippy::arithmetic_side_effects,
        reason = "The span offset never exceeds the valid output slice length."
    )]
    fn render_span<S: OutputSample>(&mut self, output: &mut [S], clean: &mut [S], start: usize) {
        if output.is_empty() {
            return;
        }
        let mut effective;
        let mut overdrive = self.overdrive_amount;
        let (target, amount) = self.modulation;
        let params = if amount == 0.0 {
            &self.params
        } else {
            effective = None;
            target.apply(&self.params, &mut effective, &mut overdrive, amount)
        };
        self.overdrive.set_amount(overdrive);
        let gain = self.output_gain;
        let voice_sleeping = self.suspend_idle && self.voice.skip_silence(params, output.len());
        if voice_sleeping {
            self.render_silence(output, clean);
            return;
        }
        let mut tap = clean.iter_mut();
        if let Some(frame) = self.voice.render_with(params, output, |dst, x| {
            let x = self.muffler.sample(x);
            if let Some(sample) = tap.next() {
                S::write(sample, x * gain);
            }
            S::write(dst, self.overdrive.sample(x) * gain);
        }) {
            self.last_cycle_start = start.checked_add(frame);
        }
    }

    /// Render the driven voice and its post-Muffler, pre-overdrive signal into equally sized
    /// Q23 buffers. Both taps share one oscillator, envelope and output gain.
    /// Events have the same sample offsets as on the normal message inlet.
    ///
    /// # Panics
    /// Panics if the lengths differ or event offsets are outside the block or out of order.
    pub fn process_with_clean_tap(
        &mut self,
        driven: &mut [I24],
        clean: &mut [I24],
        events: &[wavegraph_core::Event<Message>],
    ) {
        assert_eq!(driven.len(), clean.len());
        self.process_block(driven, clean, events);
    }

    fn process_block<S: OutputSample>(
        &mut self,
        output: &mut [S],
        mut clean: &mut [S],
        events: &[wavegraph_core::Event<Message>],
    ) {
        self.last_cycle_start = None;
        let mut start = 0;
        for event in events {
            let span = &mut output[start..event.frame];
            let (tap, rest) = clean.split_at_mut(span.len().min(clean.len()));
            self.render_span(span, tap, start);
            clean = rest;
            self.apply(event.message);
            start = event.frame;
        }
        self.render_span(&mut output[start..], clean, start);
    }

    // Keep the released overdrive's tail loop in cached flash. Duplicating its
    // inlined sample operation here must not consume the active renderer's SRAM.
    #[inline(never)]
    fn render_silence<S: OutputSample>(&mut self, output: &mut [S], clean: &mut [S]) {
        if !self.muffler.bypassed() && !self.muffler.skip_silence(output.len()) {
            let mut tap = clean.iter_mut();
            for sample in output {
                let dry = self.muffler.sample(0.0);
                if let Some(clean) = tap.next() {
                    S::write(clean, dry * self.output_gain);
                }
                S::write(sample, self.overdrive.sample(dry) * self.output_gain);
            }
            return;
        }
        for sample in clean {
            S::write(sample, 0.0);
        }
        let sleeping = self.overdrive.skip_silence(output.len());
        for sample in output {
            let value = if sleeping {
                0.0
            } else {
                self.overdrive.sample(0.0)
            };
            S::write(sample, value * self.output_gain);
        }
    }
}

macro_rules! impl_process {
    ($sample:ty) => {
        impl Process<Message, $sample> for Tb303 {
            fn inlets(&self) -> &[Port] {
                &[Port::Message]
            }

            fn outlets(&self) -> &[Port] {
                &[Port::Signal]
            }

            fn process(&mut self, cx: &mut ProcessContext<'_, '_, Message, $sample>) {
                self.process_block(cx.outputs[0], &mut [], cx.events);
            }
        }
    };
}

impl_process!(f32);
impl_process!(I24);

trait OutputSample {
    fn write(&mut self, sample: f32);
}

impl OutputSample for f32 {
    #[inline(always)]
    fn write(&mut self, sample: f32) {
        *self = sample;
    }
}

impl OutputSample for I24 {
    #[inline(always)]
    fn write(&mut self, sample: f32) {
        *self = I24::from_pcm_f32(sample * 8_388_608.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overdrive_modulation_borrows_the_stored_voice_settings() {
        let stored = VoiceParams::default();
        let mut effective = None;
        let mut overdrive = 0.5;
        let params = Destination::Overdrive.apply(&stored, &mut effective, &mut overdrive, 0.25);

        assert!(core::ptr::eq(params, &stored));
        assert!(effective.is_none());
        assert_eq!(overdrive, 0.75);
    }
}
