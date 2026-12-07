//! Layout in logical panel coordinates. A host assigns a rectangle to an
//! instrument or control group. Each group can choose its own presentation.

use crate::{Point, Rect};

mod linear;
pub use linear::{Growth, Slot, Track, arrange};

/// A role offered by the instrument and the space its controls require.
/// The role can be an application enum, so a synth and a sequencer can
/// offer different presentations.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Presentation<T> {
    /// Identifies the layout and the controls it exposes.
    pub role: T,
    /// Minimum usable width in logical units.
    pub min_width: u32,
    /// Minimum usable height in logical units.
    pub min_height: u32,
}

impl<T> Presentation<T> {
    /// Describe the smallest allocation in which this presentation is usable.
    #[must_use]
    pub const fn new(role: T, min_width: u32, min_height: u32) -> Self {
        Self {
            role,
            min_width,
            min_height,
        }
    }
}

/// Select the first presentation whose minimum width **and** height fit.
/// Supply alternatives in preference order. Empty allocations and allocations
/// too small for every alternative return `None`.
///
/// Run this when the host assigns space or the user changes the fold state.
/// A manually folded panel can offer just its strip presentation.
///
/// ```
/// use wavegraph_ui::{Point, Rect, layout::{Presentation, select_presentation}};
///
/// #[derive(Clone, Copy, Debug, PartialEq)]
/// enum BassView { Editor, Performance, Strip }
///
/// let views = [
///     Presentation::new(BassView::Editor, 480, 120),
///     Presentation::new(BassView::Performance, 160, 200),
///     Presentation::new(BassView::Strip, 240, 44),
/// ];
/// let pane = Rect { origin: Point::new(12, 48), width: 390, height: 310 };
/// assert_eq!(select_presentation(pane, &views), Some(BassView::Performance));
/// assert_eq!(select_presentation(pane, &views[2..]), Some(BassView::Strip));
/// ```
#[must_use]
pub fn select_presentation<T: Copy>(bounds: Rect, choices: &[Presentation<T>]) -> Option<T> {
    if bounds.width == 0 || bounds.height == 0 {
        return None;
    }
    choices
        .iter()
        .find(|choice| choice.min_width <= bounds.width && choice.min_height <= bounds.height)
        .map(|choice| choice.role)
}

impl Rect {
    /// Test a point against the half-open rectangle in logical coordinates.
    #[must_use]
    pub const fn contains(self, point: Point) -> bool {
        point.x >= self.origin.x
            && point.y >= self.origin.y
            && point.x.abs_diff(self.origin.x) < self.width
            && point.y.abs_diff(self.origin.y) < self.height
    }

    /// Get one of `count` evenly spaced columns. The first columns receive
    /// any leftover units. Returns `None` for an invalid index or an origin
    /// outside the coordinate range. A valid column can have zero width.
    #[must_use]
    pub fn column(self, index: u32, count: u32) -> Option<Self> {
        let (offset, width) = partition(self.width, index, count)?;
        Some(Self {
            origin: Point::new(self.origin.x.checked_add_unsigned(offset)?, self.origin.y),
            width,
            ..self
        })
    }

    /// Get one of `count` evenly spaced rows, using the same rules as
    /// [`Self::column`] on the vertical axis.
    #[must_use]
    pub fn row(self, index: u32, count: u32) -> Option<Self> {
        let (offset, height) = partition(self.height, index, count)?;
        Some(Self {
            origin: Point::new(self.origin.x, self.origin.y.checked_add_unsigned(offset)?),
            height,
            ..self
        })
    }
}

#[allow(
    clippy::arithmetic_side_effects,
    reason = "index < count makes the divisor nonzero and bounds each offset and cell by extent"
)]
fn partition(extent: u32, index: u32, count: u32) -> Option<(u32, u32)> {
    if index >= count {
        return None;
    }
    let cell = extent / count;
    let remainder = extent % count;
    let start = index * cell + index.min(remainder);
    Some((start, cell + u32::from(index < remainder)))
}

/// A uniform scale and translation from a logical panel to a drawing surface.
/// Use the same transform for drawing and its inverse for pointer input.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PanelTransform {
    scale: f64,
    offset: (f64, f64),
}

impl PanelTransform {
    /// Construct a transform with positive scale and finite components.
    #[must_use]
    pub fn new(scale: f64, offset_x: f64, offset_y: f64) -> Option<Self> {
        (scale.is_finite() && scale > 0.0 && offset_x.is_finite() && offset_y.is_finite())
            .then_some(Self {
                scale,
                offset: (offset_x, offset_y),
            })
    }

    /// Surface units per logical panel unit.
    #[must_use]
    pub const fn scale(self) -> f64 {
        self.scale
    }

    /// Surface coordinates of the panel origin.
    #[must_use]
    pub const fn offset(self) -> (f64, f64) {
        self.offset
    }

    /// Map a logical drawing position to the surface.
    #[must_use]
    pub fn to_surface(self, x: f64, y: f64) -> (f64, f64) {
        (
            x * self.scale + self.offset.0,
            y * self.scale + self.offset.1,
        )
    }

    /// Map a surface position, such as a pointer event, back to the panel.
    #[must_use]
    pub fn to_panel(self, x: f64, y: f64) -> (f64, f64) {
        (
            (x - self.offset.0) / self.scale,
            (y - self.offset.1) / self.scale,
        )
    }
}
