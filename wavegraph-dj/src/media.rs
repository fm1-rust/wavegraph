//! MP3 discovery, ID3 tags and full-track decoding for the desktop prototype.

use std::{
    fs::{self, File},
    io::{self, Seek, SeekFrom},
    path::{Path, PathBuf},
};
use symphonia::core::{
    audio::SampleBuffer,
    codecs::CODEC_TYPE_MP3,
    errors::Error,
    formats::FormatOptions,
    io::MediaSourceStream,
    meta::{MetadataBuilder, StandardTagKey, Value},
    probe::Hint,
};
use symphonia_metadata::{id3v1::read_id3v1, id3v2::read_id3v2};

/// Number of stereo frames represented by each scrolling waveform peak pair.
pub(crate) const DETAIL_FRAMES: usize = 128;

#[derive(Clone, Debug)]
pub(crate) struct Track {
    pub path: PathBuf,
    pub title: String,
    pub artist: String,
    pub album: String,
}

#[derive(Debug)]
pub(crate) struct Decoded {
    pub sample_rate: u32,
    pub pcm: Vec<u8>,
    pub peaks: Vec<(i16, i16)>,
    pub detail_peaks: Vec<(i16, i16)>,
}

fn is_mp3(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("mp3"))
}

pub(crate) fn dropped_mp3(paths: &[PathBuf]) -> Option<&Path> {
    match paths {
        [path] if is_mp3(path) => Some(path),
        _ => None,
    }
}

/// Read tags without decoding audio. Descend into actual directories only,
/// so a symlink back to the library root cannot make a scan loop forever.
pub(crate) fn scan(path: &Path) -> io::Result<Vec<Track>> {
    if !path.metadata()?.is_dir() {
        if is_mp3(path) && path.is_file() {
            return Ok(vec![read_track(path)?]);
        }
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Choose an MP3 file or a folder",
        ));
    }
    let mut tracks = Vec::new();
    let mut dirs = vec![path.to_owned()];
    while let Some(dir) = dirs.pop() {
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if dir == path => return Err(e),
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                dirs.push(path);
            } else if is_mp3(&path)
                && (kind.is_file() || (kind.is_symlink() && path.is_file()))
                && let Ok(track) = read_track(&path)
            {
                tracks.push(track);
            }
        }
    }
    tracks.sort_by(|a, b| (&a.artist, &a.title, &a.path).cmp(&(&b.artist, &b.title, &b.path)));
    Ok(tracks)
}

fn read_track(path: &Path) -> io::Result<Track> {
    let file = File::open(path)?;
    let mut stream = MediaSourceStream::new(Box::new(file), Default::default());
    read_tags(path, &mut stream)
}

fn read_tags(path: &Path, stream: &mut MediaSourceStream) -> io::Result<Track> {
    let mut tags = MetadataBuilder::new();
    // Modern tags override legacy fields, which still fill gaps in ID3v2.
    if stream.seek(SeekFrom::End(-128)).is_ok() {
        let _ = read_id3v1(stream, &mut tags);
    }
    stream.rewind()?;
    let _ = read_id3v2(stream, &mut tags);
    let mut track = Track {
        path: path.to_owned(),
        title: path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        artist: String::new(),
        album: String::new(),
    };
    for tag in tags.metadata().tags() {
        let Value::String(value) = &tag.value else {
            continue;
        };
        let value = value.trim_matches('\0').trim();
        if value.is_empty() {
            continue;
        }
        match tag.std_key {
            Some(StandardTagKey::TrackTitle) => value.clone_into(&mut track.title),
            Some(StandardTagKey::Artist) => value.clone_into(&mut track.artist),
            Some(StandardTagKey::Album) => value.clone_into(&mut track.album),
            _ => (),
        }
    }
    Ok(track)
}

/// Read tags and audio from the same file, including tracks outside the library.
pub(crate) fn load_track(path: &Path) -> Result<(Track, Decoded), Error> {
    if !path.metadata()?.is_file() {
        return Err(Error::Unsupported("expected an MP3 file"));
    }
    let mut stream = MediaSourceStream::new(Box::new(File::open(path)?), Default::default());
    let track = read_tags(path, &mut stream)?;
    stream.rewind()?;
    Ok((track, decode_stream(stream)?))
}

fn decode_stream(stream: MediaSourceStream) -> Result<Decoded, Error> {
    let mut hint = Hint::new();
    hint.with_extension("mp3");
    let options = FormatOptions {
        enable_gapless: true,
        ..Default::default()
    };
    let mut format = symphonia::default::get_probe()
        .format(&hint, stream, &options, &Default::default())?
        .format;
    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec == CODEC_TYPE_MP3)
        .ok_or(Error::Unsupported("no MP3 audio track"))?;
    let track_id = track.id;
    let sample_rate = track
        .codec_params
        .sample_rate
        .filter(|&rate| rate != 0)
        .ok_or(Error::DecodeError("missing MP3 sample rate"))?;
    let mut decoder =
        symphonia::default::get_codecs().make(&track.codec_params, &Default::default())?;
    let mut frames = Vec::new();
    let mut converted: Option<SampleBuffer<i16>> = None;
    loop {
        let packet = match format.next_packet() {
            Err(Error::IoError(e)) if e.kind() == io::ErrorKind::UnexpectedEof => break,
            result => result?,
        };
        if packet.track_id() != track_id {
            continue;
        }
        let audio = decoder.decode(&packet)?;
        let spec = *audio.spec();
        if spec.rate != sample_rate {
            return Err(Error::Unsupported("sample rate changed during track"));
        }
        let channels = spec.channels.count();
        if !(1..=2).contains(&channels) {
            return Err(Error::Unsupported("expected mono or stereo MP3"));
        }
        let buffer =
            converted.get_or_insert_with(|| SampleBuffer::new(audio.capacity() as u64, spec));
        if buffer.capacity() < audio.frames().saturating_mul(channels) {
            *buffer = SampleBuffer::new(audio.capacity() as u64, spec);
        }
        buffer.copy_interleaved_ref(audio);
        if channels == 1 {
            frames.extend(buffer.samples().iter().map(|&sample| [sample, sample]));
        } else {
            frames.extend_from_slice(buffer.samples().as_chunks::<2>().0);
        }
    }
    if frames.is_empty() {
        return Err(Error::DecodeError("track contains no audio frames"));
    }
    let peaks =
        wavegraph_ui::waveform_columns(frames.as_flattened(), frames.len().min(2048)).collect();
    let pcm = crate::audio::prepare_pcm(frames, sample_rate);
    let detail_peaks = detail_peaks(&pcm);
    Ok(Decoded {
        sample_rate: wavegraph::SAMPLE_RATE,
        pcm,
        peaks,
        detail_peaks,
    })
}

fn detail_peaks(pcm: &[u8]) -> Vec<(i16, i16)> {
    // The sampler consumes interleaved PCM16LE at the graph rate. Use its
    // frame boundaries so seeking and the scrolling trace share a time axis.
    pcm.as_chunks::<2>()
        .0
        .chunks(DETAIL_FRAMES * 2)
        .map(|chunk| {
            chunk
                .iter()
                .map(|&bytes| i16::from_le_bytes(bytes))
                .fold((i16::MAX, i16::MIN), |(lo, hi), sample| {
                    (lo.min(sample), hi.max(sample))
                })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modern_title_and_legacy_artist_and_album_survive_a_folder_scan() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!("wavegraph-dj-tags-{}", std::process::id()));
        let subdir = dir.join("set");
        fs::create_dir(&dir)?;
        fs::create_dir(&subdir)?;
        let tagged = subdir.join("record.MP3");
        let mut bytes =
            b"ID3\x03\x00\x00\x00\x00\x00\x10TIT2\x00\x00\x00\x06\x00\x00\x00Fresh".to_vec();
        let mut legacy = [0; 128];
        legacy[..6].copy_from_slice(b"TAGOld");
        legacy[33..36].copy_from_slice(b"Ada");
        legacy[63..67].copy_from_slice(b"Live");
        bytes.extend(legacy);
        fs::write(tagged, bytes)?;
        fs::write(dir.join("untagged.mp3"), [])?;
        fs::write(dir.join("ignore.txt"), [])?;
        let tracks = scan(&dir)?;
        fs::remove_dir_all(dir)?;
        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[0].title, "untagged");
        assert_eq!(
            (&*tracks[1].title, &*tracks[1].artist, &*tracks[1].album),
            ("Fresh", "Ada", "Live")
        );
        Ok(())
    }

    #[test]
    fn decodes_mp3_into_stereo_pcm_and_an_overview() -> Result<(), Error> {
        // Three 128 kbit/s, 44.1 kHz MPEG-1 Layer III frames with silent granules.
        let mut frames = vec![0; 417 * 3];
        for frame in frames.as_chunks_mut::<417>().0 {
            frame[..4].copy_from_slice(&[0xff, 0xfb, 0x90, 0x00]);
        }
        let path = std::env::temp_dir().join(format!("outside library {}.MP3", std::process::id()));
        let mut tagged =
            b"ID3\x03\x00\x00\x00\x00\x00\x10TIT2\x00\x00\x00\x06\x00\x00\x00Fresh".to_vec();
        tagged.extend(frames);
        fs::write(&path, tagged)?;
        let loaded = load_track(&path);
        fs::remove_file(&path)?;
        let (track, decoded) = loaded?;
        assert_eq!(track.path, path);
        assert_eq!(track.title, "Fresh");
        assert_eq!(decoded.sample_rate, 44_100);
        assert_eq!(decoded.pcm.len(), 3 * 1152 * 4);
        assert!(decoded.pcm.iter().all(|&b| b == 0));
        assert_eq!(decoded.peaks, vec![(0, 0); 2048]);
        assert_eq!(decoded.detail_peaks, vec![(0, 0); 27]);
        Ok(())
    }

    #[test]
    fn a_deck_accepts_one_mp3_per_drop() {
        let mp3 = PathBuf::from("Open Decks/Side A.MP3");
        let paths = [mp3.clone(), PathBuf::from("Side B.mp3")];
        assert_eq!(dropped_mp3(&paths[..1]), Some(mp3.as_path()));
        assert!(dropped_mp3(&paths).is_none());
        assert!(dropped_mp3(&[]).is_none());
        assert!(dropped_mp3(&[PathBuf::from("set.m3u")]).is_none());
    }

    #[test]
    fn detail_preserves_impulses_on_either_side_of_a_bin_edge_and_the_short_tail() {
        let mut frames = vec![[3_i16, 5]; DETAIL_FRAMES * 2 + 1];
        frames[DETAIL_FRAMES - 1][0] = i16::MAX;
        frames[DETAIL_FRAMES][1] = i16::MIN;
        frames[DETAIL_FRAMES * 2] = [13, 15];
        let pcm = crate::audio::prepare_pcm(frames, wavegraph::SAMPLE_RATE);
        assert_eq!(detail_peaks(&pcm), [(3, i16::MAX), (i16::MIN, 5), (13, 15)]);
    }
}
