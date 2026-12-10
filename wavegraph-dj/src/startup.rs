//! Display the shared boot artwork while the DJ's audio and analysis workers start.

use crate::{
    analysis::AnalysisPool,
    audio::Audio,
    ui::{DjApp, titlebar_drag_region},
};
use alloc::sync::Arc;
use gpui::{Context, ObjectFit, RenderImage, Window, div, img, prelude::*, px, rgb};
use image::{Frame, RgbaImage};
use std::path::PathBuf;
use wavegraph_ui::{
    palette::rack,
    splash::{Artwork, MIN_VISIBLE},
};

pub(super) struct Startup {
    art: Arc<RenderImage>,
}

impl Startup {
    pub(super) fn new(path: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let art = Artwork::baked(if window.scale_factor() > 1. {
            include_bytes!(concat!(env!("OUT_DIR"), "/splash-2x.rle"))
        } else {
            include_bytes!(concat!(env!("OUT_DIR"), "/splash.rle"))
        });
        let (width, height) = art.dimensions();
        let pixels = art
            .runs()
            .flat_map(|(count, [r, g, b])| core::iter::repeat_n([b, g, r, 255], count).flatten())
            .collect();
        let bitmap = RgbaImage::from_raw(width.into(), height.into(), pixels)
            .expect("baked splash dimensions");
        window.on_next_frame(move |window, cx| {
            let timer = cx.background_executor().timer(MIN_VISIBLE);
            let setup = cx.background_spawn(async {
                (
                    Audio::open().map_err(|e| e.to_string()),
                    AnalysisPool::new().ok(),
                )
            });
            window
                .spawn(cx, async move |cx| {
                    let (audio, pool) = setup.await;
                    timer.await;
                    let _ = cx.update(|window, cx| {
                        window.replace_root(cx, |_, cx| DjApp::new(audio, pool, path, cx));
                    });
                })
                .detach();
        });
        cx.on_release(|splash, cx| cx.drop_image(splash.art.clone(), None))
            .detach();
        Self {
            art: Arc::new(RenderImage::new([Frame::new(bitmap)])),
        }
    }
}

impl Render for Startup {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgb(rack::INK))
            .child(
                img(self.art.clone())
                    .w(px(560.))
                    .h(px(260.))
                    .object_fit(ObjectFit::Contain),
            )
            .children(titlebar_drag_region(window))
    }
}
