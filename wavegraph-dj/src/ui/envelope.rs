use gpui::{Bounds, Path, PathBuilder, Pixels, Point, Window, fill, point, px, rgb, size};

use wavegraph_media::waveform::{Peak, PeakWindow};

/// A bottom flag stays visible where the onset, cue and playhead coincide.
#[allow(
    clippy::arithmetic_side_effects,
    reason = "The marker is clipped to the waveform bounds."
)]
pub(super) fn paint_first_transient(bounds: Bounds<Pixels>, x: Pixels, window: &mut Window) {
    let ink = rgb(wavegraph_ui::palette::rack::HOT);
    let width = bounds.size.width.min(px(2.));
    let x = x.clamp(bounds.left(), bounds.right() - width);
    let top = (bounds.top() + px(5.)).min(bounds.bottom());
    window.paint_quad(fill(
        Bounds::new(point(x, top), size(width, bounds.bottom() - top)),
        ink,
    ));
    let flag = bounds.size.width.min(px(7.));
    let height = bounds.size.height.min(px(3.));
    window.paint_quad(fill(
        Bounds::new(
            point(x.min(bounds.right() - flag), bounds.bottom() - height),
            size(flag, height),
        ),
        ink,
    ));
}

/// Both views place peaks at bin midpoints and cap the trace at the real
/// endpoints, including the short final bin of a partially analyzed track.
pub(super) fn columns(
    data: &PeakWindow,
    total_frames: usize,
) -> impl DoubleEndedIterator<Item = (usize, Peak)> + Clone + '_ {
    let stride = data.frames_per_peak;
    let window_end = data
        .first_frame
        .saturating_add(data.peaks.len().saturating_mul(stride));
    let end = window_end.min(data.analyzed_frames).min(total_frames);
    let bins = (data.first_frame..end)
        .step_by(stride)
        .zip(data.peaks.iter().copied());
    let first = bins.clone().next();
    let last = bins.clone().next_back().map(|(_, peak)| (end, peak));
    let midpoints = bins
        .map(move |(start, peak)| (start.midpoint(start.saturating_add(stride).min(end)), peak));
    first.into_iter().chain(midpoints).chain(last)
}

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
        let mut path = Self::new();
        for (frame, (lo, hi)) in columns(data, total_frames) {
            let top = center - px(f32::from(hi) * amplitude + half_stroke);
            let bottom = center - px(f32::from(lo) * amplitude - half_stroke);
            path.push(x(frame), top, bottom);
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
