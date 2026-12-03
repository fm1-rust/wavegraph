//! Native processes available to desktop text patches.

use crate::{effects, voices};
use wavegraph_compiler::NodeSpec;
use wavegraph_core::midi::MidiMessage;

/// Message carried by a native node's first inlet.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Message {
    Midi(MidiMessage),
    Start,
    Stop,
}

/// Named signal ports used by the compiler. MIDI and transport share inlet zero.
pub(crate) fn spec(kind: &str) -> Option<NodeSpec> {
    voices::spec(kind).or_else(|| effects::spec(kind))
}
