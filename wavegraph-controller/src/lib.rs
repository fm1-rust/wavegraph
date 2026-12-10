//! External control surfaces for WaveGraph.
#![doc = include_str!("../README.md")]
#![no_std]
#![forbid(unsafe_code)]

#[cfg(feature = "midir")]
extern crate alloc;
#[cfg(feature = "midir")]
extern crate std;

#[cfg(feature = "midir")]
pub mod host;
pub mod mix_ultra;
pub mod usb_midi;

/// A physical deck on a two-deck controller.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Deck {
    /// Left deck.
    A,
    /// Right deck.
    B,
}

impl Deck {
    /// Index into an application's left-to-right pair of decks.
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::A => 0,
            Self::B => 1,
        }
    }
}

/// An input action in the two-deck player.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum Control {
    /// Toggle the deck transport on a button press.
    PlayPause(Deck),
    /// Load the selected track into the deck.
    Load(Deck),
    /// Set the crossfader, from fully left (0) to fully right (127).
    Crossfader(u8),
    /// Move the browser selection by signed encoder steps.
    Browse(i8),
}
