//! Numbered pattern selectors and bar navigation shared by the four panels.
use super::{Canvas, Editor, FACES, Panel, STEPS, fill};
use crate::{panel::banks, patterns::NAMES};

impl Panel {
    pub(super) fn draw_bank(&self, c: &mut impl Canvas, track: usize, editor: &Editor) {
        let face = FACES[track];
        let x = self.layout.bank_left;
        let y = self.layout.top(track);
        let w = banks::WIDTH;
        let h = self.layout.row_height(track);
        c.rect(x, y, w, h, face.body);
        c.rect(x, y, w, 1., face.edge);
        c.rect(x, y + h - 2., w, 2., face.seam);
        if track == 0 {
            c.text(x + 6., 27., 12., "PATTERN BANK", super::MUTED);
        }
        let pattern = self.pattern(editor, track);
        let active = self.sounding_slot(track);
        let queued = editor
            .selected_slot(pattern.node)
            .filter(|&slot| slot != active);
        let collapsed = self.layout.collapsed(track);
        if !collapsed {
            c.text(x + 6., y + 5., 14., NAMES[usize::from(active)], face.ink);
        }
        for (slot, label) in ["1", "2", "3", "4", "5", "6", "7", "8"]
            .into_iter()
            .enumerate()
        {
            let b = self.layout.bank_key(track, slot);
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
                    face.keys[slot / 4]
                },
            );
            let ink = if selected { face.body } else { face.ink };
            c.text(b.x + 10., b.y + 3., 14., label, ink);
            if queued.is_some_and(|pending| usize::from(pending) == slot) {
                c.rect(b.x + 3., b.y + b.height - 5., b.width - 6., 3., face.accent);
            }
        }
        if collapsed {
            return;
        }
        if let Some(slot) = queued {
            c.text(
                x + 6.,
                y + 73.,
                11.,
                &format!("Next: {}", NAMES[usize::from(slot)]),
                face.ink,
            );
        } else if active != self.visible_slot(track) {
            c.text(
                x + 6.,
                y + 73.,
                11.,
                &format!("Editing slot {}", self.visible_slot(track) + 1),
                face.ink,
            );
        }
        let count = pattern.steps.len() / STEPS;
        let bar = self.view_bar(track);
        c.text(
            x + 43.,
            y + 95.,
            12.,
            &format!("Bar {} / {count}", bar + 1),
            face.ink,
        );
        if !self.playing {
            for (next, enabled, label) in [(false, bar > 0, "<"), (true, bar + 1 < count, ">")] {
                let b = self.layout.bank_arrow(track, next);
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
