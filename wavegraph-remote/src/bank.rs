//! Transactional transfer of the saved FM-1 sequence bank over the remote MIDI port.
//! One request ID names a snapshot and its optional replacement. Offsets are byte
//! offsets in the WGS1 tail. The immutable factory directory is identified separately.
use crate::protocol::{self, ProtocolError};

/// Maximum bytes of native bank data per SysEx record.
pub const CHUNK: usize = 72;

/// Transfer failures reported by the FM-1.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Failure {
    /// Stop playback and save local changes before replacing the device bank.
    Busy = 1,
    /// Another transfer, local save, or reconnect retired this snapshot.
    Stale = 2,
    /// Invalid offsets, native data, size, or checksum.
    Invalid = 3,
    /// Device storage could not commit the bank.
    Storage = 4,
}

/// One bank request or reply. USB MIDI may interleave other records between chunks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Record<'a> {
    /// Snapshot the last saved bank.
    Open,
    /// Factory fingerprint, saved tail length, and tail checksum.
    Info {
        /// Fingerprint of the mounted factory directory and clips.
        seed: u32,
        /// Number of bytes in the saved tail.
        len: u16,
        /// Fingerprint of exactly those bytes.
        checksum: u32,
    },
    /// Read a chunk at the given offset.
    Get(u16),
    /// Read reply or write request.
    Data {
        /// Offset in the native tail.
        offset: u16,
        /// One nonempty chunk.
        bytes: &'a [u8],
    },
    /// Stage a replacement tied to the preceding snapshot.
    Put {
        /// Total replacement length in bytes.
        len: u16,
        /// Expected fingerprint before native validation and flash commit.
        checksum: u32,
    },
    /// Next expected write offset.
    Ack(u16),
    /// Validate and commit the entire staged bank.
    Commit,
    /// Query a pending commit without repeating it.
    Poll,
    /// The flash transaction is pending.
    Pending,
    /// The bank is durable.
    Done,
    /// The device rejected the request.
    Error(Failure),
}

/// FNV-1a fingerprint of the native bytes, including empty banks.
#[must_use]
pub const fn fingerprint(bytes: &[u8]) -> u32 {
    let mut hash = 0x811c_9dc5u32;
    let mut i = 0;
    while i < bytes.len() {
        hash = (hash ^ bytes[i] as u32).wrapping_mul(0x0100_0193);
        i = i.saturating_add(1);
    }
    hash
}

/// Recognize the bank namespace before dispatching to the graph responder.
#[must_use]
pub fn is_bank(frame: &[u8]) -> bool {
    protocol::is_remote(frame) && matches!(frame.get(5), Some(8..=18))
}

/// Encode a complete record.
/// # Errors
/// Rejects oversized chunks and insufficient output space.
pub fn encode(id: u32, record: Record<'_>, out: &mut [u8]) -> Result<usize, ProtocolError> {
    let mut data = [0; protocol::MAX_PAYLOAD];
    let (kind, len) = match record {
        Record::Open => (8, 0),
        Record::Info {
            seed,
            len,
            checksum,
        } => {
            data[..4].copy_from_slice(&seed.to_le_bytes());
            data[4..6].copy_from_slice(&len.to_le_bytes());
            data[6..10].copy_from_slice(&checksum.to_le_bytes());
            (9, 10)
        }
        Record::Get(n) | Record::Ack(n) => {
            data[..2].copy_from_slice(&n.to_le_bytes());
            (
                if matches!(record, Record::Get(_)) {
                    10
                } else {
                    13
                },
                2,
            )
        }
        Record::Data { offset, bytes } => {
            if bytes.is_empty() || bytes.len() > CHUNK {
                return Err(ProtocolError::Value);
            }
            data[..2].copy_from_slice(&offset.to_le_bytes());
            let len = 2usize.saturating_add(bytes.len());
            data[2..len].copy_from_slice(bytes);
            (11, len)
        }
        Record::Put { len, checksum } => {
            data[..2].copy_from_slice(&len.to_le_bytes());
            data[2..6].copy_from_slice(&checksum.to_le_bytes());
            (12, 6)
        }
        Record::Commit => (14, 0),
        Record::Poll => (15, 0),
        Record::Pending => (16, 0),
        Record::Done => (17, 0),
        Record::Error(reason) => {
            data[0] = reason as u8;
            (18, 1)
        }
    };
    protocol::encode_record(id, kind, &data[..len], out)
}

/// Decode and validate one record.
/// # Errors
/// Rejects other protocols, invalid payloads and noncanonical MIDI packing.
pub fn decode<'a>(frame: &[u8], scratch: &'a mut [u8]) -> Result<(u32, Record<'a>), ProtocolError> {
    let (id, kind, payload) = protocol::decode_record(frame, scratch)?;
    let record = match (kind, payload) {
        (8, []) => Record::Open,
        (9, [a, b, c, d, e, f, g, h, i, j]) => Record::Info {
            seed: u32::from_le_bytes([*a, *b, *c, *d]),
            len: u16::from_le_bytes([*e, *f]),
            checksum: u32::from_le_bytes([*g, *h, *i, *j]),
        },
        (10, [a, b]) => Record::Get(u16::from_le_bytes([*a, *b])),
        (11, [a, b, bytes @ ..]) if !bytes.is_empty() && bytes.len() <= CHUNK => Record::Data {
            offset: u16::from_le_bytes([*a, *b]),
            bytes,
        },
        (12, [a, b, c, d, e, f]) => Record::Put {
            len: u16::from_le_bytes([*a, *b]),
            checksum: u32::from_le_bytes([*c, *d, *e, *f]),
        },
        (13, [a, b]) => Record::Ack(u16::from_le_bytes([*a, *b])),
        (14, []) => Record::Commit,
        (15, []) => Record::Poll,
        (16, []) => Record::Pending,
        (17, []) => Record::Done,
        (18, [n]) => Record::Error(match n {
            1 => Failure::Busy,
            2 => Failure::Stale,
            3 => Failure::Invalid,
            4 => Failure::Storage,
            _ => return Err(ProtocolError::Value),
        }),
        _ => return Err(ProtocolError::Frame),
    };
    Ok((id, record))
}
