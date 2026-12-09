use gpui::{Bounds, Path, PathBuilder, Pixels, Point, point, px};

use wavegraph_media::waveform::PeakWindow;

/// Connect the upper and lower peaks from left to right into one filled path.
pub(super) struct Envelope {
    path: PathBuilder,
    lower: Vec<Point<Pixels>>,
}

impl Envelope {
    fn new() -> Self {
        Self {
            path: PathBuilder::fill(),
            lower: Vec::new(),
        }
    }

    fn push(&mut self, x: Pixels, top: Pixels, bottom: Pixels) {
        if self.lower.is_empty() {
            self.path.move_to(point(x, top));
        } else {
            self.path.line_to(point(x, top));
        }
        self.lower.push(point(x, bottom));
    }

    fn finish(mut self) -> Option<Path> {
        if self.lower.len() < 2 {
            return None;
        }
        for point in self.lower.into_iter().rev() {
            self.path.line_to(point);
        }
        self.path.close();
        self.path.build().ok()
    }

    /// Project each time bin onto the same frame clock as the playhead. Only
    /// the published prefix has a shape, even when the full duration is known.
    #[allow(
        clippy::arithmetic_side_effects,
        reason = "Peak amplitudes map to logical canvas coordinates."
    )]
    pub(super) fn from_peaks(
        data: &PeakWindow,
        total_frames: usize,
        bounds: Bounds<Pixels>,
        height: f32,
        half_stroke: f32,
        x: impl Fn(usize) -> Pixels,
    ) -> Option<Path> {
        let center = bounds.center().y;
        let amplitude = f32::from(bounds.size.height) * height / 32768.;
        let analyzed_frames = data.analyzed_frames.min(total_frames);
        let mut path = Self::new();
        let mut start = data.first_frame;
        for (i, &(lo, hi)) in data.peaks.iter().enumerate() {
            if start >= analyzed_frames {
                break;
            }
            let end = start
                .saturating_add(data.frames_per_peak)
                .min(analyzed_frames);
            let top = center - px(f32::from(hi) * amplitude + half_stroke);
            let bottom = center - px(f32::from(lo) * amplitude - half_stroke);
            if i == 0 {
                path.push(x(start), top, bottom);
            }
            path.push(x(start.midpoint(end)), top, bottom);
            if end == analyzed_frames || i + 1 == data.peaks.len() {
                path.push(x(end), top, bottom);
            }
            start = end;
        }
        path.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::RefCell;
    use gpui::size;

    #[test]
    fn partial_bins_end_at_the_last_analyzed_frame_on_the_full_timeline() {
        let peaks = PeakWindow {
            first_frame: 128,
            frames_per_peak: 128,
            analyzed_frames: 290,
            peaks: vec![(-300, 700), (-40, 200)],
        };
        let bounds = Bounds::new(point(px(0.), px(0.)), size(px(512.), px(32.)));
        let vertices = RefCell::new(Vec::new());
        let path = Envelope::from_peaks(&peaks, 512, bounds, 0.43, 0.6, |frame| {
            vertices.borrow_mut().push(frame);
            px(f32::from(
                u16::try_from(frame).expect("small test timeline"),
            ))
        });
        assert!(path.is_some());
        assert_eq!(vertices.into_inner(), [128, 192, 273, 290]);
    }
}
