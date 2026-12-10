//! Stream a rekordbox ANLZ file (DAT, EXT, or 2EX) from an open file.
//!
//! [`read`] uses one caller-owned buffer. The refill callback can borrow an SD
//! file across an await. For a bounded RTICX task, pass a one-sector buffer
//! and yield in the refill callback even when a cached read is ready. Event
//! handlers run inline and borrowed waveform columns expire on return.
//!
//! The [ANLZ format description] documents the big-endian sections and fields.
//!
//! [ANLZ format description]: https://djl-analysis.deepsymmetry.org/rekordbox-export-analysis/anlz.html

mod writer;
pub use writer::{Section, beat_bytes, write};

#[cfg(feature = "std")]
mod file;
#[cfg(feature = "std")]
pub use file::{read_from, write_to};

/// One decoded record or a borrowed run of monochrome waveform columns.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Event<'a> {
    /// One `PPTH` UTF-16 code unit, including the final zero of each path.
    PathUnit(u16),
    /// A `PQTZ` grid header, including empty grids.
    BeatGrid {
        /// Raw grid flags. The low 16 bits carry a signed millisecond correction.
        flags: u32,
        /// Number of beat records to follow.
        count: u32,
    },
    /// One `PQTZ` beat, in file order.
    Beat {
        /// Position within the bar. A downbeat has value 1.
        beat_in_bar: u16,
        /// Tempo at this beat, in hundredths of a BPM.
        tempo_centi_bpm: u16,
        /// Stored milliseconds from track start, before the grid correction.
        time_ms: u32,
    },
    /// `PWAV` overview columns. The low five bits give the height.
    Preview(&'a [u8]),
    /// `PWV3` scrolling columns, at 150 columns per second.
    Detail(&'a [u8]),
    /// Opaque bytes following another tag's common 12-byte header, including
    /// its header extension. Offsets start at zero for each occurrence.
    Other {
        /// Four-character tag.
        tag: [u8; 4],
        /// Number of leading bytes belonging to the tag-specific header extension.
        header_extra: u32,
        /// Position within the opaque bytes.
        offset: u32,
        /// Declared byte count after the common header.
        total: u32,
        /// Borrowed bytes in file order.
        data: &'a [u8],
    },
}

/// A file read or format error.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error<E> {
    /// The refill callback failed.
    Read(E),
    /// The output callback failed.
    Write(E),
    /// The output callback accepted zero bytes while bytes remained.
    WriteZero,
    /// The caller supplied an empty buffer or reported more bytes than fit.
    InvalidBuffer,
    /// The file does not start with `PMAI`.
    InvalidMagic,
    /// A header, count, or payload exceeds its enclosing extent or disagrees with it.
    InvalidLength,
    /// The UTF-16 path is missing its terminator or contains an interior zero.
    InvalidPath,
    /// The file ended inside a header or payload.
    UnexpectedEof,
}

impl<E: core::fmt::Display> core::fmt::Display for Error<E> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::Read(e) | Self::Write(e) => return core::fmt::Display::fmt(e, f),
            Self::WriteZero => "ANLZ sink accepted zero bytes",
            Self::InvalidBuffer => "invalid ANLZ transfer buffer or byte count",
            Self::InvalidMagic => "missing PMAI file header",
            Self::InvalidLength => "inconsistent ANLZ section or file length",
            Self::InvalidPath => "invalid ANLZ path terminator",
            Self::UnexpectedEof => "incomplete ANLZ field or payload",
        })
    }
}

impl<E: core::error::Error + 'static> core::error::Error for Error<E> {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        match self {
            Self::Read(e) | Self::Write(e) => Some(e),
            _ => None,
        }
    }
}

/// Read one complete ANLZ file in a single forward pass.
///
/// `refill` reads into the supplied buffer and returns the number of bytes
/// written. A short read is valid. Zero means end of file. On a block device,
/// the filesystem should expose only bytes belonging to this file, including
/// the exact length of the last sector. Parsing stops at the declared file extent.
/// A refill may have prefetched trailing padding. Unrecognized tags can be
/// ignored by the visitor.
/// A caller building a persistent cache should commit it after `read` succeeds.
///
/// # Errors
///
/// Returns the first I/O or format error. Events preceding the error may
/// already have been delivered.
pub async fn read<E>(
    buffer: &mut [u8],
    refill: impl AsyncFnMut(&mut [u8]) -> Result<usize, E>,
    mut event: impl FnMut(Event<'_>),
) -> Result<(), Error<E>> {
    if buffer.is_empty() {
        return Err(Error::InvalidBuffer);
    }
    let mut input = Input {
        buffer,
        refill,
        pos: 0,
        end: 0,
    };
    let file = input.header().await?;
    if &file.tag != b"PMAI" {
        return Err(Error::InvalidMagic);
    }
    input.skip(file.extra).await?;
    let mut remaining = file.payload;
    while remaining != 0 {
        if remaining < 12 {
            return Err(Error::InvalidLength);
        }
        let tag = input.header().await?;
        remaining = remaining
            .checked_sub(tag.total)
            .ok_or(Error::InvalidLength)?;
        match &tag.tag {
            b"PPTH" => {
                let [bytes] = input.words(tag.extra).await?;
                if bytes != tag.payload || bytes < 2 || bytes % 2 != 0 {
                    return Err(Error::InvalidLength);
                }
                for index in 1..=bytes / 2 {
                    let unit = u16::from_be_bytes(input.array().await?);
                    if (unit == 0) != (index == bytes / 2) {
                        return Err(Error::InvalidPath);
                    }
                    event(Event::PathUnit(unit));
                }
            }
            b"PQTZ" => {
                let [_, flags, count] = input.words(tag.extra).await?;
                if count.checked_mul(8) != Some(tag.payload) {
                    return Err(Error::InvalidLength);
                }
                event(Event::BeatGrid { flags, count });
                for _ in 0..count {
                    event(Event::Beat {
                        beat_in_bar: u16::from_be_bytes(input.array().await?),
                        tempo_centi_bpm: u16::from_be_bytes(input.array().await?),
                        time_ms: u32::from_be_bytes(input.array().await?),
                    });
                }
            }
            b"PWAV" => {
                let [count, _] = input.words(tag.extra).await?;
                if count != tag.payload {
                    return Err(Error::InvalidLength);
                }
                input
                    .chunks(count, |bytes| event(Event::Preview(bytes)))
                    .await?;
            }
            b"PWV3" => {
                let [width, count, _] = input.words(tag.extra).await?;
                if width != 1 || count != tag.payload {
                    return Err(Error::InvalidLength);
                }
                input
                    .chunks(count, |bytes| event(Event::Detail(bytes)))
                    .await?;
            }
            _ => {
                let total = tag.total.saturating_sub(12);
                let mut offset = 0;
                input
                    .chunks(total, |data| {
                        event(Event::Other {
                            tag: tag.tag,
                            header_extra: tag.extra,
                            offset,
                            total,
                            data,
                        });
                        offset =
                            offset.saturating_add(u32::try_from(data.len()).unwrap_or(u32::MAX));
                    })
                    .await?;
            }
        }
    }
    Ok(())
}

struct Header {
    tag: [u8; 4],
    total: u32,
    extra: u32,
    payload: u32,
}

struct Input<'a, R> {
    buffer: &'a mut [u8],
    refill: R,
    pos: usize,
    end: usize,
}

impl<E, R: AsyncFnMut(&mut [u8]) -> Result<usize, E>> Input<'_, R> {
    /// Return up to `limit` bytes, refilling only once the buffer is exhausted.
    async fn next(&mut self, limit: usize) -> Result<&[u8], Error<E>> {
        if self.pos == self.end {
            self.end = (self.refill)(self.buffer).await.map_err(Error::Read)?;
            if self.end > self.buffer.len() {
                return Err(Error::InvalidBuffer);
            }
            self.pos = 0;
        }
        let start = self.pos;
        self.pos = start.saturating_add(limit).min(self.end);
        Ok(&self.buffer[start..self.pos])
    }

    async fn array<const N: usize>(&mut self) -> Result<[u8; N], Error<E>> {
        let mut field = [0; N];
        let mut dest = field.as_mut_slice();
        while !dest.is_empty() {
            let part = self.next(dest.len()).await?;
            if part.is_empty() {
                return Err(Error::UnexpectedEof);
            }
            let (head, tail) = dest.split_at_mut(part.len());
            head.copy_from_slice(part);
            dest = tail;
        }
        Ok(field)
    }

    async fn header(&mut self) -> Result<Header, Error<E>> {
        let tag = self.array().await?;
        let header = u32::from_be_bytes(self.array().await?);
        let total = u32::from_be_bytes(self.array().await?);
        Ok(Header {
            tag,
            total,
            extra: header.checked_sub(12).ok_or(Error::InvalidLength)?,
            payload: total.checked_sub(header).ok_or(Error::InvalidLength)?,
        })
    }

    /// Read the known header words, then skip any header extension.
    async fn words<const N: usize>(&mut self, bytes: u32) -> Result<[u32; N], Error<E>> {
        let known = u32::try_from(size_of::<[u32; N]>()).map_err(|_| Error::InvalidLength)?;
        let trailing = bytes.checked_sub(known).ok_or(Error::InvalidLength)?;
        let mut words = [0; N];
        for word in &mut words {
            *word = u32::from_be_bytes(self.array().await?);
        }
        self.skip(trailing).await?;
        Ok(words)
    }

    async fn chunks(
        &mut self,
        mut remaining: u32,
        mut visit: impl FnMut(&[u8]),
    ) -> Result<(), Error<E>> {
        if remaining == 0 {
            visit(&[]);
        }
        while remaining != 0 {
            let limit = usize::try_from(remaining).unwrap_or(usize::MAX);
            let part = self.next(limit).await?;
            if part.is_empty() {
                return Err(Error::UnexpectedEof);
            }
            visit(part);
            let len = u32::try_from(part.len()).map_err(|_| Error::InvalidLength)?;
            remaining = remaining.saturating_sub(len);
        }
        Ok(())
    }

    async fn skip(&mut self, len: u32) -> Result<(), Error<E>> {
        self.chunks(len, |_| {}).await
    }
}
