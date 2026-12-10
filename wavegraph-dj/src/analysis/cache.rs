//! Schedule native sidecar lookups and writes on the analysis lanes.
use super::Analysis;
use alloc::sync::Weak;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::OnceLock;
use wavegraph_media::{
    Load,
    analysis_files::{AnalysisFiles, CachedAnalysis, SourceStamp, source_stamp},
};
pub(super) enum Start {
    Waiting,
    Cached,
    Analyze,
}
enum Decision {
    Hit,
    Miss(Option<SourceStamp>),
}

pub(super) struct Cache {
    pub(super) files: AnalysisFiles,
    load: Weak<Load>,
    checking: AtomicBool,
    decision: OnceLock<Decision>,
    passes: AtomicUsize,
}

impl Cache {
    pub(super) fn new(files: AnalysisFiles, load: Weak<Load>, passes: usize) -> Self {
        Self {
            files,
            load,
            checking: AtomicBool::new(false),
            decision: OnceLock::new(),
            passes: AtomicUsize::new(passes),
        }
    }

    pub(super) fn start(&self, owner: &Analysis) -> Start {
        if let Some(decision) = self.decision.get() {
            return match decision {
                Decision::Hit => Start::Cached,
                Decision::Miss(_) => Start::Analyze,
            };
        }
        let Some(load) = self.load.upgrade() else {
            return Start::Cached;
        };
        if load.source_metadata().is_none() && !load.clip().is_complete() {
            return Start::Waiting;
        }
        // Other lanes remain free to process the other deck during the lookup.
        if self.checking.swap(true, Ordering::AcqRel) {
            return Start::Waiting;
        }
        let stamp = load.source_metadata().and_then(source_stamp);
        let restored = stamp.and_then(|stamp| self.files.read(stamp));
        let (decision, start) = if let Some(CachedAnalysis {
            waveform: pyramid,
            bpm_tenths: bpm,
            first_transient: transient,
        }) = restored
        {
            owner.waveform.replace(pyramid);
            if let Some(frame) = transient {
                let _ = owner.tempo.first_transient.set(frame);
            }
            owner
                .tempo
                .state
                .store(bpm | super::DetectedTempo::FINAL, Ordering::Release);
            (Decision::Hit, Start::Cached)
        } else {
            (Decision::Miss(stamp), Start::Analyze)
        };
        let _ = self.decision.set(decision);
        owner.pool.wake();
        start
    }

    pub(super) fn finished(&self, owner: &Analysis) {
        if self.passes.fetch_sub(1, Ordering::AcqRel) != 1 {
            return;
        }
        let Some(Decision::Miss(Some(stamp))) = self.decision.get() else {
            return;
        };
        let Some(load) = self.load.upgrade() else {
            return;
        };
        let frames = load.clip().available_frames();
        if load.error().is_some()
            || !load.clip().is_complete()
            || frames == 0
            || frames != owner.waveform.frames()
        {
            return;
        }
        let Some(window) = owner.waveform.read(0..frames, frames) else {
            return;
        };
        let tempo = owner.tempo.state.load(Ordering::Acquire);
        if tempo & super::DetectedTempo::FINAL == 0 {
            return;
        }
        let bpm = tempo & !super::DetectedTempo::FINAL;
        let transient = owner.tempo.first_transient.get().copied();
        // Unwritable media still play with the freshly computed analysis.
        let _ = self
            .files
            .write(*stamp, frames, bpm, transient, &window.peaks);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::AnalysisPool;
    use alloc::sync::Arc;
    use core::time::Duration;
    use std::{fs, io, time::Instant};
    use wavegraph_media::TrackSource;

    fn wait_for(mut condition: impl FnMut() -> bool) {
        let started = Instant::now();
        while !condition() {
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "analysis timed out"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn a_fresh_load_skips_detectors_and_a_replacement_is_reanalyzed() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("song.mp3");
        let mut frame = [0; 417];
        frame[..4].copy_from_slice(&[0xff, 0xfb, 0x90, 0]);
        fs::write(&path, frame.repeat(3))?;
        let files = AnalysisFiles::adjacent(TrackSource::local(&path));
        let sidecar = dir.path().join("song.mp3.wg-anlz");
        let run = |pool: &AnalysisPool| -> io::Result<(Arc<Load>, Arc<Analysis>)> {
            let notify = pool.clone();
            let load = Load::open_with_notify(&path, move || notify.wake())?;
            let analysis = pool.track_file(&load, Some(files.clone()));
            Ok((load, analysis))
        };
        let pool = AnalysisPool::new()?;
        let (first, a) = run(&pool)?;
        wait_for(|| sidecar.is_file());
        let end = first.frames();
        assert_eq!(end, 3 * 1152);
        let expected = a.waveform.read(0..end, end);
        let ran = Arc::new(AtomicBool::new(false));
        let observed = ran.clone();
        let hits = AnalysisPool::with_background(vec![
            super::super::PassFactory {
                in_sidecar: true,
                build: Arc::new(|_| unreachable!("cache hit ran the tempo detector")),
            },
            super::super::PassFactory {
                in_sidecar: false,
                build: Arc::new(move |_| {
                    observed.store(true, Ordering::Release);
                    Box::new(Arc::new(wavegraph_media::waveform::Waveform::default()))
                }),
            },
        ])?;
        let (_second, b) = run(&hits)?;
        wait_for(|| b.tempo.snapshot().1 && b.waveform.frames() == end);
        assert_eq!(b.waveform.read(0..end, end), expected);
        assert_eq!(b.tempo.snapshot(), (None, true));
        wait_for(|| ran.load(Ordering::Acquire));

        // Only the key detector can publish its final state for this silent MP3.
        let (_warm_load, warm) = run(&pool)?;
        wait_for(|| warm.key.snapshot().1 && warm.tempo.snapshot().1);
        let cache = warm.cache.as_ref().expect("file-backed analysis");
        assert!(matches!(cache.decision.get(), Some(Decision::Hit)));

        fs::write(&path, frame.repeat(4))?;
        let (_third, c) = run(&pool)?;
        wait_for(|| c.tempo.snapshot().1 && c.waveform.frames() == 4 * 1152);
        let stamp = source_stamp(&fs::metadata(&path)?).expect("source timestamp");
        wait_for(|| files.read(stamp).is_some());
        let bytes = fs::read(&sidecar)?;
        let mut damaged = bytes;
        let last = damaged.last_mut().expect("checksum");
        *last ^= 1;
        fs::write(&sidecar, damaged)?;
        assert!(files.read(stamp).is_none());
        let (_fourth, d) = run(&pool)?;
        wait_for(|| d.tempo.snapshot().1 && files.read(stamp).is_some());
        Ok(())
    }
}
