//! Predominant major or minor key of a stereo recording.
//!
//! The detector folds spectral peaks across octaves. Each tonal window has a
//! bounded vote to limit the influence of loud kicks and percussive intros.
//! The same fixed workspace serves a file decoder and a live PCM source.

mod spectrum;

use crate::{Analyzer, FRAME_BYTES, SAMPLE_RATE};
use spectrum::Spectrum;

/// Tonal mode represented on the Camelot wheel.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mode {
    /// Major (outer ring, B).
    Major,
    /// Minor (inner ring, A).
    Minor,
}

/// A chromatic tonic and a mode, independent of display notation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Key {
    tonic: u8,
    mode: Mode,
}

impl Key {
    /// Construct a key from a pitch class (C = 0 through B = 11) and mode.
    #[must_use]
    pub const fn new(tonic: u8, mode: Mode) -> Option<Self> {
        if tonic < 12 {
            Some(Self { tonic, mode })
        } else {
            None
        }
    }

    /// Chromatic pitch class, counting semitones from C.
    #[must_use]
    pub const fn tonic(self) -> u8 {
        self.tonic
    }

    /// Major or minor.
    #[must_use]
    pub const fn mode(self) -> Mode {
        self.mode
    }

    /// Camelot label in static storage, e.g. `8A` for A minor.
    #[must_use]
    pub const fn camelot(self) -> &'static str {
        let ring = match self.mode {
            Mode::Major => &[
                "8B", "3B", "10B", "5B", "12B", "7B", "2B", "9B", "4B", "11B", "6B", "1B",
            ],
            Mode::Minor => &[
                "5A", "12A", "7A", "2A", "9A", "4A", "11A", "6A", "1A", "8A", "3A", "10A",
            ],
        };
        ring[self.tonic as usize]
    }
}

// Three bins per semitone allow a recording slightly sharp or flat of A440
// to establish its own tuning. Bass contributes a separate vote for tonic.
#[derive(Debug)]
struct Chroma {
    notes: [u64; 36],
    bass: [u64; 36],
}

impl Chroma {
    const EMPTY: Self = Self {
        notes: [0; 36],
        bass: [0; 36],
    };
}

/// Streaming key analysis of consecutive stereo PCM16 frames. Storage is
/// inline and independent of clip duration. Keep one instance per recording.
#[derive(Debug)]
pub struct KeyDetector {
    spectrum: Spectrum,
    chroma: Chroma,
    windows: u64,
    estimate: Option<Key>,
}

impl Default for KeyDetector {
    fn default() -> Self {
        Self::new(SAMPLE_RATE).expect("supported desktop PCM rate")
    }
}

impl KeyDetector {
    /// Start at the actual PCM rate, from 8 through 192 kHz inclusive.
    #[must_use]
    pub const fn new(rate: u32) -> Option<Self> {
        if rate < 8_000 || rate > 192_000 {
            return None;
        }
        Some(Self {
            spectrum: Spectrum::new(rate),
            chroma: Chroma::EMPTY,
            windows: 0,
            estimate: None,
        })
    }

    /// Predominant key over the analyzed prefix. Insufficient or ambiguous
    /// pitch evidence yields `None`, including at the end of the recording.
    #[must_use]
    pub const fn estimate(&self) -> Option<Key> {
        self.estimate
    }

    /// Consume one frame at the configured rate, preserving both channels.
    pub fn push_frame(&mut self, frame: [i16; 2]) {
        if self.spectrum.push(frame) {
            self.collect();
        }
    }

    fn collect(&mut self) {
        if self.spectrum.accumulate(&mut self.chroma) {
            self.windows = self.windows.saturating_add(1);
            if self.windows.is_multiple_of(8) {
                self.estimate = self.score();
            }
        }
    }

    #[allow(
        clippy::arithmetic_side_effects,
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        clippy::cast_sign_loss,
        reason = "Pitch indices wrap within the chroma. Nonnegative window shares fit Q24, and their integer square roots fit exactly in f32."
    )]
    fn score(&self) -> Option<Key> {
        if self.windows < 8 {
            return None;
        }
        let mut tuning = [0u64; 3];
        for note in self.chroma.notes.as_chunks::<3>().0 {
            for (sum, v) in tuning.iter_mut().zip(note) {
                *sum += v;
            }
        }
        let offset = if tuning[1] > tuning[0] && tuning[1] > tuning[2] {
            1
        } else if tuning[2] > tuning[0] {
            35
        } else {
            0
        };
        let fold = |bins: &[u64; 36]| -> [f32; 12] {
            core::array::from_fn(|i| {
                let center = 3 * i + offset;
                (bins[(center + 35) % 36] + bins[center % 36] + bins[(center + 1) % 36]) as f32
            })
        };
        let notes = fold(&self.chroma.notes);
        let bass = fold(&self.chroma.bass);
        let total: f32 = notes.iter().sum();
        // A club mix often puts most of its energy into a kick and bassline.
        // Give bass its own say about the tonic. Compress the remaining pitch
        // evidence so quieter chord tones can distinguish major from minor.
        let harmony: [f32; 12] = core::array::from_fn(|i| {
            let share = (notes[i] - 0.9 * bass[i]).max(0.) / total;
            ((share * 16_777_216.) as u32).isqrt() as f32
        });
        let mass: f32 = harmony.iter().sum();
        let floor = harmony.iter().copied().fold(f32::INFINITY, f32::min);
        let contrast = mass - 12. * floor;
        // Tonic, third and fifth identify the tonic triad. Other diatonic
        // notes support the mode with less weight. Both profiles have the
        // same total weight, so uniform chroma gives every key the same score.
        const MAJOR: [f32; 12] = [1., 0., 0.25, 0., 0.65, 0.4, 0., 0.75, 0., 0.25, 0., 0.2];
        const MINOR: [f32; 12] = [1., 0., 0.25, 0.65, 0., 0.4, 0., 0.75, 0.2, 0., 0.25, 0.];
        let mut best = 0.;
        let mut runner_up = 0.;
        let mut winner = None;
        for tonic in 0..12u8 {
            let root = usize::from(tonic);
            for (mode, profile) in [(Mode::Major, &MAJOR), (Mode::Minor, &MINOR)] {
                let mut score = 0.30 * mass * (bass[root] / total);
                for (interval, weight) in profile.iter().enumerate() {
                    score += weight * harmony[(root + interval) % 12];
                }
                if score > best {
                    runner_up = best;
                    best = score;
                    winner = Some(Key { tonic, mode });
                } else if score > runner_up {
                    runner_up = score;
                }
            }
        }
        // A drone or open fifth fits both modes. Broadband percussion fits
        // many tonics. Neither should be given a wheel position by a tie-break.
        // The uniform profile scores 3.5 / 12. Require an additional 0.09
        // of the window mass and a clear winner relative to the tonal contrast.
        winner.filter(|_| best > (3.5 / 12. + 0.09) * mass && best - runner_up > 0.004 * contrast)
    }
}

impl Analyzer for KeyDetector {
    fn process(&mut self, pcm: &[u8]) {
        let (frames, tail) = pcm.as_chunks::<FRAME_BYTES>();
        debug_assert!(tail.is_empty(), "analysis requires complete stereo frames");
        for &[a, b, c, d] in frames {
            self.push_frame([i16::from_le_bytes([a, b]), i16::from_le_bytes([c, d])]);
        }
    }

    fn finish(&mut self) {
        if self.spectrum.pad_tail() {
            self.collect();
        }
        self.estimate = self.score();
    }
}
