//! The 303's silver faceplate, four direct encoders and post-voice scope.
#![allow(
    clippy::arithmetic_side_effects,
    reason = "Panel coordinates, fixed font sizes, byte colors and 128 scope samples fit the intermediate integer types"
)]

use crate::scope::Trace;
use core::convert::Infallible;
use wavegraph_ui::{
    Dial, Embedded, Paint, dial_pointer,
    embedded::{rgb565, tb303::*},
    embedded_graphics::{
        pixelcolor::{IntoStorage, Rgb565},
        prelude::*,
        primitives::{Line, PrimitiveStyle, Rectangle},
    },
    lettering::{AsciiFont, BASS_LINE, GRID, HEADING, LEGEND, Mask, TB303},
    palette::rack,
};

pub(crate) const PIXELS: usize = 480 * 320;
const SCREEN: Size = Size::new(480, 320);
// Keep the font notice with the standalone Wasm that users drop onto the Playground.
#[cfg(target_arch = "wasm32")]
#[used]
#[unsafe(link_section = "wavegraph.font-license")]
static FONT_NOTICE: [u8; wavegraph_ui::lettering::FONT_LICENSE.len()] =
    *wavegraph_ui::lettering::FONT_LICENSE
        .as_bytes()
        .first_chunk()
        .expect("the notice length is known");

/// Row-major RGB565 in WASM memory, shared directly with the VIBE host.
struct Frame<'a>(&'a mut [u16; PIXELS]);

impl OriginDimensions for Frame<'_> {
    fn size(&self) -> Size {
        SCREEN
    }
}

impl DrawTarget for Frame<'_> {
    type Color = Rgb565;
    type Error = Infallible;

    fn draw_iter<I>(&mut self, pixels: I) -> Result<(), Self::Error>
    where
        I: IntoIterator<Item = Pixel<Self::Color>>,
    {
        let (rows, _) = self.0.as_chunks_mut::<480>();
        for Pixel(point, color) in pixels {
            if let (Ok(x @ 0..480), Ok(y @ 0..320)) =
                (usize::try_from(point.x), usize::try_from(point.y))
            {
                rows[y][x] = color.into_storage();
            }
        }
        Ok(())
    }

    fn fill_solid(&mut self, area: &Rectangle, color: Rgb565) -> Result<(), Self::Error> {
        let clip = |range: core::ops::Range<i32>, limit: usize| {
            let bound = |point| usize::try_from(point).unwrap_or(0).min(limit);
            bound(range.start)..bound(range.end)
        };
        let columns = clip(area.columns(), 480);
        let (rows, _) = self.0.as_chunks_mut::<480>();
        let visible = clip(area.rows(), rows.len());
        for row in &mut rows[visible] {
            row[columns.clone()].fill(color.into_storage());
        }
        Ok(())
    }
}

impl Frame<'_> {
    fn rect(&mut self, x: i32, y: i32, width: u32, height: u32, color: Rgb565) {
        let area = Rectangle::new(Point::new(x, y), Size::new(width, height));
        let Ok(()) = self.fill_solid(&area, color);
    }

    fn mask(&mut self, at: Point, mask: Mask<'_>, scale: u8, colors: [Rgb565; 4]) {
        mask.draw_scaled(
            wavegraph_ui::Point::new(at.x, at.y),
            scale,
            |r, coverage| {
                self.rect(
                    r.origin.x,
                    r.origin.y,
                    r.width,
                    r.height,
                    colors[usize::from(coverage)],
                );
            },
        );
    }

    fn text(&mut self, at: Point, text: &str, font: AsciiFont<'_>, scale: u8, colors: [Rgb565; 4]) {
        let mut pen = at;
        let advance = i32::try_from(font.width()).expect("panel glyph width") * i32::from(scale);
        for byte in text.bytes() {
            self.mask(pen, font.glyph(byte), scale, colors);
            pen.x += advance;
        }
    }
}

// Four coverage levels in the FM-1 panel masks, interpolated in RGB565.
fn ink(paper: Rgb565, color: Rgb565) -> [Rgb565; 4] {
    let mix = |a: u8| {
        let channel = |bg, fg| ((3 - a) * bg + a * fg + 1) / 3;
        Rgb565::new(
            channel(paper.r(), color.r()),
            channel(paper.g(), color.g()),
            channel(paper.b(), color.b()),
        )
    };
    [paper, mix(1), mix(2), color]
}

// A note name and octave fit in four ASCII bytes, including the MIDI octave -1.
fn note_name(note: Option<u8>, buffer: &mut [u8; 4]) -> &str {
    let Some(note @ 0..=127) = note else {
        return "---";
    };
    let name = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ][usize::from(note % 12)];
    buffer[..name.len()].copy_from_slice(name.as_bytes());
    let len = if note < 12 {
        buffer[name.len()..name.len() + 2].copy_from_slice(b"-1");
        name.len() + 2
    } else {
        buffer[name.len()] = b'0' + note / 12 - 1;
        name.len() + 1
    };
    core::str::from_utf8(&buffer[..len]).expect("ASCII note")
}

fn knobs(frame: &mut Frame<'_>, values: [u8; 4]) {
    let legend = ink(METAL, GRAPHITE);
    let oxide = ink(METAL, OXIDE);
    // These centers match the host's four 115-pixel touch columns from x=10.
    // A single oxide outline groups the direct encoders on both instruments.
    let bank = Rectangle::new(Point::new(10, 7), Size::new(460, 106));
    let Ok(()) = bank
        .into_styled(PrimitiveStyle::with_stroke(OXIDE, 1))
        .draw(frame);
    for (((label, index), x), value) in [
        ("CUTOFF", "1"),
        ("RESO", "2"),
        ("ENV MOD", "3"),
        ("DECAY", "4"),
    ]
    .into_iter()
    .zip([67, 182, 297, 412])
    .zip(values)
    {
        frame.text(Point::new(x - 49, 14), index, HEADING, 1, oxide);
        let digits = [
            b'0' + value / 100,
            b'0' + value / 10 % 10,
            b'0' + value % 10,
        ];
        frame.text(
            Point::new(x + 26, 13),
            core::str::from_utf8(&digits).expect("ASCII digits"),
            HEADING,
            1,
            legend,
        );

        let dial = Dial {
            center: wavegraph_ui::Point::new(x, 54),
            scale: 3,
            pointer: dial_pointer(value, 127),
            colors: DIAL,
        };
        let Ok(()) = dial.paint(&mut Embedded::new(&mut *frame));
        let width = i32::try_from(GRID.width() * label.len()).expect("encoder label width");
        frame.text(Point::new(x - width / 2, 90), label, GRID, 1, legend);
    }
}

fn nameplate(frame: &mut Frame<'_>, note: Option<u8>) {
    let print = ink(METAL, GRAPHITE);
    frame.mask(Point::new(11, 122), TB303, 2, print);
    frame.mask(Point::new(176, 137), BASS_LINE, 1, print);

    frame.rect(293, 119, 177, 45, SHADOW);
    frame.rect(295, 121, 173, 41, GRAPHITE);
    frame.text(
        Point::new(302, 124),
        "WAVEGRAPH",
        GRID,
        1,
        ink(GRAPHITE, IVORY),
    );
    frame.text(
        Point::new(304, 145),
        "NOTE",
        LEGEND,
        1,
        ink(GRAPHITE, IVORY),
    );
    let mut buffer = [0; 4];
    let text = note_name(note, &mut buffer);
    let x = 454 - i32::try_from(text.len() * GRID.width()).expect("four-note characters");
    frame.text(Point::new(x, 137), text, GRID, 1, ink(GRAPHITE, LAMP));
    frame.rect(456, 126, 6, 4, if note.is_some() { LAMP } else { LAMP_OFF });
}

const SCOPE_TOP: i32 = 173;
const CENTER_Y: i32 = 226;

fn scope(frame: &mut Frame<'_>, trace: &Trace) {
    frame.rect(0, SCOPE_TOP, 480, 108, SCOPE_BACKGROUND);
    for x in (0..480).step_by(24) {
        frame.rect(x, SCOPE_TOP, 1, 108, SCOPE_GRID);
    }
    for y in [190, 208, 244, 262] {
        frame.rect(0, y, 480, 1, SCOPE_GRID);
    }
    frame.rect(0, CENTER_Y, 480, 1, SCOPE_CENTER);
    frame.rect(0, SCOPE_TOP, 480, 1, SHADOW);
    let step = i32::try_from(trace.len() - 1).expect("scope points");
    let point = |index: usize, sample: i8| {
        let x = i32::try_from(index).expect("scope index") * 479 / step;
        // The acquisition maps audio at ±0.25 to the edges of the graticule.
        let amplitude = i32::from(sample) * 51 / 127;
        Point::new(x, CENTER_Y - amplitude)
    };
    let style = PrimitiveStyle::with_stroke(SCOPE_TRACE, 1);
    let mut previous = point(0, trace[0]);
    for (i, sample) in trace.iter().copied().enumerate().skip(1) {
        let next = point(i, sample);
        let Ok(()) = Line::new(previous, next).into_styled(style).draw(frame);
        previous = next;
    }
}

fn controls(frame: &mut Frame<'_>) {
    let plate = rgb565(rack::PLATE);
    frame.rect(0, SCOPE_TOP, 480, 108, plate);
    frame.rect(0, SCOPE_TOP, 480, 1, rgb565(rack::EDGE));
    let title = ink(plate, rgb565(rack::TEXT));
    let text = ink(plate, rgb565(rack::MUTED));
    for (x, y, key, action) in [
        (13, 184, "PADS / KEYS / MIDI", "Play the bass voice"),
        (246, 184, "ENCODERS 1-4", "Adjust the four dials"),
        (13, 233, "OCTAVE - / +", "Transpose the keys"),
        (246, 233, "STOP", "Silence the voice and gate"),
    ] {
        frame.text(Point::new(x, y), key, HEADING, 1, title);
        frame.text(Point::new(x, y + 18), action, HEADING, 1, text);
    }
}

pub(crate) fn draw(
    pixels: &mut [u16; PIXELS],
    values: [u8; 4],
    note: Option<u8>,
    cv_enabled: bool,
    help: bool,
    trace: &Trace,
) {
    let mut frame = Frame(pixels);
    frame.0.fill(METAL.into_storage());
    knobs(&mut frame, values);
    nameplate(&mut frame, note);
    if help {
        controls(&mut frame);
    } else {
        scope(&mut frame, trace);
    }

    let back = rgb565(rack::BACK);
    frame.rect(0, 281, 480, 39, back);
    frame.rect(0, 281, 480, 1, rgb565(rack::EDGE));
    let (key, key_text) = if cv_enabled {
        (rgb565(rack::LEVEL), rgb565(rack::INK))
    } else {
        (rgb565(rack::EDGE), rgb565(rack::TEXT))
    };
    frame.rect(4, 287, 72, 27, key);
    frame.text(
        Point::new(9, 293),
        if cv_enabled { "F1 CV ON" } else { "F1 CV OFF" },
        HEADING,
        1,
        ink(key, key_text),
    );
    frame.text(
        Point::new(87, 293),
        "PITCH / GATE",
        HEADING,
        1,
        ink(back, rgb565(rack::TEXT)),
    );
    let (x, hint) = if help {
        (361, "RETURN / BACK")
    } else {
        (360, "HOME / CONTROLS")
    };
    frame.text(
        Point::new(x, 294),
        hint,
        HEADING,
        1,
        ink(back, rgb565(rack::MUTED)),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repaint_tracks_note_gate_and_scope_across_pages() {
        let mut pixels = [0; PIXELS];
        let lamp = 127 * 480 + 457;
        let cv_key = 289 * 480 + 6;
        let trace = [0; 128];
        draw(&mut pixels, [64; 4], Some(36), true, true, &trace);
        assert_eq!(pixels[lamp], LAMP.into_storage());
        assert_eq!(pixels[cv_key], rgb565(rack::LEVEL).into_storage());
        draw(&mut pixels, [64; 4], None, false, false, &trace);
        assert_eq!(pixels[lamp], LAMP_OFF.into_storage());
        assert_eq!(pixels[cv_key], rgb565(rack::EDGE).into_storage());
        assert_eq!(pixels[226 * 480 + 22], SCOPE_TRACE.into_storage());
    }
}
