//! Allocation-backed multiresolution peak storage; no synchronization needed.

use super::{DETAIL_FRAMES, Peak, PeakAccumulator, merge};
use alloc::vec::Vec;
use core::{num::NonZeroUsize, ops::Range};

/// A copied window of the analyzed waveform at a selected resolution.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PeakWindow {
    /// Frame index of the first bin.
    pub first_frame: usize,
    /// Number of frames per bin, except for a possibly short final bin.
    pub frames_per_peak: usize,
    /// Length of the analyzed prefix in frames.
    pub analyzed_frames: usize,
    /// Minimum/maximum pairs in time order.
    pub peaks: Vec<Peak>,
}

impl PeakWindow {
    /// Exclusive end of the last returned bin, including a short partial bin.
    #[must_use]
    pub fn end_frame(&self) -> usize {
        self.first_frame
            .saturating_add(self.peaks.len().saturating_mul(self.frames_per_peak))
            .min(self.analyzed_frames)
    }
}

/// A progressively populated peak pyramid with a possibly incomplete last bin.
#[derive(Debug)]
pub struct PeakPyramid {
    levels: Vec<Vec<Peak>>,
    accumulator: PeakAccumulator,
    frames: usize,
}

impl Default for PeakPyramid {
    fn default() -> Self {
        Self::new(NonZeroUsize::new(DETAIL_FRAMES).expect("nonzero detail resolution"))
    }
}

impl PeakPyramid {
    /// Restore the finest bins and reconstruct the coarser resolutions. A
    /// partially filled final bin can subsequently receive more PCM frames.
    #[must_use]
    pub fn from_peaks(
        frames_per_peak: NonZeroUsize,
        frames: usize,
        peaks: Vec<Peak>,
    ) -> Option<Self> {
        if peaks.len() != frames.div_ceil(frames_per_peak.get()) || peaks.iter().any(|p| p.0 > p.1)
        {
            return None;
        }
        let mut pyramid = Self::new(frames_per_peak);
        if !peaks.is_empty() {
            pyramid.frames = frames;
            pyramid.accumulator.pending = frames % frames_per_peak;
            if pyramid.accumulator.pending != 0 {
                pyramid.accumulator.peak = peaks.last().copied();
            }
            pyramid.levels.push(peaks);
            pyramid.update_parents(0);
        }
        Some(pyramid)
    }

    /// Create an empty pyramid with the chosen finest resolution.
    #[must_use]
    pub const fn new(frames_per_peak: NonZeroUsize) -> Self {
        Self {
            levels: Vec::new(),
            accumulator: PeakAccumulator::new(frames_per_peak),
            frames: 0,
        }
    }

    /// Number of analyzed frames, including the current partial bin.
    #[must_use]
    pub const fn frames(&self) -> usize {
        self.frames
    }

    #[cfg(feature = "std")]
    pub(super) const fn resolution(&self) -> usize {
        self.accumulator.frames_per_peak().get()
    }

    /// Append complete stereo frames. Chunk boundaries need not align to bins.
    /// Only the changed suffix at each resolution is updated.
    pub fn append(&mut self, pcm: &[[u8; 4]]) {
        if pcm.is_empty() {
            return;
        }
        if self.levels.is_empty() {
            self.levels.push(Vec::new());
        }
        let base = &mut self.levels[0];
        let first = base
            .len()
            .saturating_sub(if self.accumulator.partial().is_some() {
                1
            } else {
                0
            });
        base.truncate(first);
        base.extend(
            pcm.iter()
                .filter_map(|&frame| self.accumulator.push_stereo_pcm16le(frame)),
        );
        base.extend(self.accumulator.partial());

        self.update_parents(first);
        self.frames = self.frames.saturating_add(pcm.len());
    }

    fn update_parents(&mut self, mut first: usize) {
        let mut level = 0;
        while self.levels[level].len() > 1 {
            let next = level.saturating_add(1);
            if self.levels.len() == next {
                self.levels.push(Vec::new());
            }
            let (children, parents) = self.levels.split_at_mut(next);
            let parent = &mut parents[0];
            first /= 2;
            parent.truncate(first);
            parent.extend(
                children[level][first.saturating_mul(2)..]
                    .chunks(2)
                    .map(|pair| pair.get(1).map_or(pair[0], |&b| merge(pair[0], b))),
            );
            level = next;
        }
    }

    /// Copy the analyzed part of a range at a resolution suitable for `columns`.
    #[must_use]
    pub fn read(&self, range: Range<usize>, columns: usize) -> Option<PeakWindow> {
        if columns == 0 {
            return None;
        }
        let mut level = 0;
        let mut stride = self.accumulator.frames_per_peak().get();
        let desired = range.len().div_ceil(columns);
        while stride < desired && level < self.levels.len().saturating_sub(1) {
            stride = stride.saturating_mul(2);
            level = level.saturating_add(1);
        }
        let bins = self.levels.get(level)?;
        let first = range.start.checked_div(stride)?.min(bins.len());
        let last = range.end.div_ceil(stride).min(bins.len()).max(first);
        Some(PeakWindow {
            first_frame: first.saturating_mul(stride),
            frames_per_peak: stride,
            analyzed_frames: self.frames,
            peaks: bins[first..last].to_vec(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restored_partial_bin_accepts_more_frames() {
        let stride = NonZeroUsize::new(4).expect("nonzero");
        let mut reference = PeakPyramid::new(stride);
        reference.append(&[[0, 1, 0, 2]; 5]);
        let base = reference.read(0..5, 5).expect("base").peaks;
        let mut restored = PeakPyramid::from_peaks(stride, 5, base).expect("valid bins");
        let suffix = [[0, 255, 0, 3]; 4];
        reference.append(&suffix);
        restored.append(&suffix);
        for columns in [1, 2, 9] {
            assert_eq!(restored.read(0..9, columns), reference.read(0..9, columns));
        }
        assert!(PeakPyramid::from_peaks(stride, 5, alloc::vec![(0, 1)]).is_none());
        assert!(PeakPyramid::from_peaks(stride, 4, alloc::vec![(2, 1)]).is_none());
    }

    #[test]
    fn arbitrary_chunking_matches_one_pass_at_every_resolution() {
        let mut pcm = [[0; 4]; 33];
        pcm[2] = [0, 128, 0, 0];
        pcm[4] = [0, 0, 255, 127];
        pcm[32] = [0, 1, 0, 0];
        let resolution = NonZeroUsize::new(4).expect("nonzero");
        let mut whole = PeakPyramid::new(resolution);
        whole.append(&pcm);
        let mut streamed = PeakPyramid::new(resolution);
        for chunk in pcm.chunks(3) {
            streamed.append(chunk);
            assert_eq!(
                streamed.read(0..64, 64).expect("prefix").analyzed_frames,
                streamed.frames()
            );
        }
        for columns in [1, 2, 3, 8, 16, 64] {
            assert_eq!(whole.read(0..64, columns), streamed.read(0..64, columns));
        }
        let detail = streamed.read(0..33, 64).expect("detail");
        assert_eq!(detail.peaks[0], (i16::MIN, 0));
        assert_eq!(detail.peaks[1], (0, i16::MAX));
        assert_eq!(detail.peaks.last(), Some(&(0, 256)));
        assert_eq!(detail.analyzed_frames, 33);
    }
}
