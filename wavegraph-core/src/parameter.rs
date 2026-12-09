//! Typed addresses for parameters owned by patch entities.
//!
//! A host can associate control bindings, modulation routes, and automation
//! with these addresses without changing the message vocabulary of a process.
//! The entity identity is host-defined: include a generation when recycling
//! an entity slot so a binding cannot address its replacement.

/// An instrument or other patch entity's parameter.
///
/// The parameter type identifies a control within its owner, not a physical
/// encoder, MIDI controller, or message port. Hosts resolve the address to
/// their existing typed, frame-timed messages.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct ParameterRef<E, P> {
    /// Host-defined identity of the owning entity.
    pub entity: E,
    /// Parameter identity within that entity.
    pub parameter: P,
}
