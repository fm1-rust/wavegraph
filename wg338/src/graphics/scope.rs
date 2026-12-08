//! Independent, triggered oscilloscope paths for the transport and mixer inputs.

use super::ScenePainter;
use crate::panel::{Bounds, Canvas};
use core::time::Duration;
use std::time::Instant;
use vello_gpu::kurbo::{BezPath, Point};
use wavegraph::Waveform;
use wavegraph_ui::waveform_columns;

#[derive(Clone, Copy)]
pub(super) struct Screen {
    area: Bounds,
    glass: u32,
    grid: u32,
    ink: u32,
    gain: f64,
}

impl Screen {
    pub(super) fn master(area: Bounds) -> Self {
        Self {
            area,
            glass: 0x171B19,
            grid: 0x35443A,
            ink: 0xA5E4BC,
            gain: 1.,
        }
    }

    pub(super) fn channel(track: usize, area: Bounds) -> Self {
        let (glass, grid, ink, gain) = match track {
            0 => (0x27191C, 0x4E3033, 0xFF7967, 4.),
            1 => (0x281A20, 0x50313A, 0xFF8796, 4.),
            2 => (0x251F18, 0x4D402C, 0xF8C16B, 2.),
            _ => (0x2B211C, 0x514035, 0xFF9F60, 2.),
        };
        Self {
            area,
            glass,
            grid,
            ink,
            gain,
        }
    }
}

pub(super) struct Trace {
    screen: Screen,
    // Both the envelope bin count and the trace thickness use physical zoom.
    capture: Option<(u64, f64)>,
    path: BezPath,
    lower_edge: Vec<Point>,
    peak: u16,
}

impl Trace {
    pub(super) fn new(screen: Screen) -> Self {
        Self {
            screen,
            capture: None,
            path: BezPath::new(),
            lower_edge: Vec::new(),
            peak: 0,
        }
    }

    pub(super) fn background(&self, c: &mut impl Canvas) {
        let Screen {
            area: b,
            glass,
            grid,
            ..
        } = self.screen;
        c.rect(b.x - 1., b.y - 1., b.width + 2., b.height + 2., 0x131514);
        c.rect(b.x, b.y, b.width, b.height, glass);
        for i in 1..4_u8 {
            c.rect(b.x + b.width * f32::from(i) / 4., b.y, 0.8, b.height, grid);
        }
        c.rect(b.x, b.y + b.height * 0.5, b.width, 0.8, grid);
    }

    /// Keep the path storage across resize, stop, and the next acquisition.
    pub(super) fn clear(&mut self) {
        self.capture = None;
        self.path.truncate(0);
        self.peak = 0;
    }

    pub(super) fn position(&mut self, screen: Screen) {
        if self.screen.area != screen.area {
            self.screen = screen;
            self.clear();
        }
    }

    pub(super) fn draw(&self, painter: &mut ScenePainter<'_>) {
        if self.capture.is_some() {
            painter.color(self.screen.ink);
            painter.scene.fill_path(&self.path);
        } else {
            let b = self.screen.area;
            painter.rect(
                b.x + 2.,
                b.y + b.height * 0.5 - 0.55,
                b.width - 4.,
                1.1,
                self.screen.ink,
            );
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
        self.build(&waveform.samples, columns, scale);
        self.capture = Some(capture);
        fresh
    }

    pub(super) fn visible_signal(&self, scale: f64) -> bool {
        // Less than a quarter physical pixel of vertical excursion.
        f64::from(self.peak) * self.screen.gain * f64::from(self.screen.area.height * 0.5) * scale
            / 32768.
            >= 0.25
    }

    /// Fill one path between the high and low envelopes. The minimum trace
    /// thickness keeps a DC level or a single sample per pixel visible.
    fn build(&mut self, samples: &[i16], columns: u16, scale: f64) {
        let bins = waveform_columns(samples, usize::from(columns));
        self.path.truncate(0);
        self.lower_edge.clear();
        self.peak = 0;
        let len = u16::try_from(bins.len()).expect("bounded by the requested column count");
        if len == 0 {
            return;
        }
        let b = self.screen.area;
        let left = f64::from(b.x + 2.);
        let width = f64::from(b.width - 4.);
        let center = f64::from(b.y + b.height * 0.5);
        let half_stroke = (0.65 / scale).clamp(0.55, 2.);
        let height = f64::from(b.height * 0.5) - 2. - half_stroke;
        let amplitude =
            |sample| height * (f64::from(sample) * self.screen.gain / 32768.).clamp(-1., 1.);
        let dx = width / f64::from(len.saturating_sub(1).max(1));
        for (i, (lo, hi)) in (0_u16..).zip(bins) {
            self.peak = self.peak.max(lo.unsigned_abs()).max(hi.unsigned_abs());
            let x = left + f64::from(i) * dx;
            let top = center - amplitude(hi) - half_stroke;
            let bottom = center - amplitude(lo) + half_stroke;
            if i == 0 {
                self.path.move_to((x, top));
            } else {
                self.path.line_to((x, top));
            }
            self.lower_edge.push(Point::new(x, bottom));
            if len == 1 {
                self.path.line_to((left + width, top));
                self.path.line_to((left + width, bottom));
            }
        }
        for &point in self.lower_edge.iter().rev() {
            self.path.line_to(point);
        }
        self.path.close_path();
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
    use vello_gpu::kurbo::Shape;

    #[test]
    fn downsampling_preserves_single_sample_transients_and_flat_signals() {
        let mut trace = Trace::new(Screen::master(Bounds::new(0., 0., 270., 38.)));
        trace.build(&[0; 100], 4, 2.);
        let silence = trace.path.bounding_box();
        assert!(silence.height() >= 1.);
        let mut samples = [0; 100];
        samples[6] = i16::MAX;
        samples[98] = i16::MIN;
        trace.build(&samples, 4, 2.);
        let signal = trace.path.bounding_box();
        assert!(signal.y0 < silence.y0 - 12. && signal.y1 > silence.y1 + 12.);
        trace.build(&samples, 1, 1.);
        assert!(trace.path.bounding_box().width() > 0.);
    }

    #[test]
    fn zoom_resamples_the_last_capture_without_signalling_new_audio() {
        let mut trace = Trace::new(Screen::channel(0, Bounds::new(0., 0., 270., 38.)));
        let waveform = Waveform {
            sequence: 1,
            samples: [0; 1024],
        };
        assert!(trace.update(&waveform, 0.5));
        let points = trace.path.elements().len();
        assert!(!trace.update(&waveform, 1.));
        assert!(trace.path.elements().len() > points);
        let original = trace.path.clone();
        assert!(!trace.update(&waveform, 1.));
        assert_eq!(trace.path, original);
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
