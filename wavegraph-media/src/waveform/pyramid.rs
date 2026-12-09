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
        let mut first = base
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
        self.frames = self.frames.saturating_add(pcm.len());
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
