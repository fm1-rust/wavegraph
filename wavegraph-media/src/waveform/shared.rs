//! Concurrent desktop publication of waveform components.

use super::{PeakPyramid, PeakWindow};
use crate::Analyzer;
use alloc::sync::Arc;
use core::{
    ops::Range,
    sync::atomic::{AtomicUsize, Ordering},
};
use std::sync::RwLock;

/// A waveform component published incrementally by an analysis worker.
/// The host owns its association with a clip revision. Readers can retain
/// this component without keeping the clip or its analysis job alive.
#[derive(Debug, Default)]
pub struct Waveform {
    pyramid: RwLock<PeakPyramid>,
    frames: AtomicUsize,
}

impl Waveform {
    /// Publish all resolutions of a restored recording in one operation.
    ///
    /// # Panics
    ///
    /// Panics if a previous publisher panicked while holding the write lock.
    pub fn replace(&self, pyramid: PeakPyramid) {
        let mut current = self.pyramid.write().expect("single waveform publisher");
        let frames = pyramid.frames();
        *current = pyramid;
        self.frames.store(frames, Ordering::Release);
    }

    /// Number of analyzed frames. Does not acquire a lock.
    #[must_use]
    pub fn frames(&self) -> usize {
        self.frames.load(Ordering::Acquire)
    }

    /// Copy screen-resolution bins without waiting on the publisher.
    #[must_use]
    pub fn read(&self, range: Range<usize>, columns: usize) -> Option<PeakWindow> {
        self.pyramid.try_read().ok()?.read(range, columns)
    }

    /// Publish the next consecutive frames. One worker should own the pass.
    ///
    /// # Panics
    /// Panics if a previous publisher panicked while holding the write lock.
    pub fn append(&self, pcm: &[[u8; 4]]) {
        let mut pyramid = self.pyramid.write().expect("single waveform publisher");
        pyramid.append(pcm);
        self.frames.store(pyramid.frames(), Ordering::Release);
    }
}

impl Analyzer for Arc<Waveform> {
    fn process(&mut self, pcm: &[u8]) {
        let (frames, tail) = pcm.as_chunks::<4>();
        assert!(
            tail.is_empty(),
            "analysis input must contain complete stereo frames"
        );
        self.append(frames);
    }
}
