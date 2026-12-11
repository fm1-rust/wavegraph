//! File I/O and offline DSP stay off the window and device-output threads.
use super::{
    App, AppEvent, Host,
    panel::{
        FileAction, FileRequest,
        project::{Opened, Project, export, write_file},
    },
};
use std::{
    io::{self, Write},
    thread,
};

impl App {
    pub(super) fn start_file(&mut self) {
        let Some(request) = self.panel.take_file() else {
            return;
        };
        if request.action == FileAction::Open {
            self.start_file_io(request);
            return;
        }
        match self.editor.submitted_edits() {
            Ok(wait) => {
                let proxy = self.proxy.clone();
                self.host.runtime().spawn(async move {
                    let result = wait.await;
                    let _ = proxy.send_event(AppEvent::FileReady(request, result));
                });
            }
            Err(e) => self.panel.file_done(request.action, &request.path, Err(e)),
        }
    }

    pub(super) fn start_file_io(&mut self, request: FileRequest) {
        let project = match request.action {
            FileAction::Open => None,
            _ => match self.panel.project(&self.editor) {
                Ok(project) => Some(project),
                Err(e) => {
                    self.panel.file_done(request.action, &request.path, Err(e));
                    return;
                }
            },
        };
        let proxy = self.proxy.clone();
        let mode = self.output;
        thread::spawn(move || {
            let result = match request.action {
                FileAction::Open => Project::read(&request.path)
                    .and_then(|p| p.open(mode))
                    .map(|v| Some(Box::new(v))),
                FileAction::Save => write_file(&request.path, |file| {
                    file.write_all(&project.as_ref().expect("snapshot").0)
                })
                .map(|()| None),
                FileAction::Export => write_file(&request.path, |file| {
                    export(project.as_ref().expect("snapshot"), file)
                })
                .map(|()| None),
            };
            let _ = proxy.send_event(AppEvent::FileFinished(request, result));
        });
    }

    pub(super) fn finish_file(
        &mut self,
        request: FileRequest,
        result: io::Result<Option<Box<Opened>>>,
    ) {
        let result = result.and_then(|opened| {
            if let Some(opened) = opened {
                let Opened {
                    session,
                    editor,
                    mut panel,
                } = *opened;
                let host = Host::from_session(session)?;
                if let Some(wait) = self.audio_wait.take() {
                    wait.abort();
                }
                self.finish_pointer(true);
                panel.adopt_window(&self.panel);
                self.host = host;
                self.playback = editor.subscribe_playback();
                self.editor = editor;
                self.panel = panel;
                let events = self.proxy.clone();
                self.host
                    .runtime()
                    .spawn(crate::sync::watch_connection(move |connected| {
                        events.send_event(AppEvent::Fm1Connected(connected)).is_ok()
                    }));
            }
            Ok(())
        });
        self.panel.file_done(request.action, &request.path, result);
        self.redraw_layout(true);
    }
}
