//! User-controlled folding of the four effects shelves. Window size only changes zoom.
use super::layout::{FULL_RACK_HEIGHT, FX_HEIGHT};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RackView {
    pub(crate) fx_folded: [bool; 4],
}

impl Default for RackView {
    fn default() -> Self {
        Self {
            fx_folded: [true; 4],
        }
    }
}

impl RackView {
    #[cfg(test)]
    pub(crate) const FULL: Self = Self {
        fx_folded: [false; 4],
    };

    pub(crate) fn height(self) -> f32 {
        FULL_RACK_HEIGHT
            - f32::from(FX_HEIGHT) * self.fx_folded.iter().filter(|&&f| f).count() as f32
    }
}
