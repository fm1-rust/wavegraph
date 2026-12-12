use super::pcm::{PcmReader, audio_track, probe};
use super::{CoverArt, Track, TrackMetadata, TrackSource};
use std::{io, path::Path};
use symphonia::core::{
    errors::Error,
    formats::FormatReader,
    io::MediaSourceStream,
    meta::{Metadata, MetadataContainer, RawTag, RawValue, StandardTag, StandardVisualKey},
};

#[cfg(any(feature = "wav", feature = "aiff"))]
mod iff;

/// Read an enabled audio file's display tags without decoding samples.
///
/// # Errors
/// Returns I/O errors and rejects unrecognized or unsupported audio.
pub fn read_track(path: &Path) -> io::Result<Track> {
    Ok(TrackSource::local(path).read_metadata(false)?.track)
}

impl TrackSource {
    /// Probe this recording without decoding PCM. Include embedded artwork if requested.
    ///
    /// # Errors
    /// Reports file access and unsupported or invalid media errors.
    pub fn read_metadata(&self, include_art: bool) -> io::Result<TrackMetadata> {
        let file = inspect(self, include_art).map_err(|error| match error {
            Error::IoError(io) => io,
            error => io::Error::new(io::ErrorKind::InvalidData, error),
        })?;
        Ok(file.metadata)
    }
}

/// Open a track on the decoder worker. Audio is read on demand by `next_chunk`.
pub(super) fn open_track(
    source: &TrackSource,
    include_art: bool,
) -> Result<(TrackMetadata, PcmReader, std::fs::Metadata), Error> {
    let file = inspect(source, include_art)?;
    Ok((
        file.metadata,
        PcmReader::open(file.format, file.aiff_frames)?,
        file.stat,
    ))
}

struct ProbedTrack {
    stat: std::fs::Metadata,
    metadata: TrackMetadata,
    format: Box<dyn FormatReader>,
    aiff_frames: Option<u64>,
}

fn inspect(source: &TrackSource, include_art: bool) -> Result<ProbedTrack, Error> {
    let path = source.name();
    let enabled = super::format_enabled(path);
    if enabled == Some(false) {
        return Err(Error::Unsupported("audio format disabled"));
    }
    let file = source.open()?;
    let stat = file.metadata()?;
    let mut tags = DisplayTags::new(path, include_art);
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    #[cfg(any(feature = "wav", feature = "aiff"))]
    let mut stream = stream;
    #[cfg(any(feature = "wav", feature = "aiff"))]
    let chunks = iff::read(&mut stream)?;

    let mut format = probe(path, stream)?;
    let (track, _) = audio_track(format.as_ref())?;
    let id = track.id;
    tags.merge_log(format.metadata(), id);
    #[cfg(any(feature = "wav", feature = "aiff"))]
    {
        tags.merge(&chunks.native);
        tags.merge(&chunks.id3);
    }
    #[cfg(all(any(unix, windows), feature = "onelibrary-db"))]
    if let Some((catalog, musical)) = &source.tags {
        tags.metadata.track = catalog.track.clone();
        tags.metadata.title_from_filename = catalog.title_from_filename;
        tags.metadata.musical = musical.or(tags.metadata.musical);
    }
    Ok(ProbedTrack {
        stat,
        metadata: tags.metadata,
        format,
        #[cfg(any(feature = "wav", feature = "aiff"))]
        aiff_frames: chunks.frames,
        #[cfg(not(any(feature = "wav", feature = "aiff")))]
        aiff_frames: None,
    })
}

struct DisplayTags {
    metadata: TrackMetadata,
    // Only copy an embedded picture if it improves on the current choice.
    // Library scans start with a threshold of zero and never copy pictures.
    cover_rank: u8,
}

impl DisplayTags {
    fn new(path: &Path, include_art: bool) -> Self {
        Self {
            metadata: TrackMetadata {
                track: Track {
                    path: path.to_owned(),
                    title: path
                        .file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                    artist: String::new(),
                    album: String::new(),
                },
                title_from_filename: true,
                musical: Default::default(),
                cover_art: None,
            },
            cover_rank: if include_art { 3 } else { 0 },
        }
    }

    fn merge_log(&mut self, mut log: Metadata<'_>, track_id: u32) {
        while let Some(revision) = log.current() {
            self.merge(&revision.media);
            for entry in &revision.per_track {
                if entry.track_id == u64::from(track_id) {
                    self.merge(&entry.metadata);
                }
            }
            if log.pop().is_none() {
                break;
            }
        }
    }

    fn merge(&mut self, tags: &MetadataContainer) {
        let track = &mut self.metadata.track;
        for tag in &tags.tags {
            let name = raw_tag_name(&tag.raw);
            if matches!(tag.std, Some(StandardTag::Bpm(_)))
                || ["TBP", "TBPM", "BPM", "TEMPO"]
                    .iter()
                    .any(|key| name.eq_ignore_ascii_case(key))
            {
                // The standard BPM tag is integral. Retain decimal tempos in the raw value.
                if let Some(bpm) = tagged_bpm(&tag.raw.value) {
                    self.metadata.musical.bpm_tenths = Some(bpm);
                }
                continue;
            }
            let value = match &tag.std {
                Some(
                    StandardTag::TrackTitle(s)
                    | StandardTag::Artist(s)
                    | StandardTag::Album(s)
                    | StandardTag::InitialKey(s),
                ) => tag_text(s),
                _ => raw_text(&tag.raw.value),
            };
            let Some(value) = value else { continue };
            match &tag.std {
                Some(StandardTag::TrackTitle(_)) => {
                    value.clone_into(&mut track.title);
                    self.metadata.title_from_filename = false;
                }
                Some(StandardTag::Artist(_)) => value.clone_into(&mut track.artist),
                Some(StandardTag::Album(_)) => value.clone_into(&mut track.album),
                key if matches!(key, Some(StandardTag::InitialKey(_)))
                    || ["TKEY", "TKE", "INITIALKEY", "INITIAL KEY", "KEY"]
                        .iter()
                        .any(|field| name.eq_ignore_ascii_case(field)) =>
                {
                    if let Some(key) = crate::key::Key::from_label(value) {
                        self.metadata.musical.key = Some(key);
                    }
                }
                _ => (),
            }
        }
        if self.cover_rank == 0 {
            return;
        }
        let preferred = tags
            .visuals
            .iter()
            .filter_map(|visual| {
                if visual.data.is_empty() || visual.media_type.as_deref() == Some("-->") {
                    return None;
                }
                let rank = match visual.usage {
                    Some(StandardVisualKey::FrontCover) => 0,
                    None => 1,
                    Some(StandardVisualKey::BackCover) => 2,
                    _ => return None,
                };
                (rank < self.cover_rank).then_some((rank, visual))
            })
            .min_by_key(|(rank, _)| *rank);
        if let Some((rank, visual)) = preferred {
            self.cover_rank = rank;
            self.metadata.cover_art = Some(CoverArt {
                media_type: visual.media_type.clone().unwrap_or_default(),
                data: visual.data.to_vec(),
            });
        }
    }
}

fn tag_text(value: &str) -> Option<&str> {
    let value = value.trim_matches(|ch: char| ch == '\0' || ch.is_whitespace());
    (!value.is_empty()).then_some(value)
}

fn raw_text(value: &RawValue) -> Option<&str> {
    match value {
        RawValue::String(s) => tag_text(s),
        RawValue::StringList(values) => values.iter().find_map(|value| tag_text(value)),
        _ => None,
    }
}

fn raw_tag_name(tag: &RawTag) -> &str {
    if matches!(tag.key.as_str(), "TXXX" | "TXX")
        && let Some(name) = tag
            .sub_fields
            .iter()
            .flatten()
            .find(|field| field.field == "DESCRIPTION")
            .and_then(|field| raw_text(&field.value))
    {
        return name;
    }
    tag.key
        .strip_prefix("com.apple.iTunes:")
        .unwrap_or(&tag.key)
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "The rounded tempo is checked against the positive u16 range."
)]
fn tagged_bpm(value: &RawValue) -> Option<core::num::NonZeroU16> {
    use core::num::NonZeroU16;
    let bpm = match value {
        RawValue::String(_) | RawValue::StringList(_) => raw_text(value)?.parse::<f64>().ok()?,
        RawValue::Float(n) => *n,
        RawValue::SignedInt(n) => f64::from(u16::try_from(*n).ok()?),
        RawValue::UnsignedInt(n) => f64::from(u16::try_from(*n).ok()?),
        _ => return None,
    };
    let tenths = (bpm * 10.).round();
    if (1.0..=f64::from(u16::MAX)).contains(&tenths) {
        NonZeroU16::new(tenths as u16)
    } else {
        None
    }
}
#[cfg(all(test, feature = "mp3"))]
mod tests {
    use super::*;
    use crate::{Load, LoadEvent};
    use core::time::Duration;
    use std::{fs, sync::mpsc};

    #[test]
    fn reads_fractional_tempo_and_key_from_id3_user_text() -> Result<(), Error> {
        use symphonia::core::meta::MetadataReader;
        use symphonia::default::meta::Id3v2Reader;

        let id3 = b"ID3\x03\0\0\0\0\0\x2f\
            TXXX\0\0\0\x0d\0\0\0TEMPO\x00125.75\
            TXXX\0\0\0\x0e\0\0\0INITIALKEY\0Am";
        let stream = MediaSourceStream::new(Box::new(io::Cursor::new(id3)), Default::default());
        let mut reader = Id3v2Reader::try_new(stream, Default::default())?;
        let mut tags = DisplayTags::new(Path::new("set.mp3"), false);
        tags.merge(&reader.read_all()?.revision.media);
        assert_eq!(
            tags.metadata
                .musical
                .bpm_tenths
                .map(core::num::NonZeroU16::get),
            Some(1258)
        );
        assert_eq!(tags.metadata.musical.key, crate::key::Key::from_label("Am"));
        Ok(())
    }

    #[test]
    fn tempo_tags_accept_numeric_containers_and_reject_unknown_values() {
        for value in [
            RawValue::SignedInt(124),
            RawValue::UnsignedInt(124),
            RawValue::Float(124.),
            RawValue::from("124.0"),
        ] {
            assert_eq!(
                tagged_bpm(&value).map(core::num::NonZeroU16::get),
                Some(1240)
            );
        }
        for tag in ["0", "-1", "NaN", "inf", "1e30", "125-ish"] {
            assert_eq!(tagged_bpm(&RawValue::from(tag)), None);
        }
    }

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
        let (metadata, mut reader, _) = open_track(&TrackSource::local(&path), true)?;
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
