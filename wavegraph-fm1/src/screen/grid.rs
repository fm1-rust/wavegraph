//! Dirty-cell bookkeeping adapted from fm1-graphics 0.2.0-rc.0 (MIT OR Apache-2.0).
use super::style::RowColors;
use core::ops::Range;
use fm1_graphics::embedded_graphics::pixelcolor::raw::ToBytes;
use fm1_graphics::{Rgb565, palette};
use fm1_rticx::bsp::display::{Display, Error, SIZE};
use fm1_rticx::time::Clock;

const COLS: usize = TextGrid::COLUMNS;
const ROWS: usize = TextGrid::ROWS;
const CELL_W: u16 = 12;
const CELL_H: u16 = 16;

// A row keeps its ink aligned without padding every character to four bytes.
#[derive(Clone, Copy, Debug)]
struct Row {
    chars: [u8; COLS],
    ink: [Rgb565; COLS],
}
const BLANK: Row = Row {
    chars: [b' '; COLS],
    ink: [palette::MUTED; COLS],
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Highlight {
    row: usize,
    mask: u32,
    colors: RowColors,
}

/// Fixed dashboard cells with native-size panel lettering.
#[derive(Debug)]
pub struct TextGrid {
    cells: [Row; ROWS],
    dirty: [u32; ROWS],
    background: Rgb565,
    highlight: Option<Highlight>,
}

impl TextGrid {
    /// Number of character columns on the display.
    pub const COLUMNS: usize = (SIZE / CELL_W) as usize;
    /// Number of character rows on the display.
    pub const ROWS: usize = (SIZE / CELL_H) as usize;

    /// Start with a blank, clean grid over an existing background of this color.
    #[must_use]
    pub const fn with_background(background: Rgb565) -> Self {
        Self {
            cells: [BLANK; ROWS],
            dirty: [0; ROWS],
            background,
            highlight: None,
        }
    }

    /// Restore the SEQ title and transport cells covered by the corner digit.
    pub(super) fn uncover_channel_badge(&mut self) {
        let badge = super::lettering::BADGE;
        let columns = badge.width().div_ceil(usize::from(CELL_W));
        for row in &mut self.dirty[..badge.height().div_ceil(usize::from(CELL_H))] {
            *row |= (1 << columns) - 1;
        }
    }

    /// Update a row of ASCII text, clipping at the right edge. Coordinates
    /// outside the grid are ignored.
    pub fn text(&mut self, x: usize, y: usize, text: impl AsRef<[u8]>, ink: Rgb565) {
        self.write_text(x, y, text.as_ref(), ink);
    }

    // Keep one dirty-cell loop in flash across all literal lengths and SEQ fields.
    #[inline(never)]
    fn write_text(&mut self, x: usize, y: usize, text: &[u8], ink: Rgb565) {
        let Some(row) = self.cells.get_mut(y) else {
            return;
        };
        for (column, &ch) in (x..COLS).zip(text) {
            let ch = ch.to_ascii_uppercase();
            if row.chars[column] != ch || row.ink[column] != ink {
                row.chars[column] = ch;
                row.ink[column] = ink;
                self.dirty[y] |= 1 << column;
            }
        }
    }

    /// Move the selected field, repainting both the old and new span of cells.
    pub(super) fn highlight(&mut self, row: usize, columns: Range<usize>, colors: RowColors) {
        debug_assert!(row < ROWS && columns.start <= columns.end && columns.end <= COLS);
        let mask = (1_u32 << columns.end) - (1_u32 << columns.start);
        let next = Highlight { row, mask, colors };
        if self.highlight != Some(next) {
            if let Some(old) = self.highlight.replace(next) {
                self.dirty[old.row] |= old.mask;
            }
            self.dirty[row] |= mask;
        }
    }

    /// Write a right-aligned unsigned decimal field, padding with spaces.
    /// Width is capped at the number of columns. Overflow fills the field with stars.
    pub fn number(&mut self, x: usize, y: usize, width: usize, value: u32, ink: Rgb565) {
        self.decimal(x, y, width, value, None, ink);
    }

    /// Write a right-aligned decimal field with an explicit `+` or `-` sign.
    /// Padding and overflow follow [`Self::number`].
    pub fn signed_number(&mut self, x: usize, y: usize, width: usize, value: i32, ink: Rgb565) {
        self.decimal(
            x,
            y,
            width,
            value.unsigned_abs(),
            Some(if value < 0 { b'-' } else { b'+' }),
            ink,
        );
    }

    #[allow(
        clippy::arithmetic_side_effects,
        reason = "Each ASCII digit is in b'0'..=b'9'."
    )]
    #[inline(never)] // Share the digit writer across signed and unsigned panel fields.
    fn decimal(
        &mut self,
        x: usize,
        y: usize,
        width: usize,
        mut n: u32,
        sign: Option<u8>,
        ink: Rgb565,
    ) {
        let mut buf = [b' '; COLS];
        let field = &mut buf[..width.min(COLS)];
        let mut slots = field.iter_mut().rev();
        loop {
            let Some(slot) = slots.next() else {
                field.fill(b'*');
                break;
            };
            *slot = b'0' + (n % 10) as u8;
            n /= 10;
            if n == 0 {
                if let Some(sign) = sign {
                    if let Some(slot) = slots.next() {
                        *slot = sign;
                    } else {
                        field.fill(b'*');
                    }
                }
                break;
            }
        }
        self.text(x, y, field, ink);
    }

    // An error or cancellation leaves the dirty cells pending.
    pub(super) async fn paint_async(
        &mut self,
        lcd: &mut Display,
        delay: &mut Clock,
        viewport: super::Viewport,
    ) -> Result<(), Error> {
        if self.dirty == [0; ROWS] {
            return Ok(());
        }
        let mut lcd = super::PanelDisplay::new(lcd, delay, viewport)?;
        self.paint_panel(&mut lcd).await
    }

    pub(super) async fn paint_panel(
        &mut self,
        lcd: &mut super::PanelDisplay<'_>,
    ) -> Result<(), Error> {
        for (x, y, ch, colors) in self.dirty_cells() {
            let mask = super::lettering::GRID.glyph(ch);
            // Every pixel in a cell uses the same ink and background. Blend
            // the four coverage levels once, then expand four pixels per byte.
            let palette = [0, 1, 2, 3].map(|coverage| {
                let mut pixel = colors.fill.to_be_bytes();
                super::lettering::blend(&mut pixel, colors.ink, coverage);
                pixel
            });
            let mut pixels = [[0; 2]; (CELL_W * CELL_H) as usize];
            for (out, &packed) in pixels.as_chunks_mut::<4>().0.iter_mut().zip(mask.packed()) {
                *out = [6, 4, 2, 0].map(|shift| palette[usize::from((packed >> shift) & 3)]);
            }
            lcd.write_rect(x, y, CELL_W, CELL_H, &mut pixels).await?;
        }
        lcd.flush().await?;
        self.dirty.fill(0);
        Ok(())
    }

    #[allow(
        clippy::cast_possible_truncation,
        clippy::arithmetic_side_effects,
        reason = "The 20 by 15 grid fits the 240-pixel panel on both axes."
    )]
    fn dirty_cells(&self) -> impl Iterator<Item = (u16, u16, u8, RowColors)> {
        self.dirty.iter().enumerate().flat_map(move |(row, &mask)| {
            let mut pending = mask;
            core::iter::from_fn(move || {
                if pending == 0 {
                    return None;
                }
                let col = pending.trailing_zeros() as usize;
                pending &= !(1 << col);
                let cells = &self.cells[row];
                let colors = self
                    .highlight
                    .filter(|h| h.row == row && h.mask & (1 << col) != 0)
                    .map_or(RowColors::new(self.background, cells.ink[col]), |h| {
                        h.colors
                    });
                Some((
                    col as u16 * CELL_W,
                    row as u16 * CELL_H,
                    cells.chars[col],
                    colors,
                ))
            })
        })
    }
}
