use alloc::{rc::Rc, sync::Arc};
use core::{cell::RefCell, time::Duration};
use std::{path::PathBuf, time::Instant};

use gpui::{
    Bounds, Context, Entity, ExternalPaths, IntoElement, MouseButton, Path, Pixels, Render,
    StyleRefinement, Subscription, WeakEntity, Window, canvas, div, fill, point, prelude::*, px,
    relative, rgb, size,
};
use wavegraph_media::{key::Key, waveform::Waveform};

use super::{
    BUTTON, INK, LINE, MUTED, PANEL, TrackDragPreview, button,
    effects::Effects,
    envelope::Envelope,
    mixer::{Fader, Volume, meter},
    readouts::Readouts,
    stack,
};
use crate::{
    analysis::AnalysisPool,
    audio::{Audio, Bus},
    loader::Load,
    media::{self, Track},
};

pub(super) const COLORS: [u32; 2] = [0x6edecb, 0xffaa66];

#[derive(Default)]
struct Trace {
    waveform: Option<Arc<Waveform>>,
    color: u32,
    frames: usize,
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
    fn is_current(&self, frames: usize) -> bool {
        let analyzed = self
            .waveform
            .as_ref()
            .map_or(0, |waveform| waveform.frames());
        analyzed == 0
            || self
                .geometry
                .is_some_and(|(_, _, duration, prefix)| (duration, prefix) == (frames, analyzed))
    }

    /// Returns false when the analysis worker holds the peak pyramid.
    fn prepare_path(&mut self, bounds: Bounds<Pixels>, scale: f32) -> bool {
        let Some(waveform) = &self.waveform else {
            return true;
        };
        let frames = self.frames;
        let analyzed = waveform.frames();
        if frames == 0 || analyzed == 0 || self.geometry == Some((bounds, scale, frames, analyzed))
        {
            return true;
        }
        let columns = (f32::from(bounds.size.width) * scale).ceil() as usize;
        let Some(peaks) = waveform.read(0..frames, columns.max(1)) else {
            return false;
        };
        self.path = Envelope::from_peaks(&peaks, frames, bounds, 0.43, 0.6, |at| {
            bounds.left() + bounds.size.width * (at as f32 / frames as f32)
        });
        self.geometry = Some((bounds, scale, frames, peaks.analyzed_frames));
        true
    }

    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window) {
        self.bounds = Some(bounds);
        let scale = window.scale_factor();
        if !self.prepare_path(bounds, scale) {
            window.request_animation_frame();
        }
        window.paint_quad(fill(
            Bounds::new(
                point(bounds.left(), bounds.center().y),
                size(bounds.size.width, px(1.)),
            ),
            rgb(LINE),
        ));
        if let Some(path) = &self.path
            && self.geometry.is_some_and(|(area, density, frames, _)| {
                (area, density, frames) == (bounds, scale, self.frames)
            })
        {
            window.paint_path(path.clone(), rgb(self.color));
        }
    }
}

impl Render for Trace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let trace = cx.entity();
        canvas(
            |_, _, _| {},
            move |bounds, (), window, cx| {
                trace.update(cx, |trace, _| trace.paint(bounds, window));
            },
        )
        .size_full()
    }
}

#[allow(
    clippy::arithmetic_side_effects,
    clippy::cast_precision_loss,
    reason = "The playhead is clamped to the overview width."
)]
fn playhead(frame: usize, frames: usize) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            if frames == 0 {
                return;
            }
            let progress = frame.min(frames) as f32 / frames as f32;
            let head = bounds.left() + (bounds.size.width - px(2.)).max(px(0.)) * progress;
            window.paint_quad(fill(
                Bounds::new(point(head, bounds.top()), size(px(2.), bounds.size.height)),
                rgb(0xffffff),
            ));
        },
    )
    .absolute()
    .inset_0()
}

struct DeckDrag {
    source: WeakEntity<Deck>,
    load: Arc<Load>,
}

pub(super) struct Deck {
    index: usize,
    audio: Option<Rc<Audio>>,
    effects: Entity<Effects>,
    fader: Entity<Fader>,
    volume: Entity<Volume>,
    readouts: Entity<Readouts>,
    levels: [u16; 2],
    _pitch_changes: Subscription,
    pool: Option<AnalysisPool>,
    active: Option<Arc<Load>>,
    pending: Option<Arc<Load>>,
    trace: Option<Entity<Trace>>,
    detail: Rc<RefCell<stack::Detail>>,
    position: (usize, bool),
    frames: usize,
    status: String,
    settle_until: Instant,
    key: Option<Key>,
    analysis_watch: Option<gpui::Task<()>>,
}

impl Deck {
    pub(super) fn new(
        index: usize,
        audio: Option<Rc<Audio>>,
        pool: Option<AnalysisPool>,
        effects: Entity<Effects>,
        cx: &mut Context<Self>,
    ) -> Self {
        let fader = cx.new(|_| Fader::new(index, audio.clone()));
        let pitch_changes = cx.observe(&fader, |_, _, cx| cx.notify());
        Self {
            index,
            fader,
            _pitch_changes: pitch_changes,
            volume: cx.new(|_| Volume::new(Bus::Deck(index), audio.clone())),
            readouts: cx.new(|_| Readouts::default()),
            levels: [0; 2],
            audio,
            effects,
            pool,
            active: None,
            pending: None,
            trace: None,
            detail: Rc::default(),
            position: (0, false),
            frames: 0,
            status: String::new(),
            settle_until: Instant::now(),
            key: None,
            analysis_watch: None,
        }
    }

    pub(super) fn load(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let name = path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
            .into_owned();
        self.pending = match Load::start(path, self.pool.as_ref(), cx) {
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

    fn adopt(&mut self, load: Arc<Load>, cx: &mut Context<Self>) {
        self.frames = load.media.frames();
        self.trace = None;
        self.detail = Rc::default();
        // Both readers can outlive the decoder, and finish in either order.
        // Wake a paused deck only when one of its analysis results changes.
        let tempo = load.tempo().cloned();
        let key = load.key().cloned();
        let snapshot = move || {
            (
                tempo.as_ref().map_or((None, true), |t| t.snapshot()),
                key.as_ref().map_or((None, true), |k| k.snapshot()),
            )
        };
        let (mut timing, mut tonality) = snapshot();
        self.key = tonality.0;
        self.effects
            .update(cx, |rack, cx| rack.set_tempo(timing.0, timing.1, cx));
        self.analysis_watch = if timing.1 && tonality.1 {
            None
        } else {
            Some(cx.spawn(async move |deck, cx| {
                while !timing.1 || !tonality.1 {
                    cx.background_executor()
                        .timer(Duration::from_millis(200))
                        .await;
                    let (new_timing, new_key) = snapshot();
                    if (timing, tonality) != (new_timing, new_key) {
                        if deck
                            .update(cx, |deck, cx| {
                                if timing != new_timing {
                                    deck.effects.update(cx, |rack, cx| {
                                        rack.set_tempo(new_timing.0, new_timing.1, cx)
                                    });
                                }
                                deck.key = new_key.0;
                                cx.notify();
                            })
                            .is_err()
                        {
                            break;
                        }
                        (timing, tonality) = (new_timing, new_key);
                    }
                }
            }))
        };
        self.active = Some(load);
        self.status.clear();
    }

    fn overview_trace(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let trace = self.trace.get_or_insert_with(|| {
            cx.new(|_| Trace {
                waveform: self
                    .active
                    .as_ref()
                    .and_then(|load| load.waveform().cloned()),
                color: COLORS[self.index],
                ..Trace::default()
            })
        });
        if trace.read(cx).is_current(self.frames) {
            trace.clone().cached(StyleRefinement::default().size_full())
        } else {
            // Draw a new duration or prefix in this frame. Once the read succeeds,
            // GPUI can replay the prepared path beneath the moving playhead.
            trace.update(cx, |trace, _| trace.frames = self.frames);
            trace.clone().into_element()
        }
    }

    fn poll_load(&mut self, cx: &mut Context<Self>) {
        let Some(load) = &self.pending else { return };
        let error = load.media.error();
        if load.media.ready().is_some() {
            if let Some(audio) = &self.audio {
                audio.load(self.index, load.media.clip().clone(), load.tempo().cloned());
            }
            let load = load.clone();
            self.pending = None;
            self.adopt(load, cx);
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
        let source_index = source.index;
        let fader = source.fader.read(cx);
        let (pitch, key_lock) = (fader.value, fader.key_lock);
        self.fader
            .update(cx, |fader, cx| fader.mirror(pitch, key_lock, cx));
        // An older decode on the destination must not overwrite this double.
        self.pending = None;
        self.adopt(drag.load.clone(), cx);
        if let Some(audio) = &self.audio {
            audio.instant_double(source_index);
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
    pub(super) fn snapshot(&mut self, online: bool, cx: &mut Context<Self>) -> (stack::Lane, bool) {
        self.poll_load(cx);
        // Read completion before duration so the last idle frame uses the final
        // sample count even if EOF arrives during this snapshot.
        let loading = self.pending.is_some()
            || self.active.as_ref().is_some_and(|load| {
                !load.media.clip().is_complete()
                    || load
                        .waveform()
                        .is_some_and(|w| w.frames() < load.media.clip().available_frames())
            });
        self.frames = self.active.as_ref().map_or(0, |load| load.media.frames());
        let (frame, playing) = self
            .audio
            .as_ref()
            .map_or((0, false), |audio| audio.position(self.index));
        self.position = (frame.min(self.frames), playing);
        let pitch = self.fader.read(cx).value;
        let digits = Readouts::snapshot(
            COLORS[self.index],
            self.active.as_deref(),
            self.key,
            pitch,
            self.position.0,
            self.frames,
        );
        if *self.readouts.read(cx) != digits {
            self.readouts.update(cx, |readouts, cx| {
                *readouts = digits;
                cx.notify();
            });
        }
        let (levels, metering) = self
            .audio
            .as_ref()
            .filter(|_| online)
            .map_or(([0; 2], false), |a| a.meter(self.index));
        self.levels = levels;
        let lane = stack::Lane {
            waveform: self
                .active
                .as_ref()
                .and_then(|load| load.waveform().cloned()),
            detail: self.detail.clone(),
            frame: self.position.0,
            frames: self.frames,
            pitch,
        };
        let animate =
            loading || (online && (playing || metering)) || Instant::now() < self.settle_until;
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
        let Some(bounds) = self.trace.as_ref().and_then(|trace| trace.read(cx).bounds) else {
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

impl Render for Deck {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let trace = self.overview_trace(cx);
        let color = COLORS[self.index];
        let (frame, playing) = self.position;
        let frames = self.frames;
        let output_error = self.audio.as_ref().and_then(|audio| audio.error());
        let ready = self.active.is_some() && self.audio.is_some() && output_error.is_none();
        // Keep small labels legible even over a white record sleeve.
        let label_ink = if self
            .active
            .as_ref()
            .is_some_and(|load| load.artwork.read(cx).has_image())
        {
            0xdce4e6
        } else {
            MUTED
        };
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
        if let Some(load) = &self.active {
            let complete = load.media.clip().is_complete();
            let unknown_duration = !complete && load.media.estimated_frames().is_none();
            match load.waveform() {
                None => overview = "Waveform unavailable".into(),
                Some(_) if unknown_duration => overview = "Buffered audio".into(),
                Some(waveform) => {
                    let analyzed = waveform.frames();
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
        let name = if self.index == 0 { "A" } else { "B" };
        let drop_color = rgb(if self.index == 0 { 0x284b48 } else { 0x543c2d });
        let target = cx.weak_entity();
        let wide = window.viewport_size().width >= px(960.);
        let panel = div()
            .id(("deck", self.index))
            .relative()
            .w(relative(0.26))
            .min_w(px(180.))
            .max_w(px(300.))
            .flex_shrink_0()
            .flex()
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
            .when_some(self.active.as_ref(), |deck, load| {
                deck.child(
                    load.artwork
                        .clone()
                        .cached(StyleRefinement::default().absolute().inset_0().size_full()),
                )
            });
        let rail = self.fader.clone().cached(
            StyleRefinement::default()
                .w(px(38.))
                .h_full()
                .flex_shrink_0(),
        );
        let body = div()
            .relative()
            .flex()
            .flex_col()
            .min_w_0()
            .flex_1()
            .gap(px(3.))
            .px(px(if wide { 7. } else { 4. }))
            .py(px(4.))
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
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(INK))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .bg(rgb(color))
                                    .text_color(rgb(PANEL))
                                    .px(px(5.))
                                    .child(name),
                            )
                            .child(div().min_w_0().truncate().child(title.to_string())),
                    )
                    .child(
                        div()
                            .h_5()
                            .truncate()
                            .text_sm()
                            .text_color(rgb(label_ink))
                            .child(subtitle.to_string()),
                    ),
            )
            .child(
                self.readouts.clone().cached(
                    StyleRefinement::default()
                        .w_full()
                        .h(px(if wide { 88. } else { 69. }))
                        .flex_shrink_0(),
                ),
            )
            .child(
                div()
                    .mt_auto()
                    .flex()
                    .justify_between()
                    .text_xs()
                    .text_color(rgb(label_ink))
                    .child(div().min_w_0().truncate().child(overview)),
            )
            .child(
                div()
                    .id(("wave", self.index))
                    .relative()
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
                    .child(trace)
                    .child(playhead(frame, frames)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .h(px(32.))
                    .bg(rgb(wavegraph_ui::palette::rack::BACK))
                    .px(px(3.))
                    .flex_shrink_0()
                    .child(
                        self.volume.clone().cached(
                            StyleRefinement::default()
                                .w(px(80.))
                                .h_full()
                                .flex_shrink_0(),
                        ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(9.))
                            .line_height(px(11.))
                            .text_color(rgb(label_ink))
                            .child("VU")
                            .child(meter(self.levels)),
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
            );
        if self.index == 0 {
            panel.child(rail).child(body)
        } else {
            panel.child(body).child(rail)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overview_replays_only_the_painted_prefix_at_the_current_duration() {
        let waveform = Arc::new(Waveform::default());
        let mut trace = Trace {
            waveform: Some(waveform.clone()),
            frames: 1024,
            ..Trace::default()
        };
        let bounds = Bounds::new(point(px(8.), px(12.)), size(px(200.), px(32.)));
        assert!(trace.is_current(1024));

        waveform.append(&[[0, 128, 255, 127]; 256]);
        assert!(!trace.is_current(1024));
        assert!(trace.prepare_path(bounds, 1.));
        assert!(trace.path.is_some());
        assert!(trace.is_current(1024));

        waveform.append(&[[0; 4]; 128]);
        assert!(!trace.is_current(1024));
        assert!(trace.prepare_path(bounds, 1.));
        assert!(trace.is_current(1024));

        // EOF can correct an estimated duration after analysis has caught up.
        assert!(!trace.is_current(384));
        trace.frames = 384;
        assert!(trace.prepare_path(bounds, 2.));
        assert_eq!(trace.geometry, Some((bounds, 2., 384, 384)));
        assert!(trace.is_current(384));
    }
}
