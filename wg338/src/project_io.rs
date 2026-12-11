//! File I/O and offline DSP stay off the window and device-output threads.
use super::{
    App, AppEvent, Host,
    panel::{
        FileAction, FileRequest, FileWork,
        project::{Opened, Project, export, write_file},
    },
};
use std::{
    io::{self, Write},
    thread,
};
use winit::event_loop::ActiveEventLoop;

pub(super) enum FileOutput {
    Opened(Box<Opened>),
    Saved(Project),
    Exported,
}

// A stopped/offline output might never acknowledge a checkpoint. Keep the
// project open and let the user retry, cancel, or explicitly discard it.
async fn submitted(wait: impl Future<Output = io::Result<()>>) -> io::Result<()> {
    tokio::time::timeout(core::time::Duration::from_secs(3), wait)
        .await
        .map_err(|_| {
            io::Error::new(
                io::ErrorKind::TimedOut,
                "Audio output did not acknowledge the edits",
            )
        })?
}

impl App {
    pub(super) fn start_file(&mut self, events: &ActiveEventLoop) {
        let Some(work) = self.panel.next_file_work() else {
            return;
        };
        let request = match work {
            FileWork::Close => return events.exit(),
            FileWork::Check => {
                self.finish_pointer(false);
                self.panel.finish_number(&mut self.editor);
                match self.editor.submitted_edits() {
                    Ok(wait) => {
                        let proxy = self.proxy.clone();
                        self.host.runtime().spawn(async move {
                            let _ =
                                proxy.send_event(AppEvent::ProjectChecked(submitted(wait).await));
                        });
                    }
                    Err(e) => self.checked_project(events, Err(e)),
                }
                return;
            }
            FileWork::Run(request) => request,
        };
        if request.action == FileAction::Open {
            self.start_file_io(request);
            return;
        }
        if request.action == FileAction::Save
            && self.panel.guarding_project()
            && !self.editor.can_save_arrangement()
            // Stop completes the active take on the audio clock. Toggling REC
            // could arm a new take if the current one just reached its final bar.
            && let Err(e) = self.editor.control().send(wavegraph::MidiCommand::Stop)
        {
            self.panel.file_done(request.action, &request.path, Err(e));
            return;
        }
        match self.editor.submitted_edits() {
            Ok(wait) => {
                let proxy = self.proxy.clone();
                self.host.runtime().spawn(async move {
                    let result = submitted(wait).await;
                    let _ = proxy.send_event(AppEvent::FileReady(request, result));
                });
            }
            Err(e) => self.panel.file_done(request.action, &request.path, Err(e)),
        }
    }

    pub(super) fn checked_project(&mut self, events: &ActiveEventLoop, result: io::Result<()>) {
        let current = result.and_then(|()| self.panel.project_for_comparison(&self.editor));
        self.panel.checked_project(current.as_ref().ok());
        if self.panel.confirm_project()
            && let Some(display) = &self.display
        {
            display.window.set_visible(true);
            display.window.set_minimized(false);
            display.window.focus_window();
        }
        self.start_file(events);
        self.redraw(true);
    }

    pub(super) fn start_file_io(&mut self, request: FileRequest) {
        let snapshot = match request.action {
            FileAction::Open => None,
            _ => match self.panel.file_snapshot(&self.editor, request.action) {
                Ok(snapshot) => Some(snapshot),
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
                    .and_then(|mut v| {
                        let baseline = v.panel.project_for_comparison(&v.editor)?;
                        v.panel.remember_project(baseline);
                        Ok(FileOutput::Opened(Box::new(v)))
                    }),
                FileAction::Save => {
                    let (project, baseline) = snapshot.expect("save snapshot");
                    write_file(&request.path, |file| file.write_all(&project.0))
                        .map(|()| FileOutput::Saved(baseline.unwrap_or(project)))
                }
                FileAction::Export => write_file(&request.path, |file| {
                    export(&snapshot.as_ref().expect("export snapshot").0, file)
                })
                .map(|()| FileOutput::Exported),
            };
            let _ = proxy.send_event(AppEvent::FileFinished(request, result));
        });
    }

    pub(super) fn finish_file(&mut self, request: FileRequest, result: io::Result<FileOutput>) {
        let result = result.and_then(|output| {
            match output {
                FileOutput::Saved(project) => self.panel.remember_project(project),
                FileOutput::Exported => (),
                FileOutput::Opened(opened) => {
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
            }
            Ok(())
        });
        self.panel.file_done(request.action, &request.path, result);
        self.redraw_layout(true);
    }
}
