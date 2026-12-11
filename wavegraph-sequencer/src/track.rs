//! Persistent identities used by hosts to bind musical tracks to instruments.
//! Sequence positions, display order, MIDI channels, and compiled node indices
//! can change independently of these IDs.

use core::{fmt, num::NonZeroU32};
use wavegraph_core::component::ComponentStore;

/// A musical track within one project. Its instrument can be reassigned.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct TrackId(NonZeroU32);

impl TrackId {
    /// Construct from the project's one-based track number.
    #[must_use]
    pub const fn new(number: u32) -> Option<Self> {
        match NonZeroU32::new(number) {
            Some(number) => Some(Self(number)),
            None => None,
        }
    }

    /// Number used by the project to reference this track.
    #[must_use]
    pub const fn number(self) -> u32 {
        self.0.get()
    }
}

/// An exclusive note destination attached to one musical track at a time.
///
/// The host supplies the destination, for example a MIDI port and channel.
/// Systems look it up by track ID, independently of rack order or editor
/// focus. Comparing snapshots also detects a detach and reattach between
/// audio blocks, so the renderer can release the previous note.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NoteRoute<D> {
    source: Option<TrackId>,
    generation: u32,
    /// Where the host delivers notes from the assigned track.
    pub destination: D,
}

impl<D> NoteRoute<D> {
    /// Start with the destination disconnected.
    pub const fn new(destination: D) -> Self {
        Self {
            source: None,
            generation: 0,
            destination,
        }
    }

    /// The track currently connected to this destination.
    #[must_use]
    pub const fn source(&self) -> Option<TrackId> {
        self.source
    }

    /// Connect another track, or disconnect with `None`.
    pub fn bind(&mut self, source: Option<TrackId>) {
        if self.source != source {
            self.source = source;
            self.generation = self.generation.wrapping_add(1);
        }
    }
}

impl<D> ComponentStore<TrackId, D> for NoteRoute<D> {
    fn get(&self, track: TrackId) -> Option<&D> {
        (self.source == Some(track)).then_some(&self.destination)
    }
}

/// One instrument instance of a particular kind in a project.
///
/// Use a stable instrument kind for `K`. The human-facing name of a track or
/// preset can be edited independently. For example, `tb303_2` identifies
/// the second 303 issued in this project.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct InstrumentId<K> {
    /// Canonical instrument kind, such as `tb303`.
    pub kind: K,
    number: NonZeroU32,
}

impl<K: Copy> InstrumentId<K> {
    /// Construct from an instrument kind and a saved one-based instance number.
    #[must_use]
    pub const fn new(kind: K, number: u32) -> Option<Self> {
        match NonZeroU32::new(number) {
            Some(number) => Some(Self { kind, number }),
            None => None,
        }
    }

    /// Number allocated when this instrument was created.
    #[must_use]
    pub const fn number(&self) -> u32 {
        self.number.get()
    }
}

impl<'a> InstrumentId<&'a str> {
    /// Read a canonical WGL-compatible instance ID such as `tb303_1`.
    #[must_use]
    pub fn parse(text: &'a str) -> Option<Self> {
        let (kind, serial) = text.rsplit_once('_')?;
        let (initial, rest) = kind.as_bytes().split_first()?;
        if !initial.is_ascii_alphabetic()
            || !rest.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'_')
            || serial.starts_with('0')
            || !serial.bytes().all(|c| c.is_ascii_digit())
        {
            return None;
        }
        Self::new(kind, serial.parse().ok()?)
    }
}

impl<K: fmt::Display> fmt::Display for InstrumentId<K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}_{}", self.kind, self.number)
    }
}

/// The last serial issued for one instrument kind. A project that stores a
/// mutable rack saves this alongside its live instances, even when all have
/// been deleted. Undo restores the original instance with its original ID.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct InstanceCounter(u32);

impl InstanceCounter {
    /// The first allocation will issue serial one.
    pub const EMPTY: Self = Self(0);

    /// Restore a saved high-water mark.
    #[must_use]
    pub const fn from_last(number: u32) -> Self {
        Self(number)
    }

    /// The last serial issued, or zero for a new counter.
    #[must_use]
    pub const fn last(self) -> u32 {
        self.0
    }

    /// Allocate the next serial. An exhausted counter stays exhausted.
    pub const fn allocate<K: Copy>(&mut self, kind: K) -> Option<InstrumentId<K>> {
        let Some(next) = self.0.checked_add(1) else {
            return None;
        };
        let Some(id) = InstrumentId::new(kind, next) else {
            return None;
        };
        self.0 = id.number();
        Some(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_destination_has_one_source_and_preserves_detach_edges() {
        let first = TrackId::new(1).expect("first track");
        let second = TrackId::new(2).expect("second track");
        let mut route = NoteRoute::new(7u8);
        route.bind(Some(first));
        let previous = route;
        route.bind(Some(first));
        assert_eq!(route, previous);
        route.bind(Some(second));
        assert_eq!(route.get(first), None);
        assert_eq!(route.get(second), Some(&7));
        route.bind(None);
        route.bind(Some(first));
        assert_eq!(route.get(first), previous.get(first));
        assert_ne!(route, previous);
    }

    #[test]
    fn saved_counters_issue_the_next_number_including_after_deletion() {
        let mut bass = InstanceCounter::EMPTY;
        let mut drums = InstanceCounter::EMPTY;
        assert_eq!(bass.allocate("tb303"), InstrumentId::parse("tb303_1"));
        assert_eq!(drums.allocate("tr909"), InstrumentId::parse("tr909_1"));
        assert_eq!(bass.allocate("tb303"), InstrumentId::parse("tb303_2"));
        let mut reopened = InstanceCounter::from_last(bass.last());
        assert_eq!(reopened.allocate("tb303"), InstrumentId::parse("tb303_3"));
        let mut exhausted = InstanceCounter::from_last(u32::MAX);
        assert_eq!(exhausted.allocate("tb303"), None);
        assert_eq!(exhausted.last(), u32::MAX);
    }

    #[test]
    fn canonical_spelling_accepts_underscores_in_the_kind() {
        assert_eq!(
            InstrumentId::parse("super_saw_21"),
            InstrumentId::new("super_saw", 21)
        );
        for invalid in [
            "0_1",
            "tb303",
            "tb303_",
            "tb303_0",
            "tb303_01",
            "tb303_+1",
            "tb303#1",
            "tb303_4294967296",
        ] {
            assert_eq!(InstrumentId::parse(invalid), None);
        }
    }
}
