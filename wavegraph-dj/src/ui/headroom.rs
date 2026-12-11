//! Hold short audio faults long enough to see them during a set.

use super::{INK, rack};
use crate::audio::Headroom;
use core::{mem, time::Duration};
use gpui::{Context, Render, Role, Window, div, prelude::*, px, rgb};
use std::time::Instant;

const LOW_HOLD: Duration = Duration::from_secs(3);
const DROPOUT_HOLD: Duration = Duration::from_secs(5);

#[derive(Default)]
pub(super) struct HeadroomLight {
    low: Option<Instant>,
    dropout: Option<Instant>,
    visible: Headroom,
}

impl HeadroomLight {
    /// Only invalidate the cached element when its visible color changes.
    pub(super) fn sample(&mut self, event: Headroom, cx: &mut Context<Self>) {
        if self.observe(event, Instant::now()) {
            cx.notify();
        }
    }

    fn observe(&mut self, event: Headroom, now: Instant) -> bool {
        match event {
            Headroom::Clear => {}
            Headroom::Low => self.low = Some(now),
            Headroom::Dropout => self.dropout = Some(now),
        }
        let visible = if self
            .dropout
            .is_some_and(|at| now.duration_since(at) < DROPOUT_HOLD)
        {
            Headroom::Dropout
        } else if self.low.is_some_and(|at| now.duration_since(at) < LOW_HOLD) {
            Headroom::Low
        } else {
            Headroom::Clear
        };
        mem::replace(&mut self.visible, visible) != visible
    }
}

impl Render for HeadroomLight {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (color, label) = match self.visible {
            Headroom::Clear => return div().into_any_element(),
            Headroom::Low => (rack::HOT, "Low audio processing headroom. Dismiss warning"),
            Headroom::Dropout => (rack::PEAK, "Audio dropout. Dismiss warning"),
        };
        div()
            .id("audio-headroom")
            .role(Role::Button)
            .aria_label(label)
            .focusable()
            .tab_stop(true)
            .size_full()
            .flex()
            .justify_center()
            .items_center()
            .border_1()
            .border_color(gpui::transparent_black())
            .focus_visible(|s| s.border_color(rgb(INK)))
            .cursor_pointer()
            .child(div().size(px(14.)).rounded_full().bg(rgb(color)))
            .on_click(cx.listener(|light, _, _, cx| {
                *light = Self::default();
                cx.notify();
            }))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_events_hold_the_dot_and_red_has_priority() {
        let mut light = HeadroomLight::default();
        let start = Instant::now();
        let at = |seconds| {
            start
                .checked_add(Duration::from_secs(seconds))
                .expect("test time")
        };
        assert!(!light.observe(Headroom::Clear, at(0)));
        assert!(light.observe(Headroom::Low, at(0)));
        assert!(!light.observe(Headroom::Low, at(2)));
        assert!(!light.observe(Headroom::Clear, at(3)));
        assert!(light.observe(Headroom::Dropout, at(4)));
        assert!(!light.observe(Headroom::Low, at(8)));
        assert_eq!(light.visible, Headroom::Dropout);
        assert!(light.observe(Headroom::Clear, at(9)));
        assert_eq!(light.visible, Headroom::Low);
        assert!(light.observe(Headroom::Clear, at(11)));
        assert_eq!(light.visible, Headroom::Clear);
    }
}
