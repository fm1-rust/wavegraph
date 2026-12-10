use crate::{Chord, Clock, Config};
use wavegraph_core::{Event, midi::MidiMessage};

/// An instrument assignment and the transposition applied to its arpeggio.
/// Include an assignment generation in `target` if a voice can be replaced in place.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Destination<T> {
    /// Host-defined identity receiving the generated notes.
    pub target: T,
    /// Semitone offset, clamped to the MIDI pitch range at output.
    pub transpose: i8,
}

impl<T> Destination<T> {
    fn pitch(&self, note: u8) -> u8 {
        note.saturating_add_signed(self.transpose).min(127)
    }

    fn event(&self, mut event: Event<MidiMessage>) -> Event<MidiMessage> {
        match &mut event.message {
            MidiMessage::On(note) => note.number = self.pitch(note.number),
            MidiMessage::Off(note) => *note = self.pitch(*note),
            MidiMessage::Control(..) => (),
        }
        event
    }

    fn release(&self, note: u8) -> Event<MidiMessage> {
        Event {
            frame: 0,
            port: 0,
            message: MidiMessage::Off(self.pitch(note)),
        }
    }
}

/// The note source that has priority on a musical lane this block.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NoteSource {
    /// The clip may play, including alongside any layered direct keys.
    Clip,
    /// A directly played gate takes priority over the clip.
    Live,
    /// A held or latched chord takes priority over the clip.
    Arpeggiator,
}

/// Coordinates direct keys, a sample-clocked arpeggiator and a sequencer lane.
/// The host owns the clip cursor and chooses which direct gates take priority.
#[derive(Clone, Debug)]
pub struct NoteLane<T> {
    /// Held or latched notes, editable directly or copied from an input task.
    pub chord: Chord,
    clock: Clock,
    destination: Option<Destination<T>>,
}

impl<T: Copy + Eq> NoteLane<T> {
    /// Construct for the same rational sample rate as [`Clock::new`].
    #[must_use]
    pub fn new(numerator: u32, denominator: u32) -> Option<Self> {
        Some(Self {
            chord: Chord::new(),
            clock: Clock::new(numerator, denominator)?,
            destination: None,
        })
    }

    /// Resolve who plays this block and release a previous arpeggio on its original
    /// assignment and pitch. `arp` selects arpeggiated input even when its chord is
    /// empty. With direct input the host can let a held gate take over the clip.
    ///
    /// # Errors
    /// A rejected note-off keeps the old destination and gate for a retry.
    pub fn select<E>(
        &mut self,
        arp: Option<Destination<T>>,
        direct_takes_over: bool,
        mut release: impl FnMut(T, Event<MidiMessage>) -> Result<(), E>,
    ) -> Result<NoteSource, E> {
        let next = arp.filter(|_| !self.chord.is_empty());
        if self.destination != next {
            if let Some(old) = self.destination {
                self.clock.stop(|n| release(old.target, old.release(n)))?;
            }
            self.destination = next;
        }
        Ok(if next.is_some() {
            NoteSource::Arpeggiator
        } else if arp.is_none() && direct_takes_over {
            NoteSource::Live
        } else {
            NoteSource::Clip
        })
    }

    /// Currently gated arpeggio pitch after transposition.
    #[must_use]
    pub fn sounding(&self) -> Option<u8> {
        Some(self.destination?.pitch(self.clock.sounding()?))
    }

    /// Render the selected arpeggio at frame offsets within this block.
    ///
    /// # Errors
    /// Propagates the event sink's error as in [`Clock::render`].
    pub fn render<E>(
        &mut self,
        config: Config,
        bpm: u16,
        frames: usize,
        mut emit: impl FnMut(T, Event<MidiMessage>) -> Result<(), E>,
    ) -> Result<(), E> {
        if let Some(route) = self.destination {
            self.clock.render(&self.chord, config, bpm, frames, |e| {
                emit(route.target, route.event(e))
            })?;
        }
        Ok(())
    }

    /// Advance the selected arpeggio across an inaudible span. Return its old
    /// gate for release at frame zero when audio resumes.
    #[must_use]
    pub fn skip(
        &mut self,
        config: Config,
        bpm: u16,
        frames: usize,
    ) -> Option<(T, Event<MidiMessage>)> {
        let route = self.destination?;
        let note = self.clock.skip(&self.chord, config, bpm, frames)?;
        Some((route.target, route.release(note)))
    }
}
