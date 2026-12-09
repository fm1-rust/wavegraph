//! Transparent ASCII faceplate text, clipped to the current DMA strip.
use super::flash_asset;
use fm1_graphics::embedded_graphics::{
    geometry::Point, mono_font::ascii, primitives::Rectangle, text::Alignment,
};

pub(crate) struct Font {
    width: usize,
    height: usize,
    atlas: &'static [u8],
}

macro_rules! font {
    ($name:ident) => {
        pub(crate) const $name: Font = Font {
            width: ascii::$name.character_size.width as usize,
            height: ascii::$name.character_size.height as usize,
            atlas: flash_asset!(
                u8,
                include_bytes!(concat!(env!("OUT_DIR"), "/", stringify!($name), ".raw"))
            ),
        };
    };
}
font!(FONT_6X10);
font!(FONT_7X13_BOLD);

impl Font {
    // Both upstream atlases are MSB first with 16 glyphs per row and zero character spacing.
    #[allow(
        clippy::arithmetic_side_effects,
        clippy::cast_possible_wrap,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "Panel coordinates and label lengths fit i32. Only clipped rows and columns index a strip."
    )]
    pub(crate) fn draw(
        &self,
        text: &str,
        position: Point,
        align: Alignment,
        bounds: Rectangle,
        pixels: &mut [[u8; 2]],
        ink: [u8; 2],
    ) {
        let position = position - bounds.top_left;
        let stride = bounds.size.width as usize;
        let mut y = position.y;
        for line in text.split('\n') {
            let top = (-y).max(0);
            let bottom = (bounds.size.height as i32 - y).min(self.height as i32);
            if top < bottom {
                let mut x = position.x;
                if align != Alignment::Left {
                    let last = (line.chars().count() * self.width) as i32 - 1;
                    x -= if align == Alignment::Right {
                        last
                    } else {
                        last / 2
                    };
                }
                for ch in line.strip_suffix('\r').unwrap_or(line).chars() {
                    if x >= stride as i32 {
                        break;
                    }
                    let left = (-x).max(0);
                    let right = (stride as i32 - x).min(self.width as i32);
                    if left < right && ch != ' ' {
                        let byte = if (' '..='\u{7f}').contains(&ch) {
                            ch as u8
                        } else {
                            b'?'
                        };
                        let glyph = usize::from(byte - b' ');
                        let col = glyph % 16 * self.width;
                        let row = glyph / 16 * self.height;
                        for dy in top..bottom {
                            let scan = (row + dy as usize) * (2 * self.width);
                            let start = (y + dy) as usize * stride;
                            for dx in left..right {
                                let bit = col + dx as usize;
                                if self.atlas[scan + bit / 8] & (0x80 >> (bit % 8)) != 0 {
                                    pixels[start + (x + dx) as usize] = ink;
                                }
                            }
                        }
                    }
                    x += self.width as i32;
                }
            }
            y += self.height as i32;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm1_graphics::{
        Rgb565,
        embedded_graphics::{
            framebuffer::{Framebuffer, buffer_size},
            mono_font::MonoTextStyle,
            pixelcolor::{
                RgbColor,
                raw::{BigEndian, ToBytes},
            },
            prelude::*,
            text::{Baseline, Text, TextStyleBuilder},
        },
    };

    #[test]
    fn strips_match_embedded_graphics_for_both_ascii_faces() {
        const W: usize = 27;
        const H: usize = 17;
        let origin = Point::new(9, 5);
        for (face, font) in [
            (FONT_6X10, &ascii::FONT_6X10),
            (FONT_7X13_BOLD, &ascii::FONT_7X13_BOLD),
        ] {
            for ch in (' '..='\u{7f}').chain(['ü', '\t']) {
                let text = std::format!("{ch}x\r\n{ch}");
                for align in [Alignment::Left, Alignment::Center, Alignment::Right] {
                    let mut reference = Framebuffer::<
                        Rgb565,
                        _,
                        BigEndian,
                        W,
                        H,
                        { buffer_size::<Rgb565>(W, H) },
                    >::new();
                    let bounds = Rectangle::new(origin, reference.bounding_box().size);
                    let at = Point::new(11, -2);
                    let style = TextStyleBuilder::new()
                        .alignment(align)
                        .baseline(Baseline::Top)
                        .build();
                    let Ok(_) = Text::with_text_style(
                        &text,
                        at,
                        MonoTextStyle::new(font, Rgb565::WHITE),
                        style,
                    )
                    .draw(&mut reference);
                    let mut strip = [[0; 2]; W * H];
                    face.draw(
                        &text,
                        origin + at,
                        align,
                        bounds,
                        &mut strip,
                        Rgb565::WHITE.to_be_bytes(),
                    );
                    assert_eq!(strip.as_flattened(), reference.data(), "{ch:?} {align:?}");
                }
            }
        }
    }
}
