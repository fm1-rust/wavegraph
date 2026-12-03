#![no_std]
#![forbid(unsafe_code)]
#![doc = include_str!("../README.md")]

use core::array;
use wavegraph_core::{Event, Port, Process, ProcessContext};
use wavegraph_monosynth::Monosynth;
pub use wavegraph_monosynth::{Adsr, FilterEnvelopeSource, Message, Tuning, Waveform};
use wavegraph_sample::{FromSample, I24, types::i24};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Key {
    Unused,
    Held(u8),
    Released(u8),
}

#[derive(Clone, Copy, Debug)]
struct Slot {
    voice: usize,
    key: Key,
}

/// A bank of independent monosynth voices with one message inlet and one mono outlet.
/// The voice count is fixed at compile time. A zero-voice bank renders silence.
#[derive(Clone, Debug)]
pub struct Polysynth<'a, const VOICES: usize = 4> {
    tuning: &'a Tuning,
    voices: [Monosynth<'a>; VOICES],
    // Oldest assignment or release first. Reorder only the indices and keys.
    slots: [Slot; VOICES],
}

impl<'a, const VOICES: usize> Polysynth<'a, VOICES> {
    /// Create silent voices borrowing the same tuning table.
    #[must_use]
    pub fn new(tuning: &'a Tuning) -> Self {
        Self::from_voice(tuning, Monosynth::new(tuning))
    }

    /// Create voices that suspend oscillator and filter processing while idle, retaining phase.
    #[must_use]
    pub fn new_with_idle_suspension(tuning: &'a Tuning) -> Self {
        Self::from_voice(tuning, Monosynth::new(tuning).with_idle_suspension())
    }

    fn from_voice(tuning: &'a Tuning, voice: Monosynth<'a>) -> Self {
        Self {
            tuning,
            voices: array::from_fn(|_| voice.clone()),
            slots: array::from_fn(|voice| Slot {
                voice,
                key: Key::Unused,
            }),
        }
    }

    fn assign(&mut self, index: usize, key: Key) -> &mut Monosynth<'a> {
        let slot = &mut self.slots[index];
        slot.key = key;
        let voice = slot.voice;
        self.slots[index..].rotate_left(1);
        &mut self.voices[voice]
    }

    fn apply(&mut self, message: Message) {
        match message {
            Message::NoteOff(note) | Message::NoteOn { note, velocity: 0 } => {
                if let Some(i) = self.slots.iter().position(|s| s.key == Key::Held(note)) {
                    send(self.assign(i, Key::Released(note)), Message::NoteOff(note));
                }
            }
            Message::NoteOn { note, .. } => {
                if self.tuning.phase_step(note) == 0 {
                    return;
                }
                let Some(i) = (0..VOICES).min_by_key(|&i| match self.slots[i].key {
                    Key::Held(n) | Key::Released(n) if n == note => 0,
                    Key::Unused => 1,
                    Key::Released(_) => 2,
                    Key::Held(_) => 3,
                }) else {
                    return;
                };
                let previous = self.slots[i].key;
                let voice = self.assign(i, Key::Held(note));
                if let Key::Held(old) = previous {
                    // Lower the gate so this strike starts a fresh attack.
                    send(voice, Message::NoteOff(old));
                }
                send(voice, message);
            }
            control => {
                for voice in &mut self.voices {
                    send(voice, control);
                }
            }
        }
    }

    #[allow(
        clippy::arithmetic_side_effects,
        reason = "Each of the 128 MIDI pitches owns at most one sounding I24 voice, including release tails."
    )]
    fn render<S: FromSample<i32>>(&mut self, output: &mut [S]) {
        // Stack use is independent of both polyphony and the host's block size.
        const FRAMES: usize = 32;
        let mut samples = [i24::EQUILIBRIUM; FRAMES];
        for block in output.chunks_mut(FRAMES) {
            let mut mix = [0_i32; FRAMES];
            let samples = &mut samples[..block.len()];
            for voice in &mut self.voices {
                process_voice(voice, samples, &[]);
                for (sum, sample) in mix.iter_mut().zip(&*samples) {
                    *sum += sample.inner();
                }
            }
            for (dst, sum) in block.iter_mut().zip(mix) {
                *dst = S::from_sample_(sum.clamp(i24::MIN.inner(), i24::MAX.inner()) << 8);
            }
        }
    }
}

impl<S: FromSample<i32>, const VOICES: usize> Process<Message, S> for Polysynth<'_, VOICES> {
    fn inlets(&self) -> &[Port] {
        &[Port::Message]
    }

    fn outlets(&self) -> &[Port] {
        &[Port::Signal]
    }

    fn process(&mut self, cx: &mut ProcessContext<'_, '_, Message, S>) {
        let output = &mut cx.outputs[0];
        let mut start = 0;
        for event in cx.events {
            self.render(&mut output[start..event.frame]);
            self.apply(event.message);
            start = event.frame;
        }
        self.render(&mut output[start..]);
    }
}

fn send(voice: &mut Monosynth<'_>, message: Message) {
    process_voice(
        voice,
        &mut [],
        &[Event {
            frame: 0,
            port: 0,
            message,
        }],
    );
}

fn process_voice(voice: &mut Monosynth<'_>, output: &mut [I24], events: &[Event<Message>]) {
    voice.process(&mut ProcessContext {
        frames: output.len(),
        inputs: &[],
        outputs: &mut [output],
        events,
        emit: &mut Err,
    });
}
