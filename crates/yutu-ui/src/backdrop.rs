//! yutu-ui backdrop: the Windows 11 system backdrop (Mica, Mica Alt,
//! Acrylic) behind the main window.
//!
//! Rules:
//! - Windows only. The setting is hidden elsewhere, and the pick stays
//!   stored but is never applied there.
//! - The see-through surface is decided once, at launch, from the
//!   saved pick (`startup_composition_surface`): only then is the main
//!   window created transparent and does the patched `iced_wgpu` draw
//!   through a DirectComposition swapchain (the only DX12 surface with
//!   alpha). With the default (off) Windows runs stock iced. A backdrop
//!   picked later needs a relaunch (Settings offers it); turning it off
//!   applies at once (opaque frames).
//! - DWM decides: `apply_backdrop` answers whether the material is
//!   live (`Message::BackdropApplied`). Only then does the main window
//!   clear see-through (`BACKDROP_THEME`, `window_style`) and do the
//!   window and docked panel fills thin out (`theme::window_fill`,
//!   `panel_fill`). A refusal (Windows 10, Windows 11 before 22H2)
//!   keeps the opaque look and Settings says what is needed.
//! - The backdrop is asked for again when the main window reopens
//!   (mini player hand back) and when the theme switches light/dark
//!   (the material and title bar follow it).
//! - The window, docked panels and player bar thin out; the page glow
//!   and a theme picture yield to the material. Floating panels, menus,
//!   dialogs and cards stay opaque. Music video full screen keeps the
//!   window opaque.

#[allow(unused_imports)]
use super::*;
use yutu_core::backdrop::WindowBackdrop;
use yutu_core::LibraryStore;

/// iced theme name of the main window while a backdrop is live: the
/// daemon style clears exactly that window see-through.
pub(crate) const BACKDROP_THEME: &str = "yutu-mux backdrop";

/// Daemon style: each window's own clear color, see-through for the
/// main window while a backdrop is live.
pub(crate) fn window_style(_: &AppState, theme: &iced::Theme) -> iced::theme::Style {
    use iced::theme::Base;
    let mut style = theme.base();
    if theme.name() == BACKDROP_THEME {
        style.background_color = iced::Color::TRANSPARENT;
    }
    style
}

impl AppState {
    /// The backdrop pick (Settings, `ctl theme backdrop`): saved, then
    /// `backdrop_sync` asks DWM for it. Off goes opaque right away.
    pub(crate) fn set_window_backdrop(&mut self, pick: WindowBackdrop) {
        self.sort_menu = None;
        self.window_backdrop = pick;
        if let Ok(store) = LibraryStore::open(&self.library_path) {
            let _ = store.set_pref("window_backdrop", pick.key());
        }
        if !pick.is_on() {
            self.backdrop_applied(pick, false);
        }
    }

    /// DWM's answer for `pick`; an answer for an older pick is dropped.
    pub(crate) fn backdrop_applied(&mut self, pick: WindowBackdrop, live: bool) {
        if pick != self.window_backdrop {
            return;
        }
        self.backdrop_live = live && pick.is_on();
        set_live_backdrop(self.backdrop_live.then_some(pick));
    }

    /// Settings: a backdrop is picked but this run started without the
    /// see-through surface (picked after launch), so it needs a relaunch.
    pub(crate) fn backdrop_needs_relaunch(&self) -> bool {
        cfg!(target_os = "windows") && self.window_backdrop.is_on() && !composition_surface()
    }

    /// Settings note: a backdrop is picked but this Windows refused it.
    pub(crate) fn backdrop_unsupported(&self) -> bool {
        self.window_backdrop.is_on()
            && !self.backdrop_needs_relaunch()
            && !self.backdrop_live
            && self
                .backdrop_asked
                .is_some_and(|(_, pick, _)| pick == self.window_backdrop)
    }

    /// The main window's iced theme: the app theme, renamed while a
    /// backdrop is live so `window_style` clears it see-through.
    pub(crate) fn main_theme(&self) -> iced::Theme {
        let theme = self.theme();
        if !self.backdrop_live || self.video.fullscreen {
            return theme;
        }
        iced::Theme::custom(BACKDROP_THEME, theme.palette())
    }

    /// First ask for a just-opened main window (chained after its open
    /// task, so the window exists when DWM is asked).
    pub(crate) fn backdrop_first_ask(&mut self, id: iced::window::Id) -> iced::Task<Message> {
        if !cfg!(target_os = "windows") {
            return iced::Task::none();
        }
        self.backdrop_ask(id)
    }

    /// Ask again when the pick or light/dark changed since the last ask
    /// for the open main window (after its first ask only).
    pub(crate) fn backdrop_sync(&mut self) -> Option<iced::Task<Message>> {
        let id = self.main_window.filter(|_| !self.main_closed)?;
        let (asked_id, pick, dark) = self.backdrop_asked?;
        if asked_id != id || (pick == self.window_backdrop && dark == !tk().light) {
            return None;
        }
        Some(self.backdrop_ask(id))
    }

    fn backdrop_ask(&mut self, id: iced::window::Id) -> iced::Task<Message> {
        let pick = self.window_backdrop;
        let dark = !tk().light;
        self.backdrop_asked = Some((id, pick, dark));
        // Without the see-through surface the material could never show
        // (and a see-through clear would paint black): DWM is not asked.
        #[cfg(target_os = "windows")]
        if composition_surface() {
            iced::window::run(id, move |w| {
                yutu_desktop::windows_window::apply_backdrop(w, pick, dark)
            })
            .map(move |live| Message::BackdropApplied(pick, live))
        } else {
            iced::Task::none()
        }
        #[cfg(not(target_os = "windows"))]
        {
            iced::Task::none()
        }
    }
}

/// Whether this run draws through the see-through (DirectComposition)
/// surface: Windows with a backdrop picked at launch.
pub(crate) fn composition_surface() -> bool {
    iced_wgpu::window::compositor::composition_surface()
}

/// At launch, before the first window: the see-through surface only
/// when a backdrop is picked (Windows only; a no-op elsewhere).
pub(crate) fn startup_composition_surface(saved_pick: Option<&str>) {
    let pick = saved_pick
        .and_then(WindowBackdrop::parse)
        .unwrap_or_default();
    iced_wgpu::window::compositor::use_composition_surface(
        cfg!(target_os = "windows") && pick.is_on(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> AppState {
        let path = std::env::temp_dir().join(format!(
            "yutu-backdrop-test-{}-{}.db",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let (mut s, _) = AppState::with_library_path(path.to_string_lossy().into_owned());
        s.main_window = Some(iced::window::Id::unique());
        s.main_closed = false;
        s
    }

    #[test]
    fn only_the_backdrop_theme_clears_see_through() {
        let s = state();
        let plain = window_style(&s, &s.theme());
        assert_eq!(plain.background_color, tk().window);
        let see_through = window_style(
            &s,
            &iced::Theme::custom(BACKDROP_THEME, s.theme().palette()),
        );
        assert_eq!(see_through.background_color, iced::Color::TRANSPARENT);
    }

    #[test]
    fn fills_stay_opaque_until_dwm_says_live() {
        let mut s = state();
        s.set_window_backdrop(WindowBackdrop::Mica);
        assert_eq!(window_fill(), tk().window);
        assert_eq!(panel_fill(), tk().panel);
        // The bar is glass over the page either way.
        let bar = player_bar_fill().a;
        assert_eq!(s.main_theme().to_string(), s.theme().to_string());

        s.backdrop_applied(WindowBackdrop::Mica, true);
        assert!(s.backdrop_live);
        assert!(window_fill().a < tk().window.a);
        assert!(panel_fill().a < tk().panel.a);
        assert!(window_fill().a < panel_fill().a, "panels read as layers");
        // The window matches the title bar (bare material) in every mode.
        for b in [
            WindowBackdrop::Mica,
            WindowBackdrop::MicaAlt,
            WindowBackdrop::Acrylic,
        ] {
            assert_eq!(backdrop_alphas(b).0, 0.0);
        }
        assert!(player_bar_fill().a <= bar);
        // The page glow yields to the material (its fade would leave
        // the band's edge showing over a see-through window).
        assert!(s.page_backdrop_layer().is_none());
        assert_eq!(s.main_theme().to_string(), BACKDROP_THEME);
        // Music video full screen keeps the window opaque.
        s.video.fullscreen = true;
        assert_ne!(s.main_theme().to_string(), BACKDROP_THEME);
        s.video.fullscreen = false;

        // Off goes opaque at once, before DWM answers.
        s.set_window_backdrop(WindowBackdrop::Off);
        assert!(!s.backdrop_live);
        assert_eq!(window_fill(), tk().window);
        assert_eq!(live_backdrop(), None);
    }

    #[test]
    fn a_stale_answer_is_dropped() {
        let mut s = state();
        s.set_window_backdrop(WindowBackdrop::Acrylic);
        s.backdrop_applied(WindowBackdrop::Mica, true);
        assert!(!s.backdrop_live);
        assert_eq!(live_backdrop(), None);
    }

    #[test]
    fn pick_persists_across_restarts() {
        let mut s = state();
        s.set_window_backdrop(WindowBackdrop::MicaAlt);
        let (again, _) = AppState::with_library_path(s.library_path.clone());
        assert_eq!(again.window_backdrop, WindowBackdrop::MicaAlt);
        set_live_backdrop(None);
    }

    #[test]
    fn sync_asks_again_only_after_a_change() {
        let mut s = state();
        // Nothing before the window's first ask (it may not exist yet).
        assert!(s.backdrop_sync().is_none());
        let id = s.main_window.unwrap();
        s.backdrop_asked = Some((id, WindowBackdrop::Off, !tk().light));
        assert!(s.backdrop_sync().is_none(), "unchanged");
        s.set_window_backdrop(WindowBackdrop::Mica);
        assert!(s.backdrop_sync().is_some());
        assert_eq!(
            s.backdrop_asked,
            Some((id, WindowBackdrop::Mica, !tk().light))
        );
        assert!(s.backdrop_sync().is_none(), "asked once");
        // A light/dark switch asks again (material follows the mode).
        s.backdrop_asked = Some((id, WindowBackdrop::Mica, tk().light));
        assert!(s.backdrop_sync().is_some());
        // A closed main window is left alone.
        s.backdrop_asked = Some((id, WindowBackdrop::Off, !tk().light));
        s.main_closed = true;
        assert!(s.backdrop_sync().is_none());
        set_live_backdrop(None);
    }

    #[test]
    fn refusal_shows_the_settings_note() {
        let mut s = state();
        let id = s.main_window.unwrap();
        s.set_window_backdrop(WindowBackdrop::Mica);
        assert!(!s.backdrop_unsupported(), "not asked yet");
        s.backdrop_asked = Some((id, WindowBackdrop::Mica, true));
        s.backdrop_applied(WindowBackdrop::Mica, false);
        assert!(s.backdrop_unsupported());
        s.backdrop_applied(WindowBackdrop::Mica, true);
        assert!(!s.backdrop_unsupported());
        s.set_window_backdrop(WindowBackdrop::Off);
        assert!(!s.backdrop_unsupported());
    }

    #[test]
    fn messages_and_ctl_reach_the_pick() {
        let mut s = state();
        let _ = s.update(Message::WindowBackdropSelected(WindowBackdrop::Acrylic));
        assert_eq!(s.window_backdrop, WindowBackdrop::Acrylic);
        let _ = s.update(Message::BackdropApplied(WindowBackdrop::Acrylic, true));
        assert!(s.backdrop_live);
        let _ = s.update(Message::WindowBackdropSelected(WindowBackdrop::Off));
        assert!(!s.backdrop_live);
        set_live_backdrop(None);
    }

    /// The see-through surface is Windows-only and opt-in: elsewhere a
    /// saved pick never turns it on, so no relaunch is ever offered.
    #[test]
    fn composition_surface_is_windows_only_and_opt_in() {
        startup_composition_surface(None);
        assert!(!composition_surface());
        startup_composition_surface(Some("off"));
        assert!(!composition_surface());
        startup_composition_surface(Some("mica"));
        assert_eq!(composition_surface(), cfg!(target_os = "windows"));
        let mut s = state();
        s.set_window_backdrop(WindowBackdrop::Mica);
        assert!(!s.backdrop_needs_relaunch() || cfg!(target_os = "windows"));
        startup_composition_surface(None);
        set_live_backdrop(None);
    }

    /// The Settings row (Windows only in the app) renders anywhere:
    /// its menu lists Off and the three materials, a pick dispatches,
    /// and a refusal shows the version note.
    #[test]
    fn settings_row_picks_through_the_real_widgets() {
        use crate::settings::SettingItem;
        let mut s = state();
        s.language = Language::English;
        assert_eq!(
            s.settings_items().contains(&SettingItem::Backdrop),
            cfg!(target_os = "windows")
        );
        let size = iced::Size::new(600.0, 400.0);
        let mut sim = iced_test::Simulator::with_size(
            iced::Settings::default(),
            size,
            s.setting_view(SettingItem::Backdrop),
        );
        assert!(sim.find("Window backdrop").is_ok());
        sim.click("Off").expect("the select shows the pick");
        let msgs: Vec<Message> = sim.into_messages().collect();
        assert!(msgs
            .iter()
            .any(|m| matches!(m, Message::OpenSelectMenu(SelectMenu::WindowBackdrop))));

        s.sort_menu = Some(SelectMenu::WindowBackdrop);
        let mut sim = iced_test::Simulator::with_size(
            iced::Settings::default(),
            size,
            s.setting_view(SettingItem::Backdrop),
        );
        sim.click("Mica Alt").expect("menu row");
        let msgs: Vec<Message> = sim.into_messages().collect();
        assert!(msgs
            .iter()
            .any(|m| matches!(m, Message::WindowBackdropSelected(WindowBackdrop::MicaAlt))));

        s.sort_menu = None;
        let id = s.main_window.unwrap();
        s.set_window_backdrop(WindowBackdrop::Acrylic);
        s.backdrop_asked = Some((id, WindowBackdrop::Acrylic, true));
        s.backdrop_applied(WindowBackdrop::Acrylic, false);
        let mut sim = iced_test::Simulator::with_size(
            iced::Settings::default(),
            size,
            s.setting_view(SettingItem::Backdrop),
        );
        assert!(sim.find("Acrylic").is_ok());
        assert!(sim.find("Needs Windows 11 version 22H2 or later").is_ok());
        // Search finds it by the material names.
        assert!(s.setting_keywords(SettingItem::Backdrop).contains("mica"));
    }
}
