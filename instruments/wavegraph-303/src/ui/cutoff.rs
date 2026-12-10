//! The cutoff knob's native values and input gestures.

use crate::{Message, Parameter};
use wavegraph_core::parameter::ParameterRef;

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

/// A pointer gesture has one owner from press through release or cancellation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gesture {
    /// The pointer captured the dial. Its value has not changed.
    Begin,
    /// A live edit in native units.
    Change(Change),
    /// The pointer was released normally.
    End,
    /// The host interrupted capture, for example on focus loss.
    Cancel,
}

/// The entity identifying the instrument comes from the host.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edit<E> {
    /// Destination captured at the start of the gesture.
    pub target: ParameterRef<E, Parameter>,
    /// Input from the performer. Display readback emits no edits.
    pub gesture: Gesture,
}

/// Pointer capture in logical faceplate coordinates. Each coarse pixel spans
/// one controller interval. Fine motion also retains fractions of an interval.
#[derive(Clone, Copy, Debug)]
pub struct Drag<E> {
    target: ParameterRef<E, Parameter>,
    y: f32,
    position: f32,
}

impl<E: Copy> Drag<E> {
    /// Capture this instance at its exact sounding value. Reject invalid input.
    #[must_use]
    pub fn begin(entity: E, hz: f32, y: f32) -> Option<(Self, Edit<E>)> {
        if !hz.is_finite() || hz <= 0.0 || !y.is_finite() {
            return None;
        }
        let drag = Self {
            target: ParameterRef {
                entity,
                parameter: Parameter::Cutoff,
            },
            y,
            position: position(hz),
        };
        Some((drag, drag.edit(Gesture::Begin)))
    }

    /// Move a captured pointer, including outside the dial's hit target.
    /// The host may retain the previous capture and retry a rejected edit.
    pub fn move_to(&mut self, y: f32, fine: bool) -> Option<Edit<E>> {
        if !y.is_finite() {
            return None;
        }
        let next = (self.position + (self.y - y) * if fine { 0.12 } else { 1.0 }).clamp(0.0, 127.0);
        self.y = y;
        if self.position == next {
            return None;
        }
        self.position = next;
        Some(self.edit(Gesture::Change(Change {
            hz: frequency(next),
        })))
    }

    /// Complete the gesture on release.
    #[must_use]
    pub fn end(self) -> Edit<E> {
        self.edit(Gesture::End)
    }

    /// Close an interrupted gesture.
    #[must_use]
    pub fn cancel(self) -> Edit<E> {
        self.edit(Gesture::Cancel)
    }

    fn edit(self, gesture: Gesture) -> Edit<E> {
        Edit {
            target: self.target,
            gesture,
        }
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
    let lower = upper.saturating_sub(1);
    let lo = f32::from(table[lower]);
    f32::from(lower as u8) + (hz - lo) / (f32::from(table[upper]) - lo)
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "The captured position is finite and clamped to 0..=127."
)]
fn frequency(position: f32) -> f32 {
    let lower = position as u8;
    let table = &Parameter::MIDI_CUTOFF;
    let lo = f32::from(table[usize::from(lower)]);
    let hi = f32::from(table[usize::from(lower.saturating_add(1).min(127))]);
    lo + (hi - lo) * (position - f32::from(lower))
}
