//! Per-user DJ settings. The library scanner and the Preferences screen share one model.

use gpui::{App, Context, Task, prelude::*};
use serde::{Deserialize, Serialize};
use std::{
    ffi::OsString,
    io,
    path::{Path, PathBuf},
};
use wavegraph_media::key::Key;

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum KeyNotation {
    #[default]
    Camelot,
    Traditional,
}

impl KeyNotation {
    pub(crate) fn label(self, key: Key) -> &'static str {
        match self {
            Self::Camelot => key.camelot(),
            Self::Traditional => key.traditional(),
        }
    }
}

// Most folders serialize as a plain TOML string. Preserve native filenames
// that cannot be represented as Unicode without changing their spelling.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(untagged)]
enum Folder {
    Text(String),
    Native(OsString),
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub(crate) struct Preferences {
    library_folder: Option<Folder>,
    pub(crate) key_notation: KeyNotation,
}

impl Preferences {
    pub(crate) fn library_folder(&self) -> Option<&Path> {
        self.library_folder.as_ref().map(|folder| match folder {
            Folder::Text(text) => Path::new(text),
            Folder::Native(native) => Path::new(native),
        })
    }

    fn apply(&mut self, change: &Change) {
        match change {
            Change::LibraryFolder(path) => {
                self.library_folder = Some(match path.to_str() {
                    Some(text) => Folder::Text(text.to_owned()),
                    None => Folder::Native(path.as_os_str().to_owned()),
                });
            }
            Change::KeyNotation(notation) => self.key_notation = *notation,
        }
    }
}

pub(crate) enum Change {
    LibraryFolder(PathBuf),
    KeyNotation(KeyNotation),
}

fn config_path() -> Result<PathBuf, confy::ConfyError> {
    confy::get_configuration_file_path("wavegraph-dj", "preferences")
}

pub(crate) fn load() -> Result<Preferences, confy::ConfyError> {
    confy::change_config_strategy(confy::ConfigStrategy::Native);
    confy::load_path(config_path()?)
}

fn save(path: &Path, changes: &[Change]) -> io::Result<()> {
    // Apply the edited fields to the latest readable configuration.
    let mut values: Preferences = confy::load_path(path).map_err(io::Error::other)?;
    for change in changes {
        values.apply(change);
    }
    let directory = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let temporary = tempfile::NamedTempFile::new_in(directory)?;
    confy::store_path(temporary.path(), values).map_err(io::Error::other)?;
    temporary.persist(path)?;
    Ok(())
}

pub(crate) struct Settings {
    pub(crate) values: Preferences,
    pub(crate) error: Option<String>,
    changes: async_channel::Sender<Change>,
}

impl Settings {
    pub(crate) fn new(
        loaded: Result<Preferences, confy::ConfyError>,
        cx: &mut Context<Self>,
    ) -> Self {
        let (values, error) = match loaded {
            Ok(values) => (values, None),
            Err(error) => {
                tracing::warn!(%error, "could not load DJ preferences");
                (
                    Preferences::default(),
                    Some(format!("Could not load preferences: {error}")),
                )
            }
        };
        let (changes, requests) = async_channel::unbounded();
        let (status, results) = async_channel::unbounded();
        let writer = cx.background_spawn(async move {
            let mut pending = Vec::new();
            while let Ok(change) = requests.recv().await {
                // A later successful edit also saves any fields that failed to write.
                pending
                    .retain(|old| core::mem::discriminant(old) != core::mem::discriminant(&change));
                pending.push(change);
                let result = config_path()
                    .map_err(io::Error::other)
                    .and_then(|path| save(&path, &pending));
                if result.is_ok() {
                    pending.clear();
                }
                let error = result.err().map(|error| {
                    tracing::warn!(%error, "could not save DJ preferences");
                    format!("Could not save preferences: {error}")
                });
                let _ = status.try_send(error);
            }
        });
        cx.spawn(async move |settings, cx| {
            while let Ok(error) = results.recv().await {
                if settings
                    .update(cx, |settings, cx| {
                        if settings.error != error {
                            settings.error = error;
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        // The last window can close before GPUI runs its quit observers.
        let finish = changes.clone();
        let mut writer = Some(writer);
        App::on_app_quit(cx, move |_| {
            finish.close();
            writer.take().unwrap_or_else(|| Task::ready(()))
        })
        .detach();
        Self {
            values,
            error,
            changes,
        }
    }

    pub(crate) fn change(&mut self, change: Change, cx: &mut Context<Self>) {
        let current = match &change {
            Change::LibraryFolder(path) => self.values.library_folder() == Some(path.as_path()),
            Change::KeyNotation(notation) => self.values.key_notation == *notation,
        };
        if current && self.error.is_none() {
            return;
        }
        self.values.apply(&change);
        let _ = self.changes.try_send(change);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_round_trip_and_missing_fields_take_their_defaults() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let file = root.path().join("prefs.toml");
        let music = root.path().join("DJ Library");
        std::fs::write(&file, "key_notation = 'traditional'\n")?;
        save(&file, &[Change::LibraryFolder(music.clone())])?;
        let stored: Preferences = confy::load_path(&file).map_err(io::Error::other)?;
        assert_eq!(stored.key_notation, KeyNotation::Traditional);
        assert_eq!(stored.library_folder(), Some(music.as_path()));
        save(&file, &[Change::KeyNotation(KeyNotation::Camelot)])?;
        let stored: Preferences = confy::load_path(&file).map_err(io::Error::other)?;
        assert_eq!(stored.library_folder(), Some(music.as_path()));
        assert_eq!(stored.key_notation, KeyNotation::Camelot);
        std::fs::write(&file, "library_folder = 'Music'\n")?;
        let stored: Preferences = confy::load_path(&file).map_err(io::Error::other)?;
        assert_eq!(stored.key_notation, KeyNotation::Camelot);
        Ok(())
    }

    #[test]
    fn an_unreadable_config_survives_an_edit() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let file = root.path().join("prefs.toml");
        let invalid = "key_notation = [";
        std::fs::write(&file, invalid)?;
        assert!(save(&file, &[Change::KeyNotation(KeyNotation::Traditional)]).is_err());
        assert_eq!(std::fs::read_to_string(file)?, invalid);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn native_folder_names_round_trip() -> io::Result<()> {
        use std::os::unix::ffi::OsStringExt as _;

        let root = tempfile::tempdir()?;
        let file = root.path().join("prefs.toml");
        let folder = root.path().join(OsString::from_vec(vec![0xff]));
        save(&file, &[Change::LibraryFolder(folder.clone())])?;
        let loaded: Preferences = confy::load_path(file).map_err(io::Error::other)?;
        assert_eq!(loaded.library_folder(), Some(folder.as_path()));
        Ok(())
    }
}
