//! How a resonance edit reaches the filter and accent sweep.
//!
//! The knob sends [`Message::Resonance`] on a linear scale from zero to one.
//! A MIDI controller or pointer at position `p` sends `p / 127`. An
//! encoder at `r` whole percent sends `r / 100`. Half travel corresponds
//! to MIDI position 63.5 on a continuous drag and exactly 50 on the encoder.
//!
//! The value controls the feedback in the [diode ladder](crate::VoiceParams#diode-ladder-filter)
//! and the drain time of the [accent sweep](crate::envelopes). This module
//! supplies their common knob setting. The relationship between that setting
//! and the acoustic response follows from those two models.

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
