//! Display metadata for a recording, shared by local and remote clients.
use alloc::{string::String, vec::Vec};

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
