//! Numbered pattern selectors and bar navigation shared by the four panels.
use super::{Canvas, Editor, FACES, Panel, STEPS, fill};
use crate::patterns::NAMES;

impl Panel {
    pub(super) fn draw_bank(&self, c: &mut impl Canvas, track: usize, editor: &Editor) {
        let face = FACES[track];
        let x = self.artwork.bank.start;
        let y = self.artwork.top(track);
        let w = self.artwork.bank.extent();
        let h = self.artwork.row_height(track);
        c.rect(x, y, w, h, face.body);
        c.rect(x, y, w, 1., face.edge);
        c.rect(x, y + h - 2., w, 2., face.seam);
        let pattern = self.pattern(editor, track);
        let active = self.sounding_slot(track);
        let queued = editor
            .selected_slot(pattern.node)
            .filter(|&slot| slot != active);
        let collapsed = self.artwork.collapsed(track);
        if !collapsed {
            let first_key = self.artwork.bank_key(track, 0);
            c.text(
                x + 6.,
                first_key.y - 18.,
                14.,
                NAMES[usize::from(active)],
                face.ink,
            );
        }
        for (slot, label) in [
            "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16",
        ]
        .into_iter()
        .enumerate()
        {
            let b = self.artwork.bank_key(track, slot);
            let selected = slot == usize::from(active);
            fill(c, b, face.seam);
            c.rect(
                b.x + 1.,
                b.y + 1.,
                b.width - 2.,
                b.height - 3.,
                if selected {
                    face.ink
                } else {
                    face.keys[(slot / 4) % 2]
                },
            );
            let ink = if selected { face.body } else { face.ink };
            c.centered_text(
                b.x + b.width * 0.5,
                b.y + (b.height - 12.) * 0.5,
                11.,
                label,
                ink,
            );
            if queued.is_some_and(|pending| usize::from(pending) == slot) {
                c.rect(b.x + 3., b.y + b.height - 5., b.width - 6., 3., face.accent);
            }
        }
        if collapsed {
            return;
        }
        let bar_y = self.artwork.bank_arrow(track, false).y;
        let status_y = (y + 73.).min(bar_y - 14.);
        if let Some(slot) = queued {
            c.text(
                x + 6.,
                status_y,
                11.,
                &format!("Next: {}", NAMES[usize::from(slot)]),
                face.ink,
            );
        } else if active != self.visible_slot(track) {
            c.text(
                x + 6.,
                status_y,
                11.,
                &format!("Editing slot {}", self.visible_slot(track) + 1),
                face.ink,
            );
        }
        let count = pattern.steps.len() / STEPS;
        let bar = self.view_bar(track);
        c.text(
            x + 43.,
            bar_y + 4.,
            12.,
            &format!("Bar {} / {count}", bar + 1),
            face.ink,
        );
        if !self.playing {
            for (next, enabled, label) in [(false, bar > 0, "<"), (true, bar + 1 < count, ">")] {
                let b = self.artwork.bank_arrow(track, next);
                if enabled {
                    fill(c, b, face.keys[0]);
                    c.rect(b.x, b.y + b.height - 1., b.width, 1., face.seam);
                }
                c.text(
                    b.x + 8.,
                    b.y + 2.,
                    14.,
                    label,
                    if enabled { face.ink } else { face.seam },
                );
            }
        }
    }
}
