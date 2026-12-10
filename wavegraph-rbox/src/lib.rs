//! Streaming rekordbox analysis files for desktop and embedded applications.
#![no_std]
#![forbid(unsafe_code)]

#[cfg(feature = "std")]
extern crate alloc;
#[cfg(feature = "std")]
extern crate std;

pub mod anlz;
pub mod cues;
pub mod sidecar;
