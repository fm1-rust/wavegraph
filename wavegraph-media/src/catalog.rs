//! A mounted recording catalog. Storage may live on disk, on a card, or in borrowed memory.
use core::num::NonZeroU64;

/// Supplies a catalog entry and the recording selected through it.
/// A card backend can read an entry on demand and return a sector cursor.
/// The caller chooses the entry representation, storage and synchronization.
pub trait Storage {
    /// A borrowed or owned entry in the backend's directory.
    type Entry<'a>
    where
        Self: 'a;
    /// Display metadata. A small target can return borrowed fields.
    type Metadata<'a>
    where
        Self: 'a;
    /// A recording handle usable by the target's decoder.
    type Source;
    /// Backend lookup or open error.
    type Error;

    /// Read a zero-based entry. The first missing index ends enumeration.
    /// # Errors
    /// Reports a storage read failure.
    fn entry(&self, index: u32) -> Result<Option<Self::Entry<'_>>, Self::Error>;
    /// Read this entry's metadata without opening an audio decoder.
    /// # Errors
    /// Reports a storage or metadata read failure.
    fn metadata(&self, index: u32) -> Result<Option<Self::Metadata<'_>>, Self::Error>;
    /// Select a recording from this storage.
    /// # Errors
    /// Reports storage or open errors.
    fn source(&self, index: u32) -> Result<Option<Self::Source>, Self::Error>;
}

/// Storage providing per-recording analysis in addition to audio.
pub trait AnalysisStorage: Storage {
    /// Associated analysis component, e.g. a FAT cursor or host sidecar set.
    type Analysis<'a>
    where
        Self: 'a;
    /// Look up analysis for a recording on this mount.
    /// # Errors
    /// Reports storage read or selection errors.
    fn analysis(&self, index: u32) -> Result<Option<Self::Analysis<'_>>, Self::Error>;
}

/// An indexed library bound to one mount generation.
#[derive(Debug)]
pub struct Library<S> {
    pub(crate) storage: S,
    generation: NonZeroU64,
}

impl<S: AnalysisStorage> Library<S> {
    /// Read this storage's analysis component without opening a decoder.
    /// # Errors
    /// Forwards storage errors.
    pub fn analysis(&self, index: u32) -> Result<Option<S::Analysis<'_>>, S::Error> {
        self.storage.analysis(index)
    }
}

impl<S: Storage> Library<S> {
    /// Mount storage. Choose a fresh generation on rescan or media replacement.
    #[must_use]
    pub const fn mount(storage: S, generation: NonZeroU64) -> Self {
        Self {
            storage,
            generation,
        }
    }

    /// Mount identity used to qualify remote track IDs.
    #[must_use]
    pub const fn generation(&self) -> NonZeroU64 {
        self.generation
    }

    /// Return the entry at an index in this mount.
    /// # Errors
    /// Forwards storage errors.
    pub fn entry(&self, index: u32) -> Result<Option<S::Entry<'_>>, S::Error> {
        self.storage.entry(index)
    }

    /// Read metadata from this mount without decoding the recording.
    /// # Errors
    /// Forwards storage errors.
    pub fn metadata(&self, index: u32) -> Result<Option<S::Metadata<'_>>, S::Error> {
        self.storage.metadata(index)
    }

    /// Select a recording from a known mount. Returns `None` for a retired mount or absent entry.
    /// # Errors
    /// Forwards storage and selection errors.
    pub fn select(
        &self,
        generation: NonZeroU64,
        index: u32,
    ) -> Result<Option<S::Source>, S::Error> {
        if self.generation != generation {
            return Ok(None);
        }
        self.storage.source(index)
    }
}
