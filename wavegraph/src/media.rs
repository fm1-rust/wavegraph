//! Progressive MP3 loading for the desktop host (feature `media`).
//!
//! Open a file once with [`Load::open`]. Playback and analysis can borrow the
//! same immutable stereo PCM16LE pages at [`crate::SAMPLE_RATE`]. Each reader
//! keeps its own position. All decoded pages stay in memory until the final
//! reader drops the clip. A seek beyond the decoded prefix can resume as soon
//! as the requested frames arrive.

mod clip;
mod load;
mod pcm;
mod track;

pub use clip::{CHUNK_FRAMES, Clip, ClipWriter, Extent, FRAME_BYTES};
pub use load::Load;
pub use track::{Track, read_track};
