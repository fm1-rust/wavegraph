//! Piecewise linear envelopes with a held final level and a release to zero.

use crate::Cursor;

/// A linear ramp to a target level over a whole number of samples.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Segment {
    /// Duration in frames. Zero applies the target immediately on entry.
    pub frames: u32,
    /// Level at the end of the ramp.
    pub target: f32,
}

/// A contour shared by voices. Each voice latches a segment when it enters it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Timing<const N: usize> {
    /// Ramps played in order from key-down. The last target holds until release.
    pub stages: [Segment; N],
    /// Duration of the ramp from the current level to silence on key-up.
    pub release_frames: u32,
}

impl Timing<3> {
    /// Prepare an Alpha Juno / MKS-50 contour from four panel times and three
    /// levels. Controls clamp to 127. WaveGraph approximates the panel time law
    /// with a cubic from zero to eight seconds, rounded to the nearest frame.
    /// A nonpositive or nonfinite sample period makes all stages instantaneous.
    #[must_use]
    pub fn mks50(times: [u8; 4], levels: [u8; 3], sample_period: f32) -> Self {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let frames = if sample_period > 0.0 && sample_period.is_finite() {
            times.map(|t| {
                let x = f32::from(t.min(127)) / 127.0;
                (8.0 * x * x * x / sample_period + 0.5) as u32
            })
        } else {
            [0; 4]
        };
        Self {
            stages: core::array::from_fn(|i| Segment {
                frames: frames[i],
                target: f32::from(levels[i].min(127)) / 127.0,
            }),
            release_frames: frames[3],
        }
    }
}

/// Per-voice state for `N` key-down ramps. Its size is independent of `N`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Envelope<const N: usize> {
    cursor: Cursor<N>,
    target: f32,
    delta: f32,
}

impl<const N: usize> Envelope<N> {
    /// A released voice at silence.
    pub const IDLE: Self = Self {
        cursor: Cursor::IDLE,
        target: 0.0,
        delta: 0.0,
    };

    /// Current level without advancing the clock.
    #[must_use]
    pub const fn level(&self) -> f32 {
        self.cursor.level
    }

    /// Whether the key is held, including during a ramp or a silent hold.
    #[must_use]
    pub fn is_gated(&self) -> bool {
        self.cursor.gated()
    }

    /// Whether the entire release has elapsed and the voice can be reclaimed.
    #[must_use]
    pub fn is_idle(&self) -> bool {
        !self.is_gated() && self.cursor.left == 0
    }

    /// The latched level once all key-down ramps have finished.
    #[must_use]
    pub fn held_level(&self) -> Option<f32> {
        (self.cursor.stage == Cursor::<N>::HOLD).then_some(self.level())
    }

    /// Restart the contour from zero, even during a held note or a release.
    pub fn strike(&mut self, timing: &Timing<N>) {
        *self = Self::IDLE;
        self.cursor.stage = 0;
        self.enter(timing);
    }

    /// Release from the current level. Repeated key-ups leave the tail alone.
    pub fn release(&mut self, timing: &Timing<N>) {
        if self.is_gated() {
            self.cursor.stage = Cursor::<N>::RELEASE;
            self.enter(timing);
        }
    }

    /// Advance one frame. Any zero-length stages after this endpoint also
    /// take effect before the sample is returned.
    pub fn advance(&mut self, timing: &Timing<N>) -> f32 {
        if self.cursor.left != 0 {
            self.cursor
                .advance(self.target, |level, _| level + self.delta);
            if self.cursor.left == 0 && self.cursor.next_stage() {
                self.enter(timing);
            }
        }
        self.level()
    }

    #[allow(clippy::cast_precision_loss, reason = "Linear ramps use f32 levels.")]
    fn enter(&mut self, timing: &Timing<N>) {
        loop {
            let segment = match timing.stages.get(self.cursor.stage) {
                Some(&segment) => segment,
                None if !self.is_gated() => Segment {
                    frames: timing.release_frames,
                    target: 0.0,
                },
                None => return, // Hold the last level.
            };
            self.cursor.left = segment.frames;
            self.target = segment.target;
            if segment.frames != 0 {
                self.delta = (segment.target - self.level()) / segment.frames as f32;
                return;
            }
            self.cursor.level = segment.target;
            if !self.cursor.next_stage() {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valley_then_second_peak_holds_until_key_up() {
        let t = Timing {
            stages: [1.0, 0.25, 0.75].map(|target| Segment { frames: 2, target }),
            release_frames: 2,
        };
        let mut env = Envelope::IDLE;
        env.strike(&t);
        for expected in [0.5, 1.0, 0.625, 0.25, 0.5, 0.75, 0.75] {
            assert_eq!(env.advance(&t), expected);
        }
        env.release(&t);
        assert_eq!(env.advance(&t), 0.375);
        assert_eq!(env.advance(&t), 0.0);
        assert!(env.is_idle());
    }

    #[test]
    fn early_key_up_and_zero_length_segments() {
        let t = Timing {
            stages: [
                Segment {
                    frames: 0,
                    target: 1.0,
                },
                Segment {
                    frames: 0,
                    target: 0.0,
                },
                Segment {
                    frames: 4,
                    target: 1.0,
                },
            ],
            release_frames: 2,
        };
        let mut env = Envelope::IDLE;
        env.strike(&t);
        assert_eq!(env.advance(&t), 0.25);
        env.release(&t);
        assert_eq!(env.advance(&t), 0.125);
        env.release(&t);
        assert_eq!(env.advance(&t), 0.0);
        assert!(env.is_idle());
    }

    #[test]
    fn edits_latch_on_entry_including_at_an_instantaneous_boundary() {
        let mut t = Timing {
            stages: [Segment {
                frames: 4,
                target: 1.0,
            }; 2],
            release_frames: 2,
        };
        let mut env = Envelope::IDLE;
        env.strike(&t);
        assert_eq!(env.advance(&t), 0.25);
        t.stages[0] = Segment {
            frames: 2,
            target: 0.25,
        };
        t.stages[1] = Segment {
            frames: 0,
            target: 0.75,
        };
        assert_eq!(env.advance(&t), 0.5);
        assert_eq!(env.advance(&t), 0.75);
        assert_eq!(env.held_level(), None);
        assert_eq!(env.advance(&t), 0.75);
        t.stages[1].target = 0.0;
        assert_eq!(env.advance(&t), 0.75);
        assert_eq!(env.held_level(), Some(0.75));
        env.release(&t);
        assert_eq!(env.advance(&t), 0.375);
        env.strike(&t);
        assert_eq!(env.advance(&t), 0.125);
        t.release_frames = 0;
        env.release(&t);
        assert!(env.is_idle());
    }

    #[test]
    fn empty_contour_holds_silence_until_its_release_finishes() {
        let t = Timing {
            stages: [],
            release_frames: 2,
        };
        let mut env = Envelope::IDLE;
        env.strike(&t);
        assert_eq!(env.held_level(), Some(0.0));
        env.release(&t);
        assert_eq!(env.advance(&t), 0.0);
        assert!(!env.is_idle());
        assert_eq!(env.advance(&t), 0.0);
        assert!(env.is_idle());
    }

    #[test]
    fn mks50_converts_panel_times_and_clamps_levels() {
        let t = Timing::mks50([20, 29, 49, 255], [24, 127, 255], 0.001);
        assert_eq!(t.stages.map(|s| s.frames), [31, 95, 459]);
        assert_eq!(t.stages.map(|s| s.target), [24.0 / 127.0, 1.0, 1.0]);
        assert_eq!(t.release_frames, 8_000);
    }
}
