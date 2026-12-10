//! Analysis files associated with one recording.
mod cues;
mod rekordbox;
use crate::{
    MusicalMetadata, SAMPLE_RATE, TrackSource,
    key::{Key, Mode},
    source::open_regular,
    waveform::{DETAIL_FRAMES, PeakPyramid},
};
use alloc::sync::Arc;
use core::num::{NonZeroU16, NonZeroUsize};
pub use cues::{HotCueFile, HotCues};
pub(crate) use rekordbox::associate;
pub use rekordbox::{AnalysisKind, RekordboxAnalysis};
use std::{
    ffi::{OsStr, OsString},
    fs::{File, Metadata},
    io::{self, BufReader, Read},
    time::UNIX_EPOCH,
};
use wavegraph_rbox::anlz::{self, Section};
/// Size and modification time of the recording opened by the decoder.
pub use wavegraph_rbox::sidecar::Source as SourceStamp;
use wavegraph_rbox::sidecar::{Header, TAG, TAG_WITH_KEY};

/// Whether key analysis has run for this version of the recording.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum CachedKey {
    /// This cache predates key persistence.
    Unanalyzed,
    /// Completed result, including inconclusive tonal evidence.
    Analyzed(Option<Key>),
}

/// Per-recording native cache and any companion files from a rekordbox export.
#[derive(Debug, Clone)]
pub struct AnalysisFiles {
    pub(crate) source: TrackSource,
    pub(crate) rekordbox: Option<Arc<RekordboxAnalysis>>,
    tagged_tempo: Option<NonZeroU16>,
}

/// WaveGraph analysis reconstructed from a valid native sidecar.
#[derive(Debug)]
pub struct CachedAnalysis {
    /// Multi-resolution waveform built from the original signed peak pairs.
    pub waveform: PeakPyramid,
    /// Native detector tempo in tenths of a BPM, or zero for an unknown tempo.
    pub bpm_tenths: u16,
    /// Key analysis stored with the waveform.
    pub key: CachedKey,
    /// First acoustic transient in normalized PCM frames.
    pub first_transient: Option<usize>,
}

impl AnalysisFiles {
    /// Use the WaveGraph sidecar beside this recording.
    #[must_use]
    pub fn adjacent(source: TrackSource) -> Self {
        Self {
            source,
            rekordbox: None,
            tagged_tempo: None,
        }
    }

    /// Imported vendor analysis associated with this recording, if available.
    #[must_use]
    pub fn rekordbox(&self) -> Option<&RekordboxAnalysis> {
        self.rekordbox.as_deref()
    }

    /// Source tempo in tenths of a BPM from a constant beat grid, catalog or file tag.
    #[must_use]
    pub fn bpm_tenths(&self) -> Option<NonZeroU16> {
        self.rekordbox()
            .and_then(RekordboxAnalysis::constant_bpm)
            .or(self.tagged_tempo)
    }

    /// Read a complete cache for the opened version of the recording.
    /// A missing, corrupted or obsolete cache is a miss.
    #[must_use]
    pub fn read(&self, stamp: SourceStamp) -> Option<CachedAnalysis> {
        let mut cache = NativeCache::open(self.open_sidecar()?, stamp)?;
        let peaks = cache.read_peaks(true)?;
        Some(CachedAnalysis {
            waveform: PeakPyramid::from_peaks(
                NonZeroUsize::new(DETAIL_FRAMES)?,
                cache.frames,
                peaks,
            )?,
            bpm_tenths: cache.header.bpm_tenths,
            first_transient: cache
                .header
                .first_transient
                .map(usize::try_from)
                .transpose()
                .ok()?,
            key: cache.key,
        })
    }

    fn open_sidecar(&self) -> Option<File> {
        self.source
            .in_parent(|dir, name| open_regular(dir, &sidecar(name)))
            .ok()
    }

    /// Read just the persisted BPM and key for a browser scan. Legacy caches
    /// require a streaming checksum pass, but never a peak pyramid.
    #[must_use]
    pub fn cached_metadata(&self) -> Option<MusicalMetadata> {
        let file = self.open_sidecar()?;
        let stamp = source_stamp(&self.source.open().ok()?.metadata().ok()?)?;
        let mut cache = NativeCache::open(file, stamp)?;
        let key = match cache.key {
            CachedKey::Analyzed(key) => key,
            CachedKey::Unanalyzed => {
                cache.read_peaks(false)?;
                None
            }
        };
        Some(MusicalMetadata {
            bpm_tenths: NonZeroU16::new(cache.header.bpm_tenths),
            key,
        })
    }

    /// Publish a completed analysis beside the recording using atomic replacement.
    /// # Errors
    /// Reports invalid peak geometry, storage errors or a changed recording.
    pub fn write(
        &self,
        source: SourceStamp,
        frames: usize,
        bpm: u16,
        transient: Option<usize>,
        peaks: &[(i16, i16)],
    ) -> io::Result<()> {
        self.write_cache(source, frames, bpm, transient, CachedKey::Unanalyzed, peaks)
    }

    /// Atomically publish completed native tempo, key, transient and waveform analysis.
    /// # Errors
    /// Reports invalid analysis, storage errors or a changed recording.
    pub fn write_analyzed(
        &self,
        source: SourceStamp,
        frames: usize,
        musical: MusicalMetadata,
        transient: Option<usize>,
        peaks: &[(i16, i16)],
    ) -> io::Result<()> {
        self.write_cache(
            source,
            frames,
            musical.bpm_tenths.map_or(0, NonZeroU16::get),
            transient,
            CachedKey::Analyzed(musical.key),
            peaks,
        )
    }

    fn write_cache(
        &self,
        source: SourceStamp,
        frames: usize,
        bpm: u16,
        transient: Option<usize>,
        key: CachedKey,
        peaks: &[(i16, i16)],
    ) -> io::Result<()> {
        if frames == 0
            || peaks.len() != frames.div_ceil(DETAIL_FRAMES)
            || transient.is_some_and(|n| n >= frames)
            || (bpm != 0 && !(600..=2000).contains(&bpm))
            || peaks.iter().any(|(lo, hi)| lo > hi)
        {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        self.source.in_parent(|dir, name| {
            let mut temp = cap_tempfile::TempFile::new(dir)?;
            write_to(
                temp.as_file_mut(),
                source,
                frames,
                bpm,
                transient,
                key,
                peaks,
            )?;
            if source_stamp(&open_regular(dir, name)?.metadata()?) != Some(source) {
                return Err(io::Error::other("recording changed during analysis"));
            }
            temp.replace(sidecar(name))
        })
    }
}
fn sidecar(name: &OsStr) -> OsString {
    let mut out = name.to_owned();
    out.push(".wg-anlz");
    out
}
const MAX_CACHE_BYTES: u64 = 64 * 1024 * 1024;
// Bump when normalization, detector semantics, or peak encoding change.
const ANALYZER_VERSION: u64 = 1;
/// Stamp the actual file handle used by the decoder.
#[must_use]
pub fn source_stamp(meta: &Metadata) -> Option<SourceStamp> {
    let time = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some(SourceStamp {
        bytes: meta.len(),
        seconds: time.as_secs(),
        nanos: time.subsec_nanos(),
    })
}

fn write_to(
    output: impl io::Write,
    source: SourceStamp,
    frames: usize,
    bpm: u16,
    transient: Option<usize>,
    key: CachedKey,
    peaks: &[(i16, i16)],
) -> io::Result<()> {
    let (tag, extra) = match key {
        CachedKey::Unanalyzed => (TAG, 0),
        CachedKey::Analyzed(_) => (TAG_WITH_KEY, 5),
    };
    let length = peaks
        .len()
        .checked_mul(4)
        .and_then(|n| n.checked_add(Header::LEN + 4))
        .and_then(|n| n.checked_add(extra))
        .and_then(|n| u32::try_from(n).ok())
        .ok_or(io::ErrorKind::InvalidInput)?;
    if u64::from(length) + 40 > MAX_CACHE_BYTES {
        return Err(io::ErrorKind::InvalidInput.into());
    }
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
    if let CachedKey::Analyzed(key) = key {
        payload.push(key.map_or(0, |k| {
            let first: u8 = if k.mode() == Mode::Major { 1 } else { 13 };
            first.saturating_add(k.tonic())
        }));
        payload.extend_from_slice(&crc32fast::hash(&payload).to_be_bytes());
    }
    for &(lo, hi) in peaks {
        payload.extend_from_slice(&lo.to_be_bytes());
        payload.extend_from_slice(&hi.to_be_bytes());
    }
    payload.extend_from_slice(&crc32fast::hash(&payload).to_be_bytes());
    let mut data = payload.as_slice();
    anlz::write_to(output, &[Section::other(tag, length)], |_, dst| {
        data.read(dst)
    })
}
/// Reader for the canonical single-section PMAI files emitted by `write_to`.
struct NativeCache {
    file: BufReader<File>,
    hash: crc32fast::Hasher,
    header: Header,
    frames: usize,
    key: CachedKey,
}

impl NativeCache {
    fn open(file: File, source: SourceStamp) -> Option<Self> {
        let len = u32::try_from(file.metadata().ok()?.len()).ok()?;
        if u64::from(len) > MAX_CACHE_BYTES {
            return None;
        }
        let mut file = BufReader::new(file);
        let mut prefix = [0; 40];
        file.read_exact(&mut prefix).ok()?;
        // 28-byte container header followed by one 12-byte section header.
        if &prefix[..4] != b"PMAI"
            || prefix[4..8] != 28u32.to_be_bytes()
            || prefix[8..12] != len.to_be_bytes()
            || prefix[32..36] != 12u32.to_be_bytes()
            || prefix[36..40] != len.checked_sub(28)?.to_be_bytes()
        {
            return None;
        }
        let mut bytes = [0; Header::LEN];
        file.read_exact(&mut bytes).ok()?;
        let header = Header::from_bytes(&bytes)?;
        if header.revision != ANALYZER_VERSION
            || header.source != source
            || header.sample_rate != SAMPLE_RATE
            || usize::try_from(header.frames_per_peak).ok()? != DETAIL_FRAMES
            || (header.bpm_tenths != 0 && !(600..=2000).contains(&header.bpm_tenths))
        {
            return None;
        }
        let mut hash = crc32fast::Hasher::new();
        hash.update(&bytes);
        let (key, extra) = match prefix[28..32].try_into().ok()? {
            TAG => (CachedKey::Unanalyzed, 0),
            TAG_WITH_KEY => {
                let mut code = [0];
                let mut checksum = [0; 4];
                file.read_exact(&mut code).ok()?;
                file.read_exact(&mut checksum).ok()?;
                hash.update(&code);
                if hash.clone().finalize() != u32::from_be_bytes(checksum) {
                    return None;
                }
                hash.update(&checksum);
                let key = match code[0] {
                    0 => None,
                    n @ 1..=12 => Key::new(n.checked_sub(1)?, Mode::Major),
                    n @ 13..=24 => Key::new(n.checked_sub(13)?, Mode::Minor),
                    _ => return None,
                };
                (CachedKey::Analyzed(key), 5)
            }
            _ => return None,
        };
        let frames = usize::try_from(header.frames).ok()?;
        let bins_len = frames.div_ceil(DETAIL_FRAMES).checked_mul(4)?;
        if bins_len
            .checked_add(40 + Header::LEN + 4)?
            .checked_add(extra)?
            != usize::try_from(len).ok()?
        {
            return None;
        }
        Some(Self {
            file,
            hash,
            header,
            frames,
            key,
        })
    }

    #[allow(
        clippy::arithmetic_side_effects,
        reason = "Each chunk is bounded by both the remaining bin count and the buffer length divided by four."
    )]
    fn read_peaks(&mut self, retain: bool) -> Option<Vec<(i16, i16)>> {
        let mut bins = self.frames.div_ceil(DETAIL_FRAMES);
        let mut peaks = Vec::new();
        if retain {
            peaks.try_reserve_exact(bins).ok()?;
        }
        let mut buf = [0; 4096];
        while bins > 0 {
            let count = bins.min(buf.len() / 4);
            let chunk = &mut buf[..count * 4];
            self.file.read_exact(chunk).ok()?;
            self.hash.update(chunk);
            if retain {
                peaks.extend(
                    chunk.as_chunks::<4>().0.iter().map(|&[a, b, c, d]| {
                        (i16::from_be_bytes([a, b]), i16::from_be_bytes([c, d]))
                    }),
                );
            }
            bins -= count;
        }
        let mut checksum = [0; 4];
        self.file.read_exact(&mut checksum).ok()?;
        (self.hash.clone().finalize() == u32::from_be_bytes(checksum)).then_some(peaks)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn native_cache_preserves_nonbeat_transient_and_asymmetric_peaks() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("pickup.mp3");
        fs::write(&path, b"test source")?;
        let stamp = source_stamp(&fs::metadata(&path)?).expect("source stamp");
        let peaks = [(-721, 142), (-807, 988), (-2, 731)];
        let frames = DETAIL_FRAMES * 2 + 1;
        let files = AnalysisFiles::adjacent(TrackSource::local(&path));
        files.write(stamp, frames, 1280, Some(19), &peaks)?;
        let CachedAnalysis {
            waveform: pyramid,
            bpm_tenths: bpm,
            first_transient: transient,
            key,
        } = files.read(stamp).expect("valid cache");
        assert_eq!(key, CachedKey::Unanalyzed);
        assert_eq!(
            files.cached_metadata().expect("legacy BPM").bpm_tenths,
            NonZeroU16::new(1280)
        );
        assert_eq!((bpm, transient), (1280, Some(19)));
        assert_eq!(
            pyramid.read(0..frames, frames).expect("detail").peaks,
            peaks
        );
        Ok(())
    }

    #[test]
    fn browser_checks_the_key_header_and_source_independently_of_waveform_bins() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("song.wav");
        fs::write(&path, b"source")?;
        let stamp = source_stamp(&fs::metadata(&path)?).expect("stamp");
        let files = AnalysisFiles::adjacent(TrackSource::local(&path));
        let musical = MusicalMetadata {
            bpm_tenths: NonZeroU16::new(1275),
            key: Key::from_label("Dbm"),
        };
        files.write_analyzed(stamp, 1, musical, None, &[(-1, 2)])?;
        assert_eq!(files.cached_metadata(), Some(musical));
        assert_eq!(
            files.read(stamp).expect("cache").key,
            CachedKey::Analyzed(musical.key)
        );
        let sidecar = dir.path().join("song.wav.wg-anlz");
        let mut bytes = fs::read(&sidecar)?;
        *bytes.last_mut().expect("CRC") ^= 1;
        fs::write(&sidecar, &bytes)?;
        assert_eq!(files.cached_metadata(), Some(musical));
        assert!(files.read(stamp).is_none());
        bytes[40 + Header::LEN] ^= 1;
        fs::write(&sidecar, &bytes)?;
        assert!(files.cached_metadata().is_none());
        files.write_analyzed(stamp, 1, musical, None, &[(-1, 2)])?;
        fs::write(path, b"replacement")?;
        assert!(files.cached_metadata().is_none());
        Ok(())
    }
}
