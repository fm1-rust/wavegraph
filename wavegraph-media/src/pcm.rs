//! Decode one page at a time. Only the decoder worker owns this state.

use crate::SAMPLE_RATE;
use core::mem;
use std::{io, path::Path, sync::LazyLock};
use symphonia::core::{
    audio::SampleBuffer,
    codecs::{self, CodecType, Decoder},
    errors::Error,
    formats::{FormatReader, Track, util::trim_packet},
    io::MediaSourceStream,
    probe::{Hint, Probe, ProbeResult},
};

use super::CHUNK_FRAMES;

const CHUNK_BYTES: usize = CHUNK_FRAMES * 4;

pub(super) struct PcmReader {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    track_id: u32,
    delay: Option<u32>,
    source_frames: Option<u64>,
    aiff_frames_left: Option<u64>,
    estimate: Option<usize>,
    resampler: Option<Resampler>,
    converted: Option<SampleBuffer<i16>>,
    pcm: Vec<u8>,
    eof: bool,
}

// Register the containers selected by WaveGraph even if another dependency
// enables additional Symphonia features in the same binary.
static FORMATS: LazyLock<Probe> = LazyLock::new(|| {
    let mut probe = Probe::default();
    probe.register_all::<symphonia_metadata::id3v2::Id3v2Reader>();
    #[cfg(feature = "mp3")]
    probe.register_all::<symphonia::default::formats::MpaReader>();
    #[cfg(feature = "wav")]
    probe.register_all::<symphonia::default::formats::WavReader>();
    #[cfg(feature = "aiff")]
    probe.register_all::<symphonia::default::formats::AiffReader>();
    #[cfg(feature = "flac")]
    probe.register_all::<symphonia::default::formats::FlacReader>();
    #[cfg(feature = "vorbis")]
    probe.register_all::<symphonia::default::formats::OggReader>();
    #[cfg(any(feature = "aac", feature = "alac"))]
    probe.register_all::<symphonia::default::formats::IsoMp4Reader>();
    #[cfg(feature = "aac")]
    {
        use symphonia::core::{
            io::ReadOnlySource,
            probe::{Instantiate, QueryDescriptor},
        };
        use symphonia::default::formats::AdtsReader;
        // Raw AAC has no duration header. Symphonia 0.5's seek-based estimate
        // can underflow when leading tags take up most of the file. Stream
        // from the first ADTS frame; the clip publishes its duration at EOF.
        for descriptor in AdtsReader::query() {
            let mut adts = *descriptor;
            adts.inst = Instantiate::Format(|stream, opts| {
                let source = MediaSourceStream::new(
                    Box::new(ReadOnlySource::new(stream)),
                    Default::default(),
                );
                Ok(Box::new(AdtsReader::try_new(source, opts)?))
            });
            probe.register(&adts);
        }
    }
    probe
});

pub(super) fn probe(path: &Path, stream: MediaSourceStream) -> Result<ProbeResult, Error> {
    let mut hint = Hint::new();
    if let Some(extension) = path.extension().and_then(|ext| ext.to_str()) {
        hint.with_extension(extension);
    }
    FORMATS.format(&hint, stream, &Default::default(), &Default::default())
}

fn codec_enabled(codec: CodecType) -> bool {
    match codec {
        codecs::CODEC_TYPE_MP3 => cfg!(feature = "mp3"),
        codecs::CODEC_TYPE_FLAC => cfg!(feature = "flac"),
        codecs::CODEC_TYPE_VORBIS => cfg!(feature = "vorbis"),
        codecs::CODEC_TYPE_AAC => cfg!(feature = "aac"),
        codecs::CODEC_TYPE_ALAC => cfg!(feature = "alac"),
        #[cfg(any(feature = "wav", feature = "aiff"))]
        _ => symphonia::default::codecs::PcmDecoder::supported_codecs()
            .iter()
            .any(|descriptor| descriptor.codec == codec),
        #[cfg(not(any(feature = "wav", feature = "aiff")))]
        _ => false,
    }
}

/// An MP4 can also contain video, subtitles, or audio with a disabled codec.
pub(super) fn audio_track(format: &dyn FormatReader) -> Result<&Track, Error> {
    format
        .tracks()
        .iter()
        .find(|track| {
            let params = &track.codec_params;
            codec_enabled(params.codec)
                && params
                    .channels
                    .is_none_or(|channels| (1..=2).contains(&channels.count()))
        })
        .ok_or(Error::Unsupported(
            "no supported mono or stereo audio track",
        ))
}

impl PcmReader {
    pub(super) fn open(
        format: Box<dyn FormatReader>,
        aiff_frames: Option<u64>,
    ) -> Result<Self, Error> {
        let track = audio_track(format.as_ref())?;
        let params = &track.codec_params;
        // Only an explicit delay or padding justifies clipping packet data.
        // A headerless VBR MP3 may report an estimate shorter than the track.
        let delay = params.delay.or(params.padding.map(|_| 0));
        let source_frames = aiff_frames.or(params.n_frames).and_then(|n| {
            n.checked_sub(u64::from(params.delay.unwrap_or(0)))?
                .checked_sub(u64::from(params.padding.unwrap_or(0)))
        });
        // In MP4, packet timestamps use the track timescale, which can differ
        // from the sample rate encoded in the audio stream.
        let estimate = source_frames.and_then(|frames| {
            let (numer, denom) = match params.time_base {
                Some(base) => (base.numer, base.denom),
                None => (1, params.sample_rate?),
            };
            let count = frames
                .checked_mul(u64::from(numer))?
                .checked_mul(u64::from(SAMPLE_RATE))?;
            if denom == 0 {
                return None;
            }
            usize::try_from(count.div_ceil(u64::from(denom))).ok()
        });
        Ok(Self {
            decoder: symphonia::default::get_codecs().make(params, &Default::default())?,
            track_id: track.id,
            delay,
            source_frames,
            aiff_frames_left: aiff_frames,
            estimate,
            format,
            resampler: None,
            converted: None,
            pcm: Vec::new(),
            eof: false,
        })
    }

    /// Headers may supply an exact duration, a bitrate estimate, or neither.
    pub(super) fn estimated_frames(&self) -> Option<usize> {
        self.estimate
    }

    /// Return a full page, a short final page, or EOF. The caller can publish
    /// each page immediately and check cancellation before reading the next.
    pub(super) fn next_chunk(&mut self) -> Result<Option<Vec<u8>>, Error> {
        while self.pcm.len() < CHUNK_BYTES && !self.eof {
            self.read_packet()?;
        }
        if self.pcm.is_empty() {
            return Ok(None);
        }
        if self.pcm.len() <= CHUNK_BYTES {
            return Ok(Some(mem::take(&mut self.pcm)));
        }
        Ok(Some(self.pcm.drain(..CHUNK_BYTES).collect()))
    }

    fn read_packet(&mut self) -> Result<(), Error> {
        let mut packet = match self.format.next_packet() {
            Err(Error::IoError(e)) if e.kind() == io::ErrorKind::UnexpectedEof => {
                if let Some(resampler) = &mut self.resampler {
                    resampler.finish(&mut self.pcm);
                }
                self.eof = true;
                return Ok(());
            }
            result => result?,
        };
        if packet.track_id() != self.track_id {
            return Ok(());
        }
        if let Some(delay) = self.delay {
            trim_packet(&mut packet, delay, self.source_frames);
        }
        let audio = self.decoder.decode(&packet)?;
        let spec = *audio.spec();
        if spec.rate == 0 {
            return Err(Error::DecodeError("missing audio sample rate"));
        }
        let resampler = self
            .resampler
            .get_or_insert_with(|| Resampler::new(spec.rate));
        if spec.rate != resampler.source_rate {
            return Err(Error::Unsupported("sample rate changed during track"));
        }
        let channels = spec.channels.count();
        if !(1..=2).contains(&channels) {
            return Err(Error::Unsupported("expected mono or stereo audio"));
        }
        let buffer = self
            .converted
            .get_or_insert_with(|| SampleBuffer::new(audio.capacity() as u64, spec));
        let decoded_frames = audio.frames();
        if buffer.capacity() < decoded_frames.saturating_mul(channels) {
            *buffer = SampleBuffer::new(audio.capacity() as u64, spec);
        }
        buffer.copy_interleaved_ref(audio);
        // Symphonia 0.5 counts the eight SSND header bytes as extra audio.
        // Respect COMM's exact frame count when another chunk follows SSND.
        let mut samples = buffer.samples();
        if let Some(remaining) = &mut self.aiff_frames_left {
            let frames = decoded_frames.min(usize::try_from(*remaining).unwrap_or(usize::MAX));
            samples = &samples[..frames.saturating_mul(channels)];
            *remaining = remaining.saturating_sub(frames as u64);
        }
        if channels == 1 {
            resampler.push(samples.iter().map(|&s| [s, s]), &mut self.pcm);
        } else {
            resampler.push(samples.as_chunks::<2>().0.iter().copied(), &mut self.pcm);
        }
        if self.aiff_frames_left == Some(0) {
            resampler.finish(&mut self.pcm);
            self.eof = true;
        }
        Ok(())
    }
}

struct Resampler {
    source_rate: u32,
    phase: i64,
    previous: Option<[i16; 2]>,
}

impl Resampler {
    fn new(source_rate: u32) -> Self {
        Self {
            source_rate,
            phase: 0,
            previous: None,
        }
    }

    fn push(&mut self, frames: impl Iterator<Item = [i16; 2]>, out: &mut Vec<u8>) {
        if self.source_rate == SAMPLE_RATE {
            out.extend(frames.flatten().flat_map(i16::to_le_bytes));
            return;
        }
        for frame in frames {
            if let Some(previous) = self.previous.replace(frame) {
                self.interval(previous, frame, out);
            }
        }
    }

    fn finish(&mut self, out: &mut Vec<u8>) {
        if let Some(last) = self.previous.take() {
            self.interval(last, last, out);
        }
    }

    #[allow(
        clippy::arithmetic_side_effects,
        reason = "The phase fits the sum of two u32 rates; linear interpolation stays between the PCM16 endpoints."
    )]
    fn interval(&mut self, a: [i16; 2], b: [i16; 2], out: &mut Vec<u8>) {
        let rate = i64::from(SAMPLE_RATE);
        while self.phase < rate {
            for (first, next) in a.into_iter().zip(b) {
                let delta = i64::from(next) - i64::from(first);
                let value = i64::from(first) + delta * self.phase / rate;
                out.extend_from_slice(
                    &i16::try_from(value)
                        .expect("interpolated PCM16")
                        .to_le_bytes(),
                );
            }
            self.phase += i64::from(self.source_rate);
        }
        self.phase -= rate;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "aac")]
    #[test]
    fn adts_after_a_large_leading_tag_streams_without_a_duration_estimate() -> Result<(), Error> {
        // An ID3v2.3 tag containing 16 KiB of padding precedes a much shorter song.
        let mut tagged = b"ID3\x03\0\0\x00\x01\x00\x00".to_vec();
        tagged.resize(10 + 16_384, 0);
        tagged.extend_from_slice(include_bytes!("../tests/fixtures/raw.aac"));
        let stream = MediaSourceStream::new(Box::new(io::Cursor::new(tagged)), Default::default());
        let mut reader = PcmReader::open(probe(Path::new("short.aac"), stream)?.format, None)?;
        assert!(reader.estimated_frames().is_none());
        assert!(reader.next_chunk()?.is_some());
        Ok(())
    }

    #[cfg(feature = "mp3")]
    #[test]
    fn first_playable_page_does_not_require_duration_or_the_rest_of_the_file() -> Result<(), Error>
    {
        use io::Read as _;
        use symphonia::core::io::ReadOnlySource;

        struct Unavailable;

        impl io::Read for Unavailable {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::ErrorKind::WouldBlock.into())
            }
        }

        let mut frame = [0_u8; 417];
        frame[..4].copy_from_slice(&[0xff, 0xfb, 0x90, 0x00]);
        let source = ReadOnlySource::new(io::Cursor::new(frame.repeat(32)).chain(Unavailable));
        let stream = MediaSourceStream::new(Box::new(source), Default::default());
        let mut reader = PcmReader::open(probe(Path::new("set.mp3"), stream)?.format, None)?;
        assert!(reader.estimated_frames().is_none());
        let first = reader
            .next_chunk()?
            .expect("playable while input is pending");
        assert_eq!(first.len(), CHUNK_BYTES);
        Ok(())
    }

    #[test]
    fn packet_boundaries_preserve_the_resampling_phase_and_final_frame() {
        for rate in [8_000, 22_050, 32_000, 44_100, 48_000] {
            let input: Vec<_> = (0_i16..480).map(|i| [i * 60, -i * 25]).collect();
            let mut output = Vec::new();
            let mut resampler = Resampler::new(rate);
            for part in input.chunks(7) {
                resampler.push(part.iter().copied(), &mut output);
            }
            resampler.finish(&mut output);

            let source_rate = u64::from(rate);
            let graph_rate = u64::from(SAMPLE_RATE);
            let len = (480 * graph_rate).div_ceil(source_rate);
            assert_eq!(output.len() as u64, len * 4);
            for (n, bytes) in (0_u64..).zip(output.as_chunks::<4>().0) {
                let index = usize::try_from(n * source_rate / graph_rate).expect("fixture index");
                let fraction = i64::try_from(n * source_rate % graph_rate).expect("fraction");
                let next = input[(index + 1).min(479)];
                for ((a, b), raw) in input[index]
                    .into_iter()
                    .zip(next)
                    .zip(bytes.as_chunks::<2>().0)
                {
                    let expected =
                        i64::from(a) + i64::from(b - a) * fraction / i64::from(SAMPLE_RATE);
                    assert_eq!(i64::from(i16::from_le_bytes(*raw)), expected);
                }
            }
        }
    }

    #[cfg(feature = "mp3")]
    #[test]
    fn duration_estimate_does_not_trim_a_headerless_vbr_recording() -> Result<(), Error> {
        let mut mp3 = Vec::new();
        for (bitrate_byte, length, count) in [(0xe0, 1044, 20), (0x90, 417, 80)] {
            let mut frame = vec![0; length];
            frame[..4].copy_from_slice(&[0xff, 0xfb, bitrate_byte, 0x00]);
            for _ in 0..count {
                mp3.extend_from_slice(&frame);
            }
        }
        let stream = MediaSourceStream::new(Box::new(io::Cursor::new(mp3)), Default::default());
        let mut reader = PcmReader::open(probe(Path::new("vbr.mp3"), stream)?.format, None)?;
        let expected = 100 * 1152;
        assert!(reader.estimated_frames().is_some_and(|n| n < expected));
        let mut count = 0;
        while let Some(page) = reader.next_chunk()? {
            count += page.len() / 4;
        }
        assert_eq!(count, expected);
        Ok(())
    }
}
