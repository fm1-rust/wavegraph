#![no_std]
#![forbid(unsafe_code)]
#![doc = include_str!("../README.md")]

pub mod adsr;
pub mod linear;

/// Sample clock shared by envelopes with N key-down ramps, a hold, and a release.
/// The stage is an index into the key-down ramps followed by HOLD and RELEASE.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Cursor<const N: usize> {
    stage: usize,
    left: u32,
    level: f32,
}

impl<const N: usize> Cursor<N> {
    const HOLD: usize = N;
    const RELEASE: usize = N + 1;
    const IDLE: Self = Self {
        stage: Self::RELEASE,
        left: 0,
        level: 0.0,
    };

    fn gated(&self) -> bool {
        self.stage != Self::RELEASE
    }

    /// Move to the next key-down ramp or its final hold.
    fn next_stage(&mut self) -> bool {
        if self.stage >= Self::HOLD {
            return false;
        }
        self.stage = self.stage.wrapping_add(1);
        true
    }

    /// Interpolate interior samples and land exactly on the target at the endpoint.
    fn advance(&mut self, target: f32, interpolate: impl FnOnce(f32, u32) -> f32) {
        self.left = self.left.saturating_sub(1);
        self.level = if self.left == 0 {
            target
        } else {
            interpolate(self.level, self.left)
        };
    }
}
