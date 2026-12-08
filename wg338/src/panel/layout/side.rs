//! Dock the master display in the width left beside the instrument column.

use super::{Bounds, GAP, HEADER, RackLayout};

// A stereo pair with readable L/R labels. Thinner columns supplement the
// transport's meters without displacing them.
const STEREO_WIDTH: f32 = 24.;
const SCOPE_WIDTH: f32 = 270.;

impl RackLayout {
    /// Keep a footer control group at its authored distance from the right edge.
    pub(in crate::panel) fn footer_right_x(&self, x: f32) -> f32 {
        x + (self.header.bounds.width - self.width)
    }

    pub(in crate::panel) fn footer_right_bounds(&self, bounds: Bounds) -> Bounds {
        Bounds {
            x: self.footer_right_x(bounds.x),
            ..self.footer_bounds(bounds)
        }
    }

    pub(in crate::panel) fn master_side(&self) -> Bounds {
        let start = self.header.bounds.height;
        // When all instruments are folded, the lower waveform already spans
        // the window. The side and that display meet at a shared edge.
        let end = if self.scope.extent() > 0. {
            self.scope.start
        } else {
            self.footer_top
        };
        Bounds::new(
            self.width,
            start,
            self.header.bounds.width - self.width,
            end - start,
        )
    }

    pub(super) fn side_scope(&self) -> Option<Bounds> {
        let b = self.master_side();
        // Relocate the waveform only when it retains its authored minimum width.
        (!self.has_lower_scope()
            && self.header.bounds.height <= f32::from(HEADER - GAP)
            && b.width >= SCOPE_WIDTH + 16.)
            .then(|| Bounds::new(b.x + 8., b.y + 25., b.width - 16., b.height - 33.))
    }

    pub(in crate::panel) fn meters_in_side(&self) -> bool {
        self.master_side().width >= STEREO_WIDTH && self.side_scope().is_none()
    }

    pub(in crate::panel) fn side_meters(&self) -> Option<[Bounds; 2]> {
        let side = self.master_side();
        if side.width <= 0. || self.side_scope().is_some() {
            return None;
        }
        // Even sub-pixel changes of aspect ratio have a valid allocation.
        // As the column widens the meters acquire room for labels and a scale.
        let pad = (side.width * 0.08).min(8.);
        let gap = (side.width * 0.08).min(5.);
        let scale_width = if side.width >= 90. { 27. } else { 0. };
        let head = if side.width >= 66. {
            37.
        } else if side.width >= STEREO_WIDTH {
            19.
        } else {
            pad
        };
        let width = (side.width - 2. * pad - gap - scale_width) * 0.5;
        Some(core::array::from_fn(|channel| {
            Bounds::new(
                side.x + pad + channel as f32 * (width + gap),
                side.y + head,
                width,
                side.height - head - pad,
            )
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::super::{RackSizing, RackView, WIDTH};
    use super::*;

    #[test]
    fn a_spare_column_is_owned_by_one_master_display_at_every_width() {
        for view in [RackView::FULL, RackView::STRIPS] {
            for extra in [0.25, 1., 23.9, 24., 30., 105., 285.9, 286., 1080.] {
                let width = WIDTH + extra;
                let rack =
                    RackLayout::for_window(view, RackSizing::default(), (width, view.height()));
                let side = rack.master_side();
                assert_eq!(side.x, WIDTH);
                assert_eq!(side.x + side.width, width);
                assert_eq!(side.y, rack.header.bounds.height);
                if view == RackView::STRIPS {
                    assert_eq!(side.y + side.height, rack.master_scope_lane().y);
                    assert_eq!(rack.master_scope_lane().width, width);
                } else {
                    assert_eq!(side.y + side.height, rack.footer_top);
                }
                if let Some(scope) = rack.side_scope() {
                    assert!(scope.width >= SCOPE_WIDTH);
                    assert!(side.contains(scope.x, scope.y));
                    assert_eq!(rack.master_scope(), scope);
                    assert!(rack.master_meter(0).y < side.y);
                } else {
                    let [first, second] = rack.side_meters().expect("the side holds the meters");
                    if extra < STEREO_WIDTH {
                        assert!(rack.master_meter(0).y < side.y);
                        assert!(rack.master_meter(0).width >= 151.);
                    } else {
                        assert_eq!(first, rack.master_meter(0));
                        assert_eq!(second, rack.master_meter(1));
                    }
                    for meter in [first, second] {
                        assert!(meter.width > 0. && meter.height > 0.);
                        assert!(side.contains(meter.x, meter.y));
                        assert!(meter.x + meter.width <= width);
                        assert!(meter.y + meter.height <= side.y + side.height);
                    }
                    assert!(first.x + first.width <= second.x);
                    assert_eq!(first.height, second.height);
                }
            }
        }
    }
}
