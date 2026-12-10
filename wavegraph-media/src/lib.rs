//! Audio recordings, progressive loading, and clip analysis.
//!
//! Analysis does not require an allocator or executor. The host owns clip
//! identities, component storage, and scheduling. An analyzer can run on a
//! background thread or in bounded steps on an embedded device.
//! [`cursor::AnalysisCursor`] feeds either a retained recording or a
//! sequential decoder to the same [`tempo::TempoDetector`] and [`key::KeyDetector`].
//!
//! With `alloc`, `waveform::PeakPyramid` retains multiple resolutions.
//! With `std`, `Clip` exposes immutable, progressively published PCM pages
//! and `waveform::Waveform` publishes analysis to concurrent readers.
//! The `mp3` feature adds the file loader and track metadata.
//! Open a file once with `Load::open`. Playback and analysis can borrow the
//! same immutable stereo PCM16LE pages at `SAMPLE_RATE`. Readers retain
//! their own positions, and decoded pages remain in memory until the final
//! reader drops the clip. A seek beyond the decoded prefix can resume as
//! soon as the requested frames arrive.
#![cfg_attr(not(feature = "std"), no_std)]
#![forbid(unsafe_code)]

#[cfg(feature = "alloc")]
extern crate alloc;

pub mod cursor;
pub mod key;
pub mod tempo;
pub mod waveform;

#[cfg(feature = "std")]
mod clip;
#[cfg(feature = "mp3")]
mod load;
#[cfg(feature = "mp3")]
mod pcm;
#[cfg(feature = "mp3")]
mod track;

#[cfg(feature = "std")]
pub use clip::{Clip, ClipPages, ClipWriter, Extent};
#[cfg(feature = "mp3")]
pub use load::{Load, LoadEvent};
#[cfg(feature = "mp3")]
pub use track::{CoverArt, Track, TrackMetadata, read_track};

/// Sample rate of the desktop loader's normalized PCM.
pub const SAMPLE_RATE: u32 = 44_100;
/// Stereo frames per published page, except for the final tail.
pub const CHUNK_FRAMES: usize = 2048;
/// Bytes per interleaved stereo PCM16LE frame.
pub const FRAME_BYTES: usize = 4;

/// One incremental analysis pass over consecutive stereo PCM16LE frames.
///
/// Input is frame-aligned. Its sample rate and any other configuration are
/// supplied when constructing the pass. The host chooses the chunk size,
/// scheduling, and how results are published as clip components.
pub trait Analyzer: Send {
    /// Process the next chunk, containing complete stereo frames.
    fn process(&mut self, pcm: &[u8]);

    /// Notify the analyzer that there will be no more input.
    fn finish(&mut self) {}
}
