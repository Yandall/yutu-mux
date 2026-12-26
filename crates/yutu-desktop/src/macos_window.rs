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

/// `NSWindowStyleMaskFullScreen`.
const STYLE_FULLSCREEN: usize = 1 << 14;

/// Slide the traffic lights (close, minimize, zoom) of a window with a
/// transparent title bar sideways, so the close button's left edge sits
/// `x` points from the window's left edge. Their spacing and height are
/// AppKit's own. AppKit lays them out again when the window resizes, so
/// call this after every resize. Native fullscreen (its own title bar)
/// is left alone. Returns whether the buttons moved. Main thread only.
pub fn place_traffic_lights<W: HasWindowHandle + ?Sized>(window: &W, x: f64) -> bool {
    use objc2_core_foundation::{CGPoint, CGRect};

    if !x.is_finite() || x < 0.0 {
        return false;
    }
    let Ok(handle) = window.window_handle() else {
        return false;
    };
    let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
        return false;
    };
    let view = appkit.ns_view.as_ptr().cast::<AnyObject>();
    // SAFETY: `ns_view` is a live NSView while the handle is borrowed,
    // this runs on the main thread (AppKit's rule), and every message
    // matches its AppKit signature (NSWindowStyleMask and
    // NSWindowButton are NSUInteger, NSRect/NSPoint are CGRect/CGPoint).
    unsafe {
        let ns_window: Option<Retained<AnyObject>> = msg_send![view, window];
        let Some(ns_window) = ns_window else {
            return false;
        };
        let mask: usize = msg_send![&*ns_window, styleMask];
        if mask & STYLE_FULLSCREEN != 0 {
            return false;
        }
        let button = |kind: usize| -> Option<Retained<AnyObject>> {
            msg_send![&*ns_window, standardWindowButton: kind]
        };
        let (Some(close), Some(mini), Some(zoom)) = (button(0), button(1), button(2)) else {
            return false;
        };
        let close_at: CGRect = msg_send![&*close, frame];
        let mini_at: CGRect = msg_send![&*mini, frame];
        let step = mini_at.origin.x - close_at.origin.x;
        if !step.is_finite() || step <= 0.0 {
            return false;
        }
        for (i, b) in [close, mini, zoom].iter().enumerate() {
            let at: CGRect = msg_send![&**b, frame];
            let origin = CGPoint {
                x: x + i as f64 * step,
                y: at.origin.y,
            };
            let _: () = msg_send![&**b, setFrameOrigin: origin];
        }
    }
    true
}

/// `kCGWindowListOptionOnScreenOnly`.
const ON_SCREEN_ONLY: u32 = 1 << 0;
/// `kCGWindowListExcludeDesktopElements`.
const EXCLUDE_DESKTOP: u32 = 1 << 4;

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    /// Returns a +1 `CFArrayRef` of `CFDictionaryRef` (toll-free
    /// bridged to `NSArray` / `NSDictionary`), front to back.
    fn CGWindowListCopyWindowInfo(option: u32, relative_to: u32) -> *mut AnyObject;
}

/// Pid of the app owning the frontmost normal window (layer 0), unless
/// that window is ours, read front to back from the window server. Owner pid and
/// layer need no screen recording permission.
fn front_other_app_pid() -> Option<i32> {
    use objc2::class;
    let ours = std::process::id() as i32;
    // SAFETY: the Copy call returns an owned (+1) array or null, taken
    // over by `Retained` (CFRelease == release for bridged objects);
    // every message matches its Foundation signature.
    unsafe {
        let raw = CGWindowListCopyWindowInfo(ON_SCREEN_ONLY | EXCLUDE_DESKTOP, 0);
        let list: Retained<AnyObject> = Retained::from_raw(raw)?;
        let pid_key: Retained<AnyObject> =
            msg_send![class!(NSString), stringWithUTF8String: c"kCGWindowOwnerPID".as_ptr()];
        let layer_key: Retained<AnyObject> =
            msg_send![class!(NSString), stringWithUTF8String: c"kCGWindowLayer".as_ptr()];
        let count: usize = msg_send![&*list, count];
        for i in 0..count {
            let info: *mut AnyObject = msg_send![&*list, objectAtIndex: i];
            let pid: *mut AnyObject = msg_send![info, objectForKey: &*pid_key];
            let layer: *mut AnyObject = msg_send![info, objectForKey: &*layer_key];
            if pid.is_null() || layer.is_null() {
                continue;
            }
            let pid: i32 = msg_send![pid, intValue];
            let layer: i64 = msg_send![layer, longLongValue];
            if layer != 0 {
                continue;
            }
            // Our own (main) window is on top: activating the app
            // behind it would cover it, plain deactivation is enough.
            return (pid != ours).then_some(pid);
        }
    }
    None
}

/// Hand activation to the app whose window is frontmost below ours
/// (only its own front window comes forward, which is already on top),
/// or simply deactivate when there is none or our main window is the
/// front one (it stays where it is, unfocused). Asynchronous: poll
/// [`app_is_active`] before closing anything, or AppKit still promotes
/// our next window to key and frontmost. Must run on the main thread.
pub fn yield_activation() {
    use objc2::class;
    // SAFETY: AppKit calls on the main thread; `respondsToSelector:`
    // guards `yieldActivationToApplication:` (macOS 14+).
    unsafe {
        let app: Retained<AnyObject> = msg_send![class!(NSApplication), sharedApplication];
        let other: Option<Retained<AnyObject>> = front_other_app_pid().and_then(|pid| {
            msg_send![
                class!(NSRunningApplication),
                runningApplicationWithProcessIdentifier: pid
            ]
        });
        let Some(other) = other else {
            let _: () = msg_send![&*app, deactivate];
            return;
        };
        let can_yield: bool =
            msg_send![&*app, respondsToSelector: objc2::sel!(yieldActivationToApplication:)];
        if can_yield {
            let _: () = msg_send![&*app, yieldActivationToApplication: &*other];
        }
        let activated: bool = msg_send![&*other, activateWithOptions: 0usize];
        if !activated {
            let _: () = msg_send![&*app, deactivate];
        }
    }
}

/// Whether this app is still the active one (`NSApp.isActive`). Must
/// run on the main thread.
pub fn app_is_active() -> bool {
    use objc2::class;
    // SAFETY: plain BOOL getter on the shared application, main thread.
    unsafe {
        let app: Retained<AnyObject> = msg_send![class!(NSApplication), sharedApplication];
        msg_send![&*app, isActive]
    }
}
