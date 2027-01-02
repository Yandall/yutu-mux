//! Picture-in-picture mini player (design "Pill · Glow"): a second,
//! frameless, transparent, always-on-top window holding only the live
//! song and the transport. The capsule glows with the cover's colors
//! (the same 8x8 downscale as the Now Playing glow), progress is a
//! ring around the round art (drag it to seek), and a lyrics toggle
//! grows the window downward into a five-line synced ticker.
//!
//! Rules:
//!   - The mini player stands in for the main window: opening it
//!     closes the main window (never minimize or hide: Wayland can
//!     restore neither), app state stays. Open and Close both reopen
//!     it, so the app is never left windowless. Windows only: the main
//!     window is hidden instead ([`MiniPlatform::hides_main`]: off the
//!     screen and the taskbar, so it cannot come back while the mini
//!     player is up); Close puts it back minimized and unfocused.
//!   - Close reopens the main window without raising it (macOS hands
//!     activation to the app behind it and waits for that first, see
//!     [`MiniPlatform::yield_on_close`]); Open brings it forward.
//!   - Window actions (Open, Close) float above the capsule only while
//!     the pointer is over the mini window. Wayland only: the leave the
//!     compositor's move grab sends as a drag starts is ignored.
//!   - Platform workarounds are gated on [`MiniPlatform`] (detected at
//!     open), never applied everywhere: Hyprland `hyprctl` placement and
//!     focus, Wayland size-hint re-pin and grab leave, client positions
//!     on X11, macOS and Windows, macOS layer gravity (no stretched
//!     frame while the lyrics toggle resizes the window), Windows
//!     region clip (the window never resizes for the lyrics).
//!   - The whole capsule is the drag handle (no title bar): any press
//!     outside a button moves the window. macOS:
//!     the drag starts from the held press, so a click that focuses
//!     the window never grabs it by its top-left corner.
//!   - Sizes are logical units times the UI scale, so the window always
//!     fits its content at any scale.
//!   - Its own app id ([`MINI_APP_ID`], Linux) so compositor rules can
//!     target it. Hyprland: the app strips the frame itself (no
//!     border, shadow, blur), the README rule adds float + pin.
//!   - Position: every open centers it on the main window
//!     (`mini_open_position`) where clients place windows (X11, macOS,
//!     Windows). Wayland clients cannot read or set their position, so
//!     under Hyprland the app asks `hyprctl` instead (also to keep the
//!     top edge fixed when the lyrics grow, since Hyprland keeps a
//!     resized window's center); other Wayland compositors place it
//!     themselves.
//!   - Closing it never shows another view in its window: until the
//!     compositor unmaps it, the closing window draws nothing
//!     (`mini_closing`), never the main view squeezed into the capsule.
//!   - The synced ticker is a wheel picker: the current line sits on
//!     the center band and the wheel glides (ease-out, 450ms) to the
//!     next line; far seeks, new songs and disabled animations jump.
//!   - The synced ticker never cuts a verse: each one is wrapped once,
//!     at the size it takes as the current line (smaller for a long
//!     one, `MINI_TICKER_SIZES`), and keeps those lines at every size,
//!     so no word moves to another line while a verse grows or
//!     shrinks. Neighbor verses always show (two above, two below)
//!     and fade out toward the ticker's top and bottom edges, so a
//!     long verse still shows what comes before and after it. Romaji
//!     (when on) sits under each verse in the same slot. Unsynced lyrics show in full instead,
//!     wrapped and scrollable by hand.

use super::*;

/// Pref remembering whether the ticker was open ("1") last time.
pub(crate) const MINI_LYRICS_PREF: &str = "mini_lyrics";
/// Pref remembering where the mini window was last left ("x,y").
/// Linux app id (Wayland) / class of the mini window, for compositor
/// rules. Equal to `yutu_desktop::hyprland::MINI_CLASS` (a test pins
/// it); spelled out here because that module is Linux-only.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) const MINI_APP_ID: &str = "yutu-mux-mini";
/// Capsule width (content units).
pub(crate) const MINI_W: f32 = 360.0;
/// Capsule height when collapsed (the header row when expanded).
pub(crate) const MINI_PILL_H: f32 = 60.0;
/// Lyrics ticker height below the header row.
pub(crate) const MINI_LYRICS_H: f32 = 202.0;
/// Hover chip row above the capsule (reserved even when hidden, so
/// the capsule never jumps when the chips appear).
pub(crate) const MINI_CHIPS_H: f32 = 26.0;
pub(crate) const MINI_CHIPS_GAP: f32 = 6.0;
/// Transparent room around the capsule for its drop shadow.
pub(crate) const MINI_MARGIN: f32 = 10.0;
/// Round art diameter and the progress ring box around it.
const MINI_ART: f32 = 40.0;
const MINI_RING: f32 = 52.0;
/// Room around the ring for its seek knob (which sits on the stroke
/// and would clip at the ring box edge). The canvas is this much
/// larger on every side; the header's left pad and the gap to the
/// title shrink by the same amount, so the ring never moves.
const MINI_RING_PAD: f32 = 4.0;
const MINI_RING_BOX: f32 = MINI_RING + 2.0 * MINI_RING_PAD;
/// Ring stroke width.
const MINI_RING_W: f32 = 3.0;
/// Ring cover raster: the 544px hero downscaled once with a Triangle
/// filter. Drawing the hero itself at 40px (bilinear, no mipmaps)
/// aliases, and the 120px row raster upscales video thumbnails; 160px
/// stays sharp at 2x hidpi with room for a larger UI scale.
pub(crate) const MINI_COVER_PX: u32 = 160;
/// Char budget for the title/artist beside the controls.
const MINI_TITLE_CHARS: usize = 18;
/// Ticker padding (vertical, horizontal) and gap between lines.
const MINI_TICKER_PAD: (f32, f32) = (16.0, 24.0);
const MINI_TICKER_GAP: f32 = 10.0;
/// Sizes a verse may take while it is the current line, best first.
/// A long verse is never cut: it steps down until it fits.
const MINI_TICKER_SIZES: [f32; 4] = [21.0, 16.0, 14.0, 13.0];
/// Glow strength over the base surface, then a dark veil on top so
/// white text always reads (same idea as the Now Playing sheet).
const MINI_GLOW_OPACITY: f32 = 0.9;
const MINI_VEIL: iced::Color = iced::Color::from_rgba(0.04, 0.02, 0.03, 0.45);
/// Base capsule surface (shows alone until the glow is decoded).
pub(crate) const MINI_SURFACE: iced::Color = iced::Color::from_rgb8(0x1A, 0x14, 0x17);
/// Fixed pill palette: the capsule paints over the cover glow under
/// its own dark veil (art, not a theme surface), so like `ART_FG` it
/// keeps light-on-dark colors whatever the theme.
const MINI_PLAY_GLYPH: iced::Color = iced::Color::BLACK;
const MINI_PLAY_HOVER: iced::Color = iced::Color::from_rgb8(0xE6, 0xE6, 0xE6);
const MINI_CHIP: iced::Color = iced::Color::from_rgba8(0x1E, 0x1E, 0x1E, 0.94);
const MINI_CHIP_HOVER: iced::Color = iced::Color::from_rgb8(0x2E, 0x2E, 0x2E);
const MINI_GLYPH: iced::Color = iced::Color::from_rgb8(0xEE, 0xE4, 0xE8);
const MINI_GLYPH_SOFT: iced::Color = iced::Color::from_rgb8(0xE0, 0xE0, 0xE0);
const MINI_ARTIST: iced::Color = iced::Color::from_rgb8(0xE6, 0xD3, 0xDA);
const MINI_ART_EMPTY: iced::Color = iced::Color::from_rgb8(0x2A, 0x2A, 0x2A);

/// Live mini player window state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MiniPlayer {
    pub(crate) id: iced::window::Id,
    /// Lyrics ticker open (window grown downward).
    pub(crate) lyrics: bool,
    /// Pointer over the mini window (shows the Open/Close chips).
    pub(crate) hovered: bool,
    /// When the last drag started (Wayland only): a leave right after
    /// it is the compositor's move grab, not the pointer leaving.
    pub(crate) drag_hold: Option<std::time::Instant>,
    /// Detected when the window opened; gates every workaround.
    pub(crate) platform: MiniPlatform,
    /// Drawing the classic Winamp window (the active theme's skin).
    pub(crate) classic: bool,
}

/// Wayland only: how long after a drag starts a leave still counts as
/// the move grab's (it lands within a few frames of the press).
pub(crate) const MINI_GRAB_LEAVE_MS: u128 = 400;

/// Where the mini window opens: centered on the main window, on
/// platforms where a client places its windows (Hyprland centers it
/// through `hyprctl`, other Wayland compositors decide).
pub(crate) fn mini_open_position(
    main_at: Option<iced::Point>,
    main: Option<iced::Size>,
    mini: iced::Size,
    platform: MiniPlatform,
) -> Option<iced::Point> {
    platform
        .client_positions()
        .then(|| Some(centered_on(main_at?, main?, mini)))
        .flatten()
}

/// Windows: corner radius of the opaque capsule window (matches the
/// rounded corners Windows 11 draws on it, so no square edge shows).
pub(crate) const MINI_WIN_RADIUS: f32 = 8.0;

/// Capsule height in UI units: the header row, plus the ticker when
/// the lyrics show.
pub(crate) fn mini_body_h(lyrics: bool) -> f32 {
    if lyrics {
        MINI_PILL_H + MINI_LYRICS_H
    } else {
        MINI_PILL_H
    }
}

/// Content size in UI units: capsule plus chip row plus shadow margin,
/// or only the capsule where the window cannot be transparent (there
/// always the open capsule where the lyrics are clipped, not resized).
pub(crate) fn mini_content_size(lyrics: bool, platform: MiniPlatform) -> iced::Size {
    let body = mini_body_h(lyrics || platform.clips_lyrics());
    if platform.opaque_window() {
        return iced::Size::new(MINI_W, body);
    }
    iced::Size::new(
        MINI_W + 2.0 * MINI_MARGIN,
        MINI_CHIPS_H + MINI_CHIPS_GAP + body + 2.0 * MINI_MARGIN,
    )
}

/// Logical window size: the content scaled by the UI scale, so the
/// layout never clips when the user enlarges the interface.
pub(crate) fn mini_window_size(lyrics: bool, scale: f32, platform: MiniPlatform) -> iced::Size {
    let c = mini_content_size(lyrics, platform);
    iced::Size::new((c.width * scale).ceil(), (c.height * scale).ceil())
}

/// The part of the mini window that shows (logical units): the whole
/// window, except where the lyrics are clipped (Windows: the capsule
/// at its current height).
pub(crate) fn mini_visible_size(lyrics: bool, scale: f32, platform: MiniPlatform) -> iced::Size {
    let full = mini_window_size(lyrics, scale, platform);
    if !platform.clips_lyrics() {
        return full;
    }
    iced::Size::new(full.width, (mini_body_h(lyrics) * scale).ceil())
}

/// Fallback first placement when the main window's position is unknown:
/// top-right corner, so the lyrics grow downward into open screen
/// instead of off the bottom edge. Compositors that place windows
/// themselves (Wayland) ignore this.
fn mini_start_position(window: iced::Size, monitor: iced::Size) -> iced::Point {
    iced::Point::new((monitor.width - window.width - 24.0).max(0.0), 56.0)
}

/// First open: the mini window's top-left that centers it on the main
/// window (both rects in the same coordinates).
pub(crate) fn centered_on(main_at: iced::Point, main: iced::Size, mini: iced::Size) -> iced::Point {
    iced::Point::new(
        (main_at.x + (main.width - mini.width) / 2.0).round(),
        (main_at.y + (main.height - mini.height) / 2.0).round(),
    )
}

/// Window settings for the mini player: frameless, transparent (the
/// capsule is the visible shape), not resizable, kept above other
/// windows where the platform allows it, at `saved` (centered on the
/// main window) when known.
pub(crate) fn mini_window_settings(
    size: iced::Size,
    saved: Option<iced::Point>,
    platform: MiniPlatform,
) -> iced::window::Settings {
    let base = window_settings();
    #[cfg(target_os = "linux")]
    let platform_specific = iced::window::settings::PlatformSpecific {
        application_id: MINI_APP_ID.into(),
        ..base.platform_specific.clone()
    };
    // Never the main window's macOS title bar setup (frameless here).
    #[cfg(not(target_os = "linux"))]
    let platform_specific = iced::window::settings::PlatformSpecific::default();
    iced::window::Settings {
        size,
        min_size: None,
        position: match saved {
            Some(at) => iced::window::Position::Specific(at),
            None => iced::window::Position::SpecificWith(mini_start_position),
        },
        resizable: false,
        decorations: false,
        transparent: !platform.opaque_window(),
        minimizable: false,
        level: iced::window::Level::AlwaysOnTop,
        platform_specific,
        ..base
    }
}

/// Resize the (non-resizable) mini window. On Wayland a non-resizable
/// window pins min = max = its first size (winit stores those hints
/// and restores them even when unlocked), so a bare resize is clamped
/// by the compositor: re-pin both hints at the new size, then resize
/// (max cleared first so the new min never exceeds the old max;
/// chained so the steps land in order). Elsewhere a plain resize.
pub(crate) fn mini_resize(
    platform: MiniPlatform,
    id: iced::window::Id,
    size: iced::Size,
) -> iced::Task<Message> {
    if !platform.pinned_size_hints() {
        return iced::window::resize(id, size);
    }
    iced::window::set_max_size(id, None)
        .chain(iced::window::set_min_size(id, Some(size)))
        .chain(iced::window::set_max_size(id, Some(size)))
        .chain(iced::window::resize(id, size))
}

/// macOS only: pin the window's layers to top-left contents gravity, so
/// a resize never shows the last frame stretched (see
/// `yutu_desktop::macos_window`). Runs on the main thread via iced.
#[cfg(target_os = "macos")]
fn macos_pin_layers(id: iced::window::Id) -> iced::Task<Message> {
    iced::window::run(id, |w| {
        yutu_desktop::macos_window::pin_contents_top_left(w);
    })
    .discard()
}

/// macOS only: start the window drag from the held press (winit's
/// drag reads AppKit's current event, which on a window that was not
/// focused is not the press and snaps the corner to the cursor; see
/// `yutu_desktop::macos_window::begin_drag`).
#[cfg(target_os = "macos")]
pub(crate) fn macos_drag(id: iced::window::Id) -> iced::Task<Message> {
    iced::window::run(id, |w| {
        yutu_desktop::macos_window::begin_drag(w);
    })
    .discard()
}

/// macOS: how many times Close checks that the app gave up activation
/// (every [`MINI_YIELD_POLL_MS`]) before closing anyway.
#[cfg(target_os = "macos")]
const MINI_YIELD_TRIES: u8 = 15;
#[cfg(target_os = "macos")]
const MINI_YIELD_POLL_MS: u64 = 20;

/// macOS: send `done` once the app is no longer active (activation
/// moves asynchronously), or after [`MINI_YIELD_TRIES`] checks of
/// window `id` (the window about to close).
#[cfg(target_os = "macos")]
pub(crate) fn wait_until_inactive(id: iced::window::Id, done: Message) -> iced::Task<Message> {
    poll_inactive(id, MINI_YIELD_TRIES, done)
}

#[cfg(target_os = "macos")]
fn poll_inactive(id: iced::window::Id, tries: u8, done: Message) -> iced::Task<Message> {
    iced::window::run(id, |_| yutu_desktop::macos_window::app_is_active()).then(move |active| {
        if !active || tries == 0 {
            return iced::Task::done(done.clone());
        }
        let done = done.clone();
        iced::Task::future(tokio::time::sleep(std::time::Duration::from_millis(
            MINI_YIELD_POLL_MS,
        )))
        .then(move |_| poll_inactive(id, tries - 1, done.clone()))
    })
}

/// Windows only: ask DWM for rounded corners on the opaque capsule
/// window (Windows 11; older versions keep square corners).
#[cfg(target_os = "windows")]
fn windows_round_corners(id: iced::window::Id) -> iced::Task<Message> {
    iced::window::run(id, |w| {
        yutu_desktop::windows_window::round_corners(w);
    })
    .discard()
}

/// Windows only: show the capsule at its current height (lyrics or
/// not) by clipping the full-height window to it, instead of resizing
/// it: until the next frame draws, a resize shows the last one
/// stretched (HWND swapchain) or beside an empty band (DirectComposition). `pill: false` (the classic windows) removes the clip.
pub(crate) fn mini_clip(
    platform: MiniPlatform,
    id: iced::window::Id,
    pill: bool,
    lyrics: bool,
) -> iced::Task<Message> {
    if !platform.clips_lyrics() {
        return iced::Task::none();
    }
    windows_clip(id, pill, lyrics)
}

#[cfg(target_os = "windows")]
fn windows_clip(id: iced::window::Id, pill: bool, lyrics: bool) -> iced::Task<Message> {
    iced::window::run(id, move |w| {
        if pill {
            yutu_desktop::windows_window::clip_rounded(
                w,
                MINI_W,
                mini_body_h(lyrics),
                MINI_WIN_RADIUS,
            );
        } else {
            yutu_desktop::windows_window::clear_clip(w);
        }
    })
    .discard()
}

/// Only Windows clips (tests set that platform on other systems).
#[cfg(not(target_os = "windows"))]
fn windows_clip(_: iced::window::Id, _: bool, _: bool) -> iced::Task<Message> {
    iced::Task::none()
}

/// Run a blocking helper (`hyprctl`) off the UI thread.
#[cfg(target_os = "linux")]
pub(crate) async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    tokio::task::spawn_blocking(f).await.ok()
}

/// The windowing platform the mini player runs on, detected once when
/// it opens. Every platform workaround is gated on it, never applied
/// everywhere: a Wayland fix can break macOS and the other way round.
// Each OS builds only its own variants outside tests.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MiniPlatform {
    /// Wayland under Hyprland (`hyprctl` reachable).
    Hyprland,
    /// Any other Wayland compositor.
    Wayland,
    /// X11 (or an unknown Unix backend).
    X11,
    MacOs,
    Windows,
}

impl MiniPlatform {
    pub(crate) fn detect() -> Self {
        #[cfg(target_os = "macos")]
        {
            Self::MacOs
        }
        #[cfg(target_os = "windows")]
        {
            Self::Windows
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            // winit prefers Wayland whenever a Wayland display is set,
            // unless the user forces X11.
            let var = |k: &str| std::env::var(k).unwrap_or_default();
            let forced_x11 = var("WINIT_UNIX_BACKEND").eq_ignore_ascii_case("x11");
            if forced_x11 || var("WAYLAND_DISPLAY").is_empty() {
                Self::X11
            } else if Self::hyprland_available() {
                Self::Hyprland
            } else {
                Self::Wayland
            }
        }
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    fn hyprland_available() -> bool {
        #[cfg(target_os = "linux")]
        {
            yutu_desktop::hyprland::available()
        }
        #[cfg(not(target_os = "linux"))]
        {
            false
        }
    }

    /// Wayland: the compositor's move grab sends a leave as a drag
    /// starts, while the pointer is still on the window.
    pub(crate) fn grab_leave(self) -> bool {
        matches!(self, Self::Hyprland | Self::Wayland)
    }

    /// Wayland: a non-resizable window keeps min = max at its first
    /// size, so a resize must re-pin both hints first.
    pub(crate) fn pinned_size_hints(self) -> bool {
        matches!(self, Self::Hyprland | Self::Wayland)
    }

    /// Windows: the window cannot be transparent (iced's wgpu DX12
    /// surface is opaque-only, so clear pixels show black). The window
    /// is the capsule alone, with Windows 11 rounded corners, and the
    /// Open/Close chips replace the title in the header row on hover.
    pub(crate) fn opaque_window(self) -> bool {
        self == Self::Windows
    }

    /// Windows: the lyrics toggle never resizes the window (until the
    /// next frame draws, an HWND swapchain stretches the last one and
    /// a DirectComposition one leaves an empty band); the window keeps
    /// the open height and a region clips it to the capsule.
    pub(crate) fn clips_lyrics(self) -> bool {
        self == Self::Windows
    }

    /// Windows: the main window is hidden (screen and taskbar) while
    /// the mini player is up instead of closing: a reopened window
    /// always comes up in front there, so Close would raise it. Close
    /// shows it minimized without focus (back on the taskbar), Open
    /// shows and focuses it.
    pub(crate) fn hides_main(self) -> bool {
        self == Self::Windows
    }

    /// macOS: the Metal layer must not stretch the last frame while
    /// the window resizes (pinned to top-left contents gravity).
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(crate) fn pins_layer_gravity(self) -> bool {
        self == Self::MacOs
    }

    /// macOS: the drag starts from the held press itself, never from
    /// whatever AppKit event is current (a click that focuses the
    /// window would otherwise grab it by its top-left corner).
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(crate) fn appkit_drag(self) -> bool {
        self == Self::MacOs
    }

    /// macOS: closing the key mini window makes AppKit promote the
    /// main window (key and frontmost) while the app stays active, so
    /// the Close action first hands activation to the app whose window
    /// is right below, waits until ours is inactive, then closes: the
    /// main window stays put.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(crate) fn yield_on_close(self) -> bool {
        self == Self::MacOs
    }

    /// Hyprland: position, focus and the top edge go through `hyprctl`.
    pub(crate) fn hyprland(self) -> bool {
        self == Self::Hyprland
    }

    /// Where `mini_pos` comes from: window Moved events here. Wayland
    /// clients never learn their position (Hyprland reads it through
    /// `hyprctl`, in layout coordinates, never a client position).
    pub(crate) fn client_positions(self) -> bool {
        matches!(self, Self::X11 | Self::MacOs | Self::Windows)
    }
}

/// How the main window comes back or goes away on Windows
/// ([`MiniPlatform::hides_main`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MainShow {
    Hidden,
    MinimizedInactive,
    Shown,
}

/// Hyprland: the mini window's top-left in layout coordinates.
#[cfg(target_os = "linux")]
fn hypr_mini_window() -> iced::Task<Option<yutu_desktop::hyprland::HyprWindow>> {
    iced::Task::perform(
        blocking(|| yutu_desktop::hyprland::class_window(MINI_APP_ID).ok()),
        Option::flatten,
    )
}

/// Text size of a neighbor line `distance` lines from the current
/// verse.
pub(crate) fn ticker_neighbor_size(distance: i32) -> f32 {
    if distance.unsigned_abs() <= 1 {
        14.0
    } else {
        12.0
    }
}

/// Text width inside the ticker.
pub(crate) fn ticker_text_width() -> f32 {
    MINI_W - 2.0 * MINI_TICKER_PAD.1
}

/// Height the ticker content may take (inside its padding).
pub(crate) fn ticker_budget() -> f32 {
    MINI_LYRICS_H - 2.0 * MINI_TICKER_PAD.0
}

fn line_h(size: f32) -> f32 {
    iced::widget::text::LineHeight::default()
        .to_absolute(iced::Pixels(size))
        .0
}

/// One drawn ticker line: `(text, size, distance, romaji)`.
pub(crate) type TickerLine = (String, f32, i32, Option<String>);

/// Gap between a verse and its romaji line.
const MINI_ROMAJI_GAP: f32 = 2.0;

/// Rows of a pre-broken line.
fn rows(s: &str) -> f32 {
    s.lines().count().max(1) as f32
}

/// Height of one ticker slot: the pre-broken verse plus its romaji
/// line(s) when it has some.
fn ticker_slot_height(text: &str, size: f32, romaji: Option<&str>) -> f32 {
    let roma = romaji.map_or(0.0, |r| {
        MINI_ROMAJI_GAP + rows(r) * line_h(romaji_size(size))
    });
    rows(text) * line_h(size) + roma
}

/// Measured height of drawn ticker lines (see [`ticker_slot_height`])
/// plus the gaps between them.
#[cfg(test)]
pub(crate) fn ticker_content_height(lines: &[TickerLine]) -> f32 {
    let rows: f32 = lines
        .iter()
        .map(|(text, size, _, roma)| ticker_slot_height(text, *size, roma.as_deref()))
        .sum();
    rows + MINI_TICKER_GAP * lines.len().saturating_sub(1) as f32
}

/// A verse (and its romaji) broken once at the size it takes as the
/// current line, bold: `(text, size, romaji)`. The first size of
/// `MINI_TICKER_SIZES` that leaves room for a one-line neighbor on
/// each side wins, else the first that fits the ticker alone. It
/// depends on the verse only, so the verse shows these same lines
/// before, while and after it is current (only the size changes).
pub(crate) fn ticker_verse(verse: &str, romaji: Option<&str>) -> (String, f32, Option<String>) {
    let w = ticker_text_width() - VERSE_BREAK_SLACK;
    let at = |size: f32| {
        (
            verse_breaks(verse, w, size, bold_font()),
            romaji.map(|r| {
                crate::lyrics_translate::note_breaks(r, w, romaji_size(size), body_font())
            }),
        )
    };
    let budget = ticker_budget();
    let with_neighbors = budget - 2.0 * (line_h(ticker_neighbor_size(1)) + MINI_TICKER_GAP);
    for limit in [with_neighbors, budget] {
        for size in MINI_TICKER_SIZES {
            let (text, roma) = at(size);
            if ticker_slot_height(&text, size, roma.as_deref()) <= limit {
                return (text, size, roma);
            }
        }
    }
    // Longer than the ticker even alone at the smallest size: the
    // verse still shows whole, centered (rare; the clip trims).
    let size = MINI_TICKER_SIZES[MINI_TICKER_SIZES.len() - 1];
    let (text, roma) = at(size);
    (text, size, roma)
}

/// Synced ticker lines ready to draw: `(text, size, distance,
/// romaji)`, every line of the [`ticker_window`]. Every verse is
/// whole and pre-broken by [`ticker_verse`]: the current one at its
/// own size, neighbors smaller ([`ticker_neighbor_size`]) with the
/// same lines. Neighbors are never dropped: what spills past the
/// ticker fades out at its edges ([`wheel_rows`]), so a long verse
/// still shows what comes before and after it.
///
/// `romaji[i]` is the romaji under visible line `i` (missing or
/// `None`: no second line).
pub(crate) fn ticker_lines(
    visible: &[&str],
    romaji: &[Option<&str>],
    at: Option<usize>,
) -> Vec<TickerLine> {
    ticker_window(visible.len(), at)
        .into_iter()
        .map(|(i, d)| {
            let (text, own, roma) = ticker_verse(visible[i], romaji.get(i).copied().flatten());
            // Never above its own size: the lines were broken there.
            let size = if d == 0 {
                own
            } else {
                ticker_neighbor_size(d).min(own)
            };
            (text, size, d, roma)
        })
        .collect()
}

/// Synced lyric line look by its (continuous) distance from the
/// current line (negative: already sung): text size, opacity, bold.
/// The theme's `[lyrics]` section may change it; by default, one scale
/// for every lyrics view (Now Playing, Lyrics page): the
/// current line 16.5px bold, every other line 14px (its neighbors at
/// 72%, the rest at 50%), blended in between while a glide runs. Sizes
/// stay close on purpose: weight and opacity mark the current line, so
/// a line change reads as a subtle shift, not a jump.
pub(crate) fn verse_style(distance: f32) -> (f32, f32, bool) {
    use yutu_core::theme_style::LyricsLook;
    let look = tk().lyrics;
    let x = distance.abs();
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let other = 14.0 * look.size;
    let active = if look.active_scale == LyricsLook::DEFAULT.active_scale {
        16.5 * look.size
    } else {
        other * look.active_scale
    };
    // Lines above the current one may have an opacity of their own.
    let (near, far) = match look.sung_opacity {
        Some(sung) if distance < 0.0 => (sung, sung),
        _ => (look.opacity, look.far_opacity),
    };
    let (size, alpha) = if x <= 1.0 {
        (mix(active, other, x), mix(1.0, near, x))
    } else if x <= 2.0 {
        (other, mix(near, far, x - 1.0))
    } else {
        (other, far)
    };
    (size, alpha, x < 0.5)
}

/// iOS-picker-like deceleration: fast start, soft landing.
pub(crate) fn ease_out_cubic(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

/// A glide of the synced ticker between two current lines (`None` =
/// before the first verse).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct TickerGlide {
    pub(crate) from: Option<usize>,
    pub(crate) to: Option<usize>,
    pub(crate) started: std::time::Instant,
}

impl TickerGlide {
    /// Eased progress 0..=1 (1 once finished).
    pub(crate) fn progress(&self) -> f32 {
        ease_out_cubic(self.started.elapsed().as_millis() as f32 / tk().lyrics.glide_ms)
    }

    pub(crate) fn running(&self) -> bool {
        (self.started.elapsed().as_millis() as f32) < tk().lyrics.glide_ms
    }
}

/// One placed line of the synced ticker (a wheel slot).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct WheelLine {
    /// Index among the visible (non-empty) lyric lines.
    pub(crate) index: usize,
    pub(crate) text: String,
    /// Romaji line drawn under the verse (sized from `size`).
    pub(crate) romaji: Option<String>,
    pub(crate) size: f32,
    pub(crate) alpha: f32,
    pub(crate) bold: bool,
    /// Top edge inside the ticker (0 = its top).
    pub(crate) top: f32,
    pub(crate) height: f32,
}

/// Static wheel for one current line: `ticker_lines` placed so the
/// current verse's center sits on the ticker's center (the picker's
/// selection band), kept inside the ticker padding when it fits. With
/// no current line yet, the upcoming lines are centered as a block.
pub(crate) fn wheel_layout(
    visible: &[&str],
    romaji: &[Option<&str>],
    at: Option<usize>,
) -> Vec<WheelLine> {
    let mut lines: Vec<WheelLine> = ticker_lines(visible, romaji, at)
        .into_iter()
        .map(|(text, size, d, romaji)| {
            let index = match at {
                Some(c) => (c as i64 + d as i64).max(0) as usize,
                None => (d - 1).max(0) as usize,
            };
            let current = at.is_some() && d == 0;
            let height = ticker_slot_height(&text, size, romaji.as_deref());
            let alpha = match (current, d.unsigned_abs()) {
                (true, _) => 1.0,
                (false, 1) => 0.72,
                _ => 0.5,
            };
            WheelLine {
                index,
                text,
                romaji,
                size,
                alpha,
                bold: current,
                top: 0.0,
                height,
            }
        })
        .collect();
    let mut y = 0.0;
    for l in lines.iter_mut() {
        l.top = y;
        y += l.height + MINI_TICKER_GAP;
    }
    let block = (y - MINI_TICKER_GAP).max(0.0);
    let center = MINI_LYRICS_H / 2.0;
    let pad = MINI_TICKER_PAD.0;
    // Offsets that put the block's top / bottom on the padding.
    let (top, bottom) = (pad, MINI_LYRICS_H - pad - block);
    let offset = match lines.iter().find(|l| l.bold) {
        // The current verse on the center band, moved only to close
        // an empty side (first or last lines of a song): a block that
        // fits stays inside the padding, a taller one never leaves a
        // gap above or below while lines spill out the other side.
        Some(cur) => {
            (center - (cur.top + cur.height / 2.0)).clamp(top.min(bottom), top.max(bottom))
        }
        // Upcoming lines: centered, or from the top when they spill,
        // never so high that the first row (the next to sing) fades.
        None => {
            let offset = if bottom >= top {
                center - block / 2.0
            } else {
                top
            };
            lines.first().map_or(offset, |l| {
                offset.max(MINI_EDGE_FADE - line_h(l.size) / 2.0)
            })
        }
    };
    for l in lines.iter_mut() {
        l.top += offset;
    }
    lines
}

/// How far from the ticker's top and bottom edges lines fade out.
const MINI_EDGE_FADE: f32 = 44.0;

/// Edge fade at height `y` inside the ticker: 0 on an edge, 1 from
/// [`MINI_EDGE_FADE`] in.
fn edge_fade(y: f32) -> f32 {
    (y.min(MINI_LYRICS_H - y) / MINI_EDGE_FADE).clamp(0.0, 1.0)
}

/// One drawn row of the synced ticker: a single line of a verse or of
/// its romaji.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct WheelRow {
    pub(crate) index: usize,
    pub(crate) text: String,
    pub(crate) size: f32,
    pub(crate) alpha: f32,
    pub(crate) bold: bool,
    /// Top edge inside the ticker (0 = its top).
    pub(crate) top: f32,
    /// A row of the line's romaji (not of the verse itself).
    pub(crate) romaji: bool,
}

/// The wheel's lines split into their pre-broken rows, each faded by
/// how close it sits to the ticker's top or bottom edge, so verses
/// that spill past the ticker trail off softly instead of being cut
/// (or left out). Rows fully faded or outside the ticker are dropped.
pub(crate) fn wheel_rows(lines: &[WheelLine]) -> Vec<WheelRow> {
    let mut out = Vec::new();
    for l in lines {
        // The current verse never fades (at a song's first or last
        // lines it sits by an edge); neighbors fade fully, and a line
        // gliding between the two blends, so nothing pops.
        let keep = ((l.alpha - 0.72) / (1.0 - 0.72)).clamp(0.0, 1.0);
        let mut push =
            |text: &str, size: f32, alpha: f32, bold: bool, romaji: bool, y: &mut f32| {
                let h = line_h(size);
                let fade = edge_fade(*y + h / 2.0);
                let alpha = alpha * (fade + (1.0 - fade) * keep);
                if alpha > 0.01 && *y < MINI_LYRICS_H && *y + h > 0.0 {
                    out.push(WheelRow {
                        index: l.index,
                        text: text.to_owned(),
                        size,
                        alpha,
                        bold,
                        top: *y,
                        romaji,
                    });
                }
                *y += h;
            };
        let mut y = l.top;
        for row in l.text.lines() {
            push(row, l.size, l.alpha, l.bold, false, &mut y);
        }
        if let Some(r) = &l.romaji {
            y += MINI_ROMAJI_GAP;
            for row in r.lines() {
                push(
                    row,
                    romaji_size(l.size),
                    l.alpha * 0.75,
                    false,
                    true,
                    &mut y,
                );
            }
        }
    }
    out
}

/// One frame of a glide from wheel `a` to wheel `b` at eased progress
/// `p`: every line moves, resizes and fades between its two slots.
/// Lines only in `a` roll out (fading to 0) with the wheel's motion,
/// lines only in `b` roll in from it.
pub(crate) fn wheel_frame(a: &[WheelLine], b: &[WheelLine], p: f32) -> Vec<WheelLine> {
    let p = p.clamp(0.0, 1.0);
    let lerp = |x: f32, y: f32| x + (y - x) * p;
    // How far the wheel turned: the shift of a line both wheels show
    // (the incoming current line when it is in both).
    let shift = b
        .iter()
        .filter(|l| l.bold)
        .chain(b.iter())
        .find_map(|lb| {
            a.iter()
                .find(|la| la.index == lb.index)
                .map(|la| lb.top - la.top)
        })
        .unwrap_or(0.0);
    let mut out: Vec<WheelLine> = Vec::new();
    for la in a {
        match b.iter().find(|lb| lb.index == la.index) {
            Some(lb) => out.push(WheelLine {
                index: lb.index,
                text: lb.text.clone(),
                romaji: lb.romaji.clone(),
                size: lerp(la.size, lb.size),
                alpha: lerp(la.alpha, lb.alpha),
                bold: if p < 0.5 { la.bold } else { lb.bold },
                top: lerp(la.top, lb.top),
                height: lerp(la.height, lb.height),
            }),
            None => out.push(WheelLine {
                top: lerp(la.top, la.top + shift),
                alpha: lerp(la.alpha, 0.0),
                ..la.clone()
            }),
        }
    }
    for lb in b {
        if a.iter().all(|la| la.index != lb.index) {
            out.push(WheelLine {
                top: lerp(lb.top - shift, lb.top),
                alpha: lerp(0.0, lb.alpha),
                ..lb.clone()
            });
        }
    }
    out.sort_by_key(|l| l.index);
    out
}

/// Mini window theme: the dark theme with a transparent window
/// background, so only the capsule paints (the capsule surface where
/// the window is opaque).
pub(crate) fn mini_theme(platform: MiniPlatform) -> iced::Theme {
    let palette = iced::theme::Palette {
        background: if platform.opaque_window() {
            MINI_SURFACE
        } else {
            iced::Color::TRANSPARENT
        },
        ..iced::Theme::Dark.palette()
    };
    iced::Theme::custom("yutu-mux mini", palette)
}

/// Lyric lines to show in the ticker: `(visible line index, distance
/// from the current line)`, at most two above and two below the
/// current verse. Before the first timestamp nothing is current, so
/// the opening lines show as upcoming (distance 1, 2, 3).
pub(crate) fn ticker_window(len: usize, at: Option<usize>) -> Vec<(usize, i32)> {
    match at {
        Some(i) if i < len => {
            let lo = i.saturating_sub(2);
            let hi = (i + 2).min(len - 1);
            (lo..=hi).map(|j| (j, j as i32 - i as i32)).collect()
        }
        _ => (0..len.min(3)).map(|j| (j, j as i32 + 1)).collect(),
    }
}

/// Progress ring around the round art (white arc on a faint track,
/// starting at 12 o'clock). It is also the seek control: press on the
/// ring (not the art, which drags the window) previews that point of
/// the song, dragging around it slides the preview, release commits
/// (`SeekPreview` / `SeekRelease`, the player bar's own path, so the
/// held-drag contracts apply unchanged).
struct ProgressRing {
    frac: f32,
    /// Song length in seconds (0 while unknown: the ring stays inert).
    max: f32,
}

/// Ring drag state: held, the last previewed fraction (so a drag that
/// crosses 12 o'clock pins to the end it came from instead of jumping
/// to the other one), and hover (knob shown).
#[derive(Default)]
struct RingState {
    dragging: bool,
    last: f32,
    hovered: bool,
}

/// Pointer distance band from the ring center that counts as the
/// ring: a little into the art edge, 1px past the ring box (the stroke
/// alone is 3px, too thin to hit). The knob room beyond stays the
/// pill's drag space.
const MINI_RING_HIT: (f32, f32) = (MINI_ART / 2.0 - 2.0, MINI_RING / 2.0 + 1.0);
/// Knob radius drawn at the arc end on hover and while dragging.
const MINI_RING_KNOB: f32 = 4.5;
// The knob must stay inside the canvas (it clipped at the ring box
// edge), and the canvas inside the pill.
const _: () = assert!(MINI_RING / 2.0 - MINI_RING_W / 2.0 + MINI_RING_KNOB <= MINI_RING_BOX / 2.0);
const _: () = assert!(MINI_RING_BOX <= MINI_PILL_H);

/// Whether a point (relative to the ring center) lands on the ring.
pub(crate) fn ring_hit(dx: f32, dy: f32) -> bool {
    let d = dx.hypot(dy);
    (MINI_RING_HIT.0..=MINI_RING_HIT.1).contains(&d)
}

/// Fraction 0..1 of a point around the ring center, clockwise from
/// 12 o'clock (screen y grows downward).
pub(crate) fn ring_frac(dx: f32, dy: f32) -> f32 {
    let a = dx.atan2(-dy);
    let f = a / std::f32::consts::TAU;
    if f < 0.0 {
        f + 1.0
    } else {
        f
    }
}

/// Drag continuity: a jump of more than half a turn crossed 12 o'clock,
/// so pin to the end the drag came from (0 or 1) instead of wrapping.
pub(crate) fn ring_drag_frac(last: f32, raw: f32) -> f32 {
    if (raw - last).abs() > 0.5 {
        if last > 0.5 {
            1.0
        } else {
            0.0
        }
    } else {
        raw
    }
}

/// Ring fraction to a whole-second position (the seek bar's 1s steps).
pub(crate) fn ring_secs(frac: f32, max: f32) -> f32 {
    (frac.clamp(0.0, 1.0) * max)
        .round()
        .clamp(0.0, max.max(0.0))
}

impl iced::widget::canvas::Program<Message> for ProgressRing {
    type State = RingState;

    fn update(
        &self,
        state: &mut Self::State,
        event: &iced::widget::canvas::Event,
        bounds: iced::Rectangle,
        cursor: iced::mouse::Cursor,
    ) -> Option<iced::widget::canvas::Action<Message>> {
        use iced::mouse::{Button, Event as M};
        use iced::widget::canvas::{Action, Event};
        let center = bounds.center();
        let rel = |p: iced::Point| (p.x - center.x, p.y - center.y);
        let preview = |state: &mut RingState, frac: f32| {
            state.last = frac;
            Action::publish(Message::SeekPreview(ring_secs(frac, self.max))).and_capture()
        };
        match event {
            Event::Mouse(M::ButtonPressed(Button::Left)) => {
                if self.max <= 0.0 {
                    return None;
                }
                let (dx, dy) = rel(cursor.position_over(bounds)?);
                if !ring_hit(dx, dy) {
                    return None;
                }
                state.dragging = true;
                Some(preview(state, ring_frac(dx, dy)))
            }
            Event::Mouse(M::CursorMoved { .. }) => {
                if state.dragging {
                    // Off the ring (or the window edge) mid-drag keeps
                    // following the angle.
                    let (dx, dy) = rel(cursor.position()?);
                    let frac = ring_drag_frac(state.last, ring_frac(dx, dy));
                    return Some(preview(state, frac));
                }
                let over = self.max > 0.0
                    && cursor.position_over(bounds).is_some_and(|p| {
                        let (dx, dy) = rel(p);
                        ring_hit(dx, dy)
                    });
                if over != state.hovered {
                    state.hovered = over;
                    return Some(Action::request_redraw());
                }
                None
            }
            Event::Mouse(M::CursorLeft) if state.hovered && !state.dragging => {
                state.hovered = false;
                Some(Action::request_redraw())
            }
            Event::Mouse(M::ButtonReleased(Button::Left)) if state.dragging => {
                state.dragging = false;
                Some(Action::publish(Message::SeekRelease).and_capture())
            }
            _ => None,
        }
    }

    fn mouse_interaction(
        &self,
        state: &Self::State,
        _bounds: iced::Rectangle,
        _cursor: iced::mouse::Cursor,
    ) -> iced::mouse::Interaction {
        // Only on the ring itself: the art inside keeps the window
        // drag's Grab (the mouse area's vote wins over None).
        if state.dragging || state.hovered {
            iced::mouse::Interaction::Pointer
        } else {
            iced::mouse::Interaction::None
        }
    }

    fn draw(
        &self,
        state: &Self::State,
        renderer: &iced::Renderer,
        _theme: &iced::Theme,
        bounds: iced::Rectangle,
        _cursor: iced::mouse::Cursor,
    ) -> Vec<iced::widget::canvas::Geometry> {
        use iced::widget::canvas::{path::Arc, Frame, LineCap, Path, Stroke};
        let mut frame = Frame::new(renderer, bounds.size());
        let center = frame.center();
        let radius = MINI_RING / 2.0 - MINI_RING_W / 2.0;
        frame.stroke(
            &Path::circle(center, radius),
            Stroke::default()
                .with_width(MINI_RING_W)
                .with_color(ART_FG.scale_alpha(0.18)),
        );
        let frac = self.frac.clamp(0.0, 1.0);
        let start = -std::f32::consts::FRAC_PI_2;
        if frac > 0.0 {
            let arc = Path::new(|b| {
                b.arc(Arc {
                    center,
                    radius,
                    start_angle: iced::Radians(start),
                    end_angle: iced::Radians(start + std::f32::consts::TAU * frac),
                })
            });
            frame.stroke(
                &arc,
                Stroke::default()
                    .with_width(MINI_RING_W)
                    .with_color(ART_FG)
                    .with_line_cap(LineCap::Round),
            );
        }
        if state.dragging || state.hovered {
            let a = start + std::f32::consts::TAU * frac;
            let knob = iced::Point::new(center.x + radius * a.cos(), center.y + radius * a.sin());
            frame.fill(&Path::circle(knob, MINI_RING_KNOB), ART_FG);
        }
        vec![frame.into_geometry()]
    }
}

/// White round play/pause button (dark glyph): the one solid control
/// on the glow, like the design.
fn mini_play_button(
    _: &iced::Theme,
    status: iced::widget::button::Status,
) -> iced::widget::button::Style {
    let bg = match status {
        iced::widget::button::Status::Hovered | iced::widget::button::Status::Pressed => {
            MINI_PLAY_HOVER
        }
        _ => ART_FG,
    };
    iced::widget::button::Style {
        background: Some(iced::Background::Color(bg)),
        text_color: MINI_PLAY_GLYPH,
        border: iced::Border::default().rounded(999),
        ..Default::default()
    }
}

/// Floating Open/Close chip above the capsule.
fn mini_chip(_: &iced::Theme, status: iced::widget::button::Status) -> iced::widget::button::Style {
    let hovered = matches!(
        status,
        iced::widget::button::Status::Hovered | iced::widget::button::Status::Pressed
    );
    iced::widget::button::Style {
        background: Some(iced::Background::Color(if hovered {
            MINI_CHIP_HOVER
        } else {
            MINI_CHIP
        })),
        text_color: if hovered { ART_FG } else { tk().text_muted },
        border: iced::Border {
            color: ART_FG.scale_alpha(0.1),
            width: 1.0,
            radius: (MINI_CHIPS_H / 2.0).into(),
        },
        ..Default::default()
    }
}

/// Icon-only control on the glow: light glyph, round soft hover.
fn mini_icon_button(name: &'static str, msg: Message) -> iced::widget::Button<'static, Message> {
    iced::widget::button(ctrl_box(btn_icon(name, 14.0, MINI_GLYPH)))
        .style(mini_icon_hover)
        .on_press(msg)
        .padding(7)
}

fn mini_icon_hover(
    _: &iced::Theme,
    status: iced::widget::button::Status,
) -> iced::widget::button::Style {
    let hovered = matches!(
        status,
        iced::widget::button::Status::Hovered | iced::widget::button::Status::Pressed
    );
    iced::widget::button::Style {
        background: hovered.then_some(iced::Background::Color(ART_FG.scale_alpha(0.12))),
        text_color: ART_FG,
        border: iced::Border::default().rounded(999),
        ..Default::default()
    }
}

impl AppState {
    /// Logical scale the mini window uses (same as the main window).
    pub(crate) fn mini_scale(&self) -> f32 {
        clamp_scale(self.ui_scale)
    }

    /// Player bar button that opens the mini player (accent while it is
    /// open, like the Now Playing toggle beside it).
    pub(crate) fn mini_player_button(&self) -> iced::Element<'_, Message> {
        use iced::widget::{button, text, tooltip};
        let open = self.mini.is_some();
        let btn = if open {
            button(ctrl_box(btn_icon(
                "picture-in-picture-2",
                14.0,
                tk().on_accent,
            )))
            .style(accent_button)
        } else {
            button(ctrl_box(btn_icon(
                "picture-in-picture-2",
                14.0,
                tk().text_muted,
            )))
            .style(icon_hover)
        };
        tooltip(
            btn.on_press(Message::ToggleMiniPlayer).padding(7),
            text(self.language.mini_player()).size(12),
            tooltip::Position::Top,
        )
        .gap(8)
        .into()
    }

    /// Open the mini player (focus it when it is already open).
    pub(crate) fn open_mini_player(&mut self) -> iced::Task<Message> {
        self.open_mini_player_on(MiniPlatform::detect())
    }

    /// [`Self::open_mini_player`] on a given platform (tests pick one).
    pub(crate) fn open_mini_player_on(&mut self, platform: MiniPlatform) -> iced::Task<Message> {
        if let Some(mini) = self.mini {
            return iced::window::gain_focus(mini.id);
        }
        // One floating window at a time: the mini player replaces the
        // video's picture-in-picture window.
        let close_pip = self.set_video_pip(false);
        let lyrics = self.mini_lyrics_pref;
        // Centered on the main window (only client positions go to the
        // window settings: Hyprland's are layout coordinates, and
        // Wayland ignores them anyway).
        let classic = self.classic_active();
        let size = self.mini_size(lyrics, classic, platform);
        let shown = if classic {
            size
        } else {
            mini_visible_size(lyrics, self.mini_scale(), platform)
        };
        let at = mini_open_position(self.main_pos, self.window, shown, platform);
        let (id, open) = iced::window::open(mini_window_settings(size, at, platform));
        self.mini = Some(MiniPlayer {
            id,
            lyrics,
            hovered: false,
            drag_hold: None,
            platform,
            classic,
        });
        let mut open = open.discard();
        #[cfg(target_os = "windows")]
        if platform.opaque_window() {
            open = open.chain(windows_round_corners(id));
        }
        open = open.chain(mini_clip(platform, id, !classic, lyrics));
        #[cfg(target_os = "macos")]
        if platform.pins_layer_gravity() {
            open = open.chain(macos_pin_layers(id));
        }
        // Hyprland: once it is mapped, strip the compositor frame
        // (border, shadow, blur: no user rule needed) and center it on
        // the main window (still mapped: it closes after this).
        #[cfg(target_os = "linux")]
        if platform.hyprland() {
            use yutu_desktop::hyprland as hl;
            open = open.chain(iced::Task::perform(
                blocking(move || {
                    let w = hl::wait_class_window(
                        MINI_APP_ID,
                        None,
                        std::time::Duration::from_secs(2),
                    )?;
                    let frame = hl::strip_frame(&w.address);
                    let at = hl::own_window().ok().map(|main| {
                        centered_on(
                            iced::Point::new(main.at.0 as f32, main.at.1 as f32),
                            iced::Size::new(main.size.0 as f32, main.size.1 as f32),
                            iced::Size::new(w.size.0 as f32, w.size.1 as f32),
                        )
                    });
                    if let Some(at) = at {
                        hl::move_window(&w.address, at.x as i64, at.y as i64)?;
                    }
                    frame
                }),
                |r: Option<Result<(), String>>| {
                    if let Some(Err(e)) = r {
                        yutu_core::app_log::warn("mini-player", format_args!("hyprland: {e}"));
                    }
                    Message::NoOp
                },
            ));
        }
        // The mini player stands in for the app: the main window closes
        // once the mini one is up (after Hyprland centered it on the
        // main window). Closed, not minimized or hidden: Wayland can
        // neither restore a minimized window nor hide one. Windows
        // hides it instead (`hides_main`).
        let stand_in = if platform.hides_main() {
            self.hide_main_for_mini()
        } else {
            self.close_main_for_mini()
        };
        let open = open.chain(stand_in);
        let mut tasks = vec![close_pip, open];
        // The ring shows the hero cover (sharp at any scale): warm it
        // when a restored session never started the track.
        if let Some(t) = self.queue.current().cloned() {
            tasks.extend(self.large_art_task(&t));
        }
        if lyrics {
            tasks.extend(self.mini_lyrics_fetch());
        }
        iced::Task::batch(tasks)
    }

    /// Close the mini player window at once (playback keeps going).
    /// Until the compositor unmaps it, the window draws nothing.
    pub(crate) fn close_mini_player(&mut self) -> iced::Task<Message> {
        let Some(mini) = self.mini.take() else {
            return iced::Task::none();
        };
        self.mini_closing = Some((mini.id, mini.platform));
        iced::window::close::<Message>(mini.id)
    }

    /// The mini player's own Close action: close it and put the main
    /// window back without bringing it forward (Open is
    /// `restore_from_mini`), so the app is never left windowless (a
    /// Dock click could not bring it back).
    pub(crate) fn dismiss_mini_player(&mut self) -> iced::Task<Message> {
        #[cfg(target_os = "macos")]
        if let Some(mini) = self.mini.filter(|m| m.platform.yield_on_close()) {
            // The window stays (and keeps drawing the pill) until the
            // app is really inactive; `MiniCloseYielded` closes it.
            let id = mini.id;
            return iced::window::run(id, |_| yutu_desktop::macos_window::yield_activation())
                .then(move |_| wait_until_inactive(id, Message::MiniCloseYielded(id)));
        }
        self.close_mini_behind()
    }

    /// Close the mini player and reopen the main window it closed,
    /// unfocused where the platform allows it: macOS has already
    /// handed activation to the app behind (`yield_on_close`), so the
    /// new window does not take it back; other platforms leave focus
    /// to the window manager.
    pub(crate) fn close_mini_behind(&mut self) -> iced::Task<Message> {
        let close = self.close_mini_player();
        if self.main_closed {
            close.chain(self.reopen_main_window())
        } else if self.main_hidden {
            close.chain(self.unhide_main(false))
        } else {
            close
        }
    }

    /// The mini window moved (reported in `ctl state`).
    pub(crate) fn mini_moved(&mut self, at: iced::Point) {
        self.mini_pos = Some(at);
    }

    /// Pointer over / off the mini window. Wayland only: a leave right
    /// after a drag starts is the compositor's move grab, not the
    /// pointer leaving, so the chips stay (the pointer is still on the
    /// window once the drag ends). Every other leave hides them.
    pub(crate) fn mini_hover(&mut self, over: bool) {
        let Some(mini) = self.mini.as_mut() else {
            return;
        };
        let grab_leave = mini
            .drag_hold
            .is_some_and(|at| at.elapsed().as_millis() < MINI_GRAB_LEAVE_MS);
        mini.drag_hold = None;
        if over {
            mini.hovered = true;
        } else if !grab_leave {
            mini.hovered = false;
        }
    }

    /// Press on the drag handle: hand the move to the compositor.
    pub(crate) fn mini_drag(&mut self) -> iced::Task<Message> {
        let Some(mini) = self.mini.as_mut() else {
            return iced::Task::none();
        };
        mini.hovered = true;
        if mini.platform.grab_leave() {
            mini.drag_hold = Some(std::time::Instant::now());
        }
        #[cfg(target_os = "macos")]
        if mini.platform.appkit_drag() {
            return macos_drag(mini.id);
        }
        iced::window::drag(mini.id)
    }

    /// Follow the current synced line after every update, for every
    /// lyrics view on screen (mini player ticker, Now Playing, Lyrics
    /// page): a change of up to three lines on the same song starts a
    /// glide; a new song, a far seek, or disabled animations jump.
    pub(crate) fn verse_sync(&mut self) {
        let shown = self.mini.is_some_and(|m| m.lyrics)
            || self.drawer_open
            || matches!(self.route, Route::Lyrics(_));
        let live = match self.queue.current() {
            Some(t) if shown => Some((t.id.clone(), self.lyric_cursor_at(&t.id))),
            _ => None,
        };
        if self.verse_glide.is_some_and(|g| !g.running()) {
            self.verse_glide = None;
        }
        if live == self.verse_at {
            return;
        }
        let glide = match (&self.verse_at, &live) {
            (Some((was, from)), Some((now, to))) if was == now && self.animations_enabled => {
                let near = match (from, to) {
                    (Some(f), Some(t)) => f.abs_diff(*t) <= 3,
                    (None, Some(t)) => *t <= 2,
                    (Some(f), None) => *f <= 2,
                    (None, None) => false,
                };
                near.then(|| TickerGlide {
                    from: *from,
                    to: *to,
                    started: std::time::Instant::now(),
                })
            }
            _ => None,
        };
        self.verse_glide = glide;
        self.verse_at = live;
    }

    /// A verse glide still running (drives the animation tick).
    pub(crate) fn verse_gliding(&self) -> bool {
        self.verse_glide.is_some_and(|g| g.running())
    }

    /// Continuous position of the current line of track `id` for its
    /// synced lyrics: mid-glide it moves from the old line to the new
    /// (before the first verse counts as line -1, so the opening lines
    /// read as upcoming). Lines are styled by their distance from it.
    pub(crate) fn verse_focus(&self, id: &str, at: Option<usize>) -> f32 {
        let pos = |at: Option<usize>| at.map_or(-1.0, |i| i as f32);
        let ours = self.verse_at.as_ref().is_some_and(|(t, _)| t == id);
        match self
            .verse_glide
            .filter(|g| ours && g.running() && g.to == at)
        {
            Some(g) => {
                let (from, to) = (pos(g.from), pos(g.to));
                from + (to - from) * g.progress()
            }
            None => pos(at),
        }
    }

    /// The synced ticker as a wheel: every line pinned at its slot,
    /// mid-glide when the current line just changed.
    fn mini_wheel(
        &self,
        visible: &[&str],
        romaji: &[Option<&str>],
        at: Option<usize>,
        sung: Option<&[f32]>,
        romaji_sung: Option<&[f32]>,
    ) -> iced::Element<'_, Message> {
        use iced::widget::{container, pin, text, text::Wrapping, Stack};
        use iced::Fill;
        let target = wheel_layout(visible, romaji, at);
        let lines = match self.verse_glide.filter(|g| g.running() && g.to == at) {
            Some(g) => wheel_frame(
                &wheel_layout(visible, romaji, g.from),
                &target,
                g.progress(),
            ),
            None => target,
        };
        let width = ticker_text_width();
        let mut wheel = Stack::new()
            .width(Fill)
            .height(iced::Length::Fixed(MINI_LYRICS_H));
        // Word timing: the current verse sweeps. Its pre-broken text is
        // cut into shade runs once, then per row, so each of its rows
        // (drawn below with their own edge fade) takes its own runs.
        let mut sweep_rows: Vec<(String, Vec<(String, f32)>)> = sung
            .zip(at)
            .and_then(|(levels, at)| {
                let line = lines.iter().find(|l| l.index == at)?;
                let orig = visible.get(at)?;
                Some(karaoke_row_runs(karaoke_runs(&line.text, orig, levels)))
            })
            .unwrap_or_default()
            .into_iter()
            .map(|runs| (runs.iter().map(|(t, _)| t.as_str()).collect(), runs))
            .collect();
        // Its romaji rows sweep the same way (own timing or following).
        let mut romaji_rows: Vec<(String, Vec<(String, f32)>)> = romaji_sung
            .zip(at)
            .and_then(|(levels, at)| {
                let line = lines.iter().find(|l| l.index == at)?;
                let broken = line.romaji.as_deref()?;
                let orig = romaji.get(at).copied().flatten()?;
                (levels.len() == orig.chars().count())
                    .then(|| karaoke_row_runs(karaoke_runs(broken, orig, levels)))
            })
            .unwrap_or_default()
            .into_iter()
            .map(|runs| (runs.iter().map(|(t, _)| t.as_str()).collect(), runs))
            .collect();
        // One text per pre-broken row (never wrapped again: the rows
        // were broken at the verse's largest size), each with its own
        // edge fade.
        for row in wheel_rows(&lines) {
            let color = ART_FG.scale_alpha(row.alpha.clamp(0.0, 1.0));
            let font = row.bold.then(bold_font);
            // A row of the sweeping line: verse rows and romaji rows
            // each take their own runs.
            let pool = if row.romaji {
                &mut romaji_rows
            } else {
                &mut sweep_rows
            };
            let runs = (at == Some(row.index))
                .then(|| pool.iter().position(|(t, _)| *t == row.text))
                .flatten()
                .map(|i| pool.remove(i).1);
            let line: iced::Element<'_, Message> = match runs {
                Some(runs) => karaoke_text(
                    runs,
                    row.size,
                    font,
                    color,
                    color.scale_alpha(KARAOKE_REST_ALPHA),
                    Wrapping::None,
                    iced::alignment::Horizontal::Center,
                ),
                None => {
                    let line = text(row.text)
                        .size(row.size)
                        .color(color)
                        .align_x(iced::alignment::Horizontal::Center)
                        .wrapping(Wrapping::None)
                        .width(Fill);
                    match font {
                        Some(f) => line.font(f),
                        None => line,
                    }
                    .into()
                }
            };
            wheel = wheel.push(
                pin(container(line).width(iced::Length::Fixed(width)))
                    .x(MINI_TICKER_PAD.1)
                    .y(row.top),
            );
        }
        container(wheel)
            .width(Fill)
            .height(iced::Length::Fixed(MINI_LYRICS_H))
            .clip(true)
            .into()
    }

    /// Player bar button: open the mini player, or (`ctl mini toggle`)
    /// hand back to the main window when it is already open.
    pub(crate) fn toggle_mini_player(&mut self) -> iced::Task<Message> {
        if self.mini.is_some() {
            self.restore_from_mini()
        } else {
            self.open_mini_player()
        }
    }

    /// The mini player's Open: close it and bring the main window back
    /// (reopened when the mini player closed it).
    pub(crate) fn restore_from_mini(&mut self) -> iced::Task<Message> {
        let platform = self.mini.map(|m| m.platform);
        let close = self.close_mini_player();
        let show = if self.main_closed {
            self.reopen_main_window()
        } else if self.main_hidden {
            self.unhide_main(true)
        } else {
            self.focus_main_window(platform.is_some_and(MiniPlatform::hyprland))
        };
        close.chain(show)
    }

    /// Bring the main window forward, reopening it when the mini player
    /// closed it (a second launch, MPRIS Raise, `ctl show`). The mini
    /// player stays open then: only its own Open closes it.
    pub(crate) fn show_main_window(&mut self) -> iced::Task<Message> {
        if self.main_closed {
            self.reopen_main_window()
        } else if self.main_hidden {
            self.unhide_main(true)
        } else {
            self.focus_main_window(MiniPlatform::detect().hyprland())
        }
    }

    /// Close the main window while the mini player stands in for it
    /// (the session lives on: every page, scroll and queue stays in
    /// state for the reopen). The close event then finds no main
    /// window, so it does not quit.
    fn close_main_for_mini(&mut self) -> iced::Task<Message> {
        let Some(main) = self.main_window.take() else {
            return iced::Task::none();
        };
        self.main_closed = true;
        iced::window::is_maximized(main).then(move |max| {
            iced::Task::done(Message::MainMaximized(max)).chain(iced::window::close(main))
        })
    }

    /// Windows: hide the main window while the mini player stands in
    /// for it (Close shows it minimized, Open shows and focuses it).
    fn hide_main_for_mini(&mut self) -> iced::Task<Message> {
        if self.main_window.is_none() {
            return iced::Task::none();
        }
        self.main_hidden = true;
        self.main_show(MainShow::Hidden)
    }

    /// Windows: bring back the main window the mini player hid,
    /// minimized and unfocused (Close) or shown and focused (Open).
    fn unhide_main(&mut self, focus: bool) -> iced::Task<Message> {
        self.main_hidden = false;
        if focus {
            self.main_show(MainShow::Shown)
                .chain(self.focus_main_window(false))
        } else {
            self.main_show(MainShow::MinimizedInactive)
        }
    }

    /// Windows: `ShowWindow` on the main window (nothing elsewhere).
    fn main_show(&self, how: MainShow) -> iced::Task<Message> {
        let Some(main) = self.main_window else {
            return iced::Task::none();
        };
        #[cfg(target_os = "windows")]
        {
            use yutu_desktop::windows_window::{self as ww, Show};
            let how = match how {
                MainShow::Hidden => Show::Hidden,
                MainShow::MinimizedInactive => Show::MinimizedInactive,
                MainShow::Shown => Show::Shown,
            };
            iced::window::run(main, move |w| {
                ww::show(w, how);
            })
            .discard()
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = (main, how);
            iced::Task::none()
        }
    }

    /// Open the main window again where it was: same size and
    /// maximized state, same position where the platform lets a client
    /// place windows (X11, macOS, Windows; Wayland compositors decide).
    fn reopen_main_window(&mut self) -> iced::Task<Message> {
        let settings = self.reopen_settings();
        let leave = self.leave_fullscreen_for_reopen();
        leave.chain(self.open_main_window(settings))
    }

    /// The main window comes back windowed: a fullscreen it had (Now
    /// Playing or video) ends at once, no slide (the window is closed,
    /// so there is nothing to animate).
    fn leave_fullscreen_for_reopen(&mut self) -> iced::Task<Message> {
        let leave = self.set_video_fullscreen(false);
        let _ = self.set_np_fullscreen(false);
        self.np_window_full = false;
        self.np_fs_anim = 0.0;
        self.np_fs_bar = 0.0;
        leave
    }

    /// Settings for the reopened main window: always windowed, at its
    /// size from before a fullscreen it had (the screen's size would
    /// stick otherwise).
    pub(crate) fn reopen_settings(&self) -> iced::window::Settings {
        let mut settings = window_settings();
        let fullscreen = self.np_window_full || self.video.fullscreen;
        let size = if fullscreen {
            self.windowed_size.or(self.window)
        } else {
            self.window
        };
        if let Some(size) = size {
            settings.size = size;
        }
        if let Some(at) = self
            .main_pos
            .filter(|_| MiniPlatform::detect().client_positions())
        {
            settings.position = iced::window::Position::Specific(at);
        }
        settings.maximized = self.main_maximized;
        settings
    }

    /// Bring the main window forward: un-minimize, then ask for focus.
    /// `hyprland` adds the compositor dispatch (Hyprland ignores a
    /// client's own request unless `misc:focus_on_activate` is set).
    /// Nothing before the main window exists.
    pub(crate) fn focus_main_window(&self, hyprland: bool) -> iced::Task<Message> {
        let Some(main) = self.main_window else {
            return iced::Task::none();
        };
        #[cfg_attr(not(target_os = "linux"), allow(unused_mut))]
        let mut tasks = vec![
            iced::window::minimize(main, false),
            iced::window::gain_focus(main),
        ];
        #[cfg(target_os = "linux")]
        if hyprland {
            tasks.push(iced::Task::perform(
                blocking(yutu_desktop::hyprland::focus_main),
                |_| Message::NoOp,
            ));
        }
        #[cfg(not(target_os = "linux"))]
        let _ = hyprland;
        iced::Task::batch(tasks)
    }

    /// Lyrics ticker on/off: grows or shrinks the window downward and
    /// remembers the choice for the next time the mini player opens.
    pub(crate) fn toggle_mini_lyrics(&mut self) -> iced::Task<Message> {
        let Some(mini) = self.mini.as_mut() else {
            return iced::Task::none();
        };
        // The classic window has no lyrics ticker.
        if mini.classic {
            return iced::Task::none();
        }
        mini.lyrics = !mini.lyrics;
        let (id, lyrics, platform) = (mini.id, mini.lyrics, mini.platform);
        self.mini_lyrics_pref = lyrics;
        if let Ok(store) = yutu_core::LibraryStore::open(&self.library_path) {
            let _ = store.set_pref(MINI_LYRICS_PREF, if lyrics { "1" } else { "0" });
        }
        // Windows: same window, a taller or shorter clip.
        if platform.clips_lyrics() {
            let mut tasks = vec![mini_clip(platform, id, true, lyrics)];
            if lyrics {
                tasks.extend(self.mini_lyrics_fetch());
            }
            return iced::Task::batch(tasks);
        }
        let size = mini_window_size(lyrics, self.mini_scale(), platform);
        #[cfg_attr(not(any(target_os = "linux", target_os = "macos")), allow(unused_mut))]
        let mut resize = mini_resize(platform, id, size);
        // macOS: pin again right before resizing (the Metal layer may
        // have been created after the open-time pin).
        #[cfg(target_os = "macos")]
        if platform.pins_layer_gravity() {
            resize = macos_pin_layers(id).chain(resize);
        }
        // Hyprland keeps a resized floating window's center, so the
        // ticker would grow up and down: read the top-left first, then
        // put it back once the new size is applied.
        #[cfg(target_os = "linux")]
        if platform.hyprland() {
            use yutu_desktop::hyprland as hl;
            let want = (size.width.round() as i64, size.height.round() as i64);
            resize = hypr_mini_window().then(move |before| {
                let resize = mini_resize(platform, id, size);
                let Some(w) = before else { return resize };
                resize.chain(iced::Task::perform(
                    blocking(move || {
                        let _ = hl::wait_class_window(
                            MINI_APP_ID,
                            Some(want),
                            std::time::Duration::from_secs(1),
                        );
                        hl::move_window(&w.address, w.at.0, w.at.1)
                    }),
                    |_| Message::NoOp,
                ))
            });
        }
        let mut tasks = vec![resize];
        if lyrics {
            tasks.extend(self.mini_lyrics_fetch());
        }
        iced::Task::batch(tasks)
    }

    /// Lyrics for the live song when nothing fetched them yet (a
    /// restored session never started the track).
    fn mini_lyrics_fetch(&mut self) -> Vec<iced::Task<Message>> {
        #[cfg(any(feature = "lyrics", feature = "innertube"))]
        if let Some(t) = self.queue.current().cloned() {
            return self.start_lyrics_fetch(t);
        }
        Vec::new()
    }

    /// A window closed that is not the main one: the mini player closed
    /// from outside (compositor, Alt+F4) puts the main window back too.
    pub(crate) fn mini_window_closed(&mut self, id: iced::window::Id) -> iced::Task<Message> {
        if self.mini_closing.is_some_and(|(c, _)| c == id) {
            self.mini_closing = None;
        }
        if self.mini.is_some_and(|m| m.id == id) {
            self.mini = None;
            if self.main_closed {
                return self.reopen_main_window();
            }
            if self.main_hidden {
                return self.unhide_main(false);
            }
        }
        iced::Task::none()
    }

    /// Window title per window (the mini player names itself so task
    /// switchers can tell the two apart).
    pub fn title_for(&self, window: iced::window::Id) -> String {
        if self.mini.is_some_and(|m| m.id == window) {
            format!("{} · {}", self.language.mini_player(), self.window_title())
        } else if self.video.pip == Some(window) {
            format!(
                "{} · {}",
                self.language.video_pip_title(),
                self.window_title()
            )
        } else {
            self.window_title()
        }
    }

    /// Theme per window: the mini window paints only its capsule.
    pub fn theme_for(&self, window: iced::window::Id) -> iced::Theme {
        if let Some(mini) = self.mini.filter(|m| m.id == window) {
            mini_theme(mini.platform)
        } else if let Some((_, platform)) = self.mini_closing.filter(|(c, _)| *c == window) {
            mini_theme(platform)
        } else if self.main_window == Some(window) {
            self.main_theme()
        } else {
            self.theme()
        }
    }

    /// View per window: the mini player for its window, the app for
    /// every other.
    pub fn view_for(&self, window: iced::window::Id) -> iced::Element<'_, Message> {
        // Every window has its own image cache: each draws the pixel.
        crate::select_text::selectable(self.image_sweep.with_sweep(self.window_view(window)))
    }

    fn window_view(&self, window: iced::window::Id) -> iced::Element<'_, Message> {
        if self.mini.is_some_and(|m| m.id == window) {
            self.mini_view()
        } else if self.video.pip == Some(window) {
            self.video_pip_view()
        } else if self.video.fullscreen {
            self.video_fullscreen_view()
        } else if self.mini_closing.is_some_and(|(c, _)| c == window) {
            iced::widget::Space::new().into()
        } else {
            self.view()
        }
    }

    /// The mini player content (capsule, chips, ticker).
    pub(crate) fn mini_view(&self) -> iced::Element<'_, Message> {
        use iced::widget::{column, container, mouse_area, row, Space};
        use iced::Fill;
        let Some(mini) = self.mini else {
            return Space::new().into();
        };
        if mini.classic && self.classic_active() {
            return self.classic_view();
        }
        let opaque = mini.platform.opaque_window();
        let chips: iced::Element<'_, Message> = if mini.hovered {
            row![
                Space::new().width(Fill),
                self.mini_chip_button(
                    "maximize-2",
                    self.language.mini_open(),
                    Message::MiniRestore
                ),
                self.mini_chip_button("x", self.language.mini_close(), Message::MiniClose),
            ]
            .spacing(6)
            .height(iced::Length::Fixed(MINI_CHIPS_H))
            .into()
        } else {
            Space::new()
                .width(Fill)
                .height(iced::Length::Fixed(MINI_CHIPS_H))
                .into()
        };
        let mut body = column![self.mini_header_row(mini.lyrics, opaque && mini.hovered)];
        if mini.lyrics {
            body = body.push(self.mini_ticker());
        }
        let radius = if opaque {
            MINI_WIN_RADIUS
        } else if mini.lyrics {
            26.0
        } else {
            MINI_PILL_H / 2.0
        };
        // Clipped window (Windows): the capsule fills it at the open
        // height, so showing the lyrics reveals it, never stretches it.
        let body_h = mini_body_h(mini.lyrics || mini.platform.clips_lyrics());
        // The whole capsule is the drag handle: buttons and the seek
        // ring capture their own presses first, so only empty space
        // (art, title, gaps, lyrics) starts a move.
        let capsule: iced::Element<'_, Message> =
            mouse_area(self.mini_capsule(body.into(), radius, body_h, !opaque))
                .on_press(Message::MiniDrag)
                .interaction(iced::mouse::Interaction::Grab)
                .into();
        // Opaque window (Windows): the window is the capsule itself, no
        // chip row or shadow margin (they would paint black).
        let content: iced::Element<'_, Message> = if opaque {
            capsule
        } else {
            container(
                column![chips, capsule]
                    .spacing(MINI_CHIPS_GAP)
                    .width(iced::Length::Fixed(MINI_W)),
            )
            .padding(MINI_MARGIN)
            .width(Fill)
            .height(Fill)
            .into()
        };
        mouse_area(content)
            .on_enter(Message::MiniHover(true))
            .on_exit(Message::MiniHover(false))
            .into()
    }

    /// Opaque window (Windows): Open/Close as small icon buttons in the
    /// header row (in place of the title while hovered), labelled by a
    /// tooltip.
    fn mini_inline_chip(
        &self,
        icon_name: &'static str,
        label: String,
        msg: Message,
    ) -> iced::Element<'static, Message> {
        use iced::widget::{button, text, tooltip};
        tooltip(
            button(ctrl_box(btn_icon(icon_name, 12.0, MINI_GLYPH_SOFT)))
                .style(mini_icon_hover)
                .on_press(msg)
                .padding(5),
            text(label).size(11),
            tooltip::Position::Bottom,
        )
        .gap(6)
        .into()
    }

    fn mini_chip_button(
        &self,
        icon_name: &'static str,
        label: String,
        msg: Message,
    ) -> iced::Element<'static, Message> {
        use iced::widget::{button, row, text};
        button(
            row![
                btn_icon(icon_name, 12.0, MINI_GLYPH_SOFT),
                text(label).size(11),
            ]
            .spacing(6)
            .align_y(iced::alignment::Vertical::Center),
        )
        .style(mini_chip)
        .on_press(msg)
        .padding([5, 10])
        .height(iced::Length::Fixed(MINI_CHIPS_H))
        .into()
    }

    /// Capsule surface: base color, the cover glow, a readability veil,
    /// then the content, all clipped to the same rounded shape.
    fn mini_capsule<'a>(
        &'a self,
        content: iced::Element<'a, Message>,
        radius: f32,
        height: f32,
        shadow: bool,
    ) -> iced::Element<'a, Message> {
        use iced::widget::{container, image, Space, Stack};
        use iced::Fill;
        let blur = self.queue.current().and_then(|t| self.track_blur(t));
        let rounded = move |bg: iced::Color| {
            move |_: &iced::Theme| container::Style {
                background: Some(iced::Background::Color(bg)),
                border: iced::Border::default().rounded(radius),
                ..Default::default()
            }
        };
        // Fixed four slots (surface, glow, veil, content): a changing
        // layer count would rebuild the content on every song change.
        let (glow, veil): (iced::Element<'a, Message>, iced::Element<'a, Message>) = match blur {
            Some(handle) => (
                image(handle)
                    .content_fit(iced::ContentFit::Cover)
                    .filter_method(image::FilterMethod::Linear)
                    .opacity(MINI_GLOW_OPACITY)
                    .border_radius(radius)
                    .width(Fill)
                    .height(Fill)
                    .into(),
                container(Space::new())
                    .style(rounded(MINI_VEIL))
                    .width(Fill)
                    .height(Fill)
                    .into(),
            ),
            None => (Space::new().into(), Space::new().into()),
        };
        let shell = container(Space::new())
            .style(move |_: &iced::Theme| container::Style {
                background: Some(iced::Background::Color(MINI_SURFACE)),
                border: iced::Border {
                    color: ART_FG.scale_alpha(0.08),
                    width: 1.0,
                    radius: radius.into(),
                },
                shadow: if shadow {
                    iced::Shadow {
                        color: tk().shadow.scale_alpha(0.5),
                        offset: iced::Vector::new(0.0, 3.0),
                        blur_radius: 8.0,
                    }
                } else {
                    iced::Shadow::default()
                },
                ..Default::default()
            })
            .width(Fill)
            .height(Fill);
        Stack::with_children(vec![shell.into(), glow, veil, content])
            .width(Fill)
            .height(iced::Length::Fixed(height))
            .into()
    }

    /// Header row: ring art and title, transport,
    /// lyrics toggle; with `inline_chips` (opaque window, hovered) the
    /// Open/Close actions as icon buttons in place of the title.
    fn mini_header_row(&self, lyrics_open: bool, inline_chips: bool) -> iced::Element<'_, Message> {
        use iced::widget::{button, column, container, row, text, text::Wrapping};
        use iced::Fill;
        let current = self.queue.current();
        let title = current.map(|t| t.title.clone()).unwrap_or_default();
        let artist = current.map(|t| t.artist.clone()).unwrap_or_default();
        let duration = self.audio_duration();
        let frac = if duration > 0.0 {
            (self.position_secs / duration) as f32
        } else {
            0.0
        };
        let max = duration.max(0.0) as f32;
        // Inline chips (opaque window, hovered) take the title's place,
        // so neither is squeezed; the title is back once the pointer
        // leaves. The space around them still drags the window.
        let info: iced::Element<'_, Message> = if inline_chips {
            row![
                self.mini_inline_chip(
                    "maximize-2",
                    self.language.mini_open(),
                    Message::MiniRestore
                ),
                self.mini_inline_chip("x", self.language.mini_close(), Message::MiniClose),
            ]
            .spacing(4)
            .into()
        } else {
            column![
                text(truncate_title(&title, MINI_TITLE_CHARS))
                    .size(13)
                    .font(bold_font())
                    .wrapping(Wrapping::None),
                text(truncate_title(&artist, MINI_TITLE_CHARS))
                    .size(11)
                    .color(MINI_ARTIST)
                    .wrapping(Wrapping::None),
            ]
            .spacing(2)
            .into()
        };
        let handle = row![
            self.mini_ring_art(frac, max),
            container(info).width(Fill).clip(true),
        ]
        .spacing(10.0 - MINI_RING_PAD)
        .align_y(iced::alignment::Vertical::Center);
        let lyrics_btn: iced::Element<'_, Message> = if lyrics_open {
            button(ctrl_box(btn_icon("mic-vocal", 14.0, ART_FG)))
                .style(accent_button)
                .on_press(Message::MiniToggleLyrics)
                .padding(7)
                .into()
        } else {
            mini_icon_button("mic-vocal", Message::MiniToggleLyrics).into()
        };
        let controls = row![
            handle,
            mini_icon_button("skip-back", Message::Prev),
            button(ctrl_box(self.play_glyph(16.0, MINI_PLAY_GLYPH)))
                .style(mini_play_button)
                .on_press(Message::TogglePause)
                .padding(9),
            mini_icon_button("skip-forward", Message::Next),
            lyrics_btn,
        ]
        .spacing(6)
        .align_y(iced::alignment::Vertical::Center);
        container(controls)
            .padding(iced::Padding {
                top: 0.0,
                right: 10.0,
                bottom: 0.0,
                left: 4.0 - MINI_RING_PAD,
            })
            .height(iced::Length::Fixed(MINI_PILL_H))
            .align_y(iced::alignment::Vertical::Center)
            .into()
    }

    /// Ring cover downscale for the current song, once its hero art is
    /// on disk (the hero is fetched when a song starts; run on Tick).
    pub(crate) fn mini_cover_task(&mut self) -> iced::Task<Message> {
        if self.mini.is_none() {
            return iced::Task::none();
        }
        let Some(url) = self.queue.current().and_then(|t| self.hero_art_for(t)) else {
            return iced::Task::none();
        };
        if self.mini_cover.as_ref().is_some_and(|(u, _)| *u == url)
            || self.mini_cover_loading.as_ref() == Some(&url)
        {
            return iced::Task::none();
        }
        let Some(path) = artwork_path_for(&url).filter(|p| std::path::Path::new(p).exists()) else {
            return iced::Task::none();
        };
        self.mini_cover_loading = Some(url.clone());
        iced::Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    let img = image::open(&path).ok()?;
                    Some(
                        img.resize_to_fill(
                            MINI_COVER_PX,
                            MINI_COVER_PX,
                            image::imageops::FilterType::Triangle,
                        )
                        .to_rgba8()
                        .into_raw(),
                    )
                })
                .await
                .ok()
                .flatten()
            },
            move |rgba| Message::MiniCoverReady {
                url: url.clone(),
                rgba,
            },
        )
    }

    pub(crate) fn mini_cover_ready(&mut self, url: String, rgba: Option<Vec<u8>>) {
        if self.mini_cover_loading.as_ref() == Some(&url) {
            self.mini_cover_loading = None;
        }
        if let Some(rgba) = rgba {
            let handle = iced::widget::image::Handle::from_rgba(MINI_COVER_PX, MINI_COVER_PX, rgba);
            self.mini_cover = Some((url, handle));
        }
    }

    /// Round cover inside the progress ring (fixed size placeholder
    /// until the art lands, so the row never jumps). The filtered hero
    /// downscale (`mini_cover`) keeps it sharp on hidpi screens; the
    /// 120px row raster is only the fallback until it lands.
    fn mini_ring_art(&self, frac: f32, max: f32) -> iced::Element<'_, Message> {
        use iced::widget::{canvas, container, image, Stack};
        let handle = self.queue.current().and_then(|t| {
            let hero = self.hero_art_for(t);
            self.mini_cover
                .as_ref()
                .filter(|(u, _)| hero.as_ref() == Some(u))
                .map(|(_, h)| h.clone())
                .or_else(|| {
                    self.art_url_for(t, MINI_ART)
                        .and_then(|u| self.art_handle(&u))
                })
        });
        let art: iced::Element<'_, Message> = match handle {
            Some(h) => image(h)
                .content_fit(iced::ContentFit::Cover)
                .border_radius(MINI_ART / 2.0)
                .width(iced::Length::Fixed(MINI_ART))
                .height(iced::Length::Fixed(MINI_ART))
                .into(),
            None => container(btn_icon("music", 16.0, tk().text_muted))
                .style(|_: &iced::Theme| container::Style {
                    background: Some(iced::Background::Color(MINI_ART_EMPTY)),
                    border: iced::Border::default().rounded(MINI_ART / 2.0),
                    ..Default::default()
                })
                .width(iced::Length::Fixed(MINI_ART))
                .height(iced::Length::Fixed(MINI_ART))
                .center_x(iced::Length::Fixed(MINI_ART))
                .center_y(iced::Length::Fixed(MINI_ART))
                .into(),
        };
        Stack::with_children(vec![
            canvas(ProgressRing { frac, max })
                .width(iced::Length::Fixed(MINI_RING_BOX))
                .height(iced::Length::Fixed(MINI_RING_BOX))
                .into(),
            container(art)
                .center_x(iced::Length::Fixed(MINI_RING_BOX))
                .center_y(iced::Length::Fixed(MINI_RING_BOX))
                .into(),
        ])
        .width(iced::Length::Fixed(MINI_RING_BOX))
        .height(iced::Length::Fixed(MINI_RING_BOX))
        .into()
    }

    /// Unsynced lyrics in the ticker: every line wrapped (never cut),
    /// blank lines kept as stanza gaps, scrolled by hand with the slim
    /// bar that shows on hover.
    fn mini_plain_lyrics(&self, plain: &str) -> iced::Element<'_, Message> {
        use iced::widget::{column, scrollable, text, text::Wrapping, Space};
        use iced::Fill;
        let lines: Vec<iced::Element<'_, Message>> = plain
            .trim()
            .lines()
            .map(str::trim)
            .map(|l| -> iced::Element<'_, Message> {
                if l.is_empty() {
                    Space::new().height(iced::Length::Fixed(6.0)).into()
                } else {
                    self.verse_with_romaji(
                        text(l.to_string())
                            .size(13)
                            .color(ART_FG.scale_alpha(0.72))
                            .align_x(iced::alignment::Horizontal::Center)
                            .wrapping(Wrapping::WordOrGlyph)
                            .width(Fill),
                        l,
                        13.0,
                        tk().text.scale_alpha(0.72),
                        iced::alignment::Horizontal::Center,
                    )
                }
            })
            .collect();
        scrollable(column(lines).spacing(6).padding(iced::Padding {
            right: 10.0,
            ..iced::Padding::ZERO
        }))
        .direction(scrollable::Direction::Vertical(slim_bar()))
        .style(|t, s| slim_scroll_alpha(t, s, 0.0))
        .width(Fill)
        .height(Fill)
        .into()
    }

    /// Five-line synced ticker: the current verse large and white, its
    /// neighbors smaller and fading with distance. Unsynced lyrics,
    /// instrumentals, loading and empty states show one quiet line.
    fn mini_ticker(&self) -> iced::Element<'_, Message> {
        use iced::widget::{container, text};
        use iced::Fill;
        let id = self.queue.current().map(|t| t.id.clone());
        let notice = |s: String| -> iced::Element<'_, Message> {
            text(s)
                .size(13)
                .color(tk().text_muted)
                .align_x(iced::alignment::Horizontal::Center)
                .into()
        };
        let body: iced::Element<'_, Message> = match id.as_deref() {
            None => notice(self.language.nothing_playing()),
            Some(id) => match self.lyrics_display_entry(id) {
                Some((_, cached)) if cached.instrumental => notice(self.language.instrumental()),
                Some((_, cached)) if !cached.synced.is_empty() => {
                    let visible: Vec<&str> = cached
                        .synced
                        .iter()
                        .map(|l| l.text.trim())
                        .filter(|t| !t.is_empty())
                        .collect();
                    // Romaji and/or translation under each verse.
                    let notes: Vec<Option<std::borrow::Cow<'_, str>>> =
                        visible.iter().map(|l| self.lyric_note(l)).collect();
                    let romaji: Vec<Option<&str>> = notes.iter().map(|n| n.as_deref()).collect();
                    let at = self.lyric_cursor_at(id);
                    // Word timing of the current verse (karaoke sweep).
                    let current = at.and_then(|at| {
                        cached
                            .synced
                            .iter()
                            .filter(|l| !l.text.trim().is_empty())
                            .nth(at)
                    });
                    let sung = current.and_then(|l| {
                        l.sung_levels(
                            self.karaoke_pos_ms(),
                            KARAOKE_EDGE_CHARS,
                            KARAOKE_MIN_FADE_MS,
                        )
                    });
                    // Its romaji sweeps along (own timing or following).
                    let romaji_sung =
                        current.and_then(|l| self.note_sung_levels(l, sung.as_deref()));
                    return self.mini_wheel(
                        &visible,
                        &romaji,
                        at,
                        sung.as_deref(),
                        romaji_sung.as_deref(),
                    );
                }
                // Plain lyrics carry no timing: the whole text, wrapped,
                // static and scrollable by hand, so the ticker never
                // pretends to follow. Keyed by song, so a new song
                // starts at the top.
                Some((_, cached)) => iced::widget::keyed_column([(
                    {
                        use std::hash::{Hash, Hasher};
                        let mut h = std::collections::hash_map::DefaultHasher::new();
                        id.hash(&mut h);
                        h.finish()
                    },
                    self.mini_plain_lyrics(&cached.plain),
                )])
                .height(Fill)
                .into(),
                None if self.lyrics_fetch_pending(id) => notice(
                    self.language
                        .loading_lyrics(self.lyrics_shown_provider(id).label()),
                ),
                None => notice(self.language.no_lyrics()),
            },
        };
        container(body)
            .padding([MINI_TICKER_PAD.0, MINI_TICKER_PAD.1])
            .width(Fill)
            .height(iced::Length::Fixed(MINI_LYRICS_H))
            .center_x(Fill)
            .center_y(iced::Length::Fixed(MINI_LYRICS_H))
            .clip(true)
            .into()
    }
}
