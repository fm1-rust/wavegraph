//! A native, CPU-painted loading window. Its pixels are embedded in the executable.
use super::{Arc, LogicalSize, Result, Window};
use core::num::NonZeroU32;
use softbuffer::{Context, Surface};
use std::time::Instant;
use wavegraph_ui::splash::Artwork;
use winit::{dpi::PhysicalPosition, event_loop::ActiveEventLoop};

const ART: Artwork<'_> = Artwork::baked(include_bytes!(concat!(env!("OUT_DIR"), "/splash.rle")));
const ART_2X: Artwork<'_> =
    Artwork::baked(include_bytes!(concat!(env!("OUT_DIR"), "/splash-2x.rle")));

pub(super) struct Splash {
    pub window: Arc<Window>,
    pub first_paint: Option<Instant>,
    surface: Surface<Arc<Window>, Arc<Window>>,
    pixels: Vec<u32>,
}

impl Splash {
    pub fn show(events: &ActiveEventLoop) -> Result<Self> {
        let (width, height) = ART.dimensions();
        let logical = LogicalSize::new(u32::from(width), u32::from(height));
        let mut attr = super::icon::window_attributes()
            .with_title("WG-338 — Loading")
            .with_decorations(false)
            .with_resizable(false)
            .with_inner_size(logical);
        if let Some(monitor) = events.primary_monitor() {
            let origin = monitor.position();
            let screen = monitor.size();
            let size = logical.to_physical::<u32>(monitor.scale_factor());
            attr = attr.with_position(PhysicalPosition::new(
                origin
                    .x
                    .saturating_add_unsigned(screen.width.saturating_sub(size.width) / 2),
                origin
                    .y
                    .saturating_add_unsigned(screen.height.saturating_sub(size.height) / 2),
            ));
        }
        let window = Arc::new(events.create_window(attr)?);
        let context = Context::new(Arc::clone(&window))?;
        let surface = Surface::new(&context, Arc::clone(&window))?;
        let mut splash = Self {
            window,
            first_paint: None,
            surface,
            pixels: Vec::new(),
        };
        splash.paint()?;
        Ok(splash)
    }

    #[allow(
        clippy::arithmetic_side_effects,
        reason = "Map nonzero window dimensions to the fixed splash bitmap."
    )]
    pub fn paint(&mut self) -> Result<()> {
        let size = self.window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return Ok(());
        };
        let width = w.get() as usize;
        let height = h.get() as usize;
        let (logical_width, logical_height) = ART.dimensions();
        let art = if width > usize::from(logical_width) || height > usize::from(logical_height) {
            ART_2X
        } else {
            ART
        };
        let (sw, sh) = art.dimensions();
        let (sw, sh) = (usize::from(sw), usize::from(sh));
        if self.pixels.len() != sw * sh {
            self.pixels.clear();
            self.pixels.reserve(sw * sh);
            for (count, [r, g, b]) in art.runs() {
                self.pixels.extend(core::iter::repeat_n(
                    u32::from_be_bytes([0, r, g, b]),
                    count,
                ));
            }
        }
        self.surface.resize(w, h)?;
        let mut buffer = self.surface.buffer_mut()?;
        if (width, height) == (sw, sh) {
            buffer.copy_from_slice(&self.pixels);
        } else {
            for (y, row) in buffer.chunks_exact_mut(width).enumerate() {
                let src = (y * sh / height) * sw;
                for (x, pixel) in row.iter_mut().enumerate() {
                    *pixel = self.pixels[src + x * sw / width];
                }
            }
        }
        self.window.pre_present_notify();
        buffer.present()?;
        self.first_paint.get_or_insert_with(Instant::now);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compiled_artwork_fills_the_splash_window() {
        for (art, expected) in [(ART, (560, 260)), (ART_2X, (1120, 520))] {
            let (w, h) = art.dimensions();
            assert_eq!((w, h), expected);
            let total = art.runs().map(|(n, _)| n).sum::<usize>();
            assert_eq!(total, usize::from(w) * usize::from(h));
        }
    }
}
