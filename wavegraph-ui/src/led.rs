//! Rectangular indicator lenses for instrument panels.

use crate::{Paint, Painter, Point, Rect};

/// A seven-pixel-high recessed LED in logical panel coordinates.
///
/// The 808 uses a flat lens. The 909 adds a short reflected strip in the
/// upper half. The caller chooses the colors for each level of activity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Led<C> {
    /// Top-left corner of the outer rim.
    pub origin: Point,
    /// Outer width in logical pixels. The FM-1 uses 20.
    pub width: u16,
    /// Color of the one-pixel bezel.
    pub rim: C,
    /// Color of the lens inside the bezel.
    pub lens: C,
    /// Optional color of the inset highlight.
    pub core: Option<C>,
}

impl<C> Led<C> {
    /// Outer height in logical pixels.
    pub const HEIGHT: u16 = 7;
}

impl<P: Painter + ?Sized> Paint<P> for Led<P::Color> {
    fn paint(&self, painter: &mut P) -> Result<(), P::Error> {
        let layer = |inset: u16, top: i32, height: u16| Rect {
            origin: Point::new(
                self.origin.x.saturating_add(i32::from(inset)),
                self.origin.y.saturating_add(top),
            ),
            width: u32::from(self.width.saturating_sub(inset.saturating_mul(2))),
            height: u32::from(height),
        };
        painter.fill_rect(layer(0, 0, Self::HEIGHT), self.rim)?;
        painter.fill_rect(layer(1, 1, 5), self.lens)?;
        if let Some(core) = self.core {
            painter.fill_rect(layer(4, 2, 2), core)?;
        }
        Ok(())
    }
}
