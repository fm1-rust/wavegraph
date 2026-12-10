//! Pointer gestures for 303 dials. Each capture binds one instrument and one
//! parameter until the host releases or cancels it.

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
