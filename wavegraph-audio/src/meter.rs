//! Signal measurements independent of the device, graph, or UI that uses them.

/// Absolute sample peak, normalized to digital full scale. Values above unity
/// retain accumulator headroom instead of being clipped to the meter scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PeakLevel {
    /// A single signal bus.
    Mono(f32),
    /// The left and right output channels, measured independently.
    Stereo([f32; 2]),
}

impl PeakLevel {
    /// Normalize a Q23 magnitude, including the negative full-scale rail.
    #[must_use]
    #[allow(
        clippy::cast_precision_loss,
        reason = "A floating-point display meter can represent Q23 and rounded headroom."
    )]
    pub fn q23(magnitude: u32) -> f32 {
        magnitude as f32 / 8_388_608.0
    }

    /// The greatest channel peak, including for a mono bus.
    #[must_use]
    pub fn maximum(self) -> f32 {
        match self {
            Self::Mono(peak) => peak,
            Self::Stereo([left, right]) => left.max(right),
        }
    }
}

/// Fraction of the uncompressed gain removed by a dynamics processor.
/// Zero is unity relative to its uncompressed path; one is complete attenuation.
/// Excludes makeup/output gain. For multiband dynamics the producer identifies
/// the measured band.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GainReduction(
    /// Linear fraction removed, from zero to one.
    pub f32,
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn q23_peaks_keep_full_scale_and_headroom() {
        assert_eq!(PeakLevel::q23(1 << 23), 1.0);
        assert_eq!(PeakLevel::q23(1 << 24), 2.0);
        assert_eq!(PeakLevel::Stereo([0.25, 0.5]).maximum(), 0.5);
    }
}
