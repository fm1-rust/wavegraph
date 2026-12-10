//! One retained mixer faceplate per deck, independent of waveform updates.
use alloc::rc::Rc;
use core::f32::consts::PI;

use gpui::{
    Context, CursorStyle, Div, DragMoveEvent, Empty, FontWeight, IntoElement, MouseButton,
    PathBuilder, Pixels, Render, SharedString, Stateful, Window, canvas, div, fill, point,
    prelude::*, px, rgb,
};
use wavegraph_ui::palette::rack::{BACK, DELAY, EDGE, EQ, INK, LEVEL, MUTED, PLATE, REVERB, TEXT};

use super::deck::COLORS;
use crate::{
    analysis::BeatTiming,
    audio::Audio,
    fx::{BeatEffect, FxSettings},
};

const ROW_HEIGHT: f32 = 39.;
pub(super) const HEIGHT: f32 = 2. * ROW_HEIGHT + 1.;

#[derive(Clone, Copy)]
enum Dial {
    Filter,
    Reverb,
    Depth,
}

impl Dial {
    fn name(self) -> &'static str {
        match self {
            Self::Filter => "Filter",
            Self::Reverb => "Reverb",
            Self::Depth => "Depth",
        }
    }

    fn value(self, fx: FxSettings) -> u8 {
        match self {
            Self::Filter => 64_u8.saturating_add_signed(fx.filter),
            Self::Reverb => fx.reverb,
            Self::Depth => fx.depth,
        }
    }

    #[allow(
        clippy::arithmetic_side_effects,
        reason = "A dial position in 0..=128 maps to a filter setting in -64..=64."
    )]
    fn set(self, fx: &mut FxSettings, value: u8) {
        match self {
            Self::Filter => fx.filter = i8::try_from(i16::from(value) - 64).expect("dial range"),
            Self::Reverb => fx.reverb = value,
            Self::Depth => fx.depth = value,
        }
    }

    #[allow(
        clippy::arithmetic_side_effects,
        reason = "The largest scaled percentage is 128 × 100 + 64, which fits u16."
    )]
    fn readout(self, fx: FxSettings) -> String {
        match self {
            Self::Filter if fx.filter == 0 => "Open".into(),
            Self::Filter => format!(
                "{} {}%",
                if fx.filter < 0 { "LP" } else { "HP" },
                (u16::from(fx.filter.unsigned_abs()) * 100 + 32) / 64
            ),
            _ => format!("{}%", (u16::from(self.value(fx)) * 100 + 64) / 128),
        }
    }
}

#[derive(Clone, Copy)]
struct DialDrag {
    deck: usize,
    dial: Dial,
    value: u8,
}

pub(super) struct Effects {
    index: usize,
    audio: Option<Rc<Audio>>,
    fx: FxSettings,
    clock: Clock,
    drag_y: Pixels,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Clock {
    Detecting,
    TempoOnly { complete: bool },
    Ready,
    Unavailable,
}

impl Effects {
    pub(super) fn new(index: usize, audio: Option<Rc<Audio>>) -> Self {
        Self {
            index,
            audio,
            fx: FxSettings::default(),
            clock: Clock::Unavailable,
            drag_y: px(0.),
        }
    }

    pub(super) fn set_tempo(
        &mut self,
        tempo: Option<BeatTiming>,
        complete: bool,
        cx: &mut Context<Self>,
    ) {
        let clock = match (tempo, complete) {
            (Some(t), _) if t.first_transient.is_some() => Clock::Ready,
            (Some(_), complete) => Clock::TempoOnly { complete },
            (None, true) => Clock::Unavailable,
            (None, false) => Clock::Detecting,
        };
        if clock != self.clock {
            self.clock = clock;
            cx.notify();
        }
    }

    fn changed(&self, cx: &mut Context<Self>) {
        if let Some(audio) = &self.audio {
            audio.set_fx(self.index, self.fx);
        }
        cx.notify();
    }

    #[allow(
        clippy::arithmetic_side_effects,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "Vertical pointer travel is clamped and rounded to the dial's 129 detents."
    )]
    fn drag(&mut self, event: &DragMoveEvent<DialDrag>, cx: &mut Context<Self>) {
        let drag = *event.drag(cx);
        if drag.deck == self.index {
            let delta = f32::from(self.drag_y - event.event.position.y);
            let value = (f32::from(drag.value) + delta).round().clamp(0., 128.) as u8;
            if value != drag.dial.value(self.fx) {
                drag.dial.set(&mut self.fx, value);
                self.changed(cx);
            }
        }
    }

    fn dial(&self, dial: Dial, accent: u32, wide: bool, cx: &Context<Self>) -> Stateful<Div> {
        let value = dial.value(self.fx);
        div()
            .id(dial.name())
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .items_center()
            .gap(px(5.))
            .cursor(CursorStyle::ResizeUpDown)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &gpui::MouseDownEvent, _, _| {
                    this.drag_y = event.position.y;
                }),
            )
            .on_drag(
                DialDrag {
                    deck: self.index,
                    dial,
                    value,
                },
                |_, _, _, cx| cx.new(|_| Empty),
            )
            .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                if event.click_count() == 2 {
                    dial.set(&mut this.fx, dial.value(FxSettings::default()));
                    this.changed(cx);
                }
            }))
            .child(dial_face(value, accent, wide))
            .child(
                div()
                    .min_w_0()
                    .line_height(px(if wide { 15. } else { 13. }))
                    .child(div().text_color(rgb(MUTED)).child(dial.name()))
                    .child(
                        div()
                            .whitespace_nowrap()
                            .text_color(rgb(TEXT))
                            .child(dial.readout(self.fx)),
                    ),
            )
    }

    #[allow(
        clippy::arithmetic_side_effects,
        reason = "The selector wraps over three choices."
    )]
    fn selector(&self, wide: bool, accent: u32, cx: &Context<Self>) -> Div {
        let choices = [
            (BeatEffect::Echo, "Echo"),
            (BeatEffect::Flanger, "Flanger"),
            (BeatEffect::Slicer, "Slicer"),
        ];
        let mut group = div().flex().gap(px(1.)).flex_shrink_0();
        for (i, (effect, name)) in choices.iter().copied().enumerate() {
            let active = self.fx.beat == effect;
            if wide || active {
                let next = if wide {
                    effect
                } else {
                    choices[(i + 1) % choices.len()].0
                };
                let label: SharedString = if wide {
                    name.into()
                } else {
                    format!("{name} ›").into()
                };
                group = group.child(
                    key(name, label, active, accent)
                        .when(wide, |el| el.px(px(7.)))
                        .when(!wide, |el| el.w(px(55.)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.fx.beat = next;
                            this.changed(cx);
                        })),
                );
            }
        }
        group
    }

    fn division(&self, wide: bool, cx: &Context<Self>) -> Div {
        let arrow = |delta, name, label: &'static str| {
            key(name, label, false, LEVEL)
                .px_0()
                .w(px(if wide { 23. } else { 18. }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.fx.division = this.fx.division.turn(delta);
                    this.changed(cx);
                }))
        };
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .child(arrow(-1, "shorter", "‹"))
            .child(
                div()
                    .w(px(if wide { 36. } else { 29. }))
                    .text_center()
                    .text_size(px(if wide { 12. } else { 10. }))
                    .line_height(px(if wide { 14. } else { 12. }))
                    .child(div().text_color(rgb(MUTED)).child("Beats"))
                    .child(div().text_color(rgb(TEXT)).child(self.fx.division.label())),
            )
            .child(arrow(1, "longer", "›"))
    }
}

#[allow(
    clippy::arithmetic_side_effects,
    reason = "Bounded dial positions are mapped to a 270-degree sweep in logical pixels."
)]
pub(super) fn dial_face(value: u8, accent: u32, wide: bool) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            let radius = bounds.size.width * 0.5;
            window.paint_quad(
                fill(bounds, rgb(BACK))
                    .corner_radii(radius)
                    .border_widths(px(1.5))
                    .border_color(rgb(EDGE)),
            );
            let center = bounds.center();
            let (dy, dx) = (PI * (0.75 + 1.5 * f32::from(value) / 128.)).sin_cos();
            let at = |distance: f32| {
                point(
                    center.x + radius * (distance * dx),
                    center.y + radius * (distance * dy),
                )
            };
            let mut path = PathBuilder::stroke(px(2.));
            path.move_to(at(0.19));
            path.line_to(at(0.8));
            if let Ok(path) = path.build() {
                window.paint_path(path, rgb(accent));
            }
        },
    )
    .size(px(if wide { 28. } else { 23. }))
    .flex_shrink_0()
}

fn key(
    id: &'static str,
    label: impl Into<SharedString>,
    active: bool,
    accent: u32,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .h(px(27.))
        .px(px(5.))
        .font_weight(FontWeight::SEMIBOLD)
        .bg(rgb(if active { accent } else { EDGE }))
        .text_color(rgb(if active { INK } else { TEXT }))
        .cursor_pointer()
        .hover(|s| s.opacity(0.82))
        .child(label.into())
}

fn row(label: &'static str, index: usize, wide: bool, show_deck: bool) -> Div {
    div()
        .w_full()
        .h(px(ROW_HEIGHT))
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(6.))
        .px(px(6.))
        .bg(rgb(PLATE))
        .child(
            div()
                .w(px(if wide { 80. } else { 62. }))
                .flex_shrink_0()
                .text_size(px(if wide { 12. } else { 10. }))
                .line_height(px(if wide { 14. } else { 12. }))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(TEXT))
                .border_l_2()
                .border_color(rgb(COLORS[index]))
                .pl(px(4.))
                .when(show_deck, |el| {
                    el.child(
                        div()
                            .text_color(rgb(COLORS[index]))
                            .text_size(px(10.))
                            .child(["DECK A", "DECK B"][index]),
                    )
                })
                .child(div().whitespace_nowrap().child(label)),
        )
}

impl Render for Effects {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Two 500 px faceplates fit the direct effect keys and full-size knobs.
        let wide = window.viewport_size().width >= px(1004.);
        let accent = if self.fx.beat == BeatEffect::Echo {
            DELAY
        } else {
            EQ
        };
        let (switch, lamp) = match (self.clock, self.fx.beat) {
            (Clock::Ready, _) | (Clock::TempoOnly { .. }, BeatEffect::Echo) => ("ON", LEVEL),
            (Clock::Detecting, _) => ("WAIT BPM", EQ),
            (Clock::Unavailable, _) => ("NO BPM", EQ),
            (Clock::TempoOnly { complete: false }, _) => ("SYNC…", EQ),
            (Clock::TempoOnly { complete: true }, _) => ("NO SYNC", EQ),
        };
        div()
            .id(("deck-fx", self.index))
            .w_full()
            .text_size(px(if wide { 13. } else { 11. }))
            .flex()
            .flex_col()
            .gap(px(1.))
            .bg(rgb(BACK))
            .on_drag_move(
                cx.listener(|this, event: &DragMoveEvent<DialDrag>, _, cx| this.drag(event, cx)),
            )
            .child(
                row("CHANNEL FX", self.index, wide, true)
                    .child(self.dial(Dial::Filter, EQ, wide, cx))
                    .child(self.dial(Dial::Reverb, REVERB, wide, cx)),
            )
            .child(
                row("BEAT FX", self.index, wide, false)
                    .child(self.selector(wide, accent, cx))
                    .child(self.division(wide, cx))
                    .child(self.dial(Dial::Depth, accent, wide, cx))
                    .child(
                        key(
                            "enable",
                            if self.fx.enabled { switch } else { "OFF" },
                            self.fx.enabled,
                            lamp,
                        )
                        .w(px(if wide { 68. } else { 56. }))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.fx.enabled = !this.fx.enabled;
                            this.changed(cx);
                        })),
                    ),
            )
    }
}
