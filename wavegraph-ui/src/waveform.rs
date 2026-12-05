//! Fixed-size oscilloscope sweeps and peak-preserving display columns.

/// Collects consecutive samples starting on a rising zero crossing. A signal
/// that never crosses zero starts a free-running sweep after four window lengths.
/// Feed the signal at its display sample rate and call [`Self::reset`] across gaps.
#[derive(Debug)]
pub struct TriggeredSweep<T, const N: usize> {
    samples: [T; N],
    filled: usize,
    waiting: usize,
    positive: bool,
}

impl<T: Copy + Ord + From<i8>, const N: usize> Default for TriggeredSweep<T, N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Copy + Ord + From<i8>, const N: usize> TriggeredSweep<T, N> {
    /// Start waiting for a trigger. A zero-length sweep never emits a window.
    #[must_use]
    pub fn new() -> Self {
        Self {
            samples: [T::from(0); N],
            filled: N,
            waiting: 0,
            positive: false,
        }
    }

    /// Discard any partial sweep and rearm the trigger.
    pub fn reset(&mut self) {
        self.filled = N;
        self.waiting = 0;
        self.positive = false;
    }

    /// Feed one signed sample. The borrowed window is ready on its last sample.
    #[allow(
        clippy::arithmetic_side_effects,
        reason = "filled advances only while below N"
    )]
    pub fn push(&mut self, sample: T) -> Option<&[T; N]> {
        if N == 0 {
            return None;
        }
        let positive = sample > T::from(0);
        let rising = !self.positive && positive;
        self.positive = positive;
        if self.filled == N {
            self.waiting = self.waiting.saturating_add(1);
            if !rising && self.waiting < N.saturating_mul(4) {
                return None;
            }
            self.waiting = 0;
            self.filled = 0;
        }
        self.samples[self.filled] = sample;
        self.filled += 1;
        (self.filled == N).then_some(&self.samples)
    }
}

/// Return the minimum and maximum of each consecutive group of samples.
/// Each output covers the interval between adjacent pixel boundaries on a
/// linear time axis. Requesting extra columns yields one pair per sample.
/// An empty input or zero columns yields an empty iterator.
#[allow(
    clippy::arithmetic_side_effects,
    reason = "The divisor is nonzero and the phase stays below it"
)]
pub fn waveform_columns<T: Copy + Ord>(
    mut samples: &[T],
    max_columns: usize,
) -> impl ExactSizeIterator<Item = (T, T)> + '_ {
    let columns = max_columns.min(samples.len());
    let divisor = columns.max(1);
    let width = samples.len() / divisor;
    let remainder = samples.len() % divisor;
    let mut phase = 0;
    (0..columns).map(move |_| {
        // Carry the fractional part of the width without multiplying sample
        // indices by the column count or accumulating rounding error.
        let extra = phase >= divisor - remainder;
        if extra {
            phase -= divisor - remainder;
        } else {
            phase += remainder;
        }
        let (bucket, rest) = samples.split_at(width + usize::from(extra));
        samples = rest;
        let first = bucket[0]; // width is at least one for every yielded column
        bucket[1..]
            .iter()
            .fold((first, first), |(lo, hi), &v| (lo.min(v), hi.max(v)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rearms_after_a_complete_sweep_and_discards_partial_windows_on_reset() {
        let mut sweep = TriggeredSweep::<i16, 3>::new();
        for sample in [-3, 0, 2, 9] {
            assert!(sweep.push(sample).is_none());
        }
        assert_eq!(sweep.push(-4), Some(&[2, 9, -4]));
        assert!(sweep.push(7).is_none());
        sweep.reset();
        for sample in [-3, 1, -1] {
            assert!(sweep.push(sample).is_none());
        }
        assert_eq!(sweep.push(2), Some(&[1, -1, 2]));
    }

    #[test]
    fn silence_and_dc_free_run() {
        for level in [-3_i8, 0] {
            let mut sweep = TriggeredSweep::<i8, 2>::new();
            for _ in 0..8 {
                assert!(sweep.push(level).is_none());
            }
            assert_eq!(sweep.push(level), Some(&[level; 2]));
        }
        assert!(TriggeredSweep::<i8, 0>::new().push(1).is_none());
    }

    #[test]
    fn columns_cover_the_last_sample_and_preserve_single_sample_peaks() {
        let input = [0, 12, 0, -28, 0, 0, 0, -3, 99, 0, -71];
        let mut cols = waveform_columns(&input, 4);
        assert_eq!(cols.len(), 4);
        assert_eq!(cols.next(), Some((0, 12)));
        assert_eq!(cols.next(), Some((-28, 0)));
        assert_eq!(cols.next(), Some((-3, 0)));
        assert_eq!(cols.next(), Some((-71, 99)));
        assert_eq!(cols.next(), None);
        assert!(waveform_columns(&[1, 2], 5).eq([(1, 1), (2, 2)]));
        assert_eq!(waveform_columns(&input, 0).len(), 0);
        assert_eq!(waveform_columns::<i8>(&[], 8).len(), 0);
    }
}
