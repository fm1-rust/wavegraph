//! Retain the deck readouts until a displayed value changes.

use crate::{audio::Pitch, loader::Load};
use gpui::{Context, Div, FontWeight, Render, Window, div, prelude::*, px, rgb};
use wavegraph_media::key::Key;
use wavegraph_ui::palette::rack;

#[derive(Clone, Copy, Default, Eq, PartialEq)]
pub(super) struct Readouts {
    color: u32,
    bpm: Option<u32>,
    key: Option<Key>,
    pitch: Pitch,
    elapsed: Option<usize>,
    remaining: Option<usize>,
    estimated: bool,
}

impl Readouts {
    pub(super) fn snapshot(
        color: u32,
        load: Option<&Load>,
        key: Option<Key>,
        pitch: Pitch,
        frame: usize,
        total: usize,
    ) -> Self {
        const RATE: usize = wavegraph::SAMPLE_RATE as usize;
        let complete = load.is_some_and(|l| l.media.clip().is_complete());
        let known = complete || load.is_some_and(|l| l.media.estimated_frames().is_some());
        let bpm = load
            .and_then(|l| l.tempo()?.snapshot().0)
            .map(|t| pitch.bpm_tenths(t.bpm.get()));
        Self {
            color,
            pitch,
            bpm,
            key,
            elapsed: load.map(|_| frame / RATE),
            remaining: known.then(|| {
                pitch
                    .output_frames(total.saturating_sub(frame))
                    .div_ceil(RATE)
            }),
            estimated: known && !complete,
        }
    }
}

fn clock(seconds: Option<usize>) -> String {
    seconds.map_or_else(|| "–:––".into(), |s| format!("{}:{:02}", s / 60, s % 60))
}

fn field(label: impl IntoElement, value: String, size: f32, color: u32) -> Div {
    let size = if value.len() > 6 { size.min(17.) } else { size };
    div()
        .min_w_0()
        .flex_1()
        .flex()
        .flex_col()
        .px(px(4.))
        .overflow_hidden()
        .child(
            div()
                .text_color(rgb(rack::MUTED))
                .text_size(px(9.))
                .line_height(px(11.))
                .font_weight(FontWeight::BOLD)
                .child(label),
        )
        .child(
            div()
                .whitespace_nowrap()
                .text_size(px(size))
                .line_height(px(size + 1.))
                .text_color(rgb(color))
                .font_weight(FontWeight::BOLD)
                .child(value),
        )
}

impl Render for Readouts {
    #[allow(
        clippy::arithmetic_side_effects,
        reason = "Signed hundredths are bounded by the fader."
    )]
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let wide = window.viewport_size().width >= px(960.);
        let size = if wide { 28. } else { 19. };
        let bpm = self
            .bpm
            .map_or_else(|| "––.–".into(), |t| format!("{}.{}", t / 10, t % 10));
        let pitch = f32::from(self.pitch.basis_points()) / 100.;
        let bpm_label =
            div()
                .flex()
                .items_center()
                .child("BPM")
                .when_some(self.key, |header, key| {
                    header
                        .gap(px(if wide { 6. } else { 2. }))
                        .child("KEY")
                        .child(
                            div()
                                .text_size(px(if wide { 11. } else { 10. }))
                                .text_color(rgb(rack::TEXT))
                                .child(key.camelot()),
                        )
                });
        let row = || div().w_full().flex().min_w_0();
        div()
            .size_full()
            .flex()
            .flex_col()
            .justify_center()
            .gap(px(4.))
            .bg(rgb(rack::INK))
            .child(
                row()
                    .child(field(bpm_label, bpm, size, self.color))
                    .child(field(
                        "PITCH",
                        format!("{pitch:+.2}%"),
                        if wide { 22. } else { 16. },
                        self.color,
                    )),
            )
            .child(
                row()
                    .child(field("ELAPSED", clock(self.elapsed), size, rack::TEXT))
                    .child(field(
                        if self.estimated {
                            "REMAIN ≈"
                        } else {
                            "REMAIN"
                        },
                        clock(self.remaining),
                        size,
                        rack::TEXT,
                    )),
            )
    }
}
