//! Artwork and display timing for the desktop boot screen.
use core::time::Duration;

#[cfg(all(feature = "splash-build", any(unix, windows)))]
pub mod build;

/// Minimum time on screen, measured from the first paint while the app loads.
pub const MIN_VISIBLE: Duration = Duration::from_secs(1);

/// A baked splash export with a little-endian width and height, followed by RGB runs.
#[derive(Clone, Copy, Debug)]
pub struct Artwork<'a>(&'a [u8]);

impl<'a> Artwork<'a> {
    /// Wrap bytes emitted by the splash builder.
    #[must_use]
    pub const fn baked(bytes: &'a [u8]) -> Self {
        Self(bytes)
    }

    /// Width and height at this backing scale.
    ///
    /// # Panics
    /// Panics if the supplied artwork has no complete header.
    #[must_use]
    pub const fn dimensions(self) -> (u16, u16) {
        let b = self.0;
        (
            u16::from_le_bytes([b[0], b[1]]),
            u16::from_le_bytes([b[2], b[3]]),
        )
    }

    /// Iterate over pixel counts and colors in row-major order.
    ///
    /// # Panics
    /// Panics if the supplied artwork has no complete header.
    pub fn runs(self) -> impl Iterator<Item = (usize, [u8; 3])> + 'a {
        self.0[4..]
            .as_chunks::<5>()
            .0
            .iter()
            .map(|&[lo, hi, r, g, b]| (usize::from(u16::from_le_bytes([lo, hi])), [r, g, b]))
    }
}
