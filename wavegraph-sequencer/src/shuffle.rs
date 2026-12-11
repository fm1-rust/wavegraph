//! Sixteenth-note shuffle against a straight transport and arrangement clock.
use crate::Clock;

/// Lengthen the first sixteenth of each eighth and shorten the second equally.
/// At 0 the pair is straight; at 100 the off-sixteenth lands on the final
/// triplet subdivision. All intervening clip ticks follow the same piecewise
/// linear map, preserving the order of note, release, and controller events.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Shuffle(u8);

impl Shuffle {
    /// Maximum amount, giving a 2:1 long/short ratio.
    pub const MAX: u8 = 100;

    /// Construct from a percentage of the distance from straight to triplet feel.
    #[must_use]
    pub const fn new(amount: u8) -> Option<Self> {
        if amount <= Self::MAX {
            Some(Self(amount))
        } else {
            None
        }
    }

    /// Percentage of the distance from straight to triplet feel.
    #[must_use]
    pub const fn amount(self) -> u8 {
        self.0
    }

    /// Frames until a clip tick in the current eighth, from the audio clock's
    /// present fractional phase. Both tick indices count from zero within that
    /// eighth. Returns zero for a due tick, or `None` when the next straight
    /// clock tick must be consumed first. The host latches the amount at each
    /// eighth boundary so moving the control cannot repeat or skip a tick.
    #[must_use]
    #[allow(
        clippy::arithmetic_side_effects,
        reason = "The offset is bounded by 16 ticks and the phase by a 32-bit clock threshold."
    )]
    pub fn frames_until(self, clock: &Clock, straight_tick: u8, clip_tick: u8) -> Option<usize> {
        if straight_tick >= 16 || clip_tick >= 16 {
            return None;
        }
        // At full shuffle the middle tick (8) is delayed by 8/3 ticks.
        // Zero offset at both ends keeps eighths and the downbeat in place.
        let delay = u32::from(clip_tick.min(16 - clip_tick)) * u32::from(self.0);
        let position = u32::from(clip_tick) * 300 + delay;
        let elapsed = u32::from(straight_tick) * 300;
        let remaining = position.saturating_sub(elapsed);
        if remaining >= 300 {
            return None;
        }
        let (phase, threshold) = clock.phase();
        let target = (u64::from(threshold) * u64::from(remaining)).div_ceil(300);
        let target = u32::try_from(target).ok()?;
        usize::try_from(target.saturating_sub(phase).div_ceil(clock.increment())).ok()
    }
}

#[cfg(test)]
#[allow(clippy::arithmetic_side_effects, reason = "Bounded test timestamps.")]
mod tests {
    use super::*;

    #[test]
    fn every_clip_tick_matches_the_sample_time_of_its_shuffled_position() {
        for (rate, den, bpm) in [(44_100, 1, 122), (24_000_000, 544, 137), (1000, 1, 300)] {
            for amount in [0, 1, 50, 99, 100] {
                let shuffle = Shuffle::new(amount).expect("valid shuffle");
                let mut clock = Clock::new(rate, den);
                clock.set_tempo(bpm);
                let mut next = 0u8;
                let mut straight = 0u8;
                let mut frame = 0u64;
                while next < 16 {
                    if clock.take_tick() {
                        straight += 1;
                    }
                    let wait = shuffle.frames_until(&clock, straight - 1, next);
                    if wait == Some(0) {
                        let i = u64::from(next);
                        let pos = i * 300 + i.min(16 - i) * u64::from(amount);
                        let reference = (pos * u64::from(rate) * 60)
                            .div_ceil(u64::from(den) * u64::from(bpm) * 32 * 300);
                        assert_eq!(frame, reference);
                        next += 1;
                    } else {
                        frame += clock.advance(wait.unwrap_or(257).min(257)) as u64;
                    }
                }
            }
        }
    }
}
