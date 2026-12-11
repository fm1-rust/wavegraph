//! Route AppKit's Quit action through the rack's unsaved-project prompt.

use super::{AppEvent, EventLoop, EventLoopProxy, Result};
use core::cell::OnceCell;
use objc2::{
    ClassType, DeclaredClass, declare_class, msg_send_id, mutability, rc::Retained,
    runtime::AnyObject,
};
use objc2_app_kit::NSApplication;
use objc2_foundation::{MainThreadMarker, NSObjectProtocol};

thread_local! {
    static QUIT: OnceCell<EventLoopProxy<AppEvent>> = const { OnceCell::new() };
}

// The application menu, Command-Q, and the Dock all use -[NSApplication terminate:].
// Winit 0.30 owns the application delegate, including its launch and shutdown callbacks.
// Preserve that delegate and override just this action on our own application class.
#[allow(
    unsafe_code,
    reason = "declare an AppKit subclass with the existing selector's ABI"
)]
mod application {
    use super::*;

    declare_class!(
        pub(super) struct RackApplication;

        unsafe impl ClassType for RackApplication {
            type Super = NSApplication;
            type Mutability = mutability::MainThreadOnly;
            const NAME: &'static str = "WG338Application";
        }

        impl DeclaredClass for RackApplication {}

        unsafe impl RackApplication {
            #[method(terminate:)]
            fn request_quit(&self, _sender: Option<&AnyObject>) {
                QUIT.with(|slot| {
                    if let Some(proxy) = slot.get() {
                        let _ = proxy.send_event(AppEvent::CloseRequested);
                    }
                });
            }
        }
    );
}

pub(super) fn event_loop() -> Result<EventLoop<AppEvent>> {
    use application::RackApplication;

    let _main = MainThreadMarker::new().ok_or("AppKit requires the main thread")?;
    // Create AppKit's singleton through the subclass before winit asks for it.
    // SAFETY: sharedApplication is inherited from NSApplication and returns a live application.
    #[expect(
        unsafe_code,
        reason = "objc2's sharedApplication wrapper selects the base class"
    )]
    let application: Retained<NSApplication> =
        unsafe { msg_send_id![RackApplication::class(), sharedApplication] };
    if !application.is_kind_of::<RackApplication>() {
        return Err("another application class initialized AppKit first".into());
    }
    let events = EventLoop::<AppEvent>::with_user_event().build()?;
    QUIT.with(|slot| slot.set(events.create_proxy()))
        .map_err(|_| "WG-338 already has an event loop")?;
    Ok(events)
}
