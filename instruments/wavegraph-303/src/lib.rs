#![no_std]
#![deny(unsafe_code)]
#![doc = include_str!("../README.md")]

mod dsp;
pub mod envelopes;
mod instrument;
mod muffler;
mod overdrive;
pub mod presets;
mod program;
pub mod reverb;
pub mod tb03;
#[cfg(feature = "ui")]
pub mod ui;
mod voice;

pub use instrument::{Destination, Message, Tb303, Waveform};
pub use muffler::Muffler;
pub use presets::FactoryPreset;
pub use program::{Parameter, Performance, Program};
pub use voice::VoiceParams;
