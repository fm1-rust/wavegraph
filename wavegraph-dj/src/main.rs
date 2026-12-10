//! A two-deck WaveGraph player with a single-window music library.
#![forbid(unsafe_code)]

extern crate alloc;

mod analysis;
mod artwork;
mod audio;
mod fx;
mod loader;
mod media;
mod ui;

use gpui::{
    App, AppContext as _, Bounds, KeyBinding, Menu, MenuItem, WindowBounds, WindowOptions, actions,
    px, size,
};
use std::path::PathBuf;

actions!(
    wavegraph_dj,
    [
        /// Close the decks and quit the desktop application.
        Quit
    ]
);

fn main() {
    let mut args = std::env::args_os().skip(1);
    let initial_path = args.next();
    if initial_path
        .as_deref()
        .is_some_and(|arg| arg == "--help" || arg == "-h")
    {
        println!("Usage: wavegraph-dj [MUSIC_FOLDER | TRACK.mp3]");
        return;
    }
    if args.next().is_some() {
        eprintln!("Usage: wavegraph-dj [MUSIC_FOLDER | TRACK.mp3]");
        std::process::exit(2);
    }
    let initial_path = initial_path.map(PathBuf::from);
    gpui_platform::application().run(move |cx: &mut App| {
        cx.on_action(|_: &Quit, cx| cx.quit());
        let quit_key = if cfg!(target_os = "macos") {
            "cmd-q"
        } else {
            "ctrl-q"
        };
        cx.bind_keys([KeyBinding::new(quit_key, Quit, None)]);
        cx.set_menus([
            Menu::new("WaveGraph DJ").items([MenuItem::action("Quit WaveGraph DJ", Quit)])
        ]);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let bounds = Bounds::centered(None, size(px(1100.), px(740.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(680.), px(480.))),
            ..WindowOptions::default()
        };
        let audio = audio::Audio::open().map_err(|error| error.to_string());
        let open = cx.open_window(options, move |window, cx| {
            window.set_window_title("WaveGraph DJ");
            cx.new(|cx| ui::DjApp::new(audio, initial_path, cx))
        });
        cx.spawn(async move |cx| match open.await {
            Ok(_) => cx.update(|cx| cx.activate(true)),
            Err(error) => {
                eprintln!("Could not open the WaveGraph DJ window: {error}");
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
    });
}
