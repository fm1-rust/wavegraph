use alloc::{rc::Rc, sync::Arc};
use core::{cell::RefCell, time::Duration};
use std::{path::PathBuf, time::Instant};

use gpui::{
    Bounds, Context, ExternalPaths, IntoElement, MouseButton, Path, Pixels, Render, WeakEntity,
    Window, canvas, div, fill, point, prelude::*, px, relative, rgb, size,
};

use super::{BUTTON, INK, LINE, MUTED, PANEL, TrackDragPreview, button, envelope::Envelope, stack};
use crate::{
    analysis::{Analysis, AnalysisPool},
    audio::Audio,
    loader::Load,
    media::{self, Track},
};

pub(super) const COLORS: [u32; 2] = [0x6edecb, 0xffaa66];

#[derive(Default)]
struct Trace {
    analysis: Option<Arc<Analysis>>,
    bounds: Option<Bounds<Pixels>>,
    geometry: Option<(Bounds<Pixels>, f32, usize, usize)>,
    path: Option<Path>,
}

#[allow(
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    reason = "The overview has bounded peaks sampled at the canvas's physical pixel density."
)]
impl Trace {
    fn paint(
        &mut self,
        bounds: Bounds<Pixels>,
        color: u32,
        frame: usize,
        frames: usize,
        window: &mut Window,
    ) {
        self.bounds = Some(bounds);
        let scale = window.scale_factor();
        if let Some(analysis) = &self.analysis
            && frames > 0
        {
            let waveform = &analysis.waveform;
            let key = (bounds, scale, frames, waveform.frames());
            if self.geometry != Some(key) {
                let columns = (f32::from(bounds.size.width) * scale).ceil() as usize;
                if let Some(peaks) = waveform.read(0..frames, columns.max(1)) {
                    self.path = Envelope::from_peaks(&peaks, frames, bounds, 0.43, 0.6, |at| {
                        bounds.left() + bounds.size.width * (at as f32 / frames as f32)
                    });
                    self.geometry = Some(key);
                } else {
                    window.request_animation_frame();
                }
            }
        }
        window.paint_quad(fill(
            Bounds::new(
                point(bounds.left(), bounds.center().y),
                size(bounds.size.width, px(1.)),
            ),
            rgb(LINE),
        ));
        if let Some(path) = &self.path {
            window.paint_path(path.clone(), rgb(color));
        }
        if frames > 0 {
            let progress = frame.min(frames) as f32 / frames as f32;
            let head = bounds.left() + (bounds.size.width - px(2.)).max(px(0.)) * progress;
            window.paint_quad(fill(
                Bounds::new(point(head, bounds.top()), size(px(2.), bounds.size.height)),
                rgb(0xffffff),
            ));
        }
    }
}

struct DeckDrag {
    source: WeakEntity<Deck>,
    load: Arc<Load>,
}

pub(super) struct Deck {
    index: usize,
    audio: Option<Rc<Audio>>,
    pool: Option<AnalysisPool>,
    active: Option<Arc<Load>>,
    pending: Option<Arc<Load>>,
    trace: Rc<RefCell<Trace>>,
    detail: Rc<RefCell<stack::Detail>>,
    position: (usize, bool),
    frames: usize,
    status: String,
    settle_until: Instant,
}

impl Deck {
    pub(super) fn new(index: usize, audio: Option<Rc<Audio>>, pool: Option<AnalysisPool>) -> Self {
        Self {
            index,
            audio,
            pool,
            active: None,
            pending: None,
            trace: Rc::default(),
            detail: Rc::default(),
            position: (0, false),
            frames: 0,
            status: String::new(),
            settle_until: Instant::now(),
        }
    }

    pub(super) fn load(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let name = path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
            .into_owned();
        self.pending = match Load::start(path, self.pool.as_ref()) {
            Ok(load) => {
                self.status = format!("Loading {name}…");
                Some(load)
            }
            Err(error) => {
                self.status = format!("Couldn’t load {name}: {error}");
                None
            }
        };
        cx.notify();
    }

    fn adopt(&mut self, load: Arc<Load>) {
        self.frames = load.media.frames();
        self.trace = Rc::new(RefCell::new(Trace {
            analysis: load.analysis.clone(),
            ..Trace::default()
        }));
        self.detail = Rc::default();
        self.active = Some(load);
        self.status.clear();
    }

    fn poll_load(&mut self) {
        let Some(load) = &self.pending else { return };
        let error = load.media.error();
        if load.media.ready().is_some() {
            if let Some(audio) = &self.audio {
                audio.load(self.index, load.media.clip().clone());
            }
            let load = load.clone();
            self.pending = None;
            self.adopt(load);
            self.settle();
        } else if let Some(error) = error {
            self.status = format!("Couldn’t load track: {error}");
            self.pending = None;
        }
    }

    fn instant_double(&mut self, drag: &DeckDrag, cx: &mut Context<Self>) {
        if drag.source == cx.weak_entity() {
            return;
        }
        let Some(source) = drag.source.upgrade() else {
            return;
        };
        let source = source.read(cx);
        // A background load may have replaced the track since the drag began.
        if !source
            .active
            .as_ref()
            .is_some_and(|load| Arc::ptr_eq(load, &drag.load))
        {
            return;
        }
        // An older decode on the destination must not overwrite this double.
        self.pending = None;
        self.adopt(drag.load.clone());
        if let Some(audio) = &self.audio {
            audio.instant_double(source.index);
        }
        self.changed(cx);
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.settle();
        cx.notify();
    }

    fn settle(&mut self) {
        // Controls are consumed at an audio block boundary. Refresh through the handoff,
        // including the final seek or stop on an otherwise idle deck.
        let now = Instant::now();
        self.settle_until = now.checked_add(Duration::from_millis(150)).unwrap_or(now);
    }

    /// Sample once per display frame. The detail lane, overview and clock then show
    /// the same position, including the audio engine's final frame at end-of-track.
    pub(super) fn snapshot(&mut self, online: bool) -> (stack::Lane, bool) {
        self.poll_load();
        // Read completion before duration so the last idle frame uses the final
        // sample count even if EOF arrives during this snapshot.
        let loading = self.pending.is_some()
            || self.active.as_ref().is_some_and(|load| {
                !load.media.clip().is_complete()
                    || load
                        .analysis
                        .as_ref()
                        .is_some_and(|a| a.waveform.frames() < load.media.clip().available_frames())
            });
        self.frames = self.active.as_ref().map_or(0, |load| load.media.frames());
        let (frame, playing) = self
            .audio
            .as_ref()
            .map_or((0, false), |audio| audio.position(self.index));
        self.position = (frame.min(self.frames), playing);
        let lane = stack::Lane {
            analysis: self.active.as_ref().and_then(|load| load.analysis.clone()),
            detail: self.detail.clone(),
            frame: self.position.0,
            frames: self.frames,
        };
        let animate = loading || (online && playing) || Instant::now() < self.settle_until;
        (lane, animate)
    }

    #[allow(
        clippy::arithmetic_side_effects,
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        clippy::cast_sign_loss,
        reason = "Click positions are clamped to this in-memory track's frame range."
    )]
    fn seek(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let Some(bounds) = self.trace.borrow().bounds else {
            return;
        };
        if let Some(audio) = &self.audio
            && self.frames != 0
            && bounds.size.width > px(0.)
        {
            let fraction = ((x - bounds.left()) / bounds.size.width).clamp(0., 1.);
            audio.seek(
                self.index,
                (f64::from(fraction) * self.frames as f64).round() as usize,
            );
            self.changed(cx);
        }
    }
}

fn clock(frame: usize) -> String {
    let seconds = frame
        .checked_div(wavegraph::SAMPLE_RATE as usize)
        .expect("nonzero playback rate");
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

impl Render for Deck {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let color = COLORS[self.index];
        let (frame, playing) = self.position;
        let frames = self.frames;
        let output_error = self.audio.as_ref().and_then(|audio| audio.error());
        let ready = self.active.is_some() && self.audio.is_some() && output_error.is_none();
        let track = self.active.as_ref().and_then(|load| load.media.ready());
        let title = track.map_or("Drop an MP3 here", |track| track.title.as_str());
        let subtitle = if self.status.is_empty() {
            self.active
                .as_ref()
                .and_then(|load| load.media.error())
                .unwrap_or_else(|| track.map_or("", |t| t.artist.as_str()))
        } else {
            &self.status
        };
        let mut overview = "Overview".to_owned();
        let mut duration = clock(frames);
        if let Some(load) = &self.active {
            let complete = load.media.clip().is_complete();
            let unknown_duration = !complete && load.media.estimated_frames().is_none();
            if unknown_duration {
                duration = "…".into();
            } else if !complete {
                duration = format!("~{duration}");
            }
            match &load.analysis {
                None => overview = "Waveform unavailable".into(),
                Some(_) if unknown_duration => overview = "Buffered audio".into(),
                Some(analysis) => {
                    let analyzed = analysis.waveform.frames();
                    if analyzed < frames {
                        let percent = analyzed
                            .saturating_mul(100)
                            .checked_div(frames)
                            .unwrap_or(0);
                        overview = format!("Overview · {percent}%");
                    }
                }
            }
        }
        let trace = self.trace.clone();
        let name = if self.index == 0 { "A" } else { "B" };
        let drop_color = rgb(if self.index == 0 { 0x284b48 } else { 0x543c2d });
        let target = cx.weak_entity();
        div()
            .id(("deck", self.index))
            .w(relative(0.21))
            .min_w(px(136.))
            .max_w(px(242.))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap_1()
            .px_2()
            .py_1()
            .bg(rgb(PANEL))
            .border_t_2()
            .border_color(rgb(color))
            .drag_over::<Track>(move |style, _, _, _| style.bg(drop_color))
            .drag_over::<DeckDrag>(move |style, drag, _, _| {
                if drag.source == target {
                    style
                } else {
                    style.bg(drop_color)
                }
            })
            .drag_over::<ExternalPaths>(move |style, paths, _, _| {
                if media::dropped_mp3(paths.paths()).is_some() {
                    style.bg(drop_color)
                } else {
                    style
                }
            })
            .on_drop(cx.listener(|deck, track: &Track, _, cx| deck.load(track.path.clone(), cx)))
            .on_drop(cx.listener(|deck, drag: &DeckDrag, _, cx| deck.instant_double(drag, cx)))
            .on_drop(cx.listener(|deck, files: &ExternalPaths, _, cx| {
                if let Some(path) = media::dropped_mp3(files.paths()) {
                    deck.load(path.to_owned(), cx);
                } else {
                    deck.status = "Drop one MP3 file".into();
                    cx.notify();
                }
            }))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .child(
                        div()
                            .bg(rgb(color))
                            .text_color(rgb(0x121819))
                            .px_2()
                            .font_weight(gpui::FontWeight::BOLD)
                            .child(name),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(MUTED))
                            .child(format!("{} / {duration}", clock(frame))),
                    ),
            )
            .child(
                div()
                    .id(("deck-track", self.index))
                    .when_some(self.active.as_ref(), |el, load| {
                        el.cursor_grab().on_drag(
                            DeckDrag {
                                source: cx.weak_entity(),
                                load: load.clone(),
                            },
                            |drag, offset, _, cx| {
                                cx.new(|_| {
                                    let track = drag
                                        .load
                                        .media
                                        .ready()
                                        .expect("active decks have metadata");
                                    TrackDragPreview::new(track.title.clone().into(), offset)
                                })
                            },
                        )
                    })
                    .child(
                        div()
                            .truncate()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(INK))
                            .child(title.to_string()),
                    )
                    .child(
                        div()
                            .h_5()
                            .truncate()
                            .text_sm()
                            .text_color(rgb(MUTED))
                            .child(subtitle.to_string()),
                    ),
            )
            .child(
                div()
                    .mt_auto()
                    .text_xs()
                    .text_color(rgb(MUTED))
                    .child(overview),
            )
            .child(
                div()
                    .id(("wave", self.index))
                    .min_h(px(24.))
                    .max_h(px(56.))
                    .flex_1()
                    .bg(rgb(0x10171c))
                    .when(ready, |el| {
                        el.cursor_crosshair().on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                                this.seek(event.position.x, cx)
                            }),
                        )
                    })
                    .child(
                        canvas(
                            |_, _, _| {},
                            move |bounds, _, window, _| {
                                trace
                                    .borrow_mut()
                                    .paint(bounds, color, frame, frames, window)
                            },
                        )
                        .size_full(),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        button(
                            ("play", self.index),
                            if playing { "Pause" } else { "Play" },
                            if ready { color } else { BUTTON },
                            ready,
                        )
                        .flex_1()
                        .px_1()
                        .text_center()
                        .when(ready, |el| {
                            el.on_click(cx.listener(|this, _, _, cx| {
                                if let Some(audio) = &this.audio {
                                    if audio.position(this.index).1 {
                                        audio.pause(this.index);
                                    } else {
                                        audio.play(this.index);
                                    }
                                    this.changed(cx);
                                }
                            }))
                        }),
                    )
                    .child(
                        button(("stop", self.index), "Stop", BUTTON, ready)
                            .flex_1()
                            .px_1()
                            .text_center()
                            .when(ready, |el| {
                                el.on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(audio) = &this.audio {
                                        audio.stop(this.index);
                                        this.changed(cx);
                                    }
                                }))
                            }),
                    ),
            )
    }
}
