//! Native desktop icons. GPUI reads icon group 1 from the Windows executable.

#[cfg(target_os = "linux")]
pub(super) fn window_icon() -> alloc::sync::Arc<image::RgbaImage> {
    image::load_from_memory_with_format(
        include_bytes!("../assets/icon/wavegraph-dj-128.png"),
        image::ImageFormat::Png,
    )
    .expect("embedded WaveGraph DJ window icon")
    .into_rgba8()
    .into()
}

#[cfg(target_os = "macos")]
pub(super) fn set_dock_icon() {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSImage, NSImageView};
    use objc2_foundation::NSData;

    let main = MainThreadMarker::new().expect("GPUI starts on the AppKit main thread");
    let data = NSData::with_bytes(include_bytes!("../assets/icon/wavegraph-dj.png"));
    let image = NSImage::initWithData(main.alloc(), &data).expect("embedded WaveGraph DJ icon");
    let view = NSImageView::imageViewWithImage(&image, main);
    let tile = NSApplication::sharedApplication(main).dockTile();
    tile.setContentView(Some(&view));
    tile.display();
}
