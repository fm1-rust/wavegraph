//! The transport and master bus share a header across the available window.

use super::{Bounds, GAP, Growth, HEADER, RackLayout, Slot, Track};
use wavegraph_ui::layout::Responsive;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::panel) struct MasterHeader {
    pub(in crate::panel) bounds: Bounds,
    scope: Slot,
    meter: Slot,
    fx: Slot,
}

impl MasterHeader {
    pub(super) fn new(width: f32, height: f32) -> Self {
        let [_, scope, _, meter, _, fx, _] = Responsive::arrange(
            width,
            &[
                Track::fixed(649), // name, tempo, transport and position
                Track::flex(270, Growth::new(0, 2)),
                Track::fixed(26), // includes the L/R labels
                Track::flex(151, Growth::new(0, 1)),
                Track::fixed(10),
                Track::fixed(138), // master FX button
                Track::fixed(20),
            ],
            None,
        )
        .expect("the header has at least the instrument page width");
        Self {
            bounds: Bounds::new(0., 0., width, height),
            scope,
            meter,
            fx,
        }
    }
}

impl RackLayout {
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

    /// When every editor is folded, the master waveform has a lane of its own.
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
        if let Some(side) = self.side_scope() {
            return side;
        }
        let lane = self.master_scope_lane();
        if lane.height > 0. {
            Bounds::new(
                lane.x + 20.,
                lane.y + 25.,
                lane.width - 40.,
                lane.height - 25.,
            )
        } else if self.has_scope_below_transport() {
            let y = f32::from(HEADER - GAP) + 17.;
            Bounds::new(
                20.,
                y,
                self.header.bounds.width - 40.,
                self.header.bounds.height - 12. - y,
            )
        } else {
            let slot = self.header.scope;
            let end = if self.meters_in_side() {
                self.header.meter.end
            } else {
                slot.end
            };
            Bounds::new(
                slot.start,
                24.,
                end - slot.start,
                self.header.bounds.height - 34.,
            )
        }
    }

    /// Once there is room for the header scope, its legend and both margins
    /// below the transport, let it use the full width of that header.
    fn has_scope_below_transport(&self) -> bool {
        self.header.bounds.height >= f32::from(HEADER - GAP) + 17. + 38. + 12.
    }

    pub(in crate::panel) fn master_meter(&self, channel: usize) -> Bounds {
        if self.meters_in_side()
            && let Some(meters) = self.side_meters()
        {
            return meters[channel];
        }
        // Relocating the scope frees its transport-row width for the meters.
        let x = if self.has_lower_scope()
            || self.has_scope_below_transport()
            || self.side_scope().is_some()
        {
            self.header.scope.start + 16.
        } else {
            self.header.meter.start
        };
        Bounds::new(x, 19. + 18. * channel as f32, self.header.meter.end - x, 9.)
    }

    pub(in crate::panel) fn master_fx(&self) -> Bounds {
        let slot = self.header.fx;
        Bounds::new(slot.start, 8., slot.extent(), 31.)
    }

    pub(in crate::panel) fn pattern_keys_button(&self) -> Bounds {
        let slot = self.header.fx;
        Bounds::new(slot.start, 43., slot.extent(), 21.)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{FOOTER, RackSizing, RackView, WIDTH};
    use super::*;

    #[test]
    fn wide_windows_give_the_master_bus_room_and_preserve_the_instrument_page() {
        let extra = 300.;
        for view in [RackView::FULL, RackView::STRIPS] {
            let page = RackLayout::for_view(view, Default::default());
            let wide =
                RackLayout::for_window(view, Default::default(), (WIDTH + extra, view.height()));
            assert_eq!(wide.rows, page.rows);
            assert_eq!(wide.bank, page.bank);
            assert_eq!(wide.header.bounds.x, 0.);
            assert_eq!(wide.header.bounds.width, WIDTH + extra);
            let button = wide.master_fx();
            assert_eq!(button.width, page.master_fx().width);
            assert_eq!(button.x, page.master_fx().x + extra);
            if view.is_compact() {
                assert_eq!(wide.master_scope().width - page.master_scope().width, extra);
            }
            assert_eq!(
                wide.window_bounds(),
                Bounds::new(0., 0., WIDTH + extra, view.height())
            );
        }
    }

    #[test]
    fn vertical_surplus_goes_to_master_and_keeps_footer_at_window_bottom() {
        for view in [RackView::FULL, RackView::STRIPS] {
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
                    if lower {
                        close(scope.height, base.master_scope().height + extra);
                        close(scope.y + scope.height + f32::from(GAP), rack.footer_top);
                    } else {
                        close(rack.header.bounds.height, base.header.bounds.height + extra);
                        close(rack.header.bounds.height + f32::from(GAP), rack.top(0));
                        if rack.has_scope_below_transport() {
                            assert_eq!(scope.width, WIDTH - 40.);
                            close(scope.y + scope.height + 12., rack.header.bounds.height);
                        } else {
                            close(scope.height, base.master_scope().height + extra);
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
