use std::io::{self, Write};
use wavegraph_ui::{NativePainter, Painter, PathElement, PathPainter, Point, Rect, Surface};

pub(super) struct Svg<W> {
    pub(super) writer: W,
    view_box: Rect,
}

impl<W: Write> Svg<W> {
    pub(super) fn begin(mut writer: W, view_box: Rect) -> io::Result<Self> {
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

    fn path_data(&mut self, path: &[PathElement]) -> io::Result<()> {
        for element in path {
            match element {
                PathElement::MoveTo((x, y)) => write!(self.writer, "M{x} {y}")?,
                PathElement::LineTo((x, y)) => write!(self.writer, "L{x} {y}")?,
                PathElement::QuadTo((cx, cy), (x, y)) => write!(self.writer, "Q{cx} {cy} {x} {y}")?,
                PathElement::CubicTo((ax, ay), (bx, by), (x, y)) => {
                    write!(self.writer, "C{ax} {ay} {bx} {by} {x} {y}")?;
                }
                PathElement::Close => self.writer.write_all(b"Z")?,
            }
        }
        writeln!(self.writer, r#""/>"#)
    }
}

impl<W: Write> PathPainter for Svg<W> {
    fn fill_path(&mut self, path: &[PathElement], color: Self::Color) -> io::Result<()> {
        write!(self.writer, r##"<path fill="#{color:06x}" d=""##)?;
        self.path_data(path)
    }

    fn stroke_path(
        &mut self,
        path: &[PathElement],
        width: f32,
        color: Self::Color,
    ) -> io::Result<()> {
        if width.is_finite() && width > 0. {
            write!(
                self.writer,
                r##"<path fill="none" stroke="#{color:06x}" stroke-width="{width}" stroke-linecap="round" stroke-linejoin="round" d=""##
            )?;
            self.path_data(path)?;
        }
        Ok(())
    }
}

impl<W: Write> Surface for Svg<W> {
    type Color = u32;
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
    type Color = u32;
    type Error = io::Error;

    fn fill_rect(&mut self, bounds: Rect, color: Self::Color) -> io::Result<()> {
        let Rect {
            origin: Point { x, y },
            width,
            height,
        } = bounds;
        writeln!(
            self.writer,
            r##"<rect x="{x}" y="{y}" width="{width}" height="{height}" fill="#{color:06x}"/>"##
        )
    }

    fn fill_circle(&mut self, origin: Point, diameter: u16, color: Self::Color) -> io::Result<()> {
        let r = f64::from(diameter) / 2.0;
        let cx = f64::from(origin.x) + r;
        let cy = f64::from(origin.y) + r;
        writeln!(
            self.writer,
            r##"<circle cx="{cx}" cy="{cy}" r="{r}" fill="#{color:06x}"/>"##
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
            r##"<line x1="{x1}" y1="{y1}" x2="{x2}" y2="{y2}" stroke-width="{width}" stroke="#{color:06x}"/>"##
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use PathElement::{Close, CubicTo, LineTo, MoveTo, QuadTo};

    #[test]
    fn paths_keep_subpaths_curves_and_stroke_width() -> io::Result<()> {
        let mut svg = Svg::begin(
            Vec::new(),
            Rect {
                origin: Point::new(0, 0),
                width: 32,
                height: 16,
            },
        )?;
        svg.fill_path(
            &[
                MoveTo((0., 0.)),
                LineTo((10., 0.)),
                LineTo((5., 10.)),
                Close,
                MoveTo((4., 2.)),
                LineTo((5., 6.)),
                LineTo((6., 2.)),
                Close,
            ],
            0xFF0000,
        )?;
        let curve = [
            MoveTo((0.5, 1.)),
            QuadTo((2., 3.), (4., 5.)),
            CubicTo((6., 7.), (8., 9.), (10., 11.)),
        ];
        svg.stroke_path(&curve, 1.5, 0x0000FF)?;
        svg.stroke_path(&curve, 0., 0x00FF00)?;
        assert_eq!(svg.writer, concat!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 32 16\">\n",
            "<path fill=\"#ff0000\" d=\"M0 0L10 0L5 10ZM4 2L5 6L6 2Z\"/>\n",
            "<path fill=\"none\" stroke=\"#0000ff\" stroke-width=\"1.5\" ",
            "stroke-linecap=\"round\" stroke-linejoin=\"round\" d=\"M0.5 1Q2 3 4 5C6 7 8 9 10 11\"/>\n",
        ).as_bytes());
        Ok(())
    }
}
