//! Write a double-size 303 dial as native SVG shapes.
use std::io::{self, Write};
use wavegraph_ui::{Dial, DialColors, NativePainter, Paint, Point, Rect, Surface, dial_pointer};

#[path = "support/svg.rs"]
mod backend;
use backend::Svg;

fn main() -> io::Result<()> {
    let mut svg = Svg::begin(
        io::stdout().lock(),
        Rect {
            origin: Point::new(0, 0),
            width: 64,
            height: 64,
        },
    )?;
    let dial = Dial {
        center: svg.target_mut().bounds().center(),
        scale: 2,
        pointer: dial_pointer(96, 127),
        colors: DialColors {
            shadow: "#595953",
            skirt: "#333531",
            bevel: "#aaa99c",
            cap: "#454641",
            tick: "#595953",
            pointer: "#eeeddb",
        },
    };
    dial.paint(&mut svg)?;
    writeln!(svg.target_mut().writer, "</svg>")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clear_covers_the_view_box_in_drawing_order() -> io::Result<()> {
        let bounds = Rect {
            origin: Point::new(-4, 7),
            width: 9,
            height: 3,
        };
        let mut svg = Svg::begin(Vec::new(), bounds)?;
        assert_eq!(svg.target_mut().bounds(), bounds);
        writeln!(svg.target_mut().writer, "<g>")?;
        svg.target_mut().clear("black")?;
        writeln!(svg.target_mut().writer, "</g></svg>")?;
        assert_eq!(
            svg.writer,
            concat!(
                "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"-4 7 9 3\">\n",
                "<g>\n",
                "<rect x=\"-4\" y=\"7\" width=\"9\" height=\"3\" fill=\"black\"/>\n",
                "</g></svg>\n",
            )
            .as_bytes()
        );
        Ok(())
    }
}
