//! Modeless project controls in the step inspector. A path can also be dropped on the rack.
use super::{Bounds, Canvas, Panel};
use std::path::{Path, PathBuf};
use winit::keyboard::{KeyCode, ModifiersState};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum FileAction {
    Open,
    Save,
    Export,
}
pub(crate) struct FileRequest {
    pub action: FileAction,
    pub path: PathBuf,
}
#[derive(Default)]
pub(super) struct Files {
    path: Option<PathBuf>,
    entry: Option<(FileAction, String)>,
    selected: bool,
    overwrite: bool,
    pub(super) busy: bool,
    status: String,
    request: Option<FileRequest>,
}
impl FileAction {
    fn extension(self) -> &'static str {
        if self == Self::Export { "wav" } else { "wg338" }
    }
    fn title(self) -> &'static str {
        match self {
            Self::Open => "OPEN",
            Self::Save => "SAVE",
            Self::Export => "EXPORT WAV",
        }
    }
}
const ACTIONS: [FileAction; 3] = [FileAction::Open, FileAction::Save, FileAction::Export];

impl Panel {
    fn file_key(&self, action: FileAction) -> Bounds {
        let (x, w) = match action {
            FileAction::Open => (708., 45.),
            FileAction::Save => (756., 45.),
            FileAction::Export => (804., 82.),
        };
        Bounds::new(x, self.layout.step_inspector().centered_y(25.), w, 25.)
    }
    pub(super) fn file_revision(&self) -> (&str, Option<FileAction>, bool) {
        if let Some((action, entry)) = &self.files.entry {
            (entry, Some(*action), self.files.overwrite)
        } else {
            (&self.files.status, None, false)
        }
    }
    pub(super) fn draw_files(&self, c: &mut impl Canvas, editor: &super::Editor) {
        for action in ACTIONS {
            super::draw::button(
                c,
                self.file_key(action),
                action.title(),
                self.files.entry.as_ref().is_some_and(|v| v.0 == action),
                0x8fcabb,
            );
        }
        let strip = self.layout.step_inspector();
        let b = Bounds::new(894., strip.centered_y(25.), strip.width - 906., 25.);
        let (text, entry, replace) = self.file_revision();
        if entry.is_none() && self.draw_bar_edits(c, editor) {
            return;
        }
        if entry.is_none() && self.sync.connected && !self.sync.status.is_empty() {
            return;
        }
        if entry.is_some() {
            c.rect(b.x, b.y, b.width, b.height, 0x151919);
        }
        let limit = (b.width / 8.).max(4.) as usize;
        let detail = if replace {
            "Replace file? Enter / Esc".into()
        } else if text.chars().count() > limit {
            format!(
                "…{}",
                text.chars()
                    .skip(text.chars().count() - limit + 1)
                    .collect::<String>()
            )
        } else {
            text.to_owned()
        };
        c.text(
            b.x + 4.,
            b.centered_y(13.),
            12.,
            &detail,
            if entry.is_some() { 0x9ae3c7 } else { 0xabb4ae },
        );
    }
    pub(super) fn file_press(&mut self, x: f32, y: f32, shift: bool) -> bool {
        let Some(action) = ACTIONS
            .into_iter()
            .find(|&a| self.file_key(a).contains(x, y))
        else {
            return false;
        };
        self.file_action(action, shift);
        true
    }
    pub(crate) fn file_action(&mut self, action: FileAction, save_as: bool) {
        if self.files.busy || self.sync.direction.is_some() {
            return;
        }
        self.error = None;
        if action == FileAction::Save
            && !save_as
            && let Some(path) = self.files.path.clone()
        {
            self.request_file(action, path);
            return;
        }
        let path = self
            .files
            .path
            .clone()
            .unwrap_or_else(|| {
                let home = std::env::home_dir().unwrap_or_default();
                let documents = home.join("Documents");
                (if documents.is_dir() { documents } else { home }).join("Untitled.wg338")
            })
            .with_extension(action.extension());
        self.files.entry = Some((action, path.to_string_lossy().into_owned()));
        self.files.selected = true;
        self.files.overwrite = false;
    }
    pub(crate) fn request_file(&mut self, action: FileAction, path: PathBuf) {
        if self.files.busy || self.sync.direction.is_some() {
            return;
        }
        self.files.entry = None;
        self.files.busy = true;
        self.files.status = format!("{}…", action.title());
        self.files.request = Some(FileRequest { action, path });
    }
    pub(crate) fn take_file(&mut self) -> Option<FileRequest> {
        self.files.request.take()
    }
    pub(crate) fn file_done(
        &mut self,
        action: FileAction,
        path: &Path,
        result: std::io::Result<()>,
    ) {
        self.files.busy = false;
        self.files.status.clear();
        match result {
            Ok(()) => {
                if action != FileAction::Export {
                    self.files.path = Some(path.to_owned());
                }
                self.files.status = format!(
                    "{} {}",
                    match action {
                        FileAction::Open => "Opened",
                        FileAction::Save => "Saved",
                        FileAction::Export => "Exported",
                    },
                    path.file_name().unwrap_or_default().to_string_lossy()
                );
                self.error = None;
            }
            Err(e) => self.error = Some(e.to_string()),
        }
    }
    pub(crate) fn file_input(
        &mut self,
        code: KeyCode,
        text: Option<&str>,
        mods: ModifiersState,
    ) -> bool {
        let shortcut = mods.control_key() || mods.super_key();
        if shortcut
            && let Some(action) = match code {
                KeyCode::KeyO => Some(FileAction::Open),
                KeyCode::KeyS => Some(FileAction::Save),
                KeyCode::KeyE => Some(FileAction::Export),
                _ => None,
            }
        {
            self.file_action(action, mods.shift_key());
            return true;
        }
        let Some((action, entry)) = &mut self.files.entry else {
            return false;
        };
        match code {
            KeyCode::Escape => self.files.entry = None,
            KeyCode::Enter | KeyCode::NumpadEnter => {
                let action = *action;
                let mut path = PathBuf::from(entry.as_str());
                if entry.is_empty() {
                    return true;
                }
                if path.extension().is_none() {
                    path.set_extension(action.extension());
                }
                if !path
                    .extension()
                    .and_then(|s| s.to_str())
                    .is_some_and(|s| s.eq_ignore_ascii_case(action.extension()))
                {
                    self.error = Some(format!("Choose a .{} file", action.extension()));
                } else if action != FileAction::Open && path.exists() && !self.files.overwrite {
                    self.files.overwrite = true;
                } else {
                    self.request_file(action, path);
                }
            }
            KeyCode::KeyA if shortcut => self.files.selected = true,
            KeyCode::Backspace | KeyCode::Delete => {
                if self.files.selected {
                    entry.clear();
                } else {
                    entry.pop();
                }
                self.files.selected = false;
                self.files.overwrite = false;
            }
            _ if !shortcut && let Some(s) = text.filter(|s| !s.chars().any(char::is_control)) => {
                if self.files.selected {
                    entry.clear();
                }
                entry.push_str(s);
                self.files.selected = false;
                self.files.overwrite = false;
            }
            _ => {}
        }
        true
    }
}
