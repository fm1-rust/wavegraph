//! Pitch and time entry are separate on each bass line. Changing the edit step
//! never writes a note. A pitch key writes to that step without advancing it.
use super::layout::{KEY_HEIGHT, KEYBOARD_MARGIN, KEYBOARD_TOP};
use super::{Bounds, Drag, Editor, Note, PaintMode, Panel, RackLayout, STEPS, Selection};

pub(super) struct BassEdit {
    pub(super) node: u8,
    pub(super) performance: wavegraph_303::Performance,
    pub(super) preset: Option<wavegraph_303::FactoryPreset>,
    pub(super) step: usize,
    octave: u8,
    pub(super) last_pitch: u8,
}

impl BassEdit {
    pub(super) fn new(pitch: u8, node: u8, performance: wavegraph_303::Performance) -> Self {
        Self {
            node,
            performance,
            step: 0,
            preset: None,
            octave: pitch / 12 * 12,
            last_pitch: pitch,
        }
    }

    pub(super) fn show(&mut self, pitch: u8) {
        // The top C of this keyboard and the bottom C of the next octave
        // are the same note. Keep the current view whenever either key fits.
        if !(self.octave..=self.octave + 12).contains(&pitch) {
            self.octave = pitch / 12 * 12;
        }
        self.last_pitch = pitch;
    }
}

pub(super) fn is_black(semitone: u8) -> bool {
    matches!(semitone, 1 | 3 | 6 | 8 | 10)
}

impl RackLayout {
    pub(super) fn bass_key(self, track: usize, semitone: u8) -> Bounds {
        const WHITE_KEY: f32 = 59.5;
        // Black keys are centered on the leading edge of the next natural.
        const SLOT: [u8; 13] = [0, 1, 1, 2, 2, 3, 4, 4, 5, 5, 6, 6, 7];
        let x = 214. + f32::from(SLOT[usize::from(semitone)]) * WHITE_KEY;
        let y = self.top(track) + f32::from(KEYBOARD_TOP);
        let height = self.row_height(track) - f32::from(KEYBOARD_TOP + KEYBOARD_MARGIN);
        if is_black(semitone) {
            Bounds::new(
                x - 11.,
                y,
                22.,
                (height * (29. / f32::from(KEY_HEIGHT.preferred))).max(20.),
            )
        } else {
            Bounds::new(x, y, WHITE_KEY, height)
        }
    }

    fn pitch_hit(self, track: usize, x: f32, y: f32) -> Option<u8> {
        // The shorter raised keys overlap the naturals under them.
        [1, 3, 6, 8, 10, 0, 2, 4, 5, 7, 9, 11, 12]
            .into_iter()
            .find(|&key| self.bass_key(track, key).contains(x, y))
    }

    fn step_hit(self, track: usize, x: f32, y: f32) -> Option<usize> {
        (0..STEPS).find(|&step| self.bass_step(track, step).contains(x, y))
    }
}

#[derive(Clone, Copy)]
pub(super) enum BassAction {
    OctaveDown,
    OctaveUp,
    Rest,
    Accent,
    Slide,
}

impl BassAction {
    pub(super) const ALL: [Self; 5] = [
        Self::OctaveDown,
        Self::OctaveUp,
        Self::Rest,
        Self::Accent,
        Self::Slide,
    ];
}

impl Panel {
    pub(super) fn bass_step_index(&self, track: usize) -> usize {
        self.bass[track].step % STEPS
    }

    /// MIDI number of the left C pitch key.
    pub(super) fn bass_octave(&self, track: usize) -> u8 {
        self.bass[track].octave
    }

    pub(super) fn bass_note(&self, editor: &Editor, track: usize) -> Option<Note> {
        self.note(editor, self.bass_selection(track))
    }

    fn bass_selection(&self, track: usize) -> Selection {
        Selection {
            track,
            lane: 0,
            step: self.bass[track].step,
        }
    }

    pub(super) fn select_step(&mut self, editor: &Editor, track: usize, step: usize) {
        self.selected.track = track;
        self.selected.step = step;
        if track < 2 {
            self.selected.lane = 0;
            self.bass[track].step = step;
            if let Some(note) = self.note(editor, self.selected) {
                self.bass[track].show(note.number);
            }
        }
    }

    pub(super) fn set_edit_bar(&mut self, editor: &Editor, track: usize, bar: usize) {
        let column = if track < 2 {
            self.bass_step_index(track)
        } else {
            self.selected.step % STEPS
        };
        let last = self.pattern(editor, track).steps.len() - 1;
        let step = (bar * STEPS + column).min(last);
        if self.selected.track == track {
            self.selected.step = step;
        }
        if track < 2 {
            self.bass[track].step = step;
            if let Some(note) = self.bass_note(editor, track) {
                self.bass[track].show(note.number);
            }
        }
    }

    pub(super) fn press_bass(
        &mut self,
        track: usize,
        x: f32,
        y: f32,
        shift: bool,
        editor: &mut Editor,
    ) -> bool {
        if let Some(step) = self.artwork.step_hit(track, x, y) {
            self.select_step(editor, track, self.view_bar(track) * STEPS + step);
            let accent = shift.then(|| self.new_note(editor, self.selected).velocity < 100);
            if let Some(enabled) = accent {
                self.write(editor, self.selected, PaintMode::Accent(enabled));
            }
            self.drag = Some(Drag::BassStep(track, accent));
            return true;
        }
        if self.artwork.pitch_hit(track, x, y).is_some() {
            self.selected = self.bass_selection(track);
            self.drag = Some(Drag::Pitch(track));
            self.drag_pitch(track, x, y, editor);
            return true;
        }
        let Some(action) = BassAction::ALL
            .into_iter()
            .find(|&action| self.artwork.bass_action(track, action).contains(x, y))
        else {
            return false;
        };
        self.selected = self.bass_selection(track);
        match action {
            BassAction::OctaveDown => {
                self.bass[track].octave = self.bass[track].octave.saturating_sub(12)
            }
            BassAction::OctaveUp => {
                self.bass[track].octave = (self.bass[track].octave + 12).min(120)
            }
            BassAction::Rest => self.write(editor, self.selected, PaintMode::Clear),
            BassAction::Accent => self.toggle(editor, true),
            BassAction::Slide => self.slide(editor),
        }
        true
    }

    pub(super) fn drag_pitch(&mut self, track: usize, x: f32, y: f32, editor: &mut Editor) -> bool {
        let Some(key) = self.artwork.pitch_hit(track, x, y) else {
            return false;
        };
        let pitch = self.bass_octave(track) + key;
        if pitch > 127 {
            return false;
        }
        let at = self.bass_selection(track);
        if self
            .note(editor, at)
            .is_some_and(|note| note.number == pitch)
        {
            return false;
        }
        let mut note = self.new_note(editor, at);
        note.number = pitch;
        self.write(editor, at, PaintMode::Write(note));
        if self.note(editor, at) == Some(note) {
            self.bass[track].show(pitch);
        }
        true
    }

    pub(super) fn drag_bass_step(
        &mut self,
        track: usize,
        x: f32,
        y: f32,
        accent: Option<bool>,
        editor: &mut Editor,
    ) -> bool {
        let Some(end) = self.artwork.step_hit(track, x, y) else {
            return false;
        };
        let end = self.view_bar(track) * STEPS + end;
        let start = self.bass[track].step;
        if start == end {
            return false;
        }
        if let Some(enabled) = accent {
            // Fill skipped columns on a fast stroke along the same visible row.
            // Crossing between banks edits the pointed-at step only.
            if start / self.artwork.bass_columns == end / self.artwork.bass_columns {
                for step in start.min(end)..=start.max(end) {
                    self.select_step(editor, track, step);
                    self.write(editor, self.selected, PaintMode::Accent(enabled));
                }
            } else {
                self.select_step(editor, track, end);
                self.write(editor, self.selected, PaintMode::Accent(enabled));
            }
        }
        self.select_step(editor, track, end);
        true
    }
}
