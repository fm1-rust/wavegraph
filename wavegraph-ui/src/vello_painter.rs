//! Draw shared controls with Vello's software renderer, GPU renderer or a retained command list.

use crate::{NativePainter, Painter, PathElement, PathPainter, Point, Rect, Surface};
use core::convert::Infallible;
use vello_cpu::{
    RenderContext,
    color::{AlphaColor, Srgb},
    kurbo::{BezPath, Circle, Line, PathEl, Rect as VelloRect, Shape, Stroke},
    peniko::Fill,
};

/// Receives Vello geometry in logical panel coordinates. Hosts with retained
/// artwork can move each path into their command list and replay it at any zoom.
pub trait VelloTarget {
    /// Default extent. Native contexts report their dimensions in pixels.
    fn bounds(&self) -> Rect;
    /// Fill a rectangle with an opaque `0xRRGGBB` color.
    fn paint_rect(&mut self, rect: VelloRect, color: u32);
    /// Fill a path using the nonzero winding rule.
    fn paint_fill(&mut self, path: BezPath, color: u32);
    /// Stroke a path with round caps and joins.
    fn paint_stroke(&mut self, path: BezPath, width: f64, color: u32);
}

/// Convert an opaque `0xRRGGBB` panel color for native Vello drawing.
#[must_use]
pub const fn vello_color(rgb: u32) -> AlphaColor<Srgb> {
    let [_, r, g, b] = rgb.to_be_bytes();
    AlphaColor::from_rgb8(r, g, b)
}

// The sparse-strips renderers accept the same paint, path and stroke operations.
macro_rules! impl_vello_target {
    ($target:ty) => {
        impl VelloTarget for $target {
            fn bounds(&self) -> Rect {
                Rect {
                    origin: Point::new(0, 0),
                    width: u32::from(self.width()),
                    height: u32::from(self.height()),
                }
            }

            fn paint_rect(&mut self, rect: VelloRect, color: u32) {
                self.set_paint(vello_color(color));
                self.fill_rect(&rect);
            }

            fn paint_fill(&mut self, path: BezPath, color: u32) {
                self.set_paint(vello_color(color));
                self.set_fill_rule(Fill::NonZero);
                self.fill_path(&path);
            }

            fn paint_stroke(&mut self, path: BezPath, width: f64, color: u32) {
                self.set_paint(vello_color(color));
                self.set_stroke(Stroke::new(width));
                self.stroke_path(&path);
            }
        }
    };
}

impl_vello_target!(RenderContext);
#[cfg(feature = "vello-gpu")]
impl_vello_target!(vello_gpu::Scene);

/// Draw shared controls on a Vello target. A CPU-only host can render the
/// finished panel directly into a premultiplied RGBA pixmap.
///
/// ```
/// use wavegraph_ui::{Led, Paint, Point, VelloPainter};
/// use wavegraph_ui::vello_cpu::{Pixmap, RenderContext, Resources};
///
/// let mut context = RenderContext::new(32, 16);
/// let lamp = Led { origin: Point::new(4, 4), width: 16, rim: 0x242424,
///                  lens: 0xe03030, core: None };
/// lamp.paint(&mut VelloPainter::new(&mut context))?;
///
/// let mut frame = Pixmap::new(context.width(), context.height());
/// context.flush();
/// context.render(&mut frame, &mut Resources::new());
/// # use wavegraph_ui::vello_color;
/// # assert_eq!(frame.sample(4, 4), vello_color(0x242424).premultiply().to_rgba8());
/// # assert_eq!(frame.sample(6, 6), vello_color(0xe03030).premultiply().to_rgba8());
/// # assert_eq!(frame.sample(3, 4).a, 0);
/// # Ok::<(), core::convert::Infallible>(())
/// ```
///
/// With `vello-gpu`, pass a `vello_gpu::Scene` to the same constructor and
/// present the scene through your renderer.
#[derive(Debug)]
pub struct VelloPainter<'a, T = RenderContext> {
    target: &'a mut T,
    bounds: Option<Rect>,
}

impl<'a, T: VelloTarget> VelloPainter<'a, T> {
    /// Borrow a target and use its reported drawing extent. Use
    /// [`Self::with_bounds`] for a native context with transformed coordinates.
    pub fn new(target: &'a mut T) -> Self {
        Self {
            target,
            bounds: None,
        }
    }

    /// Supply logical surface bounds when the target's active transform maps
    /// a panel into device pixels. The target keeps its transform and clip.
    pub fn with_bounds(target: &'a mut T, bounds: Rect) -> Self {
        Self {
            target,
            bounds: Some(bounds),
        }
    }

    /// Interleave native operations on the active renderer or recorder.
    /// Shared draws set the solid paint, fill rule and stroke as needed.
    /// Restore any native transforms or clips before resuming shared drawing.
    pub fn native_mut(&mut self) -> &mut T {
        self.target
    }
}

impl<T: VelloTarget> Painter for VelloPainter<'_, T> {
    type Color = u32;
    type Error = Infallible;

    fn fill_rect(&mut self, rect: Rect, color: u32) -> Result<(), Infallible> {
        if rect.width != 0 && rect.height != 0 {
            self.target.paint_rect(
                VelloRect::from_origin_size(
                    (f64::from(rect.origin.x), f64::from(rect.origin.y)),
                    (f64::from(rect.width), f64::from(rect.height)),
                ),
                color,
            );
        }
        Ok(())
    }

    fn fill_circle(&mut self, origin: Point, diameter: u16, color: u32) -> Result<(), Infallible> {
        if diameter != 0 {
            let radius = f64::from(diameter) * 0.5;
            let center = (f64::from(origin.x) + radius, f64::from(origin.y) + radius);
            self.target
                .paint_fill(Circle::new(center, radius).to_path(0.1), color);
        }
        Ok(())
    }

    fn stroke_line(
        &mut self,
        from: Point,
        to: Point,
        width: u16,
        color: u32,
    ) -> Result<(), Infallible> {
        if width != 0 {
            let center = |p: Point| (f64::from(p.x) + 0.5, f64::from(p.y) + 0.5);
            let path = Line::new(center(from), center(to)).to_path(0.1);
            self.target.paint_stroke(path, f64::from(width), color);
        }
        Ok(())
    }
}

fn native_path(path: &[PathElement]) -> BezPath {
    path.iter()
        .map(|element| match *element {
            PathElement::MoveTo(p) => PathEl::MoveTo(p.into()),
            PathElement::LineTo(p) => PathEl::LineTo(p.into()),
            PathElement::QuadTo(c, p) => PathEl::QuadTo(c.into(), p.into()),
            PathElement::CubicTo(c1, c2, p) => PathEl::CurveTo(c1.into(), c2.into(), p.into()),
            PathElement::Close => PathEl::ClosePath,
        })
        .collect()
}

impl<T: VelloTarget> PathPainter for VelloPainter<'_, T> {
    fn fill_path(&mut self, path: &[PathElement], color: u32) -> Result<(), Infallible> {
        self.target.paint_fill(native_path(path), color);
        Ok(())
    }

    fn stroke_path(
        &mut self,
        path: &[PathElement],
        width: f32,
        color: u32,
    ) -> Result<(), Infallible> {
        if width.is_finite() && width > 0. {
            self.target
                .paint_stroke(native_path(path), f64::from(width), color);
        }
        Ok(())
    }
}

impl<T: VelloTarget> Surface for VelloPainter<'_, T> {
    type Color = u32;
    type Error = Infallible;

    fn bounds(&self) -> Rect {
        self.bounds.unwrap_or_else(|| self.target.bounds())
    }

    fn clear(&mut self, color: u32) -> Result<(), Infallible> {
        self.fill_rect(self.bounds(), color)
    }
}

impl<T: VelloTarget> NativePainter for VelloPainter<'_, T> {
    type Target = Self;

    fn target_mut(&mut self) -> &mut Self {
        self
    }
}
