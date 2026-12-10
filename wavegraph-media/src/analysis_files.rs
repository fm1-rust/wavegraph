//! Analysis files associated with one recording.
mod cues;
mod rekordbox;
use crate::{
    SAMPLE_RATE, TrackSource,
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
    io::{self, Read},
    time::UNIX_EPOCH,
};
use wavegraph_rbox::anlz::{self, Event, Section};
/// Size and modification time of the recording opened by the decoder.
pub use wavegraph_rbox::sidecar::Source as SourceStamp;
use wavegraph_rbox::sidecar::{Header, TAG};

/// Per-recording native cache and any companion files from a rekordbox export.
#[derive(Debug, Clone)]
pub struct AnalysisFiles {
    pub(crate) source: TrackSource,
    pub(crate) rekordbox: Option<Arc<RekordboxAnalysis>>,
    catalog_tempo: Option<NonZeroU16>,
}

/// WaveGraph analysis reconstructed from a valid native sidecar.
#[derive(Debug)]
pub struct CachedAnalysis {
    /// Multi-resolution waveform built from the original signed peak pairs.
    pub waveform: PeakPyramid,
    /// Native detector tempo in tenths of a BPM, or zero for an unknown tempo.
    pub bpm_tenths: u16,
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
            catalog_tempo: None,
        }
    }

    /// Imported vendor analysis associated with this recording, if available.
    #[must_use]
    pub fn rekordbox(&self) -> Option<&RekordboxAnalysis> {
        self.rekordbox.as_deref()
    }

    /// Single display tempo in tenths of a BPM, from a constant beat grid or the device catalog.
    #[must_use]
    pub fn bpm_tenths(&self) -> Option<NonZeroU16> {
        self.rekordbox()
            .and_then(RekordboxAnalysis::constant_bpm)
            .or(self.catalog_tempo)
    }

    /// Read a complete cache for the opened version of the recording.
    /// A missing, corrupted or obsolete cache is a miss.
    #[must_use]
    pub fn read(&self, stamp: SourceStamp) -> Option<CachedAnalysis> {
        let file = self
            .source
            .in_parent(|dir, name| open_regular(dir, &sidecar(name)))
            .ok()?;
        restore(file, stamp)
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
            write_to(temp.as_file_mut(), source, frames, bpm, transient, peaks)?;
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
    peaks: &[(i16, i16)],
) -> io::Result<()> {
    let length = peaks
        .len()
        .checked_mul(4)
        .and_then(|n| n.checked_add(Header::LEN + 4))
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
    for &(lo, hi) in peaks {
        payload.extend_from_slice(&lo.to_be_bytes());
        payload.extend_from_slice(&hi.to_be_bytes());
    }
    payload.extend_from_slice(&crc32fast::hash(&payload).to_be_bytes());
    let mut data = payload.as_slice();
    anlz::write_to(output, &[Section::other(TAG, length)], |_, dst| {
        data.read(dst)
    })
}
fn restore(file: File, source: SourceStamp) -> Option<CachedAnalysis> {
    let bytes = file.metadata().ok()?.len();
    if bytes > MAX_CACHE_BYTES {
        return None;
    }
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
    if transient.is_some_and(|n| n >= frames) {
        return None;
    }
    Some(CachedAnalysis {
        waveform: PeakPyramid::from_peaks(NonZeroUsize::new(DETAIL_FRAMES)?, frames, peaks)?,
        bpm_tenths: bpm,
        first_transient: transient,
    })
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
        } = files.read(stamp).expect("valid cache");
        assert_eq!((bpm, transient), (1280, Some(19)));
        assert_eq!(
            pyramid.read(0..frames, frames).expect("detail").peaks,
            peaks
        );
        Ok(())
    }
}
