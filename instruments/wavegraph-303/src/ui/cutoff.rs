//! How the cutoff knob maps travel to Hz.
//!
//! Equal musical intervals occupy roughly equal distances on the dial. MIDI
//! supplies 128 whole-Hz anchors from 62 through 8000 Hz in
//! [`Parameter::MIDI_CUTOFF`]. For a pointer position `i + t`, with integer
//! index `i` and fraction `0 <= t < 1`, the requested frequency is
//! `F[i] + t * (F[i+1] - F[i])`. The top stop is exactly `F[127]`.
//! [`position`] inverts the interpolation between adjacent entries. A press
//! between anchors can therefore start at the exact stored or automated cutoff
//! before the envelopes move it.
//!
//! The physical encoder has 43 detents in [`ENCODER_HZ`], about two semitones
//! apart. [`encoder_detent`] finds the closest entry by distance in Hz.
//! This rounding applies when placing a discrete encoder on its scale. A
//! pointer drag retains the fractional position, and either input sends Hz.
//!
//! ```rust
//! use wavegraph_303::{Message, ui::cutoff};
//!
//! // The 500 Hz setting sits exactly at encoder index 18.
//! assert_eq!(cutoff::Change::from_encoder(18).message(), Message::CutoffHz(500.0));
//! // MIDI anchors 54 and 55 are 492 Hz and 511 Hz.
//! assert!((cutoff::position(500.0) - (54.0 + 8.0 / 19.0)).abs() < 0.0001);
//! ```

use super::dial;
use crate::{Message, Parameter};

/// The encoder's sixth-octave detents in whole Hz, including the factory sounds.
pub const ENCODER_HZ: [u16; 43] = [
    63, 70, 79, 88, 99, 111, 125, 140, 157, 177, 198, 223, 250, 281, 315, 354, 397, 445, 500, 561,
    630, 707, 794, 891, 1000, 1122, 1260, 1414, 1587, 1782, 2000, 2245, 2520, 2828, 3175, 3564,
    4000, 4490, 5040, 5657, 6350, 7127, 8000,
];

/// Display an incoming frequency at the nearest encoder detent. Ties round up.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    reason = "The detent index is at most 42."
)]
pub fn encoder_detent(hz: u16) -> u8 {
    let upper = ENCODER_HZ.partition_point(|&point| point < hz).min(42);
    let lower = upper.saturating_sub(1);

    // At either end, the closest listed frequency is also the end stop.
    // A strict comparison gives the upper detent an exact midpoint.
    let index = if hz.abs_diff(ENCODER_HZ[lower]) < hz.abs_diff(ENCODER_HZ[upper]) {
        lower
    } else {
        upper
    };
    index as u8
}

/// One cutoff edit, in native Hz. A physical encoder supplies an atomic change.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Change {
    /// Requested cutoff in Hz.
    pub hz: f32,
}

impl Change {
    pub(super) fn at_position(position: f32) -> Self {
        Self {
            hz: frequency(position),
        }
    }

    /// Absolute change represented by a retained encoder detent.
    #[must_use]
    pub fn from_encoder(detent: u8) -> Self {
        Self {
            hz: f32::from(ENCODER_HZ[usize::from(detent.min(42))]),
        }
    }

    /// The same native edit reaches the voice from either input device.
    #[must_use]
    pub const fn message(self) -> Message {
        Message::CutoffHz(self.hz)
    }
}

/// A pointer gesture on the cutoff dial.
pub use super::Gesture;
/// A cutoff edit addressed to one instrument instance.
pub type Edit<E> = dial::Edit<E, Change>;
/// A pointer captured on the cutoff dial.
pub type Drag<E> = dial::Drag<E, Change>;

impl<E: Copy> Drag<E> {
    /// Capture this instance at its exact sounding cutoff in Hz.
    #[must_use]
    pub fn begin(entity: E, hz: f32, y: f32) -> Option<(Self, Edit<E>)> {
        Self::new(
            entity,
            Parameter::Cutoff,
            dial::position(Message::CutoffHz(hz))?,
            y,
            Change::at_position,
        )
    }
}

/// Position on the panel's seven-octave sweep, in fractional MIDI intervals.
/// Interpolation preserves the instrument's exact controller frequencies.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    reason = "A MIDI interval index is at most 126."
)]
pub fn position(hz: f32) -> f32 {
    let table = &Parameter::MIDI_CUTOFF;
    let upper = table.partition_point(|&point| f32::from(point) < hz);
    if upper == 0 {
        return 0.0;
    }
    if upper == table.len() {
        return 127.0;
    }

    // Recover the fractional travel from the two frequencies bracketing Hz.
    let lower = upper.saturating_sub(1);
    let lo = f32::from(table[lower]);
    f32::from(lower as u8) + (hz - lo) / (f32::from(table[upper]) - lo)
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "The captured position is finite and clamped to 0..=127."
)]
pub(crate) fn frequency(position: f32) -> f32 {
    let lower = position as u8;
    let table = &Parameter::MIDI_CUTOFF;
    let lo = f32::from(table[usize::from(lower)]);
    let hi = f32::from(table[usize::from(lower.saturating_add(1).min(127))]);
    lo + (hi - lo) * (position - f32::from(lower))
}
