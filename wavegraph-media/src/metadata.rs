//! Display metadata for a recording, shared by local and remote clients.
use crate::key::Key;
use alloc::{string::String, vec::Vec};
use core::num::NonZeroU16;

/// Musical properties of the original recording, independent of playback speed.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MusicalMetadata {
    /// Source tempo in tenths of a BPM.
    pub bpm_tenths: Option<NonZeroU16>,
    /// Predominant musical key.
    pub key: Option<Key>,
}

impl MusicalMetadata {
    /// Fill each missing field from a lower-priority source.
    #[must_use]
    pub fn or(self, fallback: Self) -> Self {
        Self {
            bpm_tenths: self.bpm_tenths.or(fallback.bpm_tenths),
            key: self.key.or(fallback.key),
        }
    }
}

/// Native filename on hosts, UTF-8 filename on allocator-backed firmware.
#[cfg(feature = "std")]
pub type TrackPath = std::path::PathBuf;
/// UTF-8 filename on allocator-backed firmware.
#[cfg(not(feature = "std"))]
pub type TrackPath = String;
/// Embedded picture bytes in their original encoding.
#[derive(Clone, Debug)]
pub struct CoverArt {
    /// The media type reported by the container.
    pub media_type: String,
    /// Encoded image data, ready for a host image decoder.
    pub data: Vec<u8>,
}

/// Display metadata shared by file decoders and their consumers.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct TrackMetadata {
    /// File identity and normalized display fields.
    pub track: Track,
    /// Musical properties supplied by the file tags or catalog.
    pub musical: MusicalMetadata,
    /// True when the file has no usable title tag and the loader supplied its stem.
    pub title_from_filename: bool,
    /// The preferred embedded cover, if present.
    pub cover_art: Option<CoverArt>,
}

impl TrackMetadata {
    /// Assemble normalized metadata from a file reader or a remote catalog.
    #[must_use]
    pub fn new(track: Track, title_from_filename: bool, cover_art: Option<CoverArt>) -> Self {
        Self {
            track,
            musical: MusicalMetadata::default(),
            title_from_filename,
            cover_art,
        }
    }
}

/// File identity and display tags captured when opening a track.
#[derive(Clone, Debug)]
pub struct Track {
    /// Path supplied by the caller.
    pub path: TrackPath,
    /// Tagged title, or the filename stem.
    pub title: String,
    /// Tagged artist, if present.
    pub artist: String,
    /// Tagged album, if present.
    pub album: String,
}
