//! The layered dial used on the WaveGraph 303 faceplate.
#![allow(
    clippy::arithmetic_side_effects,
    reason = "Knob positions and scale fit u8; the largest scaled dimension is 22 × 255 in u16"
)]

use crate::{Paint, Painter, Point, Rect};

/// Pointer tip for a knob with positions from zero through `max`.
///
/// The sweep has 17 positions, beginning at the lower left and ending at the
/// lower right. Intermediate values round down to the preceding position.
/// Values above the maximum select the last position. A zero maximum selects
/// the first position.
#[must_use]
pub fn dial_pointer(value: u8, max: u8) -> Point {
    const DIRECTIONS: [(i32, i32); 17] = [
        (-5, 5),
        (-6, 4),
        (-7, 3),
        (-7, 1),
        (-7, 0),
        (-6, -3),
        (-5, -5),
        (-3, -6),
        (0, -7),
        (3, -6),
        (5, -5),
        (6, -3),
        (7, 0),
        (7, 1),
        (7, 3),
        (6, 4),
        (5, 5),
    ];
    let index = usize::from(value.min(max)) * (DIRECTIONS.len() - 1) / usize::from(max.max(1));
    let (x, y) = DIRECTIONS[index];
    Point::new(x, y)
}

/// Colors for the dial's face, scale and position indicator.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DialColors<C> {
    /// Shadow cast below and to the right of the skirt.
    pub shadow: C,
    /// Outer ring of the knob.
    pub skirt: C,
    /// Highlight on the upper-left edge of the cap.
    pub bevel: C,
    /// Flat surface under the pointer.
    pub cap: C,
    /// Marks printed around the knob.
    pub tick: C,
    /// Indicator painted on the cap.
    pub pointer: C,
}

/// A 303 dial with independently paintable automation marker.
///
/// The center is in target coordinates. The pointer and marker offsets use
/// compact faceplate units, with positive Y down. At scale one the cap is
/// 16 pixels across and the pointer tip travels about seven pixels from center.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Dial<C> {
    /// Center of the cap in the host's layout.
    pub center: Point,
    /// Target units per faceplate unit. Zero hides the dial.
    pub scale: u8,
    /// Offset of the stored setting's pointer tip from the center.
    pub pointer: Point,
    /// Resolved colors, including any selection or overlay shading.
    pub colors: DialColors<C>,
}

impl<C> Dial<C> {
    #[inline]
    fn at(&self, x: i32, y: i32) -> Point {
        let scale = i32::from(self.scale);
        Point::new(
            self.center.x.saturating_add(x.saturating_mul(scale)),
            self.center.y.saturating_add(y.saturating_mul(scale)),
        )
    }

    /// Paint the square marking the automated value, over any panel markings.
    /// The offset locates its top-left corner relative to the dial center.
    ///
    /// # Errors
    ///
    /// Returns the painter's error if filling the marker fails.
    pub fn paint_marker<P: Painter<Color = C> + ?Sized>(
        &self,
        painter: &mut P,
        offset: Point,
        color: C,
    ) -> Result<(), P::Error> {
        let size = 3 * u32::from(self.scale);
        painter.fill_rect(
            Rect {
                origin: self.at(offset.x, offset.y),
                width: size,
                height: size,
            },
            color,
        )
    }
}

impl<P: Painter + ?Sized> Paint<P> for Dial<P::Color> {
    fn paint(&self, painter: &mut P) -> Result<(), P::Error> {
        let scale = u16::from(self.scale);
        if scale == 0 {
            return Ok(());
        }
        let colors = self.colors;
        // As in the FM-1 face, the integer center of an even-diameter circle
        // lies on the upper-left of its four central pixels.
        for (offset, diameter, color) in [
            (1, 22, colors.shadow),
            (0, 21, colors.skirt),
            (-1, 17, colors.bevel),
            (0, 16, colors.cap),
        ] {
            let diameter = diameter * scale;
            let radius = i32::from((diameter - 1) / 2);
            let center = self.at(offset, offset);
            let origin = Point::new(
                center.x.saturating_sub(radius),
                center.y.saturating_sub(radius),
            );
            painter.fill_circle(origin, diameter, color)?;
        }
        for (x, y) in [(-13, 3), (-11, -6), (0, -11), (11, -6), (13, 3)] {
            painter.fill_rect(
                Rect {
                    origin: self.at(x, y),
                    width: u32::from(scale),
                    height: 2 * u32::from(scale),
                },
                colors.tick,
            )?;
        }
        let tip = self.pointer;
        painter.stroke_line(
            self.at(tip.x / 3, tip.y / 3),
            self.at(tip.x, tip.y),
            2 * scale,
            colors.pointer,
        )
    }
}
