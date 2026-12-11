//! Independent clip cursors driven by the host's common eight-tick sixteenth.

use super::{PatternClip, Step};
use crate::nodes::Message;
use core::convert::Infallible;
use wavegraph_core::midi::{MidiMessage, Note};
use wavegraph_instrument::Notes as ArticulationKind;
use wavegraph_sequencer::clip::{self, Cursor, HeldNote, Notes, Playback, Source, Suppressed};

const STEP_TICKS: u16 = 8;
const BAR_TICKS: u64 = 128;
const SLIDE: u8 = 102;

/// An untouched step plays the original MIDI, including sub-step timing. Only
/// lanes whose pitches or velocities changed use the step editor's gate.
#[derive(Clone, Debug, Default)]
struct Edit {
    notes: Option<Step>,
    slide: Option<bool>,
    drum_mask: u8,
}

impl Edit {
    fn set_notes(&mut self, source: &Step, notes: Step, drum_mask: u8) {
        self.notes = (drum_mask != 0 || *source != notes).then_some(notes);
        self.drum_mask = drum_mask;
    }

    fn replaces(&self, factory: &Step, pitch: u8, kind: ArticulationKind) -> bool {
        if matches!(kind, ArticulationKind::Bass) {
            return self.notes.is_some() || self.slide.is_some();
        }
        if self.drum_mask != 0
            && kind
                .drum_map()
                .and_then(|lane| lane(pitch))
                .is_some_and(|v| v < 6 && self.drum_mask & (1 << v) != 0)
        {
            return true;
        }
        self.notes.as_ref().is_some_and(|notes| {
            notes.iter().find(|n| n.number == pitch) != factory.iter().find(|n| n.number == pitch)
        })
    }
}

#[derive(Debug)]
struct Slot {
    clip: alloc::sync::Arc<PatternClip>,
    edits: Vec<Edit>,
    loop_steps: u8,
    source_steps: u8,
}

#[derive(Debug)]
struct Articulation {
    held: Notes<bool, 1>,
    // Keys sounding from timed clip events or step edits. Each MIDI pitch owns one bit.
    keys: u128,
    edited_keys: u128,
    // A released factory onset can fall in a later step, even on the same
    // pitch as the edited note now sounding.
    suppressed: Suppressed,
    source_slide: bool,
    sent_slide: bool,
    incoming_slide: Option<bool>,
}

impl Default for Articulation {
    fn default() -> Self {
        Self {
            held: Notes::EMPTY,
            keys: 0,
            edited_keys: 0,
            suppressed: Suppressed::EMPTY,
            source_slide: false,
            sent_slide: false,
            incoming_slide: None,
        }
    }
}

impl Articulation {
    fn release_keys(&mut self, mut keys: u128, emit: &mut impl FnMut(Message)) {
        self.keys &= !keys;
        self.edited_keys &= !keys;
        while keys != 0 {
            let note = u8::try_from(keys.trailing_zeros()).expect("a set MIDI key is below 128");
            keys &= !(1u128 << note);
            emit(Message::Midi(MidiMessage::Off(note)));
        }
    }

    fn release(&mut self, emit: &mut impl FnMut(Message)) {
        self.release_keys(self.keys, emit);
        if let Some(held) = self.held.take(0) {
            emit(Message::Midi(MidiMessage::Off(held.written)));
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
            .unwrap_or(self.source_slide || self.held.get(0).is_some());
        self.held.set(
            0,
            HeldNote {
                written: note.number,
                sounding: note.number,
                tag: edited,
            },
        );
        emit(if legato {
            Message::Slide(note)
        } else {
            Message::Midi(MidiMessage::On(note))
        });
    }
}

impl Source for Slot {
    type Edit = Edit;

    fn event(&self, index: usize) -> Option<clip::Event> {
        self.clip.events.get(index).map(|event| clip::Event {
            tick: event.tick,
            message: event.message,
        })
    }

    fn edit(&self, step: u16) -> Edit {
        self.edits[usize::from(step)].clone()
    }
}

struct HostPlayback<'a, F> {
    slot: &'a Slot,
    voice: &'a mut Articulation,
    notes: ArticulationKind,
    emit: &'a mut F,
}

impl<F: FnMut(Message)> Playback<Edit> for HostPlayback<'_, F> {
    type Error = Infallible;

    fn begin_step(
        &mut self,
        at: clip::Position,
        previous: &Edit,
        next: &Edit,
    ) -> Result<(), Infallible> {
        let replaces_bass = next.notes.is_some() || next.slide.is_some();
        let previous_slide = self.slot.clip.slide[usize::from(at.previous_step)];
        self.voice.incoming_slide = if at.tick == 0 && self.voice.held.get(0).is_none() {
            None
        } else if previous.notes.is_some() || previous.slide.is_some() {
            Some(self.voice.held.get(0).is_some() && previous.slide.unwrap_or(previous_slide))
        } else {
            replaces_bass.then_some(previous_slide)
        };
        if matches!(self.notes, ArticulationKind::Bass) {
            self.voice.sync_slide(self.emit);
            let notes = next
                .notes
                .as_ref()
                .unwrap_or(&self.slot.clip.steps[usize::from(at.step)]);
            if self.voice.incoming_slide == Some(false)
                || notes.is_empty()
                    && (replaces_bass || self.voice.held.get(0).is_some_and(|h| h.tag))
            {
                self.voice.release(self.emit);
            }
        }
        Ok(())
    }

    fn original(
        &mut self,
        at: clip::Position,
        edit: &Edit,
        message: MidiMessage,
    ) -> Result<(), Infallible> {
        let factory = &self.slot.clip.steps[usize::from(at.previous_step)];
        let replace_on =
            matches!(message, MidiMessage::On(n) if edit.replaces(factory, n.number, self.notes));
        if !self.voice.suppressed.permits(message, replace_on, false) {
            return Ok(());
        }
        match message {
            MidiMessage::On(note) if matches!(self.notes, ArticulationKind::Bass) => {
                self.voice.strike(note, false, self.emit)
            }
            MidiMessage::Off(note) => {
                if !matches!(self.notes, ArticulationKind::Bass) {
                    self.voice.keys &= !(1u128 << note);
                    self.voice.edited_keys &= !(1u128 << note);
                    (self.emit)(Message::Midi(message));
                } else if self
                    .voice
                    .held
                    .get(0)
                    .is_some_and(|held| held.written == note && !held.tag)
                {
                    self.voice.release(self.emit);
                }
            }
            MidiMessage::Control(SLIDE, value) if matches!(self.notes, ArticulationKind::Bass) => {
                self.voice.source_slide = value >= 64;
                if self.voice.incoming_slide.is_none() {
                    self.voice.sent_slide = self.voice.source_slide;
                    (self.emit)(Message::ClipControl(SLIDE, value));
                }
            }
            MidiMessage::Control(cc, value) => (self.emit)(Message::ClipControl(cc, value)),
            MidiMessage::On(n) => {
                if matches!(self.notes, ArticulationKind::Pitched) {
                    self.voice.keys |= 1u128 << n.number;
                }
                (self.emit)(Message::Midi(message));
            }
        }
        Ok(())
    }

    fn edited(&mut self, at: clip::Position, edit: &Edit) -> Result<(), Infallible> {
        let i = usize::from(at.step);
        let factory = &self.slot.clip.steps[i];
        let notes = edit.notes.as_ref().unwrap_or(factory);
        if matches!(self.notes, ArticulationKind::Bass)
            && (edit.notes.is_some() || edit.slide.is_some())
        {
            if at.phase == 0 {
                if let Some(&note) = notes.first() {
                    self.voice.strike(note, true, self.emit);
                }
            } else if at.phase == STEP_TICKS / 2 {
                let next = if i + 1 < usize::from(self.slot.loop_steps) {
                    i + 1
                } else {
                    0
                };
                let next_notes = self.slot.edits[next]
                    .notes
                    .as_ref()
                    .unwrap_or(&self.slot.clip.steps[next]);
                if !edit.slide.unwrap_or(self.slot.clip.slide[i]) || next_notes.is_empty() {
                    self.voice.release(self.emit);
                }
            }
        } else if at.phase == 0 && edit.notes.is_some() {
            for &note in notes {
                if edit.replaces(factory, note.number, self.notes) {
                    if matches!(self.notes, ArticulationKind::Pitched) {
                        let key = 1u128 << note.number;
                        self.voice.keys |= key;
                        self.voice.edited_keys |= key;
                    }
                    (self.emit)(Message::Midi(MidiMessage::On(note)));
                }
            }
        } else if matches!(self.notes, ArticulationKind::Pitched) && at.phase == STEP_TICKS / 2 {
            self.voice.release_keys(self.voice.edited_keys, self.emit);
        }
        Ok(())
    }
}

#[derive(Debug)]
pub(crate) struct Bank {
    slots: Vec<Slot>,
    originals: Vec<(alloc::sync::Arc<PatternClip>, u8)>,
    rewind_replaced: bool,
    active: u8,
    requested: u8,
    enabled: bool,
    requested_enable: bool,
    pub(crate) requested_shuffle: bool,
    pub(crate) shuffle: bool,
    notes: ArticulationKind,
    cursor: Cursor<Edit>,
    voice: Articulation,
}

impl Bank {
    pub(crate) fn new(clips: Vec<PatternClip>, notes: wavegraph_instrument::Notes) -> Self {
        let originals: Vec<_> = clips
            .into_iter()
            .map(|mut clip| {
                let source_steps = u8::try_from(clip.steps.len()).expect("validated clip length");
                // Allocate the entire editable grid before entering the audio callback.
                clip.steps.resize(64, Step::new());
                clip.slide.resize(64, false);
                (alloc::sync::Arc::new(clip), source_steps)
            })
            .collect();
        let slots = originals
            .iter()
            .map(|(clip, length)| Slot {
                clip: clip.clone(),
                edits: vec![Edit::default(); 64],
                loop_steps: *length,
                source_steps: *length,
            })
            .collect();
        Self {
            slots,
            originals,
            rewind_replaced: false,
            active: 0,
            requested: 0,
            enabled: true,
            requested_enable: true,
            requested_shuffle: false,
            shuffle: false,
            notes,
            cursor: Cursor::new(Edit::default()),
            voice: Articulation::default(),
        }
    }

    pub(crate) fn select(&mut self, slot: u8) {
        self.requested = slot;
    }

    pub(crate) fn set_loop_steps(&mut self, slot: u8, steps: u8) {
        self.slots[usize::from(slot)].loop_steps = steps;
    }

    pub(crate) fn replace(&mut self, index: u8, saved: &super::SlotSnapshot) {
        let slot = &mut self.slots[usize::from(index)];
        let (clip, length) = &self.originals[usize::from(saved.original)];
        slot.clip = clip.clone();
        slot.source_steps = *length;
        slot.loop_steps = saved.loop_steps;
        slot.edits.fill(Edit::default());
        for (i, (notes, slide)) in saved.steps.iter().zip(&saved.slide).enumerate() {
            let mask = saved.drum_masks.get(i).copied().unwrap_or(0);
            slot.edits[i].set_notes(&clip.steps[i], notes.clone(), mask);
            slot.edits[i].slide = (clip.slide[i] != *slide).then_some(*slide);
        }
        self.rewind_replaced |= self.active == index;
    }

    pub(crate) fn enable(&mut self, enabled: bool) {
        self.requested_enable = enabled;
    }

    pub(crate) fn position(&self) -> (u8, u8) {
        (
            self.active,
            u8::try_from(self.cursor.step()).expect("validated clip length"),
        )
    }

    pub(crate) fn selection(&self) -> (u8, bool) {
        (self.requested, self.requested_enable)
    }

    pub(crate) fn all_notes_off(&mut self) {
        self.voice.held.clear();
        self.voice.keys = 0;
        self.voice.edited_keys = 0;
        self.voice.incoming_slide = None;
        self.voice.source_slide = false;
        self.voice.sent_slide = false;
        self.voice.suppressed = Suppressed::EMPTY;
    }

    pub(crate) fn pause(&mut self, mut emit: impl FnMut(Message)) {
        self.voice.incoming_slide = None;
        self.voice.release(&mut emit);
    }

    pub(crate) fn set_step(&mut self, slot: u8, index: usize, notes: Step, drum_mask: u8) {
        let slot = &mut self.slots[usize::from(slot)];
        slot.edits[index].set_notes(&slot.clip.steps[index], notes, drum_mask);
    }

    pub(crate) fn set_slide(&mut self, slot: u8, index: usize, slide: bool) {
        let slot = &mut self.slots[usize::from(slot)];
        slot.edits[index].slide = (slot.clip.slide[index] != slide).then_some(slide);
    }

    pub(crate) fn reset(&mut self, mut emit: impl FnMut(Message)) {
        self.rewind_replaced = false;
        self.voice.release(&mut emit);
        emit(Message::EndClip);
        self.cursor = Cursor::new(Edit::default());
        self.voice = Articulation::default();
        self.active = self.requested;
        self.enabled = self.requested_enable;
    }

    /// Locate without rendering skipped ticks on the audio thread. Keep the
    /// gate on a lane already crossing the requested boundary.
    pub(crate) fn locate(&mut self, elapsed_bars: u8, mut emit: impl FnMut(Message)) {
        let slot = &self.slots[usize::from(self.requested)];
        let length = u16::from(slot.loop_steps) * STEP_TICKS;
        let elapsed = u16::from(elapsed_bars) * (16 * STEP_TICKS);
        let tick = elapsed
            .checked_rem(length)
            .expect("validated nonempty clip");
        if self.requested == self.active
            && self.requested_enable == self.enabled
            && (self.cursor.tick() == tick || (tick == 0 && self.cursor.tick() == length))
        {
            return;
        }
        self.reset(&mut emit);
        if tick == 0 {
            return;
        }
        let slot = &self.slots[usize::from(self.active)];
        let event = slot.clip.events.partition_point(|event| event.tick < tick);
        let step = tick / STEP_TICKS;
        self.cursor = Cursor::at_step(step, event, slot.edit(step.saturating_sub(1)));
    }

    pub(crate) fn tick(&mut self, global_tick: u64, mut emit: impl FnMut(Message)) {
        if core::mem::take(&mut self.rewind_replaced) {
            self.voice.release(&mut emit);
            emit(Message::EndClip);
            self.voice = Articulation::default();
            self.cursor.rewind();
        }
        let slot = &self.slots[usize::from(self.active)];
        let tick = self.cursor.tick();
        let end = u16::from(slot.loop_steps) * STEP_TICKS;
        let wrap = tick >= end && tick.is_multiple_of(STEP_TICKS);
        if self.enabled && tick == end && slot.loop_steps == slot.source_steps {
            // MIDI clips may end with a note-off exactly on the loop boundary.
            let Ok(()) = self.cursor.read(
                slot,
                &mut HostPlayback {
                    slot,
                    voice: &mut self.voice,
                    notes: self.notes,
                    emit: &mut emit,
                },
            );
        }
        if global_tick.is_multiple_of(BAR_TICKS)
            && (self.requested != self.active || self.enabled != self.requested_enable)
        {
            self.reset(&mut emit);
        } else if wrap {
            // Retain ordinary controller values across a repeat. Only an
            // explicitly edited slide can carry its gate across the boundary.
            if tick > end || !self.voice.held.get(0).is_some_and(|h| h.tag) {
                self.voice.release(&mut emit);
            }
            self.voice.source_slide = false;
            self.voice.suppressed = Suppressed::EMPTY;
            self.cursor.rewind();
        }
        if self.enabled {
            let slot = &self.slots[usize::from(self.active)];
            let Ok(()) = self.cursor.advance(
                slot,
                &mut HostPlayback {
                    slot,
                    voice: &mut self.voice,
                    notes: self.notes,
                    emit: &mut emit,
                },
            );
        } else {
            self.cursor
                .advance_silent(&self.slots[usize::from(self.active)]);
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
    fn duplicated_source_keeps_substep_notes_ccs_and_releases() {
        let events = [
            (1, MidiMessage::Control(74, 95)),
            (3, MidiMessage::On(note(45, 117))),
            (11, MidiMessage::Off(45)),
            (17, MidiMessage::Control(102, 127)),
        ];
        let source = clip(32, &events);
        let saved = crate::SlotSnapshot {
            original: 0,
            steps: source.steps.clone(),
            slide: source.slide.clone(),
            loop_steps: 11,
            drum_masks: Vec::new(),
        };
        let mut original = Bank::new(vec![source.clone()], wavegraph_303::INSTRUMENT.notes);
        let mut copy = Bank::new(vec![source, clip(16, &[])], wavegraph_303::INSTRUMENT.notes);
        original.set_loop_steps(0, 11);
        copy.replace(1, &saved);
        copy.select(1);
        copy.reset(|_| {});
        for t in 0..192 {
            assert_eq!(tick(&mut original, t), tick(&mut copy, t));
        }
    }

    #[test]
    fn pitched_edits_release_their_chord_while_a_timed_note_holds_until_pause() {
        let held = note(60, 100);
        let mut bank = Bank::new(
            vec![clip(
                16,
                &[(0, MidiMessage::On(held)), (12, MidiMessage::Off(60))],
            )],
            wavegraph_instrument::Notes::Pitched,
        );
        bank.set_step(
            0,
            0,
            Step::from_slice(&[held, note(64, 88), note(67, 96)]).expect("organ chord"),
            0,
        );
        assert_eq!(tick(&mut bank, 0).len(), 3);
        for t in 1..4 {
            assert!(tick(&mut bank, t).is_empty());
        }
        assert_eq!(
            tick(&mut bank, 4),
            [64, 67].map(|n| Message::Midi(MidiMessage::Off(n)))
        );
        let mut ended = Vec::new();
        bank.pause(|event| ended.push(event));
        assert_eq!(ended, [Message::Midi(MidiMessage::Off(60))]);
    }

    #[test]
    fn independent_three_and_five_step_loops_exclude_the_next_factory_event() {
        let first = MidiMessage::On(note(36, 100));
        let outside = MidiMessage::On(note(38, 100));
        let phrase = clip(
            16,
            &[
                (0, first),
                (24, MidiMessage::Control(74, 119)),
                (24, outside),
            ],
        );
        let mut three = Bank::new(vec![phrase.clone()], wavegraph_909::INSTRUMENT.notes);
        let mut five = Bank::new(vec![phrase], wavegraph_909::INSTRUMENT.notes);
        three.set_loop_steps(0, 3);
        five.set_loop_steps(0, 5);
        for t in 0..120 {
            let short = tick(&mut three, t);
            assert_eq!(short.contains(&Message::Midi(first)), t % 24 == 0);
            assert!(!short.contains(&Message::Midi(outside)));
            assert!(!short.contains(&Message::ClipControl(74, 119)));
            let long = tick(&mut five, t);
            assert_eq!(long.contains(&Message::Midi(first)), t % 40 == 0);
            assert_eq!(long.contains(&Message::Midi(outside)), t % 40 == 24);
        }
    }

    #[test]
    fn shortening_past_the_playhead_wraps_at_the_next_step_and_retains_edits() {
        let n = note(51, 100);
        let phrase = clip(16, &[]);
        let mut bank = Bank::new(vec![phrase], wavegraph_303::INSTRUMENT.notes);
        bank.set_loop_steps(0, 64);
        bank.set_step(0, 32, Step::from_slice(&[n]).expect("one note"), 0);
        for t in 0..256 {
            tick(&mut bank, t);
        }
        assert!(tick(&mut bank, 256).contains(&Message::Midi(MidiMessage::On(n))));
        bank.set_loop_steps(0, 1);
        for t in 257..264 {
            tick(&mut bank, t);
            assert_eq!(bank.position().1, 32);
        }
        tick(&mut bank, 264);
        assert_eq!(bank.position().1, 0);
        bank.set_loop_steps(0, 64);
        for t in 265..520 {
            tick(&mut bank, t);
        }
        assert!(tick(&mut bank, 520).contains(&Message::Midi(MidiMessage::On(n))));
    }

    #[test]
    fn scene_mute_releases_the_bass_on_the_downbeat_and_reentry_starts_at_zero() {
        let n = note(48, 100);
        let mut bank = Bank::new(
            vec![clip(32, &[(0, MidiMessage::On(n))])],
            wavegraph_303::INSTRUMENT.notes,
        );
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
        let mut bank = Bank::new(vec![first, second], wavegraph_303::INSTRUMENT.notes);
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
        let mut bank = Bank::new(vec![drum], wavegraph_909::INSTRUMENT.notes);
        let snare = note(38, 100);
        bank.set_step(0, 0, Step::from_slice(&[snare, hat]).expect("two notes"), 0);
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
    fn drum_overrides_preserve_repeated_hats_controllers_and_cross_step_releases() {
        let snare = note(40, 99);
        let hat = note(42, 61);
        let events = [
            (1, MidiMessage::On(snare)),
            (2, MidiMessage::On(hat)),
            (3, MidiMessage::Off(42)),
            (5, MidiMessage::Control(20, 76)),
            (5, MidiMessage::On(note(42, 111))),
            (7, MidiMessage::Off(42)),
            (9, MidiMessage::Off(40)),
        ];
        let mut phrase = clip(16, &events);
        // A grid shows one light for both hats. Their source ticks and
        // velocities live in the event stream.
        let original = Step::from_slice(&[snare, hat]).expect("two voices");
        phrase.steps[0] = original.clone();
        let mut bank = Bank::new(vec![phrase], wavegraph_909::INSTRUMENT.notes);
        let play = |bank: &mut Bank| {
            bank.reset(|_| {});
            let mut out = Vec::new();
            for tick in 0..16 {
                bank.tick(tick, |message| out.push((tick, message)));
            }
            out
        };
        let source: Vec<_> = events
            .map(|(tick, msg)| {
                (
                    u64::from(tick),
                    match msg {
                        MidiMessage::Control(cc, v) => Message::ClipControl(cc, v),
                        note => Message::Midi(note),
                    },
                )
            })
            .into();
        let snare_bit = 1 << wavegraph_909::Voice::Snare as usize;
        let hats_and_cc: Vec<_> = source
            .iter()
            .copied()
            .filter(|(_, m)| {
                !matches!(
                    m,
                    Message::Midi(MidiMessage::On(Note { number: 40, .. }) | MidiMessage::Off(40))
                )
            })
            .collect();
        bank.set_step(
            0,
            0,
            Step::from_slice(&[hat]).expect("one voice"),
            snare_bit,
        );
        assert_eq!(play(&mut bank), hats_and_cc);
        // The replacement has the same pitch and velocity as the source.
        // It sounds on tick zero and the original release still belongs to the muted strike.
        bank.set_step(0, 0, original.clone(), snare_bit);
        assert_eq!(
            play(&mut bank),
            [(0, Message::Midi(MidiMessage::On(snare)))]
                .into_iter()
                .chain(hats_and_cc)
                .collect::<Vec<_>>()
        );
        bank.set_step(0, 0, original, 0);
        assert_eq!(play(&mut bank), source);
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
        let mut bank = Bank::new(vec![phrase], wavegraph_303::INSTRUMENT.notes);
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
        let mut bank = Bank::new(vec![phrase], wavegraph_303::INSTRUMENT.notes);
        bank.set_step(0, 1, Step::from_slice(&[edited]).expect("one note"), 0);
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
        bank.set_step(0, 1, Step::new(), 0);
        assert!(tick(&mut bank, 11).is_empty());
        assert_eq!(tick(&mut bank, 12), [Message::Midi(MidiMessage::Off(52))]);
        for t in 13..16 {
            assert!(tick(&mut bank, t).is_empty());
        }
    }
}
