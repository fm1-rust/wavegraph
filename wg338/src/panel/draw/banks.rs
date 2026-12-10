//! Numbered pattern selectors and bar navigation shared by the four panels.
use super::{Canvas, Editor, FACES, INSTRUMENT_COLORS, Panel, STEPS, fill};
use crate::patterns::NAMES;

impl Panel {
    pub(super) fn draw_bank(&self, c: &mut impl Canvas, track: usize, editor: &Editor) {
        let face = FACES[track];
        let colors = INSTRUMENT_COLORS[track];
        let x = self.artwork.bank.start;
        let y = self.artwork.top(track);
        let w = self.artwork.bank.extent();
        let h = self.artwork.row_height(track);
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
            c.text(
                first.x,
                first.y - 18.,
                14.,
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
        if collapsed {
            return;
        }
        let bar_y = self.artwork.bank_arrow(track, false).y;
        let status_y = last.y + last.height + 1.;
        if let Some(slot) = queued {
            c.text(
                first.x,
                status_y,
                11.,
                &format!("Next: {}", NAMES[usize::from(slot)]),
                colors.ink,
            );
        } else if active != self.visible_slot(track) {
            c.text(
                first.x,
                status_y,
                11.,
                &format!("Editing slot {}", self.visible_slot(track) + 1),
                colors.ink,
            );
        }
        let count = pattern.steps.len() / STEPS;
        let bar = self.view_bar(track);
        c.centered_text(
            x + w * 0.5,
            bar_y + 4.,
            12.,
            &format!("Bar {} / {count}", bar + 1),
            colors.ink,
        );
        if !self.playing {
            for (next, enabled, label) in [(false, bar > 0, "<"), (true, bar + 1 < count, ">")] {
                let b = self.artwork.bank_arrow(track, next);
                if enabled {
                    fill(c, b, colors.surface);
                    c.rect(b.x, b.y + b.height - 1., b.width, 1., face.seam);
                }
                c.centered_text(
                    b.x + b.width * 0.5,
                    b.y + 2.,
                    14.,
                    label,
                    if enabled { colors.ink } else { face.seam },
                );
            }
        }
    }
}
