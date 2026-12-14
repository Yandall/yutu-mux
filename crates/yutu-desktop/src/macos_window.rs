//! macOS window tweaks for the mini player.
//!
//! Rules:
//! - macOS only (the module is target-gated in `lib.rs`).
//! - wgpu draws into a `CAMetalLayer` sublayer of the window's view and
//!   leaves Core Animation's default `contentsGravity` (resize). While
//!   the window resizes, macOS then stretches the last frame to the new
//!   size until the app draws at the new size: the mini player's
//!   lyrics toggle flickers as if its content stretched vertically.
//!   Pinning the layers' contents to the top-left keeps the last frame
//!   unscaled instead (wgpu-hal itself keeps this line for "debugging
//!   resize issues").
//! - Must run on the main thread (AppKit), e.g. inside
//!   `iced::window::run`.

use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_quartz_core::{kCAGravityTopLeft, CALayer};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// Pin the window view's layer and its sublayers (wgpu's Metal layer)
/// to top-left contents gravity. Returns whether a view was found.
pub fn pin_contents_top_left<W: HasWindowHandle + ?Sized>(window: &W) -> bool {
    let Ok(handle) = window.window_handle() else {
        return false;
    };
    let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
        return false;
    };
    let view = appkit.ns_view.as_ptr().cast::<AnyObject>();
    // SAFETY: `ns_view` is a live NSView for as long as the handle is
    // borrowed, and this runs on the main thread (AppKit's requirement).
    unsafe {
        let layer: Option<Retained<CALayer>> = msg_send![view, layer];
        let Some(layer) = layer else {
            return false;
        };
        layer.setContentsGravity(kCAGravityTopLeft);
        if let Some(subs) = layer.sublayers() {
            for i in 0..subs.count() {
                subs.objectAtIndex(i).setContentsGravity(kCAGravityTopLeft);
            }
        }
    }
    true
}

/// Backing scale factor of the main screen (1.0 on a non-Retina
/// display, 2.0 on Retina), read through AppKit's `NSScreen`. `None`
/// when AppKit reports no screen. Call it from the main thread
/// (before iced starts is fine: AppKit answers without a window).
pub fn main_screen_scale() -> Option<f64> {
    use objc2::class;
    // SAFETY: `+[NSScreen mainScreen]` returns a retained-or-nil
    // NSScreen, and `backingScaleFactor` is a CGFloat (f64 on every
    // 64-bit macOS target). Runs on the main thread (AppKit's rule).
    unsafe {
        let screen: Option<Retained<AnyObject>> = msg_send![class!(NSScreen), mainScreen];
        let screen = screen?;
        let scale: f64 = msg_send![&*screen, backingScaleFactor];
        (scale.is_finite() && scale > 0.0).then_some(scale)
    }
}

/// `NSEventTypeLeftMouseDown`.
const LEFT_MOUSE_DOWN: usize = 1;
/// `NSEventTypeLeftMouseDragged`.
const LEFT_MOUSE_DRAGGED: usize = 6;

/// Start a native window drag from the mouse press that is still held.
/// Returns whether a drag started.
///
/// winit's `drag_window` hands AppKit `NSApp.currentEvent`, which by the
/// time iced runs the task need not be the press: on a window that was
/// not key, the click first activates it and the current event is then
/// a non-mouse event located at (0, 0), so AppKit drags as if the
/// top-left corner were grabbed (the window snaps its corner to the
/// cursor). Here the current event is used only when it is a left
/// mouse press or drag; otherwise an equivalent press is built at the
/// pointer's real location. Nothing happens once the button is up (a
/// drag would stick to the pointer). Must run on the main thread.
pub fn begin_drag<W: HasWindowHandle + ?Sized>(window: &W) -> bool {
    use objc2::class;
    use objc2_core_foundation::CGPoint;

    let Ok(handle) = window.window_handle() else {
        return false;
    };
    let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
        return false;
    };
    let view = appkit.ns_view.as_ptr().cast::<AnyObject>();
    // SAFETY: `ns_view` is a live NSView while the handle is borrowed,
    // this runs on the main thread (AppKit's rule), and every message
    // below matches its AppKit signature (NSUInteger/NSInteger are
    // usize/isize, CGFloat is f64 on 64-bit macOS, pressure is float).
    unsafe {
        let ns_window: Option<Retained<AnyObject>> = msg_send![view, window];
        let Some(ns_window) = ns_window else {
            return false;
        };
        let buttons: usize = msg_send![class!(NSEvent), pressedMouseButtons];
        if buttons & 1 == 0 {
            return false;
        }
        let app: Retained<AnyObject> = msg_send![class!(NSApplication), sharedApplication];
        let current: Option<Retained<AnyObject>> = msg_send![&*app, currentEvent];
        let press_like = current.as_ref().is_some_and(|e| {
            let kind: usize = msg_send![&**e, type];
            let same_window: isize = msg_send![&**e, windowNumber];
            let ours: isize = msg_send![&*ns_window, windowNumber];
            (kind == LEFT_MOUSE_DOWN || kind == LEFT_MOUSE_DRAGGED) && same_window == ours
        });
        let event = match current {
            Some(e) if press_like => e,
            _ => {
                let screen: CGPoint = msg_send![class!(NSEvent), mouseLocation];
                let local: CGPoint = msg_send![&*ns_window, convertPointFromScreen: screen];
                let number: isize = msg_send![&*ns_window, windowNumber];
                let info: Retained<AnyObject> = msg_send![class!(NSProcessInfo), processInfo];
                let uptime: f64 = msg_send![&*info, systemUptime];
                let nil: *const AnyObject = std::ptr::null();
                let made: Option<Retained<AnyObject>> = msg_send![
                    class!(NSEvent),
                    mouseEventWithType: LEFT_MOUSE_DOWN,
                    location: local,
                    modifierFlags: 0usize,
                    timestamp: uptime,
                    windowNumber: number,
                    context: nil,
                    eventNumber: 0isize,
                    clickCount: 1isize,
                    pressure: 1.0f32
                ];
                let Some(made) = made else {
                    return false;
                };
                made
            }
        };
        let _: () = msg_send![&*ns_window, performWindowDragWithEvent: &*event];
    }
    true
}

/// Give up being the active app (`-[NSApplication deactivate]`):
/// the previously active app comes back and no window of ours is
/// raised. The mini player's Close calls it before closing, so AppKit
/// does not promote the main window to key and frontmost. Must run on
/// the main thread.
pub fn deactivate_app() {
    use objc2::class;
    // SAFETY: `sharedApplication` returns the live NSApplication and
    // `deactivate` takes no arguments; runs on the main thread.
    unsafe {
        let app: Retained<AnyObject> = msg_send![class!(NSApplication), sharedApplication];
        let _: () = msg_send![&*app, deactivate];
    }
}
