//! Performance waveforms share a time axis relative to each deck's transport.

use alloc::rc::Rc;
use core::ops::Range;

use gpui::{
    Bounds, ContentMask, Div, FontWeight, IntoElement, Path, Pixels, Window, canvas, div, fill,
    point, prelude::*, px, relative, rgb, size,
};

use super::{INK, MUTED, deck::COLORS, envelope::Envelope};
use crate::media::DETAIL_FRAMES;

const HALF_WINDOW: usize = wavegraph::SAMPLE_RATE as usize * 2;

pub(super) struct Lane {
    pub(super) peaks: Rc<[(i16, i16)]>,
    pub(super) frame: usize,
    pub(super) frames: usize,
}

impl Lane {
    fn visible(&self) -> Range<usize> {
        self.frame.saturating_sub(HALF_WINDOW)
            ..self.frame.saturating_add(HALF_WINDOW).min(self.frames)
    }

    // Subtract on the frame clock before converting to logical pixels. Even the
    // two neighboring columns just outside the viewport keep subpixel precision.
    #[allow(
        clippy::cast_precision_loss,
        reason = "The distance is bounded by the four-second viewport and its neighboring columns."
    )]
    fn fraction(&self, frame: usize) -> f32 {
        let distance = frame.abs_diff(self.frame) as f32 / (HALF_WINDOW * 2) as f32;
        if frame >= self.frame {
            0.5 + distance
        } else {
            0.5 - distance
        }
    }

    #[allow(
        clippy::arithmetic_side_effects,
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        clippy::cast_sign_loss,
        reason = "Positive device pixels and fixed-size peak bins cover a bounded four-second window."
    )]
    fn envelope(&self, bounds: Bounds<Pixels>, scale_factor: f32) -> Option<Path> {
        let visible = self.visible();
        let width = f32::from(bounds.size.width) * scale_factor;
        if visible.is_empty() || width < 1. {
            return None;
        }

        // Anchor peak groups to the track and include a neighbor on either side.
        // Clipping their slopes gives continuous movement across viewport edges.
        let bins_per_column = ((HALF_WINDOW * 2) as f32 / (DETAIL_FRAMES as f32 * width))
            .ceil()
            .max(1.) as usize;
        let frames_per_column = bins_per_column * DETAIL_FRAMES;
        let first = (visible.start / frames_per_column).saturating_sub(1) * bins_per_column;
        let end =
            ((visible.end.div_ceil(frames_per_column) + 1) * bins_per_column).min(self.peaks.len());
        let amplitude = f32::from(bounds.size.height) * 0.46 / 32768.;
        let x = |frame| bounds.left() + bounds.size.width * self.fraction(frame);
        let mut envelope = Envelope::new();
        for (column, bins) in self.peaks[first..end].chunks(bins_per_column).enumerate() {
            let (lo, hi) = bins
                .iter()
                .copied()
                .fold((0, 0), |(lo, hi), (l, h)| (lo.min(l), hi.max(h)));
            let top = bounds.center().y - px(f32::from(hi) * amplitude);
            let bottom = bounds.center().y - px(f32::from(lo) * amplitude);
            let start_frame = (first + column * bins_per_column) * DETAIL_FRAMES;
            let end_frame = (start_frame + bins.len() * DETAIL_FRAMES).min(self.frames);
            if start_frame == 0 {
                envelope.push(x(0), top, bottom);
            }
            envelope.push(x(start_frame.midpoint(end_frame)), top, bottom);
            if end_frame == self.frames {
                envelope.push(x(end_frame), top, bottom);
            }
        }
        envelope.finish()
    }

    fn paint(&self, bounds: Bounds<Pixels>, color: u32, window: &mut Window) {
        if let Some(path) = self.envelope(bounds, window.scale_factor()) {
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                window.paint_path(path, rgb(color));
            });
        }
    }
}

fn label(text: &'static str, color: u32) -> Div {
    div()
        .w(relative(0.25))
        .text_center()
        .text_color(rgb(color))
        .child(text)
}

#[allow(
    clippy::arithmetic_side_effects,
    reason = "The two lanes divide a fixed positive canvas height."
)]
pub(super) fn waveforms(lanes: [Lane; 2], viewport_height: Pixels) -> impl IntoElement {
    // Leave room for the library on a small laptop and use more of a tall
    // window for reading transients. Both lanes always get the same height.
    let lane_height = (viewport_height * 0.15 - px(20.)).clamp(px(52.), px(112.));
    div()
        .w_full()
        .flex_shrink_0()
        .bg(rgb(0x11191f))
        .child(
            div()
                .h(px(16.))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(10.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(label("−1 s", MUTED))
                .child(label("NOW", INK))
                .child(label("+1 s", MUTED)),
        )
        .child(
            div()
                .relative()
                .h(lane_height * 2.)
                .child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, (), window, _| {
                            let height = bounds.size.height * 0.5;
                            for (i, lane) in lanes.iter().enumerate() {
                                let top = if i == 0 {
                                    bounds.top()
                                } else {
                                    bounds.top() + height
                                };
                                let lane_bounds = Bounds::new(
                                    point(bounds.left(), top),
                                    size(bounds.size.width, height),
                                );
                                window.paint_quad(fill(
                                    lane_bounds,
                                    rgb(if i == 0 { 0x152429 } else { 0x241f1f }),
                                ));
                                for tick in 1_u8..8 {
                                    let x =
                                        bounds.left() + bounds.size.width * (f32::from(tick) / 8.);
                                    window.paint_quad(fill(
                                        Bounds::new(point(x, top), size(px(1.), height)),
                                        rgb(if tick % 2 == 0 { 0x39434a } else { 0x2c3339 }),
                                    ));
                                }
                                window.paint_quad(fill(
                                    Bounds::new(
                                        point(bounds.left(), lane_bounds.center().y),
                                        size(bounds.size.width, px(1.)),
                                    ),
                                    rgb(0x465058),
                                ));
                                lane.paint(lane_bounds, COLORS[i], window);
                            }
                            window.paint_quad(fill(
                                Bounds::new(
                                    point(bounds.center().x - px(1.), bounds.top()),
                                    size(px(2.), bounds.size.height),
                                ),
                                rgb(INK),
                            ));
                        },
                    )
                    .size_full(),
                )
                .children(["A", "B"].into_iter().enumerate().map(|(i, name)| {
                    div()
                        .absolute()
                        .left(px(6.))
                        .top(if i == 0 { px(3.) } else { lane_height + px(3.) })
                        .px_1()
                        .text_size(px(11.))
                        .font_weight(FontWeight::BOLD)
                        .bg(rgb(0x11191f))
                        .text_color(rgb(COLORS[i]))
                        .child(name)
                })),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lane(frame: usize, frames: usize) -> Lane {
        Lane {
            peaks: Rc::default(),
            frame,
            frames,
        }
    }

    #[test]
    fn a_transient_the_same_time_ahead_lines_up_on_different_length_tracks() {
        let rate = wavegraph::SAMPLE_RATE as usize;
        let a = lane(13 * rate, 30 * rate);
        let b = lane(39 * rate, 120 * rate);
        assert_eq!(a.fraction(a.frame), 0.5);
        assert_eq!(b.fraction(b.frame), 0.5);
        assert_eq!(a.fraction(a.frame + rate), 0.75);
        assert_eq!(b.fraction(b.frame + rate), 0.75);
    }

    #[test]
    fn short_tracks_keep_the_empty_space_before_start_and_after_end() {
        let rate = wavegraph::SAMPLE_RATE as usize;
        let start = lane(0, rate);
        assert_eq!(start.visible(), 0..rate);
        assert_eq!(start.fraction(0), 0.5);
        assert_eq!(start.fraction(rate), 0.75);
        let end = lane(rate, rate);
        assert_eq!(end.visible(), 0..rate);
        assert_eq!(end.fraction(0), 0.25);
        assert_eq!(end.fraction(rate), 0.5);
        assert!(lane(0, 0).visible().is_empty());
    }
}
