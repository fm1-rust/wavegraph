//! Hercules DJControl Mix Ultra MIDI mapping.
//!
//! The addresses come from the [Mix Ultra mapping] published by openDJ.
//! A [hardware capture] also records the browse encoder and both Load buttons.
//! The crossfader uses the seven-bit position in CC 0 on the master channel.
//!
//! [Mix Ultra mapping]: https://github.com/openwave-studio/opendj/blob/11954956bd23acab7854ac408a00c877f2a821de/res/controllers/Hercules%20DJControl%20Mix%20Ultra.midi.xml
//! [hardware capture]: https://community.hercules.com/community/djcontrol-mix-ultra/mixxx-midi-mapping/

use wavegraph_core::midi::{MidiMessage, Note};

use crate::{Control, Deck};

const PLAY: u8 = 0x07;
const LOAD: u8 = 0x0d;

/// A physical jog-wheel gesture. Turns report signed relative ticks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Jog {
    /// Touch or release the top surface.
    Touch(bool),
    /// Turn the outer ring.
    Ring(i8),
    /// Turn the top surface.
    Top(i8),
}

/// Decode the deck, Shift layer and physical gesture for a jog-wheel message.
#[must_use]
pub fn decode_jog(message: &[u8]) -> Option<(Deck, bool, Jog)> {
    let bytes: [u8; 3] = message.try_into().ok()?;
    let (deck, shifted) = match bytes[0] & 0x0f {
        1 => (Deck::A, false),
        2 => (Deck::B, false),
        4 => (Deck::A, true),
        5 => (Deck::B, true),
        _ => return None,
    };
    let gesture = match MidiMessage::decode(bytes)? {
        MidiMessage::On(Note { number: 0x08, .. }) => Jog::Touch(true),
        MidiMessage::Off(0x08) => Jog::Touch(false),
        MidiMessage::Control(0x09, value) => Jog::Ring(signed_ticks(value)),
        MidiMessage::Control(0x0a, value) => Jog::Top(signed_ticks(value)),
        _ => return None,
    };
    Some((deck, shifted, gesture))
}

// Sign-extend a validated seven-bit relative encoder value.
fn signed_ticks(value: u8) -> i8 {
    i8::from_ne_bytes([value << 1]) >> 1
}

/// Map one complete MIDI 1.0 message to a DJ control.
///
/// Each Play or Load press produces one action. Button releases, unrelated
/// controls, and malformed messages return `None`.
#[must_use]
pub fn decode(message: &[u8]) -> Option<Control> {
    let bytes: [u8; 3] = message.try_into().ok()?;
    let channel = bytes[0] & 0x0f;
    match (channel, MidiMessage::decode(bytes)?) {
        (0, MidiMessage::Control(0, position)) => Some(Control::Crossfader(position)),
        (0, MidiMessage::Control(1, value @ 1..=127)) => Some(Control::Browse(signed_ticks(value))),
        // Shifted Play (channels 4 and 5, zero-based) also toggles playback.
        (1 | 4, MidiMessage::On(Note { number: PLAY, .. })) => Some(Control::PlayPause(Deck::A)),
        (2 | 5, MidiMessage::On(Note { number: PLAY, .. })) => Some(Control::PlayPause(Deck::B)),
        (1, MidiMessage::On(Note { number: LOAD, .. })) => Some(Control::Load(Deck::A)),
        (2, MidiMessage::On(Note { number: LOAD, .. })) => Some(Control::Load(Deck::B)),
        _ => None,
    }
}

/// Encode the on/off state of a deck's Play LED as one MIDI message.
#[must_use]
pub const fn play_led(deck: Deck, playing: bool) -> [u8; 3] {
    let status = match deck {
        Deck::A => 0x91,
        Deck::B => 0x92,
    };
    [status, PLAY, if playing { 127 } else { 0 }]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_presses_and_ignores_releases() {
        for (deck, channel, shifted) in [(Deck::A, 1, 4), (Deck::B, 2, 5)] {
            for play_channel in [channel, shifted] {
                assert_eq!(
                    decode(&[0x90 | play_channel, 7, 127]),
                    Some(Control::PlayPause(deck))
                );
                assert_eq!(decode(&[0x90 | play_channel, 7, 0]), None);
                assert_eq!(decode(&[0x80 | play_channel, 7, 64]), None);
            }
            assert_eq!(
                decode(&[0x90 | channel, 13, 127]),
                Some(Control::Load(deck))
            );
            assert_eq!(decode(&[0x90 | channel, 13, 0]), None);
        }
    }

    #[test]
    fn master_fader_and_signed_browse() {
        assert_eq!(decode(&[0xb0, 0, 0]), Some(Control::Crossfader(0)));
        assert_eq!(decode(&[0xb0, 0, 127]), Some(Control::Crossfader(127)));
        for (wire, detents) in [(1, 1), (2, 2), (63, 63), (64, -64), (126, -2), (127, -1)] {
            assert_eq!(decode(&[0xb0, 1, wire]), Some(Control::Browse(detents)));
        }
        assert_eq!(decode(&[0xb0, 1, 0]), None);
    }

    #[test]
    fn ignores_unmapped_and_malformed_messages() {
        for message in [
            &[0xb1, 0, 64][..], // Deck A volume, same CC as the crossfader.
            &[0x90, 7, 127],    // Master channel.
            &[0x91, 7, 0x80],   // Invalid velocity.
            &[0x91, 7],         // Truncated.
            &[0x91, 7, 127, 0], // Extra byte.
        ] {
            assert_eq!(decode(message), None);
        }
    }

    #[test]
    fn sends_play_light_on_the_deck_channel() {
        for (deck, status) in [(Deck::A, 0x91), (Deck::B, 0x92)] {
            assert_eq!(play_led(deck, true), [status, 7, 127]);
            assert_eq!(play_led(deck, false), [status, 7, 0]);
        }
    }
}
