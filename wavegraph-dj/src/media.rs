//! MP3 discovery, ID3 tags and progressive decoding on the playback clock.

mod pcm;

pub(crate) use pcm::PcmReader;

use std::{
    fs::{self, File},
    io::{self, Seek, SeekFrom},
    path::{Path, PathBuf},
};
use symphonia::core::{
    errors::Error,
    io::MediaSourceStream,
    meta::{MetadataBuilder, StandardTagKey, Value},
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
pub(crate) fn open_track(path: &Path) -> Result<(Track, PcmReader), Error> {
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
        assert_eq!(first.len(), crate::audio::CHUNK_FRAMES * 4);
        assert_eq!(first.len() + last.len(), 3 * 1152 * 4);
        assert!(first.into_iter().chain(last).all(|b| b == 0));
        assert!(reader.next_chunk()?.is_none());
        assert!(reader.next_chunk()?.is_none());
        drop(reader);
        fs::remove_file(path)?;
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
}
