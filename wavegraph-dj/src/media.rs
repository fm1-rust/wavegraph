//! File-manager drops onto a DJ deck.
use core::num::NonZeroU64;
use std::path::{Path, PathBuf};
use wavegraph_media::supports_path;
pub(crate) use wavegraph_media::{LibraryEntry, SongLibrary, TrackSource};

#[derive(Clone, Copy)]
pub(crate) struct RowId {
    pub(crate) mount: NonZeroU64,
    pub(crate) index: usize,
}

#[derive(Clone)]
pub(crate) struct LibraryTrack {
    pub(crate) id: RowId,
    pub(crate) entry: LibraryEntry,
}

pub(crate) fn dropped_track(paths: &[PathBuf]) -> Option<&Path> {
    match paths {
        [path] if supports_path(path) => Some(path),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_deck_accepts_one_supported_track_per_drop() {
        let paths = [PathBuf::from("Open Decks/Side A.FLAC")];
        assert_eq!(
            dropped_track(&paths),
            supports_path(&paths[0]).then_some(paths[0].as_path())
        );
        assert!(dropped_track(&[PathBuf::from("set.m3u")]).is_none());
        assert!(dropped_track(&[PathBuf::from("A.mp3"), PathBuf::from("B.mp3")]).is_none());
        assert!(dropped_track(&[]).is_none());
    }
}
