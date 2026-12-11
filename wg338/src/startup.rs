//! Paint first, then bring up the audio host and GPU in parallel.
use super::{
    App, AppEvent, Display, Editor, Host, OutputMode, Panel, RACK_3389, Result, Timings, patterns,
    rack_window, splash::Splash,
};
use alloc::sync::Arc;
use std::{io, thread, time::Instant};
use wavegraph_ui::splash::MIN_VISIBLE;
use winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoopProxy},
    keyboard::ModifiersState,
    window::WindowId,
};

fn reveal_deadline(first_paint: Option<Instant>, now: Instant) -> Option<Instant> {
    first_paint?
        .checked_add(MIN_VISIBLE)
        .filter(|&deadline| now < deadline)
}

pub(super) struct Prepared {
    host: Host,
    editor: Editor,
    panel: Panel,
    display: Display,
}

pub(super) struct Startup {
    proxy: EventLoopProxy<AppEvent>,
    output: OutputMode,
    measure: bool,
    started: Instant,
    generation: u64,
    loading: bool,
    splash: Option<Splash>,
    app: Option<App>,
    error: Option<String>,
}

impl Startup {
    pub fn new(
        proxy: EventLoopProxy<AppEvent>,
        output: OutputMode,
        measure: bool,
        started: Instant,
    ) -> Self {
        Self {
            proxy,
            output,
            measure,
            started,
            generation: 0,
            loading: false,
            splash: None,
            app: None,
            error: None,
        }
    }

    fn prepare(&self, events: &ActiveEventLoop) -> Result<()> {
        let window =
            Arc::new(events.create_window(rack_window().with_visible(self.splash.is_none()))?);
        // Winit promotes unbundled macOS executables to regular Dock apps during
        // applicationDidFinishLaunching. Prepare runs on the event loop after that.
        #[cfg(target_os = "macos")]
        super::icon::set_dock_icon()?;
        // Native surface creation stays on the window thread (in particular on macOS).
        let instance = wgpu::Instance::default();
        let surface = instance.create_surface(Arc::clone(&window))?;
        let proxy = self.proxy.clone();
        let (generation, measure, output) = (self.generation, self.measure, self.output);
        thread::Builder::new()
            .name("wg338-startup".into())
            .spawn(move || {
                let result = thread::scope(|scope| -> Result<Prepared> {
                    let audio = scope.spawn(move || {
                        Host::start_with_track_banks(RACK_3389, 122, output, patterns::banks())
                    });
                    let display = Display::from_surface(
                        window,
                        generation,
                        proxy.clone(),
                        measure,
                        instance,
                        surface,
                    )?;
                    let (host, editor) = audio
                        .join()
                        .map_err(|_| io::Error::other("audio startup panicked"))??;
                    let mut panel = Panel::new(&editor)?;
                    panel.remember_factory_project(&editor)?;
                    Ok(Prepared {
                        host,
                        editor,
                        panel,
                        display,
                    })
                })
                .map_err(|error| error.to_string());
                let _ = proxy.send_event(AppEvent::Ready(generation, Box::new(result)));
            })?;
        Ok(())
    }

    fn fail(&mut self, events: &ActiveEventLoop, error: String) {
        self.error = Some(error);
        events.exit();
    }

    fn timing(&self, label: &str) {
        if self.measure {
            eprintln!(
                "wg338 startup {label}: {:.1} ms from entry",
                self.started.elapsed().as_secs_f64() * 1000.
            );
        }
    }

    pub fn finish(self) -> Result<()> {
        if let Some(error) = self.error {
            return Err(error.into());
        }
        if let Some(app) = self.app {
            let shutdown = app.host.shutdown();
            if let Some(error) = app.error {
                return Err(error);
            }
            shutdown?;
        }
        Ok(())
    }
}

impl Prepared {
    fn into_app(
        self,
        proxy: EventLoopProxy<AppEvent>,
        generation: u64,
        measure: bool,
        output: OutputMode,
    ) -> App {
        let Self {
            host,
            editor,
            panel,
            display,
        } = self;
        let events = proxy.clone();
        host.runtime()
            .spawn(super::sync::watch_connection(move |connected| {
                events.send_event(AppEvent::Fm1Connected(connected)).is_ok()
            }));
        App {
            output,
            host,
            playback: editor.subscribe_playback(),
            editor,
            panel,
            proxy,
            display: Some(display),
            cursor: None,
            modifiers: ModifiersState::empty(),
            pressed: false,
            audio_wait: None,
            occluded: false,
            generation,
            presented: false,
            error: None,
            timings: measure.then(Timings::default),
        }
    }
}

impl ApplicationHandler<AppEvent> for Startup {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if let Some(app) = &mut self.app {
            app.resumed(events);
        } else if !self.loading {
            self.loading = true;
            self.generation = self.generation.wrapping_add(1);
            match Splash::show(events) {
                Ok(splash) => {
                    self.splash = Some(splash);
                    self.timing("splash submitted");
                }
                Err(error) => eprintln!("wg338 splash: {error}"),
            }
            let _ = self.proxy.send_event(AppEvent::Prepare(self.generation));
        }
    }

    fn suspended(&mut self, events: &ActiveEventLoop) {
        events.set_control_flow(ControlFlow::Wait);
        self.splash = None;
        self.loading = false;
        self.generation = self.generation.wrapping_add(1);
        if let Some(app) = &mut self.app {
            app.suspended(events);
        }
    }

    fn window_event(&mut self, events: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if let Some(splash) = &mut self.splash
            && splash.window.id() == id
        {
            match event {
                WindowEvent::CloseRequested => events.exit(),
                WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                    splash.window.request_redraw();
                }
                WindowEvent::RedrawRequested => {
                    if let Err(error) = splash.paint() {
                        eprintln!("wg338 splash: {error}");
                        self.splash = None;
                    }
                }
                _ => {}
            }
        } else if !self.loading
            && let Some(app) = &mut self.app
        {
            app.window_event(events, id, event);
        } else if matches!(event, WindowEvent::CloseRequested) {
            events.exit();
        }
    }

    fn user_event(&mut self, events: &ActiveEventLoop, event: AppEvent) {
        match event {
            #[cfg(target_os = "macos")]
            AppEvent::CloseRequested if self.app.is_none() => events.exit(),
            AppEvent::Prepare(generation) if self.loading && generation == self.generation => {
                if let Err(error) = self.prepare(events) {
                    self.fail(events, error.to_string());
                }
            }
            AppEvent::Ready(generation, result)
                if self.loading && generation == self.generation =>
            {
                match *result {
                    Ok(ready) => {
                        self.timing("rack prepared");
                        self.app = Some(ready.into_app(
                            self.proxy.clone(),
                            generation,
                            self.measure,
                            self.output,
                        ))
                    }
                    Err(error) => self.fail(events, error),
                }
            }
            AppEvent::Prepare(_) | AppEvent::Ready(..) => {}
            event => {
                if let Some(app) = &mut self.app {
                    let first = !app.presented;
                    app.user_event(events, event);
                    if first && app.presented {
                        self.splash = None;
                        self.timing("first rack frame submitted");
                    }
                }
            }
        }
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        if !self.loading {
            if let Some(app) = &mut self.app {
                app.about_to_wait(events);
            }
            return;
        }
        let Some(display) = self.app.as_ref().and_then(|app| app.display.as_ref()) else {
            return;
        };
        let painted = self.splash.as_ref().and_then(|splash| splash.first_paint);
        if let Some(deadline) = reveal_deadline(painted, Instant::now()) {
            events.set_control_flow(ControlFlow::WaitUntil(deadline));
            return;
        }
        // Wayland maps the window on its first buffer commit. Enable rack
        // redraws and native window visibility together.
        self.loading = false;
        events.set_control_flow(ControlFlow::Wait);
        display.window.set_visible(true);
        display.window.request_redraw();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fast_startup_waits_only_until_the_original_deadline() {
        let paint = Instant::now();
        let ready = paint + MIN_VISIBLE / 2;
        let deadline = paint + MIN_VISIBLE;
        assert_eq!(reveal_deadline(Some(paint), ready), Some(deadline));
        assert_eq!(reveal_deadline(Some(paint), deadline), None);
    }

    #[test]
    fn slow_startup_or_missing_splash_can_reveal_immediately() {
        let paint = Instant::now();
        let ready = paint + MIN_VISIBLE + core::time::Duration::from_millis(1);
        assert_eq!(reveal_deadline(Some(paint), ready), None);
        assert_eq!(reveal_deadline(None, paint), None);
    }
}
