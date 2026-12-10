//! Portable per-track sidecars. Only analysis workers touch the filesystem.
use super::Analysis;
use alloc::sync::Weak;
use core::{
    num::NonZeroUsize,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};
use std::{
    fs::{self, File, Metadata},
    io::{self, Read},
    path::{Path, PathBuf},
    sync::OnceLock,
    time::UNIX_EPOCH,
};
use wavegraph_media::{
    Load, SAMPLE_RATE,
    waveform::{DETAIL_FRAMES, PeakPyramid},
};
use wavegraph_rbox::anlz::{self, Event, Section};
use wavegraph_rbox::sidecar::{Header, Source, TAG};

// Bump when normalization, detector semantics, or peak encoding change.
const ANALYZER_VERSION: u64 = 1;
fn stamp(meta: &Metadata) -> Option<Source> {
    let time = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some(Source {
        bytes: meta.len(),
        seconds: time.as_secs(),
        nanos: time.subsec_nanos(),
    })
}

pub(super) enum Start {
    Waiting,
    Cached,
    Analyze,
}
enum Decision {
    Hit,
    Miss(Option<Source>),
}

pub(super) struct Cache {
    path: PathBuf,
    load: Weak<Load>,
    checking: AtomicBool,
    decision: OnceLock<Decision>,
    passes: AtomicUsize,
}

impl Cache {
    pub(super) fn new(path: PathBuf, load: Weak<Load>, passes: usize) -> Self {
        Self {
            path,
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
        let stamp = load.source_metadata().and_then(stamp);
        let restored = stamp.and_then(|stamp| restore(&sidecar(&self.path), stamp));
        let (decision, start) = if let Some((pyramid, bpm, transient)) = restored {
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
        let _ = store(&self.path, *stamp, frames, bpm, transient, &window.peaks);
    }
}

fn sidecar(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".wg-anlz");
    name.into()
}

fn store(
    path: &Path,
    source: Source,
    frames: usize,
    bpm: u16,
    transient: Option<usize>,
    peaks: &[(i16, i16)],
) -> io::Result<()> {
    let length = peaks
        .len()
        .checked_mul(4)
        .and_then(|n| n.checked_add(Header::LEN + 4))
        .and_then(|n| u32::try_from(n).ok())
        .ok_or(io::ErrorKind::InvalidInput)?;
    let mut payload =
        Vec::with_capacity(usize::try_from(length).map_err(|_| io::ErrorKind::InvalidInput)?);
    let header = Header {
        revision: ANALYZER_VERSION,
        source,
        sample_rate: SAMPLE_RATE,
        frames_per_peak: u32::try_from(DETAIL_FRAMES).map_err(|_| io::ErrorKind::InvalidInput)?,
        frames: frames as u64,
        bpm_tenths: bpm,
        first_transient: transient.map(|f| f as u64),
    };
    payload.extend_from_slice(&header.to_bytes());
    for &(lo, hi) in peaks {
        payload.extend_from_slice(&lo.to_be_bytes());
        payload.extend_from_slice(&hi.to_be_bytes());
    }
    payload.extend_from_slice(&crc32fast::hash(&payload).to_be_bytes());
    let mut data = payload.as_slice();
    let dst = sidecar(path);
    let parent = dst
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    anlz::write_to(
        temp.as_file_mut(),
        &[Section::other(TAG, length)],
        |_, dst| data.read(dst),
    )?;
    if stamp(&fs::metadata(path)?) == Some(source) {
        temp.persist(dst)?;
    }
    Ok(())
}

fn restore(path: &Path, source: Source) -> Option<(PeakPyramid, u16, Option<usize>)> {
    let file = File::open(path).ok()?;
    let bytes = file.metadata().ok()?.len();
    // The on-disk length limits allocations even if the tag advertises 4 GiB.
    let mut payload = Vec::new();
    let mut valid = true;
    anlz::read_from(file, |event| match event {
        Event::Other {
            tag: TAG,
            header_extra: 0,
            offset,
            total,
            data,
        } if valid
            && u64::from(total) + 40 == bytes
            && usize::try_from(offset).ok() == Some(payload.len()) =>
        {
            if payload.try_reserve(data.len()).is_ok() {
                payload.extend_from_slice(data);
            } else {
                valid = false;
            }
        }
        _ => valid = false,
    })
    .ok()?;
    if !valid {
        return None;
    }
    let (data, checksum) = payload.split_last_chunk::<4>()?;
    if crc32fast::hash(data) != u32::from_be_bytes(*checksum) {
        return None;
    }
    let (header, bins) = data.split_first_chunk::<{ Header::LEN }>()?;
    let header = Header::from_bytes(header)?;
    if header.revision != ANALYZER_VERSION
        || header.source != source
        || header.sample_rate != SAMPLE_RATE
        || usize::try_from(header.frames_per_peak).ok()? != DETAIL_FRAMES
    {
        return None;
    }
    let frames = usize::try_from(header.frames).ok()?;
    let bpm = header.bpm_tenths;
    let (pairs, tail) = bins.as_chunks::<4>();
    if frames == 0
        || !tail.is_empty()
        || pairs.len() != frames.div_ceil(DETAIL_FRAMES)
        || (bpm != 0 && !(600..=2000).contains(&bpm))
    {
        return None;
    }
    let transient = header
        .first_transient
        .map(usize::try_from)
        .transpose()
        .ok()?;
    let peaks = pairs
        .iter()
        .map(|&[a, b, c, d]| (i16::from_be_bytes([a, b]), i16::from_be_bytes([c, d])))
        .collect();
    Some((
        PeakPyramid::from_peaks(NonZeroUsize::new(DETAIL_FRAMES)?, frames, peaks)?,
        bpm,
        transient,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::AnalysisPool;
    use alloc::sync::Arc;
    use core::time::Duration;
    use std::time::Instant;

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
        let run = |pool: &AnalysisPool| -> io::Result<(Arc<Load>, Arc<Analysis>)> {
            let notify = pool.clone();
            let load = Load::open_with_notify(&path, move || notify.wake())?;
            let analysis = pool.track_file(&load, path.clone());
            Ok((load, analysis))
        };
        let pool = AnalysisPool::new()?;
        let (first, a) = run(&pool)?;
        wait_for(|| sidecar(&path).is_file());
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
        let stamp = stamp(&fs::metadata(&path)?).expect("source timestamp");
        wait_for(|| restore(&sidecar(&path), stamp).is_some());
        let bytes = fs::read(sidecar(&path))?;
        let mut damaged = bytes;
        let last = damaged.last_mut().expect("checksum");
        *last ^= 1;
        fs::write(sidecar(&path), damaged)?;
        assert!(restore(&sidecar(&path), stamp).is_none());
        let (_fourth, d) = run(&pool)?;
        wait_for(|| d.tempo.snapshot().1 && restore(&sidecar(&path), stamp).is_some());
        Ok(())
    }

    #[test]
    fn native_cache_preserves_nonbeat_transient_and_asymmetric_peaks() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("pickup.mp3");
        fs::write(&path, b"test source")?;
        let stamp = stamp(&fs::metadata(&path)?).expect("source stamp");
        let peaks = [(-721, 142), (-807, 988), (-2, 731)];
        let frames = DETAIL_FRAMES * 2 + 1;
        store(&path, stamp, frames, 1280, Some(19), &peaks)?;
        let (pyramid, bpm, transient) = restore(&sidecar(&path), stamp).expect("valid cache");
        assert_eq!((bpm, transient), (1280, Some(19)));
        assert_eq!(
            pyramid.read(0..frames, frames).expect("detail").peaks,
            peaks
        );
        Ok(())
    }
}
