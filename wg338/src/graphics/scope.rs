//! Independent triggered sweeps for the transport and mixer inputs.

use super::scope_pass::{ScopeParams, ScopePass};
use crate::panel::{Bounds, Canvas};
use core::time::Duration;
use std::time::Instant;
use vello_gpu::kurbo::{Affine, Rect};
use wavegraph::Waveform;
use wavegraph_303::Tb303;
use wavegraph_808::Tr808;
use wavegraph_909::Tr909;
use wavegraph_ui::{ColorScheme, Colorable, palette::ScopeColors, waveform_columns};

#[derive(Clone, Copy)]
pub(super) struct Screen {
    area: Bounds,
    colors: ScopeColors,
    gain: f64,
}

impl Screen {
    pub(super) fn master(area: Bounds) -> Self {
        Self {
            area,
            colors: ColorScheme::RACK.scope,
            gain: 1.,
        }
    }

    pub(super) fn channel(track: usize, area: Bounds) -> Self {
        let (colors, gain) = match track {
            0 => (Tb303::COLOR_SCHEME.scope, 4.),
            // The second 303 has its own pink trace to distinguish the two bass lines.
            1 => (
                ScopeColors {
                    glass: 0x281A20,
                    grid: 0x50313A,
                    trace: 0xFF8796,
                },
                4.,
            ),
            2 => (Tr808::COLOR_SCHEME.scope, 2.),
            _ => (Tr909::COLOR_SCHEME.scope, 2.),
        };
        Self { area, colors, gain }
    }
}

pub(super) struct Trace {
    screen: Screen,
    // Both the envelope bin count and the trace thickness use physical zoom.
    capture: Option<(u64, f64)>,
    // Each storage word is the signed low and high sample in little-endian order.
    bins: Vec<[u8; 4]>,
    dirty: bool,
    peak: u16,
}

impl Trace {
    pub(super) fn new(screen: Screen) -> Self {
        Self {
            screen,
            capture: None,
            bins: Vec::new(),
            dirty: true,
            peak: 0,
        }
    }

    pub(super) fn background(&self, c: &mut impl Canvas) {
        let Screen {
            area: b,
            colors: ScopeColors { glass, grid, .. },
            ..
        } = self.screen;
        c.rect(b.x - 1., b.y - 1., b.width + 2., b.height + 2., 0x131514);
        c.rect(b.x, b.y, b.width, b.height, glass);
        for i in 1..4_u8 {
            c.rect(b.x + b.width * f32::from(i) / 4., b.y, 0.8, b.height, grid);
        }
        c.rect(b.x, b.y + b.height * 0.5, b.width, 0.8, grid);
    }

    /// Keep the peak storage across resize, stop, and the next acquisition.
    pub(super) fn clear(&mut self) {
        self.capture = None;
        self.bins.clear();
        self.dirty = true;
        self.peak = 0;
    }

    pub(super) fn position(&mut self, screen: Screen) {
        if self.screen.area != screen.area {
            self.screen = screen;
            self.clear();
        }
    }

    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "Bin count is bounded by the positive on-screen width and the length of this fixed capture."
    )]
    pub(super) fn update(&mut self, waveform: &Waveform, scale: f64) -> bool {
        let capture = (waveform.sequence, scale);
        if self.capture == Some(capture) {
            return false;
        }
        let fresh = self
            .capture
            .is_none_or(|(sequence, _)| sequence != waveform.sequence);
        let columns = (f64::from(self.screen.area.width - 4.) * scale)
            .round()
            .clamp(1., f64::from(u16::MAX)) as u16;
        self.build(&waveform.samples, columns);
        self.capture = Some(capture);
        fresh
    }

    pub(super) fn visible_signal(&self, scale: f64) -> bool {
        // Less than a quarter physical pixel of vertical excursion.
        f64::from(self.peak) * self.screen.gain * f64::from(self.screen.area.height * 0.5) * scale
            / 32768.
            >= 0.25
    }

    fn build(&mut self, samples: &[i16], columns: u16) {
        self.bins.clear();
        self.peak = 0;
        for (lo, hi) in waveform_columns(samples, usize::from(columns)) {
            self.peak = self.peak.max(lo.unsigned_abs()).max(hi.unsigned_abs());
            let word = u32::from(lo.cast_unsigned()) | (u32::from(hi.cast_unsigned()) << 16);
            self.bins.push(word.to_le_bytes());
        }
        self.dirty = true;
    }

    pub(super) fn prepare(
        &mut self,
        pass: &ScopePass,
        queue: &wgpu::Queue,
        index: usize,
        transform: Affine,
    ) -> ScopeParams {
        if self.dirty {
            let data = if self.bins.is_empty() {
                &[0; 4]
            } else {
                self.bins.as_flattened()
            };
            pass.upload_peaks(queue, index, data);
            self.dirty = false;
        }
        self.params(transform)
    }

    #[allow(
        clippy::cast_possible_truncation,
        reason = "Physical surface dimensions are u16 and all shader positions are f32."
    )]
    fn params(&self, transform: Affine) -> ScopeParams {
        let b = self.screen.area;
        if b.width <= 4. || b.height <= 0. {
            return ScopeParams::default();
        }
        let bounds = transform.transform_rect_bbox(Rect::from_origin_size(
            (b.x, b.y),
            (f64::from(b.width), f64::from(b.height)),
        ));
        let scale = transform.as_coeffs()[0];
        let radius = if self.capture.is_some() {
            (0.65 / scale).clamp(0.55, 2.) * scale
        } else {
            0.55 * scale
        };
        let inset = 2. * scale;
        let amplitude = (bounds.height() * 0.5 - inset - radius).max(0.);
        let [_, red, green, blue] = self.screen.colors.trace.to_be_bytes();
        let columns = u16::try_from(self.bins.len().max(1)).expect("one fixed sweep");
        ScopeParams {
            rect: [
                bounds.x0 as f32,
                bounds.y0 as f32,
                bounds.width() as f32,
                bounds.height() as f32,
            ],
            ink_gain: [
                f32::from(red) / 255.,
                f32::from(green) / 255.,
                f32::from(blue) / 255.,
                self.screen.gain as f32,
            ],
            shape: [
                f32::from(columns),
                inset as f32,
                amplitude as f32,
                radius as f32,
            ],
        }
    }
}

/// Continue presenting submitted audio after Stop. The factory delay can
/// produce an echo after a quiet interval, so wait one tap before idling.
pub(super) enum Monitor {
    Playing,
    Releasing {
        last_sweep: Instant,
        last_signal: Instant,
    },
    Idle,
}

impl Monitor {
    pub(super) fn active(&self) -> bool {
        !matches!(self, Self::Idle)
    }

    pub(super) fn stopped(&mut self, now: Instant, fresh: bool, signal: bool, echo: Duration) {
        if matches!(self, Self::Playing) {
            *self = Self::Releasing {
                last_sweep: now,
                last_signal: now,
            };
        }
        let Self::Releasing {
            last_sweep,
            last_signal,
        } = self
        else {
            return;
        };
        if fresh {
            *last_sweep = now;
        }
        if signal {
            *last_signal = now;
        }
        // The auto-trigger publishes silent sweeps about every 116 ms. Bound
        // retries if an unplugged or suspended device stops accepting audio.
        let stalled = now.duration_since(*last_sweep) >= Duration::from_millis(600);
        let echo_interval = echo.saturating_add(Duration::from_millis(120));
        if stalled || now.duration_since(*last_signal) >= echo_interval {
            *self = Self::Idle;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downsampling_preserves_single_sample_transients_and_flat_signals() {
        let mut trace = Trace::new(Screen::master(Bounds::new(0., 0., 270., 38.)));
        trace.build(&[0; 100], 4);
        assert_eq!(trace.bins, [[0; 4]; 4]);
        let mut samples = [0; 100];
        samples[6] = i16::MAX;
        samples[98] = i16::MIN;
        trace.build(&samples, 4);
        assert_eq!(
            trace.bins,
            [[0, 0, 255, 127], [0; 4], [0; 4], [0, 128, 0, 0]]
        );
        trace.build(&samples, 1);
        assert_eq!(trace.bins, [[0, 128, 255, 127]]);
        assert_eq!(trace.peak, 32768);
    }

    #[test]
    fn scope_quad_uses_the_same_physical_transform_as_its_glass() {
        let mut trace = Trace::new(Screen::channel(0, Bounds::new(4., 12., 40., 20.)));
        let transform = Affine::new([2., 0., 0., 2., 100., 250.]);
        let idle = trace.params(transform);
        assert_eq!(idle.rect, [108., 274., 80., 40.]);
        assert_eq!(idle.ink_gain[3], 4.);
        assert_eq!(idle.shape, [1., 4., 14.9, 1.1]);
        trace.build(&[-42, 0, 42], 9);
        assert_eq!(trace.bins, [[214, 255, 214, 255], [0; 4], [42, 0, 42, 0]]);
        assert_eq!(trace.params(transform).shape[0], 3.);
    }

    #[test]
    fn zoom_resamples_the_last_capture_without_signalling_new_audio() {
        let mut trace = Trace::new(Screen::channel(0, Bounds::new(0., 0., 270., 38.)));
        let waveform = Waveform {
            sequence: 1,
            samples: [0; 1024],
        };
        assert!(trace.update(&waveform, 0.5));
        let count = trace.bins.len();
        assert!(!trace.update(&waveform, 1.));
        assert!(trace.bins.len() > count);
        trace.dirty = false;
        assert!(!trace.update(&waveform, 1.));
        assert!(!trace.dirty);
    }

    #[test]
    fn stopped_display_waits_for_quiet_and_gives_up_on_a_stalled_device() {
        let mut monitor = Monitor::Playing;
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        monitor.stopped(start, true, true, Duration::from_millis(375));
        monitor.stopped(at(400), true, false, Duration::from_millis(375));
        assert!(monitor.active());
        monitor.stopped(at(410), true, true, Duration::from_millis(375));
        monitor.stopped(at(700), true, false, Duration::from_millis(375));
        assert!(monitor.active());
        monitor.stopped(at(950), true, false, Duration::from_millis(375));
        assert!(!monitor.active());

        monitor = Monitor::Playing;
        monitor.stopped(start, true, true, Duration::from_millis(375));
        monitor.stopped(at(610), false, true, Duration::from_millis(375));
        assert!(!monitor.active());
    }
}
