//! Progressive analysis of the same immutable PCM pages the sampler plays.
use alloc::sync::{Arc, Weak};
use core::{
    ops::Range,
    sync::atomic::{AtomicUsize, Ordering},
};
use std::{
    io,
    sync::{
        RwLock,
        mpsc::{self, Sender, SyncSender},
    },
    thread,
};

pub(crate) use crate::media::DETAIL_FRAMES;
use wavegraph::media::Clip;

/// A clip revision owns its results. Instant doubles share this handle.
pub(crate) struct Analysis {
    clip: Arc<Clip>,
    pub(crate) waveform: Arc<Waveform>,
    pool: AnalysisPool,
}

impl Drop for Analysis {
    fn drop(&mut self) {
        self.pool.wake();
    }
}

/// A worker owns one pass per clip. Stateful detectors can publish their
/// component incrementally or produce a final estimate at end of input.
pub(crate) trait Analyzer: Send {
    fn process(&mut self, pcm: &[u8]);
    fn finish(&mut self) {}
}

type Factory = Arc<dyn Fn(&Analysis) -> Box<dyn Analyzer> + Send + Sync>;

#[derive(Clone)]
pub(crate) struct AnalysisPool(Arc<[Lane]>);

impl AnalysisPool {
    pub(crate) fn new() -> io::Result<Self> {
        Self::with_background(Vec::new())
    }

    /// Reserve a waveform worker and distribute additional passes over at
    /// most two background workers. Long-running detectors cannot occupy the
    /// waveform worker. Each lane rotates between its active clips by page.
    pub(crate) fn with_background(background: Vec<Factory>) -> io::Result<Self> {
        let waveform: Factory = Arc::new(|a| Box::new(a.waveform.clone()));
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

    pub(crate) fn track(&self, clip: Arc<Clip>) -> Arc<Analysis> {
        let analysis = Arc::new(Analysis {
            clip,
            waveform: Arc::default(),
            pool: self.clone(),
        });
        for lane in &*self.0 {
            for factory in &lane.factories {
                let _ = lane.submissions.send(Job {
                    owner: Arc::downgrade(&analysis),
                    factory: factory.clone(),
                    pass: None,
                    next_page: 0,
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
    factories: Vec<Factory>,
}

impl Lane {
    fn new(name: &str, factories: Vec<Factory>) -> io::Result<Self> {
        let (submissions, incoming) = mpsc::channel();
        let (wake, signals) = mpsc::sync_channel(1);
        thread::Builder::new().name(name.into()).spawn(move || {
            let mut jobs: Vec<Job> = Vec::new();
            while signals.recv().is_ok() {
                loop {
                    jobs.extend(incoming.try_iter());
                    let mut progressed = false;
                    jobs.retain_mut(|job| match job.step() {
                        Step::Finished => false,
                        Step::Waiting => true,
                        Step::Progress => {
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
    factory: Factory,
    pass: Option<Box<dyn Analyzer>>,
    next_page: usize,
}

enum Step {
    Progress,
    Waiting,
    Finished,
}

impl Job {
    fn step(&mut self) -> Step {
        let Some(owner) = self.owner.upgrade() else {
            return Step::Finished;
        };
        let clip = owner.clip.clone();
        let pass = self.pass.get_or_insert_with(|| (self.factory)(&owner));
        // A busy detector must not keep the clip's other jobs alive when the
        // DJ replaces the track. Only the page's backing storage is needed.
        drop(owner);
        let complete = clip.is_complete();
        if let Some(page) = clip.chunk(self.next_page) {
            pass.process(page);
            self.next_page = self.next_page.saturating_add(1);
            Step::Progress
        } else if complete {
            pass.finish();
            Step::Finished
        } else {
            Step::Waiting
        }
    }
}

type Peak = (i16, i16);

/// Published prefix of a peak pyramid. Only the analysis worker writes it.
#[derive(Default)]
pub(crate) struct Waveform {
    levels: RwLock<Vec<Vec<Peak>>>,
    frames: AtomicUsize,
}

pub(crate) struct PeakWindow {
    pub(crate) first_frame: usize,
    pub(crate) frames_per_peak: usize,
    pub(crate) analyzed_frames: usize,
    pub(crate) peaks: Vec<Peak>,
}

impl Waveform {
    pub(crate) fn frames(&self) -> usize {
        self.frames.load(Ordering::Acquire)
    }

    /// Copy only screen-resolution bins. A frame can reuse its previous
    /// geometry if the publisher is currently extending the pyramid.
    pub(crate) fn read(&self, range: Range<usize>, columns: usize) -> Option<PeakWindow> {
        if columns == 0 {
            return None;
        }
        let levels = self.levels.try_read().ok()?;
        let mut level = 0;
        let mut stride = DETAIL_FRAMES;
        let desired = range.len().div_ceil(columns);
        while stride < desired && level < levels.len().saturating_sub(1) {
            stride = stride.saturating_mul(2);
            level = level.saturating_add(1);
        }
        let bins = levels.get(level)?;
        let first = range.start.checked_div(stride)?.min(bins.len());
        let last = range.end.div_ceil(stride).min(bins.len()).max(first);
        Some(PeakWindow {
            first_frame: first.saturating_mul(stride),
            frames_per_peak: stride,
            analyzed_frames: self.frames(),
            peaks: bins[first..last].to_vec(),
        })
    }

    fn append(&self, pcm: &[u8]) {
        // The decoder's pages start on a 128-frame boundary; the final page
        // may end in a partial bin. Preserve transients in both channels.
        let base = pcm
            .chunks(DETAIL_FRAMES * 4)
            .map(|bin| {
                bin.as_chunks::<2>()
                    .0
                    .iter()
                    .map(|&b| i16::from_le_bytes(b))
                    .fold((i16::MAX, i16::MIN), |(lo, hi), s| (lo.min(s), hi.max(s)))
            })
            .collect::<Vec<_>>();
        let mut levels = self.levels.write().expect("single waveform publisher");
        if levels.is_empty() {
            levels.push(Vec::new());
        }
        let mut first = levels[0].len();
        levels[0].extend(base);
        let mut level = 0;
        while levels[level].len() > 1 {
            let next = level.saturating_add(1);
            if levels.len() == next {
                levels.push(Vec::new());
            }
            let (children, parents) = levels.split_at_mut(next);
            let parent = &mut parents[0];
            first /= 2;
            parent.truncate(first);
            parent.extend(
                children[level][first.saturating_mul(2)..]
                    .chunks(2)
                    .map(|pair| {
                        let (lo, hi) = pair[0];
                        pair.get(1)
                            .map_or((lo, hi), |&(l, h)| (lo.min(l), hi.max(h)))
                    }),
            );
            level = next;
        }
        self.frames.fetch_add(pcm.len() / 4, Ordering::Release);
    }
}

impl Analyzer for Arc<Waveform> {
    fn process(&mut self, pcm: &[u8]) {
        self.append(pcm);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::time::Duration;
    use std::time::Instant;
    use wavegraph::media::CHUNK_FRAMES;

    #[test]
    fn partial_pyramid_bins_preserve_transients_and_short_tail() {
        let waveform = Waveform::default();
        let mut first = vec![0; CHUNK_FRAMES * 4];
        let left = 4 * (DETAIL_FRAMES - 1);
        first[left..left + 2].copy_from_slice(&i16::MAX.to_le_bytes());
        let right = 4 * DETAIL_FRAMES + 2;
        first[right..right + 2].copy_from_slice(&i16::MIN.to_le_bytes());
        waveform.append(&first);
        let detail = waveform.read(0..CHUNK_FRAMES, 200).expect("published");
        assert_eq!(detail.peaks[..2], [(0, i16::MAX), (i16::MIN, 0)]);
        assert_eq!(detail.frames_per_peak, DETAIL_FRAMES);
        assert_eq!(detail.first_frame, 0);

        let mut tail = vec![0; (DETAIL_FRAMES + 1) * 4];
        let last = tail.last_mut().expect("last frame");
        *last = 1;
        waveform.append(&tail);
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
        let pool = AnalysisPool::with_background(vec![factory]).expect("start analysis workers");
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
