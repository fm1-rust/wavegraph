/// An audio-clocked transport snapshot.
///
/// Every start or stop advances the generation. A renderer can therefore detect
/// a stop followed by a start even when both occur between accepted blocks.
/// Pausing is a host policy: freeze the clock without changing this run token
/// when the same performance should resume.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Transport {
    /// Tempo in quarter notes per minute. The clock bounds playback to 30–300.
    pub bpm: u16,
    /// Run token; odd generations play and even generations stop.
    pub generation: u32,
}

impl Transport {
    /// Stopped at 122 BPM, before the first run.
    pub const INITIAL: Self = Self::new(122);

    /// Construct a stopped transport at the supplied tempo.
    #[must_use]
    pub const fn new(bpm: u16) -> Self {
        Self { bpm, generation: 0 }
    }

    /// Whether this snapshot represents a running transport.
    #[must_use]
    pub const fn playing(self) -> bool {
        self.generation & 1 != 0
    }

    /// Whether two snapshots belong to the same uninterrupted run or stop.
    #[must_use]
    pub const fn same_run(self, other: Self) -> bool {
        self.generation == other.generation
    }

    /// Start a stopped transport, or stop a running one.
    pub fn toggle(&mut self) {
        self.generation = self.generation.wrapping_add(1);
    }
}

impl Default for Transport {
    fn default() -> Self {
        Self::INITIAL
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn consecutive_edges_survive_a_missing_snapshot() {
        let mut transport = Transport::INITIAL;
        transport.toggle();
        let previous = transport;
        transport.toggle();
        transport.toggle();
        assert!(transport.playing());
        assert!(!transport.same_run(previous));
        transport.generation = u32::MAX;
        transport.toggle();
        assert!(!transport.playing());
        transport.toggle();
        assert!(transport.playing());
    }
}
