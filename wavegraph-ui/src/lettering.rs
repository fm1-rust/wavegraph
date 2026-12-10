//! Orbitron panel lettering as packed, two-bit coverage masks.
//!
//! Frames are row-major, with four pixels per byte, most significant first.
//! Each frame starts on a byte boundary. Coverage ranges from transparent (0)
//! to fully inked (3). The caller supplies ink, background and compositing.

use crate::{Point, Rect};

/// The Orbitron WaveGraph rack title as SVG path data in a 132 × 21 view box.
pub const RACK_WORDMARK: &str = include_str!("../assets/title/wavegraph.path");

/// A borrowed strip of `N` equal-sized, byte-aligned frames.
#[derive(Clone, Copy, Debug)]
pub struct Frames<'a, const N: usize> {
    width: u16,
    height: u16,
    stride: usize,
    bytes: &'a [u8],
}

/// One coverage image, such as a glyph or wordmark.
pub type Mask<'a> = Frames<'a, 1>;

/// A fixed-pitch font covering ASCII space through tilde, in code point order.
pub type AsciiFont<'a> = Frames<'a, 95>;

impl<'a, const N: usize> Frames<'a, N> {
    /// Borrow packed frames. Returns `None` for empty dimensions, zero
    /// frames, or a length other than `N * ceil(width * height / 4)`.
    #[must_use]
    pub const fn from_packed(width: u16, height: u16, bytes: &'a [u8]) -> Option<Self> {
        if width == 0 || height == 0 || N == 0 {
            return None;
        }
        let Some(pixels) = (width as usize).checked_mul(height as usize) else {
            return None;
        };
        let stride = pixels.div_ceil(4);
        match stride.checked_mul(N) {
            Some(length) if length == bytes.len() => Some(Self {
                width,
                height,
                stride,
                bytes,
            }),
            _ => None,
        }
    }

    /// Width of one frame, in native pixels.
    #[must_use]
    pub const fn width(self) -> usize {
        self.width as usize
    }

    /// Height of one frame, in native pixels.
    #[must_use]
    pub const fn height(self) -> usize {
        self.height as usize
    }

    /// Packed storage for the complete strip, including any frame padding.
    #[must_use]
    pub const fn packed(self) -> &'a [u8] {
        self.bytes
    }

    /// Borrow an equal-length buffer using the same dimensions and frame
    /// count. This lets a host place a compiled asset in its own flash section.
    #[must_use]
    pub const fn with_storage<'b>(self, bytes: &'b [u8]) -> Option<Frames<'b, N>> {
        Frames::from_packed(self.width, self.height, bytes)
    }

    /// Borrow an individual frame. Indices start at zero.
    #[must_use]
    pub fn frame(self, index: usize) -> Option<Mask<'a>> {
        (index < N).then(|| self.frame_at(index))
    }

    // All callers supply an index below N. Construction checked N * stride.
    #[allow(
        clippy::arithmetic_side_effects,
        reason = "Both byte offsets fit the validated strip."
    )]
    fn frame_at(self, index: usize) -> Mask<'a> {
        let start = index * self.stride;
        Mask {
            width: self.width,
            height: self.height,
            stride: self.stride,
            bytes: &self.bytes[start..start + self.stride],
        }
    }
}

impl<'a> AsciiFont<'a> {
    /// Map a byte to its frame index. Bytes outside printable ASCII select '?'.
    #[must_use]
    pub const fn glyph_index(byte: u8) -> usize {
        let printable = if byte >= b' ' && byte <= b'~' {
            byte
        } else {
            b'?'
        };
        printable.wrapping_sub(b' ') as usize
    }

    /// Borrow a glyph. Bytes outside printable ASCII select '?'.
    #[must_use]
    pub fn glyph(self, byte: u8) -> Mask<'a> {
        self.frame_at(Self::glyph_index(byte))
    }
}

impl Mask<'_> {
    /// Coverage at a native pixel, or zero outside the mask.
    #[must_use]
    pub fn coverage(self, x: usize, y: usize) -> u8 {
        if x >= self.width() || y >= self.height() {
            return 0;
        }
        self.sample(x, y)
    }

    #[allow(
        clippy::arithmetic_side_effects,
        reason = "In-bounds coordinates fit the validated frame."
    )]
    fn sample(self, x: usize, y: usize) -> u8 {
        let i = y * self.width() + x;
        (self.bytes[i / 4] >> (6 - 2 * (i % 4))) & 3
    }

    /// Emit one rectangle per horizontal run of equal, nonzero coverage.
    /// Coordinates and extents include integer nearest-neighbor scaling.
    /// A zero scale emits nothing.
    #[allow(
        clippy::arithmetic_side_effects,
        reason = "u16 frame dimensions and u8 scale bound scaled extents."
    )]
    pub fn draw_scaled(self, origin: Point, scale: u8, mut emit: impl FnMut(Rect, u8)) {
        if scale == 0 {
            return;
        }
        let scale = u32::from(scale);
        for y in 0..self.height {
            let Some(top) = origin.y.checked_add_unsigned(u32::from(y) * scale) else {
                break;
            };
            let mut x = 0;
            while x < self.width {
                let start = x;
                let coverage = self.sample(usize::from(x), usize::from(y));
                x += 1;
                while x < self.width && self.sample(usize::from(x), usize::from(y)) == coverage {
                    x += 1;
                }
                if coverage != 0 {
                    let Some(left) = origin.x.checked_add_unsigned(u32::from(start) * scale) else {
                        break;
                    };
                    emit(
                        Rect {
                            origin: Point::new(left, top),
                            width: u32::from(x - start) * scale,
                            height: scale,
                        },
                        coverage,
                    );
                }
            }
        }
    }
}

macro_rules! asset {
    ($width:literal, $height:literal, $file:literal) => {
        Frames::from_packed(
            $width,
            $height,
            include_bytes!(concat!("../assets/panel-type/", $file, ".raw")),
        )
        .expect("panel lettering dimensions must match the packed asset")
    };
}

/// The 6 × 10 panel legend font.
pub const LEGEND: AsciiFont<'static> = asset!(6, 10, "legend");
/// The 7 × 13 panel heading font.
pub const HEADING: AsciiFont<'static> = asset!(7, 13, "heading");
/// The 12 × 16 picker and parameter grid font.
pub const GRID: AsciiFont<'static> = asset!(12, 16, "grid");
/// The four 24 × 32 channel digits, in order from 1 to 4.
pub const BADGES: Frames<'static, 4> = asset!(24, 32, "badge");
/// The 78 × 20 TB-303 model mark.
pub const TB303: Mask<'static> = asset!(78, 20, "TB-303");
/// The 90 × 18 Bass Line wordmark.
pub const BASS_LINE: Mask<'static> = asset!(90, 18, "Bass-Line");
/// The 100 × 32 TR-808 model mark.
pub const TR808: Mask<'static> = asset!(100, 32, "TR-808");
/// The 112 × 32 TR-909 model mark.
pub const TR909: Mask<'static> = asset!(112, 32, "TR-909");
/// The 100 × 16 JP-8080 model mark.
pub const JP8080: Mask<'static> = asset!(100, 16, "JP-8080");

/// Copyright notice and SIL Open Font License for the bundled Orbitron lettering.
pub const FONT_LICENSE: &str = include_str!("../assets/panel-type/OFL.txt");
