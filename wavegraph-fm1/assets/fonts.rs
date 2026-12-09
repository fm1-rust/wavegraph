//! Pack the panel's text assets for upper flash.

use fm1_graphics::embedded_graphics::{
    framebuffer::{Framebuffer, buffer_size},
    image::Image,
    mono_font::{MonoTextStyle, ascii},
    pixelcolor::{BinaryColor, Gray2, raw::BigEndian},
    prelude::*,
    text::{Baseline, Text},
};
use std::{fs, path::Path};

pub(super) fn write_atlases(out: &Path) {
    // Upstream ASCII atlases have 16 columns and six rows. Draw the complete
    // image into a one-bit framebuffer to obtain its public, packed MSB-first data.
    macro_rules! write_font {
        ($font:ident) => {{
            const W: usize = 16 * ascii::$font.character_size.width as usize;
            const H: usize = 6 * ascii::$font.character_size.height as usize;
            let mut atlas = Framebuffer::<
                BinaryColor,
                _,
                BigEndian,
                W,
                H,
                { buffer_size::<BinaryColor>(W, H) },
            >::new();
            assert_eq!(atlas.size(), ascii::$font.image.size());
            let Ok(()) = Image::new(&ascii::$font.image, Point::zero()).draw(&mut atlas);
            fs::write(out.join(concat!(stringify!($font), ".raw")), atlas.data())
                .expect("write font atlas");
        }};
    }

    write_font!(FONT_6X10);
    write_font!(FONT_7X13_BOLD);

    // These two fixed labels are the only users of the 9 × 15 face. Bake
    // their exact pixels into the existing two-bit sprite and mask formats.
    const WORDMARK: &str = "waveTable";
    const MARK_WIDTH: usize = (WORDMARK.len() * GLYPH_W).next_multiple_of(4);
    let mark = label::<MARK_WIDTH, { buffer_size::<Gray2>(MARK_WIDTH, GLYPH_H) }>(WORDMARK, 0, 0);
    fs::write(out.join("wavetable.2bpp"), mark).expect("write wavetable wordmark");

    write_version(out);
}

#[allow(
    clippy::arithmetic_side_effects,
    reason = "Each text chunk fits one line of at most 240 pixels."
)]
fn write_version(out: &Path) {
    const VERSION: &str = concat!("v", env!("CARGO_PKG_VERSION"));
    const WIDTH: usize = {
        let width = (VERSION.len() * GLYPH_W).next_multiple_of(4);
        if width < 240 { width } else { 240 }
    };
    const BYTES: usize = buffer_size::<Gray2>(WIDTH, GLYPH_H);
    // Two dimension bytes, followed by one opaque centered bitmap per line.
    let mut version = vec![
        u8::try_from(WIDTH).expect("version fits LCD width"),
        u8::try_from(GLYPH_H).expect("glyph fits LCD height"),
    ];
    for chunk in VERSION.as_bytes().chunks(WIDTH / GLYPH_W) {
        let x = i32::try_from((WIDTH - chunk.len() * GLYPH_W) / 2).expect("LCD coordinate");
        version.extend(label::<WIDTH, BYTES>(
            str::from_utf8(chunk).expect("Cargo versions are ASCII"),
            x,
            1,
        ));
    }
    fs::write(out.join("version.2bpp"), version).expect("write version label");
}

const GLYPH_W: usize = ascii::FONT_9X15_BOLD.character_size.width as usize;
const GLYPH_H: usize = ascii::FONT_9X15_BOLD.character_size.height as usize;

fn label<const WIDTH: usize, const BYTES: usize>(
    text: &str,
    x: i32,
    background: u8,
) -> [u8; BYTES] {
    let mut line = Framebuffer::<Gray2, _, BigEndian, WIDTH, GLYPH_H, BYTES>::new();
    let Ok(()) = line.clear(Gray2::new(background));
    let style = MonoTextStyle::new(&ascii::FONT_9X15_BOLD, Gray2::new(3));
    let Ok(_) = Text::with_baseline(text, Point::new(x, 0), style, Baseline::Top).draw(&mut line);
    *line.data()
}
