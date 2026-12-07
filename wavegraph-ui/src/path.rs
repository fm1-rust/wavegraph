use crate::Painter;

/// One absolute command in a vector path, in continuous logical coordinates
/// with positive y down. Each subpath starts with a move. Callers supply finite
/// coordinates and can start another subpath after a close.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PathElement {
    /// Start a new subpath at this point.
    MoveTo((f32, f32)),
    /// Draw a straight segment to its endpoint.
    LineTo((f32, f32)),
    /// Draw a quadratic Bézier with one control point followed by its endpoint.
    QuadTo((f32, f32), (f32, f32)),
    /// Draw a cubic Bézier with two control points followed by its endpoint.
    CubicTo((f32, f32), (f32, f32), (f32, f32)),
    /// Join the current subpath to its start.
    Close,
}

/// Optional vector operations for controls with custom outlines.
///
/// Commands borrow their geometry for the duration of a draw. An adapter can
/// translate them to its native path representation, respecting the same
/// transform, clipping and draw order as the primitive [`Painter`] methods.
pub trait PathPainter: Painter {
    /// Fill using nonzero winding. Open subpaths are implicitly closed for filling.
    ///
    /// # Errors
    /// Returns the backend's drawing error.
    fn fill_path(&mut self, path: &[PathElement], color: Self::Color) -> Result<(), Self::Error>;

    /// Stroke with round caps and joins. Width is in logical units.
    /// A nonpositive or nonfinite width paints nothing.
    ///
    /// # Errors
    /// Returns the backend's drawing error.
    fn stroke_path(
        &mut self,
        path: &[PathElement],
        width: f32,
        color: Self::Color,
    ) -> Result<(), Self::Error>;
}
