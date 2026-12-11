//! Complete WGS1 factory image in canonical bank order.

/// Byte length of the complete factory image.
pub const LEN: usize = include_bytes!(concat!(env!("OUT_DIR"), "/factory.bin")).len();
/// All factory clips, independent of the banks selected for playback.
pub const IMAGE: &[u8; LEN] = include_bytes!(concat!(env!("OUT_DIR"), "/factory.bin"));

/// Fingerprint exchanged when synchronizing edits against this factory image.
#[cfg(feature = "bank-sync")]
pub const FINGERPRINT: u32 = wavegraph_remote::bank::fingerprint(IMAGE);
/// Fingerprint of the eight-slot image used by older banks.
#[cfg(feature = "bank-sync")]
pub const EIGHT_SLOT_FINGERPRINT: u32 = wavegraph_remote::bank::fingerprint(include_bytes!(
    concat!(env!("OUT_DIR"), "/eight-slot.bin")
));
