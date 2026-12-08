//! Choose the instruments' presentations together before placing the rack and master bus.

use super::layout::{
    COMPACT_HEIGHT, FOOTER, FULL_RACK_HEIGHT, GAP, HEADER, RULER, STRIP, editor_requests,
    max_height,
};
use super::{STEPS, WIDTH};
use wavegraph_ui::layout::{Growth, SizeRequest, Track, arrange};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RackView {
    compact: bool,
    grants: [Option<u16>; 4],
    height: f32,
}

impl RackView {
    pub(crate) const FULL: Self = Self {
        compact: false,
        grants: [None; 4],
        height: FULL_RACK_HEIGHT,
    };
    pub(crate) const STRIPS: Self = Self {
        compact: true,
        grants: [None; 4],
        height: COMPACT_HEIGHT,
    };

    pub(crate) fn height(self) -> f32 {
        self.height
    }

    pub(crate) fn is_compact(self) -> bool {
        self.compact
    }

    pub(super) fn effective_folds(self, manual: [bool; 4]) -> [bool; 4] {
        core::array::from_fn(|i| manual[i] || (self.compact && self.grants[i].is_none()))
    }

    pub(super) fn granted_minimum(self, track: usize) -> Option<u16> {
        self.grants[track]
    }

    /// A missing budget means even the width is below the editor's readable zoom.
    pub(crate) fn compact_for(budget: Option<f32>, manual: [bool; 4]) -> Self {
        Self::consider(budget, manual, editor_requests(STEPS / 2))
    }

    fn consider(budget: Option<f32>, manual: [bool; 4], editors: [SizeRequest; 4]) -> Self {
        let Some(budget) = budget else {
            return Self::STRIPS;
        };
        let floors = core::array::from_fn::<_, 4, _>(|i| {
            editors[i].keep_open_minimum().filter(|&floor| {
                // A scaled face has to fit between both rack edges at this height.
                !manual[i] && f32::from(floor) <= max_height(i, true, WIDTH)
            })
        });
        if floors.iter().all(Option::is_none) {
            return Self::STRIPS;
        }
        // Each candidate pays for its strip up front. Only an admitted drum
        // pays for the shared ruler. The final slot measures unused space.
        let row = |i: usize| match floors[i] {
            Some(floor) => Track::foldable(
                STRIP,
                floor.max(STRIP),
                Growth::new(0, 0),
                (i >= 2).then_some(4),
            ),
            None => Track::fixed(STRIP),
        };
        let tracks = [
            row(0),
            row(1),
            row(2),
            row(3),
            Track::header(RULER),
            Track::fixed(HEADER + FOOTER + 4 * GAP),
            Track::flex(0, Growth::new(0, 1)),
        ];
        let Some(slots) = arrange(budget, &tracks, None) else {
            return Self::STRIPS;
        };
        let grants = core::array::from_fn(|i| floors[i].filter(|_| slots[i].expanded));
        if grants == [None; 4] {
            return Self::STRIPS;
        }
        Self {
            compact: true,
            grants,
            height: slots[6].start,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinary_editors_follow_the_rack_and_manual_folds_always_win() {
        let mut editors = editor_requests(STEPS / 2);
        assert_eq!(
            RackView::consider(Some(720.), [false; 4], editors),
            RackView::STRIPS
        );
        editors[2] = editors[2].keep_open_at(160);
        assert_eq!(
            RackView::consider(None, [false; 4], editors),
            RackView::STRIPS
        );
        assert_eq!(
            RackView::consider(Some(720.), [false, false, true, false], editors),
            RackView::STRIPS
        );
    }

    #[test]
    fn keep_open_requests_must_fit_alongside_the_other_instruments() {
        let mut editors = editor_requests(STEPS / 2);
        editors[2] = editors[2].keep_open_at(160);
        editors[3] = editors[3].keep_open_at(162);
        let both = f32::from(HEADER + FOOTER + 4 * GAP + 2 * STRIP + RULER + 160 + 162);
        let one = both - 162. + f32::from(STRIP);
        for (budget, folded, height) in [
            (both, [true, true, false, false], both),
            (both - 0.5, [true, true, false, true], one),
            (one - 0.5, [true; 4], COMPACT_HEIGHT),
        ] {
            let view = RackView::consider(Some(budget), [false; 4], editors);
            assert_eq!(view.effective_folds([false; 4]), folded);
            assert_eq!(view.height(), height);
            let rack = super::super::RackLayout::for_view(view, Default::default());
            for (i, &strip) in folded.iter().enumerate() {
                assert_eq!(rack.collapsed(i), strip);
                let expected = view.granted_minimum(i).unwrap_or(STRIP);
                assert_eq!(rack.row_height(i), f32::from(expected));
            }
        }
        // An ample height budget cannot grant a face too wide for the rack.
        // A later feasible request is still considered.
        editors[2] = editors[2].keep_open_at(400);
        let later = RackView::consider(Some(both + 400.), [false; 4], editors);
        assert_eq!(later.effective_folds([false; 4]), [true, true, true, false]);
    }
}
