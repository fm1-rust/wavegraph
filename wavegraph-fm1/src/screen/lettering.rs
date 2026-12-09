//! Native-size two-bit coverage masks. Four pixels per byte, most significant first.
use crate::{assets::flash_asset, instrument::Part};
use fm1_graphics::Rgb565;
use fm1_graphics::embedded_graphics::pixelcolor::{RgbColor, raw::ToBytes};
use wavegraph_ui::lettering::{self as shared, AsciiFont, Frames};

pub(super) type Mask = shared::Mask<'static>;
pub(super) type Font = AsciiFont<'static>;

pub(super) fn panel_type(part: Part) -> bool {
    matches!(
        part,
        Part::Bass | Part::Tr808 | Part::Tr909 | Part::Supersaw
    )
}

// Copy only the backing bytes into the FM-1 upper-flash asset section.
macro_rules! xip {
    ($name:ident) => {
        shared::$name
            .with_storage(flash_asset!(u8, shared::$name.packed()))
            .expect("same packed asset")
    };
}

pub(super) const LEGEND: Font = xip!(LEGEND);
pub(super) const HEADING: Font = xip!(HEADING);
pub(super) const GRID: Font = xip!(GRID);
pub(super) const BADGE: Frames<'static, 4> = xip!(BADGES);
pub(super) const BASS: Mask = xip!(TB303);
pub(super) const BASS_LINE: Mask = xip!(BASS_LINE);
pub(super) const TR808: Mask = xip!(TR808);
pub(super) const TR909: Mask = xip!(TR909);
pub(super) const HOOVER: Mask = Mask::from_packed(
    16,
    32,
    flash_asset!(u8, include_bytes!("../../assets/panel-type/hoover.raw")),
)
.expect("Hoover icon dimensions");
pub(super) const JP: Mask = xip!(JP8080);

/// Twelve thresholded GRID pixels on a glyph scanline, starting at bit 15.
pub(super) fn picker_row(byte: u8, y: usize) -> u16 {
    // Read the same atlas as the anti-aliased text. Each group of four
    // pixels contributes its four high coverage bits to the picker mask.
    const fn ink(b: u8) -> u8 {
        ((b >> 4) & 8) | ((b >> 3) & 4) | ((b >> 2) & 2) | ((b >> 1) & 1)
    }
    const INK: [u8; 256] = {
        let mut table = [0; 256];
        let mut b = 0_u8;
        loop {
            table[b as usize] = ink(b);
            if b == u8::MAX {
                break;
            }
            b += 1;
        }
        table
    };
    let [a, b, c] = GRID.glyph(byte).packed().as_chunks::<3>().0[y];
    let nibble = |b: u8| u16::from(INK[usize::from(b)]);
    (nibble(a) << 12) | (nibble(b) << 8) | (nibble(c) << 4)
}

pub(super) fn blend(pixel: &mut [u8; 2], ink: Rgb565, coverage: u8) {
    match coverage {
        0 => (),
        3 => *pixel = ink.to_be_bytes(),
        a => {
            let [hi, lo] = *pixel;
            let mix = |bg, fg| ((3 - a) * bg + a * fg + 1) / 3;
            *pixel = Rgb565::new(
                mix(hi >> 3, ink.r()),
                mix((hi & 7) << 3 | lo >> 5, ink.g()),
                mix(lo & 31, ink.b()),
            )
            .to_be_bytes();
        }
    }
}
