//! Local file selections and directory-scoped library entries.
#[cfg(any(unix, windows))]
use alloc::sync::Arc;
#[cfg(any(unix, windows))]
use cap_std::fs::Dir;
use std::{
    fs::File,
    io,
    path::{Path, PathBuf},
};

/// A file selected locally or obtained from an indexed song library.
#[derive(Clone, Debug)]
pub struct TrackSource {
    pub(super) path: PathBuf,
    #[cfg(any(unix, windows))]
    pub(super) root: Option<Arc<Dir>>,
    #[cfg(all(any(unix, windows), feature = "onelibrary-db", feature = "decode"))]
    // Browsing tags and the musical fields actually supplied by the catalog.
    // File-only musical tags are probed again when the decoder opens the source.
    pub(super) tags: Option<(Arc<crate::TrackMetadata>, crate::MusicalMetadata)>,
}

impl TrackSource {
    /// Select a file with the application's ambient authority, e.g. from a file picker.
    #[must_use]
    pub fn local(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            #[cfg(any(unix, windows))]
            root: None,
            #[cfg(all(any(unix, windows), feature = "onelibrary-db", feature = "decode"))]
            tags: None,
        }
    }

    #[cfg(all(any(unix, windows), feature = "decode"))]
    pub(crate) fn scoped(root: Arc<Dir>, path: PathBuf) -> Self {
        Self {
            path,
            root: Some(root),
            #[cfg(feature = "onelibrary-db")]
            tags: None,
        }
    }

    /// Name supplied by the file picker, or a path relative to the exported directory.
    #[must_use]
    pub fn name(&self) -> &Path {
        &self.path
    }

    /// Open this recording read-only. Library entries resolve against their original
    /// directory handle. The returned file has been checked to be a regular file.
    ///
    /// # Errors
    /// Reports an inaccessible, out-of-scope, or non-regular file.
    pub fn open(&self) -> io::Result<File> {
        #[cfg(any(unix, windows))]
        if self.root.is_some() {
            return self.in_parent(open_regular);
        }
        let mut options = std::fs::OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            // A selection may have been replaced with a FIFO since the picker closed.
            options.custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY);
        }
        regular_file(options.open(&self.path)?)
    }

    #[cfg(any(unix, windows))]
    pub(crate) fn in_parent<T>(
        &self,
        f: impl FnOnce(&Dir, &std::ffi::OsStr) -> io::Result<T>,
    ) -> io::Result<T> {
        let name = self.path.file_name().ok_or(io::ErrorKind::InvalidInput)?;
        let parent = self.path.parent().ok_or(io::ErrorKind::InvalidInput)?;
        if let Some(root) = &self.root {
            in_directory(root, parent, |dir| f(dir, name))
        } else {
            let parent = if parent.as_os_str().is_empty() {
                Path::new(".")
            } else {
                parent
            };
            f(
                &Dir::open_ambient_dir(parent, cap_std::ambient_authority())?,
                name,
            )
        }
    }
}

#[cfg(any(unix, windows))]
pub(crate) fn open_regular(dir: &Dir, name: &std::ffi::OsStr) -> io::Result<File> {
    use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt as _};
    let mut options = cap_std::fs::OpenOptions::new();
    options.read(true).follow(FollowSymlinks::No);
    #[cfg(unix)]
    {
        use cap_std::fs::OpenOptionsExt as _;
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY);
    }
    if !dir.symlink_metadata(name)?.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    regular_file(dir.open_with(name, &options)?.into_std())
}

// Traverse each component from a live handle so that a link substituted after
// enumeration is also refused. Keep at most one intermediate directory open.
#[cfg(any(unix, windows))]
pub(super) fn in_directory<T>(
    root: &Dir,
    path: &Path,
    operation: impl FnOnce(&Dir) -> io::Result<T>,
) -> io::Result<T> {
    use cap_fs_ext::DirExt as _;
    use std::path::Component;
    let mut child = None;
    for part in path.components() {
        let Component::Normal(name) = part else {
            return Err(io::ErrorKind::InvalidInput.into());
        };
        child = Some(child.as_ref().unwrap_or(root).open_dir_nofollow(name)?);
    }
    operation(child.as_ref().unwrap_or(root))
}

fn regular_file(file: File) -> io::Result<File> {
    if file.metadata()?.is_file() {
        Ok(file)
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected a regular audio file",
        ))
    }
}
