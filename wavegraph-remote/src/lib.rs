#![cfg_attr(not(feature = "std"), no_std)]
#![forbid(unsafe_code)]
#![doc = include_str!("../README.md")]

#[cfg(feature = "std")]
extern crate alloc;

pub mod bank;
pub mod media;
pub mod protocol;

#[cfg(feature = "std")]
mod client;
#[cfg(feature = "std")]
mod graph;
#[cfg(feature = "std")]
mod midi;
#[cfg(all(feature = "std", unix))]
mod unix;
#[cfg(feature = "usb")]
mod usb;

#[cfg(feature = "std")]
pub use client::{Client, Transport};
#[cfg(feature = "std")]
pub use graph::{Connection, Graph, Node, PortKind};
#[cfg(feature = "std")]
pub use midi::{Channel, MidiCommand};
#[cfg(all(feature = "std", unix))]
pub use unix::{UnixTransport, socket_path};
#[cfg(feature = "usb")]
pub use usb::UsbTransport;
#[cfg(feature = "std")]
pub use wavegraph_media::TrackMetadata;
