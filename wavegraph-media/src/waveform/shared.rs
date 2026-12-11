//! Concurrent desktop publication of waveform components.

use super::{PeakPyramid, PeakWindow, spectrum};
use crate::Analyzer;
use alloc::sync::Arc;
use core::{
    ops::Range,
    sync::atomic::{AtomicUsize, Ordering},
};
use std::sync::RwLock;

/// A waveform component published incrementally by an analysis worker.
/// The host owns its association with a clip revision. Readers can retain
/// this component without keeping the clip or its analysis job alive.
#[derive(Debug, Default)]
pub struct Waveform {
    data: RwLock<Data>,
    frames: AtomicUsize,
    band_frames: AtomicUsize,
}

#[derive(Debug)]
enum Append {
    PeaksAndBands(spectrum::BandAnalyzer),
    Bands(spectrum::BandAnalyzer),
    Peaks,
}

#[derive(Debug)]
struct Data {
    peaks: PeakPyramid,
    bands: spectrum::Bands,
    append: Append,
}

impl Default for Data {
    fn default() -> Self {
        Self {
            peaks: PeakPyramid::default(),
            bands: spectrum::Bands::default(),
            append: Append::PeaksAndBands(spectrum::BandAnalyzer::default()),
        }
    }
}

impl Waveform {
    /// Publish all resolutions of a restored recording in one operation.
    ///
    /// # Panics
    ///
    /// Panics if a previous publisher panicked while holding the write lock.
    pub fn replace(&self, pyramid: PeakPyramid) {
        self.replace_complete(pyramid, Vec::new());
    }

    /// Install a completed 128-frame-resolution analysis. An empty band
    /// array denotes an older, peak-only analysis. Appending to restored
    /// data preserves peak analysis and discards the completed band data,
    /// since the filters' running states are available only during analysis.
    ///
    /// # Panics
    /// Panics if a previous publisher panicked while holding the write lock,
    /// or if supplied band data do not match the recording's frame count and
    /// 128-frame finest resolution.
    pub fn replace_complete(&self, pyramid: PeakPyramid, bands: Vec<[u16; 3]>) {
        let frames = pyramid.frames();
        assert!(
            bands.is_empty()
                || (pyramid.resolution() == super::DETAIL_FRAMES
                    && bands.len() == frames.div_ceil(super::DETAIL_FRAMES))
        );
        let band_frames = if bands.is_empty() { 0 } else { frames };
        let mut bands = spectrum::Bands::from_bins(bands);
        bands.index_complete(frames);
        self.install(
            Data {
                peaks: pyramid,
                bands,
                append: Append::Peaks,
            },
            band_frames,
        );
    }

    /// Publish the complete geometry from a legacy cache immediately. The
    /// analyzer will fill in its missing bands from consecutive decoded PCM.
    ///
    /// # Panics
    /// Panics for a nonstandard resolution or a poisoned publication lock.
    pub fn restore_for_band_analysis(&self, pyramid: PeakPyramid) {
        assert_eq!(pyramid.resolution(), super::DETAIL_FRAMES);
        self.install(
            Data {
                peaks: pyramid,
                bands: spectrum::Bands::default(),
                append: Append::Bands(spectrum::BandAnalyzer::default()),
            },
            0,
        );
    }

    fn install(&self, data: Data, band_frames: usize) {
        let mut current = self.data.write().expect("single waveform publisher");
        let frames = data.peaks.frames();
        *current = data;
        self.band_frames.store(band_frames, Ordering::Release);
        self.frames.store(frames, Ordering::Release);
    }

    /// Number of analyzed frames. Does not acquire a lock.
    #[must_use]
    pub fn frames(&self) -> usize {
        self.frames.load(Ordering::Acquire)
    }

    /// Copy screen-resolution bins without waiting on the publisher.
    #[must_use]
    pub fn read(&self, range: Range<usize>, columns: usize) -> Option<PeakWindow> {
        self.data.try_read().ok()?.peaks.read(range, columns)
    }

    /// Length of the analyzed spectral prefix. It can trail restored geometry
    /// while a legacy peak-only cache is upgraded.
    #[must_use]
    pub fn band_frames(&self) -> usize {
        self.band_frames.load(Ordering::Acquire)
    }

    /// Read matching peaks and mean absolute bass, midrange, and treble
    /// amplitudes in PCM16 units without blocking the caller. The crossovers
    /// are 220 Hz and 2,500 Hz at the loader's normalized [`crate::SAMPLE_RATE`].
    /// Channels contribute independently. The band array is empty until
    /// spectral analysis covers all returned peak bins.
    #[must_use]
    pub fn read_detail(
        &self,
        range: Range<usize>,
        columns: usize,
    ) -> Option<(PeakWindow, Vec<[u16; 3]>)> {
        let data = self.data.try_read().ok()?;
        let peaks = data.peaks.read(range, columns)?;
        let bands = if peaks.end_frame() <= self.band_frames.load(Ordering::Relaxed) {
            data.bands.window(&peaks)
        } else {
            Vec::new()
        };
        Some((peaks, bands))
    }

    /// Publish the next consecutive frames. One worker should own the pass.
    ///
    /// # Panics
    /// Panics if a previous publisher panicked while holding the write lock.
    pub fn append(&self, pcm: &[[u8; 4]]) {
        if pcm.is_empty() {
            return;
        }
        let mut data = self.data.write().expect("single waveform publisher");
        let Data {
            peaks,
            bands,
            append,
        } = &mut *data;
        if !matches!(append, Append::Bands(_)) {
            peaks.append(pcm);
        }
        let band_frames = match append {
            Append::PeaksAndBands(analyzer) | Append::Bands(analyzer) => {
                analyzer.append(pcm, &mut bands.bins);
                let frames = self
                    .band_frames
                    .load(Ordering::Relaxed)
                    .saturating_add(pcm.len());
                bands.index_complete(frames);
                frames
            }
            Append::Peaks => {
                *bands = spectrum::Bands::default();
                0
            }
        };
        self.band_frames.store(band_frames, Ordering::Release);
        self.frames.store(peaks.frames(), Ordering::Release);
    }
}

impl Analyzer for Arc<Waveform> {
    fn process(&mut self, pcm: &[u8]) {
        let (frames, tail) = pcm.as_chunks::<4>();
        assert!(
            tail.is_empty(),
            "analysis input must contain complete stereo frames"
        );
        self.append(frames);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::waveform::DETAIL_FRAMES;

    #[test]
    fn legacy_peaks_stay_visible_while_spectral_bins_arrive() {
        let pcm = [[9, 25, 4, 30]; DETAIL_FRAMES * 3 + 1];
        let fresh = Waveform::default();
        fresh.append(&pcm);
        let mut peaks = PeakPyramid::default();
        peaks.append(&pcm);
        let upgraded = Waveform::default();
        upgraded.restore_for_band_analysis(peaks);
        assert_eq!(upgraded.frames(), pcm.len());
        assert_eq!(upgraded.band_frames(), 0);
        upgraded.append(&pcm[..DETAIL_FRAMES]);
        let (_, covered) = upgraded
            .read_detail(0..DETAIL_FRAMES, 1)
            .expect("colored first bin");
        assert_eq!(covered.len(), 1);
        let (geometry, bands) = upgraded
            .read_detail(0..pcm.len(), 8)
            .expect("warm geometry");
        assert_eq!(geometry, fresh.read(0..pcm.len(), 8).expect("peaks"));
        assert!(bands.is_empty());
        upgraded.append(&pcm[DETAIL_FRAMES..]);
        assert_eq!(upgraded.band_frames(), pcm.len());
        assert_eq!(
            upgraded.read_detail(0..pcm.len(), 8),
            fresh.read_detail(0..pcm.len(), 8)
        );
    }
}
