use super::{BankStep, Editor, unknown_slot};
use crate::Note;
use crate::sequencer::{DrumMap, Step};
use std::io;
use wavegraph_sequencer::drum::{DrumEdit, DrumStep};

/// A change to one slot and sixteenth in an atomic bank import.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BankEdit {
    /// Replace the visible notes and outgoing slide.
    Notes(BankStep),
    /// Set the six drum overrides in the instrument's native voice order.
    Drums {
        /// Native instrument node.
        node: u8,
        /// Zero-based bank slot.
        slot: u8,
        /// Sixteenth within the clip.
        index: usize,
        /// Source, rest, or replacement hit for each voice.
        edits: DrumStep<6>,
    },
}

#[derive(Debug)]
pub(crate) struct DrumSlot {
    source: Vec<Step>,
    // Explicit grid hits can look identical to off-grid source events.
    masks: Vec<u8>,
    lane: DrumMap,
}

impl DrumSlot {
    pub(super) fn new(source: &[Step], lane: DrumMap) -> Self {
        Self {
            source: source.to_vec(),
            masks: vec![0; source.len().max(64)],
            lane,
        }
    }
}

/// A destination's edits can refer to another slot's original clip after Duplicate.
pub(super) struct DrumGrid<'a> {
    source: &'a [Step],
    pub(super) masks: &'a [u8],
    lane: DrumMap,
}

impl DrumGrid<'_> {
    fn source(&self, index: usize) -> &[Note] {
        self.source.get(index).map_or(&[], |s| s.as_slice())
    }

    fn lane_notes<'a>(
        &self,
        notes: &'a [Note],
        lane: usize,
    ) -> impl Iterator<Item = Note> + Clone + 'a {
        let map = self.lane;
        notes
            .iter()
            .copied()
            .filter(move |n| map(n.number) == Some(lane))
    }

    fn edits(&self, index: usize, notes: &Step) -> DrumStep<6> {
        let lanes = core::array::from_fn(|lane| {
            let mut live = self.lane_notes(notes, lane);
            // Whole-step callers express edits by changing notes. Lane callers
            // can explicitly replace a hit even at the original velocity.
            if self.masks[index] & (1 << lane) == 0
                && live.clone().eq(self.lane_notes(self.source(index), lane))
            {
                DrumEdit::Inherit
            } else {
                live.next().map_or(DrumEdit::Erase, DrumEdit::Hit)
            }
        });
        DrumStep { lanes }
    }

    pub(super) fn retain_mask(&self, index: usize, old: &Step, new: &Step) -> u8 {
        (0..6).fold(self.masks[index], |mask, lane| {
            if self.lane_notes(old, lane).eq(self.lane_notes(new, lane)) {
                mask
            } else {
                mask & !(1 << lane)
            }
        })
    }

    fn validate(&self, lane: usize, edit: DrumEdit) -> io::Result<()> {
        if let DrumEdit::Hit(n) = edit
            && ((self.lane)(n.number) != Some(lane) || !(1..=127).contains(&n.velocity))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid hit for drum voice",
            ));
        }
        Ok(())
    }

    pub(super) fn project(&self, index: usize, edits: DrumStep<6>) -> io::Result<(Step, u8)> {
        let mut mask = 0;
        for (lane, edit) in edits.lanes.into_iter().enumerate() {
            self.validate(lane, edit)?;
            mask |= u8::from(edit.overrides_source()) << lane;
        }
        Ok((
            step_notes(edits.notes(self.source(index), self.lane))?,
            mask,
        ))
    }
}

fn step_notes(notes: impl Iterator<Item = Note>) -> io::Result<Step> {
    let mut step = Step::new();
    for note in notes {
        step.push(note)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "too many drum hits"))?;
    }
    Ok(step)
}

impl Editor {
    fn drum_grid(&self, node: u8, slot: u8, original: u8) -> Option<DrumGrid<'_>> {
        let (_, slots) = self.drum_slots.iter().find(|(id, _)| *id == node)?;
        let destination = slots.get(usize::from(slot))?;
        Some(DrumGrid {
            source: &slots.get(usize::from(original))?.source,
            masks: &destination.masks,
            lane: destination.lane,
        })
    }

    pub(super) fn drum_slot(&self, node: u8, slot: u8) -> Option<DrumGrid<'_>> {
        self.drum_grid(node, slot, self.slot_original(node, slot).unwrap_or(slot))
    }

    pub(super) fn restore_drum_masks(&mut self, node: u8, slot: u8, masks: &[u8]) {
        if let Some((_, grids)) = self.drum_slots.iter_mut().find(|(id, _)| *id == node) {
            let stored = &mut grids[usize::from(slot)].masks;
            stored[..masks.len()].copy_from_slice(masks);
            stored[masks.len()..].fill(0);
        }
    }

    pub(super) fn store_drum_mask(&mut self, node: u8, slot: u8, index: usize, mask: u8) {
        if let Some((_, grids)) = self.drum_slots.iter_mut().find(|(id, _)| *id == node) {
            grids[usize::from(slot)].masks[index] = mask;
        }
    }

    /// Read all six overrides in the kit's native voice order, including silent overrides.
    #[must_use]
    pub fn drum_step(&self, node: u8, slot: u8, index: usize) -> Option<DrumStep<6>> {
        let notes = self.slot_pattern(node, slot)?.steps.get(index)?;
        Some(self.drum_slot(node, slot)?.edits(index, notes))
    }

    /// Export a step relative to the destination's own factory clip. A copied
    /// slot can be shorter or inherit a different clip from that destination.
    #[must_use]
    pub fn drum_step_for_export(&self, node: u8, slot: u8, index: usize) -> Option<DrumStep<6>> {
        let pattern = self.slot_pattern(node, slot)?;
        let grid = self.drum_grid(node, slot, slot)?;
        grid.masks.get(index)?;
        Some(grid.edits(index, pattern.steps.get(index).unwrap_or(&Step::new())))
    }

    /// Apply an imported six-voice step to a snapshot using its original clip.
    ///
    /// # Errors
    /// Returns InvalidInput for an unknown drum source, step, or invalid hit.
    pub fn set_snapshot_drum_step(
        &self,
        node: u8,
        saved: &mut crate::SlotSnapshot,
        index: usize,
        edits: DrumStep<6>,
    ) -> io::Result<()> {
        let grid = self
            .drum_grid(node, saved.original, saved.original)
            .ok_or_else(unknown_slot)?;
        let (notes, mask) = grid.project(index, edits)?;
        let step = saved.steps.get_mut(index).ok_or_else(unknown_slot)?;
        *step = notes;
        saved.drum_masks.resize(saved.steps.len(), 0);
        saved.drum_masks[index] = mask;
        Ok(())
    }

    /// Edit the drum voice addressed by a preferred or alternate MIDI pitch.
    /// Inheriting restores all original strikes on that voice.
    ///
    /// # Errors
    /// Invalid addresses, pitches, velocities, and queue failures preserve the step.
    pub fn set_drum_edit(
        &mut self,
        node: u8,
        slot: u8,
        index: usize,
        pitch: u8,
        edit: DrumEdit,
    ) -> io::Result<()> {
        let grid = self.drum_slot(node, slot).ok_or_else(unknown_slot)?;
        let lane = (grid.lane)(pitch).ok_or_else(unknown_slot)?;
        grid.validate(lane, edit)?;
        let old = self
            .slot_pattern(node, slot)
            .and_then(|p| p.steps.get(index))
            .ok_or_else(unknown_slot)?;
        let old_mask = grid.masks[index];
        let mask = (old_mask & !(1 << lane)) | (u8::from(edit.overrides_source()) << lane);
        let source = grid.source(index);
        if edit == DrumEdit::Inherit
            && mask == old_mask
            && grid.lane_notes(old, lane).eq(grid.lane_notes(source, lane))
        {
            return Ok(());
        }
        let mut notes = step_notes(edit.apply(old, source, |n| (grid.lane)(n) == Some(lane)))?;
        // Return the grid to source order after the last edit, too.
        if mask == 0
            && let Some(original) = grid.source.get(index)
            && notes.len() == original.len()
            && original.iter().all(|n| notes.contains(n))
        {
            notes.clone_from(original);
        }
        if *old == notes && old_mask == mask {
            return Ok(());
        }
        self.queue_step(node, slot, index, notes, mask)
    }
}
