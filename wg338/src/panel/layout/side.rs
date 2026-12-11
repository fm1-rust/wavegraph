//! Channel controls share their instrument's row and effects shelf.
use super::{Bounds, DEVICE_HEIGHT, GAP, GATE_HEIGHT, RackLayout};
use crate::panel::WIDTH;

/// Drawing, hit testing, and live metering share these rack coordinates.
pub(in crate::panel) struct MixerStrip {
    pub(in crate::panel) enable: Bounds,
    pub(in crate::panel) level: Bounds,
    pub(in crate::panel) meter: Bounds,
    pub(in crate::panel) meter_labels: bool,
    pub(in crate::panel) sends: [Bounds; 2],
}

impl MixerStrip {
    pub(in crate::panel) fn new(b: Bounds) -> Self {
        let enable = Bounds::new(b.x + b.width - 25., b.y + 4., 21., 14.);
        let level = Bounds::new(
            b.x + 2.,
            b.y + 18.,
            b.width - 4.,
            (b.height * 0.14).clamp(10., 24.),
        );
        let meter = Bounds::new(
            b.x + 11.,
            level.y + level.height + 1.,
            b.width - 22.,
            (b.height * 0.04).clamp(3., 7.),
        );
        let meter_labels = b.height >= 92. && meter.width >= 80.;
        let y = meter.y + meter.height + if meter_labels { 12. } else { 2. };
        let width = (b.width - 6.) * 0.5;
        let sends = core::array::from_fn(|i| {
            Bounds::new(
                b.x + 3. + i as f32 * width,
                y,
                width,
                b.y + b.height - 2. - y,
            )
        });
        Self {
            enable,
            level,
            meter,
            meter_labels,
            sends,
        }
    }
}

impl RackLayout {
    pub(in crate::panel) fn right_x(&self, x: f32) -> f32 {
        x + self.header.bounds.width - WIDTH
    }

    pub(in crate::panel) fn sync_button(&self, bounds: Bounds) -> Bounds {
        Bounds {
            x: self.right_x(bounds.x),
            ..bounds
        }
    }

    pub(in crate::panel) fn effects(&self, t: usize) -> Bounds {
        let h = if self.fx_folded[t] {
            0.
        } else {
            f32::from(DEVICE_HEIGHT)
        };
        Bounds::new(
            20.,
            self.rows[t].end,
            self.header.bounds.width - 20. - f32::from(GAP),
            h,
        )
    }

    pub(in crate::panel) fn gates(&self, t: usize) -> Bounds {
        let fx = self.effects(t);
        let h = if self.fx_open(t) {
            f32::from(GATE_HEIGHT)
        } else {
            0.
        };
        Bounds::new(fx.x, fx.y + fx.height, fx.width, h)
    }

    pub(in crate::panel) fn mixer(&self, t: usize) -> Bounds {
        let x = (self.face_fit(t).scale() * f64::from(WIDTH)) as f32;
        Bounds::new(
            x,
            self.top(t),
            (self.header.bounds.width - f32::from(GAP) - x).max(0.),
            self.row_height(t),
        )
    }

    pub(crate) fn performance_strip(&self) -> Bounds {
        Bounds::new(0., 62., self.header.bounds.width, 80.)
    }

    pub(in crate::panel) fn fx_open(&self, t: usize) -> bool {
        !self.fx_folded[t]
    }
}
