//! Progressive analysis of the same immutable PCM pages the sampler plays.
mod cache;

use alloc::sync::{Arc, Weak};
use core::{
    num::{NonZeroU16, NonZeroUsize},
    sync::atomic::{AtomicU16, Ordering},
};
use std::{
    io,
    sync::{
        Mutex, OnceLock,
        mpsc::{self, Sender, SyncSender},
    },
    thread,
};
use wavegraph_core::component::ComponentStore;
use wavegraph_media::{
    Analyzer, CHUNK_FRAMES, Clip, ClipPages, MusicalMetadata,
    cursor::{AnalysisCursor, PcmStep},
    key::{Key, KeyDetector},
    tempo::TempoDetector,
    waveform::Waveform,
};

/// A clip revision owns its results. Instant doubles share this handle.
pub(crate) struct Analysis {
    clip: Arc<Clip>,
    waveform: Arc<Waveform>,
    tempo: Arc<DetectedTempo>,
    key: Arc<DetectedKey>,
    pool: AnalysisPool,
    cache: Option<cache::Cache>,
}

impl Drop for Analysis {
    fn drop(&mut self) {
        self.pool.wake();
    }
}

// The clip allocation is the entity identity. The analysis owner pins it,
// so its address cannot be reused while this component store is alive.
impl ComponentStore<&Clip, Arc<Waveform>> for Analysis {
    fn get(&self, clip: &Clip) -> Option<&Arc<Waveform>> {
        core::ptr::eq(self.clip.as_ref(), clip).then_some(&self.waveform)
    }
}

impl ComponentStore<&Clip, Arc<DetectedTempo>> for Analysis {
    fn get(&self, clip: &Clip) -> Option<&Arc<DetectedTempo>> {
        core::ptr::eq(self.clip.as_ref(), clip).then_some(&self.tempo)
    }
}

impl ComponentStore<&Clip, Arc<DetectedKey>> for Analysis {
    fn get(&self, clip: &Clip) -> Option<&Arc<DetectedKey>> {
        core::ptr::eq(self.clip.as_ref(), clip).then_some(&self.key)
    }
}

/// A clip's predominant key and whether the worker has reached EOF.
#[derive(Default)]
pub(crate) struct DetectedKey(Mutex<(Option<Key>, bool)>);

impl DetectedKey {
    pub(crate) fn snapshot(&self) -> (Option<Key>, bool) {
        *self.0.lock().expect("clip key")
    }
}

struct KeyPass {
    detector: KeyDetector,
    result: Arc<DetectedKey>,
}

impl Analyzer for KeyPass {
    fn process(&mut self, pcm: &[u8]) {
        let previous = self.detector.estimate();
        self.detector.process(pcm);
        let current = self.detector.estimate();
        if current != previous {
            *self.result.0.lock().expect("clip key") = (current, false);
        }
    }

    fn finish(&mut self) {
        self.detector.finish();
        *self.result.0.lock().expect("clip key") = (self.detector.estimate(), true);
    }
}

/// Timing for the current clip in decoded stereo frames and tenths of a BPM.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct BeatTiming {
    pub(crate) bpm: NonZeroU16,
    pub(crate) first_transient: Option<usize>,
}

/// The first transient is fixed once observed. The tempo can change as more
/// pages arrive. Zero tempo means insufficient evidence, even at EOF.
#[derive(Default)]
pub(crate) struct DetectedTempo {
    state: AtomicU16,
    imported: Arc<OnceLock<MusicalMetadata>>,
    first_transient: OnceLock<usize>,
}

impl DetectedTempo {
    const FINAL: u16 = 1 << 15;

    /// The first attack can be known even when the clip has no measurable BPM.
    pub(crate) fn first_transient(&self) -> Option<usize> {
        self.first_transient.get().copied()
    }

    #[cfg(test)]
    pub(crate) fn fixed(bpm: NonZeroU16, first_transient: Option<usize>) -> Self {
        let result = Self::default();
        if let Some(frame) = first_transient {
            result.first_transient.set(frame).expect("fresh clip");
        }
        result
            .state
            .store(bpm.get() | Self::FINAL, Ordering::Relaxed);
        result
    }

    pub(crate) fn snapshot(&self) -> (Option<BeatTiming>, bool) {
        let raw = self.state.load(Ordering::Acquire);
        let timing = self
            .imported
            .get()
            .and_then(|m| m.bpm_tenths)
            .or_else(|| NonZeroU16::new(raw & !Self::FINAL))
            .map(|bpm| BeatTiming {
                bpm,
                first_transient: self.first_transient(),
            });
        (timing, raw & Self::FINAL != 0)
    }
}

struct TempoPass {
    detector: TempoDetector,
    result: Arc<DetectedTempo>,
}

impl TempoPass {
    fn publish(&self, flags: u16) {
        if let Some(frame) = self.detector.first_transient_frame() {
            self.result.first_transient.get_or_init(|| frame);
        }
        let value = self
            .detector
            .estimate()
            .map_or(0, |estimate| estimate.tenths())
            | flags;
        if self.result.state.load(Ordering::Relaxed) != value {
            self.result.state.store(value, Ordering::Release);
        }
    }
}

impl Analyzer for TempoPass {
    fn process(&mut self, pcm: &[u8]) {
        self.detector.process(pcm);
        self.publish(0);
    }

    fn finish(&mut self) {
        self.detector.finish();
        self.publish(DetectedTempo::FINAL);
    }
}

type Factory = Arc<dyn Fn(&Analysis) -> Box<dyn Analyzer> + Send + Sync>;

#[derive(Clone)]
struct PassFactory {
    build: Factory,
    cached: Option<cache::Part>,
}

#[derive(Clone)]
pub(crate) struct AnalysisPool(Arc<[Lane]>);

impl AnalysisPool {
    pub(crate) fn new() -> io::Result<Self> {
        Self::with_background(vec![
            PassFactory {
                cached: Some(cache::Part::WaveformOrTempo),
                build: Arc::new(|a| {
                    Box::new(TempoPass {
                        detector: TempoDetector::default(),
                        result: a.tempo.clone(),
                    })
                }),
            },
            PassFactory {
                cached: Some(cache::Part::Key),
                build: Arc::new(|a| {
                    Box::new(KeyPass {
                        detector: KeyDetector::default(),
                        result: a.key.clone(),
                    })
                }),
            },
        ])
    }

    /// Reserve a waveform worker and distribute additional passes over at
    /// most two background workers. Long-running detectors cannot occupy the
    /// waveform worker. Each lane rotates between its active clips by page.
    fn with_background(background: Vec<PassFactory>) -> io::Result<Self> {
        let waveform = PassFactory {
            cached: Some(cache::Part::WaveformOrTempo),
            build: Arc::new(|a| Box::new(a.waveform.clone())),
        };
        let mut lanes = vec![Lane::new("wavegraph-dj waveforms", vec![waveform])?];
        let mut queues = [Vec::new(), Vec::new()];
        for (i, factory) in background.into_iter().enumerate() {
            queues[i % 2].push(factory);
        }
        for passes in queues {
            if !passes.is_empty() {
                lanes.push(Lane::new("wavegraph-dj background analysis", passes)?);
            }
        }
        Ok(Self(lanes.into()))
    }

    pub(crate) fn track_file(
        &self,
        load: &Arc<wavegraph_media::Load>,
        files: Option<wavegraph_media::analysis_files::AnalysisFiles>,
        imported: Arc<OnceLock<MusicalMetadata>>,
    ) -> Arc<Analysis> {
        let passes = self
            .0
            .iter()
            .flat_map(|lane| &lane.factories)
            .filter(|pass| pass.cached.is_some())
            .count();
        let cache = files.map(|files| cache::Cache::new(files, Arc::downgrade(load), passes));
        self.submit(load.clip().clone(), cache, imported)
    }

    #[cfg(test)]
    pub(crate) fn track(&self, clip: Arc<Clip>) -> Arc<Analysis> {
        self.submit(clip, None, Arc::default())
    }

    fn submit(
        &self,
        clip: Arc<Clip>,
        cache: Option<cache::Cache>,
        imported: Arc<OnceLock<MusicalMetadata>>,
    ) -> Arc<Analysis> {
        let analysis = Arc::new(Analysis {
            clip,
            waveform: Arc::default(),
            tempo: Arc::new(DetectedTempo {
                imported,
                ..DetectedTempo::default()
            }),
            key: Arc::default(),
            pool: self.clone(),
            cache,
        });
        for lane in &*self.0 {
            for factory in &lane.factories {
                let _ = lane.submissions.send(Job {
                    owner: Arc::downgrade(&analysis),
                    factory: factory.clone(),
                    pass: None,
                    cursor: analysis.clip.cursor(),
                });
            }
        }
        self.wake();
        analysis
    }

    /// A single outstanding signal covers any number of newly decoded pages.
    pub(crate) fn wake(&self) {
        for lane in &*self.0 {
            let _ = lane.wake.try_send(());
        }
    }
}

struct Lane {
    submissions: Sender<Job>,
    wake: SyncSender<()>,
    factories: Vec<PassFactory>,
}

impl Lane {
    fn new(name: &str, factories: Vec<PassFactory>) -> io::Result<Self> {
        let (submissions, incoming) = mpsc::channel();
        let (wake, signals) = mpsc::sync_channel(1);
        thread::Builder::new().name(name.into()).spawn(move || {
            let mut jobs: Vec<Job> = Vec::new();
            while signals.recv().is_ok() {
                loop {
                    jobs.extend(incoming.try_iter());
                    let mut progressed = false;
                    jobs.retain_mut(|job| match job.step() {
                        PcmStep::End => false,
                        PcmStep::Pending => true,
                        PcmStep::Ready(_) => {
                            progressed = true;
                            true
                        }
                    });
                    if !progressed {
                        break;
                    }
                }
            }
        })?;
        Ok(Self {
            submissions,
            wake,
            factories,
        })
    }
}

struct Job {
    owner: Weak<Analysis>,
    factory: PassFactory,
    pass: Option<Box<dyn Analyzer>>,
    cursor: AnalysisCursor<ClipPages>,
}

impl Job {
    fn step(&mut self) -> PcmStep<usize> {
        const BUDGET: NonZeroUsize = NonZeroUsize::new(CHUNK_FRAMES).expect("nonempty page");
        let Some(owner) = self.owner.upgrade() else {
            return PcmStep::End;
        };
        if let Some(part) = self.factory.cached
            && self.pass.is_none()
            && let Some(cache) = &owner.cache
        {
            match cache.start(&owner, part) {
                cache::Start::Waiting => return PcmStep::Pending,
                cache::Start::Cached => return PcmStep::End,
                cache::Start::Analyze => (),
            }
        }
        let pass = self
            .pass
            .get_or_insert_with(|| (self.factory.build)(&owner));
        // A busy detector must not keep the clip's other jobs alive when the
        // DJ replaces the track. Only the page's backing storage is needed.
        drop(owner);
        let step = self
            .cursor
            .step(pass.as_mut(), BUDGET)
            .expect("infallible clip reader");
        if let Some(part) = self.factory.cached
            && step == PcmStep::End
            && let Some(owner) = self.owner.upgrade()
            && let Some(cache) = &owner.cache
        {
            cache.finished(&owner, part);
        }
        step
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::time::Duration;
    use std::time::Instant;
    use wavegraph_media::{CHUNK_FRAMES, waveform::DETAIL_FRAMES};

    #[test]
    fn waveform_components_are_scoped_to_a_clip_revision() {
        let pool = AnalysisPool::new().expect("start analysis workers");
        let (_writer, clip) = Clip::channel();
        let (_other_writer, other) = Clip::channel();
        let analysis = pool.track(clip.clone());
        let component: &Arc<Waveform> = analysis.get(clip.as_ref()).expect("waveform");
        let component = component.clone();
        assert!(
            ComponentStore::<_, Arc<Waveform>>::get(analysis.as_ref(), other.as_ref()).is_none()
        );
        assert!(Arc::ptr_eq(
            &component,
            analysis.clone().get(clip.as_ref()).expect("same revision")
        ));
        // A consumer need not own the analysis job to retain its results.
        drop(analysis);
        assert_eq!(component.frames(), 0);
    }

    #[test]
    fn both_readers_see_a_tempo_before_decoder_eof_and_a_replacement_starts_empty() {
        let pool = AnalysisPool::new().expect("analysis workers");
        let (mut writer, clip) = Clip::channel();
        let (other_writer, other) = Clip::channel();
        let analysis = pool.track(clip.clone());
        let replacement = pool.track(other.clone());
        let tempo: &Arc<DetectedTempo> = analysis.get(clip.as_ref()).expect("clip tempo");
        assert!(ComponentStore::<_, Arc<DetectedTempo>>::get(&*analysis, &other).is_none());
        let double = analysis.clone();
        assert!(Arc::ptr_eq(
            tempo,
            double.get(clip.as_ref()).expect("same revision")
        ));
        // Keep the first kick away from the file's frame zero and page edges.
        let first_kick = 11_271;
        let nframes = 44_100 * 9;
        for start in (0..nframes).step_by(CHUNK_FRAMES) {
            let mut pcm = Vec::new();
            for frame in start..nframes.min(start + CHUNK_FRAMES) {
                let sample: i16 = if frame >= first_kick && (frame - first_kick) % 22_050 < 800 {
                    20_000
                } else {
                    0
                };
                let [a, b] = sample.to_le_bytes();
                pcm.extend([a, b, a, b]);
            }
            writer.append(pcm).expect("PCM page");
        }
        pool.wake();
        let deadline = Instant::now() + Duration::from_secs(5);
        while tempo.snapshot().0.is_none() {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(1));
        }
        let (timing, complete) = tempo.snapshot();
        let timing = timing.expect("120 BPM kick");
        assert!(!complete);
        assert_eq!(timing.bpm.get(), 1200);
        assert_eq!(timing.first_transient, Some(first_kick));
        assert_eq!(replacement.tempo.snapshot(), (None, false));
        drop(writer);
        drop(other_writer);
        pool.wake();
        while !tempo.snapshot().1 || !replacement.tempo.snapshot().1 {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(tempo.snapshot(), (Some(timing), true));
        assert_eq!(replacement.tempo.snapshot(), (None, true));
    }

    #[test]
    #[allow(
        clippy::cast_possible_truncation,
        reason = "The A minor chord fits PCM16."
    )]
    fn instant_doubles_share_a_key_and_replacing_one_clip_starts_fresh() {
        let pool = AnalysisPool::new().expect("analysis workers");
        let (mut writer, clip) = Clip::channel();
        let (empty_writer, empty) = Clip::channel();
        let a = pool.track(clip.clone());
        let other = pool.track(empty.clone());
        let key: &Arc<DetectedKey> = a.get(clip.as_ref()).expect("clip key");
        assert!(Arc::ptr_eq(
            key,
            a.clone().get(clip.as_ref()).expect("double")
        ));
        assert!(ComponentStore::<_, Arc<DetectedKey>>::get(&*a, &empty).is_none());
        let am = Key::new(9, wavegraph_media::key::Mode::Minor);
        for page in 0..80 {
            let mut pcm = Vec::with_capacity(CHUNK_FRAMES * 4);
            for i in 0..CHUNK_FRAMES {
                let n = u32::try_from(page * CHUNK_FRAMES + i).expect("short fixture");
                let phase = core::f64::consts::TAU * f64::from(n) / 44_100.;
                let sample = (5000.
                    * ((110. * phase).sin() + (261.626 * phase).sin() + (329.628 * phase).sin()))
                    as i16;
                let bytes = sample.to_le_bytes();
                pcm.extend([bytes[0], bytes[1], bytes[0], bytes[1]]);
            }
            writer.append(pcm).expect("PCM page");
        }
        pool.wake();
        let deadline = Instant::now() + Duration::from_secs(5);
        while key.snapshot().0.is_none() {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(key.snapshot(), (am, false));
        assert_eq!(other.key.snapshot(), (None, false));
        drop(writer);
        drop(empty_writer);
        pool.wake();
        while !key.snapshot().1 || !other.key.snapshot().1 {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(key.snapshot(), (am, true));
        assert_eq!(other.key.snapshot(), (None, true));
    }

    #[test]
    fn partial_pyramid_bins_preserve_transients_and_short_tail() {
        let waveform = Waveform::default();
        let mut first = vec![0; CHUNK_FRAMES * 4];
        let left = 4 * (DETAIL_FRAMES - 1);
        first[left..left + 2].copy_from_slice(&i16::MAX.to_le_bytes());
        let right = 4 * DETAIL_FRAMES + 2;
        first[right..right + 2].copy_from_slice(&i16::MIN.to_le_bytes());
        waveform.append(first.as_chunks::<4>().0);
        let detail = waveform.read(0..CHUNK_FRAMES, 200).expect("published");
        assert_eq!(detail.peaks[..2], [(0, i16::MAX), (i16::MIN, 0)]);
        assert_eq!(detail.frames_per_peak, DETAIL_FRAMES);
        assert_eq!(detail.first_frame, 0);

        let mut tail = vec![0; (DETAIL_FRAMES + 1) * 4];
        let last = tail.last_mut().expect("last frame");
        *last = 1;
        waveform.append(tail.as_chunks::<4>().0);
        let end = CHUNK_FRAMES + DETAIL_FRAMES + 1;
        let last = waveform.read(CHUNK_FRAMES..end, 128).expect("published");
        assert_eq!(last.peaks, [(0, 0), (0, 256)]);
        assert_eq!(last.first_frame, CHUNK_FRAMES);
        assert_eq!(last.analyzed_frames, end);

        let overview = waveform.read(0..4 * CHUNK_FRAMES, 3).expect("published");
        assert!(overview.peaks.len() <= 3);
        assert_eq!(overview.peaks[0], (i16::MIN, i16::MAX));
        assert_eq!(overview.analyzed_frames, end);
        assert!(
            waveform
                .read(4 * CHUNK_FRAMES..8 * CHUNK_FRAMES, 4)
                .expect("published")
                .peaks
                .is_empty()
        );
    }

    struct DelayedAnalyzer {
        started: Option<Sender<Sender<()>>>,
        finished: Sender<usize>,
        frames: usize,
    }

    impl Analyzer for DelayedAnalyzer {
        fn process(&mut self, pcm: &[u8]) {
            if let Some(started) = self.started.take() {
                let (release, resumed) = mpsc::channel();
                started.send(release).expect("test receiver");
                resumed
                    .recv_timeout(Duration::from_secs(10))
                    .expect("test released pass");
            }
            self.frames = self.frames.saturating_add(pcm.len() / 4);
        }

        fn finish(&mut self) {
            self.finished.send(self.frames).expect("test receiver");
        }
    }

    #[test]
    fn a_blocked_secondary_analyzer_leaves_pcm_and_waveforms_available() {
        let (started, waiting) = mpsc::channel();
        let (finished, result) = mpsc::channel();
        let factory: Factory = Arc::new(move |_| {
            Box::new(DelayedAnalyzer {
                started: Some(started.clone()),
                finished: finished.clone(),
                frames: 0,
            })
        });
        let pool = AnalysisPool::with_background(vec![PassFactory {
            build: factory,
            cached: None,
        }])
        .expect("start analysis workers");
        let (mut writer, clip) = Clip::channel();
        let analysis = pool.track(clip.clone());
        writer
            .append(vec![0; CHUNK_FRAMES * 4])
            .expect("publish PCM");
        pool.wake();
        let release = waiting
            .recv_timeout(Duration::from_secs(5))
            .expect("analyzer started");
        writer
            .append(vec![1; CHUNK_FRAMES * 4])
            .expect("publish PCM");
        drop(writer);
        pool.wake();
        // These operations read new audio and new peaks while the background
        // lane is still blocked inside its first page.
        assert_eq!(clip.chunk(1).expect("playable page")[0], 1);
        let deadline = Instant::now() + Duration::from_secs(5);
        while analysis.waveform.frames() != CHUNK_FRAMES * 2 {
            assert!(Instant::now() < deadline, "waveform worker did not advance");
            thread::sleep(Duration::from_millis(1));
        }
        let window = analysis
            .waveform
            .read(CHUNK_FRAMES..CHUNK_FRAMES * 2, 64)
            .expect("published");
        assert_eq!(window.peaks[0], (257, 257));
        release.send(()).expect("analysis lane");
        assert_eq!(
            result
                .recv_timeout(Duration::from_secs(5))
                .expect("completed secondary pass"),
            clip.available_frames()
        );
    }
}
