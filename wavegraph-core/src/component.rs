//! Typed, host-owned components for patch objects and the resources they use.
//!
//! In entity-component-system (ECS) terms, `E` identifies an entity and `C`
//! is one type of component data. A system can borrow a read-only clip store
//! and a mutable beat-grid store to analyze recordings. The host can schedule
//! that work outside the audio callback while a running patch borrows its
//! [processes](crate::Process).
//!
//! For a process that survives a patch rebind, keep the same host ID. Bytecode
//! object indices are local to a schedule. Give analysis jobs a stable view of
//! the audio and key their results by clip revision. A sampler that switches
//! recordings can then ignore an estimate for an earlier take.
//!
//! ## Two samplers sharing analysis
//!
//! ```rust
//! use wavegraph_core::component::{ComponentStore, ComponentTable};
//!
//! #[derive(Clone, Copy, Debug, Eq, PartialEq)]
//! enum Deck { A, B }
//! #[derive(Clone, Copy, Debug, Eq, PartialEq)]
//! struct ClipRevision(u32);
//! #[derive(Debug)]
//! struct BeatGrid { first_beat_frame: u32 }
//!
//! fn first_beat(
//!     deck: Deck,
//!     selections: &impl ComponentStore<Deck, ClipRevision>,
//!     grids: &impl ComponentStore<ClipRevision, BeatGrid>,
//! ) -> Option<u32> {
//!     let clip = *selections.get(deck)?;
//!     Some(grids.get(clip)?.first_beat_frame)
//! }
//!
//! let mut selections = ComponentTable::<Deck, ClipRevision, 2>::new();
//! let mut grids = ComponentTable::<ClipRevision, BeatGrid, 1>::new();
//! let amen = ClipRevision(1);
//! selections.insert(Deck::A, amen).unwrap();
//! selections.insert(Deck::B, amen).unwrap();
//! assert_eq!(first_beat(Deck::A, &selections, &grids), None);
//!
//! grids.insert(amen, BeatGrid { first_beat_frame: 96 }).unwrap();
//! selections.insert(Deck::A, ClipRevision(2)).unwrap();
//! assert_eq!(first_beat(Deck::A, &selections, &grids), None);
//! assert_eq!(first_beat(Deck::B, &selections, &grids), Some(96));
//! ```
//!
//! A zero-sized component such as `DetectPitch` can mark instances that request
//! analysis. A system can iterate that table, look up each selected clip, and
//! process the missing results. The host schedules analysis and sends any
//! playback changes through the usual frame-timed messages.

/// Read access to component `C` for entities identified by `E`.
///
/// A host can implement this trait for each component type it stores. A lookup
/// returns `None` for an entity without that component. `C` can also be a
/// slice or a trait object if the host exposes a view of its own storage.
///
/// For example, a host can expose borrowed PCM from its existing clip bank:
///
/// ```rust
/// use wavegraph_core::component::ComponentStore;
///
/// struct Clips<'a>(&'a [&'a [i16]]);
///
/// impl ComponentStore<usize, [i16]> for Clips<'_> {
///     fn get(&self, clip: usize) -> Option<&[i16]> {
///         self.0.get(clip).copied()
///     }
/// }
///
/// let samples = [0, 128, -64];
/// let bank = [&samples[..]];
/// assert_eq!(Clips(&bank).get(0), Some(&samples[..]));
/// ```
pub trait ComponentStore<E, C: ?Sized> {
    /// Borrow the entity's component, if present.
    fn get(&self, entity: E) -> Option<&C>;
}

/// Exclusive access to existing components. A read-only host or view can
/// implement [`ComponentStore`] alone.
pub trait ComponentStoreMut<E, C: ?Sized>: ComponentStore<E, C> {
    /// Mutably borrow the entity's component, if present.
    fn get_mut(&mut self, entity: E) -> Option<&mut C>;
}

/// A table of at most `N` entity/component pairs, stored inline.
///
/// Suited to small sets such as the instruments in a rack. Lookup, insertion
/// and removal take linear time in the table's capacity. The host owns entity
/// lifetimes. If it recycles IDs, it must remove their components first or
/// include a generation in the ID to distinguish successive owners.
#[derive(Debug)]
pub struct ComponentTable<E, C, const N: usize> {
    slots: [Option<(E, C)>; N],
}

impl<E, C, const N: usize> ComponentTable<E, C, N> {
    /// Construct an empty table. Components need not implement `Copy` or `Default`.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            slots: [const { None }; N],
        }
    }
}

impl<E, C, const N: usize> Default for ComponentTable<E, C, N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<E: Copy + Eq, C, const N: usize> ComponentTable<E, C, N> {
    fn position(&self, entity: E) -> Option<usize> {
        self.slots
            .iter()
            .position(|slot| matches!(slot, Some((id, _)) if *id == entity))
    }

    /// Attach a component, returning the previous one on replacement.
    ///
    /// # Errors
    /// Returns the supplied component if this is a new entity and the table
    /// is full. Replacing an existing component needs no free slot.
    pub fn insert(&mut self, entity: E, component: C) -> Result<Option<C>, C> {
        if let Some(previous) = self.get_mut(entity) {
            return Ok(Some(core::mem::replace(previous, component)));
        }
        let Some(slot) = self.slots.iter_mut().find(|slot| slot.is_none()) else {
            return Err(component);
        };
        *slot = Some((entity, component));
        Ok(None)
    }

    /// Detach the component, making its slot available for another entity.
    pub fn remove(&mut self, entity: E) -> Option<C> {
        let index = self.position(entity)?;
        self.slots[index].take().map(|(_, component)| component)
    }

    /// Visit attached components with their entity IDs in unspecified order.
    pub fn iter(&self) -> impl Iterator<Item = (E, &C)> {
        self.slots
            .iter()
            .flatten()
            .map(|(id, component)| (*id, component))
    }
}

impl<E: Copy + Eq, C, const N: usize> ComponentStore<E, C> for ComponentTable<E, C, N> {
    fn get(&self, entity: E) -> Option<&C> {
        self.slots[self.position(entity)?].as_ref().map(|(_, c)| c)
    }
}

impl<E: Copy + Eq, C, const N: usize> ComponentStoreMut<E, C> for ComponentTable<E, C, N> {
    fn get_mut(&mut self, entity: E) -> Option<&mut C> {
        let index = self.position(entity)?;
        self.slots[index].as_mut().map(|(_, c)| c)
    }
}
