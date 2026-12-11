//! Drawing and hit testing the desktop 303 rack.
//!
//! Choose a [`Layout`], then call [`Layout::dial`] with the rack origin and
//! an index in [`DIALS`]. Both layouts retain the six original front-panel
//! knobs and the smaller Overdrive knob. In the expanded rack, Overdrive
//! sits beside the stock dials. Folding the rack puts all seven on one row.
//!
//! Each [`RackDial`] carries its parameter, label, and center in logical
//! pixels. The host transforms the faceplate to the screen for drawing and
//! maps a pointer through the inverse transform for [`RackDial::contains`].
//! The half-open hit rectangle includes its left and top edges. A host can
//! cache [`RackDial::paint_body`], then use [`RackDial::paint_pointer`] for
//! the current value. The [filter-dial scale](super::dial::position) also
//! supplies the drag's starting position.

use crate::Parameter;
use wavegraph_ui::{Dial, Paint, Painter, PathElement, PathPainter, Point, palette::TB303_DIAL};

/// The large stock dials and the smaller overdrive control, in rack order.
pub const DIALS: [(&str, Parameter); 7] = [
    ("Tune", Parameter::Tuning),
    ("Cutoff", Parameter::Cutoff),
    ("Resonance", Parameter::Resonance),
    ("Env Mod", Parameter::EnvMod),
    ("Decay", Parameter::Decay),
    ("Accent", Parameter::Accent),
    ("OVERDRIVE", Parameter::Overdrive),
];

/// The expanded face and its folded strip use different spacings.
#[derive(Clone, Copy, Debug)]
pub enum Layout {
    /// All six stock dials above the keyboard, with overdrive beside them.
    Expanded {
        /// Compression from normal spacing (0) to the compact editor (1).
        compact: f32,
    },
    /// All seven dials sit on one row.
    Folded,
}

impl Layout {
    /// Place a named control relative to the origin of the authored rack row.
    #[must_use]
    pub fn dial(self, origin: (f32, f32), index: usize) -> Option<RackDial> {
        let &(label, parameter) = DIALS.get(index)?;
        let slot = f32::from(u8::try_from(index).ok()?);
        let (x, y) = match self {
            Self::Folded => (242.0 + 70.0 * slot, 23.0),
            Self::Expanded { compact } if parameter == Parameter::Overdrive => {
                (172.0, 41.0 - 2.0 * compact.clamp(0.0, 1.0))
            }
            Self::Expanded { .. } => (242.0 + 81.0 * slot, 25.0),
        };
        Some(RackDial {
            parameter,
            label,
            center: (origin.0 + x, origin.1 + y),
        })
    }
}

/// Geometry and semantic binding of one rack control.
#[derive(Clone, Copy, Debug)]
pub struct RackDial {
    /// Instrument parameter controlled here.
    pub parameter: Parameter,
    /// Printed legend.
    pub label: &'static str,
    /// Center of the dial in logical pixels.
    pub center: (f32, f32),
}

impl RackDial {
    fn scale(self) -> u8 {
        if self.parameter == Parameter::Overdrive {
            1
        } else {
            2
        }
    }

    /// Half-open hit area of the control in the same logical pixels as its center.
    #[must_use]
    pub fn contains(self, x: f32, y: f32) -> bool {
        let (cx, cy) = self.center;
        let (w, top, bottom) = if self.scale() == 1 {
            (14.0, 14.0, 14.0)
        } else {
            (22.0, 20.0, 23.0)
        };
        (cx - w..cx + w).contains(&x) && (cy - top..cy + bottom).contains(&y)
    }

    /// Centered legend's top edge and font size in logical pixels.
    #[must_use]
    pub fn legend(self) -> (f32, f32) {
        if self.scale() == 1 {
            (self.center.1 + 12.0, 10.0)
        } else {
            (self.center.1 + 23.0, 11.0)
        }
    }

    /// Paint the stationary skirt, cap, bevel, and graduations for caching.
    ///
    /// # Errors
    /// Returns the first painter error.
    #[allow(
        clippy::cast_possible_truncation,
        reason = "Dial caps use integer logical pixels."
    )]
    pub fn paint_body<P: Painter<Color = u32>>(self, painter: &mut P) -> Result<(), P::Error> {
        Dial {
            center: Point::new(self.center.0 as i32, self.center.1 as i32),
            scale: self.scale(),
            pointer: Point::new(0, 0),
            colors: wavegraph_ui::DialColors {
                pointer: TB303_DIAL.cap,
                ..TB303_DIAL
            },
        }
        .paint(painter)
    }

    /// Paint only the moving pointer. A position of 0..=127 spans the travel.
    /// Fractional positions retain fine edits and native-frequency readback.
    ///
    /// # Errors
    /// Returns the painter error.
    pub fn paint_pointer<P: PathPainter<Color = u32>>(
        self,
        painter: &mut P,
        position: f32,
    ) -> Result<(), P::Error> {
        let scale = f32::from(self.scale());

        // Positive y points down. The tip starts at the lower left (135
        // degrees), crosses the top at half travel, and ends at lower right.
        let angle = core::f32::consts::PI * (0.75 + 1.5 * position.clamp(0.0, 127.0) / 127.0);
        let (dy, dx) = micromath::F32Ext::sin_cos(angle);

        // Both ends of the short radial line move around the stationary cap.
        let point = |r| {
            (
                self.center.0 + r * scale * dx,
                self.center.1 + r * scale * dy,
            )
        };
        let path = [
            PathElement::MoveTo(point(2.0)),
            PathElement::LineTo(point(7.0)),
        ];
        painter.stroke_path(&path, 1.8 * scale, TB303_DIAL.pointer)
    }
}
