//! Schedule native sidecar lookups and writes on the analysis lanes.
use super::Analysis;
use alloc::sync::Weak;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::OnceLock;
use wavegraph_media::{
    Load, MusicalMetadata,
    analysis_files::{AnalysisFiles, CachedAnalysis, CachedKey, SourceStamp, source_stamp},
};
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Part {
    Waveform,
    Tempo,
    Key,
}
pub(super) enum Start {
    Waiting,
    Cached,
    Analyze,
}
enum Decision {
    Hit,
    Upgrade { stamp: SourceStamp, needs_key: bool },
    Miss(Option<SourceStamp>),
}

impl Decision {
    fn start(&self, part: Part) -> Start {
        match self {
            Self::Hit => Start::Cached,
            Self::Upgrade { needs_key, .. }
                if part == Part::Tempo || (part == Part::Key && !needs_key) =>
            {
                Start::Cached
            }
            _ => Start::Analyze,
        }
    }
}

pub(super) struct Cache {
    files: AnalysisFiles,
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

    pub(super) fn start(&self, owner: &Analysis, part: Part) -> Start {
        if let Some(decision) = self.decision.get() {
            return decision.start(part);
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
        let decision = if let Some((
            stamp,
            CachedAnalysis {
                waveform: pyramid,
                bands,
                bpm_tenths: bpm,
                first_transient: transient,
                key,
            },
        )) = stamp.zip(restored)
        {
            if let Some(frame) = transient {
                let _ = owner.tempo.first_transient.set(frame);
            }
            owner
                .tempo
                .state
                .store(bpm | super::DetectedTempo::FINAL, Ordering::Release);
            let needs_key = key == CachedKey::Unanalyzed;
            if let CachedKey::Analyzed(value) = key {
                *owner.key.0.lock().expect("clip key") = (value, true);
            }
            if bands.is_empty() {
                // Older sidecars supply timing and key immediately. Revisit
                // PCM only for the missing waveform colors and (WG01) key.
                owner.waveform.restore_for_band_analysis(pyramid);
                self.passes
                    .store(if needs_key { 2 } else { 1 }, Ordering::Relaxed);
                Decision::Upgrade { stamp, needs_key }
            } else {
                owner.waveform.replace_complete(pyramid, bands);
                Decision::Hit
            }
        } else {
            Decision::Miss(stamp)
        };
        let start = decision.start(part);
        let _ = self.decision.set(decision);
        owner.pool.wake();
        start
    }

    pub(super) fn finished(&self, owner: &Analysis) {
        let stamp = match self.decision.get() {
            Some(Decision::Miss(Some(stamp))) | Some(Decision::Upgrade { stamp, .. })
                if self.passes.fetch_sub(1, Ordering::AcqRel) == 1 =>
            {
                stamp
            }
            _ => return,
        };
        let Some(load) = self.load.upgrade() else {
            return;
        };
        let frames = load.clip().available_frames();
        if load.error().is_some()
            || !load.clip().is_complete()
            || frames == 0
            || frames != owner.waveform.frames()
            || frames != owner.waveform.band_frames()
        {
            return;
        }
        let Some((window, bands)) = owner.waveform.read_detail(0..frames, frames) else {
            return;
        };
        let tempo = owner.tempo.state.load(Ordering::Acquire);
        if tempo & super::DetectedTempo::FINAL == 0 {
            return;
        }
        let bpm = tempo & !super::DetectedTempo::FINAL;
        let transient = owner.tempo.first_transient.get().copied();
        let (key, complete) = owner.key.snapshot();
        if !complete {
            return;
        }
        let musical = MusicalMetadata {
            bpm_tenths: core::num::NonZeroU16::new(bpm),
            key,
        };
        // Unwritable media still play with the freshly computed analysis.
        let _ =
            self.files
                .write_spectrum(*stamp, frames, musical, transient, &window.peaks, &bands);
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
            let analysis = pool.track_file(&load, Some(files.clone()), Arc::default());
            Ok((load, analysis))
        };
        let pool = AnalysisPool::new()?;
        let (first, a) = run(&pool)?;
        wait_for(|| sidecar.is_file());
        let end = first.frames();
        assert_eq!(end, 3 * 1152);
        let expected = a.waveform.read(0..end, end);
        let expected_detail = a.waveform.read_detail(0..end, end);
        let ran = Arc::new(AtomicBool::new(false));
        let observed = ran.clone();
        let hits = AnalysisPool::with_background(vec![
            super::super::PassFactory {
                cached: Some(Part::Tempo),
                build: Arc::new(|_| unreachable!("cache hit ran the tempo detector")),
            },
            super::super::PassFactory {
                cached: None,
                build: Arc::new(move |_| {
                    observed.store(true, Ordering::Release);
                    Box::new(Arc::new(wavegraph_media::waveform::Waveform::default()))
                }),
            },
        ])?;
        let (_second, b) = run(&hits)?;
        wait_for(|| b.tempo.snapshot().1 && b.waveform.frames() == end);
        assert_eq!(b.waveform.read(0..end, end), expected);
        assert_eq!(b.waveform.read_detail(0..end, end), expected_detail);
        assert_eq!(b.tempo.snapshot(), (None, true));
        wait_for(|| ran.load(Ordering::Acquire));

        // An inconclusive key is also a completed cache result.
        let (_warm_load, warm) = run(&pool)?;
        let cache = warm.cache.as_ref().expect("file-backed analysis");
        wait_for(|| cache.decision.get().is_some());
        assert!(matches!(cache.decision.get(), Some(Decision::Hit)));

        let stamp = source_stamp(&fs::metadata(&path)?).expect("stamp");
        let peaks = expected.expect("original waveform").peaks;
        files.write(stamp, end, 1234, Some(7), &peaks)?;
        let (_legacy_load, legacy) = run(&pool)?;
        wait_for(|| {
            matches!(
                files.read(stamp).map(|a| a.key),
                Some(CachedKey::Analyzed(None))
            )
        });
        assert_eq!(
            legacy.tempo.snapshot().0.expect("legacy BPM").bpm.get(),
            1234
        );
        assert_eq!(
            legacy
                .waveform
                .read(0..end, end)
                .expect("legacy peaks")
                .peaks,
            peaks
        );

        // WG02 already knows the key and tempo. Rebuild only the spectral
        // waveform, and retain metadata even when the audio is inconclusive.
        let musical = MusicalMetadata {
            bpm_tenths: core::num::NonZeroU16::new(1284),
            key: wavegraph_media::key::Key::from_label("Dm"),
        };
        files.write_analyzed(stamp, end, musical, Some(8), &peaks)?;
        let (_older_load, upgraded) = run(&pool)?;
        wait_for(|| files.read(stamp).is_some_and(|data| !data.bands.is_empty()));
        assert_eq!(upgraded.key.snapshot(), (musical.key, true));
        assert_eq!(files.cached_metadata(), Some(musical));
        assert_eq!(upgraded.tempo.first_transient(), Some(8));
        assert_eq!(upgraded.waveform.read_detail(0..end, end), expected_detail);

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
