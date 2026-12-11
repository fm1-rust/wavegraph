//! One looping, sixteenth-note pattern belonging to an instrument instance.

pub(crate) mod bank;
pub(crate) mod performance_events;
pub(crate) mod song;

use crate::nodes::Message;
use std::io;
use wavegraph_compiler::Node;
use wavegraph_core::midi::{MidiMessage, Note};

/// Simultaneous notes on one sixteenth. An empty step is a rest.
pub type Step = heapless::Vec<Note, 6>;

pub(crate) type DrumMap = fn(u8) -> Option<usize>;

pub(crate) fn drum_map(kind: &str) -> Option<DrumMap> {
    match kind {
        "tr808" => Some(|pitch| wavegraph_808::Voice::from_midi_note(pitch).map(|v| v as usize)),
        "tr909" => Some(|pitch| wavegraph_909::Voice::from_midi_note(pitch).map(|v| v as usize)),
        _ => None,
    }
}

/// A MIDI event at an exact musical tick (32 ticks per quarter note).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ClipEvent {
    /// Tick relative to the start of the clip. End-of-clip releases can fall on its length.
    pub tick: u16,
    /// A note or controller on the clip's instrument.
    pub message: MidiMessage,
}

/// A timed clip plus its editable sixteenth-note view.
#[derive(Clone, Debug)]
pub struct PatternClip {
    /// One to four bars of step notes in display order.
    pub steps: Vec<Step>,
    /// Outgoing bass slides, one flag per step.
    pub slide: Vec<bool>,
    /// Events in playback order, preserving ordering within each tick.
    pub events: Vec<ClipEvent>,
}

/// An editable bank slot. The original slot supplies the exact MIDI timing,
/// including controller events. The grid holds the musician's note and slide edits.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SlotSnapshot {
    /// Index into this instrument's original bank, even after several copies.
    pub original: u8,
    /// Editable grid, including bars beyond the current loop.
    pub steps: Vec<Step>,
    /// Outgoing slide flags in grid order.
    pub slide: Vec<bool>,
    /// Explicit drum overrides per step in native voice order. An empty vector
    /// leaves every lane implicit, as in projects saved before per-voice edits.
    pub drum_masks: Vec<u8>,
    /// Playback length in sixteenths.
    pub loop_steps: u8,
}

impl SlotSnapshot {
    /// Validate a saved slot against its instrument and source bank.
    ///
    /// # Errors
    /// Returns InvalidInput for an unknown original, invalid grid, or invalid note.
    pub fn validate(&self, kind: &str, originals: usize) -> io::Result<()> {
        let n = self.steps.len();
        let drums = drum_map(kind);
        if usize::from(self.original) >= originals
            || !(16..=64).contains(&n)
            || !n.is_multiple_of(16)
            || self.slide.len() != n
            || !self.drum_masks.is_empty()
                && (self.drum_masks.len() != n
                    || drums.is_none()
                    || self.drum_masks.iter().any(|&mask| mask & !0x3f != 0))
            || self.loop_steps == 0
            || usize::from(self.loop_steps) > n
            || kind != "tb303" && self.slide.iter().any(|s| *s)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid saved slot",
            ));
        }
        for (index, step) in self.steps.iter().enumerate() {
            validate_notes(kind, step)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
            if let Some(&mask) = self.drum_masks.get(index)
                && mask != 0
                && let Some(lane) = drums
            {
                let mut seen = 0;
                for voice in step.iter().filter_map(|n| lane(n.number)) {
                    let bit = mask & (1 << voice);
                    if seen & bit != 0 {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidInput,
                            "two hits on an overridden drum voice",
                        ));
                    }
                    seen |= bit;
                }
            }
        }
        Ok(())
    }
}

/// Launchable clips for a named instrument. Slot zero is initially selected.
#[derive(Clone, Debug)]
pub struct PatternBank {
    /// Instrument alias in the compiled patch.
    pub alias: String,
    /// Up to 256 slots, in button order.
    pub clips: Vec<PatternClip>,
}

/// Launchable clips attached to a musical track. Slot zero is initially selected.
#[derive(Clone, Debug)]
pub struct TrackBank {
    /// Stable track identity in the rack.
    pub track: crate::TrackId,
    /// Up to 256 slots, in button order.
    pub clips: Vec<PatternClip>,
}

impl PatternClip {
    pub(crate) fn validate(&self, kind: &str) -> io::Result<()> {
        let n = self.steps.len();
        let invalid = |why| io::Error::new(io::ErrorKind::InvalidInput, why);
        if !(16..=64).contains(&n) || !n.is_multiple_of(16) || self.slide.len() != n {
            return Err(invalid(
                "a clip needs one to four complete bars of notes and slides",
            ));
        }
        for step in &self.steps {
            validate_notes(kind, step).map_err(invalid)?;
        }
        if kind != "tb303" && self.slide.iter().any(|&slide| slide) {
            return Err(invalid("only bass clips can contain slides"));
        }
        let ticks = n.saturating_mul(8);
        let mut previous = None;
        for event in &self.events {
            if usize::from(event.tick) > ticks || previous.is_some_and(|tick| tick > event.tick) {
                return Err(invalid(
                    "clip events must be ordered and within the clip length",
                ));
            }
            if event.message.encode(0).is_none() {
                return Err(invalid("invalid clip MIDI data"));
            }
            if let MidiMessage::On(note) = event.message {
                validate_notes(kind, &[note]).map_err(invalid)?;
                if usize::from(event.tick) == ticks {
                    return Err(invalid("a note cannot start past the last step"));
                }
            }
            previous = Some(event.tick);
        }
        Ok(())
    }
}

/// A snapshot of a native instrument's editable pattern from a compiled patch.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Pattern {
    /// Native node ID in this host session.
    pub node: u8,
    /// Name declared by the patch.
    pub alias: String,
    /// Native instrument kind, such as `tb303` or `tr909`.
    pub kind: String,
    /// Editable sixteenths. Bank slots can loop over a shorter prefix of this grid.
    /// See [`Editor::slot_loop_steps`](crate::Editor::slot_loop_steps).
    pub steps: Vec<Step>,
    /// Per-step 303 slide-out flags. A marked note holds its gate into the next
    /// pitched step, including across the loop boundary. Other instruments ignore these.
    pub slide: Vec<bool>,
}

impl Pattern {
    /// Check a replacement against this instrument's note map and pattern length.
    ///
    /// # Errors
    /// Returns an error for an absent step, duplicate or unmapped drum hit,
    /// invalid MIDI data, or a chord on a monophonic instrument.
    pub fn validate(&self, index: usize, step: &Step) -> io::Result<()> {
        if index >= self.steps.len() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "step outside pattern",
            ));
        }
        validate_notes(&self.kind, step)
            .map_err(|reason| io::Error::new(io::ErrorKind::InvalidInput, reason))
    }
}

fn validate_notes(kind: &str, notes: &[Note]) -> Result<(), &'static str> {
    let drums = drum_map(kind);
    for (index, note) in notes.iter().enumerate() {
        if note.number >= 128 || !(1..=127).contains(&note.velocity) {
            return Err("invalid MIDI note or velocity");
        }
        let mapped = if kind == "tb303" {
            notes.len() == 1
        } else {
            drums.is_some_and(|lane| lane(note.number).is_some())
        };
        if !mapped {
            return Err("instrument cannot play these notes");
        }
        if notes[..index]
            .iter()
            .any(|earlier| earlier.number == note.number)
        {
            return Err("repeated hit");
        }
    }
    Ok(())
}

#[derive(Debug)]
pub(crate) struct Sequence {
    pub(crate) pattern: Pattern,
    pub(crate) bank: Option<bank::Bank>,
    held: Option<u8>,
}

impl Sequence {
    pub(crate) fn from_node(id: u8, node: &Node) -> Result<Self, String> {
        let steps = match node.options.iter().find(|(key, _)| key == "steps") {
            Some((_, text)) => Self::parse(&node.kind, text)?,
            None => Vec::new(),
        };
        Ok(Self {
            pattern: Pattern {
                node: id,
                kind: node.kind.clone(),
                alias: node.alias.clone(),
                slide: vec![false; steps.len()],
                steps,
            },
            held: None,
            bank: None,
        })
    }

    fn parse(kind: &str, text: &str) -> Result<Vec<Step>, String> {
        let mut steps = Vec::new();
        for (step, token) in (1..).zip(text.split(',')) {
            if step > 64 {
                return Err("a pattern holds up to 64 sixteenths".into());
            }
            let mut notes = Step::new();
            if token != "-" {
                for pitch in token.split('+') {
                    let (digits, velocity) =
                        pitch.strip_suffix('!').map_or((pitch, 88), |n| (n, 116));
                    let number: u8 = digits
                        .parse()
                        .ok()
                        .filter(|n: &u8| *n < 128)
                        .ok_or_else(|| format!("invalid note '{pitch}' at step {step}"))?;
                    notes
                        .push(Note { number, velocity })
                        .map_err(|_| format!("too many hits at step {step}"))?;
                }
                validate_notes(kind, &notes).map_err(|reason| {
                    format!("{kind} cannot play '{token}' at step {step}: {reason}")
                })?;
            }
            steps.push(notes);
        }
        Ok(steps)
    }

    #[allow(
        clippy::cast_possible_truncation,
        clippy::arithmetic_side_effects,
        reason = "Modulo the non-empty pattern length bounds the result to a valid usize index."
    )]
    fn index(&self, step: u64) -> usize {
        (step % self.pattern.steps.len() as u64) as usize
    }

    pub(crate) fn reset(&mut self) {
        self.held = None;
    }

    pub(crate) fn pause(&mut self) -> Option<u8> {
        if let Some(bank) = &mut self.bank {
            bank.pause()
        } else {
            self.held.take()
        }
    }

    pub(crate) fn step(&mut self, step: u64, mut emit: impl FnMut(Message)) {
        if self.pattern.steps.is_empty() {
            return;
        }
        let index = self.index(step);
        let notes = &self.pattern.steps[index];
        if self.pattern.kind == "tb303" {
            let held = self.held.take();
            let previous = index
                .checked_sub(1)
                .unwrap_or_else(|| self.pattern.steps.len().saturating_sub(1));
            let legato = held.is_some() && self.pattern.slide[previous] && !notes.is_empty();
            // The destination or slide flag may have changed since the halfway edge.
            if let Some(number) = held
                && !legato
            {
                emit(Message::Midi(MidiMessage::Off(number)));
            }
            if let Some(&note) = notes.first() {
                self.held = Some(note.number);
                emit(if legato {
                    Message::Slide(note)
                } else {
                    Message::Midi(MidiMessage::On(note))
                });
            }
        } else {
            for &note in notes {
                emit(Message::Midi(MidiMessage::On(note)));
            }
        }
    }

    /// Release the note actually struck even if its step has since been edited.
    pub(crate) fn release(&mut self, step: u64, mut emit: impl FnMut(Message)) {
        if let Some(number) = self.held {
            let index = self.index(step);
            let next = self.index(step.wrapping_add(1));
            if !self.pattern.slide[index] || self.pattern.steps[next].is_empty() {
                emit(Message::Midi(MidiMessage::Off(number)));
                self.held = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sequence(kind: &str, steps: &str) -> Sequence {
        Sequence::from_node(
            0,
            &Node {
                alias: "voice".into(),
                kind: kind.into(),
                options: vec![("steps".into(), steps.into())],
                line: 1,
            },
        )
        .expect("valid test pattern")
    }

    #[test]
    fn a_bass_pattern_loops_with_rests_accents_and_note_offs() {
        let mut sequence = sequence("tb303", "38!,45,-");
        let mut messages = Vec::new();
        for step in 0..4 {
            sequence.step(step, |m| messages.push(m));
            sequence.release(step, |m| messages.push(m));
        }
        let first = MidiMessage::On(Note {
            number: 38,
            velocity: 116,
        });
        assert_eq!(
            messages,
            [
                first,
                MidiMessage::Off(38),
                MidiMessage::On(Note {
                    number: 45,
                    velocity: 88
                }),
                MidiMessage::Off(45),
                first,
                MidiMessage::Off(38)
            ]
            .map(Message::Midi)
        );
    }

    #[test]
    fn editing_a_held_step_releases_the_original_note() {
        let mut sequence = sequence("tb303", "38");
        sequence.step(0, |_| {});
        sequence.pattern.steps[0].clear();
        let mut released = None;
        sequence.release(0, |m| released = Some(m));
        assert_eq!(released, Some(Message::Midi(MidiMessage::Off(38))));
    }

    #[test]
    fn slide_across_loop_holds_the_gate_and_preserves_destination_accent() {
        let mut sequence = sequence("tb303", "38!,45");
        sequence.pattern.slide[1] = true;
        let mut messages = Vec::new();
        sequence.step(1, |m| messages.push(m));
        sequence.release(1, |m| messages.push(m));
        sequence.step(2, |m| messages.push(m));
        sequence.release(2, |m| messages.push(m));
        assert_eq!(
            messages,
            [
                Message::Midi(MidiMessage::On(Note {
                    number: 45,
                    velocity: 88
                })),
                Message::Slide(Note {
                    number: 38,
                    velocity: 116
                }),
                Message::Midi(MidiMessage::Off(38)),
            ]
        );
    }

    #[test]
    fn removing_a_slide_destination_between_edges_closes_the_gate() {
        let mut sequence = sequence("tb303", "38,45");
        sequence.pattern.slide[0] = true;
        sequence.step(0, |_| {});
        let mut messages = Vec::new();
        sequence.release(0, |m| messages.push(m));
        sequence.pattern.steps[1].clear();
        sequence.step(1, |m| messages.push(m));
        assert_eq!(messages, [Message::Midi(MidiMessage::Off(38))]);
    }

    #[test]
    fn drum_chords_use_the_kits_midi_map() {
        let mut sequence = sequence("tr909", "36+42!,39");
        let mut hits = Vec::new();
        sequence.step(0, |m| hits.push(m));
        sequence.release(0, |m| hits.push(m));
        assert_eq!(hits.len(), 2);
        assert!(Sequence::parse("tr808", "36+38+42+46+39+56").is_ok());
        assert!(Sequence::parse("tr808", "51").is_err());
        assert!(Sequence::parse("tb303", "45+48").is_err());
        assert!(Sequence::parse("tr909", "36+36").is_err());
        assert!(Sequence::parse("tr909", "-,,36").is_err());
    }
}
