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

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Leave {
    Close,
    Open(PathBuf),
}

#[derive(Default)]
enum Guard {
    #[default]
    Idle,
    Requested(Leave),
    Checking(Leave),
    Confirm(Leave),
    Saving(Leave),
    Approved(Leave),
    Opening,
}

pub(crate) enum FileWork {
    Check,
    Close,
    Run(FileRequest),
}

#[derive(Default)]
pub(super) struct Files {
    // Following a recorded song changes the visible slots and lane enables. Only
    // an explicit launch changes the scene compared against the saved project.
    pub(super) manual_scene: Option<wavegraph_patterns::bank::Scene>,
    /// The normalized bytes of the factory rack, last opened project, or last successful save.
    saved: Option<super::project::Project>,
    guard: Guard,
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
    pub(crate) fn remember_factory_project(
        &mut self,
        editor: &super::Editor,
    ) -> std::io::Result<()> {
        self.files.manual_scene = Some(self.current_scene(editor));
        self.remember_project(self.project_for_comparison(editor)?);
        Ok(())
    }

    pub(crate) fn remember_project(&mut self, project: super::project::Project) {
        self.files.saved = Some(project);
    }

    pub(crate) fn request_leave(&mut self, leave: Leave) {
        if matches!(self.files.guard, Guard::Idle) {
            self.files.entry = None;
            self.files.guard = Guard::Requested(leave);
        }
    }

    pub(crate) fn guarding_project(&self) -> bool {
        !matches!(self.files.guard, Guard::Idle)
    }

    pub(crate) fn checked_project(&mut self, project: Option<&super::project::Project>) {
        let Guard::Checking(leave) = core::mem::take(&mut self.files.guard) else {
            unreachable!("only a pending edit checkpoint completes a check")
        };
        self.files.guard = if project.is_some() && self.files.saved.as_ref() == project {
            Guard::Approved(leave)
        } else {
            Guard::Confirm(leave)
        };
    }

    pub(crate) fn confirm_project(&self) -> bool {
        matches!(self.files.guard, Guard::Confirm(_))
    }

    fn decision_key(&self, index: usize) -> Bounds {
        Bounds::new(
            [370., 459., 548.][index],
            self.layout.step_inspector().centered_y(25.),
            84.,
            25.,
        )
    }

    pub(super) fn draw_confirmation(&self, c: &mut impl Canvas) {
        c.text(
            23.,
            self.layout.step_inspector().centered_y(16.),
            15.,
            "Save changes to this project?",
            0xffffff,
        );
        for (i, label) in ["SAVE", "DISCARD", "CANCEL"].into_iter().enumerate() {
            super::draw::button(c, self.decision_key(i), label, false, 0x8fcabb);
        }
    }

    fn decide(&mut self, index: usize) {
        let Guard::Confirm(leave) = core::mem::take(&mut self.files.guard) else {
            return;
        };
        match index {
            0 => {
                self.files.guard = Guard::Saving(leave);
                self.file_action(FileAction::Save, false);
            }
            1 => self.files.guard = Guard::Approved(leave),
            _ => (),
        }
    }

    pub(super) fn guard_press(&mut self, x: f32, y: f32) {
        if self.confirm_project()
            && let Some(i) = (0..3).find(|&i| self.decision_key(i).contains(x, y))
        {
            self.decide(i);
        }
    }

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
        if action == FileAction::Open {
            self.request_leave(Leave::Open(path));
            return;
        }
        if self.files.busy || self.sync.direction.is_some() {
            return;
        }
        self.files.entry = None;
        self.files.busy = true;
        self.files.status = format!("{}…", action.title());
        self.files.request = Some(FileRequest { action, path });
    }
    pub(crate) fn next_file_work(&mut self) -> Option<FileWork> {
        if let Some(request) = self.files.request.take() {
            return Some(FileWork::Run(request));
        }
        if self.files.busy || self.sync.direction.is_some() {
            return None;
        }
        match core::mem::take(&mut self.files.guard) {
            Guard::Requested(leave) => {
                self.files.guard = Guard::Checking(leave);
                Some(FileWork::Check)
            }
            Guard::Approved(Leave::Close) => Some(FileWork::Close),
            Guard::Approved(Leave::Open(path)) => {
                self.files.guard = Guard::Opening;
                self.files.busy = true;
                Some(FileWork::Run(FileRequest {
                    action: FileAction::Open,
                    path,
                }))
            }
            state => {
                self.files.guard = state;
                None
            }
        }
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
                if matches!(self.files.guard, Guard::Saving(_))
                    && let Guard::Saving(leave) = core::mem::take(&mut self.files.guard)
                {
                    self.files.guard = Guard::Requested(leave);
                }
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
            Err(e) => {
                self.files.guard = Guard::Idle;
                self.error = Some(e.to_string());
            }
        }
    }
    pub(crate) fn file_input(
        &mut self,
        code: KeyCode,
        text: Option<&str>,
        mods: ModifiersState,
    ) -> bool {
        let shortcut = mods.control_key() || mods.super_key();
        if self.confirm_project() {
            match code {
                KeyCode::KeyS => self.decide(0),
                KeyCode::KeyD => self.decide(1),
                KeyCode::Escape => self.decide(2),
                _ => (),
            }
            return true;
        }
        if self.guarding_project() && self.files.entry.is_none() {
            return true;
        }
        if shortcut && matches!(code, KeyCode::KeyQ | KeyCode::KeyW) {
            self.request_leave(Leave::Close);
            return true;
        }
        if shortcut
            && !self.guarding_project()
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
            KeyCode::Escape => {
                self.files.entry = None;
                self.files.guard = Guard::Idle;
            }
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;
    use wavegraph::{Editor, MidiCommand, OutputMode, RACK_3389, Session};

    fn factory() -> io::Result<(Session, Editor, Panel)> {
        let (session, editor) = Session::with_track_banks(
            wavegraph::compile(RACK_3389)?,
            122,
            OutputMode::Headless,
            crate::patterns::banks(),
        )?;
        let mut panel = Panel::new(&editor).map_err(io::Error::other)?;
        panel.remember_factory_project(&editor)?;
        Ok((session, editor, panel))
    }

    fn check(panel: &mut Panel, editor: &Editor) {
        assert!(matches!(panel.next_file_work(), Some(FileWork::Check)));
        let current = panel.project_for_comparison(editor).ok();
        panel.checked_project(current.as_ref());
    }

    #[test]
    fn compare_the_project_at_close_and_preserve_later_edits_after_an_ordinary_save()
    -> io::Result<()> {
        let (mut session, mut editor, mut panel) = factory()?;
        editor.control().send(MidiCommand::Play)?;
        session.render_block()?;
        let state = editor.playback();
        panel.sync_playback(&mut editor, &state);
        panel.request_leave(Leave::Close);
        check(&mut panel, &editor);
        assert!(matches!(panel.next_file_work(), Some(FileWork::Close)));

        editor.set_tempo(124)?;
        let path = Path::new("acid.wg338");
        panel.request_file(FileAction::Save, path.into());
        assert!(matches!(panel.next_file_work(), Some(FileWork::Run(_))));
        let (written, _) = panel.file_snapshot(&editor, FileAction::Save)?;
        editor.set_tempo(128)?;
        panel.request_leave(Leave::Close);
        assert!(panel.next_file_work().is_none());
        panel.remember_project(written);
        panel.file_done(FileAction::Save, path, Ok(()));
        check(&mut panel, &editor);
        assert!(panel.confirm_project());
        panel.file_input(KeyCode::Escape, None, ModifiersState::empty());
        assert!(!panel.guarding_project());
        assert_eq!(editor.tempo(), 128);

        editor.set_tempo(124)?;
        panel.request_leave(Leave::Close);
        check(&mut panel, &editor);
        assert!(matches!(panel.next_file_work(), Some(FileWork::Close)));
        Ok(())
    }

    #[test]
    fn opening_waits_for_the_save_path_and_a_successful_write() -> io::Result<()> {
        let (_session, mut editor, mut panel) = factory()?;
        let dest = Path::new("other.wg338");
        editor.set_tempo(135)?;
        let mods = ModifiersState::empty();
        panel.request_file(FileAction::Open, dest.into());
        check(&mut panel, &editor);
        panel.file_input(KeyCode::KeyS, None, mods);
        assert!(panel.files.entry.is_some());
        panel.file_input(KeyCode::Escape, None, mods);
        assert!(!panel.guarding_project());
        assert!(panel.next_file_work().is_none());

        let saved = Path::new("current.wg338");
        panel.files.path = Some(saved.to_owned());
        for fail in [true, false] {
            panel.request_file(FileAction::Open, dest.into());
            check(&mut panel, &editor);
            let button = panel.decision_key(0);
            panel.press(button.x + 1., button.y + 1., false, &mut editor);
            assert!(
                matches!(panel.next_file_work(), Some(FileWork::Run(r)) if r.action == FileAction::Save && r.path == saved)
            );
            if fail {
                panel.file_done(
                    FileAction::Save,
                    saved,
                    Err(io::Error::other("write failed")),
                );
                assert!(!panel.guarding_project());
                assert!(panel.next_file_work().is_none());
            } else {
                panel.remember_project(panel.project_for_comparison(&editor)?);
                panel.file_done(FileAction::Save, saved, Ok(()));
                check(&mut panel, &editor);
                assert!(
                    matches!(panel.next_file_work(), Some(FileWork::Run(r)) if r.action == FileAction::Open && r.path == dest)
                );
            }
        }
        Ok(())
    }

    #[test]
    fn song_playback_can_advance_the_visible_scene_without_editing_the_project() -> io::Result<()> {
        let (mut session, mut editor, mut panel) = factory()?;
        panel.sync.bank.song.take.bars = 2;
        let scene = wavegraph_patterns::bank::Scene::new([1; 4], [true, false, true, true])
            .expect("valid scene");
        panel.sync.bank.song.scenes[1] = scene;
        panel.sync.bank.song.take.set_launch(1, Some(1));
        panel.select_source(super::super::song::Source::Song, &mut editor)?;
        session.render_block()?;
        let original = panel.project_for_comparison(&editor)?;
        editor.control().send(MidiCommand::Play)?;
        for _ in 0..1000 {
            session.render_block()?;
            let state = editor.playback();
            panel.sync_playback(&mut editor, &state);
            if panel.current_scene(&editor) == scene {
                break;
            }
        }
        assert_eq!(panel.current_scene(&editor), scene);
        let (sounding, compared) = panel.file_snapshot(&editor, FileAction::Save)?;
        assert!(sounding != original);
        assert!(compared.as_ref() == Some(&original));
        assert!(panel.project_for_comparison(&editor)? == original);
        panel.select_bank_slot(&mut editor, 0, 2);
        assert!(panel.project_for_comparison(&editor)? != original);
        Ok(())
    }

    #[test]
    fn failed_checkpoint_requires_explicit_discard_and_recording_can_be_saved() -> io::Result<()> {
        let (mut session, mut editor, mut panel) = factory()?;
        panel.record_song(&mut editor)?;
        session.render_block()?;
        panel.request_leave(Leave::Close);
        check(&mut panel, &editor);
        assert!(panel.confirm_project());
        panel.file_input(KeyCode::Escape, None, ModifiersState::empty());
        assert!(!editor.can_save_arrangement());
        editor.control().send(MidiCommand::Stop)?;
        session.render_block()?;
        assert!(editor.can_save_arrangement());
        let (saved, _) = panel.file_snapshot(&editor, FileAction::Save)?;
        let opened = saved.open(OutputMode::Headless)?;
        assert!(opened.editor.arrangement().expect("saved take").take.bars > 0);

        panel.request_leave(Leave::Close);
        assert!(matches!(panel.next_file_work(), Some(FileWork::Check)));
        panel.checked_project(None);
        assert!(panel.confirm_project());
        panel.file_input(KeyCode::KeyD, None, ModifiersState::empty());
        assert!(matches!(panel.next_file_work(), Some(FileWork::Close)));
        Ok(())
    }
}
