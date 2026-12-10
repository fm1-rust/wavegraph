//! Per-recording hot cues in rekordbox analysis files or an adjacent WaveGraph file.
use super::{AnalysisFiles, AnalysisKind, SourceStamp, rekordbox::path_and_tempo, source_stamp};
use crate::{TrackSource, source::open_regular};
use cap_fs_ext::{FollowSymlinks, MetadataExt as _, OpenOptionsFollowExt as _};
use std::{
    ffi::OsString,
    fs::File,
    io::{self, Read, Write},
    path::Path,
};
pub use wavegraph_rbox::cues::HotCues;
use wavegraph_rbox::cues::{HotCueList, edit_hot_cue, empty_cue_file, hot_cues};

/// Storage for edits to one opened recording. The recording and companion paths
/// retain the directory authority supplied by the file picker or library mount.
#[derive(Debug)]
pub struct HotCueFile {
    recording: TrackSource,
    id: (u64, u64),
    location: (u64, u64, OsString),
    stamp: Option<SourceStamp>,
    basic: Option<TrackSource>,
    extended: Option<TrackSource>,
    sidecar: TrackSource,
}

fn identity(file: &File) -> io::Result<(u64, u64)> {
    let meta = cap_std::fs::Metadata::from_file(file)?;
    Ok((meta.dev(), meta.ino()))
}
const MAX_BYTES: u64 = 64 << 20;
fn read_file(source: &TrackSource) -> io::Result<Vec<u8>> {
    source.in_parent(|dir, name| {
        let file = open_regular(dir, name)?;
        if file.metadata()?.len() > MAX_BYTES {
            return Err(invalid("oversized cue file"));
        }
        let mut bytes = Vec::new();
        file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(invalid("oversized cue file"));
        }
        Ok(bytes)
    })
}
fn optional(source: &TrackSource) -> io::Result<Option<Vec<u8>>> {
    match read_file(source) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}
fn invalid(error: impl Into<Box<dyn core::error::Error + Send + Sync>>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}

fn vendor(source: &TrackSource, track: &Path) -> io::Result<(Vec<u8>, Option<HotCueList>)> {
    let bytes = read_file(source)?;
    // Recheck PPTH on the very bytes being read or edited. A re-export can
    // reuse the catalog's ANLZ filename for a different track after indexing.
    if path_and_tempo(bytes.as_slice()).is_none_or(|(path, _)| path != track) {
        return Err(invalid("analysis belongs to another recording"));
    }
    let cues = hot_cues(&bytes).map_err(invalid)?;
    Ok((bytes, cues))
}

impl AnalysisFiles {
    /// Open the user-editable hot cues. Run this and subsequent writes on a file worker.
    /// Returns a storage handle and the eight positions in milliseconds, A first.
    /// # Errors
    /// Reports inaccessible or malformed cue files without treating them as empty banks.
    pub fn open_hot_cues(&self) -> io::Result<(HotCueFile, HotCues)> {
        let audio = self.source.open()?;
        let mut sidecar = self.source.clone();
        sidecar.path.as_mut_os_string().push(".wg-cues");
        let (mut basic, mut extended) = (None, None);
        let mut cues = [None; 8];
        if let Some(rb) = self.rekordbox() {
            for (kind, target) in [
                (AnalysisKind::Dat, &mut basic),
                (AnalysisKind::Ext, &mut extended),
            ] {
                if let Some(path) = &rb.files[kind as usize]
                    && let (_, Some(list)) = vendor(path, self.source.name())?
                    && (kind == AnalysisKind::Dat || matches!(list, HotCueList::Extended(_)))
                {
                    *target = Some(path.clone());
                    cues = list.points();
                }
            }
        }
        if extended.is_none()
            && let Some(bytes) = optional(&sidecar)?
        {
            let local = hot_cues(&bytes)
                .map_err(invalid)?
                .ok_or_else(|| invalid("missing hot cue list"))?
                .points();
            // Legacy DAT files only represent A-C. Keep D-H portable beside the audio.
            let start = if basic.is_some() { 3 } else { 0 };
            cues[start..].copy_from_slice(&local[start..]);
        }
        let target = extended.as_ref().or(basic.as_ref()).unwrap_or(&sidecar);
        let location = target.in_parent(|dir, name| {
            let parent = dir.dir_metadata()?;
            Ok((parent.dev(), parent.ino(), name.to_owned()))
        })?;
        Ok((
            HotCueFile {
                recording: self.source.clone(),
                id: identity(&audio)?,
                stamp: source_stamp(&audio.metadata()?),
                location,
                basic,
                extended,
                sidecar,
            },
            cues,
        ))
    }
}

impl HotCueFile {
    /// Whether both handles address the same cue files for the same version of the recording.
    #[must_use]
    pub fn shares_cues_with(&self, other: &Self) -> bool {
        self.id == other.id && self.stamp == other.stamp && self.location == other.location
    }

    /// Change one zero-based slot. Reopen current lists and merge only that slot.
    /// A-C are mirrored into the legacy DAT when present. The EXT is authoritative.
    /// `previous` protects a newer edit by another writer to the same slot.
    /// # Errors
    /// Reports a changed recording or cue, invalid slot, malformed file, or write failure.
    pub fn set(&self, slot: u8, previous: Option<u32>, point: Option<u32>) -> io::Result<()> {
        let index = usize::from(slot);
        if index >= 8 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        // Keep the lock on a stable sibling. The cue files are atomically replaced,
        // and locking the recording itself can deny concurrent decoder reads on Windows.
        let location = self
            .extended
            .as_ref()
            .or(self.basic.as_ref())
            .unwrap_or(&self.sidecar);
        let _lock = location.in_parent(|dir, name| {
            let mut lock_name = name.to_owned();
            lock_name.push(".wg-lock");
            let mut options = cap_std::fs::OpenOptions::new();
            options
                .read(true)
                .write(true)
                .create(true)
                .follow(FollowSymlinks::No);
            #[cfg(windows)]
            {
                use cap_std::fs::OpenOptionsExt as _;
                options.share_mode(0);
            }
            #[cfg(unix)]
            {
                use cap_std::fs::OpenOptionsExt as _;
                options.custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY);
            }
            let lock = dir.open_with(&lock_name, &options)?.into_std();
            if !lock.metadata()?.is_file() {
                return Err(invalid("expected a regular cue lock file"));
            }
            #[cfg(all(
                unix,
                not(any(
                    target_os = "solaris",
                    target_os = "espidf",
                    target_os = "horizon",
                    target_os = "vita"
                ))
            ))]
            rustix::fs::flock(&lock, rustix::fs::FlockOperation::NonBlockingLockExclusive)?;
            #[cfg(any(
                target_os = "solaris",
                target_os = "espidf",
                target_os = "horizon",
                target_os = "vita"
            ))]
            return Err(io::ErrorKind::Unsupported.into());
            Ok(lock)
        })?;
        let audio = self.recording.open()?;
        if identity(&audio)? != self.id || source_stamp(&audio.metadata()?) != self.stamp {
            return Err(io::Error::other("recording changed since loading hot cues"));
        }
        let mut changes = Vec::new();
        let mut current = None;
        for source in [
            self.basic.as_ref().filter(|_| slot < 3),
            self.extended.as_ref(),
        ]
        .into_iter()
        .flatten()
        {
            let (bytes, bank) = vendor(source, self.recording.name())?;
            current = Some(
                bank.ok_or_else(|| invalid("missing exported hot cue list"))?
                    .points()[index],
            );
            changes.push((source, Some(bytes)));
        }
        if changes.is_empty() {
            let old = optional(&self.sidecar)?;
            let bank = old.as_deref().map(hot_cues).transpose().map_err(invalid)?;
            if bank == Some(None) {
                return Err(invalid("missing local hot cue list"));
            }
            current = Some(bank.flatten().and_then(|cues| cues.points()[index]));
            changes.push((&self.sidecar, old));
        }
        if current != Some(previous) && current != Some(point) {
            return Err(io::Error::other("hot cue was edited by another writer"));
        }
        let mut edits = Vec::new();
        for (source, old) in changes {
            let mut new = old.clone().unwrap_or_else(empty_cue_file);
            if edit_hot_cue(&mut new, slot, point).map_err(invalid)? {
                edits.push((source, old, new));
            }
        }
        // Stage complete replacement bytes before publishing either replica. If
        // publishing the authoritative EXT fails, restore the earlier DAT change.
        for (i, (source, old, new)) in edits.iter().enumerate() {
            if let Err(error) = replace(source, old.as_deref(), new) {
                if i != 0
                    && let (prior, Some(original), written) = &edits[0]
                {
                    replace(prior, Some(written), original).map_err(|rollback| {
                        io::Error::other(format!(
                            "{error}; restoring legacy cues failed: {rollback}"
                        ))
                    })?;
                }
                return Err(error);
            }
        }
        Ok(())
    }
}

fn replace(source: &TrackSource, expected: Option<&[u8]>, bytes: &[u8]) -> io::Result<()> {
    source.in_parent(|dir, name| {
        let mut temp = cap_tempfile::TempFile::new(dir)?;
        temp.write_all(bytes)?;
        match (open_regular(dir, name), expected) {
            (Ok(mut file), Some(old)) => {
                let permissions = file.metadata()?.permissions();
                if permissions.readonly() {
                    return Err(io::ErrorKind::PermissionDenied.into());
                }
                // Compare the original through the same directory handle used for replacement.
                let mut buf = [0; 8192];
                for chunk in old.chunks(buf.len()) {
                    file.read_exact(&mut buf[..chunk.len()])?;
                    if &buf[..chunk.len()] != chunk {
                        return Err(io::Error::other("cue file changed"));
                    }
                }
                if file.read(&mut buf[..1])? != 0 {
                    return Err(io::Error::other("cue file changed"));
                }
                temp.as_file()
                    .set_permissions(cap_std::fs::Permissions::from_std(permissions))?;
            }
            (Err(e), None) if e.kind() == io::ErrorKind::NotFound => {}
            (Err(e), _) => return Err(e),
            _ => return Err(io::Error::other("cue file changed")),
        }
        temp.as_file().sync_all()?;
        temp.replace(name)
    })
}
