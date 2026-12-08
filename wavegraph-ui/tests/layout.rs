//! Contracts shared by renderers and input handlers.
use wavegraph_ui::{
    Point, Rect,
    layout::{
        Layout, PanelTransform, Presentation, Responsive, Scaled, SizeRequest, select_presentation,
    },
};

const fn region(width: u32, height: u32) -> Rect {
    Rect {
        origin: Point::new(-5, 7),
        width,
        height,
    }
}

#[test]
fn a_keep_open_request_is_optional_and_uses_the_complete_editors_floor() {
    let knobs = SizeRequest::new(30, 40);
    let keys = SizeRequest::new(60, 75);
    assert_eq!(knobs.with_minimum(100).keep_open_minimum(), None);
    let editor = knobs.keep_open_at(45).max(keys);
    assert_eq!((editor.minimum, editor.preferred), (60, 75));
    assert_eq!(editor.keep_open_minimum(), Some(60));
    let larger = keys.keep_open_at(90);
    assert_eq!(editor.max(larger).keep_open_minimum(), Some(90));
    assert_eq!(larger.max(editor).keep_open_minimum(), Some(90));
    assert_eq!(editor.keep_open_at(0).keep_open_minimum(), None);
}

#[test]
fn presentation_depends_on_both_local_extents_and_host_preference() {
    let roles = [
        Presentation::new("editor", 600, 160),
        Presentation::new("perform", 180, 240),
        Presentation::new("strip", 160, 44),
    ];
    assert_eq!(
        select_presentation(region(640, 360), &roles),
        Some("editor")
    );
    assert_eq!(
        select_presentation(region(360, 640), &roles),
        Some("perform")
    );
    assert_eq!(select_presentation(region(640, 159), &roles), Some("strip"));
    assert_eq!(
        select_presentation(region(640, 360), &roles[2..]),
        Some("strip")
    );
    assert_eq!(select_presentation(region(159, 640), &roles), None);
    assert_eq!(
        select_presentation(region(0, 100), &[Presentation::new((), 0, 0)]),
        None
    );
}

#[test]
fn cells_tile_odd_extents_at_their_assigned_origin() {
    let bounds = region(8, 3);
    assert_eq!(bounds.column(0, 3), Some(region(3, 3)));
    let middle = bounds.column(1, 3).expect("second column");
    let last = bounds.column(2, 3).expect("third column");
    assert!(middle.contains(Point::new(-2, 7)));
    assert!(!middle.contains(Point::new(1, 7)));
    assert!(last.contains(Point::new(1, 7)));
    assert!(!last.contains(Point::new(3, 7)));
    assert!(last.row(1, 2).expect("last row").contains(Point::new(2, 9)));
    assert_eq!(bounds.column(0, 0), None);
    assert_eq!(bounds.row(2, 2), None);
    assert_eq!(bounds.row(3, 4).map(|row| row.height), Some(0));
}

#[test]
fn boundaries_work_over_the_full_coordinate_range() {
    let large = Rect {
        origin: Point::new(i32::MIN, 0),
        width: u32::MAX,
        height: 1,
    };
    assert!(!large.contains(Point::new(i32::MAX, 0)));
    assert!(large.contains(Point::new(i32::MAX - 1, 0)));
    assert_eq!(
        large.column(u32::MAX - 1, u32::MAX).map(|r| r.origin.x),
        Some(i32::MAX - 1)
    );
    let edge = Rect {
        origin: Point::new(i32::MAX, 0),
        ..large
    };
    assert_eq!(edge.column(1, 2), None);
}

#[test]
fn drawing_and_input_share_a_fractional_transform() {
    let transform = PanelTransform::new(1.5, -10.0, 27.0).expect("valid scale");
    let point = transform.to_surface(12.0, 3.0);
    assert_eq!(point, (8.0, 31.5));
    assert_eq!(transform.to_panel(point.0, point.1), (12.0, 3.0));
    for scale in [0.0, -1.0, f64::INFINITY, f64::NAN] {
        assert!(PanelTransform::new(scale, 0.0, 0.0).is_none());
    }
}

#[test]
fn components_choose_their_own_coordinates_in_the_same_frame() {
    let offered = (100.5, 48.);
    let faceplate = Scaled {
        width: 32.,
        height: 24.,
    };
    let art = faceplate.allocate(offered).expect("faceplate fits");
    assert_eq!(art.size, (32., 24.));
    assert_eq!(art.transform.scale(), 2.);
    let center = art.transform.to_surface(16., 12.);
    assert_eq!(center, (50.25, 24.));
    assert_eq!(art.transform.to_panel(center.0, center.1), (16., 12.));

    let mixer = Responsive.allocate(offered).expect("mixer fits");
    assert_eq!(mixer.size, offered);
    assert_eq!(mixer.transform.scale(), 1.);
    assert_eq!(mixer.transform.offset(), (0., 0.));
    for invalid in [(0., 10.), (10., f64::NAN)] {
        assert!(faceplate.allocate(invalid).is_none());
        assert!(Responsive.allocate(invalid).is_none());
    }
}

#[test]
fn centered_fit_uses_one_scale_and_centers_the_unused_axis() {
    for (surface, scale, offset) in [
        ((7., 3.), 1.5, (0.5, 0.)),
        ((2., 4.), 0.5, (0., 1.5)),
        ((4., 2.), 1., (0., 0.)),
    ] {
        let fit = PanelTransform::fit_centered((4., 2.), surface).expect("finite dimensions");
        assert_eq!(fit.scale(), scale);
        assert_eq!(fit.offset(), offset);
        assert_eq!(fit.to_panel(surface.0 * 0.5, surface.1 * 0.5), (2., 1.));
    }
}

#[test]
fn centered_fit_requires_positive_finite_dimensions_and_scale() {
    for value in [0., -1., f64::INFINITY, f64::NAN] {
        for (panel, surface) in [
            ((value, 1.), (1., 1.)),
            ((1., value), (1., 1.)),
            ((1., 1.), (value, 1.)),
            ((1., 1.), (1., value)),
        ] {
            assert!(PanelTransform::fit_centered(panel, surface).is_none());
        }
    }
    let large = (f64::MAX, f64::MAX);
    let small = (f64::MIN_POSITIVE, f64::MIN_POSITIVE);
    assert!(PanelTransform::fit_centered(large, small).is_none());
    assert!(PanelTransform::fit_centered(small, large).is_none());
}
