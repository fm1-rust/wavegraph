//! Decode one page at a time. Only the decoder worker owns this state.

use core::mem;
use std::io;
use symphonia::core::{
    audio::SampleBuffer,
    codecs::{CODEC_TYPE_MP3, Decoder},
    errors::Error,
    formats::{FormatReader, util::trim_packet},
    io::MediaSourceStream,
    probe::Hint,
};
use wavegraph::SAMPLE_RATE;

use crate::audio::CHUNK_FRAMES;

const CHUNK_BYTES: usize = CHUNK_FRAMES * 4;

pub(crate) struct PcmReader {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    track_id: u32,
    delay: Option<u32>,
    source_frames: Option<u64>,
    resampler: Resampler,
    converted: Option<SampleBuffer<i16>>,
    pcm: Vec<u8>,
    eof: bool,
}

impl PcmReader {
    pub(super) fn open(stream: MediaSourceStream) -> Result<Self, Error> {
        let mut hint = Hint::new();
        hint.with_extension("mp3");
        // Apply gapless trim ourselves only when the MP3 has encoder delay
        // metadata. Headerless VBR duration estimates can be shorter than
        // the recording and must not truncate playback.
        let format = symphonia::default::get_probe()
            .format(&hint, stream, &Default::default(), &Default::default())?
            .format;
        let track = format
            .tracks()
            .iter()
            .find(|track| track.codec_params.codec == CODEC_TYPE_MP3)
            .ok_or(Error::Unsupported("no MP3 audio track"))?;
        let params = &track.codec_params;
        let rate = params
            .sample_rate
            .filter(|&rate| rate != 0)
            .ok_or(Error::DecodeError("missing MP3 sample rate"))?;
        let source_frames = params.n_frames.and_then(|n| {
            n.checked_sub(u64::from(params.delay.unwrap_or(0)))?
                .checked_sub(u64::from(params.padding.unwrap_or(0)))
        });
        Ok(Self {
            decoder: symphonia::default::get_codecs().make(params, &Default::default())?,
            track_id: track.id,
            delay: params.delay,
            source_frames,
            format,
            resampler: Resampler::new(rate),
            converted: None,
            pcm: Vec::new(),
            eof: false,
        })
    }

    /// MP3 headers may supply an exact duration, a bitrate estimate, or neither.
    pub(crate) fn estimated_frames(&self) -> Option<usize> {
        let count = self.source_frames?.checked_mul(u64::from(SAMPLE_RATE))?;
        usize::try_from(count.div_ceil(u64::from(self.resampler.source_rate))).ok()
    }

    /// Return a full page, a short final page, or EOF. The caller can publish
    /// each page immediately and check cancellation before reading the next.
    pub(crate) fn next_chunk(&mut self) -> Result<Option<Vec<u8>>, Error> {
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
                self.resampler.finish(&mut self.pcm);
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
        if spec.rate != self.resampler.source_rate {
            return Err(Error::Unsupported("sample rate changed during track"));
        }
        let channels = spec.channels.count();
        if !(1..=2).contains(&channels) {
            return Err(Error::Unsupported("expected mono or stereo MP3"));
        }
        let buffer = self
            .converted
            .get_or_insert_with(|| SampleBuffer::new(audio.capacity() as u64, spec));
        if buffer.capacity() < audio.frames().saturating_mul(channels) {
            *buffer = SampleBuffer::new(audio.capacity() as u64, spec);
        }
        buffer.copy_interleaved_ref(audio);
        if channels == 1 {
            self.resampler
                .push(buffer.samples().iter().map(|&s| [s, s]), &mut self.pcm);
        } else {
            self.resampler.push(
                buffer.samples().as_chunks::<2>().0.iter().copied(),
                &mut self.pcm,
            );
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
        let mut reader =
            PcmReader::open(MediaSourceStream::new(Box::new(source), Default::default()))?;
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
        let mut reader = PcmReader::open(stream)?;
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
