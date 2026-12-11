//! WaveGraph's private per-track analysis record inside an ANLZ container.
//!
//! A `WG01` payload holds a fixed header, one big-endian signed i16 minimum
//! and maximum per peak bin (including the final partial bin), then a four-byte
//! big-endian IEEE CRC-32 over the header and bins. This layout can be produced
//! or consumed a sector at a time on the same PCM frame clock as the analyzer.
//!
//! `WG02` follows the same layout with five additional bytes immediately
//! after the header. The first byte holds the analyzed key (0 unknown,
//! 1–12 major and 13–24 minor, each counting semitones from C). The next
//! four hold the big-endian CRC-32 of the header and key byte. Browsers
//! can verify the musical metadata without reading the waveform. The final
//! CRC-32 still covers the entire preceding payload.
//!
//! `WG03` retains the `WG02` header and appends the mean absolute bass,
//! midrange, and treble amplitudes to each peak pair as three big-endian u16s.

/// Private tag used in WaveGraph sidecars.
pub const TAG: [u8; 4] = *b"WG01";
/// WaveGraph sidecar with a separately checksummed BPM and key header.
pub const TAG_WITH_KEY: [u8; 4] = *b"WG02";
/// WaveGraph sidecar with spectral amplitudes in each peak record.
pub const TAG_WITH_BANDS: [u8; 4] = *b"WG03";

/// Portable source identity. Timestamps are relative to the Unix epoch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Source {
    /// Encoded file length.
    pub bytes: u64,
    /// Whole seconds of the last modification time.
    pub seconds: u64,
    /// Subsecond portion of the modification time.
    pub nanos: u32,
}

/// Identity, geometry, and timing of a completed analysis.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Header {
    /// Revision of the decoder and analysis algorithms used to produce this record.
    pub revision: u64,
    /// File analyzed.
    pub source: Source,
    /// Sample rate of decoded PCM.
    pub sample_rate: u32,
    /// Frames in a full finest-resolution peak.
    pub frames_per_peak: u32,
    /// Total number of decoded frames.
    pub frames: u64,
    /// Tempo in tenths of BPM. Zero means the detector found no estimate.
    pub bpm_tenths: u16,
    /// First acoustic attack on the decoded frame clock, when detected.
    pub first_transient: Option<u64>,
}

impl Header {
    /// Encoded header size in bytes.
    pub const LEN: usize = 72;

    /// Encode the nine big-endian words preceding the peak records.
    #[must_use]
    pub fn to_bytes(self) -> [u8; Self::LEN] {
        let fields = [
            self.revision,
            self.source.bytes,
            self.source.seconds,
            u64::from(self.source.nanos),
            u64::from(self.sample_rate),
            u64::from(self.frames_per_peak),
            self.frames,
            u64::from(self.bpm_tenths),
            self.first_transient.unwrap_or(u64::MAX),
        ];
        let mut out = [0; Self::LEN];
        for (chunk, word) in out.as_chunks_mut::<8>().0.iter_mut().zip(fields) {
            chunk.copy_from_slice(&word.to_be_bytes());
        }
        out
    }

    /// Decode a header, checking the timestamp, frame geometry, and attack position.
    #[must_use]
    pub fn from_bytes(bytes: &[u8; Self::LEN]) -> Option<Self> {
        let fields: [u64; 9] =
            core::array::from_fn(|i| u64::from_be_bytes(bytes.as_chunks::<8>().0[i]));
        let [
            revision,
            size,
            seconds,
            nanos,
            rate,
            stride,
            frames,
            bpm,
            anchor,
        ] = fields;
        if nanos >= 1_000_000_000
            || rate == 0
            || stride == 0
            || frames == 0
            || (anchor != u64::MAX && anchor >= frames)
        {
            return None;
        }
        Some(Self {
            revision,
            source: Source {
                bytes: size,
                seconds,
                nanos: u32::try_from(nanos).ok()?,
            },
            sample_rate: u32::try_from(rate).ok()?,
            frames_per_peak: u32::try_from(stride).ok()?,
            frames,
            bpm_tenths: u16::try_from(bpm).ok()?,
            first_transient: (anchor != u64::MAX).then_some(anchor),
        })
    }
}
