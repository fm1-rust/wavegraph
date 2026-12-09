use super::pcm::PcmReader;
use std::{
    fs::File,
    io::{self, Seek, SeekFrom},
    path::{Path, PathBuf},
};
use symphonia::core::{
    errors::Error,
    io::MediaSourceStream,
    meta::{MetadataBuilder, StandardTagKey, Value},
};
use symphonia_metadata::{id3v1::read_id3v1, id3v2::read_id3v2};
/// File identity and display tags captured when opening an MP3.
#[derive(Clone, Debug)]
pub struct Track {
    /// Path supplied by the caller.
    pub path: PathBuf,
    /// ID3 title, or the filename stem.
    pub title: String,
    /// ID3 artist, if present.
    pub artist: String,
    /// ID3 album, if present.
    pub album: String,
}

/// Read the display tags without decoding the audio.
///
/// # Errors
/// Returns file open, read or seek errors.
pub fn read_track(path: &Path) -> io::Result<Track> {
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
    // Leave the stream at the first MPEG frame after a valid leading tag.
    if read_id3v2(stream, &mut tags).is_err() {
        stream.rewind()?;
    }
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

/// Open a track on the decoder worker. Audio is read on demand by `next_chunk`.
pub(super) fn open_track(path: &Path) -> Result<(Track, PcmReader), Error> {
    if !path.metadata()?.is_file() {
        return Err(Error::Unsupported("expected an MP3 file"));
    }
    let mut stream = MediaSourceStream::new(Box::new(File::open(path)?), Default::default());
    let track = read_tags(path, &mut stream)?;
    Ok((track, PcmReader::open(stream)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn reads_a_tagged_mp3_in_playable_stereo_pages() -> Result<(), Error> {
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
        let (track, mut reader) = open_track(&path)?;
        assert_eq!(track.path, path);
        assert_eq!(track.title, "Fresh");
        let first = reader.next_chunk()?.expect("first PCM page");
        let last = reader.next_chunk()?.expect("short final page");
        assert_eq!(first.len(), crate::media::CHUNK_FRAMES * 4);
        assert_eq!(first.len() + last.len(), 3 * 1152 * 4);
        assert!(first.into_iter().chain(last).all(|b| b == 0));
        assert!(reader.next_chunk()?.is_none());
        assert!(reader.next_chunk()?.is_none());
        drop(reader);
        fs::remove_file(path)?;
        Ok(())
    }
}
