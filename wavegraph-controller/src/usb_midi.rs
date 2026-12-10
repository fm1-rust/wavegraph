//! USB-MIDI 1.0 event packets for three-byte channel voice messages.
//!
//! A host walks the received transfer in four-byte packets and routes each
//! message by its virtual cable. OS MIDI callbacks already provide unframed
//! messages and can pass those directly to the controller mapping.

/// Extract the virtual cable and MIDI bytes from one USB event packet.
/// Returns `None` for other message lengths, system messages or invalid packets.
#[must_use]
pub const fn decode([header, status, first, second]: [u8; 4]) -> Option<(u8, [u8; 3])> {
    let message = [status, first, second];
    if header & 0x0f == status >> 4 && valid(message) {
        Some((header >> 4, message))
    } else {
        None
    }
}

/// Wrap a three-byte channel voice message for transmission on a cable (0–15).
#[must_use]
pub const fn encode(cable: u8, message: [u8; 3]) -> Option<[u8; 4]> {
    let [status, first, second] = message;
    if cable < 16 && valid(message) {
        Some([(cable << 4) | (status >> 4), status, first, second])
    } else {
        None
    }
}

const fn valid([status, first, second]: [u8; 3]) -> bool {
    matches!(status >> 4, 0x8..=0xb | 0xe) && first < 128 && second < 128
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cable_and_channel_are_independent() {
        for status in [0x81, 0x92, 0xa3, 0xb4, 0xe5] {
            let message = [status, 7, 127];
            let packet = [0xf0 | (status >> 4), status, 7, 127];
            assert_eq!(encode(15, message), Some(packet));
            assert_eq!(decode(packet), Some((15, message)));
        }
    }

    #[test]
    fn rejects_mismatched_cin_and_malformed_data() {
        assert_eq!(decode([0x08, 0x91, 7, 127]), None);
        assert_eq!(decode([0x0c, 0xc1, 7, 0]), None);
        assert_eq!(decode([0x09, 0x91, 7, 128]), None);
        assert_eq!(encode(16, [0x91, 7, 127]), None);
        assert_eq!(encode(0, [0xb0, 128, 0]), None);
    }
}
