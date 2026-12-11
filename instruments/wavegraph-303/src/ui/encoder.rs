//! The compact 303 faceplate and its physical encoder scales.
//!
//! [`Knob::PANEL`] gives the printed order. Its four middle dials, Cutoff,
//! Resonance, Env Mod, and Decay, are directly bound to the numbered
//! encoders. [`Knob::ALL`] gives the storage order of the eight settings.
//! Each [`Cell`] carries the binding beside the geometry so labels, pointers,
//! and encoder input agree on which knob occupies the tile.
//!
//! # From a detent to a native voice setting
//!
//! [`Knob::turn`] adds a signed number of encoder clicks and stops at the
//! ends. [`Knob::message`] then converts the resulting integer position.
//!
//! | Knob | Physical scale |
//! | --- | --- |
//! | Cutoff | 43 frequencies from 63 to 8000 Hz, roughly one sixth of an octave per click. See [`super::cutoff::ENCODER_HZ`]. |
//! | Resonance and Accent | 0 to 100%, one percentage point per click. |
//! | Env Mod | 0 to 72 semitones, converted to octaves. |
//! | Decay | 50 to 2000 ms, in 10 ms steps. |
//! | Tuning | -1200 to +1200 cents, in 10 cent steps, with concert pitch at detent 120. |
//! | Attack | 18 entries in [`ATTACK_US`], from zero to 60 ms, including 1.5 ms. |
//! | Overdrive | 0 to 36, divided by 36 for the drive amount. |
//!
//! [`Knob::from_message`] recovers the closest detent when a performer takes
//! over a knob set by a preset or automation. [`Knob::indication`] draws
//! the retained detent and, when supplied, a separate marker for the
//! seven-bit automation value. Reading the two pointers leaves ownership
//! and the sounding control alone.

use crate::{Destination, Message, Parameter};
use wavegraph_ui::{Dial, DialColors, Point, dial_pointer};

/// Width of a stock dial cell on the 240-pixel panel.
pub const CELL_WIDTH: u16 = 40;
/// Height of a cell including its legend.
pub const CELL_HEIGHT: u16 = 31;
/// The overdrive dial uses the wider cell beside the muffler switch.
pub const DRIVE_WIDTH: u16 = 56;

/// Attack positions in microseconds, with fine steps around the stock 1.5 ms attack.
pub const ATTACK_US: [u16; 18] = [
    0, 250, 500, 750, 1000, 1500, 2000, 3000, 4000, 6000, 8000, 10_000, 15_000, 20_000, 30_000,
    40_000, 50_000, 60_000,
];

/// One tile, relative to the first row of dials.
#[derive(Clone, Copy, Debug)]
pub struct Cell {
    /// Control drawn in this tile.
    pub knob: Knob,
    /// Left of the tile.
    pub x: u16,
    /// Top of the tile.
    pub y: u16,
    /// Width including its legend.
    pub width: u16,
    /// Index of the directly mapped encoder, when present.
    pub encoder: Option<usize>,
}

impl Cell {
    /// Center of the dial cap within the tile.
    #[must_use]
    pub fn center(self) -> Point {
        Point::new(i32::from(self.width / 2), 11)
    }
}

/// Walk the authored encoder faceplate in screen order.
pub fn cells() -> impl Iterator<Item = Cell> {
    (0u16..).zip(Knob::PANEL).map(|(i, knob)| Cell {
        knob,
        x: CELL_WIDTH.saturating_mul(i % 6),
        y: if i < 6 { 0 } else { CELL_HEIGHT + 1 },
        width: if knob == Knob::Overdrive {
            DRIVE_WIDTH
        } else {
            CELL_WIDTH
        },
        encoder: i.checked_sub(1).filter(|&index| index < 4).map(usize::from),
    })
}

/// The cap follows the retained control. A separate marker follows clip playback.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Indication {
    /// Pointer offset from the cap center.
    pub pointer: Point,
    /// Top-left of the automation marker, relative to that center.
    pub marker: Option<Point>,
}

impl Indication {
    /// The encoder presentation uses a one-pixel logical scale. Hosts supply
    /// the colors after applying focus, shading, and display quantization.
    #[must_use]
    pub fn dial<C>(self, center: Point, colors: DialColors<C>) -> Dial<C> {
        Dial {
            center,
            scale: 1,
            pointer: self.pointer,
            colors,
        }
    }
}

/// A rotary control on the 303 encoder faceplate.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Knob {
    /// Filter cutoff.
    Cutoff,
    /// Filter resonance.
    Resonance,
    /// Filter envelope depth.
    EnvMod,
    /// Filter envelope decay.
    Decay,
    /// Oscillator tuning.
    Tuning,
    /// Amplitude envelope attack.
    Attack,
    /// Accent amount.
    Accent,
    /// Post-VCA drive.
    Overdrive,
}

impl Knob {
    /// Storage order of the retained panel detents.
    pub const ALL: [Self; 8] = [
        Self::Cutoff,
        Self::Resonance,
        Self::EnvMod,
        Self::Decay,
        Self::Tuning,
        Self::Attack,
        Self::Accent,
        Self::Overdrive,
    ];

    /// Parameter edited by this dial.
    #[must_use]
    pub const fn parameter(self) -> Parameter {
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
    pub const PANEL: [Self; 8] = [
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
    #[must_use]
    pub fn direct() -> &'static [Self] {
        &Self::PANEL[1..5]
    }

    /// Modulation destination associated with this dial.
    #[must_use]
    pub const fn destination(self) -> Destination {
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

    /// Dial associated with a modulation destination, if present.
    #[must_use]
    pub fn from_destination(destination: Destination) -> Option<Self> {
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

    /// Inclusive bounds in encoder detents.
    #[must_use]
    pub const fn limits(self) -> (u8, u8) {
        match self {
            Self::Cutoff => (0, 42),
            Self::Resonance => (0, super::resonance::MAX_PERCENT),
            Self::Accent => (0, 100),
            Self::EnvMod => (0, 72),
            Self::Decay => (5, 200),
            Self::Tuning => (0, 240),
            Self::Attack => (0, 17),
            Self::Overdrive => (0, 36),
        }
    }

    /// Apply a batch of physical encoder detents to the retained position.
    #[must_use]
    pub fn turn(self, current: u8, delta: i8) -> u8 {
        let (min, max) = self.limits();
        current.saturating_add_signed(delta).clamp(min, max)
    }

    /// Native DSP setting for a physical encoder position.
    #[must_use]
    pub fn message(self, detent: u8) -> Message {
        let (lo, hi) = self.limits();
        let detent = detent.clamp(lo, hi);
        let value = f32::from(detent);
        match self {
            Self::Cutoff => super::cutoff::Change::from_encoder(detent).message(),
            Self::Resonance => super::resonance::from_encoder(detent),
            Self::EnvMod => Message::EnvOctaves(value / 12.0),
            Self::Decay => Message::DecaySeconds(value / 100.0),
            Self::Tuning => {
                let cents = i16::from(detent).saturating_sub(120).saturating_mul(10);
                Message::TuningSemitones(f32::from(cents) / 100.0)
            }
            Self::Attack => {
                Message::AttackSeconds(f32::from(ATTACK_US[usize::from(detent)]) / 1_000_000.0)
            }
            Self::Accent => Message::Accent(value / 100.0),
            Self::Overdrive => Message::Overdrive(value / 36.0),
        }
    }

    /// Locate a valid sounding control on its physical encoder scale. This
    /// lets the first detent after a preset or clip change start at that value.
    #[must_use]
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "Only valid rotary controls reach these conversions. An encoder position fits u8, and Hz and microseconds fit u16."
    )]
    pub fn from_message(message: Message) -> Option<(Self, u8)> {
        if !message.is_valid() {
            return None;
        }
        let (knob, position) = match message {
            Message::CutoffHz(hz) => {
                return Some((
                    Self::Cutoff,
                    super::cutoff::encoder_detent((hz + 0.5) as u16),
                ));
            }
            Message::AttackSeconds(s) => {
                let us = (1_000_000.0 * s + 0.5) as u16;
                // At an exact midpoint, visiting the larger setting first
                // gives this table the same upward tie break as cutoff.
                let nearest = ATTACK_US
                    .iter()
                    .enumerate()
                    .rev()
                    .min_by_key(|(_, v)| us.abs_diff(**v))?;
                return Some((Self::Attack, nearest.0 as u8));
            }
            Message::Resonance(v) => (Self::Resonance, v * 100.0),
            Message::EnvOctaves(v) => (Self::EnvMod, v * 12.0),
            Message::DecaySeconds(v) => (Self::Decay, v * 100.0),
            Message::TuningSemitones(v) => (Self::Tuning, 120.0 + v * 10.0),
            Message::Accent(v) => (Self::Accent, v * 100.0),
            Message::Overdrive(v) => (Self::Overdrive, v * 36.0),
            _ => return None,
        };
        let (lo, hi) = knob.limits();
        Some((knob, ((position + 0.5) as u8).clamp(lo, hi)))
    }

    /// Read both indicators without producing an edit or taking ownership.
    #[must_use]
    #[allow(
        clippy::arithmetic_side_effects,
        clippy::cast_possible_truncation,
        reason = "Seven-bit controller values scaled to at most 240 detents fit u16. Dial offsets are at most 13 pixels."
    )]
    pub fn indication(self, detent: u8, automation: Option<u8>) -> Indication {
        let (min, max) = self.limits();
        let range = max - min;

        // Cutoff's MIDI and encoder anchors use different frequencies. Put
        // its automation marker on the encoder scale by looking up Hz first.
        let marker = automation.filter(|&midi| midi <= 127).map(|midi| {
            let value = if self == Self::Cutoff {
                super::cutoff::encoder_detent(Parameter::MIDI_CUTOFF[usize::from(midi)])
            } else {
                ((u16::from(midi) * u16::from(range) + 63) / 127) as u8
            };
            let tip = dial_pointer(value, range);
            Point::new(tip.x * 13 / 7 - 1, tip.y * 11 / 7)
        });

        Indication {
            pointer: dial_pointer(detent.saturating_sub(min), range),
            marker,
        }
    }

    /// Look up a dial using the instrument's controller mapping.
    #[must_use]
    pub fn from_cc(cc: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.parameter().cc() == cc)
    }

    /// Nine-byte uppercase legend padded for the hardware readout.
    #[must_use]
    pub fn name(self) -> &'static [u8; 9] {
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
