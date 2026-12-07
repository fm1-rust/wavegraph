//! Each lane has its own clip origin and edit page. The rack follows submitted
//! audio while playing, and keeps the stopped page available for editing.
use super::{Bounds, Drag, Editor, Panel, STEPS, TOP};

#[derive(Clone, Copy, Default)]
pub(super) struct BankView {
    slot: u8,
    bar: usize,
    sounding: u8,
}

pub(super) const LEFT: f32 = 1106.;
pub(super) const WIDTH: f32 = 138.;

pub(super) fn key(track: usize, slot: usize) -> Bounds {
    Bounds::new(
        LEFT + 6. + 32. * (slot % 4) as f32,
        TOP[track] + 23. + 24. * (slot / 4) as f32,
        29.,
        21.,
    )
}

pub(super) fn arrow(track: usize, next: bool) -> Bounds {
    Bounds::new(
        LEFT + if next { 106. } else { 6. },
        TOP[track] + 91.,
        26.,
        20.,
    )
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

    /// Update the lamp, bank keys and edit page from the block used for this frame.
    pub(crate) fn sync_playback(
        &mut self,
        editor: &Editor,
        playback: &wavegraph::Playback,
    ) -> bool {
        let playing = playback.step.is_some();
        let mut changed = self.playing != playing;
        self.playing = playing;
        let held_track = match self.drag {
            Some(Drag::Grid(at, _)) => Some(at.track),
            Some(Drag::BassStep(t, _) | Drag::Pitch(t)) => Some(t),
            _ => None,
        };
        for track in 0..self.tracks.len() {
            let node = editor.patterns()[self.tracks[track].pattern].node;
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

    pub(super) fn press_bank(&mut self, x: f32, y: f32, editor: &mut Editor) -> bool {
        if !(LEFT..LEFT + WIDTH).contains(&x) {
            return false;
        }
        for track in 0..self.tracks.len() {
            if let Some(slot) =
                (0..crate::patterns::NAMES.len()).find(|&s| key(track, s).contains(x, y))
            {
                let node = editor.patterns()[self.tracks[track].pattern].node;
                let slot = slot as u8;
                if let Err(error) = editor.select_slot(node, slot) {
                    self.error = Some(error.to_string());
                } else {
                    self.error = None;
                    if !self.playing {
                        self.show_bank(editor, track, slot, 0);
                    }
                    self.focus_bank(editor, track);
                }
                return true;
            }
            if self.playing {
                continue;
            }
            let prev = arrow(track, false).contains(x, y);
            let next = arrow(track, true).contains(x, y);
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
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::patterns;
    use wavegraph::{Host, OutputMode, RACK_3389};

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
    fn lamp_and_sounding_bank_follow_the_submitted_block() -> Result<(), Box<dyn core::error::Error>>
    {
        use core::time::Duration;
        use std::time::Instant;

        let (host, mut editor) = Host::start_with_pattern_banks(
            RACK_3389,
            122,
            OutputMode::Headless,
            patterns::banks(),
        )?;
        let mut panel = Panel::new(&editor)?;
        let low = panel.pattern(&editor, 0).node;
        click(&mut panel, &mut editor, key(0, 4));
        let stopped = editor.playback();
        panel.transport(&editor, false);
        panel.sync_playback(&editor, &stopped);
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
        assert!(panel.sync_playback(&editor, &playing));
        assert!(panel.is_playing());
        assert_eq!(playing.slot(low).expect("playing bass clip").slot, 4);
        click(&mut panel, &mut editor, key(0, 6));
        assert_eq!(editor.selected_slot(low), Some(6));
        panel.sync_playback(&editor, &playing);
        assert_eq!(panel.sounding_slot(0), 4);
        assert_eq!(panel.visible_slot(0), 4);
        host.shutdown()?;
        Ok(())
    }

    #[test]
    fn stopped_bank_keys_browse_and_edit_only_their_own_lane()
    -> Result<(), Box<dyn core::error::Error>> {
        let (host, mut editor) = Host::start_with_pattern_banks(
            RACK_3389,
            122,
            OutputMode::Headless,
            patterns::banks(),
        )?;
        let mut panel = Panel::new(&editor)?;
        let low = panel.pattern(&editor, 0).node;
        assert!(!panel.is_playing());
        click(&mut panel, &mut editor, key(0, 1));
        assert_eq!(editor.selected_slot(low), Some(1));
        assert_eq!(panel.visible_slot(0), 1);
        click(&mut panel, &mut editor, key(0, 0));
        assert_eq!(editor.selected_slot(low), Some(0));
        // The 909's Original clip is four bars. Browse the final bar.
        for _ in 0..4 {
            click(&mut panel, &mut editor, arrow(3, true));
        }
        assert_eq!(panel.view_bar(3), 3);
        assert_eq!(panel.selected.track, 3);
        assert_eq!(panel.selected.step, 48);
        // A selection on the other drum leaves this page in place.
        click(&mut panel, &mut editor, key(2, 7));
        assert_eq!(panel.visible_slot(2), 7);
        assert_eq!(panel.pattern(&editor, 2).steps.len(), 16);
        assert_eq!(panel.view_bar(3), 3);
        click(&mut panel, &mut editor, key(3, 6));
        assert_eq!(panel.visible_slot(3), 6);
        assert_eq!(panel.view_bar(3), 0);
        click(&mut panel, &mut editor, arrow(3, true));
        assert_eq!(panel.view_bar(3), 1);
        let kick = super::super::cell(3, 0, 0);
        let before = panel.pattern(&editor, 3).steps.clone();
        click(&mut panel, &mut editor, kick);
        let edited = &panel.pattern(&editor, 3).steps;
        assert_eq!(before[..STEPS], edited[..STEPS]);
        assert_ne!(before[STEPS], edited[STEPS]);
        let saved_step = edited[STEPS].clone();
        click(&mut panel, &mut editor, key(3, 0));
        click(&mut panel, &mut editor, key(3, 6));
        assert_eq!(panel.pattern(&editor, 3).steps[STEPS], saved_step);
        host.shutdown()?;
        Ok(())
    }
}
