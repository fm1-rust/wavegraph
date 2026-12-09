use alloc::rc::Rc;
use core::{cell::RefCell, time::Duration};
use std::{path::PathBuf, time::Instant};

use gpui::{
    Bounds, Context, ExternalPaths, IntoElement, MouseButton, Path, Pixels, Render, WeakEntity,
    Window, canvas, div, fill, point, prelude::*, px, relative, rgb, size,
};

use super::{BUTTON, INK, LINE, MUTED, PANEL, TrackDragPreview, button, envelope::Envelope, stack};
use crate::{
    audio::Audio,
    media::{self, Track},
};

pub(super) const COLORS: [u32; 2] = [0x6edecb, 0xffaa66];

#[derive(Default)]
struct Trace {
    peaks: Rc<[(i16, i16)]>,
    geometry: Option<(Bounds<Pixels>, f32)>,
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
    fn paint(&mut self, bounds: Bounds<Pixels>, color: u32, progress: f32, window: &mut Window) {
        let scale = window.scale_factor();
        if self.geometry != Some((bounds, scale)) {
            self.geometry = Some((bounds, scale));
            self.path = self.envelope(bounds, scale);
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
        if !self.peaks.is_empty() {
            let head = bounds.left() + (bounds.size.width - px(2.)).max(px(0.)) * progress;
            window.paint_quad(fill(
                Bounds::new(point(head, bounds.top()), size(px(2.), bounds.size.height)),
                rgb(0xffffff),
            ));
        }
    }

    fn envelope(&self, bounds: Bounds<Pixels>, scale: f32) -> Option<Path> {
        let width = f32::from(bounds.size.width);
        let columns = ((width * scale).ceil() as usize).min(self.peaks.len());
        if columns == 0 {
            return None;
        }
        let center = bounds.center().y;
        let amplitude = f32::from(bounds.size.height) * 0.43 / 32768.;
        let mut envelope = Envelope::new();
        for col in 0..columns {
            let range = col * self.peaks.len() / columns..(col + 1) * self.peaks.len() / columns;
            let (lo, hi) = self.peaks[range]
                .iter()
                .copied()
                .fold((0, 0), |(a, b), (l, h)| (l.min(a), h.max(b)));
            let x =
                bounds.left() + px(width * col as f32 / columns.saturating_sub(1).max(1) as f32);
            let top = center - px(f32::from(hi) * amplitude + 0.6);
            let bottom = center - px(f32::from(lo) * amplitude - 0.6);
            envelope.push(x, top, bottom);
            if columns == 1 {
                envelope.push(bounds.right(), top, bottom);
            }
        }
        envelope.finish()
    }
}

struct DeckDrag {
    source: WeakEntity<Deck>,
    track: Rc<Track>,
}

pub(super) struct Deck {
    index: usize,
    audio: Option<Rc<Audio>>,
    track: Option<Rc<Track>>,
    trace: Rc<RefCell<Trace>>,
    detail_peaks: Rc<[(i16, i16)]>,
    position: (usize, bool),
    frames: usize,
    rate: u32,
    load_id: u64,
    status: String,
    settle_until: Instant,
}

impl Deck {
    pub(super) fn new(index: usize, audio: Option<Rc<Audio>>) -> Self {
        Self {
            index,
            audio,
            track: None,
            trace: Rc::default(),
            detail_peaks: Rc::default(),
            position: (0, false),
            frames: 0,
            rate: 1,
            load_id: 0,
            status: String::new(),
            settle_until: Instant::now(),
        }
    }

    pub(super) fn load(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.load_id = self.load_id.wrapping_add(1);
        let request = self.load_id;
        let name = path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
            .into_owned();
        self.status = format!("Loading {name}…");
        let decoded = cx
            .background_executor()
            .spawn(async move { media::load_track(&path) });
        cx.spawn(async move |deck, cx| {
            let result = decoded.await;
            let _ = deck.update(cx, |deck, cx| {
                if deck.load_id != request {
                    return;
                }
                match result {
                    Ok((track, decoded)) => {
                        deck.rate = decoded.sample_rate;
                        deck.frames = decoded.pcm.len() / 4;
                        deck.detail_peaks = decoded.detail_peaks.into();
                        *deck.trace.borrow_mut() = Trace {
                            peaks: decoded.peaks.into(),
                            ..Default::default()
                        };
                        if let Some(audio) = &deck.audio {
                            audio.load(deck.index, decoded.pcm);
                        }
                        deck.track = Some(Rc::new(track));
                        deck.status.clear();
                        deck.changed(cx);
                    }
                    Err(error) => {
                        deck.status = format!("Couldn’t load {name}: {error}");
                        cx.notify();
                    }
                }
            });
        })
        .detach();
        cx.notify();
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
            .track
            .as_ref()
            .is_some_and(|track| Rc::ptr_eq(track, &drag.track))
        {
            return;
        }
        // An older decode on the destination must not overwrite this double.
        self.load_id = self.load_id.wrapping_add(1);
        self.track = Some(drag.track.clone());
        self.frames = source.frames;
        self.rate = source.rate;
        self.detail_peaks = source.detail_peaks.clone();
        *self.trace.borrow_mut() = Trace {
            peaks: source.trace.borrow().peaks.clone(),
            ..Default::default()
        };
        self.status.clear();
        if let Some(audio) = &self.audio {
            audio.instant_double(source.index);
        }
        self.changed(cx);
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        // Controls are consumed at an audio block boundary. Refresh through the handoff,
        // including the final seek or stop on an otherwise idle deck.
        let now = Instant::now();
        self.settle_until = now.checked_add(Duration::from_millis(150)).unwrap_or(now);
        cx.notify();
    }

    /// Sample once per display frame. The detail lane, overview and clock then show
    /// the same position, including the audio engine's final frame at end-of-track.
    pub(super) fn snapshot(&mut self, online: bool) -> (stack::Lane, bool) {
        let (frame, playing) = self
            .audio
            .as_ref()
            .map_or((0, false), |audio| audio.position(self.index));
        self.position = (frame.min(self.frames), playing);
        let lane = stack::Lane {
            peaks: self.detail_peaks.clone(),
            frame: self.position.0,
            frames: self.frames,
        };
        let animate = (online && playing) || Instant::now() < self.settle_until;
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
        let Some((bounds, _)) = self.trace.borrow().geometry else {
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

fn clock(frame: usize, rate: u32) -> String {
    let seconds = frame.checked_div(rate as usize).unwrap_or(0);
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

impl Render for Deck {
    #[allow(
        clippy::cast_precision_loss,
        reason = "Only the normalized on-screen playhead uses floating-point time."
    )]
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let color = COLORS[self.index];
        let (frame, playing) = self.position;
        let progress = frame as f32 / self.frames.max(1) as f32;
        let output_error = self.audio.as_ref().and_then(|audio| audio.error());
        let ready = self.frames > 0 && self.audio.is_some() && output_error.is_none();
        let title = self
            .track
            .as_ref()
            .map_or("Drop an MP3 here", |track| &track.title);
        let artist = self.track.as_ref().map_or("", |track| &track.artist);
        let subtitle = if self.status.is_empty() {
            artist
        } else {
            &self.status
        };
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
                    .child(div().text_xs().text_color(rgb(MUTED)).child(format!(
                        "{} / {}",
                        clock(frame, self.rate),
                        clock(self.frames, self.rate)
                    ))),
            )
            .child(
                div()
                    .id(("deck-track", self.index))
                    .when_some(self.track.as_ref(), |el, track| {
                        el.cursor_grab().on_drag(
                            DeckDrag {
                                source: cx.weak_entity(),
                                track: track.clone(),
                            },
                            |drag, offset, _, cx| {
                                cx.new(|_| {
                                    TrackDragPreview::new(drag.track.title.clone().into(), offset)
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
                    .child("Overview"),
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
                                trace.borrow_mut().paint(bounds, color, progress, window)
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
