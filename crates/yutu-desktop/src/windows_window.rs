//! Windows window tweaks: DWM (mini player rounded corners, main
//! window backdrop) and hiding the main window while the mini player
//! stands in.
//!
//! Rules:
//! - Windows only (the module is target-gated in `lib.rs`).
//! - The mini window is opaque there, so it is the capsule itself.
//!   Windows 11 draws its corners rounded when asked through DWM;
//!   earlier versions ignore the request (square corners, no error
//!   shown to the user).
//! - The main window can show a system backdrop (Mica, Mica Alt,
//!   Acrylic). It needs the DirectComposition swapchain from the
//!   patched `iced_wgpu` (the only DX12 surface with alpha) and a
//!   window created transparent; the UI then clears to a see-through
//!   color. Windows before 11 22H2 refuse the attribute and the caller
//!   keeps the window opaque.
//! - Under the DirectComposition visual the window still has its GDI
//!   redirection surface, which winit never paints (no class brush):
//!   it showed as a light gray sheet over the material. While a
//!   backdrop is live the class brush is black, which DWM treats as
//!   see-through once the frame covers the client area.
//! - The mini pill window never resizes for the lyrics: it is opened
//!   at its full height and clipped to the visible capsule with a
//!   window region (`clip_rounded`), so no resize can show the last
//!   frame stretched or an empty band before the next frame draws.

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::{BOOL, HWND};
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DWMWINDOWATTRIBUTE, DWM_WINDOW_CORNER_PREFERENCE,
};
use windows::Win32::UI::Controls::MARGINS;
use yutu_core::backdrop::WindowBackdrop;

/// `DWMWA_SYSTEMBACKDROP_TYPE` (Windows 11 22H2, build 22621): newer
/// than the SDK metadata of the `windows` 0.44 line this crate shares
/// with souvlaki, so spelled out here.
const DWMWA_SYSTEMBACKDROP_TYPE: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(38);

fn hwnd_of<W: HasWindowHandle + ?Sized>(window: &W) -> Option<HWND> {
    let handle = window.window_handle().ok()?;
    let RawWindowHandle::Win32(win32) = handle.as_raw() else {
        return None;
    };
    Some(HWND(win32.hwnd.get()))
}

/// Set one DWM attribute from a plain value; true when DWM took it.
fn set_attr<T>(hwnd: HWND, attr: DWMWINDOWATTRIBUTE, value: &T) -> bool {
    // SAFETY: `hwnd` is a live window for as long as the caller's
    // handle is borrowed; the buffer is a valid value of its size.
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            attr,
            (value as *const T).cast(),
            std::mem::size_of::<T>() as u32,
        )
        .is_ok()
    }
}

/// Ask DWM for rounded corners on this window. Returns whether DWM
/// accepted it (false before Windows 11).
pub fn round_corners<W: HasWindowHandle + ?Sized>(window: &W) -> bool {
    let Some(hwnd) = hwnd_of(window) else {
        return false;
    };
    let pref: DWM_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND;
    set_attr(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &pref)
}

/// Put `backdrop` behind the window (or take it away with `Off`), with
/// the light or dark variant of the material and title bar. Returns
/// whether the backdrop is live: false for `Off`, and false when this
/// Windows refuses it (before 11 22H2), so the caller keeps the window
/// opaque.
pub fn apply_backdrop<W: HasWindowHandle + ?Sized>(
    window: &W,
    backdrop: WindowBackdrop,
    dark: bool,
) -> bool {
    let Some(hwnd) = hwnd_of(window) else {
        return false;
    };
    // The material follows the window's light/dark mode, not the app
    // theme, so keep them in step (also tints the title bar to match).
    let _ = set_attr(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &BOOL::from(dark));
    let accepted = set_attr(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, &backdrop.dwm_value());
    let live = accepted && backdrop.is_on();
    // The frame extends over the whole client area while a backdrop is
    // live (DWM then draws the material under it), and back to none.
    let inset = if live { -1 } else { 0 };
    let margins = MARGINS {
        cxLeftWidth: inset,
        cxRightWidth: inset,
        cyTopHeight: inset,
        cyBottomHeight: inset,
    };
    // SAFETY: as in `set_attr`; `margins` lives across the call.
    let _ = unsafe { DwmExtendFrameIntoClientArea(hwnd, &margins) };
    clear_redirection_surface(hwnd, live);
    live
}

/// Paint the GDI redirection surface black (see-through under the
/// extended frame) while a backdrop is live, and give the class back
/// its empty brush once it is off. The brush belongs to winit's window
/// class (the mini player and video windows share it); their content
/// is opaque, so it only ever shows in a resize gap.
fn clear_redirection_surface(hwnd: HWND, live: bool) {
    use windows::Win32::Graphics::Gdi::{GetStockObject, InvalidateRect, BLACK_BRUSH};
    use windows::Win32::UI::WindowsAndMessaging::{SetClassLongPtrW, GCLP_HBRBACKGROUND};
    // SAFETY: `hwnd` is live for the caller's borrow; a stock brush is
    // never freed, and 0 is "no brush" (winit's own class value).
    unsafe {
        let brush = if live {
            GetStockObject(BLACK_BRUSH).0
        } else {
            0
        };
        let _ = SetClassLongPtrW(hwnd, GCLP_HBRBACKGROUND, brush);
        // Repaint with erase so the surface takes the new brush now.
        let _ = InvalidateRect(hwnd, None, true);
    }
}

/// How [`show`] puts a window on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Show {
    /// Gone from the screen and the taskbar.
    Hidden,
    /// Minimized to the taskbar without taking focus.
    MinimizedInactive,
    /// Back where it was (normal or maximized) and activated.
    Shown,
}

/// Show or hide a window through `ShowWindow`. winit has no call for
/// "minimized without activation" and a hidden window it shows again
/// always comes up in front. Returns whether the window was visible
/// before.
pub fn show<W: HasWindowHandle + ?Sized>(window: &W, how: Show) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        ShowWindow, SW_HIDE, SW_SHOW, SW_SHOWMINNOACTIVE,
    };
    let Some(hwnd) = hwnd_of(window) else {
        return false;
    };
    let cmd = match how {
        Show::Hidden => SW_HIDE,
        Show::MinimizedInactive => SW_SHOWMINNOACTIVE,
        Show::Shown => SW_SHOW,
    };
    // SAFETY: `hwnd` is a live window for as long as the handle is
    // borrowed.
    unsafe { ShowWindow(hwnd, cmd).as_bool() }
}

/// Clip the window to a rounded rect from its top: `width` x `visible`
/// logical units (scaled by the window's own client width against
/// `width`), corners of `radius`. The window keeps its full size, so
/// showing more of it (the lyrics) never resizes the DX12 swapchain,
/// which shows the last frame stretched or beside an empty band until
/// the next one draws.
/// Returns whether the region was applied.
pub fn clip_rounded<W: HasWindowHandle + ?Sized>(
    window: &W,
    width: f32,
    visible: f32,
    radius: f32,
) -> bool {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Gdi::{CreateRoundRectRgn, DeleteObject, SetWindowRgn};
    use windows::Win32::UI::WindowsAndMessaging::GetClientRect;
    let Some(hwnd) = hwnd_of(window) else {
        return false;
    };
    let mut rect = RECT::default();
    // SAFETY: `hwnd` is live while the handle is borrowed; `rect` is a
    // valid RECT to write to.
    if !unsafe { GetClientRect(hwnd, &mut rect) }.as_bool() || width <= 0.0 {
        return false;
    }
    let w = rect.right - rect.left;
    let full = rect.bottom - rect.top;
    let k = w as f32 / width;
    let h = ((visible * k).round() as i32).clamp(1, full.max(1));
    let d = (2.0 * radius * k).round() as i32;
    // SAFETY: plain GDI calls; on success the system owns the region,
    // on failure it is ours to delete.
    unsafe {
        // Right/bottom are exclusive for round-rect regions: +1.
        let rgn = CreateRoundRectRgn(0, 0, w + 1, h + 1, d, d);
        if rgn.is_invalid() {
            return false;
        }
        if SetWindowRgn(hwnd, rgn, true) == 0 {
            DeleteObject(rgn);
            return false;
        }
    }
    true
}

/// Remove a region set by [`clip_rounded`] (the whole window shows).
pub fn clear_clip<W: HasWindowHandle + ?Sized>(window: &W) -> bool {
    use windows::Win32::Graphics::Gdi::{SetWindowRgn, HRGN};
    let Some(hwnd) = hwnd_of(window) else {
        return false;
    };
    // SAFETY: `hwnd` is live while the handle is borrowed; a null
    // region removes the current one.
    unsafe { SetWindowRgn(hwnd, HRGN::default(), true) != 0 }
}
