//! The bank hugs the right edge, and extra time-axis space belongs to steps.
//! Give each track a compact strip before allocating full editors.
use super::{BassAction, Bounds, GRID_X, HEIGHT, STEPS, Selection, WIDTH, lanes};
use wavegraph_ui::{
    Point, Rect,
    layout::{Growth, Presentation, Slot, Track, arrange, select_presentation},
};

const HEADER: u16 = 80;
const FOOTER: u16 = 111;
const GAP: u16 = 8;
const RULER: u16 = 29;
const STRIP: u16 = 62;
const EDITOR: [u16; 4] = [118, 118, 142, 176];
const FOOTER_TOP: f32 = HEIGHT - FOOTER as f32;
// Any one editor must open when explicitly requested, even at minimum height.
pub(crate) const MIN_HEIGHT: f32 =
    (HEADER + FOOTER + 4 * GAP + RULER + 3 * STRIP + EDITOR[3]) as f32;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RackLayout {
    pub(crate) width: f32,
    pub(crate) height: f32,
    pub(super) time: Slot,
    pub(super) bank: Slot,
    pub(super) bass_columns: usize,
    rows: [Slot; 4],
    ruler: Slot,
    scope: Slot,
    pub(super) footer_top: f32,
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
        let [_, time, _, bank, _] = arrange(
            width,
            &[
                Track::fixed(722), // bass controls
                Track::flex(0, Growth::new(0, 1)),
                Track::fixed(GAP),
                Track::fixed(138), // pattern bank
                Track::fixed(20),
            ],
            None,
        )
        .expect("minimum rack width fits the controls and pattern bank");
        let time_area = Rect {
            origin: Point::new(0, 0),
            width: time.extent() as u32,
            height: 52,
        };
        let bass_columns = select_presentation(time_area, &[Presentation::new(STEPS, 16 * 47, 52)])
            .unwrap_or(STEPS / 2);
        // The drum editors share a ruler and grow by lane count. Bass editors
        // are next in line, followed by the scope when only strips are showing.
        const ROW_SLOTS: [usize; 4] = [1, 3, 6, 8];
        const RULER_SLOT: usize = 5;
        let row = |track: usize| {
            if manually_folded[track] {
                Track::fixed(STRIP)
            } else if track < 2 {
                Track::foldable(STRIP, EDITOR[track], Growth::new(1, 1), None)
            } else {
                Track::foldable(
                    STRIP,
                    EDITOR[track],
                    Growth::new(2, lanes(track).len() as u8),
                    Some(RULER_SLOT),
                )
            }
        };
        let gap = Track::fixed(GAP);
        let vertical = [
            Track::fixed(HEADER),
            row(0),
            gap,
            row(1),
            gap,
            Track::header(RULER),
            row(2),
            gap,
            row(3),
            Track::flex(0, Growth::new(0, 1)),
            gap,
            Track::fixed(FOOTER),
        ];
        let slots = arrange(height, &vertical, Some(ROW_SLOTS[first]))
            .expect("minimum rack height fits the strips and fixed chrome");
        Self {
            width,
            height,
            time,
            bank,
            bass_columns,
            rows: ROW_SLOTS.map(|i| slots[i]),
            ruler: slots[RULER_SLOT],
            scope: slots[9],
            footer_top: slots[11].start,
        }
    }

    pub(crate) fn collapsed(&self, track: usize) -> bool {
        !self.rows[track].expanded
    }

    pub(super) fn top(&self, track: usize) -> f32 {
        self.rows[track].start
    }

    pub(super) fn row_height(&self, track: usize) -> f32 {
        self.rows[track].extent()
    }

    pub(super) fn drum_ruler_y(&self) -> Option<f32> {
        (self.ruler.extent() > 0.).then_some(self.ruler.start + 2.)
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
        (self.time.end - GRID_X) / STEPS as f32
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
        let bottom = self.rows[track].end;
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
        if self.scope.extent() > 0. {
            let y = self.scope.start + 25.;
            Bounds::new(20., y, self.width - 40., self.scope.end - y)
        } else {
            Bounds::new(649., 24., 270. + (self.width - WIDTH), 38.)
        }
    }

    pub(super) fn master_meter(&self, channel: usize) -> Bounds {
        let end = self.bank.start - 10.;
        let x = if self.scope.extent() > 0. {
            665.
        } else {
            end - 151.
        };
        Bounds::new(x, 19. + 18. * channel as f32, end - x, 9.)
    }

    pub(super) fn bass_growth(&self, track: usize) -> f32 {
        (self.row_height(track) - f32::from(EDITOR[track])).max(0.)
    }

    pub(super) fn bank_key(&self, track: usize, slot: usize) -> Bounds {
        Bounds::new(
            self.bank.start + 6. + 32. * (slot % 4) as f32,
            self.top(track)
                + if self.collapsed(track) { 8. } else { 23. }
                + 24. * (slot / 4) as f32,
            29.,
            21.,
        )
    }

    pub(super) fn bank_arrow(&self, track: usize, next: bool) -> Bounds {
        Bounds::new(
            self.bank.start + if next { 106. } else { 6. },
            self.top(track) + 91.,
            26.,
            20.,
        )
    }

    pub(super) fn bass_step(&self, track: usize, step: usize) -> Bounds {
        let cols = self.bass_columns;
        let pitch = self.time.extent() / cols as f32;
        // Divide the space below the header between one or two rows,
        // including a six-unit gap below each step.
        let row_pitch = (58. + self.bass_growth(track)) / (STEPS / cols) as f32;
        Bounds::new(
            self.time.start + pitch * (step % cols) as f32,
            self.top(track) + 23. + row_pitch * (step / cols) as f32,
            pitch - 5.,
            row_pitch - 6.,
        )
    }

    pub(super) fn bass_action(&self, track: usize, action: BassAction) -> Bounds {
        let pitch = (self.time.extent() - 1.) / BassAction::ALL.len() as f32;
        Bounds::new(
            self.time.start + pitch * f32::from(action as u8),
            self.rows[track].end - 34.,
            pitch - 5.,
            25.,
        )
    }

    pub(super) fn footer_y(&self, y: f32) -> f32 {
        self.footer_top + (y - FOOTER_TOP)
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
                        assert_eq!(rack.rows.map(|row| row.extent()), [f32::from(STRIP); 4]);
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
        assert_eq!(rack.rows.map(|row| row.extent()), EDITOR.map(f32::from));
        assert_eq!(rack.rows.map(|row| row.start), [80., 206., 361., 511.]);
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
        assert!(last.x + last.width < one_row.bank.start);
    }
}
