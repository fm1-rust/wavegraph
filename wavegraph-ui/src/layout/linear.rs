//! Resolve a finite row or column on a layout change.

use super::Responsive;

/// How an active track uses the space left after fitting presentations.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Growth {
    priority: u8,
    weight: u8,
}

impl Growth {
    /// Only the highest priority with positive weight grows. At that priority
    /// a weight of two receives twice as much surplus as a weight of one.
    /// Zero weight keeps the selected size.
    #[must_use]
    pub const fn new(priority: u8, weight: u8) -> Self {
        Self { priority, weight }
    }
}

#[derive(Clone, Copy, Debug)]
enum Kind {
    Plain,
    Header,
    Fold {
        expanded: u16,
        header: Option<usize>,
    },
}

/// A child's size requirements along one axis, in logical units.
#[derive(Clone, Copy, Debug)]
pub struct Track {
    size: u16,
    kind: Kind,
    growth: Growth,
}

impl Track {
    /// A strut reserves exactly this extent, e.g. for a button, strip or gutter.
    #[must_use]
    pub const fn fixed(size: u16) -> Self {
        Self::flex(size, Growth::new(0, 0))
    }

    /// A spring reserves a minimum and takes a weighted share of the surplus.
    /// It shrinks back to its minimum as the container contracts.
    #[must_use]
    pub const fn flex(minimum: u16, growth: Growth) -> Self {
        Self {
            size: minimum,
            kind: Kind::Plain,
            growth,
        }
    }

    /// Offer an expanded presentation. A compact track keeps its compact size.
    /// Expansion may require a shared header, identified by its track index.
    #[must_use]
    pub const fn foldable(
        compact: u16,
        expanded: u16,
        growth: Growth,
        header: Option<usize>,
    ) -> Self {
        Self {
            size: compact,
            kind: Kind::Fold { expanded, header },
            growth,
        }
    }

    /// Reserve this extent once if any referencing track expands, otherwise zero.
    #[must_use]
    pub const fn header(size: u16) -> Self {
        Self {
            kind: Kind::Header,
            ..Self::fixed(size)
        }
    }

    fn active_growth(self, expanded: bool) -> Growth {
        if matches!(self.kind, Kind::Fold { .. }) && !expanded {
            Growth::default()
        } else {
            self.growth
        }
    }
}

/// A half-open span relative to the parent's origin. Use the same span for
/// painting and hit testing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Slot {
    /// Start in logical coordinates.
    pub start: f32,
    /// End in logical coordinates.
    pub end: f32,
    /// Whether a foldable child received its expanded presentation.
    pub expanded: bool,
}

impl Slot {
    /// The assigned width of a column or height of a row.
    #[must_use]
    pub fn extent(self) -> f32 {
        self.end - self.start
    }
}

/// Arrange a row or column with [`Responsive::arrange`].
#[must_use]
pub fn arrange<const N: usize>(
    extent: f32,
    tracks: &[Track; N],
    preferred: Option<usize>,
) -> Option<[Slot; N]> {
    Responsive::arrange(extent, tracks, preferred)
}

impl Responsive {
    /// Fill one axis of a finite container with adjacent slots, in declaration order.
    ///
    /// First reserve all minima. Offer expansion to the preferred child first,
    /// then to the others in order, charging any shared header on first use.
    /// Divide the surplus by weight at the highest eligible growth priority.
    /// A low-priority flexible track provides a fallback when every editor folds.
    ///
    /// On success the first slot starts at zero and the last ends at `extent`.
    /// Returns `None` if the minima exceed the budget, surplus has no receiver,
    /// the extent is negative or nonfinite, or a track declaration is invalid.
    /// The preferred index must exist, header references must name a header, and
    /// an expanded extent must be at least the compact extent. Aggregate minima
    /// and weights must fit in a `u32`. Slot boundaries are rounded to `f32`;
    /// above 2²⁴ logical units, adjacent unit coordinates can coincide.
    ///
    /// The resolver takes linear time, uses fixed-size arrays and performs no heap
    /// allocation. Cache the result until the allocation or a declaration changes.
    ///
    /// Two equal spring margins center a fixed-width button. Each margin contracts
    /// back to eight units when the toolbar returns to its minimum width.
    ///
    /// ```
    /// use wavegraph_ui::layout::{Growth, Responsive, Track};
    ///
    /// let margin = Track::flex(8, Growth::new(0, 1));
    /// let toolbar = [margin, Track::fixed(32), margin];
    /// for (width, padding) in [(48., 8.), (80., 24.), (48., 8.)] {
    ///     let [left, button, right] = Responsive::arrange(width, &toolbar, None).expect("toolbar fits");
    ///     assert_eq!(left.extent(), padding);
    ///     assert_eq!(button.extent(), 32.);
    ///     assert_eq!(right.extent(), padding);
    /// }
    /// ```
    #[must_use]
    #[allow(
        clippy::arithmetic_side_effects,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "Each upgrade costs at most two u16 sizes. Accepted costs fit the remaining budget and each prefix fits its checked total."
    )]
    pub fn arrange<const N: usize>(
        extent: f32,
        tracks: &[Track; N],
        preferred: Option<usize>,
    ) -> Option<[Slot; N]> {
        if !extent.is_finite() || extent < 0. || preferred.is_some_and(|index| index >= N) {
            return None;
        }

        let mut sizes = tracks.map(|track| match track.kind {
            Kind::Header => 0,
            _ => track.size,
        });
        let mut minimum = sizes
            .iter()
            .try_fold(0_u32, |sum, &size| sum.checked_add(size.into()))?;
        let mut budget = (extent as u32).checked_sub(minimum)?;
        let mut slots = [Slot::default(); N];

        for index in preferred
            .into_iter()
            .chain((0..N).filter(|&i| Some(i) != preferred))
        {
            let track = tracks[index];
            let Kind::Fold { expanded, header } = track.kind else {
                continue;
            };
            let mut cost = u32::from(expanded.checked_sub(track.size)?);
            if let Some(h) = header {
                let heading = tracks.get(h)?;
                if !matches!(heading.kind, Kind::Header) {
                    return None;
                }
                cost += u32::from(heading.size - sizes[h]);
            }
            if cost <= budget {
                budget -= cost;
                minimum += cost;
                sizes[index] = expanded;
                slots[index].expanded = true;
                if let Some(h) = header {
                    sizes[h] = tracks[h].size;
                }
            }
        }

        let mut priority = 0;
        let mut shares = 0_u32;
        for (track, slot) in tracks.iter().zip(&slots) {
            let growth = track.active_growth(slot.expanded);
            if growth.weight > 0 && growth.priority >= priority {
                if growth.priority > priority {
                    shares = 0;
                    priority = growth.priority;
                }
                shares = shares.checked_add(growth.weight.into())?;
            }
        }
        let surplus = extent - minimum as f32;
        if shares == 0 && (budget > 0 || surplus > 0. || extent >= u32::MAX as f32) {
            return None;
        }
        Some(place(
            extent,
            minimum,
            shares.into(),
            slots,
            |i, expanded| {
                let growth = tracks[i].active_growth(expanded);
                let weight = if growth.priority == priority {
                    growth.weight
                } else {
                    0
                };
                (sizes[i], weight.into())
            },
        ))
    }
}

/// Place the panes and fixed chrome of a split view along one axis.
///
/// In a `(minimum, weight)` declaration, zero weight fixes a slot at its
/// minimum. Other panes share the available extent in proportion to their
/// weights. If a share falls below its minimum, pin that pane at the minimum
/// and divide the remaining space among the others. Equal weights therefore
/// produce equal total extents whenever both minima fit those shares.
///
/// All slots are plain. The caller chooses the presentation and fold state.
/// The solver uses fixed-size arrays. Each pass either finishes the layout
/// or pins at least one additional pane.
///
/// Returns `None` for a negative or nonfinite extent or weight, when the
/// minima exceed the extent or `u32::MAX`, or when no slot can take surplus.
#[must_use]
pub fn arrange_split<const N: usize>(extent: f32, tracks: &[(u16, f32); N]) -> Option<[Slot; N]> {
    let minimum = tracks
        .iter()
        .try_fold(0_u32, |sum, &(size, _)| sum.checked_add(u32::from(size)))?;
    if !extent.is_finite()
        || f64::from(extent) < f64::from(minimum)
        || tracks.iter().any(|&(_, w)| !w.is_finite() || w < 0.)
    {
        return None;
    }
    let mut panes = *tracks;
    loop {
        // Recompute both totals. Subtracting a pinned pane's large weight
        // from a previously rounded sum could erase a smaller pane's claim.
        let fixed: u32 = panes
            .iter()
            .filter(|p| p.1 == 0.)
            .map(|p| u32::from(p.0))
            .sum();
        let weight: f64 = panes.iter().map(|p| f64::from(p.1)).sum();
        let available = f64::from(extent) - f64::from(fixed);
        if weight == 0. && available > 0. {
            return None;
        }
        let unit = if weight > 0. { available / weight } else { 0. };
        let mut pinned = false;
        for (min, w) in &mut panes {
            if *w > 0. && unit * f64::from(*w) < f64::from(*min) {
                *w = 0.;
                pinned = true;
            }
        }
        if !pinned {
            return Some(place(
                extent,
                fixed,
                weight,
                [Slot::default(); N],
                |i, _| {
                    let (min, w) = panes[i];
                    (if w == 0. { min } else { 0 }, w)
                },
            ));
        }
    }
}

#[allow(
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    reason = "Minima sum to the checked total. Each boundary is a finite coordinate bounded by the f32 extent."
)]
fn place<const N: usize>(
    extent: f32,
    minimum: u32,
    shares: f64,
    mut slots: [Slot; N],
    track: impl Fn(usize, bool) -> (u16, f32),
) -> [Slot; N] {
    let surplus = f64::from(extent) - f64::from(minimum);
    let per_share = if shares > 0. { surplus / shares } else { 0. };
    let mut remaining = minimum;
    let mut used = 0.;
    let mut start = 0.;
    for (i, slot) in slots.iter_mut().enumerate() {
        let (size, weight) = track(i, slot.expanded);
        remaining -= u32::from(size);
        used += f64::from(weight);
        // Anchor trailing fixed controls to the far edge. Round each shared
        // boundary only once, after accounting for the cumulative weights.
        let right = f64::from(extent) - f64::from(remaining);
        let end = if used == shares {
            right
        } else {
            (f64::from(minimum - remaining) + per_share * used).min(right)
        } as f32;
        slot.start = start;
        slot.end = end;
        start = end;
    }
    slots
}

/// Adjust two pane weights for a drag within a layout from [`arrange_split`].
///
/// Supply the extents and weights at pointer-down and the displacement from
/// that same position. A positive displacement enlarges the first pane.
/// The pair keeps its combined extent, including when the pointer passes a
/// stop and comes back. Target heights are converted to weights at the
/// original units per weight, so other panes keep their sizes even when one
/// of the dragged panes had been pinned. At zero displacement the exact
/// original weights are restored.
///
/// Returns `None` for a nonfinite input, a negative extent or weight, or a
/// movement whose weight scale cannot be inferred or represented.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    reason = "New weights are checked against the range of f32 before use."
)]
pub fn drag_split(
    extents: [f32; 2],
    minima: [u16; 2],
    weights: [f32; 2],
    delta: f32,
) -> Option<[f32; 2]> {
    if !delta.is_finite()
        || extents
            .into_iter()
            .chain(weights)
            .any(|v| !v.is_finite() || v < 0.)
    {
        return None;
    }
    let room: [f64; 2] =
        core::array::from_fn(|i| (f64::from(extents[i]) - f64::from(minima[i])).max(0.));
    let delta = f64::from(delta).clamp(-room[0], room[1]);
    if delta == 0. {
        return Some(weights);
    }
    // An unpinned pane measures the solver's unit. If rounding makes a
    // pinned pane appear fractionally above its minimum, its ratio can
    // only overestimate the unit, so take the smaller of the candidates.
    let unit = (0..2)
        .filter(|&i| room[i] > 0. && weights[i] > 0.)
        .map(|i| f64::from(extents[i]) / f64::from(weights[i]))
        .reduce(f64::min)?;
    let heights = [f64::from(extents[0]) + delta, f64::from(extents[1]) - delta];
    let updated = heights.map(|h| (h / unit) as f32);
    heights
        .into_iter()
        .zip(updated)
        .all(|(h, w)| w.is_finite() && (h == 0. || w > 0.))
        .then_some(updated)
}
