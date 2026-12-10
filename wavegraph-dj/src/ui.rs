//! One desktop window for both decks and the track library.

mod deck;
mod effects;
mod envelope;
mod mixer;
mod pads;
mod readouts;
mod stack;

use alloc::rc::Rc;
use core::{cell::Cell, time::Duration};
use std::path::PathBuf;

use gpui::{
    Bounds, Context, Div, ElementId, Entity, FontWeight, IntoElement, MouseButton,
    PathPromptOptions, Pixels, Point, Render, ScrollStrategy, SharedString, Stateful,
    StyleRefinement, Subscription, Task, UniformListScrollHandle, Window, canvas, div, fill, point,
    prelude::*, px, rgb, size, uniform_list,
};
use wavegraph_controller::Control;

use crate::{
    analysis::AnalysisPool,
    audio::{Audio, Pitch, Transport},
    controller,
    hot_cues::CueStore,
    media::{LibraryEntry, SongLibrary},
};
use deck::{COLORS, Deck};
use effects::Effects;
use mixer::Volume;
use wavegraph_ui::palette::{self, rack};

const BACKGROUND: u32 = rack::INK;
const PANEL: u32 = rack::PLATE;
const LINE: u32 = rack::EDGE;
const INK: u32 = rack::TEXT;
const MUTED: u32 = rack::MUTED;
const BUTTON: u32 = rack::EDGE;
const HEADER_HEIGHT: Pixels = px(44.);
const WORDMARK_WIDTH: f32 = 200.;

/// Hand the windowed Mac header's background gestures to AppKit.
fn titlebar_drag_region(window: &Window) -> Option<Div> {
    (cfg!(target_os = "macos") && !window.is_fullscreen()).then(|| {
        div()
            .absolute()
            .top_0()
            .left_0()
            .w_full()
            .h(HEADER_HEIGHT)
            .on_mouse_down(MouseButton::Left, |event, window, _| {
                if event.click_count == 2 {
                    window.titlebar_double_click();
                } else {
                    window.start_window_move();
                }
            })
    })
}

fn button(id: impl Into<ElementId>, label: &'static str, bg: u32, enabled: bool) -> Stateful<Div> {
    div()
        .id(id)
        .flex_shrink_0()
        .px_3()
        .py_1()
        .bg(rgb(bg))
        .text_sm()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(if bg == BUTTON { INK } else { BACKGROUND }))
        .when(enabled, |el| el.cursor_pointer().hover(|s| s.opacity(0.82)))
        .when(!enabled, |el| el.opacity(0.5))
        .child(label)
}

fn column(text: &str) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .truncate()
        .pr_3()
        .child(text.to_owned())
}

struct Performance {
    decks: [Entity<Deck>; 2],
    audio: Option<Rc<Audio>>,
    online: bool,
    crossfade: f32,
    fader_bounds: Rc<Cell<Bounds<Pixels>>>,
    dragging_fader: bool,
    _subscriptions: [Subscription; 2],
}

impl Performance {
    fn new(decks: [Entity<Deck>; 2], audio: Option<Rc<Audio>>, cx: &mut Context<Self>) -> Self {
        let subscriptions = decks
            .each_ref()
            .map(|deck| cx.observe(deck, |_, _, cx| cx.notify()));
        Self {
            decks,
            online: audio.is_some(),
            audio,
            crossfade: 0.5,
            fader_bounds: Rc::default(),
            dragging_fader: false,
            _subscriptions: subscriptions,
        }
    }
}

impl Render for Performance {
    #[allow(
        clippy::arithmetic_side_effects,
        reason = "The performance area grows within measured deck and library bounds."
    )]
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let [(left, run_left), (right, run_right)] = self
            .decks
            .each_ref()
            .map(|deck| deck.update(cx, |deck, cx| deck.snapshot(self.online, cx)));
        if run_left || run_right {
            window.request_animation_frame();
        }
        let viewport = window.viewport_size();
        let compact = viewport.width < px(960.);
        let min_height = if compact { 244. } else { 264. };
        div()
            .flex()
            .flex_shrink_0()
            .w_full()
            .h((viewport.height * 0.39).clamp(px(min_height), px(360.)))
            .gap_1()
            .child(self.decks[0].clone())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(stack::waveforms([left, right]))
                    .child(self.mixer(compact, cx)),
            )
            .child(self.decks[1].clone())
    }
}

struct Library {
    decks: [Entity<Deck>; 2],
    tracks: SongLibrary,
    selected: Option<usize>,
    scroll: UniformListScrollHandle,
    scan_id: u64,
    library_status: String,
}

pub(crate) struct DjApp {
    performance: Entity<Performance>,
    master: Entity<Volume>,
    effects: [Entity<Effects>; 2],
    library: Entity<Library>,
    audio: Option<Rc<Audio>>,
    audio_error: Option<String>,
    _controller: Option<Task<()>>,
    _cue_updates: Option<Task<()>>,
}

impl DjApp {
    pub(crate) fn new(
        audio: Result<Audio, String>,
        pool: Option<AnalysisPool>,
        initial_path: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) -> Self {
        let (audio, audio_error) = match audio {
            Ok(audio) => (Some(Rc::new(audio)), None),
            Err(error) => {
                tracing::error!(%error, "could not start audio worker");
                (None, Some(format!("Audio output unavailable: {error}")))
            }
        };
        let master = cx.new(|_| Volume::new(crate::audio::Bus::Master, audio.clone()));
        let effects: [_; 2] =
            core::array::from_fn(|index| cx.new(|_| Effects::new(index, audio.clone())));
        let (store, updates) = match CueStore::new() {
            Ok((store, updates)) => (Some(Rc::new(store)), Some(updates)),
            Err(error) => {
                tracing::warn!(%error, "hot cue storage unavailable");
                (None, None)
            }
        };
        if let Some(store) = store.clone() {
            let audio = audio.clone();
            // The last window and its DjApp can already be gone when GPUI quits.
            gpui::App::on_app_quit(cx, move |_| {
                if let Some(audio) = &audio {
                    audio.flush();
                }
                store.flush();
                core::future::ready(())
            })
            .detach();
        }
        let decks = core::array::from_fn(|index| {
            cx.new(|cx| {
                Deck::new(
                    index,
                    audio.clone(),
                    pool.clone(),
                    effects[index].clone(),
                    store.clone(),
                    cx,
                )
            })
        });
        let performance = cx.new(|cx| Performance::new(decks.clone(), audio.clone(), cx));
        let cue_updates = updates.map(|updates| {
            let decks = decks.clone();
            cx.spawn(async move |_, cx| {
                while updates.recv().await.is_ok() {
                    for deck in &decks {
                        deck.update(cx, |deck, cx| deck.refresh_cues(cx));
                    }
                }
            })
        });
        let library = cx.new(|cx| Library::new(decks, initial_path, cx));
        let positions = audio.as_ref().map(|audio| audio.positions_snapshot());
        let snapshot = move || {
            positions
                .as_ref()
                .map_or_else(Default::default, |read| read())
        };
        let controller = match controller::listen(snapshot) {
            Ok(events) => Some(cx.spawn(async move |app, cx| {
                while let Ok(control) = events.recv().await {
                    if app
                        .update(cx, |app, cx| {
                            app.control(control, cx);
                            // Coalesce UI notifications for packets already in this MIDI burst.
                            for _ in 1..64 {
                                let Ok(next) = events.try_recv() else { break };
                                app.control(next, cx);
                            }
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })),
            Err(error) => {
                tracing::warn!(%error, "could not start MIDI controller input");
                None
            }
        };
        let app = Self {
            performance,
            master,
            effects,
            library,
            audio,
            audio_error,
            _controller: controller,
            _cue_updates: cue_updates,
        };
        // The desktop audio backend follows the default device even while both decks are idle.
        // Redraw on disconnect/reconnect without continuously animating a stopped deck.
        if app.audio.is_some() {
            let executor = cx.background_executor().clone();
            cx.spawn(async move |app, cx| {
                loop {
                    executor.timer(Duration::from_secs(1)).await;
                    if app
                        .update(cx, |app, cx| {
                            let error = app.audio.as_ref().and_then(|output| output.error());
                            if error != app.audio_error {
                                app.audio_error = error;
                                app.performance.update(cx, |performance, cx| {
                                    performance.online = app.audio_error.is_none();
                                    cx.notify();
                                });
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
        }
        app
    }

    fn control(&mut self, control: Control, cx: &mut Context<Self>) {
        let decks = &self.performance.read(cx).decks;
        match control {
            Control::PlayPause(id) => decks[id.index()]
                .clone()
                .update(cx, |deck, cx| deck.transport(Transport::TogglePlayback, cx)),
            Control::Cue(id, down) => decks[id.index()]
                .clone()
                .update(cx, |deck, cx| deck.transport(Transport::Cue(down), cx)),
            Control::HotCue {
                deck: id,
                slot,
                clear,
            } => decks[id.index()]
                .clone()
                .update(cx, |deck, cx| deck.hot_cue(slot, clear, cx)),
            Control::Rewind(id) => decks[id.index()]
                .clone()
                .update(cx, |deck, cx| deck.transport(Transport::Rewind, cx)),
            Control::Jog {
                deck: id,
                shifted,
                gesture,
            } => decks[id.index()].clone().update(cx, |deck, cx| {
                deck.transport(Transport::Jog(gesture, shifted), cx)
            }),
            Control::Tempo(id, value) => decks[id.index()]
                .read(cx)
                .fader
                .clone()
                .update(cx, |fader, cx| fader.set(Pitch::from_midi(value), cx)),
            Control::Volume(id, value) => decks[id.index()]
                .read(cx)
                .volume
                .clone()
                .update(cx, |volume, cx| volume.set(Volume::from_midi(value), cx)),
            Control::Load(deck) => self
                .library
                .update(cx, |library, cx| library.load_selected(deck.index(), cx)),
            Control::Crossfader(value) => self.performance.update(cx, |performance, cx| {
                // The center detent must yield equal gain on both buses.
                performance.set_crossfader(
                    if value == 64 {
                        0.5
                    } else {
                        f32::from(value) / 127.
                    },
                    cx,
                );
            }),
            Control::Browse(detents) => self
                .library
                .update(cx, |library, cx| library.browse(detents, cx)),
            _ => {}
        }
    }
}

impl Library {
    fn new(
        decks: [Entity<Deck>; 2],
        initial_path: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut library = Self {
            decks,
            tracks: SongLibrary::default(),
            selected: None,
            scroll: UniformListScrollHandle::new(),
            scan_id: 0,
            library_status: "Choose a music folder".into(),
        };
        if let Some(path) = initial_path {
            library.scan(path, cx);
        }
        library
    }

    fn choose_folder(&mut self, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Open music folder".into()),
        });
        cx.spawn(async move |app, cx| {
            let result = picker.await;
            let _ = app.update(cx, |app, cx| match result {
                Ok(Ok(Some(paths))) => {
                    if let Some(path) = paths.into_iter().next() {
                        app.scan(path, cx);
                    }
                }
                Ok(Ok(None)) | Err(_) => {}
                Ok(Err(error)) => {
                    app.library_status = format!("Couldn’t open folder picker: {error}");
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn scan(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.scan_id = self.scan_id.wrapping_add(1);
        let request = self.scan_id;
        let folder = path.display().to_string();
        self.library_status = format!("Reading {folder}…");
        let entries = cx.background_executor().spawn(async move {
            #[cfg(feature = "onelibrary")]
            let selection = SongLibrary::from_selection_with_key(
                &path,
                std::env::var("WAVEGRAPH_ONELIBRARY_KEY").ok().as_deref(),
            );
            #[cfg(not(feature = "onelibrary"))]
            let selection = SongLibrary::from_selection(&path);
            selection.map(SongLibrary::with_analysis_files)
        });
        cx.spawn(async move |app, cx| {
            let result = entries.await;
            let _ = app.update(cx, |app, cx| {
                if app.scan_id != request {
                    return;
                }
                match result {
                    Ok(tracks) => {
                        app.tracks = tracks;
                        app.selected = None;
                        app.library_status =
                            format!("{} tracks · {folder}", app.tracks.entries().len());
                        if let Some(notice) = app.tracks.notice() {
                            app.library_status.push_str(&format!(" · {notice}"));
                        }
                    }
                    Err(error) => app.library_status = format!("Couldn’t read {folder}: {error}"),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn load_selected(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(track) = self.selected.and_then(|i| self.tracks.entries().get(i)) {
            self.decks[index].update(cx, |deck, cx| {
                deck.load(track.source(), track.analysis_files().cloned(), cx)
            });
        }
    }

    fn browse(&mut self, detents: i8, cx: &mut Context<Self>) {
        let Some(last) = self.tracks.entries().len().checked_sub(1) else {
            return;
        };
        let index = match self.selected {
            Some(current) => current.saturating_add_signed(isize::from(detents)),
            // With no selection, the first clockwise detent selects the first track.
            None => usize::try_from(detents.saturating_sub(1)).unwrap_or(0),
        }
        .min(last);
        self.selected = Some(index);
        self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
        cx.notify();
    }
}

impl Performance {
    #[allow(
        clippy::arithmetic_side_effects,
        reason = "The fader normalizes bounded screen coordinates after checking its width."
    )]
    fn fader_at(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let bounds = self.fader_bounds.get();
        if bounds.size.width <= px(0.) {
            return;
        }
        self.set_crossfader(((x - bounds.left()) / bounds.size.width).clamp(0., 1.), cx);
    }

    fn set_crossfader(&mut self, position: f32, cx: &mut Context<Self>) {
        self.crossfade = position;
        if let Some(audio) = &self.audio {
            audio.set_crossfader(self.crossfade);
        }
        cx.notify();
    }

    #[allow(
        clippy::arithmetic_side_effects,
        reason = "All fader geometry is in logical screen pixels."
    )]
    fn mixer(&self, compact: bool, cx: &Context<Self>) -> impl IntoElement + use<> {
        let bounds_cache = self.fader_bounds.clone();
        let fraction = self.crossfade;
        div()
            .relative()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .gap_3()
            .py_1()
            .text_xs()
            .text_color(rgb(MUTED))
            .when(!compact, |el| {
                el.child(div().absolute().left_2().child("Crossfader"))
            })
            .child(div().text_color(rgb(COLORS[0])).child("A"))
            .child(
                div()
                    .id("crossfader")
                    .w(px(176.))
                    .h(px(24.))
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|app, ev: &gpui::MouseDownEvent, _, cx| {
                            app.dragging_fader = true;
                            app.fader_at(ev.position.x, cx);
                        }),
                    )
                    .on_mouse_move(cx.listener(|app, ev: &gpui::MouseMoveEvent, _, cx| {
                        if ev.dragging() && app.dragging_fader {
                            app.fader_at(ev.position.x, cx);
                        }
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|app, _, _, _| app.dragging_fader = false),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|app, _, _, _| app.dragging_fader = false),
                    )
                    .child(
                        canvas(
                            move |bounds, _, _| bounds_cache.set(bounds),
                            move |bounds, (), window, _| {
                                let width = bounds.size.width;
                                let y = bounds.center().y;
                                window.paint_quad(fill(
                                    Bounds::new(
                                        point(bounds.left(), y - px(2.)),
                                        size(width, px(4.)),
                                    ),
                                    rgb(LINE),
                                ));
                                let head = bounds.left() + (width - px(8.)) * fraction;
                                window.paint_quad(fill(
                                    Bounds::new(point(head, y - px(8.)), size(px(8.), px(16.))),
                                    rgb(INK),
                                ));
                            },
                        )
                        .size_full(),
                    ),
            )
            .child(div().text_color(rgb(COLORS[1])).child("B"))
    }
}

struct TrackDragPreview {
    title: SharedString,
    offset: Point<Pixels>,
}

impl TrackDragPreview {
    fn new(title: SharedString, offset: Point<Pixels>) -> Self {
        Self { title, offset }
    }
}

impl Render for TrackDragPreview {
    #[allow(
        clippy::arithmetic_side_effects,
        reason = "The preview is positioned in logical window coordinates."
    )]
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let width = px(176.);
        let gap = px(8.);
        // GPUI anchors the drag view at the source element's offset to the cursor.
        let x = if window.mouse_position().x + width + gap > window.viewport_size().width {
            self.offset.x - width - gap
        } else {
            self.offset.x + gap
        };
        div().child(
            div()
                .relative()
                .left(x)
                .top(self.offset.y + gap)
                .w(width)
                .px_2()
                .py_1()
                .bg(rgb(PANEL))
                .border_1()
                .border_color(rgb(LINE))
                .text_color(rgb(INK))
                .text_sm()
                .truncate()
                .child(self.title.clone()),
        )
    }
}

impl Render for Library {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let selected = self.selected.is_some();
        let rows = uniform_list(
            "tracks",
            self.tracks.entries().len(),
            cx.processor(|app, range: core::ops::Range<usize>, _, cx| {
                range
                    .map(|i| {
                        let entry = &app.tracks.entries()[i];
                        let track = entry.track();
                        let selected = app.selected == Some(i);
                        div()
                            .id(("track", i))
                            .w_full()
                            .h(px(32.))
                            .flex()
                            .items_center()
                            .px_3()
                            .text_sm()
                            .border_b_1()
                            .border_color(rgb(0x2b343c))
                            .bg(rgb(if selected { 0x334951 } else { BACKGROUND }))
                            .when(!selected, |el| el.hover(|style| style.bg(rgb(PANEL))))
                            .cursor_grab()
                            .on_click(cx.listener(move |app, _, _, cx| {
                                app.selected = Some(i);
                                cx.notify();
                            }))
                            .on_drag(entry.clone(), |entry: &LibraryEntry, offset, _, cx| {
                                cx.new(|_| {
                                    TrackDragPreview::new(
                                        entry.track().title.clone().into(),
                                        offset,
                                    )
                                })
                            })
                            .child(column(&track.title))
                            .child(column(&track.artist))
                            .child(column(&track.album))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .w_full()
        .flex_1()
        .min_h_0()
        .track_scroll(&self.scroll);
        div()
            .flex()
            .flex_col()
            .size_full()
            .overflow_hidden()
            .child(self.toolbar(selected, cx))
            .child(
                div()
                    .flex()
                    .items_center()
                    .h(px(28.))
                    .px_3()
                    .text_xs()
                    .text_color(rgb(MUTED))
                    .border_b_1()
                    .border_color(rgb(LINE))
                    .child(column("Title"))
                    .child(column("Artist"))
                    .child(column("Album")),
            )
            .child(rows)
    }
}

impl Render for DjApp {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let drag_region = titlebar_drag_region(window);
        let has_traffic_lights = drag_region.is_some();
        div()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(rgb(BACKGROUND))
            .text_color(rgb(INK))
            .child(
                div()
                    .flex()
                    .items_center()
                    .relative()
                    .bg(rgb(rack::BACK))
                    .border_b_1()
                    .border_color(rgb(rack::EDGE))
                    .h(HEADER_HEIGHT)
                    .flex_shrink_0()
                    .justify_center()
                    .children(drag_region)
                    .child(
                        gpui::svg()
                            .data(include_bytes!(concat!(env!("OUT_DIR"), "/wordmark.svg")))
                            .w(px(WORDMARK_WIDTH))
                            .h(px(26.))
                            .text_color(rgb(palette::WORDMARK)),
                    )
                    .child(
                        div()
                            .absolute()
                            .right_3()
                            .when(has_traffic_lights, |master| master.occlude())
                            .child(
                                self.master
                                    .clone()
                                    .cached(StyleRefinement::default().w(px(93.)).h(px(36.))),
                            ),
                    )
                    .when_some(self.audio_error.clone(), |el, error| {
                        el.child(
                            div()
                                .absolute()
                                .left_2()
                                .max_w(gpui::relative(0.30))
                                .when(has_traffic_lights, |status| {
                                    status
                                        .left(px(84.))
                                        .right(gpui::relative(0.5))
                                        .mr(px(WORDMARK_WIDTH / 2. + 8.))
                                })
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .text_color(rgb(COLORS[1]))
                                .child(error),
                        )
                    }),
            )
            .child(self.performance.clone())
            .child(div().flex().flex_shrink_0().gap_1().my(px(2.)).children(
                self.effects.iter().map(|rack| {
                    rack.clone().cached(
                        StyleRefinement::default()
                            .flex_1()
                            .min_w_0()
                            .h(px(effects::HEIGHT)),
                    )
                }),
            ))
            .child(
                self.library
                    .clone()
                    .cached(StyleRefinement::default().flex_1().min_h_0().w_full()),
            )
    }
}

impl Library {
    fn toolbar(&self, selected: bool, cx: &Context<Self>) -> impl IntoElement + use<> {
        div()
            .flex()
            .items_center()
            .flex_shrink_0()
            .gap_2()
            .bg(rgb(PANEL))
            .px_3()
            .py_2()
            .child(div().font_weight(FontWeight::SEMIBOLD).child("Library"))
            .child(
                button("open-folder", "Open folder", BUTTON, true)
                    .on_click(cx.listener(|app, _, _, cx| app.choose_folder(cx))),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .text_sm()
                    .text_color(rgb(MUTED))
                    .child(self.library_status.clone()),
            )
            .children(
                ["Load A", "Load B"]
                    .into_iter()
                    .enumerate()
                    .map(|(i, label)| {
                        button(("load", i), label, COLORS[i], selected).when(selected, |el| {
                            el.on_click(cx.listener(move |app, _, _, cx| app.load_selected(i, cx)))
                        })
                    }),
            )
    }
}
