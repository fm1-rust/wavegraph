//! Numbered pattern selectors and bar navigation shared by the four panels.
use super::{Bounds, Canvas, Editor, FACES, INSTRUMENT_COLORS, Panel, STEPS, fill};
use crate::patterns::NAMES;

impl Panel {
    pub(super) fn draw_bank(&self, c: &mut impl Canvas, track: usize, editor: &Editor) {
        let face = FACES[track];
        let colors = INSTRUMENT_COLORS[track];
        let Bounds {
            x,
            y,
            width: w,
            height: h,
        } = self.artwork.bank_panel(track);
        c.rect(x, y, w, h, colors.face);
        c.rect(x, y, w, 1., face.edge);
        c.rect(x, y + h - 2., w, 2., face.seam);
        let pattern = self.pattern(editor, track);
        let active = self.sounding_slot(track);
        let queued = editor
            .selected_slot(pattern.node)
            .filter(|&slot| slot != active);
        let collapsed = self.artwork.collapsed(track);
        let first = self.artwork.bank_key(track, 0);
        let last = self.artwork.bank_key(track, NAMES.len() - 1);
        if !collapsed {
            let status = if let Some(slot) = queued {
                Some(format!("Next: {}", NAMES[usize::from(slot)]))
            } else if active != self.visible_slot(track) {
                Some(format!("Editing slot {}", self.visible_slot(track) + 1))
            } else {
                None
            };
            if let Some(status) = &status {
                c.text(x + w * 0.51, first.y - 15., 10., status, colors.ink);
            } else {
                c.text(x + w - 37., first.y - 15., 9., "BANK", face.legend);
            }
            c.text(
                first.x,
                first.y - 18.,
                if status.is_some() { 12. } else { 14. },
                NAMES[usize::from(active)],
                colors.ink,
            );
        }
        // A single backing shows through as the one-unit rule between adjacent keys.
        c.rect(
            first.x - 1.,
            first.y - 1.,
            last.x + last.width - first.x + 1.,
            last.y + last.height - first.y + 1.,
            face.seam,
        );
        for (slot, label) in [
            "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16",
        ]
        .into_iter()
        .enumerate()
        {
            let b = self.artwork.bank_key(track, slot);
            let key = colors.row(slot == usize::from(active));
            c.rect(b.x, b.y, b.width - 1., b.height - 1., key.fill);
            c.centered_text(
                b.x + (b.width - 1.) * 0.5,
                b.y + (b.height - 15.) * 0.5,
                14.,
                label,
                key.ink,
            );
            if queued.is_some_and(|pending| usize::from(pending) == slot) {
                c.rect(
                    b.x + 2.,
                    b.y + b.height - 4.,
                    b.width - 5.,
                    2.,
                    colors.accent,
                );
            }
        }
        let length = self.artwork.bank_length(track);
        if collapsed {
            c.centered_text(
                length.x + length.width * 0.5,
                length.y - 14.,
                10.,
                "STEPS",
                face.legend,
            );
            return;
        }
        c.text(
            length.x - crate::panel::layout::STEPS_LABEL_WIDTH,
            length.y + 7.,
            10.,
            "STEPS",
            face.legend,
        );
        if track >= 2 {
            self.draw_bar_selector(c, track, editor);
        }
    }

    pub(super) fn draw_bar_selector(&self, c: &mut impl Canvas, track: usize, editor: &Editor) {
        let colors = INSTRUMENT_COLORS[track];
        let face = FACES[track];
        let count = self.pattern(editor, track).steps.len() / STEPS;
        let bar = self.view_bar(track);
        let bounds = self.artwork.bar_selector(track);
        c.centered_text(
            bounds.x + bounds.width * 0.5,
            bounds.y + (bounds.height - 11.) * 0.5,
            10.,
            &format!("BAR {}/{count}", bar + 1),
            colors.ink,
        );
        for (next, enabled, label) in [(false, bar > 0, "<"), (true, bar + 1 < count, ">")] {
            let b = self.artwork.bar_arrow(track, next);
            let enabled = enabled && !self.playing;
            if enabled {
                fill(c, b, colors.surface);
                c.rect(b.x, b.y + b.height - 1., b.width, 1., face.seam);
            }
            c.centered_text(
                b.x + b.width * 0.5,
                b.y + (b.height - 13.) * 0.5,
                12.,
                label,
                if enabled { colors.ink } else { face.seam },
            );
        }
    }
}
