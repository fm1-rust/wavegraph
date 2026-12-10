//! Draw shared panel controls inside a GPUI canvas.

use core::fmt;

use gpui::{
    Bounds, FillOptions, FillRule, LineCap, LineJoin, PathBuilder, PathStyle, Pixels,
    Point as GpuiPoint, StrokeOptions, Window, fill, point, px, rgb, size,
};

use crate::{NativePainter, Painter, PathElement, PathPainter, Point, Rect, Surface};

/// A painter borrowing a GPUI window during the paint phase of a canvas.
///
/// Panel coordinates start at the canvas's top left. One panel unit is one GPUI
/// logical pixel, including on high-DPI displays. Drawing observes the window's
/// active content mask. To clip at the canvas edges, construct the painter
/// inside `window.with_content_mask(Some(gpui::ContentMask { bounds }), …)`.
///
/// ```
/// use wavegraph_ui::{GpuiPainter, Led, Paint, Point, gpui::{self, Styled, px}};
///
/// fn indicator() -> gpui::Canvas<()> {
///     gpui::canvas(|_, _, _| {}, |bounds, (), window, _| {
///         let led = Led {
///             origin: Point::new(2, 2), width: 20,
///             rim: 0x181818, lens: 0xff4020, core: None,
///         };
///         led.paint(&mut GpuiPainter::new(window, bounds)).expect("paint indicator");
///     }).w(px(24.)).h(px(11.))
/// }
/// ```
pub struct GpuiPainter<'a> {
    window: &'a mut Window,
    bounds: Bounds<Pixels>,
}

impl fmt::Debug for GpuiPainter<'_> {
    fn fmt(&self, fmt: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt.debug_struct("GpuiPainter")
            .field("bounds", &self.bounds)
            .finish_non_exhaustive()
    }
}

impl<'a> GpuiPainter<'a> {
    /// Borrow the window and bounds passed to a GPUI canvas's paint callback.
    pub fn new(window: &'a mut Window, bounds: Bounds<Pixels>) -> Self {
        Self { window, bounds }
    }

    /// Reborrow the same window and its active content mask for native drawing.
    /// Native GPUI calls take window coordinates. Add [`Self::canvas_bounds`]'s
    /// origin to local points before passing them to the window.
    pub fn window(&mut self) -> &mut Window {
        self.window
    }

    /// The canvas placement in the window's logical coordinates.
    #[must_use]
    pub fn canvas_bounds(&self) -> Bounds<Pixels> {
        self.bounds
    }

    /// Stroke a segment with fractional, canvas-local endpoints and flat caps.
    ///
    /// # Errors
    /// Returns GPUI's error if the path cannot be built.
    #[allow(
        clippy::arithmetic_side_effects,
        reason = "Translate logical pixels into window coordinates."
    )]
    pub fn stroke_segment(
        &mut self,
        from: GpuiPoint<Pixels>,
        to: GpuiPoint<Pixels>,
        width: Pixels,
        color: u32,
    ) -> gpui::Result<()> {
        if f32::from(width).is_finite() && width > px(0.) {
            let mut path = PathBuilder::stroke(width);
            path.move_to(self.bounds.origin + from);
            path.line_to(self.bounds.origin + to);
            self.window.paint_path(path.build()?, rgb(color));
        }
        Ok(())
    }

    #[allow(
        clippy::arithmetic_side_effects,
        reason = "Translate logical pixels into window coordinates."
    )]
    fn paint_path(
        &mut self,
        path: &[PathElement],
        style: PathStyle,
        color: u32,
    ) -> gpui::Result<()> {
        if path.is_empty() {
            return Ok(());
        }
        let at = |(x, y)| self.bounds.origin + point(px(x), px(y));
        let mut builder = PathBuilder::default().with_style(style);
        for element in path {
            match *element {
                PathElement::MoveTo(p) => builder.move_to(at(p)),
                PathElement::LineTo(p) => builder.line_to(at(p)),
                PathElement::QuadTo(control, p) => builder.curve_to(at(p), at(control)),
                PathElement::CubicTo(a, b, p) => builder.cubic_bezier_to(at(p), at(a), at(b)),
                PathElement::Close => builder.close(),
            }
        }
        self.window.paint_path(builder.build()?, rgb(color));
        Ok(())
    }
}

#[allow(
    clippy::arithmetic_side_effects,
    clippy::cast_precision_loss,
    reason = "GPUI places primitives in floating-point logical pixels."
)]
impl Painter for GpuiPainter<'_> {
    type Color = u32;
    type Error = anyhow::Error;

    fn fill_rect(&mut self, bounds: Rect, color: u32) -> gpui::Result<()> {
        if bounds.width != 0 && bounds.height != 0 {
            let origin =
                self.bounds.origin + point(px(bounds.origin.x as f32), px(bounds.origin.y as f32));
            let extent = size(bounds.width.into(), bounds.height.into());
            self.window
                .paint_quad(fill(Bounds::new(origin, extent), rgb(color)));
        }
        Ok(())
    }

    fn fill_circle(&mut self, origin: Point, diameter: u16, color: u32) -> gpui::Result<()> {
        if diameter != 0 {
            let d = px(f32::from(diameter));
            let origin = self.bounds.origin + point(px(origin.x as f32), px(origin.y as f32));
            let quad = fill(Bounds::new(origin, size(d, d)), rgb(color));
            self.window.paint_quad(quad.corner_radii(d * 0.5));
        }
        Ok(())
    }

    fn stroke_line(&mut self, from: Point, to: Point, width: u16, color: u32) -> gpui::Result<()> {
        let center = |p: Point| point(px(p.x as f32 + 0.5), px(p.y as f32 + 0.5));
        self.stroke_segment(center(from), center(to), px(f32::from(width)), color)
    }
}

impl PathPainter for GpuiPainter<'_> {
    fn fill_path(&mut self, path: &[PathElement], color: u32) -> gpui::Result<()> {
        self.paint_path(
            path,
            PathStyle::Fill(FillOptions {
                fill_rule: FillRule::NonZero,
            }),
            color,
        )
    }

    fn stroke_path(&mut self, path: &[PathElement], width: f32, color: u32) -> gpui::Result<()> {
        if width.is_finite() && width > 0. {
            let options = StrokeOptions {
                line_width: width,
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..StrokeOptions::default()
            };
            self.paint_path(path, PathStyle::Stroke(options), color)?;
        }
        Ok(())
    }
}

impl Surface for GpuiPainter<'_> {
    type Color = u32;
    type Error = anyhow::Error;

    fn bounds(&self) -> Rect {
        Rect {
            origin: Point::default(),
            width: self.bounds.size.width.ceil().into(),
            height: self.bounds.size.height.ceil().into(),
        }
    }

    fn clear(&mut self, color: u32) -> gpui::Result<()> {
        self.window.paint_quad(fill(self.bounds, rgb(color)));
        Ok(())
    }
}

impl NativePainter for GpuiPainter<'_> {
    type Target = Self;

    fn target_mut(&mut self) -> &mut Self {
        self
    }
}
