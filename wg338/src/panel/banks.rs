//! Each lane has its own clip origin and edit page. The rack follows submitted
//! audio while playing, and keeps the stopped page available for editing.
use super::{Drag, Editor, Panel, STEPS};
use winit::keyboard::KeyCode;

/// ReBirth's four physical key rows select the first eight slots. Shift reaches WG-338's second eight.
pub(super) fn pattern_shortcut(key: KeyCode, shift: bool) -> Option<(usize, u8)> {
    use KeyCode::*;
    const ROWS: [[KeyCode; 8]; 4] = [
        [
            Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8,
        ],
        [KeyQ, KeyW, KeyE, KeyR, KeyT, KeyY, KeyU, KeyI],
        [KeyA, KeyS, KeyD, KeyF, KeyG, KeyH, KeyJ, KeyK],
        [KeyZ, KeyX, KeyC, KeyV, KeyB, KeyN, KeyM, Comma],
    ];
    for (track, row) in ROWS.iter().enumerate() {
        if let Some(column) = row.iter().position(|&code| code == key) {
            return Some((track, (column + if shift { row.len() } else { 0 }) as u8));
        }
    }
    None
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum Destination {
    Scene,
    Pattern { track: usize, source: u8 },
}

#[derive(Clone, Copy, Default)]
pub(super) struct BankView {
    slot: u8,
    bar: usize,
    sounding: u8,
}

impl Panel {
    pub(super) fn view_bar(&self, track: usize) -> usize {
        self.banks[track].bar
    }

    pub(super) fn visible_slot(&self, track: usize) -> u8 {
        self.banks[track].slot
    }

    pub(super) fn sounding_slot(&self, track: usize) -> u8 {
        if self.playing {
            self.banks[track].sounding
        } else {
            self.visible_slot(track)
        }
    }

    pub(super) fn show_bank(
        &mut self,
        editor: &Editor,
        track: usize,
        slot: u8,
        bar: usize,
    ) -> bool {
        let view = &mut self.banks[track];
        if view.slot == slot && view.bar == bar {
            return false;
        }
        if let Some(super::number::Target::Steps {
            track: owner,
            slot: editing,
        }) = self.number_edit.map(|e| e.target)
            && owner == track
            && editing != slot
        {
            self.number_edit = None;
        }
        view.slot = slot;
        view.bar = bar;
        self.set_edit_bar(editor, track, bar);
        true
    }

    fn focus_bank(&mut self, editor: &Editor, track: usize) {
        if self.selected.track != track {
            self.selected.lane = 0;
        }
        let step = if track < 2 {
            self.bass[track].step
        } else {
            self.view_bar(track) * STEPS + self.selected.step % STEPS
        };
        self.select_step(editor, track, step);
    }

    fn held_bank(&self) -> Option<usize> {
        match self.drag {
            Some(Drag::Grid(at, _)) => Some(at.track),
            Some(Drag::BassStep(track, _) | Drag::Pitch(track)) => Some(track),
            _ => None,
        }
    }

    /// Update the lamp, bank keys and edit page from the block used for this frame.
    pub(crate) fn sync_playback(
        &mut self,
        editor: &mut Editor,
        playback: &wavegraph::Playback,
    ) -> bool {
        let playing = playback.step.is_some();
        let mut changed = self.playing != playing;
        changed |= self.sync_instrument_controls(playback);
        changed |= self.sync_arrangement(editor, playback);
        self.playing = playing;
        let held_track = self.held_bank();
        for track in 0..self.tracks.len() {
            let node = self.tracks[track].binding.voice;
            if playing {
                if let Some(lane) = playback.slot(node) {
                    changed |= self.banks[track].sounding != lane.slot;
                    self.banks[track].sounding = lane.slot;
                    // A stroke stays attached to its original clip and page.
                    // The selector can still show that a new clip is sounding.
                    if held_track != Some(track) {
                        changed |= self.show_bank(
                            editor,
                            track,
                            lane.slot,
                            usize::from(lane.step) / STEPS,
                        );
                    }
                }
            } else if let Some(slot) = editor.selected_slot(node) {
                self.banks[track].sounding = slot;
                if slot != self.visible_slot(track) && held_track != Some(track) {
                    changed |= self.show_bank(editor, track, slot, 0);
                }
            }
        }
        changed
    }

    pub(super) fn select_bank_slot(&mut self, editor: &mut Editor, track: usize, slot: u8) {
        self.error = editor
            .select_track_slot(self.tracks[track].binding.id, slot)
            .err()
            .map(|e| e.to_string());
        if self.error.is_none() {
            self.files.manual_scene = Some(self.current_scene(editor));
            if !self.playing && self.held_bank() != Some(track) {
                self.show_bank(editor, track, slot, 0);
            }
            self.focus_bank(editor, track);
        }
    }

    pub(super) fn press_bank(&mut self, track: usize, x: f32, y: f32, editor: &mut Editor) -> bool {
        if self.artwork.shuffle_key(track).contains(x, y) {
            let id = self.tracks[track].binding.id;
            if let Some(enabled) = editor.track_shuffle(id) {
                self.error = editor
                    .set_track_shuffle(id, !enabled)
                    .err()
                    .map(|e| e.to_string());
            }
            return true;
        }
        if self.artwork.duplicate_key(track).contains(x, y) {
            let target = Destination::Pattern {
                track,
                source: self.visible_slot(track),
            };
            self.destination = (!matches!(self.destination, Some(Destination::Pattern { track: t, .. }) if t == track)).then_some(target);
            return true;
        }
        if self.artwork.undo_copy_key(track).contains(x, y) {
            if let Some((owner, slot, saved)) = &self.undo_copy
                && *owner == track
            {
                self.error = editor
                    .replace_slot(self.tracks[track].binding.voice, *slot, saved, false)
                    .err()
                    .map(|e| e.to_string());
                if self.error.is_none() {
                    self.undo_copy = None;
                    self.destination = None;
                    self.show_bank(editor, track, self.visible_slot(track), 0);
                    self.set_edit_bar(editor, track, 0);
                }
            }
            return true;
        }
        if let Some(slot) = (0..crate::patterns::NAMES.len())
            .find(|&s| self.artwork.bank_key(track, s).contains(x, y))
        {
            if let Some(Destination::Pattern {
                track: owner,
                source,
            }) = self.destination
                && owner == track
            {
                let dest = slot as u8;
                if dest != source {
                    let node = self.tracks[track].binding.voice;
                    let copy = editor.snapshot_slot(node, source).expect("source slot");
                    let previous = editor.snapshot_slot(node, dest).expect("destination slot");
                    if let Err(e) = editor.replace_slot(node, dest, &copy, true) {
                        self.error = Some(e.to_string());
                        return true;
                    }
                    self.error = None;
                    self.undo_copy = Some((track, dest, previous));
                    self.files.manual_scene = Some(self.current_scene(editor));
                    if !self.playing {
                        self.show_bank(editor, track, dest, 0);
                    }
                    self.focus_bank(editor, track);
                }
                self.destination = None;
                return true;
            }
            self.select_bank_slot(editor, track, slot as u8);
            return true;
        }
        if self.playing || self.artwork.collapsed(track) {
            return false;
        }
        let prev = self.artwork.bar_arrow(track, false).contains(x, y);
        let next = self.artwork.bar_arrow(track, true).contains(x, y);
        if prev || next {
            let last = self.pattern(editor, track).steps.len() / STEPS - 1;
            let bar = self.view_bar(track);
            let bar = if next {
                (bar + 1).min(last)
            } else {
                bar.saturating_sub(1)
            };
            self.show_bank(editor, track, self.visible_slot(track), bar);
            self.focus_bank(editor, track);
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::super::Bounds;
    use super::*;
    use crate::patterns;
    use wavegraph::{Host, OutputMode, RACK_3389};
    use winit::keyboard::ModifiersState;

    fn click(panel: &mut Panel, editor: &mut Editor, bounds: Bounds) {
        assert!(panel.press(
            bounds.x + bounds.width * 0.5,
            bounds.y + bounds.height * 0.5,
            false,
            editor,
        ));
        panel.release();
    }

    #[test]
    fn store_a_duplicate_edit_store_b_and_undo() -> Result<(), Box<dyn core::error::Error>> {
        let (host, mut editor) =
            Host::start_with_track_banks(RACK_3389, 122, OutputMode::Headless, patterns::banks())?;
        let mut panel = Panel::new(&editor)?;
        let layout = panel.artwork;
        let node = panel.tracks[0].binding.voice;
        editor.set_slot_loop_steps(node, 0, 23)?;
        let original = editor.snapshot_slot(node, 0).expect("bound pattern slot");
        let replaced = editor.snapshot_slot(node, 1).expect("bound pattern slot");
        for key in [
            layout.store_key(),
            layout.scene_key(0),
            layout.duplicate_key(0),
            layout.bank_key(0, 1),
        ] {
            click(&mut panel, &mut editor, key);
            assert_eq!(panel.error, None);
        }
        assert_eq!(editor.selected_slot(node), Some(1));
        assert_eq!(
            editor.snapshot_slot(node, 1).expect("bound pattern slot"),
            original
        );
        editor.set_step(node, 0, &[])?;
        click(&mut panel, &mut editor, layout.store_key());
        click(&mut panel, &mut editor, layout.scene_key(1));
        assert_eq!(panel.sync.bank.song.scenes[0].slots()[0], 0);
        assert_eq!(panel.sync.bank.song.scenes[1].slots()[0], 1);
        assert_eq!(
            editor.snapshot_slot(node, 0).expect("bound pattern slot"),
            original
        );
        assert!(
            editor
                .snapshot_slot(node, 1)
                .expect("bound pattern slot")
                .steps[0]
                .is_empty()
        );
        click(&mut panel, &mut editor, layout.undo_copy_key(0));
        assert_eq!(
            editor.snapshot_slot(node, 1).expect("bound pattern slot"),
            replaced
        );
        host.shutdown()?;
        Ok(())
    }

    #[test]
    fn physical_rows_choose_both_halves_of_each_bank() -> Result<(), Box<dyn core::error::Error>> {
        use KeyCode::{Comma, Digit8, KeyQ, KeyS};

        let (host, mut editor) =
            Host::start_with_track_banks(RACK_3389, 122, OutputMode::Headless, patterns::banks())?;
        let mut panel = Panel::new(&editor)?;
        let plain = ModifiersState::empty();
        assert!(!panel.key(Digit8, plain, &mut editor));
        let step = panel.selected;
        let original_slide = panel.pattern(&editor, 0).slide[step.step];
        panel.key(KeyS, plain, &mut editor);
        assert_ne!(panel.pattern(&editor, 0).slide[step.step], original_slide);
        let velocity = panel.note(&editor, step).expect("first bass note").velocity;
        panel.key(KeyCode::KeyA, plain, &mut editor);
        assert_ne!(
            panel.note(&editor, step).expect("accented step").velocity,
            velocity
        );
        for (track, key, slot) in [(0, Digit8, 7), (1, KeyQ, 0), (2, KeyS, 1), (3, Comma, 7)] {
            let node = panel.pattern(&editor, track).node;
            for (mods, offset) in [(plain, 0), (ModifiersState::SHIFT, 8)] {
                assert!(panel.key(key, mods | ModifiersState::ALT, &mut editor));
                assert_eq!(panel.selected.track, track);
                assert_eq!(panel.visible_slot(track), slot + offset);
                assert_eq!(editor.selected_slot(node), Some(slot + offset));
            }
        }
        assert_eq!(panel.banks.map(|b| b.slot), [15, 8, 9, 15]);
        assert!(!panel.key(Digit8, plain, &mut editor));
        host.shutdown()?;
        Ok(())
    }

    #[test]
    fn lamp_and_sounding_bank_follow_the_submitted_block() -> Result<(), Box<dyn core::error::Error>>
    {
        use core::time::Duration;
        use std::time::Instant;

        let (host, mut editor) =
            Host::start_with_track_banks(RACK_3389, 122, OutputMode::Headless, patterns::banks())?;
        let mut panel = Panel::new(&editor)?;
        let layout = panel.layout();
        let low = panel.pattern(&editor, 0).node;
        click(&mut panel, &mut editor, layout.bank_key(0, 4));
        let stopped = editor.playback();
        panel.transport(&editor, false);
        panel.sync_playback(&mut editor, &stopped);
        assert!(!panel.is_playing());
        assert_eq!(panel.visible_slot(0), 4);

        let start = Instant::now();
        let playing = loop {
            let state = editor.playback();
            if state.step.is_some() {
                break state;
            }
            assert!(start.elapsed() < Duration::from_secs(5), "no playing block");
            std::thread::sleep(Duration::from_millis(1));
        };
        assert!(panel.sync_playback(&mut editor, &playing));
        assert!(panel.is_playing());
        assert_eq!(playing.slot(low).expect("playing bass clip").slot, 4);
        click(&mut panel, &mut editor, layout.bank_key(0, 6));
        assert_eq!(editor.selected_slot(low), Some(6));
        panel.sync_playback(&mut editor, &playing);
        assert_eq!(panel.sounding_slot(0), 4);
        assert_eq!(panel.visible_slot(0), 4);
        panel.key(
            KeyCode::Digit3,
            ModifiersState::ALT | ModifiersState::SHIFT,
            &mut editor,
        );
        assert_eq!(editor.selected_slot(low), Some(10));
        assert_eq!(panel.sounding_slot(0), 4);
        panel.key(KeyCode::Digit5, ModifiersState::ALT, &mut editor);
        assert_eq!(editor.selected_slot(low), Some(4));
        assert_eq!(panel.visible_slot(0), 4);
        host.shutdown()?;
        Ok(())
    }

    #[test]
    fn stopped_bank_keys_browse_and_edit_only_their_own_lane()
    -> Result<(), Box<dyn core::error::Error>> {
        let (host, mut editor) =
            Host::start_with_track_banks(RACK_3389, 122, OutputMode::Headless, patterns::banks())?;
        let mut panel = Panel::new(&editor)?;
        let layout = panel.layout();
        let low = panel.pattern(&editor, 0).node;
        assert!(!panel.is_playing());
        click(&mut panel, &mut editor, layout.bank_key(0, 1));
        assert_eq!(editor.selected_slot(low), Some(1));
        assert_eq!(panel.visible_slot(0), 1);
        click(&mut panel, &mut editor, layout.bank_key(0, 0));
        assert_eq!(editor.selected_slot(low), Some(0));
        // The 909's Acid Groove clip is four bars. Browse the final bar.
        for _ in 0..4 {
            click(&mut panel, &mut editor, layout.bar_arrow(3, true));
        }
        assert_eq!(panel.view_bar(3), 3);
        assert_eq!(panel.selected.track, 3);
        assert_eq!(panel.selected.step, 48);
        // A selection on the other drum leaves this page in place.
        click(&mut panel, &mut editor, layout.bank_key(2, 15));
        assert_eq!(panel.visible_slot(2), 15);
        assert_eq!(panel.pattern(&editor, 2).steps.len(), 16);
        assert_eq!(panel.view_bar(3), 3);
        click(&mut panel, &mut editor, layout.bank_key(3, 6));
        assert_eq!(panel.visible_slot(3), 6);
        assert_eq!(panel.view_bar(3), 0);
        click(&mut panel, &mut editor, layout.bar_arrow(3, true));
        assert_eq!(panel.view_bar(3), 1);
        let kick = layout.cell(3, 0, 0);
        let before = panel.pattern(&editor, 3).steps.clone();
        click(&mut panel, &mut editor, kick);
        let edited = &panel.pattern(&editor, 3).steps;
        assert_eq!(before[..STEPS], edited[..STEPS]);
        assert_ne!(before[STEPS], edited[STEPS]);
        let saved_step = edited[STEPS].clone();
        click(&mut panel, &mut editor, layout.bank_key(3, 0));
        click(&mut panel, &mut editor, layout.bank_key(3, 6));
        assert_eq!(panel.pattern(&editor, 3).steps[STEPS], saved_step);
        host.shutdown()?;
        Ok(())
    }
}
