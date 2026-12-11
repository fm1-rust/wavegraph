//! Relative pointer motion for Cutoff, Resonance, Env Mod, and Decay.
//!
//! [`Drag::capture`] takes the instrument under the pointer and its sounding
//! native setting. The press creates a [`Gesture::Begin`]. Every later event
//! carries the same [`Edit::target`], even when the pointer leaves the
//! faceplate or the user selects another 303. Release and interruption close
//! the gesture with [`Drag::end`] and [`Drag::cancel`], respectively.
//!
//! [`position`] expresses dial travel in fractional controller intervals
//! from 0 to 127. Moving up one logical pixel adds one interval, or 0.12 in
//! fine mode. [`cutoff`] interpolates in Hz between neighboring MIDI values.
//! Resonance spans 0 to 1, Env Mod spans 0 to 6 octaves, and Decay spans
//! 0.05 to 2 seconds, each linearly across the dial. A valid setting beyond
//! the panel's travel starts at its nearest end stop. Capture alone emits no
//! change to that setting.
//!
//! ```rust
//! use wavegraph_303::{Message, ui::dial::{Drag, Gesture}};
//!
//! let (mut drag, press) = Drag::capture(2, Message::Resonance(0.5), 40.0).unwrap();
//! let movement = drag.move_to(39.0, true).unwrap();
//! assert_eq!(movement.target, press.target);
//! let Gesture::Change(Message::Resonance(amount)) = movement.gesture else { unreachable!() };
//! assert!((amount - (0.5 + 0.12 / 127.0)).abs() < 0.000001);
//! assert_eq!(drag.end().target.entity, 2);
//! ```

use crate::{
    Message, Parameter,
    program::{DECAY_SECONDS, ENV_OCTAVES},
};
use wavegraph_core::parameter::ParameterRef;

use super::{cutoff, resonance};

/// A dial gesture carrying native voice messages.
pub type Gesture<V = Message> = super::Gesture<V>;

/// A gesture event addressed to the instrument and parameter captured on press.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edit<E, V = Message> {
    /// Destination captured at the start of the gesture.
    pub target: ParameterRef<E, Parameter>,
    /// Performer input. Reading back the sounding value emits no edits.
    pub gesture: Gesture<V>,
}

/// Pointer capture in logical faceplate coordinates. Each coarse pixel spans
/// one controller interval. Fine motion retains fractions of that interval.
#[derive(Clone, Copy, Debug)]
pub struct Drag<E, V = Message> {
    target: ParameterRef<E, Parameter>,
    y: f32,
    position: f32,
    value_at: fn(f32) -> V,
}

/// Return the continuous dial position for a supported native voice setting.
/// The same scale supplies the pointer's drawing position and its drag origin.
#[must_use]
pub fn position(setting: Message) -> Option<f32> {
    if !setting.is_valid() {
        return None;
    }
    let unit = match setting {
        Message::CutoffHz(hz) => return Some(cutoff::position(hz)),
        Message::Resonance(amount) => amount,
        Message::EnvOctaves(octaves) => ENV_OCTAVES.unit(octaves),
        Message::DecaySeconds(seconds) => DECAY_SECONDS.unit(seconds),
        _ => return None,
    };
    Some(unit.clamp(0.0, 1.0) * 127.0)
}

impl<E: Copy> Drag<E> {
    /// Capture a filter dial at its sounding value. A voice setting beyond
    /// the panel sweep places the pointer at the nearest end stop.
    #[must_use]
    pub fn capture(entity: E, setting: Message, y: f32) -> Option<(Self, Edit<E>)> {
        let position = position(setting)?;
        let (parameter, value_at): (_, fn(f32) -> Message) = match setting {
            Message::CutoffHz(_) => (Parameter::Cutoff, |p| {
                cutoff::Change::at_position(p).message()
            }),
            Message::Resonance(_) => (Parameter::Resonance, resonance::at_position),
            Message::EnvOctaves(_) => (Parameter::EnvMod, |p| {
                Message::EnvOctaves(ENV_OCTAVES.value(p / 127.0))
            }),
            Message::DecaySeconds(_) => (Parameter::Decay, |p| {
                Message::DecaySeconds(DECAY_SECONDS.value(p / 127.0))
            }),
            _ => return None,
        };
        Self::new(entity, parameter, position, y, value_at)
    }
}

impl<E: Copy, V> Drag<E, V> {
    pub(super) fn new(
        entity: E,
        parameter: Parameter,
        position: f32,
        y: f32,
        value_at: fn(f32) -> V,
    ) -> Option<(Self, Edit<E, V>)> {
        if !y.is_finite() {
            return None;
        }
        let drag = Self {
            target: ParameterRef { entity, parameter },
            position,
            y,
            value_at,
        };
        let begin = drag.edit(Gesture::Begin);
        Some((drag, begin))
    }

    /// Move the pointer, including outside its hit area. The host can retain the
    /// previous capture to retry a rejected edit.
    pub fn move_to(&mut self, y: f32, fine: bool) -> Option<Edit<E, V>> {
        if !y.is_finite() {
            return None;
        }

        // Screen y grows down. Keep the physical pointer's latest y even at
        // an end stop so reversing direction moves the dial immediately.
        let next = (self.position + (self.y - y) * if fine { 0.12 } else { 1.0 }).clamp(0.0, 127.0);
        self.y = y;
        if self.position == next {
            return None;
        }

        self.position = next;
        Some(self.edit(Gesture::Change((self.value_at)(next))))
    }

    /// Complete the gesture on release.
    #[must_use]
    pub fn end(self) -> Edit<E, V> {
        self.edit(Gesture::End)
    }

    /// Close an interrupted gesture.
    #[must_use]
    pub fn cancel(self) -> Edit<E, V> {
        self.edit(Gesture::Cancel)
    }

    fn edit(&self, gesture: Gesture<V>) -> Edit<E, V> {
        Edit {
            target: self.target,
            gesture,
        }
    }
}
