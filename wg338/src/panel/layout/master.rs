//! The transport and master bus share a header across the available window.

use super::{Bounds, Growth, RackLayout, Slot, Track};
use crate::panel::song::Source;
use wavegraph_ui::layout::Responsive;

const SCENES_HEIGHT: f32 = 44.;
const INSPECTOR_HEIGHT: f32 = 40.;
const TRANSPORT_BOTTOM: f32 = 62.;
const MONITOR_TOP: f32 = 22.;
const MONITOR_HEIGHT: f32 = 38.;
const METER_GUTTER: u16 = 26; // L/R legends between the two displays

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::panel) struct MasterHeader {
    pub(in crate::panel) bounds: Bounds,
    scope: Slot,
    meter: Slot,
    locators: Slot,
}

impl MasterHeader {
    pub(super) fn new(width: f32, height: f32) -> Self {
        let [_, locators, _, scope, _, meter, _] = Responsive::arrange(
            width,
            &[
                Track::fixed(666), // name, tempo, shuffle, transport, and position
                Track::fixed(177), // loop latch and bar locators
                Track::fixed(16),
                Track::flex(178, Growth::new(0, 2)),
                Track::fixed(METER_GUTTER),
                Track::flex(151, Growth::new(0, 1)),
                Track::fixed(20),
            ],
            None,
        )
        .expect("the header has at least the instrument page width");
        Self {
            bounds: Bounds::new(0., 0., width, height),
            scope,
            meter,
            locators,
        }
    }
}

impl RackLayout {
    /// The inspector follows the first instrument even when the scope gets a taller header.
    pub(crate) fn performance_strip(&self) -> Bounds {
        let height = SCENES_HEIGHT + INSPECTOR_HEIGHT;
        Bounds::new(
            0.,
            self.header.bounds.height - height,
            self.header.bounds.width,
            height,
        )
    }

    pub(in crate::panel) fn scene_row(&self) -> Bounds {
        Bounds {
            height: SCENES_HEIGHT,
            ..self.performance_strip()
        }
    }

    pub(in crate::panel) fn step_inspector(&self) -> Bounds {
        let strip = self.performance_strip();
        Bounds::new(
            strip.x,
            strip.y + SCENES_HEIGHT,
            strip.width,
            INSPECTOR_HEIGHT,
        )
    }

    pub(in crate::panel) fn inspector_key(&self, key: Bounds) -> Bounds {
        Bounds {
            y: self.step_inspector().y + key.y,
            ..key
        }
    }

    pub(crate) fn window_bounds(&self) -> Bounds {
        Bounds::new(0., 0., self.header.bounds.width, self.height)
    }

    pub(in crate::panel) fn master_tray(&self) -> Bounds {
        Bounds::new(
            self.header.bounds.x,
            self.footer_top,
            self.header.bounds.width,
            self.height - self.footer_top,
        )
    }

    pub(super) fn has_lower_scope(&self) -> bool {
        self.scope.extent() > 0. && self.rows.iter().all(|row| !row.expanded)
    }

    /// With an open editor, space released below a divider shows the four
    /// channel levels together, leaving the master waveform in its own panel.
    pub(in crate::panel) fn lower_channel(&self, track: usize) -> Option<Bounds> {
        let height = self.scope.extent();
        (height > 0. && !self.has_lower_scope()).then(|| {
            let width = self.header.bounds.width / 4.;
            Bounds::new(width * track as f32, self.scope.start, width, height)
        })
    }

    /// When every editor is folded, the master scope and meters share their own lane.
    pub(in crate::panel) fn master_scope_lane(&self) -> Bounds {
        Bounds::new(
            self.header.bounds.x,
            self.scope.start,
            self.header.bounds.width,
            if self.has_lower_scope() {
                self.scope.extent()
            } else {
                0.
            },
        )
    }

    pub(crate) fn master_scope(&self) -> Bounds {
        let lane = self.master_scope_lane();
        let wide =
            self.header.bounds.width - 40. - f32::from(METER_GUTTER) - self.header.meter.extent();
        if lane.height > 0. {
            Bounds::new(lane.x + 20., lane.y + 25., wide, lane.height - 25.)
        } else if self.has_scope_below_transport() {
            let y = TRANSPORT_BOTTOM + 17.;
            Bounds::new(20., y, wide, self.performance_strip().y - 12. - y)
        } else {
            let slot = self.header.scope;
            Bounds::new(slot.start, MONITOR_TOP, slot.extent(), MONITOR_HEIGHT)
        }
    }

    /// Move the scope and meters into their own row when its legend and glass
    /// fit between the transport and the scene keys.
    fn has_scope_below_transport(&self) -> bool {
        self.performance_strip().y >= TRANSPORT_BOTTOM + 17. + MONITOR_HEIGHT + 12.
    }

    pub(in crate::panel) fn master_meter(&self, channel: usize) -> Bounds {
        let scope = self.master_scope();
        let x = scope.x + scope.width + f32::from(METER_GUTTER);
        let gap = 6_f32.min(scope.height * 0.25);
        let height = (scope.height - gap) * 0.5;
        Bounds::new(
            x,
            scope.y + (height + gap) * channel as f32,
            self.header.meter.extent(),
            height,
        )
    }

    pub(crate) fn locators(&self) -> Bounds {
        let slot = self.header.locators;
        Bounds::new(slot.start, 3., slot.extent(), 55.)
    }

    pub(in crate::panel) fn loop_latch(&self) -> Bounds {
        Bounds::new(self.header.locators.start, 22., 35., 35.)
    }

    pub(in crate::panel) fn loop_counter(&self, end: bool) -> Bounds {
        let x = self.header.locators.start + if end { 111. } else { 40. };
        Bounds::new(x, 22., 66., 35.)
    }

    pub(in crate::panel) fn source_key(&self, source: Source) -> Bounds {
        use crate::panel::{DECK, SOURCE_SWITCH};
        let x = SOURCE_SWITCH.x + SOURCE_SWITCH.width;
        match source {
            Source::Pattern => Bounds::new(
                DECK.x,
                DECK.y,
                SOURCE_SWITCH.x - DECK.x,
                SOURCE_SWITCH.height,
            ),
            Source::Song => Bounds::new(x, DECK.y, DECK.x + DECK.width - x, SOURCE_SWITCH.height),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{FOOTER, GAP, RackSizing, RackView};
    use super::*;
    use crate::panel::RACK_WIDTH as WIDTH;

    #[test]
    fn wide_windows_give_the_master_bus_room_and_preserve_the_instrument_page() {
        let extra = 300.;
        for view in [
            RackView::FULL,
            RackView {
                fx_folded: [true, false, true, false],
            },
        ] {
            let page = RackLayout::for_view(view, Default::default());
            let wide =
                RackLayout::for_window(view, Default::default(), (WIDTH + extra, view.height()));
            assert_eq!(wide.rows, page.rows);
            assert_eq!(wide.bank, page.bank);
            assert_eq!(wide.header.bounds.x, 0.);
            assert_eq!(wide.header.bounds.width, WIDTH + extra);
            for source in Source::ALL {
                let key = page.source_key(source);
                let wider = wide.source_key(source);
                assert_eq!(wider.width, key.width);
                assert_eq!(wider.x, key.x);
            }
            assert_eq!(wide.locators(), page.locators());
            use crate::panel::{PLAY, RECORD, SOURCE_SWITCH, sync_controls::RECEIVE};
            assert_eq!(PLAY.x + PLAY.width, RECORD.x);
            assert_eq!((PLAY.y, PLAY.height), (RECORD.y, RECORD.height));
            assert_eq!(SOURCE_SWITCH.y + SOURCE_SWITCH.height, PLAY.y);
            for rack in [page, wide] {
                let row = rack.scene_row();
                for key in [
                    rack.scene_key(0),
                    rack.lane_key(3),
                    rack.page_key(true),
                    rack.sync_button(RECEIVE),
                ] {
                    assert_eq!(key.y, row.centered_y(key.height));
                }
                assert!(rack.locators().x + rack.locators().width <= rack.master_scope().x);
            }
            assert_eq!(
                wide.window_bounds(),
                Bounds::new(0., 0., WIDTH + extra, view.height())
            );
        }
    }

    #[test]
    fn vertical_surplus_goes_to_master_and_keeps_footer_at_window_bottom() {
        for view in [
            RackView::FULL,
            RackView {
                fx_folded: [true, false, true, false],
            },
        ] {
            for folded in [[false; 4], [true, false, true, false], [true; 4]] {
                let sizing = RackSizing {
                    folded,
                    ..Default::default()
                };
                let base = RackLayout::for_view(view, sizing);
                for extra in [0.25, 30., 66.9, 67.1, 600., 2150.] {
                    let height = view.height() + extra;
                    let rack = RackLayout::for_window(view, sizing, (WIDTH, height));
                    let close =
                        |lhs: f32, rhs: f32| assert!((lhs - rhs).abs() < 0.001, "{lhs} vs {rhs}");
                    assert_eq!(rack.window_bounds(), Bounds::new(0., 0., WIDTH, height));
                    close(rack.footer_top + f32::from(FOOTER), height);
                    let lower = base.scope.extent() > 0.;
                    for i in 0..4 {
                        close(rack.row_height(i), base.row_height(i));
                        close(rack.top(i), base.top(i) + if lower { 0. } else { extra });
                    }
                    let scope = rack.master_scope();
                    assert!(scope.height > 0. && scope.y + scope.height <= rack.footer_top);
                    let left = rack.master_meter(0);
                    let right = rack.master_meter(1);
                    close(scope.y, left.y);
                    close(scope.y + scope.height, right.y + right.height);
                    close(left.height, right.height);
                    close(scope.x + scope.width + f32::from(METER_GUTTER), left.x);
                    assert!(left.y + left.height < right.y);
                    let inspector = rack.step_inspector();
                    let scene = rack.scene_key(0);
                    assert!(scene.y + scene.height <= inspector.y);
                    close(inspector.y + inspector.height + f32::from(GAP), rack.top(0));
                    if lower {
                        close(scope.height, base.master_scope().height + extra);
                        close(scope.y + scope.height + f32::from(GAP), rack.footer_top);
                    } else {
                        close(rack.header.bounds.height, base.header.bounds.height + extra);
                        close(rack.header.bounds.height + f32::from(GAP), rack.top(0));
                        if rack.has_scope_below_transport() {
                            close(right.x + right.width, WIDTH - 20.);
                            close(scope.y + scope.height + 12., rack.performance_strip().y);
                        } else {
                            close(scope.height, base.master_scope().height);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn dragging_up_in_a_tall_window_keeps_both_master_displays_in_view() {
        use super::super::DividerDrag;
        let view = RackView::FULL;
        let window = (WIDTH, view.height() + 400.);
        let mut sizing = RackSizing::default();
        let before = RackLayout::for_window(view, sizing, window);
        let (grip, tracks) = before.divider(0).expect("both bass editors are open");
        let drag = DividerDrag::new(before, sizing, tracks, grip.y);
        assert!(drag.update(grip.y - 3., &mut sizing));
        let after = RackLayout::for_window(view, sizing, window);
        assert_eq!(after.master_scope(), before.master_scope());
        for track in 0..4 {
            let channel = after
                .lower_channel(track)
                .expect("drag released mixer space");
            assert!((channel.height - 3.).abs() < 0.001);
            assert_eq!(channel.x, track as f32 * WIDTH / 4.);
            assert_eq!(channel.width, WIDTH / 4.);
            assert!((channel.y + channel.height + f32::from(GAP) - after.footer_top).abs() < 0.001);
        }
    }
}
