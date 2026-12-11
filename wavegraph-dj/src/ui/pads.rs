//! Performance pads and their markers on both waveform views.
use super::{BUTTON, INK, MUTED, PANEL, deck::Deck};
use gpui::{
    Bounds, Context, FontWeight, IntoElement, Pixels, Render, WeakEntity, Window, div, fill, point,
    prelude::*, px, rgb, size,
};

const PAD_COLORS: [u32; 8] = [
    0x82deb3, 0xf8be73, 0x9ab6ff, 0xee95a0, 0xbda0ea, 0x72cfdf, 0xe8d67f, 0xc7dd88,
];
const PAD_LABELS: [&str; 8] = ["A", "B", "C", "D", "E", "F", "G", "H"];

pub(super) struct Pads {
    pub(super) deck: WeakEntity<Deck>,
    pub(super) ready: bool,
    pub(super) mask: u8,
}

impl Render for Pads {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .gap(px(1.))
            .size_full()
            .children((0_u8..8).map(|slot| {
                let i = usize::from(slot);
                let occupied = self.mask & (1 << slot) != 0;
                let deck = self.deck.clone();
                div()
                    .id(("hot-cue", i))
                    .role(gpui::Role::Button)
                    .aria_label(format!(
                        "{} hot cue {}",
                        if occupied { "Play" } else { "Set" },
                        PAD_LABELS[i]
                    ))
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .bg(rgb(if occupied { PAD_COLORS[i] } else { BUTTON }))
                    .text_color(rgb(if occupied { PANEL } else { MUTED }))
                    .child(PAD_LABELS[i])
                    .when(self.ready, |el| {
                        el.cursor_pointer()
                            .focusable()
                            .tab_stop(true)
                            .focus_visible(|s| s.border_1().border_color(rgb(INK)))
                            .hover(|s| s.opacity(0.82))
                            .on_click(move |event, _, cx| {
                                let _ = deck.update(cx, |deck, cx| {
                                    deck.hot_cue(slot, event.modifiers().shift, cx)
                                });
                            })
                    })
            }))
    }
}

pub(super) fn paint_markers(
    bounds: Bounds<Pixels>,
    cues: [Option<usize>; 8],
    x: impl Fn(usize) -> Option<Pixels>,
    window: &mut Window,
) {
    marker_rects(bounds, cues, x, |rect, color| {
        window.paint_quad(fill(rect, rgb(color)))
    });
}

#[allow(
    clippy::arithmetic_side_effects,
    reason = "Cue flags are clipped to the visible waveform."
)]
pub(super) fn marker_rects(
    bounds: Bounds<Pixels>,
    cues: [Option<usize>; 8],
    x: impl Fn(usize) -> Option<Pixels>,
    mut draw: impl FnMut(Bounds<Pixels>, u32),
) {
    // The first-transient flag occupies the bottom three pixels at the same position.
    let bottom = bounds.bottom() - px(4.);
    for (slot, cue) in cues.into_iter().enumerate() {
        if let Some(left) = cue.and_then(&x) {
            let ink = PAD_COLORS[slot];
            let left = left.clamp(bounds.left(), (bounds.right() - px(2.)).max(bounds.left()));
            draw(
                Bounds::new(point(left, bottom - px(10.)), size(px(2.), px(10.))),
                ink,
            );
            let flag = left.min((bounds.right() - px(5.)).max(bounds.left()));
            draw(
                Bounds::new(point(flag, bottom - px(3.)), size(px(5.), px(3.))),
                ink,
            );
        }
    }
}
