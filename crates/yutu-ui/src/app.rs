//! yutu-ui app: split from lib.rs (no behavior change).

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use pointing_slider::pointing_slider;
#[allow(unused_imports)]
use row_button::row_button;
#[allow(unused_imports)]
use std::collections::{HashMap, HashSet};
#[allow(unused_imports)]
use yutu_core::{
    forgotten_favorites, history_section, should_scrobble, weekly_mix, Album, Artist, HistoryEntry,
    HistorySection, LibraryStore, LyricsProvider, LyricsResult, Playlist, PlaylistHit,
    QueueSnapshot, SearchAll, SearchResults, TopKind, Track,
};
#[cfg(feature = "mpv")]
#[allow(unused_imports)]
use yutu_player::MpvBackend;
#[allow(unused_imports)]
use yutu_player::{EqPreset, Queue, RodioBackend, BAND_COUNT, MAX_GAIN_DB, MIN_GAIN_DB};

/// Window identity for taskbar/dock matching: the application id must
/// equal the .desktop basename (`yutu-mux`) so the running window picks
/// up the installed icon on X11 (WM_CLASS) and Wayland (app_id). Iced
/// leaves it empty by default, which strands Wayland windows with a
/// generic icon. Other platforms keep the default settings.
pub(crate) fn window_settings() -> iced::window::Settings {
    // Title-bar/taskbar icon (the Windows caption row, X11 hints): the
    // exe-embedded .ico only brands Explorer entries, the live window
    // needs its own icon or the OS shows the generic placeholder.
    // Shared source with the Linux icon theme entries (no forked art);
    // a corrupt PNG falls back to the OS default icon, never a panic.
    // Format is guessed from the PNG magic bytes, so no extra decoder
    // dependency is needed.
    let icon = iced::window::icon::from_file_data(
        include_bytes!("../../../packaging/linux/icons/hicolor/64x64/apps/yutu-mux.png"),
        None,
    )
    .ok();
    #[cfg(target_os = "linux")]
    {
        iced::window::Settings {
            icon,
            min_size: Some(iced::Size::new(MIN_WINDOW_W, MIN_WINDOW_H)),
            platform_specific: iced::window::settings::PlatformSpecific {
                application_id: "yutu-mux".into(),
                ..Default::default()
            },
            ..Default::default()
        }
    }
    // macOS: no title bar band. The content runs under a transparent
    // title bar and the traffic lights float in the window's top-left
    // corner, in the top strip above the panels (`MAC_TOP_PAD`).
    // The window title still names the song in the Window menu and
    // Mission Control.
    #[cfg(target_os = "macos")]
    {
        iced::window::Settings {
            icon,
            min_size: Some(iced::Size::new(MIN_WINDOW_W, MIN_WINDOW_H)),
            platform_specific: iced::window::settings::PlatformSpecific {
                title_hidden: true,
                titlebar_transparent: true,
                fullsize_content_view: true,
            },
            ..Default::default()
        }
    }
    // Windows: created transparent when this run uses the see-through
    // surface (a backdrop was picked at launch, `backdrop.rs`); every
    // frame stays opaque until DWM accepts the material.
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        iced::window::Settings {
            icon,
            min_size: Some(iced::Size::new(MIN_WINDOW_W, MIN_WINDOW_H)),
            transparent: composition_surface(),
            ..Default::default()
        }
    }
}

impl AppState {
    /// Open the main window (at boot, and again when the mini player
    /// hands the app back) and track it.
    pub(crate) fn open_main_window(
        &mut self,
        settings: iced::window::Settings,
    ) -> iced::Task<Message> {
        let (main, open) = iced::window::open(settings);
        self.main_window = Some(main);
        self.main_closed = false;
        #[cfg(target_os = "macos")]
        {
            self.mac_lights_x = None;
        }
        // Its position (where reported) centers the mini player's
        // first open; later moves arrive as window events.
        let open = open
            .then(iced::window::position)
            .map(|at| at.map_or(Message::NoOp, Message::MainMoved));
        // Windows: the backdrop once the window exists.
        let open = open.chain(self.backdrop_first_ask(main));
        // macOS: mouse utilities send back/forward as swipes.
        #[cfg(target_os = "macos")]
        let open = open.chain(crate::macos_nav::install(main));
        open
    }
}

/// Run the app. `control` opens the local control socket
/// (`yutu_core::control`) so scripts and agents can drive it.
pub fn run(mpris: Option<yutu_desktop::SharedPlayer>, control: bool) -> iced::Result {
    // Before any text shapes: bounded glyph fallback (see the fn).
    install_font_fallback();
    // Display startup: the bundled Adwaita Sans variable face always
    // registers (the System pick just leaves it unused) and the stored
    // family picks the renderer default. Scale reads live state, so
    // the slider applies instantly; the family is startup-fixed.
    let store = LibraryStore::open(&default_library_path()).ok();
    let pref = |key: &str| store.as_ref().and_then(|s| s.get_pref(key).unwrap_or(None));
    // Windows backdrop: the renderer surface is fixed at startup.
    startup_composition_surface(pref("window_backdrop").as_deref());
    let mut startup_family = pref("font_family")
        .map(|raw| FontFamily::parse(&raw))
        .unwrap_or(FontFamily::Adwaita);
    // The active theme's font (saved when the theme was applied) wins
    // over the Font setting; a font file registers with the renderer.
    let theme_font_raw = pref(THEME_FONT_PREF).unwrap_or_default();
    let lyrics_font_raw = pref(THEME_LYRICS_FONT_PREF).unwrap_or_default();
    let mut theme_font_bytes: Vec<&'static [u8]> = Vec::new();
    if let Some((family, files)) = startup_theme_font(&theme_font_raw) {
        startup_family = family;
        theme_font_bytes.extend(files);
    }
    if let Some((family, files)) = startup_theme_font(&lyrics_font_raw) {
        let _ = crate::fonts::LYRICS_FONT.set(family);
        theme_font_bytes.extend(files);
    }
    let _ = STARTUP_THEME_FONTS.set([theme_font_raw, lyrics_font_raw]);
    let _ = EFFECTIVE_FONT.set(startup_family);
    let _ = TEXT_BOOST.set(detect_text_boost());
    // A daemon instead of a single-window application: the mini player
    // is a second window. The main window opens at boot and closing it
    // quits (see `Message::WindowClosed`).
    let app = iced::daemon(
        move || {
            let (mut state, task) = AppState::new();
            state.mpris = mpris.clone();
            state.control_enabled = control;
            state.publish_mpris();
            let open = state.open_main_window(window_settings());
            (state, iced::Task::batch([open, task]))
        },
        AppState::update,
        AppState::view_for,
    )
    .title(AppState::title_for);
    let app = crate::fonts::bundled_fonts()
        .into_iter()
        .chain(theme_font_bytes.into_iter().map(std::borrow::Cow::Borrowed))
        .fold(app, |app, face| app.font(face));
    app.default_font(body_font())
        .scale_factor(|state: &AppState, _window| clamp_scale(state.ui_scale))
        .theme(AppState::theme_for)
        .style(window_style)
        .subscription(AppState::subscription)
        .run()
}

#[cfg(target_os = "macos")]
impl AppState {
    /// Place the main window's traffic lights in line with the left
    /// panel when the spot changed (theme density, UI scale) or AppKit
    /// laid them out again (resize, reopen).
    pub(crate) fn traffic_lights_sync(&mut self) -> Option<iced::Task<Message>> {
        let id = self.main_window?;
        if self.main_closed {
            return None;
        }
        let x = traffic_lights_x(density_pads().0, clamp_scale(self.ui_scale));
        if self.mac_lights_x == Some(x) {
            return None;
        }
        self.mac_lights_x = Some(x);
        Some(
            iced::window::run(id, move |w| {
                yutu_desktop::macos_window::place_traffic_lights(w, f64::from(x));
            })
            .discard(),
        )
    }
}
