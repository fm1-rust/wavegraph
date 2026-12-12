//! Metadata in padded WAV and AIFF chunks, including tags following the audio.
//! Symphonia stops at the first sample chunk when opening either format.

use alloc::sync::Arc;
use std::io::{self, Seek, SeekFrom};
use symphonia::core::{
    io::{MediaSource, MediaSourceStream, ReadBytes, ReadOnlySource, SeekBuffered},
    meta::{MetadataContainer, MetadataReader, RawTag, StandardTag, Tag},
};
use symphonia::default::meta::Id3v2Reader;

// Text used for display is small. Skip oversized fields without buffering them.
const MAX_TEXT_BYTES: u32 = 64 * 1024;

type Size = fn([u8; 4]) -> u32;

#[derive(Default)]
pub(super) struct Info {
    pub(super) native: MetadataContainer,
    pub(super) id3: MetadataContainer,
    pub(super) frames: Option<u64>,
}

pub(super) fn read(stream: &mut MediaSourceStream<'_>) -> io::Result<Info> {
    let mut header = [0; 12];
    let len = stream.read_buf(&mut header)?;
    let order: Size = match (&header[..4], &header[8..], len) {
        (b"RIFF", b"WAVE", 12) if cfg!(feature = "wav") => u32::from_le_bytes,
        (b"FORM", b"AIFF" | b"AIFC", 12) if cfg!(feature = "aiff") => u32::from_be_bytes,
        _ => {
            stream.seek_buffered(0);
            return Ok(Info::default());
        }
    };
    let size = order([header[4], header[5], header[6], header[7]]);
    let end = u64::from(size)
        .saturating_add(8)
        .min(stream.byte_len().unwrap_or(u64::MAX));
    let mut info = Info::default();
    let wave = &header[..4] == b"RIFF";
    chunks(stream, end, order, |stream, id, len, end| {
        match &id {
            b"COMM" if !wave && len >= 6 => {
                // numSampleFrames excludes the offset and block-size words in SSND.
                stream.ignore_bytes(2)?;
                info.frames = Some(u64::from(stream.read_be_u32()?));
            }
            b"ID3 " | b"id3 " => {
                // A malformed optional tag must not hide an otherwise playable track.
                let source = ReadOnlySource::new(io::Read::take(&mut *stream, u64::from(len)));
                let chunk = MediaSourceStream::new(Box::new(source), Default::default());
                if let Ok(tags) = Id3v2Reader::try_new(chunk, Default::default())
                    .and_then(|mut reader| reader.read_all())
                {
                    info.id3.tags.extend(tags.revision.media.tags);
                    info.id3.visuals.extend(tags.revision.media.visuals);
                }
            }
            b"LIST" if wave && len >= 4 && &stream.read_quad_bytes()? == b"INFO" => {
                chunks(stream, end, order, |stream, id, len, _| {
                    read_native(&mut info.native, stream, id, len)
                })?;
            }
            b"NAME" | b"AUTH" if !wave => read_native(&mut info.native, stream, id, len)?,
            _ => (),
        }
        Ok(())
    })?;
    stream.rewind()?;
    Ok(info)
}

fn read_native(
    tags: &mut MetadataContainer,
    stream: &mut MediaSourceStream<'_>,
    id: [u8; 4],
    len: u32,
) -> io::Result<()> {
    if len > MAX_TEXT_BYTES {
        return Ok(());
    }
    let Ok(key) = str::from_utf8(&id) else {
        return Ok(());
    };
    let field = match key {
        "NAME" | "INAM" | "TITL" => StandardTag::TrackTitle,
        "AUTH" | "IART" => StandardTag::Artist,
        "IPRD" => StandardTag::Album,
        _ => return Ok(()),
    };
    let bytes = stream.read_boxed_slice_exact(len as usize)?;
    let text = Arc::new(String::from_utf8_lossy(&bytes).into_owned());
    let raw = RawTag::new(key, Arc::clone(&text));
    tags.tags.push(Tag::new_std(raw, field(text)));
    Ok(())
}

/// Visit each complete chunk within a parent, seeking past its payload and odd-byte pad.
fn chunks(
    stream: &mut MediaSourceStream<'_>,
    end: u64,
    size: Size,
    mut visit: impl FnMut(&mut MediaSourceStream<'_>, [u8; 4], u32, u64) -> io::Result<()>,
) -> io::Result<()> {
    while end.saturating_sub(stream.pos()) >= 8 {
        let id = stream.read_quad_bytes()?;
        let len = size(stream.read_quad_bytes()?);
        let data_end = stream.pos().saturating_add(u64::from(len));
        if data_end > end {
            break;
        }
        visit(stream, id, len, data_end)?;
        let next = data_end.saturating_add(u64::from(len % 2));
        if stream.pos() != next {
            stream.seek(SeekFrom::Start(next))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::track::DisplayTags;
    use std::{io::Cursor, path::Path};

    fn chunk(id: &[u8; 4], data: &[u8], size: fn(u32) -> [u8; 4]) -> Vec<u8> {
        let mut bytes = id.to_vec();
        bytes.extend(size(u32::try_from(data.len()).expect("small tag")));
        bytes.extend(data);
        if data.len() % 2 == 1 {
            bytes.push(0);
        }
        bytes
    }

    #[test]
    fn reads_trailing_native_tags_and_prefers_embedded_id3() -> io::Result<()> {
        for wave in [true, false] {
            if (wave && !cfg!(feature = "wav")) || (!wave && !cfg!(feature = "aiff")) {
                continue;
            }
            let size = if wave {
                u32::to_le_bytes
            } else {
                u32::to_be_bytes
            };
            let mut form = if wave { b"WAVE" } else { b"AIFF" }.to_vec();
            form.extend(chunk(if wave { b"data" } else { b"SSND" }, &[0; 9], size));
            let id3 = b"ID3\x03\0\0\0\0\0\x10TIT2\0\0\0\x06\0\0\0Fresh";
            form.extend(chunk(b"id3 ", id3, size));
            if wave {
                let mut info = b"INFO".to_vec();
                info.extend(chunk(b"INAM", b"Old", size));
                info.extend(chunk(b"IART", b"Ada", size));
                info.extend(chunk(b"IPRD", b"Live", size));
                form.extend(chunk(b"LIST", &info, size));
            } else {
                form.extend(chunk(b"NAME", b"Old", size));
                form.extend(chunk(b"AUTH", b"Ada", size));
            }
            let file = chunk(if wave { b"RIFF" } else { b"FORM" }, &form, size);
            let mut stream =
                MediaSourceStream::new(Box::new(Cursor::new(file)), Default::default());
            let info = read(&mut stream)?;
            assert_eq!(stream.pos(), 0);
            let mut tags = DisplayTags::new(Path::new("untitled"), false);
            tags.merge(&info.native);
            assert_eq!(tags.metadata.track.title, "Old");
            tags.merge(&info.id3);
            assert_eq!(tags.metadata.track.title, "Fresh");
            assert_eq!(tags.metadata.track.artist, "Ada");
            assert_eq!(tags.metadata.track.album, if wave { "Live" } else { "" });
        }
        Ok(())
    }
}
