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

/// Which setting supplies the current value of a parameter.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ParameterOwner {
    /// The editable program supplies the value and accepts incoming automation.
    Program,
    /// The editable program supplies the value. A manual claim suppresses this clip's automation.
    Manual,
    /// The current clip supplies a seven-bit control value.
    Clip,
}

/// How a host treats a live edit during a clip.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ManualPolicy {
    /// Give the performer this parameter until the host releases the clip.
    TakeOver,
    /// Edit the underlying program while letting an active automation lane sound.
    RetainBase,
}

impl ManualPolicy {
    /// Whether an edit of the base program should also reach the DSP now.
    #[must_use]
    pub const fn permits_edit(self, owner: ParameterOwner) -> bool {
        !matches!((self, owner), (Self::RetainBase, ParameterOwner::Clip))
    }
}

/// Per-parameter ownership and the clip's most recent seven-bit values.
///
/// The instrument supplies dense parameter indices and keeps its editable
/// program in native units. Each slot occupies one byte. A clip repeat keeps
/// its owners. Release the slots on the host's musical clip boundary.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ParameterOwnership<const N: usize>([u8; N]);

impl<const N: usize> ParameterOwnership<N> {
    const PROGRAM: u8 = 128;
    const MANUAL: u8 = 129;

    /// Start with every parameter controlled by the editable program.
    #[must_use]
    pub const fn new() -> Self {
        Self([Self::PROGRAM; N])
    }

    /// Current source of the addressed value.
    ///
    /// # Panics
    /// Panics if `index >= N`.
    #[must_use]
    pub const fn owner(&self, index: usize) -> ParameterOwner {
        match self.0[index] {
            Self::PROGRAM => ParameterOwner::Program,
            Self::MANUAL => ParameterOwner::Manual,
            _ => ParameterOwner::Clip,
        }
    }

    /// Current clip value if the clip owns the parameter.
    ///
    /// # Panics
    /// Panics if `index >= N`.
    #[must_use]
    pub fn automated(&self, index: usize) -> Option<u8> {
        let value = self.0[index];
        (value < 128).then_some(value)
    }

    /// Accept a clip write unless the performer claimed the parameter.
    /// Returns false for invalid seven-bit values.
    ///
    /// # Panics
    /// Panics if `index >= N`.
    pub fn automate(&mut self, index: usize, value: u8) -> bool {
        if value >= 128 || self.0[index] == Self::MANUAL {
            return false;
        }
        self.0[index] = value;
        true
    }

    /// Record a live edit and report whether it should reach the DSP now.
    /// The caller updates its editable program under either policy.
    ///
    /// # Panics
    /// Panics if `index >= N`.
    pub fn manual(&mut self, index: usize, policy: ManualPolicy) -> bool {
        if policy == ManualPolicy::TakeOver {
            self.0[index] = Self::MANUAL;
        }
        policy.permits_edit(self.owner(index))
    }

    /// Release an owner, returning the retired clip value when the DSP needs
    /// its underlying program setting restored. A manual edit already sounds.
    ///
    /// # Panics
    /// Panics if `index >= N`.
    pub fn release(&mut self, index: usize) -> Option<u8> {
        let automated = self.automated(index);
        self.0[index] = Self::PROGRAM;
        automated
    }
}

impl<const N: usize> Default for ParameterOwnership<N> {
    fn default() -> Self {
        Self::new()
    }
}
