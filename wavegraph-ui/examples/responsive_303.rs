//! Render the same 303 snapshot in a host-supplied rectangle.
//! Run with a logical width and height, e.g. `-- 390 844` or `-- 844 390`.

#[path = "support/svg.rs"]
mod backend;

use backend::Svg;
use core::error::Error;
use std::io::{self, Write};
use wavegraph_ui::{
    Dial, DialColors, Paint, Painter, PathElement, PathPainter, Point, Rect, Surface, dial_pointer,
    layout::{PanelTransform, Presentation, select_presentation},
};

// One snapshot in parameter priority order. MIDI CC identifies a control across layouts.
const KNOBS: [(u8, &str, u8); 6] = [
    (74, "Cutoff", 54),
    (71, "Resonance", 64),
    (12, "Env mod", 42),
    (75, "Decay", 36),
    (16, "Accent", 72),
    (104, "Tuning", 64),
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Role {
    Folded,
    Performance,
    Editor,
}

const ROLES: [Presentation<Role>; 3] = [
    Presentation::new(Role::Editor, 480, 120),
    Presentation::new(Role::Performance, 160, 200),
    Presentation::new(Role::Folded, 240, 44),
];

impl Role {
    // The folded strip has a nameplate in column zero. Taller roles have a
    // header above the bank. Each dial, legend and input target share a cell.
    fn controls(self, bounds: Rect) -> impl Iterator<Item = ((u8, &'static str, u8), Rect)> {
        let (columns, rows, first, count): (u32, u32, u32, usize) = match self {
            Self::Folded => (3, 1, 1, 2),
            Self::Performance => (2, 2, 0, 4),
            Self::Editor => (6, 1, 0, 6),
        };
        let bank = if self == Self::Folded {
            bounds
        } else {
            Rect {
                origin: Point::new(bounds.origin.x, bounds.origin.y.saturating_add(36)),
                height: bounds.height.saturating_sub(36),
                ..bounds
            }
        };
        (first..)
            .zip(KNOBS[..count].iter().copied())
            .filter_map(move |(i, knob)| {
                let row = bank.row(i.checked_div(columns)?, rows)?;
                Some((knob, row.column(i.checked_rem(columns)?, columns)?))
            })
    }
}

fn dial_transform(cell: Rect) -> Option<PanelTransform> {
    // Keep 18 logical units for the label and two on either side for the
    // outer tick marks. Fit the 28-unit dial face uniformly inside the rest.
    let width = f64::from(cell.width);
    let height = f64::from(cell.height) - 18.;
    PanelTransform::new(
        (width - 4.).min(height) / 28.,
        f64::from(cell.origin.x) + width * 0.5,
        f64::from(cell.origin.y) + height * 0.5,
    )
}

fn paint(writer: impl Write, bounds: Rect, role: Role) -> io::Result<()> {
    let mut svg = Svg::begin(writer, bounds)?;
    svg.clear("#c8cbce")?;
    let Point { x, y } = bounds.origin;
    writeln!(
        svg.writer,
        r#"<title>WaveGraph TB-303</title>
<style>text {{ font-family: system-ui, sans-serif; fill: #232628 }} g[id]:hover text {{ fill: #ae2820 }}</style>
<g transform="translate({x} {y})"><text x="27" y="24" font-size="14" font-weight="bold">TB-303</text>"#
    )?;
    // The waveform mark stays a single stroked path at every display scale.
    use PathElement::{LineTo, MoveTo};
    svg.stroke_path(
        &[
            MoveTo((6., 22.)),
            LineTo((14., 14.)),
            LineTo((14., 22.)),
            LineTo((22., 14.)),
        ],
        2.,
        "#bc3126",
    )?;
    writeln!(svg.writer, "</g>")?;

    for ((cc, name, value), cell) in role.controls(bounds) {
        writeln!(
            svg.writer,
            r#"<g id="cc-{cc}" pointer-events="all"><title>{name} {value}</title>"#
        )?;
        svg.fill_rect(cell, "none")?;
        let transform = dial_transform(cell).ok_or(io::ErrorKind::InvalidInput)?;
        let (x, y) = transform.offset();
        let scale = transform.scale();
        writeln!(
            svg.writer,
            r#"<g transform="translate({x} {y}) scale({scale})">"#
        )?;
        let dial = Dial {
            center: Point::new(0, 0),
            scale: 1,
            pointer: dial_pointer(value, 127),
            colors: DialColors {
                shadow: "#737a7c",
                skirt: "#262829",
                bevel: "#747b7d",
                cap: "#44494b",
                tick: "#313536",
                pointer: "#f4f0e6",
            },
        };
        dial.paint(&mut svg)?;
        let (_, bottom) = transform.to_surface(0., 14.);
        let y = bottom + 12.;
        writeln!(
            svg.writer,
            r#"</g><text x="{x}" y="{y}" text-anchor="middle" font-size="11">{name}</text></g>"#
        )?;
    }
    writeln!(svg.writer, "</svg>")
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let usage = "usage: responsive_303 WIDTH HEIGHT";
    let width: u16 = args.next().ok_or(usage)?.parse()?;
    let height: u16 = args.next().ok_or(usage)?.parse()?;
    if args.next().is_some() {
        return Err(usage.into());
    }
    let bounds = Rect {
        origin: Point::new(0, 0),
        width: width.into(),
        height: height.into(),
    };
    let role = select_presentation(bounds, &ROLES).ok_or("no 303 presentation fits")?;
    paint(io::stdout().lock(), bounds, role)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotation_and_folding_keep_visible_parameters_addressable() -> Result<(), Box<dyn Error>> {
        for (width, height, role, count) in [
            (844, 44, Role::Folded, 2),
            (390, 844, Role::Performance, 4),
            (844, 390, Role::Editor, 6),
        ] {
            let bounds = Rect {
                origin: Point::new(0, 0),
                width,
                height,
            };
            assert_eq!(select_presentation(bounds, &ROLES), Some(role));
            assert_eq!(role.controls(bounds).count(), count);
            for (knob, cell) in role.controls(bounds) {
                let transform = dial_transform(cell).ok_or("dial does not fit")?;
                let (left, top) = transform.to_surface(-14., -14.);
                let (right, bottom) = transform.to_surface(14., 14.);
                assert!(left >= f64::from(cell.origin.x) + 2. && top >= f64::from(cell.origin.y));
                assert!(right + 2. <= f64::from(cell.origin.x) + f64::from(cell.width));
                assert!(bottom + 18. <= f64::from(cell.origin.y) + f64::from(cell.height));
                if role == Role::Folded {
                    assert!(transform.scale() > 0. && transform.scale() < 1.);
                }
                let mut hits = role
                    .controls(bounds)
                    .filter(|(_, area)| area.contains(cell.center()));
                assert_eq!(hits.next(), Some((knob, cell)));
                assert_eq!(hits.next(), None);
            }
            let mut bytes = Vec::new();
            paint(&mut bytes, bounds, role)?;
            let svg = core::str::from_utf8(&bytes)?;
            assert!(svg.contains(r#"id="cc-74""#));
            assert_eq!(svg.matches(r#"<g id="cc-"#).count(), count);
        }
        Ok(())
    }
}
