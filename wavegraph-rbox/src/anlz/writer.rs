use super::Error;

/// A section to write. Lengths are known before the first output transfer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Section {
    /// UTF-16BE path. Count code units excluding the zero terminator added by the writer.
    Path(u32),
    /// Eight-byte beat records. Use [`beat_bytes`] to encode each one.
    BeatGrid {
        /// Count of beat records.
        count: u32,
        /// Raw flags and signed millisecond correction from the grid header.
        flags: u32,
    },
    /// Number of monochrome overview columns.
    Preview(u32),
    /// Number of monochrome scrolling columns.
    Detail(u32),
    /// Opaque tag. Supply its header extension and payload in one byte stream.
    Other {
        /// Four-character tag.
        tag: [u8; 4],
        /// Number of leading opaque bytes belonging to the header extension.
        header_extra: u32,
        /// Total opaque bytes following the common 12-byte header.
        bytes: u32,
    },
}

/// Encode a beat's bar position, tempo in hundredths of BPM, and time in milliseconds.
#[must_use]
pub fn beat_bytes(beat_in_bar: u16, tempo_centi_bpm: u16, time_ms: u32) -> [u8; 8] {
    let [a, b] = beat_in_bar.to_be_bytes();
    let [c, d] = tempo_centi_bpm.to_be_bytes();
    let [e, f, g, h] = time_ms.to_be_bytes();
    [a, b, c, d, e, f, g, h]
}

struct Layout {
    tag: [u8; 4],
    extra: [u32; 3],
    header: u32,
    source_bytes: u32,
    total: u32,
}

impl Section {
    /// Plan an application-defined tag whose payload starts after its common header.
    #[must_use]
    pub const fn other(tag: [u8; 4], bytes: u32) -> Self {
        Self::Other {
            tag,
            header_extra: 0,
            bytes,
        }
    }

    /// Plan a new beat grid with zero timing correction.
    #[must_use]
    pub const fn beats(count: u32) -> Self {
        Self::BeatGrid {
            count,
            flags: 0x0008_0000,
        }
    }

    fn layout(self) -> Option<Layout> {
        let (tag, header, extra, source_bytes, payload) = match self {
            Self::Path(units) => {
                let source = units.checked_mul(2)?;
                let size = source.checked_add(2)?;
                (*b"PPTH", 16u32, [size, 0, 0], source, size)
            }
            Self::BeatGrid { count, flags } => {
                let size = count.checked_mul(8)?;
                (*b"PQTZ", 24, [0, flags, count], size, size)
            }
            Self::Preview(count) => (*b"PWAV", 20, [count, 0x0001_0000, 0], count, count),
            Self::Detail(count) => (*b"PWV3", 24, [1, count, 0x0096_0000], count, count),
            Self::Other {
                tag,
                header_extra,
                bytes,
            } => {
                if matches!(&tag, b"PMAI" | b"PPTH" | b"PQTZ" | b"PWAV" | b"PWV3") {
                    return None;
                }
                (
                    tag,
                    12u32.checked_add(header_extra)?,
                    [0; 3],
                    bytes,
                    bytes.checked_sub(header_extra)?,
                )
            }
        };
        Some(Layout {
            tag,
            extra,
            header,
            source_bytes,
            total: header.checked_add(payload)?,
        })
    }
}

/// Create an ANLZ stream in section order, without seeking or allocating.
///
/// `source` receives the section index and space in the output buffer. It
/// fills up to that many payload bytes and returns the actual count. Each
/// section consumes exactly its declared source length. Both callbacks may
/// suspend and may make short transfers. An RTICX task can yield before each
/// sink transfer, including one which would otherwise complete immediately.
///
/// # Errors
///
/// Invalid lengths and reserved raw tags are rejected before output starts.
/// A short source, invalid path, or I/O error can leave a partial destination.
pub async fn write<E>(
    buffer: &mut [u8],
    sections: &[Section],
    mut source: impl AsyncFnMut(usize, &mut [u8]) -> Result<usize, E>,
    sink: impl AsyncFnMut(&[u8]) -> Result<usize, E>,
) -> Result<(), Error<E>> {
    if buffer.is_empty() {
        return Err(Error::InvalidBuffer);
    }
    let total = sections
        .iter()
        .try_fold(28u32, |n, s| n.checked_add(s.layout()?.total))
        .ok_or(Error::InvalidLength)?;
    let mut out = Output {
        buffer,
        used: 0,
        sink,
    };
    out.put(b"PMAI").await?;
    for word in [28, total, 1, 0x0001_0000, 0x0001_0000, 0] {
        out.put(&word.to_be_bytes()).await?;
    }
    for (index, section) in sections.iter().enumerate() {
        let layout = section.layout().ok_or(Error::InvalidLength)?;
        out.put(&layout.tag).await?;
        out.put(&layout.header.to_be_bytes()).await?;
        out.put(&layout.total.to_be_bytes()).await?;
        let words = if matches!(section, Section::Other { .. }) {
            0
        } else {
            layout.header.saturating_sub(12) / 4
        };
        for word in layout
            .extra
            .iter()
            .take(usize::try_from(words).unwrap_or(3))
        {
            out.put(&word.to_be_bytes()).await?;
        }
        let path = matches!(section, Section::Path(_));
        let mut high = None;
        let mut left = layout.source_bytes;
        while left != 0 {
            let dest = out.space().await?;
            let limit = dest.len().min(usize::try_from(left).unwrap_or(usize::MAX));
            let n = source(index, &mut dest[..limit])
                .await
                .map_err(Error::Read)?;
            if n == 0 {
                return Err(Error::UnexpectedEof);
            }
            if n > limit {
                return Err(Error::InvalidBuffer);
            }
            if path {
                for &byte in &dest[..n] {
                    match high.take() {
                        Some(0) if byte == 0 => return Err(Error::InvalidPath),
                        Some(_) => (),
                        None => high = Some(byte),
                    }
                }
            }
            out.used = out.used.saturating_add(n);
            left = left.saturating_sub(u32::try_from(n).map_err(|_| Error::InvalidLength)?);
        }
        if path {
            out.put(&[0, 0]).await?;
        }
    }
    out.flush().await
}

struct Output<'a, W> {
    buffer: &'a mut [u8],
    used: usize,
    sink: W,
}

impl<E, W: AsyncFnMut(&[u8]) -> Result<usize, E>> Output<'_, W> {
    async fn flush(&mut self) -> Result<(), Error<E>> {
        let mut pending = &self.buffer[..self.used];
        while !pending.is_empty() {
            let n = (self.sink)(pending).await.map_err(Error::Write)?;
            if n == 0 {
                return Err(Error::WriteZero);
            }
            pending = pending.get(n..).ok_or(Error::InvalidBuffer)?;
        }
        self.used = 0;
        Ok(())
    }

    async fn space(&mut self) -> Result<&mut [u8], Error<E>> {
        if self.used == self.buffer.len() {
            self.flush().await?;
        }
        Ok(&mut self.buffer[self.used..])
    }

    async fn put(&mut self, mut bytes: &[u8]) -> Result<(), Error<E>> {
        while !bytes.is_empty() {
            let dest = self.space().await?;
            let n = bytes.len().min(dest.len());
            let (part, tail) = bytes.split_at(n);
            dest[..n].copy_from_slice(part);
            self.used = self.used.saturating_add(n);
            bytes = tail;
        }
        Ok(())
    }
}
