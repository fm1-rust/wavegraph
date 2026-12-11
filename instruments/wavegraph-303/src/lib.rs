//! A monophonic, heap-free TB-303 bass voice for WaveGraph.
//!
//! Start with a single accented note. Halfway through this block, slide up a
//! fifth while the gate is still open. The oscillator moves toward G and the
//! envelopes continue from where they were on C.
//!
//! ```
//! use wavegraph_303::{Message, Tb303};
//!
//! let mut bass = Tb303::new(48_000.0);
//! let mut audio = [0.0; 128];
//!
//! bass.apply(Message::NoteOn { note: 36, accent: true, slide: false });
//! bass.render(&mut audio[..64]);
//!
//! bass.apply(Message::NoteOn { note: 43, accent: false, slide: true });
//! bass.render(&mut audio[64..]);
//! # assert!(audio.iter().any(|&sample| sample != 0.0));
//! ```
//!
//! ## Inside the voice
//!
//! [Oscillator and glide](VoiceParams#oscillator-and-glide) follows the pitch
//! voltage, ramp generator, and waveform switch into a digital oscillator.
//!
//! ### Diode ladder filter
//!
//! The [circuit walkthrough](VoiceParams#diode-ladder-filter) traces Q12 and
//! four capacitors to the pole frequencies, feedback equation, and saturation
//! curves. [Why repeated accents squelch harder](envelopes#why-repeated-accents-squelch-harder)
//! follows the separate control path that sweeps the filter on successive notes.
//!
//! ### Amplifier and output
//!
//! [Filter output and VCA](VoiceParams#from-the-filter-to-the-vca) follows
//! the audio into the amplifier, [`Muffler`], and [overdrive](Tb303::overdrive).
//! A host can add a separate stereo send with [`reverb::Reverb`].
//!
//! ## Playing and editing
//!
//! [`Tb303`] accepts [`Message`]s at sample offsets inside a block and can
//! render floating-point or signed 24-bit audio. [`Program`] holds the ten
//! editable controls in their native units. [`Performance`] resolves a manual
//! edit or a sequencer clip against those settings. See [`presets`] for factory
//! sounds and [`tb03`] for routing CCs to a Roland TB-03.

#![no_std]
#![deny(unsafe_code)]
#![cfg_attr(
    feature = "ui",
    doc = "The [`ui`] module maps rack, touch, and encoder controls to the same messages."
)]
#![cfg_attr(
    feature = "rack-presets",
    doc = "See [`presets::rack`] for the FM-1 factory channel effects."
)]

#[cfg(feature = "catalog")]
mod catalog;
mod dsp;
pub mod envelopes;
mod instrument;
mod muffler;
mod overdrive;
pub mod presets;
mod program;
pub mod reverb;
pub mod tb03;
#[cfg(feature = "catalog")]
pub use catalog::INSTRUMENT;

#[cfg(feature = "ui")]
pub mod ui;
mod voice;

pub use instrument::{Destination, Message, Tb303, Waveform};
pub use muffler::Muffler;
pub use presets::FactoryPreset;
pub use program::{Parameter, Performance, Program};
pub use voice::VoiceParams;
