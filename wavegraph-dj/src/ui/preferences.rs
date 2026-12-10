//! The full-window Preferences page.

use super::{BUTTON, DjApp, INK, LINE, LibraryStatus, MUTED, PANEL, button, rack};
use crate::preferences::{Change, KeyNotation};
use gpui::{Context, Div, FontWeight, Role, Stateful, Window, div, prelude::*, px, rgb};

impl DjApp {
    pub(super) fn toggle_preferences(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.header
            .update(cx, |header, cx| header.toggle_preferences(window, cx));
    }

    pub(super) fn preferences_page(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        // A controller can still load and cue tracks with the rack offscreen.
        for deck in self.performance.read(cx).decks.clone() {
            if deck.update(cx, |deck, cx| deck.poll_media(cx)) {
                window.request_animation_frame();
            }
        }
        let settings = self.settings.read(cx);
        let notation = settings.values.key_notation;
        let folder = settings.values.library_folder().map_or_else(
            || "No folder selected".to_owned(),
            |path| path.display().to_string(),
        );
        let folder_button = preference_button("preferences-folder", "Choose folder", BUTTON)
            .on_click(cx.listener(|app, _, _, cx| {
                app.library
                    .update(cx, |library, cx| library.choose_folder(cx))
            }));
        let choices = [
            ("key-camelot", "Camelot (8A)", KeyNotation::Camelot),
            (
                "key-traditional",
                "Traditional (Am)",
                KeyNotation::Traditional,
            ),
        ]
        .map(|(id, label, choice)| {
            let selected = notation == choice;
            preference_button(id, label, if selected { rack::LEVEL } else { BUTTON })
                .role(Role::RadioButton)
                .aria_toggled(selected.into())
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.settings.update(cx, |settings, cx| {
                        settings.change(Change::KeyNotation(choice), cx)
                    });
                }))
        });
        let library = self.library.read(cx);
        let notice = match &library.library_status {
            LibraryStatus::Reading(text) => Some((text, MUTED)),
            LibraryStatus::Failed(text) => Some((text, rack::HOT)),
            _ => None,
        };
        div()
            .id("preferences-page")
            .flex()
            .flex_col()
            .items_center()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .px_6()
            .py_6()
            .child(
                div()
                    .w_full()
                    .max_w(px(720.))
                    .flex()
                    .flex_col()
                    .flex_shrink_0()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .pb_4()
                            .child(
                                div()
                                    .text_size(px(28.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("Preferences"),
                            )
                            .child(
                                preference_button("close-preferences", "Done", BUTTON).on_click(
                                    cx.listener(|app, _, window, cx| {
                                        app.toggle_preferences(window, cx)
                                    }),
                                ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .bg(rgb(PANEL))
                            .px_4()
                            .py_3()
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("Library folder"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_3()
                                    .child(
                                        div()
                                            .min_w_0()
                                            .flex_1()
                                            .text_sm()
                                            .text_color(rgb(MUTED))
                                            .truncate()
                                            .text_ellipsis_middle()
                                            .child(folder),
                                    )
                                    .child(folder_button),
                            )
                            .when_some(notice, |row, (text, color)| {
                                row.child(
                                    div().text_sm().text_color(rgb(color)).child(text.clone()),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .bg(rgb(PANEL))
                            .border_t_1()
                            .border_color(rgb(LINE))
                            .px_4()
                            .py_4()
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("Key notation"),
                            )
                            .child(
                                div()
                                    .id("key-notation")
                                    .role(Role::RadioGroup)
                                    .aria_label("Key notation")
                                    .flex()
                                    .gap(px(2.))
                                    .children(choices),
                            ),
                    )
                    .when_some(settings.error.as_ref(), |page, error| {
                        page.child(
                            div()
                                .pt_3()
                                .text_sm()
                                .text_color(rgb(rack::HOT))
                                .child(error.clone()),
                        )
                    }),
            )
    }
}

fn preference_button(id: &'static str, label: &'static str, bg: u32) -> Stateful<Div> {
    button(id, label, bg, true)
        .role(Role::Button)
        .focusable()
        .tab_stop(true)
        .border_1()
        .border_color(rgb(bg))
        .focus_visible(|s| s.border_color(rgb(INK)))
}
