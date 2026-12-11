//! Last-note priority for overlapping VIBE note sources.
use heapless::Vec;
#[derive(Clone, Copy, Debug)]
struct Held {
    source: u8,
    channel: u8,
    note: u8,
    velocity: u8,
}

/// The control flow owns the note history. Both the voice and CV follow its
/// most recent strike. A pad and a MIDI keyboard may hold the same pitch.
pub(crate) struct HeldNotes(Vec<Held, 128>);

impl HeldNotes {
    pub(crate) const fn new() -> Self {
        Self(Vec::new())
    }

    pub(crate) fn active(&self) -> Option<(u8, u8)> {
        self.0.last().map(|held| (held.note, held.velocity))
    }

    /// Move a restrike to the front of the priority order. At capacity, retain
    /// all accepted note owners until release and ignore further new strikes.
    pub(crate) fn press(&mut self, source: u8, channel: u8, note: u8, velocity: u8) -> bool {
        if note > 127 || channel > 15 || !(1..=127).contains(&velocity) {
            return false;
        }
        self.release(source, channel, note);
        self.0
            .push(Held {
                source,
                channel,
                note,
                velocity,
            })
            .is_ok()
    }

    /// Return whether the sounding owner was released.
    pub(crate) fn release(&mut self, source: u8, channel: u8, note: u8) -> bool {
        let Some(index) = self
            .0
            .iter()
            .position(|held| (held.source, held.channel, held.note) == (source, channel, note))
        else {
            return false;
        };
        self.0.remove(index);
        index == self.0.len()
    }

    /// Scope MIDI All Notes Off to its source and channel.
    pub(crate) fn release_channel(&mut self, source: u8, channel: u8) -> bool {
        let matches = |held: &Held| (held.source, held.channel) == (source, channel);
        let was_active = self.0.last().is_some_and(matches);
        self.0.retain(|held| !matches(held));
        was_active
    }

    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn releasing_notes_respects_the_source_and_last_strike() {
        let mut notes = HeldNotes::new();
        assert!(notes.press(0, 0, 36, 80));
        assert!(notes.press(2, 0, 36, 100));
        assert!(notes.press(2, 1, 43, 110));
        assert!(!notes.release(2, 0, 36));
        assert_eq!(notes.active(), Some((43, 110)));
        assert!(notes.release_channel(2, 1));
        assert_eq!(notes.active(), Some((36, 80)));
        assert!(notes.release(0, 0, 36));
        assert_eq!(notes.active(), None);
        assert!(notes.press(0, 0, 48, 80));
        notes.clear();
        assert_eq!(notes.active(), None);
    }
}
