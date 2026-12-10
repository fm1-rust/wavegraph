use super::pcm::PcmReader;
use std::{
    fs::File,
    io::{self, Seek, SeekFrom},
    path::{Path, PathBuf},
};
use symphonia::core::{
    errors::Error,
    io::MediaSourceStream,
    meta::{MetadataBuilder, MetadataRevision, StandardTagKey, StandardVisualKey, Value},
};
use symphonia_metadata::{id3v1::read_id3v1, id3v2::read_id3v2};

/// Embedded picture bytes in their original encoding.
#[derive(Debug)]
pub struct CoverArt {
    /// The media type reported by the container.
    pub media_type: String,
    /// Encoded image data, ready for a host image decoder.
    pub data: Vec<u8>,
}

/// Display metadata shared by file decoders and their consumers.
#[derive(Debug)]
#[non_exhaustive]
pub struct TrackMetadata {
    /// File identity and normalized display fields.
    pub track: Track,
    /// True when the file has no usable title tag and the loader supplied its stem.
    pub title_from_filename: bool,
    /// The preferred embedded cover, if present.
    pub cover_art: Option<CoverArt>,
}

/// File identity and display tags captured when opening a track.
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
    Ok(normalize(path, &read_id3(&mut stream)?, false).track)
}

fn read_id3(stream: &mut MediaSourceStream) -> io::Result<MetadataRevision> {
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
    Ok(tags.metadata())
}

/// Map the decoder's standard keys to the fields sent to a player.
/// Library scans only keep the text and avoid copying embedded pictures.
fn normalize(path: &Path, tags: &MetadataRevision, include_art: bool) -> TrackMetadata {
    let mut title_from_filename = true;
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
    for tag in tags.tags() {
        let Value::String(value) = &tag.value else {
            continue;
        };
        let value = value.trim_matches('\0').trim();
        if value.is_empty() {
            continue;
        }
        match tag.std_key {
            Some(StandardTagKey::TrackTitle) => {
                value.clone_into(&mut track.title);
                title_from_filename = false;
            }
            Some(StandardTagKey::Artist) => value.clone_into(&mut track.artist),
            Some(StandardTagKey::Album) => value.clone_into(&mut track.album),
            _ => (),
        }
    }
    TrackMetadata {
        track,
        title_from_filename,
        cover_art: if include_art { cover_art(tags) } else { None },
    }
}

fn cover_art(tags: &MetadataRevision) -> Option<CoverArt> {
    // A linked picture has a URL in its data field. Only embedded images are artwork.
    let visual = tags
        .visuals()
        .iter()
        .filter(|visual| !visual.data.is_empty() && visual.media_type != "-->")
        .filter_map(|visual| {
            let rank = match visual.usage {
                Some(StandardVisualKey::FrontCover) => 0,
                None => 1,
                Some(StandardVisualKey::BackCover) => 2,
                _ => return None,
            };
            Some((rank, visual))
        })
        .min_by_key(|(rank, _)| *rank)?
        .1;
    Some(CoverArt {
        media_type: visual.media_type.clone(),
        data: visual.data.to_vec(),
    })
}

/// Open a track on the decoder worker. Audio is read on demand by `next_chunk`.
pub(super) fn open_track(
    path: &Path,
    include_art: bool,
) -> Result<(TrackMetadata, PcmReader, std::fs::Metadata), Error> {
    if !path.metadata()?.is_file() {
        return Err(Error::Unsupported("expected an MP3 file"));
    }
    let file = File::open(path)?;
    let source = file.metadata()?;
    let mut stream = MediaSourceStream::new(Box::new(file), Default::default());
    let metadata = normalize(path, &read_id3(&mut stream)?, include_art);
    Ok((metadata, PcmReader::open(stream)?, source))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Load, LoadEvent};
    use core::time::Duration;
    use std::{fs, sync::mpsc};

    #[test]
    fn publishes_normalized_metadata_before_pcm_even_without_a_title() -> Result<(), Error> {
        // Two APIC frames, back cover then front, plus an artist and a blank title.
        let partial = b"ID3\x03\0\0\0\0\0\x52\
            APIC\0\0\0\x10\0\0\0image/jpeg\0\x04\0bk\
            APIC\0\0\0\x10\0\0\0image/png\0\x03\0art\
            TPE1\0\0\0\x07\0\0\0Artist\
            TIT2\0\0\0\x03\0\0\0  ";
        for (label, tags) in [("partial", partial.as_slice()), ("untagged", &[])] {
            let stem = format!("wavegraph-{label}-{}", std::process::id());
            let path = std::env::temp_dir().join(format!("{stem}.mp3"));
            let mut frame = [0; 417];
            frame[..4].copy_from_slice(&[0xff, 0xfb, 0x90, 0x00]);
            fs::write(&path, [tags, &frame.repeat(3)].concat())?;
            let (send, receive) = mpsc::channel();
            let load = Load::open_with_events(&path, move |event| {
                let _ = send.send(event);
            })?;
            let next = || {
                receive
                    .recv_timeout(Duration::from_secs(5))
                    .expect("decoder event")
            };
            let LoadEvent::Metadata(metadata) = next() else {
                return Err(Error::DecodeError("expected metadata first"));
            };
            assert_eq!(metadata.track.title, stem);
            assert!(metadata.title_from_filename);
            if tags.is_empty() {
                assert!(metadata.cover_art.is_none());
            } else {
                assert_eq!(metadata.track.artist, "Artist");
                let cover = metadata.cover_art.expect("embedded front cover");
                assert_eq!(cover.media_type, "image/png");
                assert_eq!(cover.data, b"art");
            }
            assert!(matches!(next(), LoadEvent::PageReady));
            let mut event = next();
            while matches!(event, LoadEvent::PageReady) {
                event = next();
            }
            assert!(matches!(event, LoadEvent::Finished));
            assert_eq!(load.error(), None);
            assert_eq!(load.ready().expect("playable").title, stem);
            fs::remove_file(path)?;
        }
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
        let (metadata, mut reader, _) = open_track(&path, true)?;
        assert_eq!(metadata.track.path, path);
        assert_eq!(metadata.track.title, "Fresh");
        assert!(!metadata.title_from_filename);
        let first = reader.next_chunk()?.expect("first PCM page");
        let last = reader.next_chunk()?.expect("short final page");
        assert_eq!(first.len(), crate::CHUNK_FRAMES * 4);
        assert_eq!(first.len() + last.len(), 3 * 1152 * 4);
        assert!(first.into_iter().chain(last).all(|b| b == 0));
        assert!(reader.next_chunk()?.is_none());
        assert!(reader.next_chunk()?.is_none());
        drop(reader);
        fs::remove_file(path)?;
        Ok(())
    }
}
