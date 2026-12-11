//! Track-aligned strips for the scrolling four-second detail lanes.

use alloc::{collections::BTreeMap, sync::Arc};
use core::ops::Range;

use gpui::{Pixels, RenderImage, Size};
use wavegraph_media::waveform::{DETAIL_FRAMES, PeakWindow, Waveform};

use super::{super::envelope, HALF_WINDOW};

const BINS_PER_STRIP: usize = 128;
const FILTER_MARGIN: usize = 2;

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

    fn rasterize(
        self,
        data: &PeakWindow,
        bands: &[[u16; 3]],
        frames: usize,
        start: usize,
    ) -> Option<Raster> {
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
        let mask = envelope::envelope_mask(points, self.width, self.height)?;
        let painted = |row: &[u8]| row.iter().any(|&alpha| alpha != 0);
        let rows = mask.data().chunks_exact(self.width as usize);
        // Keep two source texels around the antialiased trace for filtering
        // and device-pixel rounding when the cached image is scaled.
        let above = rows
            .clone()
            .position(painted)?
            .saturating_sub(FILTER_MARGIN);
        let below = rows.rev().position(painted)?.saturating_sub(FILTER_MARGIN);
        let height = self.height as f32;

        // GPUI takes straight-alpha BGRA. Keep the spectral color even in
        // transparent texels so filtering the trace edge preserves its hue.
        let [_, red, green, blue] = self.color.to_be_bytes();
        let colors = super::color::pixel_colors(
            data,
            bands,
            start..start.saturating_add(self.span()),
            frames,
            self.width as usize,
            [red, green, blue],
        );
        Some(Raster {
            image: envelope::render_image(&mask, &colors)?,
            rows: above as f32 / height..1. - below as f32 / height,
        })
    }
}

pub(super) struct Raster {
    pub(super) image: Arc<RenderImage>,
    /// Vertical draw bounds as fractions of the full strip height.
    pub(super) rows: Range<f32>,
}

struct Strip {
    /// End of the source data actually read, including the right-hand neighbor.
    prefix: usize,
    /// A legacy sidecar can publish the complete envelope ahead of its colors.
    colored: bool,
    /// A silent strip still records its analyzed prefix.
    raster: Option<Raster>,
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
        let published = waveform.frames();
        let available = published.min(frames);
        let band_frames = waveform.band_frames();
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
            let colored = band_frames >= range.end.min(published);
            if strips
                .get(&start)
                .is_some_and(|strip| strip.prefix == prefix && strip.colored == colored)
            {
                continue;
            }
            let columns = range.len().div_ceil(format.stride);
            let limit = range.end.min(frames);
            if let Some((data, bands)) = waveform.read_detail(range, columns) {
                strips.insert(
                    start,
                    Strip {
                        prefix: data.analyzed_frames.min(limit),
                        colored: !bands.is_empty(),
                        raster: format.rasterize(&data, &bands, frames, start),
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

    pub(super) fn images(&self) -> impl Iterator<Item = (Range<usize>, &Raster)> {
        let span = self.format.map_or(0, Format::span);
        self.strips.iter().filter_map(move |(&start, strip)| {
            Some((start..start.saturating_add(span), strip.raster.as_ref()?))
        })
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

    fn image_at(detail: &Detail, start: usize) -> &RenderImage {
        &detail.strips[&start]
            .raster
            .as_ref()
            .expect("painted strip")
            .image
    }

    #[test]
    fn silence_stays_cached_until_new_peaks_paint_rows() {
        let format = format();
        let span = format.span();
        let waveform = Waveform::default();
        let mut detail = Detail::default();
        waveform.append(&vec![[0; 4]; span / 2]);
        assert!(detail.update(&waveform, 0..span, span, format));
        assert_eq!(detail.strips[&0].prefix, span / 2);
        assert!(detail.images().next().is_none());

        // A quiet stereo signal spans a few rows on either side of the center.
        waveform.append(&vec![[0, 249, 0, 12]; span / 2]);
        assert!(detail.update(&waveform, 0..span, span, format));
        let (range, raster) = detail.images().next().expect("newly visible strip");
        assert_eq!(range, 0..span);
        let bytes = raster.image.as_bytes(0).expect("one frame");
        let (pixels, _) = bytes.as_chunks::<4>();
        let painted = |row: &[[u8; 4]]| row.iter().any(|pixel| pixel[3] != 0);
        let rows = pixels.chunks_exact(format.width as usize);
        assert_eq!(rows.clone().position(painted), Some(29));
        assert_eq!(rows.rev().position(painted), Some(30));
        assert_eq!(raster.rows.start * 64., 27.);
        assert_eq!(raster.rows.end * 64., 36.);
    }

    #[test]
    fn legacy_geometry_acquires_color_only_when_its_visible_bins_are_ready() {
        let format = format();
        let span = format.span();
        let frames = 3 * span;
        let samples = vec![[0, 128, 255, 127]; frames];
        let mut peaks = wavegraph_media::waveform::PeakPyramid::default();
        peaks.append(&samples);
        let waveform = Waveform::default();
        waveform.restore_for_band_analysis(peaks);
        let mut detail = Detail::default();
        assert!(detail.update(&waveform, 0..frames, frames, format));
        let old_first = image_at(&detail, 0).id;
        let old_last = image_at(&detail, 2 * span).id;
        waveform.append(&samples[..span + DETAIL_FRAMES]);
        assert!(detail.update(&waveform, 0..frames, frames, format));
        assert_ne!(image_at(&detail, 0).id, old_first);
        assert!(detail.strips[&0].colored);
        assert_eq!(image_at(&detail, 2 * span).id, old_last);
        assert!(!detail.strips[&(2 * span)].colored);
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
        let first_ids: Vec<_> = detail.images().map(|(_, raster)| raster.image.id).collect();
        assert!(detail.update(&waveform, span / 2..3 * span + span / 2, frames, format));
        let ids: Vec<_> = detail.images().map(|(_, raster)| raster.image.id).collect();
        assert_eq!(&ids[..3], &first_ids);
        assert_eq!(ids.len(), 4);

        assert!(detail.update(&waveform, 9 * span..frames, frames, format));
        assert_eq!(detail.strips.len(), 3);
        assert!(
            detail
                .images()
                .all(|(range, raster)| range.start >= 9 * span && !ids.contains(&raster.image.id))
        );
        let old = image_at(&detail, 9 * span).id;
        let resized = Format {
            height: 128,
            ..format
        };
        assert!(detail.update(&waveform, 9 * span..frames, frames, resized));
        assert_ne!(image_at(&detail, 9 * span).id, old);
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
        let partial_edge = image_at(&detail, 0).id;

        waveform.append(&[[0; 4]; DETAIL_FRAMES]);
        assert!(detail.update(&waveform, 0..frames, frames, format));
        let complete_edge = image_at(&detail, 0).id;
        assert_ne!(complete_edge, partial_edge);
        let partial_tail = image_at(&detail, span).id;
        waveform.append(&vec![[0, 128, 255, 127]; span]);
        assert!(detail.update(&waveform, 0..frames, frames, format));
        assert_eq!(image_at(&detail, 0).id, complete_edge);
        assert_ne!(image_at(&detail, span).id, partial_tail);

        // A shorter duration drops the excess strip and truncates the last image.
        let corrected = span + span / 2;
        assert!(detail.update(&waveform, 0..frames, corrected, format));
        assert_eq!(detail.strips.len(), 2);
        assert_eq!(image_at(&detail, 0).id, complete_edge);
        assert_eq!(detail.strips[&span].prefix, corrected);
        let row =
            &image_at(&detail, span).as_bytes(0).expect("one frame")[4 * 512 * 32..][..4 * 512];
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
        assert_eq!(detail.images().count(), 2);

        let (data, bands) = waveform
            .read_detail(0..frames, 2 * BINS_PER_STRIP)
            .expect("published waveform");
        let reference = Format {
            stride: format.stride * 2,
            width: format.width * 2,
            ..format
        }
        .rasterize(&data, &bands, frames, 0)
        .expect("painted reference");
        let reference = reference.image.as_bytes(0).expect("one frame");
        for (range, strip) in detail.images() {
            let left = if range.start == 0 { 0 } else { 512 };
            let strip = strip.image.as_bytes(0).expect("one frame");
            for (y, row) in strip.as_chunks::<{ 4 * 512 }>().0.iter().enumerate() {
                let start = 4 * (y * 1024 + left);
                assert_eq!(row, &reference[start..start + row.len()]);
            }
        }
    }
}
