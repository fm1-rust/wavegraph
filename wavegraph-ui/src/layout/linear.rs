//! Resolve a finite row or column on a layout change.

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
    /// Reserve exactly this extent. Use a fixed track for a manual fold or gap.
    #[must_use]
    pub const fn fixed(size: u16) -> Self {
        Self::flex(size, Growth::new(0, 0))
    }

    /// Reserve a minimum and participate in surplus distribution.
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
    let per_share = surplus / shares.max(1) as f32;
    let mut start = 0.;
    let mut remaining_min = minimum;
    let mut used_shares = 0_u32;
    for ((track, slot), size) in tracks.iter().zip(&mut slots).zip(sizes) {
        remaining_min -= u32::from(size);
        let growth = track.active_growth(slot.expanded);
        if growth.priority == priority {
            used_shares += u32::from(growth.weight);
        }
        // Anchor the trailing fixed controls to the far edge. Compute shared
        // boundaries from cumulative weights so rounding never opens a seam.
        let right = extent - remaining_min as f32;
        let end = if used_shares == shares {
            right
        } else {
            ((minimum - remaining_min) as f32 + per_share * used_shares as f32).min(right)
        };
        slot.start = start;
        slot.end = end;
        start = end;
    }
    Some(slots)
}
