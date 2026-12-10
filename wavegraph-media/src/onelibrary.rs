//! Tracks and ordered playlists from a rekordbox OneLibrary export.
//!
//! A host can read SQLCipher with the optional `onelibrary-db` feature and save a
//! portable index with [`OneLibrary::to_snapshot`]. Firmware can load that index
//! with an allocator and open each recording through its own storage backend.
use crate::{ExportPath, Library, MusicalMetadata, Storage, Track, TrackMetadata, key::Key};
use alloc::{
    string::{String, ToString},
    vec::Vec,
};
use core::{fmt, num::NonZeroU64};
use serde::{Deserialize, Serialize};

#[cfg(all(feature = "onelibrary-db", any(unix, windows)))]
mod database;
#[cfg(all(feature = "onelibrary-db", any(unix, windows)))]
pub use database::read_export;

const MAX_INDEX_BYTES: usize = 64 * 1024 * 1024;
const MAX_ROWS: usize = 1_000_000;

/// A row from the device's content table. Paths are relative to the exported volume.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recording {
    /// Device-local content ID, also used by playlist entries.
    pub id: i64,
    /// Audio file on the device.
    pub path: String,
    /// Display title, if the collection provides one.
    pub title: String,
    /// Artist name resolved from the collection.
    pub artist: String,
    /// Album title resolved from the collection.
    pub album: String,
    /// Database tempo in hundredths of one BPM.
    pub bpm_centi: Option<u32>,
    /// Musical key name from the device's key table.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_name: Option<String>,
    /// Primary analysis file named by the database.
    pub analysis_path: Option<String>,
}
impl Recording {
    /// Musical metadata supplied by this catalog row.
    #[must_use]
    pub fn musical_metadata(&self) -> MusicalMetadata {
        MusicalMetadata {
            bpm_tenths: self
                .bpm_centi
                .and_then(|v| u16::try_from(v.saturating_add(5) / 10).ok())
                .and_then(core::num::NonZeroU16::new),
            key: self.key_name.as_deref().and_then(Key::from_label),
        }
    }

    /// Primary ANLZ companion inside the volume's analysis directory.
    #[must_use]
    pub fn primary_analysis(&self) -> Option<ExportPath<'_>> {
        let path = ExportPath::parse(self.analysis_path.as_deref()?).ok()?;
        let relative = path.as_str().strip_prefix("PIONEER/USBANLZ/")?;
        let (stem, extension) = relative.rsplit('/').next()?.rsplit_once('.')?;
        (extension.eq_ignore_ascii_case("dat")
            && stem.len() == 8
            && stem.get(..4)?.eq_ignore_ascii_case("ANLZ")
            && stem[4..].bytes().all(|b| b.is_ascii_digit()))
        .then_some(path)
    }
    /// Convert catalog tags to the same metadata type returned by a decoder.
    #[must_use]
    pub fn metadata(&self) -> TrackMetadata {
        let fallback = self.title.trim().is_empty();
        let file = self.path.rsplit('/').next().unwrap_or(&self.path);
        let stem = file
            .rsplit_once('.')
            .filter(|(s, _)| !s.is_empty())
            .map_or(file, |(s, _)| s);
        let mut metadata = TrackMetadata::new(
            Track {
                path: self.path.as_str().into(),
                title: if fallback {
                    stem.to_string()
                } else {
                    self.title.clone()
                },
                artist: self.artist.clone(),
                album: self.album.clone(),
            },
            fallback,
            None,
        );
        metadata.musical = self.musical_metadata();
        metadata
    }
}

/// A playlist or folder, with membership in the device's sequence order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Playlist {
    /// Device-local playlist ID.
    pub id: i64,
    /// Parent playlist ID. Zero denotes the root.
    pub parent: i64,
    /// Position among siblings.
    pub sequence: i32,
    /// Name from the device.
    pub name: String,
    /// Raw rekordbox playlist attribute (including folder status).
    pub attribute: i32,
    /// Device content IDs in playlist order, including repeated recordings.
    pub tracks: Vec<i64>,
}

/// A validated snapshot independent of the database connection and filesystem.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct OneLibrary {
    version: u8,
    tracks: Vec<Recording>,
    playlists: Vec<Playlist>,
}

#[derive(Deserialize)]
struct Snapshot {
    version: u8,
    tracks: Vec<Recording>,
    playlists: Vec<Playlist>,
}

/// Invalid index version, lengths, paths, identities or playlist references.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidCatalog;
impl fmt::Display for InvalidCatalog {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("invalid OneLibrary catalog")
    }
}
impl core::error::Error for InvalidCatalog {}

impl OneLibrary {
    /// Build from content rows and ordered playlists supplied by a database adapter.
    /// # Errors
    /// Rejects invalid device paths, duplicate IDs and dangling playlist entries.
    pub fn from_rows(
        mut tracks: Vec<Recording>,
        mut playlists: Vec<Playlist>,
    ) -> Result<Self, InvalidCatalog> {
        if tracks.len() > MAX_ROWS || playlists.len() > MAX_ROWS {
            return Err(InvalidCatalog);
        }
        for track in &mut tracks {
            normalize(&mut track.path)?;
            if let Some(path) = &mut track.analysis_path {
                normalize(path)?;
            }
        }
        tracks.sort_unstable_by_key(|r| r.id);
        playlists.sort_unstable_by_key(|r| r.id);
        if tracks.first().is_some_and(|r| r.id <= 0)
            || tracks.windows(2).any(|p| p[0].id == p[1].id)
            || playlists.first().is_some_and(|r| r.id <= 0)
            || playlists.windows(2).any(|p| p[0].id == p[1].id)
        {
            return Err(InvalidCatalog);
        }
        let index = Self {
            version: 1,
            tracks,
            playlists,
        };
        let mut remaining = MAX_ROWS;
        for p in &index.playlists {
            remaining = remaining
                .checked_sub(p.tracks.len())
                .ok_or(InvalidCatalog)?;
            if p.tracks.iter().any(|id| index.track(*id).is_none()) {
                return Err(InvalidCatalog);
            }
        }
        Ok(index)
    }
    /// Exported recordings ordered by device content ID.
    #[must_use]
    pub fn tracks(&self) -> &[Recording] {
        &self.tracks
    }
    /// Look up a member of an ordered playlist.
    #[must_use]
    pub fn track(&self, id: i64) -> Option<&Recording> {
        self.tracks
            .binary_search_by_key(&id, |r| r.id)
            .ok()
            .map(|i| &self.tracks[i])
    }
    /// All playlists. Parent and sequence retain the device's hierarchy and order.
    #[must_use]
    pub fn playlists(&self) -> &[Playlist] {
        &self.playlists
    }
    /// Encode a versioned WaveGraph index for an allocator-equipped reader.
    /// # Errors
    /// Reports an oversized index or an encoding failure.
    pub fn to_snapshot(&self) -> Result<Vec<u8>, InvalidCatalog> {
        let bytes = serde_json::to_vec(self).map_err(|_| InvalidCatalog)?;
        if bytes.len() > MAX_INDEX_BYTES {
            return Err(InvalidCatalog);
        }
        Ok(bytes)
    }
    /// Read a host-prepared WaveGraph index, with the same validation as database rows.
    /// # Errors
    /// Reports malformed or unsupported snapshots.
    pub fn from_snapshot(bytes: &[u8]) -> Result<Self, InvalidCatalog> {
        if bytes.len() > MAX_INDEX_BYTES {
            return Err(InvalidCatalog);
        }
        let Snapshot {
            version,
            tracks,
            playlists,
        } = serde_json::from_slice(bytes).map_err(|_| InvalidCatalog)?;
        if version != 1 {
            return Err(InvalidCatalog);
        }
        Self::from_rows(tracks, playlists)
    }
    /// Mount this catalog on storage chosen by the caller, e.g. a FAT file opener.
    pub fn mount<F, T, E>(self, generation: NonZeroU64, open: F) -> Library<CatalogStorage<F>>
    where
        F: Fn(ExportPath<'_>) -> Result<T, E>,
    {
        Library::mount(
            CatalogStorage {
                catalog: self,
                open,
            },
            generation,
        )
    }
}
fn normalize(path: &mut String) -> Result<(), InvalidCatalog> {
    ExportPath::parse(path).map_err(|_| InvalidCatalog)?;
    if path.starts_with('/') {
        path.remove(0);
    }
    Ok(())
}

/// A portable OneLibrary catalog paired with a device-specific recording opener.
#[derive(Debug)]
pub struct CatalogStorage<F> {
    catalog: OneLibrary,
    open: F,
}
impl<F, T, E> crate::AnalysisStorage for CatalogStorage<F>
where
    F: Fn(ExportPath<'_>) -> Result<T, E>,
{
    type Analysis<'a>
        = T
    where
        Self: 'a;
    fn analysis(&self, index: u32) -> Result<Option<T>, E> {
        self.entry(index)?
            .and_then(Recording::primary_analysis)
            .map(&self.open)
            .transpose()
    }
}
impl<F, T, E> Storage for CatalogStorage<F>
where
    F: Fn(ExportPath<'_>) -> Result<T, E>,
{
    type Entry<'a>
        = &'a Recording
    where
        Self: 'a;
    type Metadata<'a>
        = TrackMetadata
    where
        Self: 'a;
    type Source = T;
    type Error = E;
    fn entry(&self, index: u32) -> Result<Option<&Recording>, E> {
        Ok(usize::try_from(index)
            .ok()
            .and_then(|i| self.catalog.tracks.get(i)))
    }
    fn metadata(&self, index: u32) -> Result<Option<TrackMetadata>, E> {
        Ok(self.entry(index)?.map(Recording::metadata))
    }
    fn source(&self, index: u32) -> Result<Option<T>, E> {
        self.entry(index)?
            .and_then(|r| ExportPath::parse(&r.path).ok())
            .map(&self.open)
            .transpose()
    }
}
