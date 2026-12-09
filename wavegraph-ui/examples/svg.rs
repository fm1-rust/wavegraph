//! Write a double-size 303 dial as native SVG shapes.
use std::io::{self, Write};
use wavegraph_ui::{Dial, NativePainter, Paint, Point, Rect, Surface, dial_pointer, palette};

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
        colors: palette::TB303_DIAL,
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
        svg.target_mut().clear(0x000000)?;
        writeln!(svg.target_mut().writer, "</g></svg>")?;
        assert_eq!(
            svg.writer,
            concat!(
                "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"-4 7 9 3\">\n",
                "<g>\n",
                "<rect x=\"-4\" y=\"7\" width=\"9\" height=\"3\" fill=\"#000000\"/>\n",
                "</g></svg>\n",
            )
            .as_bytes()
        );
        Ok(())
    }
}
