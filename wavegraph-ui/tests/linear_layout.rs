//! Public contracts for allocating a complete row or column.
use wavegraph_ui::layout::{Growth, Track, arrange, arrange_split, drag_split};

#[test]
fn only_the_highest_active_growth_priority_shares_the_surplus() {
    let tracks = [
        Track::fixed(5),
        Track::flex(12, Growth::new(0, 1)),
        Track::flex(10, Growth::new(2, 1)),
        Track::flex(12, Growth::new(2, 3)),
        Track::flex(7, Growth::new(9, 0)),
        Track::fixed(3),
    ];
    let slots = arrange(62.5, &tracks, None).expect("49 units of minima fit");
    assert_eq!(slots.map(|s| s.extent()), [5., 12., 13.375, 22.125, 7., 3.]);
}

#[test]
fn fractional_shares_tile_the_axis_including_the_trailing_fixed_slot() {
    let fill = Track::flex(0, Growth::new(0, 1));
    let tracks = [fill, fill, fill, Track::fixed(5)];
    for extent in [5., 5.25, 13., 679.5, 1639.75] {
        let slots = arrange(extent, &tracks, None).expect("room for the trailing slot");
        assert_eq!(slots[0].start, 0.);
        for pair in slots.windows(2) {
            assert_eq!(pair[0].end, pair[1].start);
            assert!(pair[0].start <= pair[0].end);
        }
        assert_eq!(slots[3].end, extent);
        assert_eq!(slots[3].extent(), 5.);
    }
}

#[test]
fn expanding_any_child_budgets_its_shared_header_once() {
    let editor = Track::foldable(10, 30, Growth::new(1, 1), Some(0));
    let scope = Track::flex(0, Growth::new(0, 1));
    let tracks = [Track::header(8), editor, editor, scope];
    // Twenty units for the strips, twenty for each upgrade, eight for the ruler.
    for (extent, preferred, sizes, open) in [
        (47.5, None, [0., 10., 10., 27.5], [false, false]),
        (48., None, [8., 30., 10., 0.], [true, false]),
        (48., Some(2), [8., 10., 30., 0.], [false, true]),
        (68., Some(2), [8., 30., 30., 0.], [true, true]),
    ] {
        let slots = arrange(extent, &tracks, preferred).expect("compact views always fit");
        assert_eq!(slots.map(|s| s.extent()), sizes);
        assert_eq!([slots[1].expanded, slots[2].expanded], open);
    }
    let manually_folded = [Track::header(8), Track::fixed(10), editor, scope];
    let slots = arrange(68., &manually_folded, None).expect("the second editor can expand");
    assert_eq!(slots.map(|s| s.extent()), [8., 10., 50., 0.]);
}

#[test]
fn infeasible_or_invalid_constraints_have_no_layout() {
    assert!(arrange(0., &[], None).is_some());
    assert!(arrange(1., &[], None).is_none());
    let fixed = [Track::fixed(8)];
    assert!(arrange(8., &fixed, None).is_some());
    for extent in [-1., 7.5, 8.5, f32::NAN, f32::INFINITY] {
        assert!(arrange(extent, &fixed, None).is_none());
    }
    assert!(arrange(8., &fixed, Some(1)).is_none());

    let growth = Growth::new(1, 1);
    let flexible = [Track::flex(0, growth), Track::fixed(1)];
    let limit = arrange(16_777_216., &flexible, None).expect("unit-addressable axis");
    assert_eq!(limit[1].extent(), 1.);
    let wide = arrange(f32::MAX, &flexible, None).expect("finite axis with a receiver");
    assert_eq!(wide[1].end, f32::MAX);
    assert_eq!(wide[1].start, wide[0].end);
    for malformed in [
        Track::foldable(8, 7, growth, None),
        Track::foldable(8, 16, growth, Some(2)),
        Track::foldable(8, 16, growth, Some(0)),
    ] {
        // Even when only the compact view fits, reject a bad declaration.
        assert!(arrange(8., &[Track::fixed(0), malformed], None).is_none());
    }
}

#[test]
fn dragging_a_pair_moves_only_the_shared_divider() {
    let tracks = [(20, 1.), (40, 2.), (8, 0.), (60, 4.), (40, 1.)];
    let extent = 272.;
    let original = arrange_split(extent, &tracks).expect("minima fit");
    let pair = [original[1].extent(), original[3].extent()];
    assert_eq!(pair, [64., 128.]);
    for (delta, actual) in [(-40., -24.), (80., 68.), (4.75, 4.75), (0., 0.)] {
        let weights = drag_split(pair, [40, 60], [2., 4.], delta).expect("valid drag");
        let mut split = tracks;
        split[1].1 = weights[0];
        split[3].1 = weights[1];
        let moved = arrange_split(extent, &split).expect("combined weight is preserved");
        assert_eq!(moved[0], original[0]);
        assert_eq!(moved[4], original[4]);
        assert_eq!(moved[2].start, original[2].start + actual);
        assert_eq!(moved[2].extent(), 8.);
        assert_eq!(moved[1].end, moved[2].start);
        assert_eq!(moved[2].end, moved[3].start);
    }
}

#[test]
fn dragging_an_initially_pinned_pane_keeps_other_panes_in_place() {
    let mut tracks = [(80, 1.), (0, 2.), (0, 2.)];
    let slots = arrange_split(200., &tracks).expect("the first pane pins at 80");
    assert_eq!(slots.map(|s| s.extent()), [80., 60., 60.]);
    let [first, second] = drag_split([80., 60.], [80, 0], [1., 2.], 15.).expect("drag");
    tracks[0].1 = first;
    tracks[1].1 = second;
    let moved = arrange_split(200., &tracks).expect("the third pane keeps its share");
    assert_eq!(moved.map(|s| s.extent()), [95., 45., 60.]);
}

#[test]
fn equal_weight_panes_match_across_distinct_minima_and_pin_in_stages() {
    let panes = [(90, 1.), (35, 1.), (0, 1.)];
    for (extent, expected) in [(300., [100., 100., 100.]), (135., [90., 35., 10.])] {
        let slots = arrange_split(extent, &panes).expect("all minima fit");
        assert_eq!(slots.map(|s| s.extent()), expected);
    }
}

#[test]
fn split_views_accept_continuous_weights_and_validate_the_budget() {
    let tracks = [(10, 0.), (12, 0.25), (4, 0.75), (5, 0.)];
    for (extent, first, second) in [(31., 12., 4.), (31.5, 12., 4.5), (159., 36., 108.)] {
        let slots = arrange_split(extent, &tracks).expect("minima fit");
        assert_eq!(slots.map(|s| s.extent()), [10., first, second, 5.]);
    }
    for extent in [30., -1., f32::NAN, f32::INFINITY] {
        assert!(arrange_split(extent, &tracks).is_none());
    }
    for bad in [-1., f32::NAN, f32::INFINITY] {
        assert!(arrange_split(10., &[(1, bad)]).is_none());
        assert!(drag_split([2.; 2], [1; 2], [bad, 1.], 1.).is_none());
    }
    assert!(arrange_split(1., &[(0, 0.)]).is_none());
    assert!(arrange_split(0., &[]).is_some());
    assert!(drag_split([-1., 2.], [1; 2], [1.; 2], 3.).is_none());
    assert!(drag_split([2.; 2], [1; 2], [1.; 2], f32::NAN).is_none());
    assert!(drag_split([f32::MAX, 0.], [0; 2], [f32::MIN_POSITIVE, 0.], -1.).is_none());
    assert_eq!(drag_split([2.; 2], [2; 2], [1.; 2], 8.), Some([1.; 2]));
    // A pane pinned at its minimum by an earlier drag can immediately grow.
    let touched = drag_split([4., 1.999_99], [2; 2], [1., 0.], -1.).expect("movable pair");
    assert_eq!(touched[0], 0.75);
    assert!((touched[1] - 0.75).abs() < 0.000_01);
}
