//! Retain the title artwork and controls across playback frames.

use super::{HeadroomLight, INK, LINE, PANEL, Volume, WORDMARK_WIDTH, rack};
use gpui::{
    Context, Entity, FocusHandle, Render, Role, StyleRefinement, Window, div, prelude::*, px, rgb,
    svg,
};
use wavegraph_ui::palette;

pub(super) struct Header {
    master: Entity<Volume>,
    headroom: Entity<HeadroomLight>,
    gear_focus: FocusHandle,
    pub(super) preferences_open: bool,
}

impl Header {
    pub(super) fn new(
        master: Entity<Volume>,
        headroom: Entity<HeadroomLight>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            master,
            headroom,
            gear_focus: cx.focus_handle(),
            preferences_open: false,
        }
    }

    pub(super) fn toggle_preferences(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.preferences_open = !self.preferences_open;
        self.gear_focus.focus(window, cx);
        cx.notify();
    }
}

impl Render for Header {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let gear = div()
            .id("preferences")
            .role(Role::Button)
            .aria_label("Preferences")
            .aria_expanded(self.preferences_open)
            .track_focus(&self.gear_focus)
            .tab_stop(true)
            .flex()
            .items_center()
            .justify_center()
            .size(px(32.))
            .border_1()
            .border_color(rgb(if self.preferences_open {
                rack::LEVEL
            } else {
                LINE
            }))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(PANEL)))
            .focus_visible(|s| s.border_color(rgb(INK)))
            .child(
                svg()
                    .data(include_bytes!("../../assets/icon/preferences.svg"))
                    .size(px(19.))
                    .text_color(rgb(if self.preferences_open {
                        rack::LEVEL
                    } else {
                        INK
                    })),
            )
            .on_click(cx.listener(|header, _, window, cx| header.toggle_preferences(window, cx)));
        div()
            .size_full()
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .child(
                svg()
                    .data(include_bytes!(concat!(env!("OUT_DIR"), "/wordmark.svg")))
                    .w(px(WORDMARK_WIDTH))
                    .h(px(26.))
                    .text_color(rgb(palette::WORDMARK)),
            )
            .child(
                div()
                    .absolute()
                    .right_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .occlude()
                    .child(
                        self.headroom
                            .clone()
                            .cached(StyleRefinement::default().w(px(24.)).h(px(32.))),
                    )
                    .child(
                        self.master
                            .clone()
                            .cached(StyleRefinement::default().w(px(93.)).h(px(36.))),
                    )
                    .child(gear),
            )
    }
}
