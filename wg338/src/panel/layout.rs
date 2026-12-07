//! The bank hugs the right edge, and extra time-axis space belongs to steps.
//! Give each track a compact strip before allocating full editors.
use super::{
    BassAction, Bounds, GRID_X, HEIGHT, ROW_H, STEPS, Selection, TOP, WIDTH, banks, lanes,
};
use wavegraph_ui::{
    Point, Rect,
    layout::{Presentation, select_presentation},
};

const STRIP: f32 = 62.;
pub(super) const TIME_X: f32 = 722.;
pub(super) const FOOTER_TOP: f32 = 695.;
const RULER_SPACE: f32 = 29.;
// Header, drum ruler, inter-row gaps and footer.
const CHROME: f32 = HEIGHT - ROW_H[0] - ROW_H[1] - ROW_H[2] - ROW_H[3];
// Any one editor must open when explicitly requested, even at minimum height.
pub(crate) const MIN_HEIGHT: f32 = CHROME + 3. * STRIP + ROW_H[3];

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RackLayout {
    pub(crate) width: f32,
    pub(crate) height: f32,
    pub(super) bank_left: f32,
    pub(super) bass_columns: usize,
    collapsed: [bool; 4],
    top: [f32; 4],
    row_height: [f32; 4],
}

impl RackLayout {
    pub(crate) fn new(width: f32, height: f32) -> Self {
        Self::resolve(width, height, [false; 4], 0)
    }

    pub(super) fn resolve(
        width: f32,
        height: f32,
        manually_folded: [bool; 4],
        first: usize,
    ) -> Self {
        let width = width.max(WIDTH);
        let height = height.max(MIN_HEIGHT);
        let bank_left = width - 20. - banks::WIDTH;
        let time_area = Rect {
            origin: Point::new(0, 0),
            width: (bank_left - 8. - TIME_X) as u32,
            height: 52,
        };
        let bass_columns = select_presentation(time_area, &[Presentation::new(STEPS, 16 * 47, 52)])
            .unwrap_or(STEPS / 2);
        let mut extra = height - (CHROME - RULER_SPACE) - 4. * STRIP;
        let mut collapsed = [true; 4];
        let mut row_height = [STRIP; 4];
        let mut show_ruler = false;
        // An explicitly opened track has first claim. Automatic folds are
        // recomputed from the available height and never overwrite preferences.
        for track in core::iter::once(first).chain((0..4).filter(|&i| i != first)) {
            let ruler = if track >= 2 && !show_ruler {
                RULER_SPACE
            } else {
                0.
            };
            let needed = ROW_H[track] - STRIP + ruler;
            if !manually_folded[track] && extra >= needed {
                row_height[track] = ROW_H[track];
                collapsed[track] = false;
                show_ruler |= track >= 2;
                extra -= needed;
            }
        }
        // Each visible drum lane gets an equal share. When both drums fold,
        // grow the bass keyboards and step editors. With every track folded,
        // the master scope takes the remaining rectangle below the strips.
        let weights: [usize; 4] = core::array::from_fn(|t| {
            if collapsed[t] {
                0
            } else if show_ruler {
                lanes(t).len()
            } else {
                1
            }
        });
        let total: usize = weights.iter().sum();
        if total > 0 {
            for (height, weight) in row_height.iter_mut().zip(weights) {
                *height += extra * weight as f32 / total as f32;
            }
        }
        let mut top = TOP;
        let mut delta = 0.;
        for t in 0..4 {
            if t == 2 && !show_ruler {
                delta -= RULER_SPACE;
            }
            top[t] += delta;
            delta += row_height[t] - ROW_H[t];
        }
        Self {
            width,
            height,
            bank_left,
            bass_columns,
            collapsed,
            top,
            row_height,
        }
    }

    pub(crate) fn collapsed(&self, track: usize) -> bool {
        self.collapsed[track]
    }

    pub(super) fn top(&self, track: usize) -> f32 {
        self.top[track]
    }

    pub(super) fn row_height(&self, track: usize) -> f32 {
        self.row_height[track]
    }

    pub(super) fn fold_button(&self, track: usize) -> Bounds {
        Bounds::new(0., self.top(track), 32., 32.)
    }

    pub(super) fn waveform(&self, track: usize) -> Bounds {
        Bounds::new(118., self.top(track) + 7., 53., 21.)
    }

    pub(super) fn muffler_switch(&self, track: usize, detent: u8) -> Bounds {
        Bounds::new(
            81. + 21. * f32::from(detent),
            self.top(track) + 40.,
            21.,
            19.,
        )
    }
    pub(super) fn column(&self) -> f32 {
        (self.bank_left - 8. - GRID_X) / STEPS as f32
    }

    pub(super) fn cell(&self, track: usize, lane: usize, step: usize) -> Bounds {
        let w = self.column();
        let h = (self.row_height(track) - 22.) / lanes(track).len() as f32;
        Bounds::new(
            GRID_X + step as f32 * w,
            self.top(track) + 11. + h * lane as f32,
            w,
            h,
        )
    }

    pub(super) fn grid_hit(&self, track: usize, bar: usize, x: f32, y: f32) -> Option<Selection> {
        let step = ((x - GRID_X) / self.column()).floor();
        if !(0.0..STEPS as f32).contains(&step) {
            return None;
        }
        let step = step as usize;
        (0..lanes(track).len())
            .find(|&lane| self.cell(track, lane, step).contains(x, y))
            .map(|lane| Selection {
                track,
                lane,
                step: bar * STEPS + step,
            })
    }

    pub(super) fn knob_center(&self, track: usize, index: usize) -> (f32, f32) {
        if self.collapsed(track) {
            (242. + 70. * index as f32, self.top(track) + 23.)
        } else if track >= 2 {
            (
                52. + 54. * index as f32,
                self.top(track) + self.row_height(track) * 0.34,
            )
        } else if index == 6 {
            (172., self.top(track) + 41.)
        } else {
            (242. + 81. * index as f32, self.top(track) + 25.)
        }
    }

    pub(super) fn fader(&self, track: usize) -> Bounds {
        let width = if track < 2 || self.collapsed(track) {
            119.
        } else {
            156.
        };
        let y = if self.collapsed(track) {
            self.top(track) + 34.
        } else if track < 2 {
            self.top(track) + 61.
        } else {
            self.channel_scope(track).y - 28.
        };
        Bounds::new(73., y, width, 18.)
    }

    pub(crate) fn channel_scope(&self, track: usize) -> Bounds {
        let bottom = self.top(track) + self.row_height(track);
        if track < 2 {
            Bounds::new(
                35.,
                self.top(track) + 92.,
                157.,
                21. + self.bass_growth(track),
            )
        } else if track == 2 {
            Bounds::new(36., bottom - 34., 193., 27.)
        } else {
            Bounds::new(36., bottom - 49., 193., 42.)
        }
    }

    pub(crate) fn master_scope(&self) -> Bounds {
        if self.collapsed == [true; 4] {
            let y = self.top(3) + self.row_height(3) + 25.;
            Bounds::new(20., y, self.width - 40., self.footer_y(FOOTER_TOP) - 8. - y)
        } else {
            Bounds::new(649., 24., 270. + (self.width - WIDTH), 38.)
        }
    }

    pub(super) fn master_meter(&self, channel: usize) -> Bounds {
        let end = self.bank_left - 10.;
        let x = if self.collapsed == [true; 4] {
            665.
        } else {
            end - 151.
        };
        Bounds::new(x, 19. + 18. * channel as f32, end - x, 9.)
    }

    pub(super) fn bass_growth(&self, track: usize) -> f32 {
        (self.row_height(track) - ROW_H[track]).max(0.)
    }

    pub(super) fn bank_key(&self, track: usize, slot: usize) -> Bounds {
        Bounds::new(
            self.bank_left + 6. + 32. * (slot % 4) as f32,
            self.top(track)
                + if self.collapsed(track) { 8. } else { 23. }
                + 24. * (slot / 4) as f32,
            29.,
            21.,
        )
    }

    pub(super) fn bank_arrow(&self, track: usize, next: bool) -> Bounds {
        Bounds::new(
            self.bank_left + if next { 106. } else { 6. },
            self.top(track) + 91.,
            26.,
            20.,
        )
    }

    fn bass_time_width(&self) -> f32 {
        self.bank_left - 8. - TIME_X
    }

    pub(super) fn bass_step(&self, track: usize, step: usize) -> Bounds {
        let cols = self.bass_columns;
        let pitch = self.bass_time_width() / cols as f32;
        // Divide the space below the header between one or two rows,
        // including a six-unit gap below each step.
        let row_pitch = (58. + self.bass_growth(track)) / (STEPS / cols) as f32;
        Bounds::new(
            TIME_X + pitch * (step % cols) as f32,
            self.top(track) + 23. + row_pitch * (step / cols) as f32,
            pitch - 5.,
            row_pitch - 6.,
        )
    }

    pub(super) fn bass_action(&self, track: usize, action: BassAction) -> Bounds {
        let pitch = (self.bass_time_width() - 1.) / BassAction::ALL.len() as f32;
        Bounds::new(
            TIME_X + pitch * f32::from(action as u8),
            self.top(track) + self.row_height(track) - 34.,
            pitch - 5.,
            25.,
        )
    }

    pub(super) fn footer_y(&self, y: f32) -> f32 {
        y + (self.height - HEIGHT)
    }

    pub(super) fn footer_bounds(&self, bounds: Bounds) -> Bounds {
        Bounds {
            y: self.footer_y(bounds.y),
            ..bounds
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_fold_combination_allocates_the_height_through_to_the_footer() {
        for height in [MIN_HEIGHT, 679.5, 807., 1080., 2161.] {
            for mask in 0_u8..16 {
                let folds = core::array::from_fn(|track| mask & (1 << track) != 0);
                for first in 0..4 {
                    let rack = RackLayout::resolve(1639.5, height, folds, first);
                    let footer = rack.footer_y(FOOTER_TOP);
                    let rows_end = rack.top(3) + rack.row_height(3);
                    let scope = rack.master_scope();
                    if folds == [true; 4] {
                        assert_eq!(rack.row_height, [STRIP; 4]);
                        assert!(scope.y > rows_end && scope.height > 0.);
                        assert_eq!(scope.y + scope.height, footer - 8.);
                    } else {
                        assert!((rows_end + 8. - footer).abs() < 0.001);
                        assert!(scope.y + scope.height <= rack.top(0));
                    }
                }
            }
        }
    }

    #[test]
    fn bass_controls_use_the_height_released_by_the_drums() {
        let rack = RackLayout::new(WIDTH, HEIGHT);
        assert_eq!(rack.row_height, ROW_H);
        assert_eq!(rack.top, TOP);
        assert_eq!(rack.master_scope(), Bounds::new(649., 24., 270., 38.));

        let bass = RackLayout::resolve(WIDTH, HEIGHT, [false, false, true, true], 0);
        let growth = bass.row_height(0) - rack.row_height(0);
        assert!(growth > 0.);
        let last = bass.bass_step(0, STEPS - 1);
        let octave = bass.bass_action(0, BassAction::OctaveUp);
        assert_eq!(last.y + last.height + 9., octave.y);
        assert_eq!(
            last.height,
            rack.bass_step(0, STEPS - 1).height + growth * 0.5
        );
        assert_eq!(
            bass.bass_key(0, 0).height,
            rack.bass_key(0, 0).height + growth
        );
        assert_eq!(
            bass.channel_scope(0).height,
            rack.channel_scope(0).height + growth
        );
    }

    #[test]
    fn time_entry_switches_rows_at_the_width_of_sixteen_steps() {
        let two_rows = RackLayout::new(1639., HEIGHT);
        let one_row = RackLayout::new(1640., HEIGHT);
        let first = two_rows.bass_step(0, 0);
        let ninth = two_rows.bass_step(0, 8);
        assert!(ninth.y > first.y && ninth.x == first.x);
        let first = one_row.bass_step(0, 0);
        let last = one_row.bass_step(0, 15);
        assert!(last.y == first.y && last.x > first.x);
        assert!(last.x + last.width < one_row.bank_left);
    }
}
