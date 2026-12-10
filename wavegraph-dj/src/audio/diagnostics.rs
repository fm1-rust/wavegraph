//! Report dropouts from the submission worker, at most once per second per source.

use super::{FRAMES, SAMPLE_RATE, Shared};
use core::{
    sync::atomic::{AtomicU64, AtomicUsize, Ordering},
    time::Duration,
};
use std::time::Instant;
use wavegraph_audio::{Submission, cpal::OutputMonitor};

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

    fn report(&self, deck: &str) {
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
        if let Some(stream) = &mut self.stream {
            let dropouts = stream.poll();
            if dropouts.missing_frames != 0 || dropouts.backend_xruns != 0 || self.late_blocks != 0
            {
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
                    "audio output dropout"
                );
            }
        }
        for (gap, deck) in shared.source_gaps.iter().zip(["A", "B"]) {
            gap.report(deck);
        }
        self.since = Instant::now();
        self.max_render = Duration::ZERO;
        self.max_submit_gap = Duration::ZERO;
        self.max_scan = Duration::ZERO;
        self.late_blocks = 0;
    }
}
