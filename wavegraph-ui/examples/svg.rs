//! Write a double-size 303 dial as native SVG shapes.
use std::io::{self, Write};
use wavegraph_ui::{
    Dial, DialColors, NativePainter, Paint, Painter, Point, Rect, Surface, dial_pointer,
};

struct Svg<W> {
    writer: W,
    view_box: Rect,
}

impl<W: Write> Svg<W> {
    fn begin(mut writer: W, view_box: Rect) -> io::Result<Self> {
        let Rect {
            origin: Point { x, y },
            width,
            height,
        } = view_box;
        writeln!(
            writer,
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="{x} {y} {width} {height}">"#
        )?;
        Ok(Self { writer, view_box })
    }
}

impl<W: Write> Surface for Svg<W> {
    type Color = &'static str;
    type Error = io::Error;

    fn bounds(&self) -> Rect {
        self.view_box
    }

    fn clear(&mut self, color: Self::Color) -> io::Result<()> {
        self.fill_rect(self.view_box, color)
    }
}

impl<W: Write> NativePainter for Svg<W> {
    type Target = Self;

    fn target_mut(&mut self) -> &mut Self::Target {
        self
    }
}

impl<W: Write> Painter for Svg<W> {
    type Color = &'static str;
    type Error = io::Error;

    fn fill_rect(&mut self, bounds: Rect, color: Self::Color) -> io::Result<()> {
        let Rect {
            origin: Point { x, y },
            width,
            height,
        } = bounds;
        writeln!(
            self.writer,
            r#"<rect x="{x}" y="{y}" width="{width}" height="{height}" fill="{color}"/>"#
        )
    }

    fn fill_circle(&mut self, origin: Point, diameter: u16, color: Self::Color) -> io::Result<()> {
        let r = f64::from(diameter) / 2.0;
        let cx = f64::from(origin.x) + r;
        let cy = f64::from(origin.y) + r;
        writeln!(
            self.writer,
            r#"<circle cx="{cx}" cy="{cy}" r="{r}" fill="{color}"/>"#
        )
    }

    fn stroke_line(
        &mut self,
        from: Point,
        to: Point,
        width: u16,
        color: Self::Color,
    ) -> io::Result<()> {
        let x1 = f64::from(from.x) + 0.5;
        let y1 = f64::from(from.y) + 0.5;
        let x2 = f64::from(to.x) + 0.5;
        let y2 = f64::from(to.y) + 0.5;
        writeln!(
            self.writer,
            r#"<line x1="{x1}" y1="{y1}" x2="{x2}" y2="{y2}" stroke-width="{width}" stroke="{color}"/>"#
        )
    }
}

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
