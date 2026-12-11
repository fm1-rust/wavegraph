//! WG-338 desktop instrument rack.
#![deny(unsafe_code)]
#![cfg_attr(not(target_os = "macos"), forbid(unsafe_code))]

#[cfg(target_os = "linux")]
mod desktop;
mod graphics;
mod icon;
#[cfg(target_os = "macos")]
mod macos;
mod panel;
mod patterns;
mod project_io;
mod splash;
mod startup;
mod sync;
mod timings;

extern crate alloc;
use alloc::sync::Arc;
use core::{error::Error, time::Duration};
use graphics::RackRenderer;
use panel::{Panel, WIDTH};
use std::{io, sync::mpsc, thread, time::Instant};
use timings::Timings;
use wavegraph::{Editor, Host, OutputMode, PlaybackUpdates, RACK_3389};
use wgpu::CurrentSurfaceTexture;
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalSize, PhysicalPosition, PhysicalSize},
    event::{ElementState, MouseButton, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    keyboard::{KeyCode, ModifiersState, PhysicalKey},
    window::{CursorIcon, Fullscreen, Window, WindowId},
};

type Result<T> = core::result::Result<T, Box<dyn Error>>;

fn main() -> Result<()> {
    let started = Instant::now();
    let mut output = OutputMode::Device;
    let mut measure = false;
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            #[cfg(target_os = "linux")]
            "--install-desktop-entry" => return Ok(desktop::install()?),
            "--headless-audio" => output = OutputMode::Headless,
            "--timings" => measure = true,
            "--version" | "-V" => {
                println!("WG-338 {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            "--pattern-credits" => {
                print!("{}", wavegraph_patterns::NOTICE);
                return Ok(());
            }
            "--font-licenses" => {
                print!(
                    "{}\n{}",
                    include_str!("../Ubuntu-FONT-LICENSE.txt"),
                    wavegraph_ui::lettering::FONT_LICENSE
                );
                return Ok(());
            }
            "--help" | "-h" => {
                println!(
                    "wg338 [--headless-audio] [--timings] [--pattern-credits] [--font-licenses] [--version]\n\nRun the WaveGraph acid rack. --headless-audio uses a clocked silent output.\n--timings reports startup times and p99 frame acquisition, CPU draw, and input-to-submit times.\n--pattern-credits shows the factory pattern credits and license.\n--font-licenses shows the Ubuntu and Orbitron font notices."
                );
                #[cfg(target_os = "linux")]
                println!(
                    "--install-desktop-entry registers this binary and its icon in your application menu."
                );
                return Ok(());
            }
            _ => return Err(format!("unknown option {arg}; see --help").into()),
        }
    }

    #[cfg(target_os = "macos")]
    let events = macos::event_loop()?;
    #[cfg(not(target_os = "macos"))]
    let events = EventLoop::<AppEvent>::with_user_event().build()?;
    let mut app = startup::Startup::new(events.create_proxy(), output, measure, started);
    let run = events.run_app(&mut app);
    app.finish()?;
    run?;
    Ok(())
}

struct FrameReady {
    generation: u64,
    size: PhysicalSize<u32>,
    texture: CurrentSurfaceTexture,
    wait: Duration,
}

enum AppEvent {
    CloseRequested,
    ProjectChecked(io::Result<()>),
    Prepare(u64),
    Ready(u64, Box<core::result::Result<startup::Prepared, String>>),
    Frame(FrameReady),
    AudioChanged,
    FileReady(panel::FileRequest, io::Result<()>),
    FileFinished(panel::FileRequest, io::Result<project_io::FileOutput>),
    AudioClosed,
    Fm1Connected(bool),
    SyncProgress(u8),
    Synced(core::result::Result<sync::Outcome, String>),
}

struct Display {
    window: Arc<Window>,
    surface: Arc<wgpu::Surface<'static>>,
    config: wgpu::SurfaceConfiguration,
    needs_configure: bool,
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: RackRenderer,
    acquire: mpsc::SyncSender<PhysicalSize<u32>>,
    pending: bool,
    cursor_icon: Option<CursorIcon>,
}

impl Display {
    fn new(
        window: Arc<Window>,
        generation: u64,
        proxy: EventLoopProxy<AppEvent>,
        measure: bool,
    ) -> Result<Self> {
        let instance = wgpu::Instance::default();
        let surface = instance.create_surface(Arc::clone(&window))?;
        Self::from_surface(window, generation, proxy, measure, instance, surface)
    }

    fn from_surface(
        window: Arc<Window>,
        generation: u64,
        proxy: EventLoopProxy<AppEvent>,
        measure: bool,
        instance: wgpu::Instance,
        surface: wgpu::Surface<'static>,
    ) -> Result<Self> {
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            compatible_surface: Some(&surface),
            ..Default::default()
        }))?;
        let size = window.inner_size();
        let width = size.width.max(1);
        let height = size.height.max(1);
        let limits = wgpu::Limits::default().using_resolution(adapter.limits());
        let max_dimension = limits.max_texture_dimension_2d.min(u16::MAX.into());
        if width.max(height) > max_dimension {
            return Err("window exceeds the GPU texture size limit".into());
        }
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                required_limits: limits,
                ..Default::default()
            }))?;
        let mut config = surface
            .get_default_config(&adapter, width, height)
            .ok_or("GPU cannot present to this window")?;
        let caps = surface.get_capabilities(&adapter);
        // Vello composites in sRGB component values. Use a linear UNORM attachment
        // so the display pipeline does not apply the sRGB transfer function again.
        config.format = [
            wgpu::TextureFormat::Bgra8Unorm,
            wgpu::TextureFormat::Rgba8Unorm,
        ]
        .into_iter()
        .find(|format| caps.formats.contains(format))
        .ok_or("GPU surface has no 8-bit UNORM color format")?;
        config.present_mode = wgpu::PresentMode::Fifo;
        config.desired_maximum_frame_latency = 1;
        let renderer = RackRenderer::new(
            &device,
            &queue,
            config.format,
            width.try_into()?,
            height.try_into()?,
            window.scale_factor(),
        );
        let (acquire, requests) = mpsc::sync_channel::<PhysicalSize<u32>>(1);
        let surface = Arc::new(surface);
        let worker_surface = Arc::clone(&surface);

        // FIFO may block for a display refresh. Keep taking controls on the event
        // thread while this worker waits. Request the next drawable only after the
        // event thread has presented or discarded the previous one.
        thread::Builder::new()
            .name("wg338-present".into())
            .spawn(move || {
                while let Ok(size) = requests.recv() {
                    let start = measure.then(Instant::now);
                    let texture = worker_surface.get_current_texture();
                    let wait = start.map_or(Duration::ZERO, |t| t.elapsed());
                    if proxy
                        .send_event(AppEvent::Frame(FrameReady {
                            generation,
                            size,
                            texture,
                            wait,
                        }))
                        .is_err()
                    {
                        break;
                    }
                }
            })?;
        Ok(Self {
            window,
            surface,
            config,
            needs_configure: true,
            device,
            queue,
            renderer,
            acquire,
            pending: false,
            cursor_icon: None,
        })
    }

    fn request(&mut self) -> Result<()> {
        let size = self.window.inner_size();
        if !self.pending && size.width > 0 && size.height > 0 {
            if size.width.max(size.height)
                > self
                    .device
                    .limits()
                    .max_texture_dimension_2d
                    .min(u16::MAX.into())
            {
                return Err("window exceeds the GPU texture size limit".into());
            }
            // Configuring a Metal surface changes the CAMetalLayer's drawable
            // size. Make that change on the window run loop, between frames.
            if self.needs_configure
                || (size.width, size.height) != (self.config.width, self.config.height)
            {
                self.config.width = size.width;
                self.config.height = size.height;
                self.surface.configure(&self.device, &self.config);
                self.needs_configure = false;
            }
            self.acquire.try_send(size)?;
            self.pending = true;
        }
        Ok(())
    }
}

struct App {
    output: OutputMode,
    host: Host,
    editor: Editor,
    playback: PlaybackUpdates,
    panel: Panel,
    proxy: EventLoopProxy<AppEvent>,
    display: Option<Display>,
    cursor: Option<PhysicalPosition<f64>>,
    modifiers: ModifiersState,
    pressed: bool,
    audio_wait: Option<tokio::task::JoinHandle<()>>,
    occluded: bool,
    generation: u64,
    presented: bool,
    error: Option<Box<dyn Error>>,
    timings: Option<Timings>,
}

fn rack_window() -> winit::window::WindowAttributes {
    icon::window_attributes()
        .with_title("WG-338")
        .with_inner_size(LogicalSize::new(WIDTH, 806.))
        .with_min_inner_size(LogicalSize::new(WIDTH * 0.6, 368.))
}

impl App {
    fn fail(&mut self, events: &ActiveEventLoop, error: Box<dyn Error>) {
        self.error = Some(error);
        events.exit();
    }

    fn open(&mut self, window: Arc<Window>) -> Result<()> {
        self.generation = self.generation.wrapping_add(1);
        self.display = Some(Display::new(
            window,
            self.generation,
            self.proxy.clone(),
            self.timings.is_some(),
        )?);
        self.redraw(true);
        Ok(())
    }

    fn redraw(&mut self, base_changed: bool) {
        if let Some(display) = &mut self.display {
            if base_changed {
                display.renderer.invalidate();
            }
            display.window.request_redraw();
        }
    }

    fn redraw_layout(&mut self, base_changed: bool) {
        if let Some(display) = &mut self.display {
            display.renderer.invalidate_geometry();
        }
        self.redraw(base_changed);
    }

    fn wait_for_audio(&mut self, paused_step: Option<u64>) {
        // An input redraw can present a newer block while an earlier wait is
        // still parked. Compare the next update to the frame now on screen.
        if let Some(wait) = self.audio_wait.take() {
            wait.abort();
        }
        // Clone the read position used to draw this frame. A block submitted
        // between presentation and parking the task is already visible to it.
        let mut updates = self.playback.clone();
        let arrangement = self.editor.arrangement_playback();
        let bass = self.panel.observed_bass();
        let (kit_node, kit_settings) = self.panel.observed_909();
        let proxy = self.proxy.clone();
        self.audio_wait = Some(self.host.runtime().spawn(async move {
            let event = loop {
                let Some(next) = updates.changed().await else {
                    break AppEvent::AudioClosed;
                };
                if next.step.is_some()
                    || next.paused_step != paused_step
                    || next.arrangement != arrangement
                    || next
                        .tr909_controls(kit_node)
                        .is_some_and(|s| s != kit_settings)
                    || bass.iter().any(|&(node, observed)| {
                        next.bass_performance(node)
                            .is_some_and(|state| state != observed)
                    })
                    || graphics::above_meter_floor(&next)
                {
                    break AppEvent::AudioChanged;
                }
            };
            let _ = proxy.send_event(event);
        }));
    }

    fn cursor_position(&self) -> Option<(f32, f32)> {
        let pos = self.cursor?;
        let display = self.display.as_ref()?;
        let size = display.window.inner_size();
        if !self.presented
            || !display.renderer.matches_drawable(
                size.width,
                size.height,
                display.window.scale_factor(),
            )
        {
            return None;
        }
        let viewport = display.renderer.viewport();
        let point = viewport.point(pos.x, pos.y);
        // A captured control tracks the pointer beyond its own bounds.
        (self.pressed || self.panel.shell_contains(point.0, point.1)).then_some(point)
    }

    fn finish_pointer(&mut self, cancelled: bool) {
        self.pressed = false;
        let edit = if cancelled {
            self.panel.cancel()
        } else {
            self.panel.release()
        };
        if let Some(edit) = edit {
            self.panel.dial_edit(&self.editor, edit);
        }
    }

    fn update_cursor(&mut self) {
        let resize = self
            .cursor_position()
            .is_some_and(|(x, y)| self.panel.resize_cursor(x, y));
        let icon = if resize {
            CursorIcon::RowResize
        } else if self
            .cursor_position()
            .is_some_and(|(x, y)| self.panel.number_cursor(x, y))
        {
            CursorIcon::Text
        } else {
            CursorIcon::Default
        };
        if let Some(display) = &mut self.display
            && display.cursor_icon != Some(icon)
        {
            display.window.set_cursor(icon);
            display.cursor_icon = Some(icon);
        }
    }
}

impl ApplicationHandler<AppEvent> for App {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.display.is_some() {
            return;
        }
        let opened = events
            .create_window(rack_window())
            .map_err(Into::into)
            .and_then(|w| self.open(Arc::new(w)));
        if let Err(error) = opened {
            self.fail(events, error);
        }
    }

    fn suspended(&mut self, _: &ActiveEventLoop) {
        self.display = None;
        self.cursor = None;
        self.finish_pointer(true);
    }

    fn window_event(&mut self, events: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if self.display.as_ref().is_none_or(|d| d.window.id() != id) {
            return;
        }
        match event {
            WindowEvent::CloseRequested => self.user_event(events, AppEvent::CloseRequested),
            WindowEvent::DroppedFile(path) => {
                self.panel.request_file(panel::FileAction::Open, path);
                self.start_file(events);
                self.redraw(true);
            }
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                if let Some(timing) = &mut self.timings {
                    timing.input();
                }
                self.finish_pointer(true);
                self.update_cursor();
                self.redraw(false);
            }
            WindowEvent::Occluded(hidden) => {
                self.occluded = hidden;
                if !hidden {
                    self.redraw(false);
                }
            }
            WindowEvent::Focused(false) => {
                let deselected = self.panel.finish_number(&mut self.editor);
                self.cursor = None;
                self.modifiers = ModifiersState::empty();
                self.finish_pointer(true);
                self.update_cursor();
                self.redraw(deselected);
            }
            WindowEvent::CursorLeft { .. } if !self.pressed => {
                self.cursor = None;
                self.update_cursor();
            }
            WindowEvent::ModifiersChanged(mods) => self.modifiers = mods.state(),
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => {
                if let Some(timing) = &mut self.timings {
                    timing.input();
                }
                let folds = self.panel.folded_effects();
                let base_changed = if state.is_pressed()
                    && let Some((x, y)) = self.cursor_position()
                {
                    self.pressed = true;
                    self.panel
                        .press(x, y, self.modifiers.shift_key(), &mut self.editor)
                } else {
                    self.finish_pointer(false);
                    false
                };
                self.update_cursor();
                if folds != self.panel.folded_effects() {
                    self.redraw_layout(base_changed);
                } else {
                    self.redraw(base_changed);
                }
                self.start_file(events);
                if let Some(job) = self.panel.take_sync_job() {
                    let proxy = self.proxy.clone();
                    self.host.runtime().spawn_blocking(move || {
                        let mut last = None;
                        let result = sync::run(job, |p| {
                            if last != Some(p) {
                                last = Some(p);
                                let _ = proxy.send_event(AppEvent::SyncProgress(p));
                            }
                        })
                        .map_err(|e| e.to_string());
                        let _ = proxy.send_event(AppEvent::Synced(result));
                    });
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = Some(position);
                if self.pressed
                    && let Some((x, y)) = self.cursor_position()
                {
                    if let Some(timing) = &mut self.timings {
                        timing.input();
                    }
                    let base_changed =
                        self.panel
                            .drag(x, y, self.modifiers.shift_key(), &mut self.editor);
                    if base_changed && self.panel.dragging_divider() {
                        self.redraw_layout(false);
                    } else {
                        self.redraw(base_changed);
                    }
                }
                self.update_cursor();
            }
            WindowEvent::KeyboardInput {
                event,
                is_synthetic: false,
                ..
            } if event.state == ElementState::Pressed => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    if self
                        .panel
                        .file_input(code, event.text.as_deref(), self.modifiers)
                    {
                        self.start_file(events);
                        self.redraw(true);
                        return;
                    }
                    let editing = self.panel.editing_number();
                    if event.repeat && !editing {
                        return;
                    }
                    if let Some(display) = &self.display {
                        let window = &display.window;
                        if code == KeyCode::F11 {
                            let fullscreen = window
                                .fullscreen()
                                .is_none()
                                .then_some(Fullscreen::Borderless(None));
                            window.set_fullscreen(fullscreen);
                            return;
                        }
                        if code == KeyCode::Escape && !editing && window.fullscreen().is_some() {
                            window.set_fullscreen(None);
                            return;
                        }
                    }
                    if let Some(timing) = &mut self.timings {
                        timing.input();
                    }
                    let dirty = self.panel.key(code, self.modifiers, &mut self.editor);
                    self.redraw(dirty);
                }
            }
            WindowEvent::RedrawRequested if !self.occluded => {
                if let Some(display) = &mut self.display
                    && let Err(error) = display.request()
                {
                    self.fail(events, error);
                }
            }
            _ => {}
        }
    }

    fn user_event(&mut self, events: &ActiveEventLoop, event: AppEvent) {
        let frame = match event {
            AppEvent::CloseRequested => {
                self.panel.request_leave(panel::Leave::Close);
                self.start_file(events);
                self.redraw(true);
                return;
            }
            AppEvent::ProjectChecked(result) => {
                self.checked_project(events, result);
                return;
            }
            AppEvent::FileReady(request, result) => {
                match result {
                    Ok(()) => self.start_file_io(request),
                    Err(e) => self.panel.file_done(request.action, &request.path, Err(e)),
                }
                self.redraw(true);
                return;
            }
            AppEvent::FileFinished(request, result) => {
                self.finish_file(request, result);
                self.start_file(events);
                return;
            }
            AppEvent::Fm1Connected(connected) => {
                self.panel.set_fm1_connected(connected);
                self.redraw(true);
                return;
            }
            AppEvent::SyncProgress(p) => {
                self.panel.sync_progress(p);
                self.redraw(true);
                return;
            }
            AppEvent::Synced(result) => {
                self.panel.sync_finished(result, &mut self.editor);
                self.start_file(events);
                self.update_cursor();
                self.redraw(true);
                return;
            }
            AppEvent::Prepare(_) | AppEvent::Ready(..) => return,
            AppEvent::Frame(frame) => frame,
            AppEvent::AudioChanged => {
                self.redraw(false);
                return;
            }
            AppEvent::AudioClosed => {
                if self.host.is_finished() {
                    self.fail(events, io::Error::other("audio host stopped").into());
                }
                return;
            }
        };
        if frame.generation != self.generation {
            return;
        }
        let Some(display) = &mut self.display else {
            return;
        };
        display.pending = false;
        display.needs_configure = matches!(
            frame.texture,
            CurrentSurfaceTexture::Outdated | CurrentSurfaceTexture::Suboptimal(_)
        );
        let window_size = display.window.inner_size();
        if self.occluded || window_size.width == 0 || window_size.height == 0 {
            return;
        }
        if self.host.is_finished() {
            self.fail(events, io::Error::other("audio host stopped").into());
            return;
        }
        match frame.texture {
            CurrentSurfaceTexture::Success(texture)
            | CurrentSurfaceTexture::Suboptimal(texture) => {
                let start = self.timings.as_ref().map(|_| Instant::now());
                // Present a usable drawable even if the drag has advanced.
                // Discarding every in-flight size can starve presentation
                // until the user lets go. Pick up the latest size next frame.
                let (Ok(width), Ok(height)) = (
                    u16::try_from(texture.texture.width()),
                    u16::try_from(texture.texture.height()),
                ) else {
                    self.fail(
                        events,
                        "drawable exceeds the rack renderer's size limit".into(),
                    );
                    return;
                };
                let resized = display.renderer.resize(
                    width,
                    height,
                    display.window.scale_factor(),
                    self.panel.folded_effects(),
                );
                let update_cursor = resized || !self.presented || display.cursor_icon.is_none();
                let viewport = display.renderer.viewport();
                self.panel
                    .set_window(viewport.view, viewport.width, viewport.height);
                let view = texture.texture.create_view(&Default::default());
                let playback = self.playback.current();
                let paused_step = playback.paused_step;
                if self.panel.sync_playback(&mut self.editor, &playback) {
                    display.renderer.invalidate();
                }
                if let Err(error) = display.renderer.draw(
                    &display.device,
                    &display.queue,
                    &view,
                    &self.panel,
                    &self.editor,
                    playback,
                ) {
                    self.fail(events, error);
                    return;
                }
                let submitted = start.map(|_| Instant::now());
                display.window.pre_present_notify();
                display.queue.present(texture);
                self.presented = true;
                if let (Some(timing), Some(start), Some(submitted)) =
                    (&mut self.timings, start, submitted)
                {
                    timing.frame(start, submitted, frame.wait);
                }
                if frame.size != window_size
                    || display.needs_configure
                    || display.renderer.needs_redraw()
                {
                    display.window.request_redraw();
                } else {
                    self.wait_for_audio(paused_step);
                }
                if update_cursor {
                    self.update_cursor();
                }
            }
            CurrentSurfaceTexture::Lost => {
                let window = Arc::clone(&display.window);
                if let Err(error) = self.open(window) {
                    self.fail(events, error);
                }
            }
            CurrentSurfaceTexture::Outdated | CurrentSurfaceTexture::Timeout => {
                display.window.request_redraw()
            }
            CurrentSurfaceTexture::Occluded => {}
            CurrentSurfaceTexture::Validation => {
                self.fail(events, "GPU surface validation failed".into())
            }
        }
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        if let Some(display) = &mut self.display
            && let Some(deadline) = display.renderer.refine_at
        {
            if Instant::now() < deadline {
                events.set_control_flow(ControlFlow::WaitUntil(deadline));
                return;
            }
            display.renderer.refine_at = None;
            display.window.request_redraw();
        }
        events.set_control_flow(ControlFlow::Wait);
    }
}
