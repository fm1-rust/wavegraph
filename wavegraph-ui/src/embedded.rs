//! Draw shared controls on an `embedded-graphics` target.

pub mod tb303;

use crate::{NativePainter, Painter, Point, Rect, Surface};
use embedded_graphics::{
    geometry::{Point as EgPoint, Size},
    prelude::{DrawTarget, Drawable, Primitive},
    primitives::{Circle, Line, PrimitiveStyle, Rectangle},
};

/// A painter that borrows a target, including its color type and clip region.
#[derive(Debug)]
pub struct Embedded<'a, D> {
    target: &'a mut D,
}

impl<'a, D> Embedded<'a, D> {
    /// Borrow the target for painting.
    pub fn new(target: &'a mut D) -> Self {
        Self { target }
    }

    /// Reborrow the same target to interleave native drawing with shared controls.
    pub fn target_mut(&mut self) -> &mut D {
        self.target
    }
}

impl<D: DrawTarget> NativePainter for Embedded<'_, D> {
    type Target = D;

    fn target_mut(&mut self) -> &mut D {
        Embedded::target_mut(self)
    }
}

impl<D: DrawTarget + ?Sized> Surface for D {
    type Color = D::Color;
    type Error = D::Error;

    fn bounds(&self) -> Rect {
        let area = self.bounding_box();
        Rect {
            origin: area.top_left.into(),
            width: area.size.width,
            height: area.size.height,
        }
    }

    fn clear(&mut self, color: D::Color) -> Result<(), D::Error> {
        DrawTarget::clear(self, color)
    }
}

impl From<Point> for EgPoint {
    fn from(p: Point) -> Self {
        Self::new(p.x, p.y)
    }
}

impl From<EgPoint> for Point {
    fn from(p: EgPoint) -> Self {
        Self::new(p.x, p.y)
    }
}

impl<D: DrawTarget> Painter for Embedded<'_, D> {
    type Color = D::Color;
    type Error = D::Error;

    fn fill_rect(&mut self, bounds: Rect, color: D::Color) -> Result<(), D::Error> {
        let area = Rectangle::new(bounds.origin.into(), Size::new(bounds.width, bounds.height));
        self.target.fill_solid(&area, color)
    }

    fn fill_circle(
        &mut self,
        origin: Point,
        diameter: u16,
        color: D::Color,
    ) -> Result<(), D::Error> {
        Circle::new(origin.into(), u32::from(diameter))
            .into_styled(PrimitiveStyle::with_fill(color))
            .draw(self.target)
    }

    fn stroke_line(
        &mut self,
        from: Point,
        to: Point,
        width: u16,
        color: D::Color,
    ) -> Result<(), D::Error> {
        Line::new(from.into(), to.into())
            .into_styled(PrimitiveStyle::with_stroke(color, u32::from(width)))
            .draw(self.target)
    }
}
