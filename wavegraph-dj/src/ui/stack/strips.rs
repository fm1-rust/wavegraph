//! Track-aligned strips for the scrolling four-second detail lanes.

use alloc::{collections::BTreeMap, sync::Arc};
use core::ops::Range;

use gpui::{Pixels, RenderImage, Size};
use image::{Frame, RgbaImage};
use tiny_skia::{FillRule, Mask, PathBuilder, Transform};
use wavegraph_media::waveform::{DETAIL_FRAMES, PeakWindow, Waveform};

use super::{super::envelope, HALF_WINDOW};

const BINS_PER_STRIP: usize = 128;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Format {
    stride: usize,
    width: u32,
    height: u32,
    color: u32,
}

#[allow(
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    reason = "Strip coordinates are relative to a bounded window, with nonzero device-pixel dimensions."
)]
impl Format {
    pub(super) fn new(size: Size<Pixels>, scale: f32, color: u32) -> Option<Self> {
        let width = f32::from(size.width) * scale;
        let height = f32::from(size.height) * scale;
        if width < 1. || height < 1. {
            return None;
        }
        let stride = (2 * HALF_WINDOW)
            .div_ceil(width.ceil() as usize)
            .max(DETAIL_FRAMES)
            .next_power_of_two();
        // Sample at or above display density. Small resizes can keep sampling
        // the same atlas images until the lane needs a different resolution.
        let raster_size = |pixels: f32| (pixels.ceil().clamp(1., 1024.) as u32).next_power_of_two();
        let strip_width = width * (stride * BINS_PER_STRIP) as f32 / (2 * HALF_WINDOW) as f32;
        Some(Self {
            stride,
            width: raster_size(strip_width * 2.),
            height: raster_size(height),
            color,
        })
    }

    fn span(self) -> usize {
        self.stride * BINS_PER_STRIP
    }

    fn rasterize(self, data: &PeakWindow, frames: usize, start: usize) -> Arc<RenderImage> {
        let pixels_per_frame = self.width as f32 / self.span() as f32;
        let center = self.height as f32 * 0.5;
        let amplitude = self.height as f32 * 0.46 / 32768.;
        let points = envelope::columns(data, frames).map(|(frame, (lo, hi))| {
            let offset = frame.abs_diff(start) as f32 * pixels_per_frame;
            let x = if frame < start { -offset } else { offset };
            (
                x,
                center - f32::from(hi) * amplitude,
                center - f32::from(lo) * amplitude,
            )
        });
        let mut path = PathBuilder::new();
        let mut upper = points.clone();
        if let Some((x, y, _)) = upper.next() {
            path.move_to(x, y);
            for (x, y, _) in upper {
                path.line_to(x, y);
            }
            for (x, _, y) in points.rev() {
                path.line_to(x, y);
            }
            path.close();
        }

        let mut mask =
            Mask::new(self.width, self.height).expect("bounded nonzero strip dimensions");
        if let Some(path) = path.finish() {
            mask.fill_path(&path, FillRule::Winding, true, Transform::identity());
        }
        // GPUI takes straight-alpha BGRA. Keep the deck color even in
        // transparent texels so filtering the trace edge preserves its hue.
        let [_, red, green, blue] = self.color.to_be_bytes();
        let pixels = mask
            .data()
            .iter()
            .flat_map(|&alpha| [blue, green, red, alpha])
            .collect();
        let image = RgbaImage::from_raw(self.width, self.height, pixels)
            .expect("four bytes per mask pixel");
        Arc::new(RenderImage::new([Frame::new(image)]))
    }
}

struct Strip {
    /// End of the source data actually read, including the right-hand neighbor.
    prefix: usize,
    image: Arc<RenderImage>,
}

/// Each deck owns this cache for one loaded track and drops it on replacement.
#[derive(Default)]
pub(in crate::ui) struct Detail {
    format: Option<Format>,
    strips: BTreeMap<usize, Strip>,
}

impl Detail {
    /// Returns false if a visible strip needs another nonblocking read.
    pub(super) fn update(
        &mut self,
        waveform: &Waveform,
        visible: Range<usize>,
        frames: usize,
        format: Format,
    ) -> bool {
        let available = waveform.frames().min(frames);
        let visible = visible.start..visible.end.min(available);
        if visible.is_empty() {
            self.strips.clear();
            return true;
        }
        let old_span = self.format.map_or(0, Format::span);
        self.strips.retain(|&start, strip| {
            start < visible.end
                && start.saturating_add(old_span) > visible.start
                && strip.prefix <= available
        });

        // If analysis holds the pyramid during a resolution change, keep
        // sampling the previous visible images until their replacements exist.
        let mut replacement = BTreeMap::new();
        let changed = self.format != Some(format);
        let strips = if changed {
            &mut replacement
        } else {
            &mut self.strips
        };
        let span = format.span();
        #[expect(
            clippy::arithmetic_side_effects,
            reason = "The strip span is nonzero and the remainder cannot exceed the frame index."
        )]
        let first = visible.start - visible.start % span;
        let mut ready = true;
        for start in (first..visible.end).step_by(span) {
            // The slope at a strip edge joins the midpoints on either side.
            // Once both neighbors are complete, later analysis cannot change it.
            let range = start.saturating_sub(format.stride)
                ..start.saturating_add(span).saturating_add(format.stride);
            let prefix = range.end.min(available);
            if strips
                .get(&start)
                .is_some_and(|strip| strip.prefix == prefix)
            {
                continue;
            }
            let columns = range.len().div_ceil(format.stride);
            let limit = range.end.min(frames);
            if let Some(data) = waveform.read(range, columns) {
                strips.insert(
                    start,
                    Strip {
                        prefix: data.analyzed_frames.min(limit),
                        image: format.rasterize(&data, frames, start),
                    },
                );
            } else {
                ready = false;
            }
        }
        if changed && (ready || self.strips.is_empty()) {
            self.format = Some(format);
            self.strips = replacement;
        }
        ready
    }

    pub(super) fn images(&self) -> impl Iterator<Item = (Range<usize>, &Arc<RenderImage>)> {
        let span = self.format.map_or(0, Format::span);
        self.strips
            .iter()
            .map(move |(&start, strip)| (start..start.saturating_add(span), &strip.image))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{px, size};

    fn format() -> Format {
        Format {
            stride: DETAIL_FRAMES,
            width: 512,
            height: 64,
            color: 0x6edecb,
        }
    }

    #[test]
    fn scroll_reuses_visible_images_and_evicts_strips_after_a_seek() {
        let format = format();
        let span = format.span();
        let waveform = Waveform::default();
        let frames = 12 * span;
        waveform.append(&vec![[0, 128, 255, 127]; frames]);
        let mut detail = Detail::default();
        assert!(detail.update(&waveform, 0..3 * span, frames, format));
        let first_ids: Vec<_> = detail.images().map(|(_, image)| image.id).collect();
        assert!(detail.update(&waveform, span / 2..3 * span + span / 2, frames, format));
        let ids: Vec<_> = detail.images().map(|(_, image)| image.id).collect();
        assert_eq!(&ids[..3], &first_ids);
        assert_eq!(ids.len(), 4);

        assert!(detail.update(&waveform, 9 * span..frames, frames, format));
        assert_eq!(detail.strips.len(), 3);
        assert!(
            detail
                .images()
                .all(|(range, image)| range.start >= 9 * span && !ids.contains(&image.id))
        );
        let old = detail.strips[&(9 * span)].image.id;
        let resized = Format {
            height: 128,
            ..format
        };
        assert!(detail.update(&waveform, 9 * span..frames, frames, resized));
        assert_ne!(detail.strips[&(9 * span)].image.id, old);
        let viewport = size(px(600.), px(90.));
        assert!(Format::new(viewport, 1., 0) != Format::new(viewport, 2., 0));
    }

    #[test]
    fn progressive_analysis_refreshes_only_the_tail_and_its_shared_edge() {
        let format = format();
        let span = format.span();
        let frames = 3 * span;
        let waveform = Waveform::default();
        let mut detail = Detail::default();
        waveform.append(&vec![[0, 128, 255, 127]; span]);
        assert!(detail.update(&waveform, 0..frames, frames, format));
        assert_eq!(detail.strips.len(), 1);
        let partial_edge = detail.strips[&0].image.id;

        waveform.append(&[[0; 4]; DETAIL_FRAMES]);
        assert!(detail.update(&waveform, 0..frames, frames, format));
        let complete_edge = detail.strips[&0].image.id;
        assert_ne!(complete_edge, partial_edge);
        let partial_tail = detail.strips[&span].image.id;
        waveform.append(&vec![[0, 128, 255, 127]; span]);
        assert!(detail.update(&waveform, 0..frames, frames, format));
        assert_eq!(detail.strips[&0].image.id, complete_edge);
        assert_ne!(detail.strips[&span].image.id, partial_tail);

        // A shorter duration drops the excess strip and truncates the last image.
        let corrected = span + span / 2;
        assert!(detail.update(&waveform, 0..frames, corrected, format));
        assert_eq!(detail.strips.len(), 2);
        assert_eq!(detail.strips[&0].image.id, complete_edge);
        let tail = &detail.strips[&span];
        assert_eq!(tail.prefix, corrected);
        let row = &tail.image.as_bytes(0).expect("one frame")[4 * 512 * 32..][..4 * 512];
        assert_eq!(row[4 * 255 + 3], 255);
        assert_eq!(row[4 * 256 + 3], 0);
        assert!(detail.update(&waveform, frames..frames + span, frames, format));
        assert!(detail.strips.is_empty());
    }

    #[test]
    fn a_transient_crossing_a_strip_edge_matches_a_single_continuous_raster() {
        let format = format();
        let span = format.span();
        let frames = 2 * span;
        let waveform = Waveform::default();
        let mut pcm = vec![[0; 4]; frames];
        pcm[span..span + DETAIL_FRAMES].fill([0, 128, 255, 127]);
        waveform.append(&pcm);
        let mut detail = Detail::default();
        assert!(detail.update(&waveform, 0..frames, frames, format));

        let data = waveform
            .read(0..frames, 2 * BINS_PER_STRIP)
            .expect("published waveform");
        let reference = Format {
            stride: format.stride * 2,
            width: format.width * 2,
            ..format
        }
        .rasterize(&data, frames, 0);
        let reference = reference.as_bytes(0).expect("one frame");
        for (range, strip) in detail.images() {
            let left = if range.start == 0 { 0 } else { 512 };
            let strip = strip.as_bytes(0).expect("one frame");
            for (y, row) in strip.as_chunks::<{ 4 * 512 }>().0.iter().enumerate() {
                let start = 4 * (y * 1024 + left);
                assert_eq!(row, &reference[start..start + row.len()]);
            }
        }
    }
}
