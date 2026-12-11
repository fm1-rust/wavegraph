//! Platform bridge for the experimental desktop waveform renderer.
#![deny(unsafe_code)]

/// Attach a Metal-backed AppKit view beneath GPUI's scene in the given window.
///
/// # Errors
///
/// Returns an error off the AppKit main thread, or if GPUI cannot attach
/// the view or the Metal backend cannot create its presentation surface.
#[cfg(all(target_os = "macos", feature = "waveform-mesh"))]
#[allow(
    unsafe_code,
    reason = "GPUI and wgpu each require a native object pointer at this boundary."
)]
pub fn attach_metal_surface(
    instance: &wgpu::Instance,
    window: &mut gpui::Window,
    cx: &mut gpui::App,
) -> Result<(gpui::NativeView, wgpu::Surface<'static>), Box<dyn core::error::Error>> {
    use core::ptr::NonNull;
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSView;
    use objc2_quartz_core::CAMetalLayer;

    let main = MainThreadMarker::new().ok_or("AppKit requires the main thread")?;
    let view = NSView::new(main);
    let layer = CAMetalLayer::new();
    view.setLayer(Some(&layer));
    view.setWantsLayer(true);

    // SAFETY: This uniquely created NSView is unattached. GPUI retains it and
    // owns its frame in the window's native view hierarchy.
    let host = unsafe { gpui::NativeView::new(NonNull::from(&*view).cast(), window, cx) }?;
    // SAFETY: The pointer is a live CAMetalLayer. The view retains its backing
    // layer and wgpu's Metal backend also retains it for the surface lifetime.
    let surface = unsafe {
        instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::CoreAnimationLayer(
            NonNull::from(&*layer).as_ptr().cast(),
        ))
    }?;
    Ok((host, surface))
}
