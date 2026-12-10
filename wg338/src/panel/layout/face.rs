//! Map a fixed piece of instrument artwork into its assigned rack row.

use super::{
    Bounds, FULL_RACK_HEIGHT, GAP, Growth, HEADER, ROW_SLOTS, RackLayout, RackSizing, STEPS, STRIP,
    Slot, Track, WIDTH, arrange, editor_requests, master::MasterHeader,
};
use std::sync::LazyLock;
use wavegraph_ui::layout::{Layout, PanelTransform, Scaled};

// The factory rack establishes one design-space rectangle per presentation.
// Its measurements are shared by every live layout and do not need a viewport.
struct FactoryPage {
    slots: [Slot; 12],
    header: MasterHeader,
    columns: (Slot, Slot, usize),
}

static FACTORY: LazyLock<FactoryPage> = LazyLock::new(|| {
    let [_, time, _, bank, _] = arrange(
        WIDTH,
        &[
            Track::fixed(722), // bass controls
            Track::flex(0, Growth::new(0, 1)),
            Track::fixed(GAP),
            Track::fixed(212), // eight 25-unit pattern keys and two margins
            Track::fixed(20),
        ],
        None,
    )
    .expect("the authored width fits all control columns");
    let bass_columns = STEPS / 2;
    FactoryPage {
        slots: RackSizing::default().rows(FULL_RACK_HEIGHT, editor_requests(bass_columns)),
        header: MasterHeader::new(WIDTH, f32::from(HEADER - GAP)),
        columns: (time, bank, bass_columns),
    }
});

pub(super) fn columns() -> (Slot, Slot, usize) {
    FACTORY.columns
}

fn authored_row(track: usize, expanded: bool) -> Slot {
    let mut row = FACTORY.slots[ROW_SLOTS[track]];
    row.expanded = expanded;
    if !expanded {
        row.end = row.start + f32::from(STRIP);
    }
    row
}

pub(in crate::panel) fn max_height(track: usize, expanded: bool, width: f32) -> f32 {
    let height = if expanded {
        FACTORY.slots[ROW_SLOTS[track]].extent()
    } else {
        f32::from(STRIP)
    };
    height * (width / WIDTH)
}

/// Cap each allocated row at the height its faceplate can use at this width.
/// Shift the remaining slots up and return the height available to the master.
pub(super) fn pack(slots: &mut [Slot; 12], folded: [bool; 4], width: f32) -> f32 {
    let mut released = 0.;
    let mut track = 0;
    for (i, slot) in slots.iter_mut().enumerate() {
        let height = slot.extent();
        slot.start -= released;
        if ROW_SLOTS.get(track) == Some(&i) {
            let fit = max_height(track, !folded[track], width);
            released += (height - fit).max(0.);
            track += 1;
        }
        slot.end -= released;
    }
    released
}

/// Fit the artwork once when the rack assigns this row a new frame.
pub(super) fn fit(track: usize, row: Slot, width: f32, split_height: f32) -> PanelTransform {
    let art = authored_row(track, row.expanded);
    let face = Scaled {
        width: WIDTH.into(),
        height: art.extent().into(),
    };
    let fit = face
        .allocate((width.into(), split_height.into()))
        .expect("the faceplate and its frame have positive extents")
        .transform;
    at_top(track, row.start, fit.scale())
}

pub(super) fn at_top(track: usize, top: f32, scale: f64) -> PanelTransform {
    let origin = FACTORY.slots[ROW_SLOTS[track]].start;
    PanelTransform::new(scale, 0., f64::from(top) - scale * f64::from(origin))
        .expect("rack coordinates are finite")
}

impl RackLayout {
    /// Instrument controls are drawn and hit-tested in these fixed coordinates.
    /// Folded strips retain their track's origin on the authored page.
    pub(crate) fn authored(self) -> Self {
        let rows: [Slot; 4] = core::array::from_fn(|i| authored_row(i, self.rows[i].expanded));
        let (time, bank, bass_columns) = columns();
        let mut ruler = FACTORY.slots[5];
        if !rows[2].expanded && !rows[3].expanded {
            ruler.end = ruler.start;
        }
        let mut scope = FACTORY.slots[9];
        if rows.iter().all(|r| !r.expanded) {
            scope.start = rows[3].end;
        }
        Self {
            width: WIDTH,
            height: FULL_RACK_HEIGHT,
            time,
            bank,
            bass_columns,
            rows,
            split_heights: rows.map(Slot::extent),
            ruler,
            scope,
            header: FACTORY.header,
            footer_top: FACTORY.slots[11].start,
            face_fits: [PanelTransform::new(1., 0., 0.).expect("valid identity transform"); 4],
            ..self
        }
    }

    /// Map authored drawing coordinates directly into the physical rack row.
    /// The artwork and its row monitor share the same top and bottom edges.
    pub(crate) fn face_fit(&self, track: usize) -> PanelTransform {
        self.face_fits[track]
    }

    pub(crate) fn authored_face_bounds(&self, track: usize) -> Bounds {
        let row = authored_row(track, !self.collapsed(track));
        Bounds::new(0., row.start, WIDTH, row.extent())
    }

    pub(crate) fn same_faceplates(&self, other: &Self) -> bool {
        self.compact == other.compact && (0..4).all(|i| self.collapsed(i) == other.collapsed(i))
    }

    /// Room for the channel level beside a face narrowed by a divider edit.
    pub(in crate::panel) fn channel_monitor(&self, track: usize) -> Bounds {
        let row = self.rows[track];
        let right = (self.face_fit(track).scale() * f64::from(WIDTH)) as f32;
        Bounds::new(right, row.start, (self.width - right).max(0.), row.extent())
    }

    /// A captured control continues to receive coordinates outside its frame.
    #[allow(
        clippy::cast_possible_truncation,
        reason = "Panel controls use f32 coordinates."
    )]
    pub(crate) fn face_point(&self, track: usize, x: f32, y: f32) -> (f32, f32) {
        let (x, y) = self.face_fit(track).to_panel(x.into(), y.into());
        (x as f32, y as f32)
    }

    /// A press in the channel monitor or a divider does not hit an instrument.
    pub(crate) fn face_at(&self, x: f32, y: f32) -> Option<(usize, (f32, f32))> {
        let track = self
            .rows
            .iter()
            .position(|r| (r.start..r.end).contains(&y))?;
        let art = authored_row(track, self.rows[track].expanded);
        let (x, y) = self.face_point(track, x, y);
        ((0.0..WIDTH).contains(&x) && (art.start..art.end).contains(&y)).then_some((track, (x, y)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panel::{RackView, layout::DividerDrag};

    #[test]
    fn factory_faceplates_start_at_their_authored_size_and_position() {
        let rack = RackLayout::for_view(RackView::FULL, RackSizing::default());
        assert_eq!(rack.authored(), rack);
        let identity = PanelTransform::new(1., 0., 0.).expect("valid identity transform");
        for track in 0..4 {
            assert_eq!(rack.face_fit(track), identity);
        }
    }

    #[test]
    fn the_authored_page_has_identity_fits_and_factory_columns_at_every_frame_size() {
        let factory = RackLayout::for_view(RackView::FULL, RackSizing::default());
        let identity = factory.face_fit(0);
        for folded in [[false; 4], [true, false, true, false], [true; 4]] {
            let frame = RackLayout::resolve(
                1640.,
                1080.,
                RackSizing {
                    folded,
                    ..Default::default()
                },
            );
            let art = frame.authored();
            assert_eq!(art, art.authored());
            assert_eq!(
                (art.width, art.height, art.header, art.footer_top),
                (
                    factory.width,
                    factory.height,
                    factory.header,
                    factory.footer_top
                )
            );
            assert_eq!(
                (art.time, art.bank, art.bass_columns),
                (factory.time, factory.bank, factory.bass_columns)
            );
            for track in 0..4 {
                assert_eq!(art.face_fit(track), identity);
                let (x, y) = art.knob_center(track, 0);
                assert_eq!(art.face_at(x, y), Some((track, (x, y))));
                assert!(art.rows[track].end <= art.footer_top);
            }
            assert_eq!(art.master_scope_lane().height > 0., folded == [true; 4]);
            assert_eq!(art.drum_ruler_y().is_some(), !folded[2] || !folded[3]);
        }
    }

    #[test]
    fn divider_edits_scale_both_axes_and_hit_only_the_painted_artwork() {
        let mut sizing = RackSizing::default();
        let factory = RackLayout::for_view(RackView::FULL, sizing);
        let (_, pair) = factory.divider(0).expect("both bass editors start open");
        let drag = DividerDrag::new(factory, sizing, pair, 0.);
        assert!(drag.update(10., &mut sizing));
        let rack = RackLayout::for_view(RackView::FULL, sizing);
        let art = rack.authored();
        assert_eq!(art.rows, factory.rows);
        let tall_fit = rack.face_fit(0);
        let short_fit = rack.face_fit(1);
        assert_eq!(tall_fit.scale(), 1.); // width is the limit in the taller row
        assert!(short_fit.scale() < 1.);
        assert!(rack.face_at(WIDTH / 2., rack.top(0) + 1.).is_some());
        assert!(rack.face_at(1., rack.top(1) + 10.).is_some());
        let monitor = rack.channel_monitor(1);
        assert!((monitor.x + monitor.width - WIDTH).abs() < 0.001);
        assert!(monitor.width > 0.);
        assert!(rack.face_at(monitor.x + 1., monitor.y + 10.).is_none());

        let top = f64::from(art.top(1));
        let (left, y) = short_fit.to_surface(0., top);
        let (x2, y2) = short_fit.to_surface(32., top + 32.);
        assert!((x2 - left - (y2 - y)).abs() < 0.0001);
        assert!((y - f64::from(rack.top(1))).abs() < 0.0001);

        let (knob_x, knob_y) = art.knob_center(1, 2);
        let (x, y) = short_fit.to_surface(knob_x.into(), knob_y.into());
        let (track, (hit_x, hit_y)) = rack
            .face_at(x as f32, y as f32)
            .expect("mapped knob center");
        assert_eq!(track, 1);
        assert!((hit_x - knob_x).abs() < 0.0001 && (hit_y - knob_y).abs() < 0.0001);
        assert!(rack.face_point(1, WIDTH, 0.).0 > WIDTH); // captured pointer over the monitor
    }

    #[test]
    fn a_divider_tracks_the_pointer_when_either_neighbor_is_width_limited() {
        for upper in 0..3 {
            for distance in [-12., 12.] {
                let mut sizing = RackSizing::default();
                let rack = RackLayout::for_view(RackView::FULL, sizing);
                let (gap, pair) = rack.divider(upper).expect("all editors open");
                let drag = DividerDrag::new(rack, sizing, pair, gap.y);
                let pointer = gap.y + distance;
                assert!(drag.update(pointer, &mut sizing));
                let resized = RackLayout::for_view(RackView::FULL, sizing);
                let (edge, _) = resized.divider(upper).expect("both neighbors still open");
                assert!((edge.y - pointer).abs() < 0.001);
                let artwork = resized.authored();
                for (i, row) in resized.rows.iter().enumerate() {
                    let fit = resized.face_fit(i);
                    let (_, bottom) = fit.to_surface(0., artwork.rows[i].end.into());
                    assert!((bottom - f64::from(row.end)).abs() < 0.001);
                }
                let back = DividerDrag::new(resized, sizing, pair, edge.y);
                assert!(back.update(gap.y, &mut sizing));
                let restored = RackLayout::for_view(RackView::FULL, sizing);
                for (row, original) in restored.rows.iter().zip(rack.rows) {
                    assert!((row.start - original.start).abs() < 0.001);
                    assert!((row.end - original.end).abs() < 0.001);
                }
            }
        }
    }

    #[test]
    fn each_strip_uses_its_fixed_faceplate_and_recovers_its_own_pointer_coordinates() {
        let rack = RackLayout::for_view(RackView::STRIPS, RackSizing::default());
        let art = rack.authored();
        for track in 0..4 {
            assert!(art.collapsed(track));
            assert!((art.row_height(track) - f32::from(STRIP)).abs() < 0.0001);
            let x = WIDTH / 2.;
            let offset = 24.;
            let (hit_track, (hx, hy)) = rack
                .face_at(x, rack.top(track) + offset)
                .expect("inside the folded row");
            assert_eq!(hit_track, track);
            assert!((hx - x).abs() < 0.0001 && (hy - art.top(track) - offset).abs() < 0.0001);
        }
    }
}
