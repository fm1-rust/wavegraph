//! Independent clip cursors driven by the host's common eight-tick sixteenth.

use super::{PatternClip, Step};
use crate::nodes::Message;
use wavegraph_core::midi::{MidiMessage, Note};

const STEP_TICKS: u16 = 8;
const BAR_TICKS: u64 = 128;
const SLIDE: u8 = 102;

/// An untouched step plays the original MIDI, including sub-step timing. Only
/// lanes whose pitches or velocities changed use the step editor's gate.
#[derive(Clone, Debug, Default)]
struct Edit {
    notes: Option<Step>,
    slide: Option<bool>,
}

impl Edit {
    fn replaces(&self, factory: &Step, pitch: u8, bass: bool) -> bool {
        if bass {
            return self.notes.is_some() || self.slide.is_some();
        }
        self.notes.as_ref().is_some_and(|notes| {
            notes.iter().find(|n| n.number == pitch) != factory.iter().find(|n| n.number == pitch)
        })
    }
}

#[derive(Debug)]
struct Slot {
    clip: PatternClip,
    edits: Vec<Edit>,
}

#[derive(Clone, Copy, Debug)]
struct Held {
    number: u8,
    edited: bool,
}

#[derive(Debug, Default)]
struct Cursor {
    tick: u16,
    event: usize,
    step: u8,
    held: Option<Held>,
    // A released factory onset can fall in a later step, even on the same
    // pitch as the edited note now sounding.
    suppressed: u128,
    edit: Edit,
    source_slide: bool,
    sent_slide: bool,
    incoming_slide: Option<bool>,
}

impl Cursor {
    fn release(&mut self, emit: &mut impl FnMut(Message)) {
        if let Some(held) = self.held.take() {
            emit(Message::Midi(MidiMessage::Off(held.number)));
        }
    }

    fn sync_slide(&mut self, emit: &mut impl FnMut(Message)) {
        let slide = self.incoming_slide.unwrap_or(self.source_slide);
        if slide != self.sent_slide {
            self.sent_slide = slide;
            emit(Message::ClipControl(SLIDE, if slide { 127 } else { 0 }));
        }
    }

    fn strike(&mut self, note: Note, edited: bool, emit: &mut impl FnMut(Message)) {
        let legato = self
            .incoming_slide
            .unwrap_or(self.source_slide || self.held.is_some());
        self.held = Some(Held {
            number: note.number,
            edited,
        });
        emit(if legato {
            Message::Slide(note)
        } else {
            Message::Midi(MidiMessage::On(note))
        });
    }

    fn read(&mut self, slot: &Slot, bass: bool, emit: &mut impl FnMut(Message)) {
        let factory = &slot.clip.steps[usize::from(self.step)];
        while let Some(event) = slot.clip.events.get(self.event) {
            if event.tick != self.tick {
                break;
            }
            self.event = self.event.saturating_add(1);
            match event.message {
                MidiMessage::On(n) if self.edit.replaces(factory, n.number, bass) => {
                    self.suppressed |= 1u128 << n.number;
                }
                MidiMessage::On(n) if bass => self.strike(n, false, emit),
                MidiMessage::Off(n) => {
                    let bit = 1u128 << n;
                    if self.suppressed & bit != 0 {
                        self.suppressed &= !bit;
                    } else if !bass {
                        emit(Message::Midi(event.message));
                    } else if self.held.is_some_and(|h| h.number == n && !h.edited) {
                        self.release(emit);
                    }
                }
                MidiMessage::Control(SLIDE, value) if bass => {
                    self.source_slide = value >= 64;
                    if self.incoming_slide.is_none() {
                        self.sent_slide = self.source_slide;
                        emit(Message::ClipControl(SLIDE, value));
                    }
                }
                MidiMessage::Control(cc, value) => emit(Message::ClipControl(cc, value)),
                MidiMessage::On(_) => emit(Message::Midi(event.message)),
            }
        }
    }

    fn advance(&mut self, slot: &Slot, bass: bool, emit: &mut impl FnMut(Message)) {
        let i = usize::from(self.tick / STEP_TICKS);
        let phase = self.tick % STEP_TICKS;
        if phase == 0 {
            // Snapshot once: editing an already sounding step must still
            // release its original note, at the gate it started with.
            let replacement = &slot.edits[i];
            let replaces_bass = replacement.notes.is_some() || replacement.slide.is_some();
            let previous_slide = slot.clip.slide[usize::from(self.step)];
            self.incoming_slide = if self.tick == 0 && self.held.is_none() {
                None
            } else if self.edit.notes.is_some() || self.edit.slide.is_some() {
                Some(self.held.is_some() && self.edit.slide.unwrap_or(previous_slide))
            } else {
                replaces_bass.then_some(previous_slide)
            };
            self.step = u8::try_from(i).expect("validated clip length");
            self.edit = replacement.clone();
            if bass {
                self.sync_slide(emit);
                let notes = self.edit.notes.as_ref().unwrap_or(&slot.clip.steps[i]);
                if self.incoming_slide == Some(false)
                    || notes.is_empty() && (replaces_bass || self.held.is_some_and(|h| h.edited))
                {
                    self.release(emit);
                }
            }
        }
        self.read(slot, bass, emit);
        let factory = &slot.clip.steps[i];
        let notes = self.edit.notes.as_ref().unwrap_or(factory);
        if bass && (self.edit.notes.is_some() || self.edit.slide.is_some()) {
            if phase == 0 {
                if let Some(&note) = notes.first() {
                    self.strike(note, true, emit);
                }
            } else if phase == STEP_TICKS / 2 {
                let next = if i + 1 < slot.edits.len() { i + 1 } else { 0 };
                let next_notes = slot.edits[next]
                    .notes
                    .as_ref()
                    .unwrap_or(&slot.clip.steps[next]);
                if !self.edit.slide.unwrap_or(slot.clip.slide[i]) || next_notes.is_empty() {
                    self.release(emit);
                }
            }
        } else if phase == 0 && self.edit.notes.is_some() {
            for &note in notes {
                if self.edit.replaces(factory, note.number, false) {
                    emit(Message::Midi(MidiMessage::On(note)));
                }
            }
        }
        self.tick = self.tick.saturating_add(1);
    }
}

#[derive(Debug)]
pub(crate) struct Bank {
    slots: Vec<Slot>,
    active: u8,
    requested: u8,
    enabled: bool,
    requested_enable: bool,
    bass: bool,
    cursor: Cursor,
}

impl Bank {
    pub(crate) fn new(clips: Vec<PatternClip>, is_bass: bool) -> Self {
        let slots = clips
            .into_iter()
            .map(|clip| Slot {
                edits: vec![Edit::default(); clip.steps.len()],
                clip,
            })
            .collect();
        Self {
            slots,
            active: 0,
            requested: 0,
            enabled: true,
            requested_enable: true,
            bass: is_bass,
            cursor: Cursor::default(),
        }
    }

    pub(crate) fn select(&mut self, slot: u8) {
        self.requested = slot;
    }

    pub(crate) fn enable(&mut self, enabled: bool) {
        self.requested_enable = enabled;
    }

    pub(crate) fn position(&self) -> (u8, u8) {
        (self.active, self.cursor.step)
    }

    pub(crate) fn all_notes_off(&mut self) {
        self.cursor.held = None;
        self.cursor.incoming_slide = None;
        self.cursor.source_slide = false;
        self.cursor.sent_slide = false;
        self.cursor.suppressed = 0;
    }

    pub(crate) fn pause(&mut self) -> Option<u8> {
        self.cursor.incoming_slide = None;
        self.cursor.held.take().map(|held| held.number)
    }

    pub(crate) fn set_step(&mut self, slot: u8, index: usize, notes: Step) {
        let slot = &mut self.slots[usize::from(slot)];
        slot.edits[index].notes = (slot.clip.steps[index] != notes).then_some(notes);
    }

    pub(crate) fn set_slide(&mut self, slot: u8, index: usize, slide: bool) {
        let slot = &mut self.slots[usize::from(slot)];
        slot.edits[index].slide = (slot.clip.slide[index] != slide).then_some(slide);
    }

    pub(crate) fn reset(&mut self, mut emit: impl FnMut(Message)) {
        self.cursor.release(&mut emit);
        emit(Message::EndClip);
        self.cursor = Cursor::default();
        self.active = self.requested;
        self.enabled = self.requested_enable;
    }

    pub(crate) fn tick(&mut self, global_tick: u64, mut emit: impl FnMut(Message)) {
        let slot = &self.slots[usize::from(self.active)];
        let wrap = usize::from(self.cursor.tick / STEP_TICKS) == slot.clip.steps.len();
        if wrap && self.enabled {
            // MIDI clips may end with a note-off exactly on the loop boundary.
            self.cursor.read(slot, self.bass, &mut emit);
        }
        if global_tick.is_multiple_of(BAR_TICKS)
            && (self.requested != self.active || self.enabled != self.requested_enable)
        {
            self.reset(&mut emit);
        } else if wrap {
            // Retain ordinary controller values across a repeat. Only an
            // explicitly edited slide can carry its gate across the boundary.
            if !self.cursor.held.is_some_and(|h| h.edited) {
                self.cursor.release(&mut emit);
            }
            self.cursor.source_slide = false;
            self.cursor.suppressed = 0;
            self.cursor.event = 0;
            self.cursor.tick = 0;
        }
        if self.enabled {
            self.cursor
                .advance(&self.slots[usize::from(self.active)], self.bass, &mut emit);
        } else {
            self.cursor.step = u8::try_from(self.cursor.tick / STEP_TICKS).expect("four-bar clip");
            self.cursor.tick = self.cursor.tick.saturating_add(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sequencer::ClipEvent;

    fn note(number: u8, velocity: u8) -> Note {
        Note { number, velocity }
    }

    fn clip(length: usize, events: &[(u16, MidiMessage)]) -> PatternClip {
        let mut steps = vec![Step::new(); length];
        let events = events
            .iter()
            .map(|&(tick, message)| {
                if let MidiMessage::On(n) = message {
                    steps[usize::from(tick / STEP_TICKS)]
                        .push(n)
                        .expect("test chord");
                }
                ClipEvent { tick, message }
            })
            .collect();
        PatternClip {
            steps,
            slide: vec![false; length],
            events,
        }
    }

    fn tick(bank: &mut Bank, at: u64) -> Vec<Message> {
        let mut out = Vec::new();
        bank.tick(at, |m| out.push(m));
        out
    }

    #[test]
    fn scene_mute_releases_the_bass_on_the_downbeat_and_reentry_starts_at_zero() {
        let n = note(48, 100);
        let mut bank = Bank::new(vec![clip(32, &[(0, MidiMessage::On(n))])], true);
        assert!(tick(&mut bank, 0).contains(&Message::Midi(MidiMessage::On(n))));
        bank.enable(false);
        for at in 1..128 {
            assert!(tick(&mut bank, at).is_empty());
        }
        assert!(tick(&mut bank, 128).contains(&Message::Midi(MidiMessage::Off(48))));
        for at in 129..256 {
            assert!(tick(&mut bank, at).is_empty());
        }
        bank.enable(true);
        assert!(tick(&mut bank, 256).contains(&Message::Midi(MidiMessage::On(n))));
        assert_eq!(bank.position(), (0, 0));
    }

    #[test]
    fn launch_uses_global_bars_with_independent_local_time_and_releases() {
        let old = note(45, 92);
        let new = note(53, 112);
        let first = clip(
            32,
            &[
                (0, MidiMessage::Control(74, 100)),
                (0, MidiMessage::On(old)),
            ],
        );
        let second = clip(
            16,
            &[(0, MidiMessage::On(new)), (128, MidiMessage::Off(53))],
        );
        let mut bank = Bank::new(vec![first, second], true);
        assert_eq!(
            tick(&mut bank, 0),
            [
                Message::ClipControl(74, 100),
                Message::Midi(MidiMessage::On(old))
            ]
        );
        bank.select(1);
        bank.select(0);
        for t in 1..=128 {
            assert!(tick(&mut bank, t).is_empty());
        }
        assert_eq!(bank.position(), (0, 16));
        bank.select(1);
        for t in 129..256 {
            assert!(tick(&mut bank, t).is_empty());
        }
        assert_eq!(
            tick(&mut bank, 256),
            [
                Message::Midi(MidiMessage::Off(45)),
                Message::EndClip,
                Message::Midi(MidiMessage::On(new)),
            ]
        );
        assert_eq!(bank.position(), (1, 0));
        for t in 257..384 {
            assert!(tick(&mut bank, t).is_empty());
        }
        assert_eq!(
            tick(&mut bank, 384),
            [
                Message::Midi(MidiMessage::Off(53)),
                Message::Midi(MidiMessage::On(new))
            ]
        );
        bank.select(0);
        let mut stopped = Vec::new();
        bank.reset(|m| stopped.push(m));
        assert_eq!(
            stopped,
            [Message::Midi(MidiMessage::Off(53)), Message::EndClip]
        );
        assert_eq!(bank.position(), (0, 0));
    }

    #[test]
    fn editing_one_drum_lane_preserves_other_lanes_and_their_fractional_timing() {
        let hat = note(42, 75);
        let drum = clip(
            16,
            &[
                (1, MidiMessage::On(note(36, 114))),
                (3, MidiMessage::On(hat)),
                (6, MidiMessage::Off(36)),
                (7, MidiMessage::Off(42)),
            ],
        );
        let mut bank = Bank::new(vec![drum], false);
        let snare = note(38, 100);
        bank.set_step(0, 0, Step::from_slice(&[snare, hat]).expect("two notes"));
        assert_eq!(tick(&mut bank, 0), [Message::Midi(MidiMessage::On(snare))]);
        for t in 1..3 {
            assert!(tick(&mut bank, t).is_empty());
        }
        assert_eq!(tick(&mut bank, 3), [Message::Midi(MidiMessage::On(hat))]);
        for t in 4..7 {
            assert!(tick(&mut bank, t).is_empty());
        }
        assert_eq!(tick(&mut bank, 7), [Message::Midi(MidiMessage::Off(42))]);
    }

    #[test]
    fn edited_last_step_can_slide_into_the_first_step_of_the_same_slot() {
        let first = note(38, 90);
        let last = note(45, 105);
        let phrase = clip(
            16,
            &[
                (0, MidiMessage::On(first)),
                (4, MidiMessage::Off(38)),
                (120, MidiMessage::On(last)),
                (124, MidiMessage::Off(45)),
            ],
        );
        let mut bank = Bank::new(vec![phrase], true);
        bank.set_slide(0, 15, true);
        for t in 0..120 {
            tick(&mut bank, t);
        }
        assert_eq!(tick(&mut bank, 120), [Message::Midi(MidiMessage::On(last))]);
        for t in 121..128 {
            assert!(tick(&mut bank, t).is_empty());
        }
        assert_eq!(
            tick(&mut bank, 128),
            [Message::ClipControl(SLIDE, 127), Message::Slide(first)]
        );
        for t in 129..132 {
            assert!(tick(&mut bank, t).is_empty());
        }
        assert_eq!(tick(&mut bank, 132), [Message::Midi(MidiMessage::Off(38))]);
    }

    #[test]
    fn edited_destination_of_factory_slide_uses_the_open_gate_and_ignores_late_offs() {
        let original = note(45, 88);
        let edited = note(52, 116);
        let mut phrase = clip(
            16,
            &[
                (0, MidiMessage::On(original)),
                (8, MidiMessage::Control(SLIDE, 127)),
                (8, MidiMessage::On(note(48, 100))),
                (9, MidiMessage::Off(45)),
                (10, MidiMessage::Control(74, 64)),
                (14, MidiMessage::Off(48)),
            ],
        );
        phrase.slide[0] = true;
        let mut bank = Bank::new(vec![phrase], true);
        bank.set_step(0, 1, Step::from_slice(&[edited]).expect("one note"));
        assert_eq!(
            tick(&mut bank, 0),
            [Message::Midi(MidiMessage::On(original))]
        );
        for t in 1..8 {
            assert!(tick(&mut bank, t).is_empty());
        }
        assert_eq!(
            tick(&mut bank, 8),
            [Message::ClipControl(SLIDE, 127), Message::Slide(edited)]
        );
        assert!(tick(&mut bank, 9).is_empty());
        assert_eq!(tick(&mut bank, 10), [Message::ClipControl(74, 64)]);
        // Change the step while it sounds. Release the struck pitch, not the edit.
        bank.set_step(0, 1, Step::new());
        assert!(tick(&mut bank, 11).is_empty());
        assert_eq!(tick(&mut bank, 12), [Message::Midi(MidiMessage::Off(52))]);
        for t in 13..16 {
            assert!(tick(&mut bank, t).is_empty());
        }
    }
}
