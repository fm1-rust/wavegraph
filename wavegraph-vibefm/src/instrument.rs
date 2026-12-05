//! A monophonic 303 with the same four primary controls as the FM-1.

use heapless::Vec;
use micromath::F32Ext;
use wavegraph_303::{Message, Tb303};

// Seven-bit values for cutoff (~500 Hz), resonance (~50%), envelope (~2 octaves)
// and decay (~600 ms). Use these for the voice, panel, and host parameters.
pub(crate) const DEFAULT_CONTROLS: [u8; 4] = [54, 64, 42, 36];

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

/// The audio flow owns the DSP state and renders in the host's sample clock.
pub(crate) struct Instrument(Tb303);

impl Instrument {
    pub(crate) fn new(sample_rate: f32) -> Self {
        let mut voice = Self(
            Tb303::new(sample_rate)
                .with_idle_suspension()
                .with_compact_ladder()
                .with_output_gain(0.5),
        );
        for (index, value) in DEFAULT_CONTROLS.into_iter().enumerate() {
            voice.set_control(index, value);
        }
        voice
    }

    pub(crate) fn set_control(&mut self, index: usize, value: u8) {
        let unit = f32::from(value.min(127)) / 127.0;
        self.0.apply(match index {
            0 => Message::CutoffHz(62.5 * F32Ext::exp2(7.0 * unit)),
            1 => Message::Resonance(unit),
            2 => Message::EnvOctaves(6.0 * unit),
            3 => Message::DecaySeconds(0.05 + 1.95 * unit),
            _ => return,
        });
    }

    pub(crate) fn play(&mut self, note: u8, velocity: u8, slide: bool) {
        self.0.apply(Message::NoteOn {
            note,
            accent: velocity >= 100,
            slide,
        });
    }

    pub(crate) fn release(&mut self, note: u8) {
        self.0.apply(Message::NoteOff(note));
    }

    pub(crate) fn reset(&mut self) {
        self.0.apply(Message::Reset);
    }

    pub(crate) fn render(&mut self, output: &mut [f32]) {
        self.0.render(output);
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

    #[test]
    fn voice_plays_and_resets_without_losing_the_panel_settings() {
        let mut voice = Instrument::new(48_000.0);
        voice.set_control(0, 127);
        voice.set_control(1, 127);
        voice.play(36, 120, false);
        let mut block = [0.0; 256];
        voice.render(&mut block);
        assert!(block.iter().all(|x| x.is_finite()));
        assert!(block.iter().any(|x| x.abs() > 0.001));
        voice.release(36);
        voice.reset();
        voice.render(&mut block);
        assert!(block.iter().all(|&x| x == 0.0));
        assert_eq!(voice.0.params.cutoff_hz, 8000.0);
        assert_eq!(voice.0.params.resonance, 1.0);
    }
}
