//! Acquire independent sweeps from PCM blocks accepted by the output.

use crate::telemetry::SignalTap;
use alloc::sync::Arc;
use std::sync::Mutex;
use wavegraph_audio::Block;
use wavegraph_core::component::ComponentStore;
use wavegraph_ui::TriggeredSweep;

/// One complete triggered sweep, oldest sample first.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Waveform {
    /// Advances for each completed sweep, including sweeps missed by the reader.
    pub sequence: u64,
    /// Mono signed PCM at the graph sample rate. One sweep spans about 23 ms.
    pub samples: [i16; 1024],
}

pub(crate) type Latest = Arc<Mutex<Option<Waveform>>>;

/// Host-owned waveform components. The publisher and reader share each
/// component's existing nonblocking sweep handoff.
#[derive(Debug)]
pub(crate) struct Waveforms(Vec<(SignalTap, Latest)>);

impl Waveforms {
    pub(crate) fn new(taps: Vec<SignalTap>) -> Self {
        Self(
            taps.into_iter()
                .map(|tap| (tap, Latest::default()))
                .collect(),
        )
    }

    pub(crate) fn get(&self, tap: SignalTap) -> Option<&Latest> {
        ComponentStore::get(self, tap)
    }

    pub(crate) fn captures(&self) -> Vec<(SignalTap, Capture)> {
        self.0
            .iter()
            .map(|(tap, latest)| (*tap, Capture::new(latest.clone())))
            .collect()
    }
}

impl ComponentStore<SignalTap, Latest> for Waveforms {
    fn get(&self, entity: SignalTap) -> Option<&Latest> {
        self.0
            .iter()
            .find(|(tap, _)| *tap == entity)
            .map(|(_, latest)| latest)
    }
}

#[derive(Debug)]
pub(crate) struct Capture {
    sweep: TriggeredSweep<i16, 1024>,
    sequence: u64,
    latest: Latest,
}

impl Capture {
    pub(crate) fn new(latest: Latest) -> Self {
        Self {
            sweep: TriggeredSweep::new(),
            sequence: 0,
            latest,
        }
    }

    pub(crate) fn submit_master(&mut self, block: &Block) {
        self.submit(block.iter().copied().map(mono));
    }

    pub(crate) fn submit(&mut self, samples: impl Iterator<Item = i16>) {
        for sample in samples {
            if let Some(samples) = self.sweep.push(sample) {
                self.sequence = self.sequence.wrapping_add(1);
                // A busy UI can miss a sweep. Acquisition continues from the
                // next sample, independent of whether this copy succeeds.
                if let Ok(mut latest) = self.latest.try_lock() {
                    *latest = Some(Waveform {
                        sequence: self.sequence,
                        samples: *samples,
                    });
                }
            }
        }
    }
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "Clipping to the Q23 output rails before shifting guarantees a signed 16-bit result."
)]
fn mono(frame: [i32; 2]) -> i16 {
    let [left, right] = frame.map(|sample| sample.clamp(-(1 << 23), (1 << 23) - 1));
    (left.midpoint(right) >> 8) as i16
}

#[cfg(test)]
mod tests {
    use super::*;
    use wavegraph_audio::FRAMES;

    #[test]
    fn downmix_uses_both_output_channels_and_clips_each_to_pcm_rails() {
        assert_eq!(mono([i32::MAX; 2]), i16::MAX);
        assert_eq!(mono([i32::MIN; 2]), i16::MIN);
        assert_eq!(mono([1 << 22, 0]), 8192);
        assert_eq!(mono([0, -(1 << 22)]), -8192);
        assert_eq!(mono([1 << 22, -(1 << 22)]), 0);
    }

    #[test]
    fn capture_can_miss_whole_sweeps_without_delaying_output_or_tearing_a_trace() {
        let latest = Latest::default();
        let mut capture = Capture::new(latest.clone());
        let mut block = [[1 << 22; 2]; FRAMES];
        block[0] = [-(1 << 22); 2];
        {
            let occupied = latest.lock().expect("test lock");
            for _ in 0..32 {
                capture.submit_master(&block);
            }
            assert!(occupied.is_none());
        }
        for _ in 0..32 {
            capture.submit_master(&block);
        }
        let wave = latest.lock().expect("test lock").expect("complete sweep");
        assert!(wave.sequence > 1);
        assert!(wave.samples.as_chunks::<FRAMES>().0.iter().all(|period| {
            period.iter().filter(|&&s| s == -16_384).count() == 1
                && period.iter().filter(|&&s| s == 16_384).count() == FRAMES - 1
        }));
    }
}
