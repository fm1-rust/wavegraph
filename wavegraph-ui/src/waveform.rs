//! Fixed-size, triggered oscilloscope sweeps.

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
}
