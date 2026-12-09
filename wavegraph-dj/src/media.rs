//! MP3 discovery and drag-and-drop selection.
use std::{
    fs, io,
    path::{Path, PathBuf},
};
pub(crate) use wavegraph::media::Track;
use wavegraph::media::read_track;

/// Number of stereo frames represented by each scrolling waveform peak pair.
pub(crate) const DETAIL_FRAMES: usize = 128;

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
    fn a_deck_accepts_one_mp3_per_drop() {
        let mp3 = PathBuf::from("Open Decks/Side A.MP3");
        let paths = [mp3.clone(), PathBuf::from("Side B.mp3")];
        assert_eq!(dropped_mp3(&paths[..1]), Some(mp3.as_path()));
        assert!(dropped_mp3(&paths).is_none());
        assert!(dropped_mp3(&[]).is_none());
        assert!(dropped_mp3(&[PathBuf::from("set.m3u")]).is_none());
    }
}
