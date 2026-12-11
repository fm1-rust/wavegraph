//! Storage-independent clip playback, edit snapshots and note ownership.
//!
//! A [`Cursor`] borrows its source only while advancing. The source can read
//! packed flash events, a host-owned vector, or an edit store. Articulation and
//! routing are supplied by [`Playback`]; the cursor owns event ordering and
//! snapshots each edit exactly once at the beginning of its sixteenth.

use wavegraph_core::midi::MidiMessage;

/// Ticks in one sixteenth at 32 pulses per quarter note.
pub const STEP_TICKS: u16 = 8;

/// A source event at an exact offset from the start of its clip.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Event {
    /// Offset in 32-PPQN ticks. Releases may occur on the loop boundary.
    pub tick: u16,
    /// Message to dispatch at this offset.
    pub message: MidiMessage,
}

/// Borrowed access to musical events and the current edits of one clip.
///
/// Events must be ordered by tick; ordering among events at the same tick is
/// preserved. The host validates lengths and event data before playback.
pub trait Source {
    /// One step's edit snapshot. Cloning this value must not allocate.
    type Edit: Clone;

    /// Read an event by its stable index, or return `None` at the end.
    fn event(&self, index: usize) -> Option<Event>;

    /// Read the current edit of a zero-based sixteenth.
    fn edit(&self, step: u16) -> Self::Edit;
}

/// Position supplied to an articulation adapter.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Position {
    /// Tick from the start of the clip.
    pub tick: u16,
    /// Current zero-based sixteenth.
    pub step: u16,
    /// Tick within the sixteenth, from zero through seven.
    pub phase: u16,
    /// Step belonging to the latched snapshot, including across a loop boundary.
    /// During `begin_step` this is the outgoing step; after latching it is the
    /// current step. An original end-boundary release still sees the last step.
    pub previous_step: u16,
}

/// Instrument-independent articulation policy and a host's event destination.
///
/// Callbacks run in order: step transition, original events, edited events.
/// They must not allocate or block on the audio thread. A failed callback stops
/// the current tick; the host should reset playback before retrying a failed
/// render, since an earlier callback may already have emitted an event.
pub trait Playback<E> {
    /// Failure reported by the host's bounded event destination.
    type Error;

    /// Reconcile the outgoing edit with the incoming edit at a step boundary.
    ///
    /// # Errors
    /// Returns an error if a required release or articulation event cannot be emitted.
    fn begin_step(&mut self, position: Position, previous: &E, next: &E)
    -> Result<(), Self::Error>;

    /// Apply an original event, preserving its exact offset and stream order.
    ///
    /// # Errors
    /// Returns an error if the event cannot be delivered.
    fn original(
        &mut self,
        position: Position,
        edit: &E,
        message: MidiMessage,
    ) -> Result<(), Self::Error>;

    /// Emit edited notes and gate releases after the original events.
    ///
    /// # Errors
    /// Returns an error if an edited event cannot be delivered.
    fn edited(&mut self, position: Position, edit: &E) -> Result<(), Self::Error>;
}

/// Independent playback position and the edit that owns the current note gate.
#[derive(Clone, Copy, Debug)]
pub struct Cursor<E> {
    tick: u16,
    event: usize,
    step: u16,
    edit: E,
}

impl<E> Cursor<E> {
    /// Start at the first tick, using an unedited snapshot before the first onset.
    #[must_use]
    pub const fn new(empty: E) -> Self {
        Self {
            tick: 0,
            event: 0,
            step: 0,
            edit: empty,
        }
    }

    /// Locate to a sixteenth. Supply the index of the first event at or after
    /// the new tick and the preceding step's edit snapshot.
    #[must_use]
    pub const fn at_step(step: u16, event: usize, previous_edit: E) -> Self {
        Self {
            tick: step.saturating_mul(STEP_TICKS),
            event,
            step: step.saturating_sub(1),
            edit: previous_edit,
        }
    }

    /// Tick at which the next call to [`advance`](Self::advance) will play.
    #[must_use]
    pub const fn tick(&self) -> u16 {
        self.tick
    }

    /// Most recently entered sixteenth.
    #[must_use]
    pub const fn step(&self) -> u16 {
        self.step
    }

    /// Snapshot latched at the most recent step boundary.
    #[must_use]
    pub const fn edit(&self) -> &E {
        &self.edit
    }

    /// Repeat the source while retaining the previous step's articulation.
    ///
    /// Call [`read`](Self::read) first to consume releases exactly on the old
    /// clip's end. Hosts that cut gates at repeats can instead replace the cursor.
    pub fn rewind(&mut self) {
        self.tick = 0;
        self.event = 0;
    }

    fn position(&self) -> Position {
        Position {
            tick: self.tick,
            step: self.tick / STEP_TICKS,
            phase: self.tick % STEP_TICKS,
            previous_step: self.step,
        }
    }

    /// Advance a muted lane without taking an edit snapshot or emitting events.
    ///
    /// Original events at this tick are consumed so resuming cannot become stuck
    /// behind an old event. The next step boundary takes a fresh edit snapshot;
    /// hosts that resume midway through a step retain the previous snapshot.
    pub fn advance_silent<S: Source<Edit = E>>(&mut self, source: &S)
    where
        E: Clone,
    {
        while source
            .event(self.event)
            .is_some_and(|event| event.tick <= self.tick)
        {
            self.event = self.event.saturating_add(1);
        }
        self.step = self.tick / STEP_TICKS;
        self.tick = self.tick.saturating_add(1);
    }

    /// Read original events at the current tick, including an end-boundary release.
    ///
    /// # Errors
    /// Returns the first error from the playback destination.
    pub fn read<S, P>(&mut self, source: &S, playback: &mut P) -> Result<(), P::Error>
    where
        S: Source<Edit = E>,
        P: Playback<E>,
        E: Clone,
    {
        let position = self.position();
        while let Some(event) = source.event(self.event) {
            if event.tick != self.tick {
                break;
            }
            self.event = self.event.saturating_add(1);
            playback.original(position, &self.edit, event.message)?;
        }
        Ok(())
    }

    /// Play one tick, reading the edit store only at the start of a sixteenth.
    ///
    /// # Errors
    /// Returns the first error from the playback destination.
    pub fn advance<S, P>(&mut self, source: &S, playback: &mut P) -> Result<(), P::Error>
    where
        S: Source<Edit = E>,
        P: Playback<E>,
        E: Clone,
    {
        let position = self.position();
        if position.phase == 0 {
            let next = source.edit(position.step);
            playback.begin_step(position, &self.edit, &next)?;
            self.step = position.step;
            self.edit = next;
        }
        self.read(source, playback)?;
        playback.edited(self.position(), &self.edit)?;
        self.tick = self.tick.saturating_add(1);
        Ok(())
    }
}

/// Written and sounding identity of one note owned by a clip.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HeldNote<T = ()> {
    /// Pitch in the source; pairs with the source's note-off.
    pub written: u8,
    /// Pitch sent to the instrument, frozen at note-on.
    pub sounding: u8,
    /// Optional articulation provenance, such as an edited-note marker.
    pub tag: T,
}

/// Bounded note ownership, separate from notes played by a keyboard or MIDI input.
#[derive(Clone, Copy, Debug)]
pub struct Notes<T: Copy, const N: usize>([Option<HeldNote<T>>; N]);

impl<T: Copy, const N: usize> Notes<T, N> {
    /// Empty ownership ledger.
    pub const EMPTY: Self = Self([None; N]);

    /// Notes still owned by this clip, including empty slots.
    pub fn iter(&self) -> core::slice::Iter<'_, Option<HeldNote<T>>> {
        self.0.iter()
    }

    /// Mutable slots, used when releasing every owned note.
    pub fn iter_mut(&mut self) -> core::slice::IterMut<'_, Option<HeldNote<T>>> {
        self.0.iter_mut()
    }

    /// One currently owned note.
    #[must_use]
    pub fn get(&self, index: usize) -> Option<HeldNote<T>> {
        self.0.get(index).copied().flatten()
    }

    /// Take ownership of one slot. Invalid indices are ignored.
    pub fn set(&mut self, index: usize, note: HeldNote<T>) {
        if let Some(slot) = self.0.get_mut(index) {
            *slot = Some(note);
        }
    }

    /// Remove one owned note without emitting a release.
    pub fn take(&mut self, index: usize) -> Option<HeldNote<T>> {
        self.0.get_mut(index)?.take()
    }

    /// Reuse the slot for a repeated written pitch, or the first empty slot.
    #[must_use]
    pub fn slot(&self, written: u8) -> Option<usize> {
        self.0
            .iter()
            .position(|n| n.is_some_and(|n| n.written == written))
            .or_else(|| self.0.iter().position(Option::is_none))
    }

    /// Find a note by the pitch in its source.
    #[must_use]
    pub fn find(&self, written: u8) -> Option<usize> {
        self.0
            .iter()
            .position(|n| n.is_some_and(|n| n.written == written))
    }

    /// Release a slot, returning its sounding pitch only for its final owner.
    ///
    /// Transposition can map two written pitches onto the same MIDI limit. The
    /// first source release must not silence the note still owned by the second.
    pub fn release(&mut self, index: usize) -> Option<u8> {
        let pitch = self.take(index)?.sounding;
        (!self.0.iter().flatten().any(|n| n.sounding == pitch)).then_some(pitch)
    }

    /// Forget notes after an external all-notes-off operation.
    pub fn clear(&mut self) {
        self.0.fill(None);
    }
}

/// Factory note-on/off pairing when an edit replaces only part of a MIDI clip.
/// Native-width words avoid wide integer operations on embedded processors.
#[derive(Clone, Copy, Debug, Default)]
pub struct Suppressed([u32; 4]);

impl Suppressed {
    /// No suppressed note-ons.
    pub const EMPTY: Self = Self([0; 4]);

    /// Remember that a factory note's eventual release must be suppressed.
    pub fn cut(&mut self, pitch: u8) {
        if let Some(word) = self.0.get_mut(usize::from(pitch / 32)) {
            *word |= 1 << (pitch % 32);
        }
    }

    /// Decide whether an original message survives the current edit.
    ///
    /// `replace_on` applies only to note-ons. `protect_off` identifies an edited
    /// gate that currently owns this pitch and must not be closed by an old off.
    pub fn permits(&mut self, message: MidiMessage, replace_on: bool, protect_off: bool) -> bool {
        match message {
            MidiMessage::On(note) if replace_on => {
                self.cut(note.number);
                false
            }
            MidiMessage::Off(pitch) => {
                let Some(word) = self.0.get_mut(usize::from(pitch / 32)) else {
                    return false;
                };
                let bit = 1 << (pitch % 32);
                let pass = *word & bit == 0;
                *word &= !bit;
                pass && !protect_off
            }
            _ => true,
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate alloc;
    use super::*;
    use alloc::vec::Vec;
    use core::cell::Cell;
    use wavegraph_core::midi::Note;

    struct Clip {
        edit: Cell<u8>,
        reads: Cell<usize>,
        events: [Event; 3],
    }

    impl Source for Clip {
        type Edit = u8;
        fn event(&self, index: usize) -> Option<Event> {
            self.events.get(index).copied()
        }
        fn edit(&self, _: u16) -> u8 {
            self.reads.set(self.reads.get().saturating_add(1));
            self.edit.get()
        }
    }

    #[derive(Default)]
    struct Sink(Vec<(u16, u8, MidiMessage)>);

    impl Playback<u8> for Sink {
        type Error = core::convert::Infallible;
        fn begin_step(&mut self, _: Position, _: &u8, _: &u8) -> Result<(), Self::Error> {
            Ok(())
        }
        fn original(
            &mut self,
            at: Position,
            edit: &u8,
            msg: MidiMessage,
        ) -> Result<(), Self::Error> {
            self.0.push((at.tick, *edit, msg));
            Ok(())
        }
        fn edited(&mut self, _: Position, _: &u8) -> Result<(), Self::Error> {
            Ok(())
        }
    }

    #[test]
    fn edits_are_latched_and_substep_and_boundary_events_keep_their_order() {
        let note = Note {
            number: 60,
            velocity: 90,
        };
        let clip = Clip {
            edit: Cell::new(1),
            reads: Cell::new(0),
            events: [
                Event {
                    tick: 3,
                    message: MidiMessage::Control(74, 80),
                },
                Event {
                    tick: 3,
                    message: MidiMessage::On(note),
                },
                Event {
                    tick: 8,
                    message: MidiMessage::Off(60),
                },
            ],
        };
        let mut cursor = Cursor::new(0);
        let mut sink = Sink::default();
        cursor.advance(&clip, &mut sink).expect("infallible");
        clip.edit.set(2);
        for _ in 1..8 {
            cursor.advance(&clip, &mut sink).expect("infallible");
        }
        cursor.read(&clip, &mut sink).expect("infallible");
        assert_eq!(clip.reads.get(), 1);
        assert_eq!(
            sink.0,
            [
                (3, 1, MidiMessage::Control(74, 80)),
                (3, 1, MidiMessage::On(note)),
                (8, 1, MidiMessage::Off(60)),
            ]
        );
        cursor.rewind();
        cursor.advance(&clip, &mut sink).expect("infallible");
        assert_eq!(cursor.edit(), &2);
    }

    #[test]
    fn note_ownership_survives_transpose_changes_and_clamped_pitch_aliases() {
        let mut notes = Notes::<(), 4>::EMPTY;
        notes.set(
            0,
            HeldNote {
                written: 120,
                sounding: 127,
                tag: (),
            },
        );
        notes.set(
            1,
            HeldNote {
                written: 124,
                sounding: 127,
                tag: (),
            },
        );
        assert_eq!(notes.release(0), None);
        assert_eq!(notes.release(1), Some(127));
        notes.set(
            0,
            HeldNote {
                written: 60,
                sounding: 72,
                tag: (),
            },
        );
        assert_eq!(notes.release(0), Some(72));
    }

    #[test]
    fn muted_ticks_consume_source_events_before_playback_resumes() {
        let clip = Clip {
            edit: Cell::new(1),
            reads: Cell::new(0),
            events: [
                Event {
                    tick: 0,
                    message: MidiMessage::Control(74, 10),
                },
                Event {
                    tick: 2,
                    message: MidiMessage::Control(74, 20),
                },
                Event {
                    tick: 3,
                    message: MidiMessage::Control(74, 30),
                },
            ],
        };
        let mut cursor = Cursor::new(0);
        cursor.advance_silent(&clip);
        cursor.advance_silent(&clip);
        let mut sink = Sink::default();
        cursor.advance(&clip, &mut sink).expect("infallible");
        cursor.advance(&clip, &mut sink).expect("infallible");
        assert_eq!(
            sink.0,
            [
                (2, 0, MidiMessage::Control(74, 20)),
                (3, 0, MidiMessage::Control(74, 30)),
            ]
        );
        assert_eq!(clip.reads.get(), 0);
    }

    #[test]
    fn suppressed_release_is_consumed_once_across_step_boundaries() {
        let mut suppressed = Suppressed::EMPTY;
        let on = MidiMessage::On(Note {
            number: 48,
            velocity: 100,
        });
        assert!(!suppressed.permits(on, true, false));
        assert!(!suppressed.permits(MidiMessage::Off(48), false, false));
        assert!(suppressed.permits(on, false, false));
        assert!(suppressed.permits(MidiMessage::Off(48), false, false));
    }
}
