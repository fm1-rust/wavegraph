//! Contracts shared by renderers and input handlers.
use wavegraph_ui::{
    Point, Rect,
    layout::{PanelTransform, Presentation, select_presentation},
};

const fn region(width: u32, height: u32) -> Rect {
    Rect {
        origin: Point::new(-5, 7),
        width,
        height,
    }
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
