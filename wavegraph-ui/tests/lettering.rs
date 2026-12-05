//! Golden FM-1 lettering and scaled backend output.
use wavegraph_ui::{
    Point,
    lettering::{AsciiFont, HEADING, Mask},
};

#[test]
fn heading_a_matches_the_fm1_pixels() {
    // A 7 × 13 glyph has 91 pixels; its trailing two bits are padding.
    let expected = [
        "0000000", "0000000", "1333310", "2222220", "2100120", "2100120", "2322320", "2333320",
        "2100120", "2100120", "2100120", "0000000", "0000000",
    ];
    let mask = HEADING.glyph(b'A');
    for (y, row) in expected.into_iter().enumerate() {
        for (x, digit) in row.bytes().enumerate() {
            assert_eq!(mask.coverage(x, y), digit.wrapping_sub(b'0'));
        }
    }
    assert_eq!(HEADING.glyph(0xff).packed(), HEADING.glyph(b'?').packed());
    assert_eq!(HEADING.glyph(0).packed(), HEADING.glyph(b'?').packed());
    assert_eq!(AsciiFont::glyph_index(b'~'), 94);
}

#[test]
fn scaled_runs_respect_row_boundaries_and_skip_transparent_pixels() {
    // Three pixels per row. The second row starts inside the first byte.
    let mask = Mask::from_packed(3, 2, &[0b01_01_00_11, 0b10_10_00_00]).expect("two packed rows");
    let mut runs = Vec::new();
    mask.draw_scaled(Point::new(-2, 4), 3, |rect, alpha| {
        runs.push((rect.origin.x, rect.origin.y, rect.width, rect.height, alpha));
    });
    assert_eq!(runs, [(-2, 4, 6, 3, 1), (-2, 7, 3, 3, 3), (1, 7, 6, 3, 2)]);
    mask.draw_scaled(Point::default(), 0, |_, _| unreachable!("zero scale"));
    assert_eq!(mask.coverage(3, 0), 0);
    assert!(Mask::from_packed(0, 1, &[]).is_none());
    assert!(Mask::from_packed(3, 2, &[0]).is_none());
    assert!(mask.frame(1).is_none());
}
