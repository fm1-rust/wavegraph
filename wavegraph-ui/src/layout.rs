//! Layout in logical panel coordinates. A host assigns a rectangle to an
//! instrument or control group. Each group can choose its own presentation.

use crate::{Point, Rect};

mod linear;
pub use linear::{Growth, Slot, Track, arrange, arrange_split, drag_split};

/// A presentation's measured size along one logical axis.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SizeRequest {
    /// Smallest playable extent. A host must honor this or select another presentation.
    pub minimum: u16,
    /// Comfortable extent, usable as a weight when dividing the available space.
    pub preferred: u16,
    // Zero leaves the compact presentation choice to the host.
    keep_open: u16,
}

impl SizeRequest {
    /// Declare the dimensions of the visible controls, including their spacing.
    #[must_use]
    pub const fn new(minimum: u16, preferred: u16) -> Self {
        Self {
            minimum,
            preferred,
            keep_open: 0,
        }
    }

    /// Reserve additional space when an instrument needs a stronger guarantee.
    /// A smaller request leaves the measured floor intact. The preferred weight
    /// continues to describe the same set of controls.
    #[must_use]
    pub const fn with_minimum(self, requested: u16) -> Self {
        Self {
            minimum: if requested > self.minimum {
                requested
            } else {
                self.minimum
            },
            ..self
        }
    }

    /// Ask to keep this presentation when the parent proposes a compact one.
    /// `requested` is the minimum extent needed for that exception. Zero
    /// withdraws the request. Ordinary editor layout uses `minimum` and
    /// `preferred` regardless of this preference.
    #[must_use]
    pub const fn keep_open_at(self, requested: u16) -> Self {
        Self {
            keep_open: requested,
            ..self
        }
    }

    /// Minimum extent of an opted-in editor in a compact layout. A host
    /// can offer this extent with [`Track::foldable`] and let [`arrange`]
    /// check it alongside the other panes and any shared header. A manual
    /// fold can always be declared as a fixed strip.
    #[must_use]
    pub const fn keep_open_minimum(self) -> Option<u16> {
        if self.keep_open == 0 {
            None
        } else if self.keep_open > self.minimum {
            Some(self.keep_open)
        } else {
            Some(self.minimum)
        }
    }

    /// Measure groups sharing this span, such as columns placed side by side.
    /// The combined presentation carries the largest keep-open request.
    #[must_use]
    pub const fn max(self, other: Self) -> Self {
        Self::new(
            if self.minimum > other.minimum {
                self.minimum
            } else {
                other.minimum
            },
            if self.preferred > other.preferred {
                self.preferred
            } else {
                other.preferred
            },
        )
        .keep_open_at(if self.keep_open > other.keep_open {
            self.keep_open
        } else {
            other.keep_open
        })
    }
}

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

/// How a component uses the rectangle its parent has assigned.
pub trait Layout {
    /// Resolve the component's coordinate system for the offered width and height.
    /// Returns `None` if the requested geometry cannot be represented.
    #[must_use]
    fn allocate(self, offered: (f64, f64)) -> Option<LayoutBox>;
}

/// An authored faceplate that zooms uniformly and stays centered within its frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scaled {
    /// Width of the faceplate in design units.
    pub width: f64,
    /// Height of the faceplate in design units.
    pub height: f64,
}

/// A component that takes the offered size and lays out children with [`Responsive::arrange`].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Responsive;

/// Local geometry used to lay out, draw and hit-test a component.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayoutBox {
    /// Width and height in the component's coordinate system.
    pub size: (f64, f64),
    /// Map the component into its assigned frame, relative to that frame's origin.
    pub transform: PanelTransform,
}

impl LayoutBox {
    fn fit(size: (f64, f64), offered: (f64, f64)) -> Option<Self> {
        Some(Self {
            size,
            transform: PanelTransform::fit_centered(size, offered)?,
        })
    }
}

impl Layout for Scaled {
    fn allocate(self, offered: (f64, f64)) -> Option<LayoutBox> {
        LayoutBox::fit((self.width, self.height), offered)
    }
}

impl Layout for Responsive {
    fn allocate(self, offered: (f64, f64)) -> Option<LayoutBox> {
        LayoutBox::fit(offered, offered)
    }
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

    /// Uniformly fit a logical panel inside a surface, centering any spare space.
    /// Both sizes are (width, height) and both origins are (0, 0).
    /// Returns `None` for nonpositive or nonfinite dimensions or an
    /// unrepresentable transform.
    #[must_use]
    pub fn fit_centered(panel: (f64, f64), surface: (f64, f64)) -> Option<Self> {
        let (width, height) = panel;
        let (surface_width, surface_height) = surface;
        if [width, height, surface_width, surface_height]
            .into_iter()
            .any(|size| !size.is_finite() || size <= 0.)
        {
            return None;
        }
        let scale = (surface_width / width).min(surface_height / height);
        Self::new(
            scale,
            (surface_width - width * scale) * 0.5,
            (surface_height - height * scale) * 0.5,
        )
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
