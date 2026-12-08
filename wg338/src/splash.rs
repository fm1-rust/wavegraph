//! A native, CPU-painted loading window. Its pixels are embedded in the executable.
use super::{Arc, LogicalSize, Result, Window};
use core::num::NonZeroU32;
use softbuffer::{Context, Surface};
use std::time::Instant;
use winit::{dpi::PhysicalPosition, event_loop::ActiveEventLoop};

const ART: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/splash.rle"));
const WIDTH: u16 = u16::from_le_bytes([ART[0], ART[1]]);
const HEIGHT: u16 = u16::from_le_bytes([ART[2], ART[3]]);
const PIXELS: usize = WIDTH as usize * HEIGHT as usize;

pub(super) struct Splash {
    pub window: Arc<Window>,
    pub first_paint: Option<Instant>,
    surface: Surface<Arc<Window>, Arc<Window>>,
    pixels: Vec<u32>,
}

impl Splash {
    pub fn show(events: &ActiveEventLoop) -> Result<Self> {
        let logical = LogicalSize::new(u32::from(WIDTH), u32::from(HEIGHT));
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
        let mut pixels = Vec::with_capacity(PIXELS);
        for &[lo, hi, r, g, b] in ART[4..].as_chunks::<5>().0 {
            let count = usize::from(u16::from_le_bytes([lo, hi]));
            pixels.extend(core::iter::repeat_n(
                u32::from_be_bytes([0, r, g, b]),
                count,
            ));
        }
        let mut splash = Self {
            window,
            first_paint: None,
            surface,
            pixels,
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
        self.surface.resize(w, h)?;
        let mut buffer = self.surface.buffer_mut()?;
        let width = w.get() as usize;
        let height = h.get() as usize;
        let (sw, sh) = (usize::from(WIDTH), usize::from(HEIGHT));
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
        let (runs, tail) = ART[4..].as_chunks::<5>();
        assert!(tail.is_empty());
        let total = runs
            .iter()
            .map(|&[lo, hi, ..]| usize::from(u16::from_le_bytes([lo, hi])))
            .sum::<usize>();
        assert_eq!(total, PIXELS);
    }
}
