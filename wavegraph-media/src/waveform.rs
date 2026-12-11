//! Incremental minimum/maximum waveform analysis.

use core::num::NonZeroUsize;

#[cfg(feature = "alloc")]
mod pyramid;
#[cfg(feature = "alloc")]
pub use pyramid::{PeakPyramid, PeakWindow};
#[cfg(feature = "std")]
mod shared;
#[cfg(feature = "std")]
mod spectrum;
#[cfg(feature = "std")]
pub use shared::Waveform;

/// Minimum and maximum PCM16 sample over a time bin, across all channels.
pub type Peak = (i16, i16);
/// Default number of frames per finest-resolution bin.
pub const DETAIL_FRAMES: usize = 128;

fn merge(a: Peak, b: Peak) -> Peak {
    (a.0.min(b.0), a.1.max(b.1))
}

/// Allocation-free analyzer for one resolution of waveform peaks.
///
/// Each call consumes one complete frame. The host can pause at any frame,
/// choose the number of frames processed per scheduling step, and write
/// completed peaks to a fixed buffer, ring buffer, or other component storage.
/// An incomplete bin is retained across calls and can be inspected while
/// analysis continues.
#[derive(Clone, Copy, Debug)]
pub struct PeakAccumulator {
    frames_per_peak: NonZeroUsize,
    pending: usize,
    peak: Option<Peak>,
}

impl PeakAccumulator {
    /// Start a new analysis at the given nonzero resolution.
    #[must_use]
    pub const fn new(frames_per_peak: NonZeroUsize) -> Self {
        Self {
            frames_per_peak,
            pending: 0,
            peak: None,
        }
    }

    /// Number of frames represented by a full bin.
    #[must_use]
    pub const fn frames_per_peak(&self) -> NonZeroUsize {
        self.frames_per_peak
    }

    /// Consume a mono or multichannel PCM16 frame, returning a completed bin.
    /// An empty frame is ignored. All frames in a stream must have the same
    /// channel layout.
    pub fn push_frame(&mut self, samples: &[i16]) -> Option<Peak> {
        let (&first, rest) = samples.split_first()?;
        let peak = rest.iter().fold((first, first), |peak, &sample| {
            merge(peak, (sample, sample))
        });
        self.peak = Some(self.peak.map_or(peak, |previous| merge(previous, peak)));
        self.pending = self.pending.saturating_add(1);
        if self.pending == self.frames_per_peak.get() {
            self.finish()
        } else {
            None
        }
    }

    /// Consume one interleaved stereo PCM16LE frame.
    pub fn push_stereo_pcm16le(&mut self, [a, b, c, d]: [u8; 4]) -> Option<Peak> {
        self.push_frame(&[i16::from_le_bytes([a, b]), i16::from_le_bytes([c, d])])
    }

    /// Peek at the current incomplete bin without discarding it.
    #[must_use]
    pub const fn partial(&self) -> Option<Peak> {
        self.peak
    }

    /// Take the final short bin, if any, and reset the accumulator.
    /// Call only at the end of a clip (or to start a new bin explicitly).
    pub fn finish(&mut self) -> Option<Peak> {
        self.pending = 0;
        self.peak.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analysis_can_pause_at_arbitrary_frames_with_fixed_storage() {
        let mut accumulator = PeakAccumulator::new(NonZeroUsize::new(3).expect("nonzero"));
        let mut peaks = [(0, 0); 3];
        let mut count = 0_usize;
        let frames = [
            [-4, 9],
            [3, -12],
            [17, 1],
            [-1, -2],
            [6, 7],
            [8, -9],
            [2, 4],
        ];
        // A scheduler can give the analyzer a different budget on each wake.
        for chunk in [&frames[..2], &frames[2..6], &frames[6..]] {
            for frame in chunk {
                if let Some(peak) = accumulator.push_frame(frame) {
                    peaks[count] = peak;
                    count = count.saturating_add(1);
                }
            }
        }
        peaks[count] = accumulator.finish().expect("short final bin");
        assert_eq!(peaks, [(-12, 17), (-9, 8), (2, 4)]);
        assert_eq!(accumulator.finish(), None);
    }

    #[test]
    fn mono_and_stereo_preserve_transients_and_partial_bins() {
        let mut accumulator = PeakAccumulator::new(NonZeroUsize::new(2).expect("nonzero"));
        assert_eq!(accumulator.push_frame(&[-12]), None);
        assert_eq!(accumulator.partial(), Some((-12, -12)));
        assert_eq!(accumulator.push_frame(&[7]), Some((-12, 7)));
        assert_eq!(accumulator.partial(), None);
        assert_eq!(accumulator.push_stereo_pcm16le([0, 128, 255, 127]), None);
        assert_eq!(accumulator.finish(), Some((i16::MIN, i16::MAX)));
    }
}
