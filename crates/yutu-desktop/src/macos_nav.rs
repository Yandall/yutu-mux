//! macOS back/forward from mouse drivers that send swipe gestures.
//!
//! Rules:
//! - Plain mice report their side buttons as buttons 3/4, which winit
//!   already turns into Back/Forward. Mouse utilities (Logi Options+,
//!   Mac Mouse Fix, SteerMouse, BetterTouchTool) instead send the
//!   "swipe between pages" navigation gesture (`NSEventTypeSwipe`),
//!   the event Safari and Finder react to. winit drops those, so an
//!   AppKit local event monitor catches them here.
//! - The monitor only observes: every event passes through unchanged.
//! - `install_swipe_monitor` must run on the main thread (AppKit), e.g.
//!   inside `iced::window::run`; it installs once per process.
//! - Direction follows AppKit/WebKit: positive `deltaX` goes back,
//!   negative goes forward, vertical swipes are ignored.

/// A navigation gesture read from a swipe event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavGesture {
    Back,
    Forward,
}

/// Navigation for a swipe event's deltas (`None` for vertical or
/// empty swipes).
pub fn swipe_gesture(delta_x: f64, delta_y: f64) -> Option<NavGesture> {
    if !delta_x.is_finite() || delta_x.abs() < 0.5 || delta_y.abs() > delta_x.abs() {
        return None;
    }
    Some(if delta_x > 0.0 {
        NavGesture::Back
    } else {
        NavGesture::Forward
    })
}

/// Install the swipe monitor (main thread only, once per process).
/// `on_gesture` runs on the main thread for every horizontal swipe.
/// Returns whether a monitor is installed.
#[cfg(target_os = "macos")]
pub fn install_swipe_monitor(on_gesture: fn(NavGesture)) -> bool {
    use block2::RcBlock;
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use std::sync::atomic::{AtomicBool, Ordering};

    static INSTALLED: AtomicBool = AtomicBool::new(false);
    if INSTALLED.swap(true, Ordering::SeqCst) {
        return true;
    }
    /// `NSEventMaskSwipe` (`1 << NSEventTypeSwipe`, type 31).
    const NS_EVENT_MASK_SWIPE: u64 = 1 << 31;
    let handler = RcBlock::new(move |event: *mut AnyObject| -> *mut AnyObject {
        if !event.is_null() {
            // SAFETY: AppKit hands the monitor a live NSEvent of the
            // swipe type; deltaX/deltaY are CGFloat (f64 on 64-bit).
            let (dx, dy): (f64, f64) =
                unsafe { (msg_send![event, deltaX], msg_send![event, deltaY]) };
            if let Some(gesture) = swipe_gesture(dx, dy) {
                on_gesture(gesture);
            }
        }
        event
    });
    // SAFETY: class method taking an NSEventMask (u64) and a block
    // `NSEvent* (^)(NSEvent*)`; it copies the block and returns the
    // monitor token, which is kept for the process lifetime.
    let monitor: Option<Retained<AnyObject>> = unsafe {
        msg_send![
            class!(NSEvent),
            addLocalMonitorForEventsMatchingMask: NS_EVENT_MASK_SWIPE,
            handler: &*handler
        ]
    };
    match monitor {
        Some(token) => {
            std::mem::forget(token);
            true
        }
        None => {
            INSTALLED.store(false, Ordering::SeqCst);
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn horizontal_swipes_navigate_like_safari() {
        assert_eq!(swipe_gesture(1.0, 0.0), Some(NavGesture::Back));
        assert_eq!(swipe_gesture(-1.0, 0.0), Some(NavGesture::Forward));
        assert_eq!(swipe_gesture(0.0, 1.0), None);
        assert_eq!(swipe_gesture(0.0, -1.0), None);
        assert_eq!(swipe_gesture(0.0, 0.0), None);
        assert_eq!(swipe_gesture(f64::NAN, 0.0), None);
        assert_eq!(swipe_gesture(0.6, 0.9), None);
    }
}
