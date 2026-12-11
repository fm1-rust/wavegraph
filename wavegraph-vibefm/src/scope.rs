//! Triggered post-voice scope. Capture and drawing run on separate SDK flows.

use core::sync::atomic::{AtomicU32, Ordering::SeqCst};
use wavegraph_ui::TriggeredSweep;

pub(crate) const WIDTH: usize = 128;
pub(crate) type Trace = [i8; WIDTH];
pub(crate) const FLAT: Trace = [0; WIDTH];

/// Audio is the only writer. Mark the generation odd while replacing a sweep.
/// A racing draw keeps its previous frame, so neither flow waits for the other.
pub(crate) struct Published {
    generation: AtomicU32,
    words: [AtomicU32; WIDTH / 4],
}

impl Published {
    pub(crate) const fn new() -> Self {
        Self {
            generation: AtomicU32::new(0),
            words: [const { AtomicU32::new(0) }; WIDTH / 4],
        }
    }

    pub(crate) fn publish(&self, trace: &Trace) {
        // Sequential ordering keeps both generation markers and all 32 words
        // in a single order. Each word is a naturally aligned SDK-sized store.
        let generation = self.generation.load(SeqCst);
        self.generation.store(generation.wrapping_add(1), SeqCst);
        for (word, samples) in self.words.iter().zip(trace.as_chunks::<4>().0) {
            word.store(u32::from_le_bytes(samples.map(i8::cast_unsigned)), SeqCst);
        }
        self.generation.store(generation.wrapping_add(2), SeqCst);
    }

    pub(crate) fn read_into(&self, previous: &mut Trace) {
        let generation = self.generation.load(SeqCst);
        if generation & 1 == 0 {
            let mut next = FLAT;
            for (samples, word) in next.as_chunks_mut::<4>().0.iter_mut().zip(&self.words) {
                *samples = word.load(SeqCst).to_le_bytes().map(u8::cast_signed);
            }
            if self.generation.load(SeqCst) == generation {
                *previous = next;
            }
        }
    }
}

/// Average about 1/6000 second per column (one sweep is about 21 ms).
/// Trigger on a rising zero crossing or free-run after four sweep lengths.
pub(crate) struct Capture {
    stride: u8,
    gain: f32,
    count: u8,
    sum: f32,
    sweep: TriggeredSweep<i8, WIDTH>,
}

impl Capture {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "The rounded positive sample count saturates into 1..=255"
    )]
    pub(crate) fn new(sample_rate: f32) -> Self {
        let stride = ((sample_rate / 6000.0 + 0.5) as u8).max(1);
        Self {
            stride,
            // Use ±0.25 full scale to display the level of the trimmed 303 voice.
            gain: 508.0 / f32::from(stride),
            count: 0,
            sum: 0.0,
            sweep: TriggeredSweep::new(),
        }
    }

    pub(crate) fn reset(&mut self) {
        self.count = 0;
        self.sum = 0.0;
        self.sweep.reset();
    }

    #[allow(
        clippy::arithmetic_side_effects,
        clippy::cast_possible_truncation,
        reason = "The averaging counter resets at stride and samples are clamped to the signed display range"
    )]
    pub(crate) fn push(&mut self, samples: impl Iterator<Item = f32>, output: &Published) {
        for sample in samples {
            self.sum += sample;
            self.count += 1;
            if self.count < self.stride {
                continue;
            }
            let column = (self.sum * self.gain).clamp(-127.0, 127.0) as i8;
            self.count = 0;
            self.sum = 0.0;
            if let Some(trace) = self.sweep.push(column) {
                output.publish(trace);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locks_to_the_same_phase_across_audio_blocks_then_clears() {
        let mut capture = Capture::new(48_000.0);
        let output = Published::new();
        // A period spans three host blocks. Each triggered sweep spans eight.
        let cycle: [f32; 384] = core::array::from_fn(|i| if i < 192 { -0.25 } else { 0.25 });
        let mut first = FLAT;
        let mut second = FLAT;
        for window in [&mut first, &mut second] {
            for _ in 0..5 {
                for block in cycle.chunks(128) {
                    capture.push(block.iter().copied(), &output);
                }
            }
            output.read_into(window);
        }
        assert_eq!(first, second);
        assert!(first[0] > 0 && first.iter().any(|x| *x < 0));
        for _ in 0..64 {
            capture.push([0.0; 128].into_iter(), &output);
        }
        output.read_into(&mut second);
        assert_eq!(second, FLAT);
    }

    #[test]
    fn an_incomplete_publication_preserves_the_last_displayed_sweep() {
        let output = Published::new();
        let mut displayed = [-42; WIDTH];
        output.generation.store(1, SeqCst);
        output.read_into(&mut displayed);
        assert_eq!(displayed, [-42; WIDTH]);
    }
}
