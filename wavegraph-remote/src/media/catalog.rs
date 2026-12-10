//! Map a decoded catalog request to local metadata or a target-owned recording.
use super::{Failure, Field, Record, TrackId};
use wavegraph_media::{Library, Storage};

/// Work for the endpoint after checking the mount generation and track index.
#[derive(Debug)]
pub enum Selection<M, S> {
    /// Enumeration reached the end of this mount.
    End,
    /// Return the requested range of one metadata field using [`super::field_chunk`].
    Read {
        /// ID qualified by the current mount.
        track: TrackId,
        /// Requested field.
        field: Field,
        /// Byte offset into that field.
        offset: u32,
        /// Metadata supplied by this storage backend.
        metadata: M,
    },
    /// Route the selected recording to the requested local node.
    Play {
        /// Graph node requested by the client.
        node: u8,
        /// Target-owned recording handle.
        source: S,
    },
}

/// Resolve a request on the DSP. The same lookup accepts records decoded from USB MIDI
/// or a local socket. The caller schedules file access and playback on its own executor.
/// # Errors
/// Returns a protocol failure for stale mounts, malformed requests and storage errors.
pub fn resolve<'a, S: Storage>(
    library: &'a Library<S>,
    request: Record<'_>,
) -> Result<Selection<S::Metadata<'a>, S::Source>, Failure> {
    let id = match request {
        Record::Read { track, .. } | Record::Play { track, .. } => track,
        _ => return Err(Failure::Invalid),
    };
    let generation = library.generation();
    if id.catalog == 0 {
        if id != TrackId::FIRST || !matches!(request, Record::Read { offset: 0, .. }) {
            return Err(Failure::Invalid);
        }
    } else if id.catalog != generation.get() {
        return Err(Failure::Stale);
    }
    match request {
        Record::Read { field, offset, .. } => Ok(
            match library
                .metadata(id.index)
                .map_err(|_| Failure::Unavailable)?
            {
                Some(metadata) => Selection::Read {
                    track: TrackId {
                        catalog: generation.get(),
                        index: id.index,
                    },
                    field,
                    offset,
                    metadata,
                },
                None => Selection::End,
            },
        ),
        Record::Play { node, .. } => Ok(Selection::Play {
            node,
            source: library
                .select(generation, id.index)
                .map_err(|_| Failure::Unavailable)?
                .ok_or(Failure::Unavailable)?,
        }),
        _ => Err(Failure::Invalid),
    }
}
