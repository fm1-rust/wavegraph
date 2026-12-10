//! Keep the splash on screen while the decks and their workers start.

use crate::{analysis::AnalysisPool, audio::Audio, preferences, ui::DjApp};
use alloc::sync::Arc;
use futures_channel::oneshot;
use gpui::{
    AnyWindowHandle, App, AsyncApp, Context, ObjectFit, RenderImage, Window, WindowBounds,
    WindowDecorations, WindowKind, WindowOptions, img, prelude::*, px, size,
};
use image::{Frame, RgbaImage};
use std::path::PathBuf;
use wavegraph_ui::splash::{Artwork, MIN_VISIBLE};

const ART: Artwork<'_> = Artwork::baked(include_bytes!(concat!(env!("OUT_DIR"), "/splash.rle")));
const ART_2X: Artwork<'_> =
    Artwork::baked(include_bytes!(concat!(env!("OUT_DIR"), "/splash-2x.rle")));

pub(super) fn open(path: Option<PathBuf>, deck_options: WindowOptions, cx: &mut App) {
    let open = cx.open_window(Splash::window_options(cx), |window, cx| {
        cx.new(|cx| Splash::new(window, cx))
    });
    cx.spawn(async move |cx| {
        let splash = match open.await {
            Ok(window) => Some(window),
            Err(error) => {
                tracing::warn!(%error, "could not open the WaveGraph DJ splash");
                None
            }
        };
        cx.update(|cx| cx.activate(true));
        let setup = cx.background_spawn(async {
            (
                Audio::open().map_err(|e| e.to_string()),
                AnalysisPool::new().ok(),
                preferences::load(),
            )
        });
        let mut minimum = if let Some(splash) = splash {
            if !first_frame(splash.into(), cx).await {
                return;
            }
            Some(cx.background_executor().timer(MIN_VISIBLE))
        } else {
            None
        };
        let (audio, pool, preferences) = setup.await;
        let decks = cx.new(|cx| DjApp::new(audio, pool, path, preferences, cx));

        // GPUI can prepare a hidden native window on macOS and Windows.
        // X11 and Wayland map it on creation, so prepare the view and open it at reveal.
        let hidden = splash.is_some() && cfg!(any(target_os = "macos", target_os = "windows"));
        if !hidden && let Some(timer) = minimum.take() {
            timer.await;
        }
        let options = WindowOptions {
            show: !hidden,
            focus: !hidden,
            ..deck_options
        };
        let deck_window = cx.open_window(options, move |window, _| {
            window.set_window_title("WaveGraph DJ");
            decks
        });
        let deck_window = match deck_window.await {
            Ok(window) => window,
            Err(error) => {
                tracing::error!(%error, "could not open the WaveGraph DJ window");
                cx.update(|cx| cx.quit());
                return;
            }
        };
        if let Some(timer) = minimum {
            timer.await;
            let _ = deck_window.update(cx, |_, window, _| window.activate_window());
        }
        if let Some(splash) = splash {
            first_frame(deck_window.into(), cx).await;
            let _ = splash.update(cx, |_, window, _| window.remove_window());
        }
    })
    .detach();
}

// GPUI runs frame callbacks before submitting the frame. The waiting foreground
// task resumes after that submission and can start the clock or retire the splash.
async fn first_frame(window: AnyWindowHandle, cx: &mut AsyncApp) -> bool {
    let (ready, frame) = oneshot::channel();
    window
        .update(cx, |_, window, _| {
            window.on_next_frame(move |_, _| {
                let _ = ready.send(());
            });
        })
        .is_ok()
        && frame.await.is_ok()
}

struct Splash {
    art: Arc<RenderImage>,
}

impl Splash {
    fn window_options(cx: &App) -> WindowOptions {
        let (width, height) = ART.dimensions();
        let size = size(px(f32::from(width)), px(f32::from(height)));
        WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, size, cx)),
            titlebar: None,
            window_decorations: Some(WindowDecorations::Client),
            kind: WindowKind::PopUp,
            is_movable: false,
            is_resizable: false,
            is_minimizable: false,
            ..WindowOptions::default()
        }
    }

    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        window.set_window_title("WaveGraph DJ — Loading");
        #[cfg(target_os = "macos")]
        window.set_native_titlebar_visibility(false);
        window.on_window_should_close(cx, |_, cx| {
            cx.quit();
            true
        });
        let art = if window.scale_factor() > 1. {
            ART_2X
        } else {
            ART
        };
        let (width, height) = art.dimensions();
        let pixels = art
            .runs()
            .flat_map(|(count, [r, g, b])| core::iter::repeat_n([b, g, r, 255], count).flatten())
            .collect();
        let bitmap = RgbaImage::from_raw(width.into(), height.into(), pixels)
            .expect("baked splash dimensions");
        cx.on_release(|splash, cx| cx.drop_image(splash.art.clone(), None))
            .detach();
        Self {
            art: Arc::new(RenderImage::new([Frame::new(bitmap)])),
        }
    }
}

impl Render for Splash {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        img(self.art.clone())
            .size_full()
            .object_fit(ObjectFit::Contain)
    }
}
