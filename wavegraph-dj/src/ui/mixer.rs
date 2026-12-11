//! Tactile deck and master controls on WG-338 mixer plates.

use super::{deck::COLORS, effects::dial_face};
use crate::audio::{Audio, Bus, Pitch, UNITY};
use alloc::rc::Rc;
use core::cell::Cell;
use gpui::{
    Bounds, Context, CursorStyle, DragMoveEvent, Empty, FontWeight, IntoElement, MouseButton,
    Pixels, Render, Window, canvas, div, fill, point, prelude::*, px, rgb, size,
};
use wavegraph_ui::palette::{TB303, rack};

#[derive(Clone, Copy)]
struct VolumeDrag(Bus, u8);

pub(super) struct Volume {
    bus: Bus,
    audio: Option<Rc<Audio>>,
    value: u8,
    start_y: Pixels,
}

impl Volume {
    pub(super) fn new(bus: Bus, audio: Option<Rc<Audio>>) -> Self {
        Self {
            bus,
            audio,
            value: UNITY,
            start_y: px(0.),
        }
    }

    pub(super) fn from_midi(value: u8) -> u8 {
        // Expand the seven-bit throw to include both silence and exact unity.
        value.min(127).saturating_add(u8::from(value >= 64))
    }

    /// The selected bus's linear amplitude multiplier, with 1.0 at unity.
    pub(super) fn gain(&self) -> f32 {
        f32::from(self.value) / f32::from(UNITY)
    }

    pub(super) fn set(&mut self, value: u8, cx: &mut Context<Self>) {
        if self.value != value {
            self.value = value;
            if let Some(audio) = &self.audio {
                audio.set_volume(self.bus, value);
            }
            cx.notify();
        }
    }
}

impl Render for Volume {
    #[allow(
        clippy::arithmetic_side_effects,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "A clamped drag sets a 0..=128 amplitude and the logarithm only sees positive gain."
    )]
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (label, color) = match self.bus {
            Bus::Deck(id) => ("Volume", COLORS[id]),
            Bus::Master => ("Master", rack::LEVEL),
        };
        let db = if self.value == 0 {
            "−∞ dB".to_owned()
        } else {
            format!("{:.1} dB", 20. * self.gain().log10())
        };
        div()
            .id("volume")
            .size_full()
            .flex()
            .items_center()
            .gap(px(5.))
            .cursor(CursorStyle::ResizeUpDown)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &gpui::MouseDownEvent, _, _| this.start_y = ev.position.y),
            )
            .on_drag(VolumeDrag(self.bus, self.value), |_, _, _, cx| {
                cx.new(|_| Empty)
            })
            .on_drag_move(cx.listener(|this, e: &DragMoveEvent<VolumeDrag>, _, cx| {
                let VolumeDrag(bus, start) = *e.drag(cx);
                if bus == this.bus {
                    let dy = f32::from(this.start_y - e.event.position.y);
                    this.set((f32::from(start) + dy).round().clamp(0., 128.) as u8, cx);
                }
            }))
            .on_click(cx.listener(|this, e: &gpui::ClickEvent, _, cx| {
                if e.click_count() == 2 {
                    this.set(UNITY, cx);
                }
            }))
            .child(dial_face(self.value, color, true))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .whitespace_nowrap()
                    .text_size(px(11.))
                    .line_height(px(13.))
                    .text_color(rgb(rack::MUTED))
                    .child(label)
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(rack::TEXT))
                            .child(db),
                    ),
            )
    }
}

#[derive(Clone, Copy)]
struct PitchDrag(usize);

pub(super) struct Fader {
    deck: usize,
    audio: Option<Rc<Audio>>,
    pub(super) value: Pitch,
    pub(super) key_lock: bool,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    start: (Pixels, Pitch),
}

const CAP: f32 = 14.;

impl Fader {
    pub(super) fn new(deck: usize, audio: Option<Rc<Audio>>) -> Self {
        Self {
            deck,
            audio,
            value: Pitch::default(),
            key_lock: false,
            bounds: Rc::default(),
            start: (px(0.), Pitch::default()),
        }
    }

    pub(super) fn mirror(&mut self, pitch: Pitch, key_lock: bool, cx: &mut Context<Self>) {
        if self.value != pitch || self.key_lock != key_lock {
            self.value = pitch;
            self.key_lock = key_lock;
            cx.notify();
        }
    }

    pub(super) fn set(&mut self, pitch: Pitch, cx: &mut Context<Self>) {
        if pitch != self.value {
            if let Some(audio) = &self.audio {
                audio.set_pitch(self.deck, pitch);
            }
            self.mirror(pitch, self.key_lock, cx);
        }
    }

    #[allow(
        clippy::arithmetic_side_effects,
        clippy::cast_possible_truncation,
        reason = "The fader maps logical pixel travel onto ±800 basis points."
    )]
    fn pointer(&mut self, y: Pixels, fine: bool, down: bool, cx: &mut Context<Self>) {
        let b = self.bounds.get();
        let travel = b.size.height - px(CAP);
        if travel <= px(0.) {
            return;
        }
        let limit = f32::from(Pitch::LIMIT);
        let pitch = if down {
            let at = ((y - b.top() - px(CAP * 0.5)) / travel).clamp(0., 1.);
            let target = (at - 0.5) * 2. * limit;
            let on_cap = (target - f32::from(self.value.basis_points())).abs() * f32::from(travel)
                <= CAP * limit;
            if fine || on_cap {
                self.value
            } else {
                Pitch::new(target.round() as i16)
            }
        } else {
            let delta = (y - self.start.0) / travel * (2. * limit);
            Pitch::new(
                (f32::from(self.start.1.basis_points()) + if fine { delta * 0.1 } else { delta })
                    .round() as i16,
            )
        };
        if down {
            self.start = (y, pitch);
        }
        self.set(pitch, cx);
    }
}

impl Render for Fader {
    #[allow(
        clippy::arithmetic_side_effects,
        reason = "The cap and ticks use the same bounded logical travel as pointer input."
    )]
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let cache = self.bounds.clone();
        let value = self.value;
        let accent = COLORS[self.deck];
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .bg(rgb(rack::BACK))
            .py(px(4.))
            .text_size(px(9.))
            .line_height(px(11.))
            .font_weight(FontWeight::BOLD)
            .text_color(rgb(rack::MUTED))
            .child(
                div()
                    .w_full()
                    .text_center()
                    .text_size(px(8.))
                    .whitespace_nowrap()
                    .child("TEMPO"),
            )
            .child("−")
            .child(
                div()
                    .id("tempo-fader")
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .cursor(CursorStyle::ResizeUpDown)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, e: &gpui::MouseDownEvent, _, cx| {
                            if e.click_count == 2 {
                                this.set(Pitch::default(), cx);
                                this.start = (e.position.y, Pitch::default());
                            } else {
                                this.pointer(e.position.y, e.modifiers.shift, true, cx);
                            }
                        }),
                    )
                    .on_drag(PitchDrag(self.deck), |_, _, _, cx| cx.new(|_| Empty))
                    .on_drag_move(cx.listener(|this, e: &DragMoveEvent<PitchDrag>, _, cx| {
                        if e.drag(cx).0 == this.deck {
                            this.pointer(e.event.position.y, e.event.modifiers.shift, false, cx);
                        }
                    }))
                    .child(
                        canvas(
                            move |b, _, _| cache.set(b),
                            move |b, (), w, _| {
                                let x = b.center().x;
                                let first = b.top() + px(CAP / 2.);
                                let travel = b.size.height - px(CAP);
                                let mut rect = |x, y, width, height, ink| {
                                    w.paint_quad(fill(
                                        Bounds::new(point(x, y), size(width, height)),
                                        rgb(ink),
                                    ))
                                };
                                for n in 0_u8..=16 {
                                    let y = first + travel * (f32::from(n) / 16.);
                                    let half = if n == 8 {
                                        13.
                                    } else if n % 4 == 0 {
                                        10.
                                    } else {
                                        7.
                                    };
                                    rect(
                                        x - px(half),
                                        y,
                                        px(2. * half),
                                        px(1.),
                                        if n == 8 { accent } else { rack::EDGE },
                                    );
                                }
                                rect(x - px(3.), first, px(6.), travel, rack::INK);
                                rect(x - px(3.), first, px(1.), travel, rack::EDGE);
                                let at = 0.5
                                    + f32::from(value.basis_points())
                                        / (2. * f32::from(Pitch::LIMIT));
                                let y = first + travel * at;
                                rect(x - px(11.), y - px(6.), px(22.), px(CAP), rack::INK);
                                rect(x - px(10.), y - px(6.), px(20.), px(12.), TB303.seam);
                                rect(x - px(10.), y - px(6.), px(20.), px(3.), TB303.edge);
                                rect(x - px(10.), y - px(3.), px(20.), px(7.), TB303.body);
                                rect(x - px(10.), y, px(20.), px(2.), rack::INK);
                            },
                        )
                        .size_full(),
                    ),
            )
            .child("+")
            .child(
                div()
                    .id("key-lock")
                    .w(px(28.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .border_1()
                    .border_color(rgb(if self.key_lock { accent } else { rack::EDGE }))
                    .bg(rgb(if self.key_lock { accent } else { rack::INK }))
                    .text_color(rgb(if self.key_lock {
                        rack::INK
                    } else {
                        rack::MUTED
                    }))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.key_lock = !this.key_lock;
                        if let Some(audio) = &this.audio {
                            audio.set_key_lock(this.deck, this.key_lock);
                        }
                        cx.notify();
                    }))
                    .child("KEY")
                    .child("LOCK"),
            )
    }
}

#[allow(
    clippy::arithmetic_side_effects,
    reason = "A 48 dB display window maps the rectified stereo levels to fourteen segments."
)]
pub(super) fn meter(levels: [u16; 2]) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |b, (), w, _| {
            let pitch = b.size.width / 14.;
            for (y, level) in [b.top(), b.top() + px(5.)].into_iter().zip(levels) {
                let level =
                    (1. + (f32::from(level.max(1)) / 32768.).log10() * 20. / 48.).clamp(0., 1.);
                for i in 0_u8..14 {
                    let lit = f32::from(i) + 0.5 <= level * 14.;
                    let color = match (i, lit) {
                        (13, true) => rack::PEAK,
                        (10.., true) => rack::HOT,
                        (_, true) => rack::LIVE,
                        (13, false) => 0x513d38,
                        (10.., false) => 0x4a4637,
                        (_, false) => 0x38423d,
                    };
                    w.paint_quad(fill(
                        Bounds::new(
                            point(b.left() + pitch * f32::from(i), y),
                            size((pitch - px(1.)).max(px(1.)), px(4.)),
                        ),
                        rgb(color),
                    ));
                }
            }
        },
    )
    .w_full()
    .h(px(9.))
}
