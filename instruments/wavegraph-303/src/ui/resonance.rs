//! Resonance uses the voice's linear 0..=1 scale. The encoder is marked in percent.

use crate::Message;

/// Highest percent detent on the resonance encoder.
pub const MAX_PERCENT: u8 = 100;

/// Absolute native edit for a retained encoder position, in whole percent.
#[must_use]
pub fn from_encoder(percent: u8) -> Message {
    Message::Resonance(f32::from(percent.min(MAX_PERCENT)) / f32::from(MAX_PERCENT))
}

/// The MIDI anchors and fractional positions between them use the same slope.
pub(super) fn at_position(position: f32) -> Message {
    Message::Resonance(position / 127.0)
}
