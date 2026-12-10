//! TB-303 panel values and their corresponding WaveGraph messages.

use crate::instrument::{EventBatch, Voice, push_control};
use wavegraph_303::{Destination, FactoryPreset, Message, Muffler, Parameter, Program, Waveform};

pub(super) mod envelope;
pub(super) mod presets;
pub(super) mod space;

/// A selected dial or switch on the 303 faceplate.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Control {
    Knob(Knob),
    Muffler,
    Waveform,
}

impl Control {
    pub(super) const PANEL: [Self; 10] = [
        Self::Knob(Knob::Tuning),
        Self::Knob(Knob::Cutoff),
        Self::Knob(Knob::Resonance),
        Self::Knob(Knob::EnvMod),
        Self::Knob(Knob::Decay),
        Self::Knob(Knob::Accent),
        Self::Knob(Knob::Attack),
        Self::Knob(Knob::Overdrive),
        Self::Muffler,
        Self::Waveform,
    ];
}

/// A recall request retained in panel snapshots, including when a scan is dropped.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct PresetSelection {
    pub(super) index: u8,
    revision: u32,
}

impl PresetSelection {
    pub(super) const FIRST: Self = Self {
        index: 0,
        revision: 0,
    };
    pub(super) const SECOND: Self = Self {
        index: 1,
        revision: 0,
    };

    pub(super) fn turn(&mut self, detents: i8) {
        if detents != 0 {
            self.index = presets::turn(self.index, detents);
            // A whole bank turn must still recall the sound after live edits.
            self.revision = self.revision.wrapping_add(1);
        }
    }
}

pub(super) const CC_SLIDE: u8 = 102;
pub(super) const CC_WAVE: u8 = Parameter::Waveform.cc();
// TB-03 delay time and feedback are sent only to the external instrument.
const DELAY_CCS: [u8; 2] = [18, 19];
// Each local control uses its instrument-defined slot. The remaining two
// slots latch CC18 and CC19 for the external delay.
pub(super) const VOICE_COUNT: usize = Parameter::Muffler as usize;
const _: () = assert!(VOICE_COUNT + 1 == Parameter::ALL.len());
pub(super) const AUTOMATION_COUNT: usize = VOICE_COUNT + DELAY_CCS.len();

pub(super) fn voice_ccs() -> impl Iterator<Item = u8> {
    Parameter::ALL[..VOICE_COUNT]
        .iter()
        .copied()
        .map(Parameter::cc)
}

pub(super) fn automation_ccs() -> impl Iterator<Item = u8> {
    voice_ccs().chain(DELAY_CCS)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Knob {
    Cutoff,
    Resonance,
    EnvMod,
    Decay,
    Tuning,
    Attack,
    Accent,
    Overdrive,
}

impl Knob {
    /// Storage order of the retained panel detents.
    const ALL: [Self; 8] = [
        Self::Cutoff,
        Self::Resonance,
        Self::EnvMod,
        Self::Decay,
        Self::Tuning,
        Self::Attack,
        Self::Accent,
        Self::Overdrive,
    ];

    pub(super) const fn parameter(self) -> Parameter {
        match self {
            Self::Cutoff => Parameter::Cutoff,
            Self::Resonance => Parameter::Resonance,
            Self::EnvMod => Parameter::EnvMod,
            Self::Decay => Parameter::Decay,
            Self::Tuning => Parameter::Tuning,
            Self::Attack => Parameter::Attack,
            Self::Accent => Parameter::Accent,
            Self::Overdrive => Parameter::Overdrive,
        }
    }

    /// The six original dials, then Attack and Overdrive on the row below.
    pub(super) const PANEL: [Self; 8] = [
        Self::Tuning,
        Self::Cutoff,
        Self::Resonance,
        Self::EnvMod,
        Self::Decay,
        Self::Accent,
        Self::Attack,
        Self::Overdrive,
    ];

    /// The four middle dials are wired to the numbered encoders in both 303 views.
    pub(super) fn direct() -> &'static [Self] {
        &Self::PANEL[1..5]
    }

    pub(super) const fn destination(self) -> Destination {
        match self {
            Self::Cutoff => Destination::Cutoff,
            Self::Resonance => Destination::Resonance,
            Self::EnvMod => Destination::EnvMod,
            Self::Decay => Destination::Decay,
            Self::Tuning => Destination::Pitch,
            Self::Attack => Destination::Attack,
            Self::Accent => Destination::Accent,
            Self::Overdrive => Destination::Overdrive,
        }
    }

    pub(super) fn from_destination(destination: Destination) -> Option<Self> {
        Some(match destination {
            Destination::Cutoff => Self::Cutoff,
            Destination::Resonance => Self::Resonance,
            Destination::EnvMod => Self::EnvMod,
            Destination::Decay => Self::Decay,
            Destination::Pitch => Self::Tuning,
            Destination::Attack => Self::Attack,
            Destination::Accent => Self::Accent,
            Destination::Overdrive => Self::Overdrive,
            _ => return None,
        })
    }

    pub(super) const fn limits(self) -> (u8, u8) {
        match self {
            Self::Cutoff => (0, 42),
            Self::Resonance | Self::Accent => (0, 100),
            Self::EnvMod => (0, 72),
            Self::Decay => (5, 200),
            Self::Tuning => (0, 240),
            Self::Attack => (0, 17),
            Self::Overdrive => (0, 36),
        }
    }

    pub(super) fn from_cc(cc: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.parameter().cc() == cc)
    }

    fn message(self, controls: &Controls) -> Message {
        let i = self as usize;
        if let Some(value) = controls.midi[i] {
            return midi_voice_value(self.parameter(), value);
        }
        let value = f32::from(controls.values[i]);
        match self {
            Self::Cutoff => Message::CutoffHz(f32::from(controls.cutoff_hz())),
            Self::Resonance => Message::Resonance(value / 100.0),
            Self::EnvMod => Message::EnvOctaves(value / 12.0),
            Self::Decay => Message::DecaySeconds(value / 100.0),
            Self::Tuning => Message::TuningSemitones(f32::from(controls.tuning_cents()) / 100.0),
            Self::Attack => Message::AttackSeconds(f32::from(controls.attack_us()) / 1_000_000.0),
            Self::Accent => Message::Accent(value / 100.0),
            Self::Overdrive => Message::Overdrive(value / 36.0),
        }
    }

    pub(super) fn name(self) -> &'static [u8; 9] {
        match self {
            Self::Cutoff => b"CUTOFF   ",
            Self::Resonance => b"RESONANCE",
            Self::EnvMod => b"ENVMOD   ",
            Self::Decay => b"DECAY    ",
            Self::Tuning => b"TUNING   ",
            Self::Attack => b"ATTACK   ",
            Self::Accent => b"ACCENT   ",
            Self::Overdrive => b"OVERDRIVE",
        }
    }
}

// Sixth-octave detents, from 62.5 Hz to 8 kHz. The default is 500 Hz.
const CUTOFF_HZ: [u16; 43] = [
    63, 70, 79, 88, 99, 111, 125, 140, 157, 177, 198, 223, 250, 281, 315, 354, 397, 445, 500, 561,
    630, 707, 794, 891, 1000, 1122, 1260, 1414, 1587, 1782, 2000, 2245, 2520, 2828, 3175, 3564,
    4000, 4490, 5040, 5657, 6350, 7127, 8000,
];

/// Closest panel detent for a cutoff set between detents by the sequencer.
pub(super) fn cutoff_detent(hz: u16) -> u8 {
    nearest(&CUTOFF_HZ, hz)
}

// The factory bank is compiled into panel snapshots. Check that each cutoff
// and attack setting has an exact knob position.
#[allow(
    clippy::panic,
    reason = "Factory bank validation during constant evaluation."
)]
const fn factory_detent(table: &[u16], value: u16) -> u8 {
    let mut step = 0u8;
    while (step as usize) < table.len() {
        if table[step as usize] == value {
            return step;
        }
        step = step.saturating_add(1);
    }
    panic!("factory setting has no matching panel detent");
}

fn nearest(table: &[u16], value: u16) -> u8 {
    let upper = table
        .partition_point(|&point| point < value)
        .min(table.len().saturating_sub(1));
    let lower = upper.saturating_sub(1);
    let index = if value.abs_diff(table[lower]) < value.abs_diff(table[upper]) {
        lower
    } else {
        upper
    };
    u8::try_from(index).expect("at most 128 entries")
}

// Finer steps around the stock 1.5 ms attack, then out to 60 ms.
const ATTACK_US: [u16; 18] = [
    0, 250, 500, 750, 1000, 1500, 2000, 3000, 4000, 6000, 8000, 10_000, 15_000, 20_000, 30_000,
    40_000, 50_000, 60_000,
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Controls {
    values: [u8; 8],
    midi: [Option<u8>; 8],
    pub(super) slide: bool,
    pub(super) muffler: Muffler,
    pub(super) last: Knob,
}

impl Controls {
    pub(super) const INITIAL: Self = Self {
        // 500 Hz, 50% resonance, 24 semitones, 600 ms, concert pitch, 1.5 ms, 50% accent, OD off.
        values: [18, 50, 24, 60, 120, 5, 50, 0],
        midi: [None; 8],
        slide: false,
        muffler: Muffler::Off,
        last: Knob::Cutoff,
    };

    const fn from_preset(preset: FactoryPreset) -> Self {
        let p = preset.patch();
        Self {
            values: [
                factory_detent(&CUTOFF_HZ, p.cutoff_hz),
                p.resonance,
                p.env_semitones,
                p.decay,
                120,
                factory_detent(&ATTACK_US, p.attack_us),
                p.accent,
                p.overdrive,
            ],
            muffler: p.muffler,
            ..Self::INITIAL
        }
    }

    /// Hand the three automated controls back to their retained panel settings.
    #[cfg(test)]
    pub(super) fn automation_reset(self) -> [Message; 3] {
        [Knob::Cutoff, Knob::Resonance, Knob::Overdrive].map(|knob| knob.message(&self))
    }

    #[allow(
        clippy::arithmetic_side_effects,
        reason = "A seven-bit value scaled to the panel range fits u16."
    )]
    pub(super) fn set_midi(&mut self, cc: u8, value: u8, voice: &mut Voice) {
        if cc == CC_SLIDE {
            self.slide = value >= 64;
        } else if cc == CC_WAVE {
            voice.waveform = u8::from(value >= 64);
        } else if let Some(knob) = Knob::from_cc(cc) {
            let (lo, hi) = knob.limits();
            self.values[knob as usize] = match knob {
                Knob::Cutoff => cutoff_detent(Parameter::MIDI_CUTOFF[usize::from(value)]),
                Knob::Attack => nearest(
                    &ATTACK_US,
                    u16::try_from(u32::from(value) * 60_000 / 127).expect("attack range"),
                ),
                _ => lo.saturating_add(
                    u8::try_from((u16::from(hi - lo) * u16::from(value) + 63) / 127)
                        .expect("panel detent"),
                ),
            };
            self.midi[knob as usize] = Some(value);
        }
    }

    /// MIDI value nearest to the retained panel setting when a clip releases this control.
    #[allow(
        clippy::arithmetic_side_effects,
        reason = "Panel detents and controller ranges are bounded."
    )]
    pub(super) fn midi_value(self, cc: u8, voice: Voice) -> Option<u8> {
        if cc == CC_WAVE {
            return Some(if voice.waveform == 0 { 0 } else { 127 });
        }
        let knob = Knob::from_cc(cc)?;
        if let Some(v) = self.midi[knob as usize] {
            return Some(v);
        }
        let detent = self.detent(knob);
        let (lo, hi) = knob.limits();
        Some(match knob {
            Knob::Cutoff => nearest(&Parameter::MIDI_CUTOFF, self.cutoff_hz()),
            Knob::Attack => u8::try_from((u32::from(self.attack_us()) * 127 + 30_000) / 60_000)
                .expect("7-bit attack"),
            Knob::Tuning if detent <= 120 => {
                u8::try_from((u16::from(detent) * 64 + 60) / 120).expect("negative tuning")
            }
            Knob::Tuning => {
                64 + u8::try_from((u16::from(detent - 120) * 63 + 60) / 120)
                    .expect("positive tuning")
            }
            _ => {
                let range = u16::from(hi - lo);
                u8::try_from((u16::from(detent - lo) * 127 + range / 2) / range)
                    .expect("7-bit controller")
            }
        })
    }

    pub(super) fn restore(self, cc: u8, voice: Voice) -> Option<Message> {
        if cc == CC_WAVE {
            return Some(Message::Waveform(voice.bass_waveform()));
        }
        Some(Knob::from_cc(cc)?.message(&self))
    }

    pub(super) fn detent(self, knob: Knob) -> u8 {
        self.values[knob as usize]
    }

    pub(super) fn turn_muffler(&mut self, detents: i8) {
        let position = (self.muffler as u8).saturating_add_signed(detents);
        self.muffler = match position {
            0 => Muffler::Off,
            1 => Muffler::One,
            _ => Muffler::Two,
        };
    }

    pub(super) fn muffler_label(self) -> &'static str {
        match self.muffler {
            Muffler::Off => "OFF",
            Muffler::One => "1",
            Muffler::Two => "2",
        }
    }

    #[cfg(test)]
    pub(super) fn turn_knobs(&mut self, detents: [i8; 4]) {
        for (&knob, delta) in Knob::direct().iter().zip(detents) {
            self.turn(knob, delta);
        }
    }

    pub(super) fn turn(&mut self, knob: Knob, detents: i8) {
        if detents == 0 {
            return;
        }
        self.midi[knob as usize] = None;
        let (min, max) = knob.limits();
        let value = &mut self.values[knob as usize];
        *value = value.saturating_add_signed(detents).clamp(min, max);
        self.last = knob;
    }

    fn cutoff_hz(self) -> u16 {
        CUTOFF_HZ[usize::from(self.values[Knob::Cutoff as usize])]
    }

    fn attack_us(self) -> u16 {
        ATTACK_US[usize::from(self.values[Knob::Attack as usize])]
    }

    fn tuning_cents(self) -> i16 {
        let step = i16::from(self.values[Knob::Tuning as usize]);
        step.saturating_sub(120).saturating_mul(10)
    }

    pub(super) fn readout(self, knob: Knob) -> (&'static [u8], i32, &'static [u8]) {
        let value = i32::from(self.detent(knob));
        let (number, units): (_, &[u8; 5]) = match knob {
            Knob::Cutoff => (i32::from(self.cutoff_hz()), b"HZ   "),
            Knob::Resonance | Knob::Accent => (value, b"PCT  "),
            Knob::EnvMod => (value, b"ST   "),
            Knob::Decay => (value.saturating_mul(10), b"MS   "),
            Knob::Tuning => (i32::from(self.tuning_cents()), b"CENTS"),
            Knob::Attack => {
                let us = self.attack_us();
                if us.is_multiple_of(1000) {
                    (i32::from(us / 1000), b"MS   ")
                } else {
                    (i32::from(us), b"US   ")
                }
            }
            Knob::Overdrive => (value.saturating_mul(100).saturating_add(18) / 36, b"PCT  "),
        };
        (knob.name(), number, units)
    }

    /// Expand the compact encoder and MIDI values at their original precision.
    pub(super) fn program(self, voice: Voice) -> Program {
        let mut program = Program {
            waveform: voice.bass_waveform(),
            muffler: self.muffler,
            ..Program::default()
        };
        for knob in Knob::ALL {
            program.set(knob.message(&self));
        }
        program
    }

    pub(super) fn events(self, previous: Self, voice: Voice, old_voice: Voice) -> EventBatch {
        let mut batch = EventBatch::new();
        if self.values != previous.values || self.midi != previous.midi {
            for knob in Knob::ALL {
                let i = knob as usize;
                if self.values[i] == previous.values[i] && self.midi[i] == previous.midi[i] {
                    continue;
                }
                let message = knob.message(&self);
                push_control(&mut batch, message);
            }
        }
        if self.muffler != previous.muffler {
            push_control(&mut batch, Message::Muffler(self.muffler));
        }
        if voice.waveform != old_voice.waveform {
            push_control(&mut batch, Message::Waveform(voice.bass_waveform()));
        }
        let before = old_voice.sounding();
        let next = voice.sounding();
        if before != next || voice.gate.phrase != old_voice.gate.phrase {
            let message = match (before, next) {
                (_, Some(note)) => Message::NoteOn {
                    note: note.number,
                    accent: note.velocity >= 100,
                    slide: self.slide
                        || (before.is_some() && voice.gate.phrase == old_voice.gate.phrase),
                },
                (Some(old), None) => Message::NoteOff(old.number),
                (None, None) => return batch,
            };
            push_control(&mut batch, message);
        }
        batch
    }
}

impl Voice {
    fn bass_waveform(self) -> Waveform {
        if self.waveform == 0 {
            Waveform::Sawtooth
        } else {
            Waveform::Square
        }
    }
}

/// Translate the TB-03 voice controls at the graph boundary.
pub(super) fn midi_parameter(cc: u8, value: u8) -> Option<Message> {
    let parameter = Parameter::from_cc(cc)?;
    // CC18 controls delay time on the external TB-03.
    (parameter != Parameter::Muffler).then(|| midi_voice_value(parameter, value))
}

fn midi_voice_value(parameter: Parameter, value: u8) -> Message {
    match parameter {
        // Preserve the FM-1's original rounded semitone multiplier.
        Parameter::Tuning => Message::TuningSemitones(
            (f32::from(value) - 64.0) * (12.0 / if value < 64 { 64.0 } else { 63.0 }),
        ),
        _ => parameter.message(value),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automation_uses_the_same_cutoff_scale_as_the_encoder() {
        for (detent, hz) in CUTOFF_HZ.into_iter().enumerate() {
            assert_eq!(usize::from(cutoff_detent(hz)), detent);
        }
        assert_eq!(cutoff_detent(0), 0);
        assert_eq!(cutoff_detent(u16::MAX), 42);
        assert_eq!(
            cutoff_detent(316),
            presets::PRESETS[0].controls.detent(Knob::Cutoff)
        );
    }
}
