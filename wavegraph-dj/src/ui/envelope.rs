use alloc::sync::Arc;
use gpui::{
    Bounds, Path, PathBuilder, Pixels, Point, RenderImage, Window, fill, point, px, rgb, size,
};
use image::{Frame, RgbaImage};
use tiny_skia::{FillRule, Mask, Transform};

use wavegraph_media::waveform::{Peak, PeakWindow};

/// A bottom flag stays visible where the onset, cue and playhead coincide.
pub(super) fn paint_first_transient(bounds: Bounds<Pixels>, x: Pixels, window: &mut Window) {
    for rect in transient_rects(bounds, x) {
        window.paint_quad(fill(rect, rgb(wavegraph_ui::palette::rack::HOT)));
    }
}

#[allow(
    clippy::arithmetic_side_effects,
    reason = "The marker is clipped to the waveform bounds."
)]
pub(super) fn transient_rects(bounds: Bounds<Pixels>, x: Pixels) -> [Bounds<Pixels>; 2] {
    let width = bounds.size.width.min(px(2.));
    let x = x.clamp(bounds.left(), bounds.right() - width);
    let top = (bounds.top() + px(5.)).min(bounds.bottom());
    let flag = bounds.size.width.min(px(7.));
    let height = bounds.size.height.min(px(3.));
    [
        Bounds::new(point(x, top), size(width, bounds.bottom() - top)),
        Bounds::new(
            point(x.min(bounds.right() - flag), bounds.bottom() - height),
            size(flag, height),
        ),
    ]
}

/// Both views place peaks at bin midpoints and cap the trace at the real
/// endpoints, including the short final bin of a partially analyzed track.
pub(super) fn columns(
    data: &PeakWindow,
    total_frames: usize,
) -> impl DoubleEndedIterator<Item = (usize, Peak)> + Clone + '_ {
    let stride = data.frames_per_peak;
    let end = data.end_frame().min(total_frames);
    let bins = (data.first_frame..end)
        .step_by(stride)
        .zip(data.peaks.iter().copied());
    let first = bins.clone().next();
    let last = bins.clone().next_back().map(|(_, peak)| (end, peak));
    let midpoints = bins
        .map(move |(start, peak)| (start.midpoint(start.saturating_add(stride).min(end)), peak));
    first.into_iter().chain(midpoints).chain(last)
}

/// Fill an antialiased silhouette from upper and lower edges in image pixels.
pub(super) fn envelope_mask(
    points: impl DoubleEndedIterator<Item = (f32, f32, f32)> + Clone,
    width: u32,
    height: u32,
) -> Option<Mask> {
    let mut path = tiny_skia::PathBuilder::new();
    let mut upper = points.clone();
    let (x, y, _) = upper.next()?;
    path.move_to(x, y);
    for (x, y, _) in upper {
        path.line_to(x, y);
    }
    for (x, _, y) in points.rev() {
        path.line_to(x, y);
    }
    path.close();
    let path = path.finish()?;
    let mut mask = Mask::new(width, height)?;
    mask.fill_path(&path, FillRule::Winding, true, Transform::identity());
    Some(mask)
}

/// Color each timeline column with straight-alpha BGRA for GPUI's sprite atlas.
pub(super) fn render_image(mask: &Mask, colors: &[[u8; 3]]) -> Option<Arc<RenderImage>> {
    let mut pixels = Vec::with_capacity(mask.data().len());
    for row in mask.data().chunks_exact(mask.width() as usize) {
        pixels.extend(
            row.iter()
                .zip(colors)
                .map(|(&alpha, &[red, green, blue])| [blue, green, red, alpha]),
        );
    }
    let image = RgbaImage::from_raw(mask.width(), mask.height(), pixels.into_flattened())?;
    Some(Arc::new(RenderImage::new([Frame::new(image)])))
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

    pub(super) fn from_points(
        points: impl Iterator<Item = (Pixels, Pixels, Pixels)>,
    ) -> Option<Path> {
        let mut path = Self::new();
        for (x, top, bottom) in points {
            path.push(x, top, bottom);
        }
        path.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_bins_end_at_the_last_analyzed_frame_on_the_full_timeline() {
        let peaks = PeakWindow {
            first_frame: 128,
            frames_per_peak: 128,
            analyzed_frames: 290,
            peaks: vec![(-300, 700), (-40, 200)],
        };
        let frames: Vec<_> = columns(&peaks, 512).map(|(frame, _)| frame).collect();
        assert_eq!(frames, [128, 192, 273, 290]);
    }
}
