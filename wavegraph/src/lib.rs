#![doc = include_str!("../README.md")]
#![cfg_attr(not(feature = "ffi"), forbid(unsafe_code))]
#![deny(unsafe_code)]

extern crate alloc;

#[cfg(any(
    target_os = "macos",
    all(target_os = "linux", target_pointer_width = "64"),
    windows
))]
mod audio;
mod effects;
mod engine;
#[cfg(all(unix, feature = "ffi"))]
#[allow(unsafe_code)]
mod ffi;
#[cfg(any(unix, windows))]
mod host;
mod nodes;
#[cfg(any(unix, windows))]
mod rpc;
mod sequencer;
mod voices;

pub use engine::RATE as SAMPLE_RATE;
#[cfg(any(unix, windows))]
pub use host::{Control, Host, OutputMode, Session};
#[cfg(any(unix, windows))]
pub use rpc::Rpc;
#[cfg(unix)]
pub use rpc::UnixServer;
use std::io;
pub use wavegraph_compiler::CompiledPatch;
pub use wavegraph_remote::{Channel, Graph, MidiCommand};

/// Factory rack with two bass lines, an 808, a 909 and their effects.
pub const RACK_3389: &str = include_str!("../patches/3389.wg");

/// Compile source against the desktop host's native node catalog.
///
/// # Errors
/// Returns source and graph compilation errors.
pub fn compile(source: &str) -> io::Result<CompiledPatch> {
    engine::compile(source)
}

/// Bind a compiled patch and inspect its graph without opening an audio device.
///
/// # Errors
/// Returns an error for invalid node options, bytecode or tempo.
pub fn check(patch: CompiledPatch, bpm: u16) -> io::Result<Graph> {
    engine::with_renderer(patch, bpm, |_, graph| Ok(graph))
}
