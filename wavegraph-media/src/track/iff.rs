//! Metadata in padded WAV and AIFF chunks, including tags following the audio.
//! Symphonia 0.5 stops at the first sample chunk when opening either format.

use std::io::{self, Seek, SeekFrom};
use symphonia::core::{
    io::{MediaSource, MediaSourceStream, ReadBytes, ScopedStream, SeekBuffered},
    meta::{MetadataBuilder, MetadataRevision, StandardTagKey, Tag},
};
use symphonia_metadata::id3v2::read_id3v2;

// Text used for display is small. Skip oversized fields without buffering them.
const MAX_TEXT_BYTES: u32 = 64 * 1024;

type Size = fn([u8; 4]) -> u32;

#[derive(Default)]
pub(super) struct Info {
    pub(super) native: MetadataRevision,
    pub(super) id3: MetadataRevision,
    pub(super) frames: Option<u64>,
}

pub(super) fn read(stream: &mut MediaSourceStream) -> io::Result<Info> {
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
    let mut native = MetadataBuilder::new();
    let mut id3 = MetadataBuilder::new();
    let mut frames = None;
    let wave = &header[..4] == b"RIFF";
    chunks(stream, end, order, |stream, id, len, end| {
        match &id {
            b"COMM" if !wave && len >= 6 => {
                // numSampleFrames excludes the offset and block-size words in SSND.
                stream.ignore_bytes(2)?;
                frames = Some(u64::from(stream.read_be_u32()?));
            }
            b"ID3 " | b"id3 " => {
                // A malformed optional tag must not hide an otherwise playable track.
                let _ = read_id3v2(&mut ScopedStream::new(stream, u64::from(len)), &mut id3);
            }
            b"LIST" if wave && len >= 4 && &stream.read_quad_bytes()? == b"INFO" => {
                chunks(stream, end, order, |stream, id, len, _| {
                    if len <= MAX_TEXT_BYTES && matches!(&id, b"INAM" | b"TITL" | b"IART" | b"IPRD")
                    {
                        let bytes = stream.read_boxed_slice_exact(len as usize)?;
                        native.add_tag(symphonia_metadata::riff::parse(id, &bytes));
                    }
                    Ok(())
                })?;
            }
            b"NAME" | b"AUTH" if !wave && len <= MAX_TEXT_BYTES => {
                let key = if &id == b"NAME" {
                    StandardTagKey::TrackTitle
                } else {
                    StandardTagKey::Artist
                };
                let bytes = stream.read_boxed_slice_exact(len as usize)?;
                native.add_tag(Tag::new(
                    Some(key),
                    "",
                    String::from_utf8_lossy(&bytes).into(),
                ));
            }
            _ => (),
        }
        Ok(())
    })?;
    stream.rewind()?;
    Ok(Info {
        native: native.metadata(),
        id3: id3.metadata(),
        frames,
    })
}

/// Visit each complete chunk within a parent, seeking past its payload and odd-byte pad.
fn chunks(
    stream: &mut MediaSourceStream,
    end: u64,
    size: Size,
    mut visit: impl FnMut(&mut MediaSourceStream, [u8; 4], u32, u64) -> io::Result<()>,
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
