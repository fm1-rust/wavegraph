//! Report dropouts from the submission worker, at most once per second per source.

use super::{FRAMES, SAMPLE_RATE, Shared};
use core::{
    sync::atomic::{AtomicU8, AtomicU64, AtomicUsize, Ordering},
    time::Duration,
};
use std::time::Instant;
use wavegraph_audio::{
    Submission,
    cpal::{OutputDropouts, OutputMonitor},
};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum Headroom {
    #[default]
    Clear,
    Low,
    Dropout,
}

impl Headroom {
    fn output(dropouts: OutputDropouts, late_blocks: u64, low: bool) -> Self {
        if dropouts.missing_frames != 0 || dropouts.backend_xruns != 0 || late_blocks != 0 {
            Self::Dropout
        } else if low {
            Self::Low
        } else {
            Self::Clear
        }
    }
}

/// Preserve the worst reporting window until the UI has seen it.
#[derive(Default)]
pub(super) struct HeadroomEvents(AtomicU8);

impl HeadroomEvents {
    fn record(&self, event: Headroom) {
        if event != Headroom::Clear {
            self.0.fetch_max(event as u8, Ordering::Relaxed);
        }
    }

    pub(super) fn take(&self) -> Headroom {
        match self.0.swap(Headroom::Clear as u8, Ordering::Relaxed) {
            n if n == Headroom::Dropout as u8 => Headroom::Dropout,
            n if n == Headroom::Low as u8 => Headroom::Low,
            _ => Headroom::Clear,
        }
    }
}

/// Compare elapsed time to 80% of a frame budget at that clock's sample rate.
fn low_headroom(elapsed: Duration, frames: usize, rate: u32) -> bool {
    elapsed.as_nanos().saturating_mul(u128::from(rate)) >= (frames as u128) * 800_000_000
}

/// Only the playback worker records and drains these fields. The UI shares their owner.
#[derive(Default)]
pub(super) struct SourceGap {
    missing: AtomicU64,
    frame: AtomicUsize,
    decoded: AtomicUsize,
}

impl SourceGap {
    pub(super) fn record(&self, missing: usize, frame: usize, decoded: usize) {
        self.missing.fetch_add(missing as u64, Ordering::Relaxed);
        self.frame.store(frame, Ordering::Relaxed);
        self.decoded.store(decoded, Ordering::Relaxed);
    }

    pub(super) fn take_missing(&self) -> u64 {
        self.missing.swap(0, Ordering::Relaxed)
    }

    fn report(&self, deck: &str) -> bool {
        let missing_frames = self.take_missing();
        if missing_frames != 0 {
            tracing::warn!(
                deck,
                missing_frames,
                graph_rate_hz = SAMPLE_RATE,
                source_frame = self.frame.load(Ordering::Relaxed),
                decoded_frames = self.decoded.load(Ordering::Relaxed),
                "deck waiting for decoded audio"
            );
        }
        missing_frames != 0
    }
}

pub(super) struct Diagnostics {
    stream: Option<OutputMonitor>,
    since: Instant,
    last_submit: Option<Instant>,
    max_submit_gap: Duration,
    max_render: Duration,
    max_scan: Duration,
    late_blocks: u64,
}

impl Diagnostics {
    pub(super) fn new() -> Self {
        Self {
            stream: None,
            since: Instant::now(),
            last_submit: None,
            max_submit_gap: Duration::ZERO,
            max_render: Duration::ZERO,
            max_scan: Duration::ZERO,
            late_blocks: 0,
        }
    }

    pub(super) fn scanned(&mut self, time: Duration) {
        self.max_scan = self.max_scan.max(time);
    }

    pub(super) fn set_stream(&mut self, stream: Option<OutputMonitor>, shared: &Shared) {
        // The old callback has stopped by the time refresh returns. Collect its final counts.
        self.report(shared);
        self.stream = stream;
        self.last_submit = None;
    }

    pub(super) fn submitted(&mut self, start: Instant, submission: Submission, shared: &Shared) {
        let now = Instant::now();
        if submission != Submission::WouldBlock {
            self.max_render = self.max_render.max(now.duration_since(start));
            if let Some(previous) = self.last_submit.replace(now) {
                self.max_submit_gap = self.max_submit_gap.max(now.duration_since(previous));
            }
            self.late_blocks = self
                .late_blocks
                .saturating_add(u64::from(submission == Submission::Late));
        }
        if now.duration_since(self.since) >= Duration::from_secs(1) {
            self.report(shared);
        }
    }

    pub(super) fn report(&mut self, shared: &Shared) {
        let mut headroom = Headroom::Clear;
        if let Some(stream) = &mut self.stream {
            let dropouts = stream.poll();
            headroom = Headroom::output(
                dropouts,
                self.late_blocks,
                low_headroom(self.max_render, FRAMES, SAMPLE_RATE)
                    || low_headroom(self.max_submit_gap, stream.queue_frames, stream.sample_rate),
            );
            let message = match headroom {
                Headroom::Clear => None,
                Headroom::Low => Some("audio output low headroom"),
                Headroom::Dropout => Some("audio output dropout"),
            };
            if let Some(message) = message {
                let a = shared.position(0);
                let b = shared.position(1);
                tracing::warn!(
                    window_ms = self.since.elapsed().as_millis(),
                    missing_device_frames = dropouts.missing_frames,
                    backend_xruns = dropouts.backend_xruns,
                    late_blocks = self.late_blocks,
                    device_id = %stream.device_id,
                    device_rate_hz = stream.sample_rate,
                    queue_frames = stream.queue_frames,
                    graph_rate_hz = SAMPLE_RATE,
                    block_frames = FRAMES,
                    max_render_us = self.max_render.as_micros(),
                    max_submit_gap_us = self.max_submit_gap.as_micros(),
                    max_device_scan_us = self.max_scan.as_micros(),
                    a_playing = a.playing,
                    a_frame = a.frame,
                    b_playing = b.playing,
                    b_frame = b.frame,
                    "{message}"
                );
            }
        }
        for (gap, deck) in shared.source_gaps.iter().zip(["A", "B"]) {
            if gap.report(deck) {
                headroom = Headroom::Dropout;
            }
        }
        shared.headroom.record(headroom);
        self.since = Instant::now();
        self.max_render = Duration::ZERO;
        self.max_submit_gap = Duration::ZERO;
        self.max_scan = Duration::ZERO;
        self.late_blocks = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warning_uses_the_clock_of_each_budget() {
        // 128 graph frames at 44.1 kHz and a 512-device-frame queue at 48 kHz.
        assert!(!low_headroom(
            Duration::from_micros(2321),
            FRAMES,
            SAMPLE_RATE
        ));
        assert!(low_headroom(
            Duration::from_micros(2322),
            FRAMES,
            SAMPLE_RATE
        ));
        assert!(!low_headroom(Duration::from_micros(8533), 512, 48_000));
        assert!(low_headroom(Duration::from_micros(8534), 512, 48_000));
    }

    #[test]
    fn confirmed_loss_wins_over_a_timing_warning() {
        let clean = OutputDropouts::default();
        assert_eq!(Headroom::output(clean, 0, false), Headroom::Clear);
        assert_eq!(Headroom::output(clean, 0, true), Headroom::Low);
        for (missing_frames, backend_xruns, late) in [(1, 0, 0), (0, 1, 0), (0, 0, 1)] {
            let counts = OutputDropouts {
                missing_frames,
                backend_xruns,
            };
            assert_eq!(Headroom::output(counts, late, true), Headroom::Dropout);
        }
    }

    #[test]
    fn a_decoder_gap_survives_later_windows_until_observed() {
        let shared = Shared::default();
        let mut diagnostics = Diagnostics::new();
        shared.source_gaps[1].record(7, 100, 100);
        diagnostics.report(&shared);
        shared.headroom.record(Headroom::Low);
        diagnostics.report(&shared);
        assert_eq!(shared.headroom.take(), Headroom::Dropout);
        assert_eq!(shared.headroom.take(), Headroom::Clear);
        assert_eq!(shared.source_gaps[1].take_missing(), 0);
    }
}
