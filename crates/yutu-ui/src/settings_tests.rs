//! The header account menu and the Settings dialog: menu entries for
//! each session state, opening and closing, section picks, search,
//! Esc order, and the profile's lifecycle.

use super::*;
use crate::account::AccountMsg;
#[cfg(feature = "innertube")]
use crate::account::Profile;
use crate::settings::{SectionGeom, SettingItem, SettingsMsg, SettingsSection};
#[allow(unused_imports)]
use yutu_core::LibraryStore;

const SIZE: iced::Size = iced::Size::new(1280.0, 800.0);

fn test_state() -> AppState {
    let path = std::env::temp_dir().join(format!(
        "yutu-settings-test-{}-{}.db",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let (mut s, _) = AppState::with_library_path(path.to_string_lossy().into_owned());
    s.language = Language::English;
    s.window = Some(SIZE);
    #[cfg(feature = "innertube")]
    {
        s.cookie_logged_in = false;
        s.logged_in = false;
    }
    s
}

fn sim_messages(s: &AppState, click: &str) -> Vec<Message> {
    let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), SIZE, s.view());
    sim.click(click)
        .unwrap_or_else(|_| panic!("`{click}` is on screen"));
    sim.into_messages().collect()
}

fn open_settings(s: &mut AppState, section: Option<SettingsSection>) {
    let _ = s.update(Message::Settings(SettingsMsg::Open(section)));
}

#[test]
fn account_menu_toggles_and_opens_settings() {
    let mut s = test_state();
    let _ = s.update(Message::Account(AccountMsg::Menu(None)));
    assert!(s.account.menu_open);
    {
        let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), SIZE, s.view());
        assert!(sim.find("Not signed in").is_ok(), "signed out says so");
    }
    let msgs = sim_messages(&s, "Settings");
    assert!(
        msgs.iter()
            .any(|m| matches!(m, Message::Account(AccountMsg::OpenSettings))),
        "{msgs:?}"
    );
    let _ = s.update(Message::Account(AccountMsg::OpenSettings));
    assert!(!s.account.menu_open, "the menu closes behind the dialog");
    assert!(s.settings.open);
    // Toggling twice closes it; Esc closes it too.
    let _ = s.update(Message::Settings(SettingsMsg::Close));
    let _ = s.update(Message::Account(AccountMsg::Menu(None)));
    let _ = s.update(Message::Account(AccountMsg::Menu(None)));
    assert!(!s.account.menu_open);
    let _ = s.update(Message::Account(AccountMsg::Menu(Some(true))));
    let _ = s.update(Message::CloseContext);
    assert!(!s.account.menu_open);
}

#[cfg(feature = "innertube")]
#[test]
fn signed_out_menu_offers_google_sign_in() {
    let mut s = test_state();
    s.sign_in_helper = Some(std::path::PathBuf::from("/nonexistent/yutu-mux-login"));
    let _ = s.update(Message::Account(AccountMsg::Menu(Some(true))));
    let msgs = sim_messages(&s, "Sign in with Google");
    assert!(
        msgs.iter()
            .any(|m| matches!(m, Message::Account(AccountMsg::SignIn))),
        "{msgs:?}"
    );
    // Without the sign-in window the row stays, inert.
    s.sign_in_helper = None;
    let msgs = sim_messages(&s, "Sign in with Google");
    assert!(
        !msgs
            .iter()
            .any(|m| matches!(m, Message::Account(AccountMsg::SignIn))),
        "{msgs:?}"
    );
}

#[cfg(feature = "innertube")]
#[test]
fn signed_in_menu_shows_the_account_and_signs_out_with_a_confirm() {
    let mut s = test_state();
    s.cookie_logged_in = true;
    s.account.profile = Some(Profile {
        name: "Jane Doe".into(),
        handle: Some("@jane".into()),
        photo_url: None,
    });
    let _ = s.update(Message::Account(AccountMsg::Menu(Some(true))));
    {
        let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), SIZE, s.view());
        assert!(sim.find("Jane Doe").is_ok());
        assert!(sim.find("@jane").is_ok());
        assert!(sim.find("Sign in with Google").is_err());
    }
    let msgs = sim_messages(&s, "Sign out");
    assert!(
        msgs.iter()
            .any(|m| matches!(m, Message::Account(AccountMsg::SignOut))),
        "{msgs:?}"
    );
    let _ = s.update(Message::Account(AccountMsg::SignOut));
    assert!(!s.account.menu_open);
    assert!(s.pending_signout, "sign out asks first");
}

#[cfg(feature = "innertube")]
#[test]
fn profile_is_dropped_once_signed_out() {
    let mut s = test_state();
    s.cookie_logged_in = true;
    s.account.profile = Some(Profile {
        name: "Jane".into(),
        ..Default::default()
    });
    s.account.profile_gen = Some(s.session_gen);
    let _ = s.account_tick(std::time::Instant::now());
    assert!(s.account.profile.is_some(), "read for this session: kept");
    s.cookie_logged_in = false;
    let _ = s.account_tick(std::time::Instant::now());
    assert!(s.account.profile.is_none());
    let store = LibraryStore::open(&s.library_path).unwrap();
    assert_eq!(
        store
            .get_pref(crate::account::ACCOUNT_PROFILE_PREF)
            .unwrap()
            .as_deref(),
        Some("")
    );
}

#[cfg(feature = "innertube")]
#[test]
fn profile_answers_from_another_session_are_ignored() {
    let mut s = test_state();
    s.cookie_logged_in = true;
    s.account.busy = true;
    let stale = s.session_gen;
    s.session_gen += 1;
    let _ = s.update(Message::Account(AccountMsg::Loaded {
        gen: stale,
        result: Ok(yutu_core::AccountInfo {
            name: "Old".into(),
            handle: None,
            photo_url: None,
        }),
    }));
    assert!(s.account.profile.is_none());
    assert!(!s.account.busy);
    let _ = s.update(Message::Account(AccountMsg::Loaded {
        gen: s.session_gen,
        result: Ok(yutu_core::AccountInfo {
            name: "Jane".into(),
            handle: Some("@jane".into()),
            photo_url: None,
        }),
    }));
    assert_eq!(
        s.account.profile.as_ref().map(|p| p.name.as_str()),
        Some("Jane")
    );
    assert_eq!(s.account.profile_gen, Some(s.session_gen));
}

fn geom() -> SectionGeom {
    // Seven sections, 300px apart, 200px tall; a 500px view.
    SectionGeom {
        sections: SettingsSection::ALL
            .into_iter()
            .enumerate()
            .map(|(i, sec)| (sec, i as f32 * 300.0, 200.0))
            .collect(),
        view_h: 500.0,
    }
}

#[test]
fn every_setting_shows_in_one_scroll() {
    let mut s = test_state();
    open_settings(&mut s, Some(SettingsSection::Lyrics));
    assert!(s.settings.open && s.modal_open());
    assert_eq!(s.settings_visible(), s.settings_items());
    assert!(!s.settings_visible().is_empty());
}

#[test]
fn the_section_in_view_is_lit_and_the_rest_dim() {
    let g = geom();
    // A section lights once its top passes 35% of the 500px view
    // (175px), long before its title reaches the top.
    assert_eq!(g.active_at(0.0), Some(SettingsSection::Account));
    assert_eq!(g.active_at(120.0), Some(SettingsSection::Account));
    assert_eq!(g.active_at(130.0), Some(SettingsSection::Playback));
    assert_eq!(g.active_at(450.0), Some(SettingsSection::Lyrics));
    assert_eq!(g.active_at(1800.0), Some(SettingsSection::About));
    // The last section gets room to reach the top of the view.
    assert_eq!(g.tail_room(), 300.0);

    let mut s = test_state();
    open_settings(&mut s, None);
    let _ = s.update(Message::Settings(SettingsMsg::Scrolled(620.0)));
    let _ = s.update(Message::Settings(SettingsMsg::Measured {
        geom: geom(),
        jump: None,
    }));
    assert_eq!(s.settings.section, SettingsSection::Lyrics);
    let targets = s.settings_dim_targets();
    assert_eq!(targets[2], 0.0, "lyrics lit");
    assert!(targets.iter().enumerate().all(|(i, t)| i == 2 || *t == 1.0));
    // The veils glide there on the Animate tick.
    assert!(s.settings_dim_animating());
    for _ in 0..200 {
        let _ = s.update(Message::Animate);
    }
    assert_eq!(s.settings.dim, targets);
    // A search dims nothing.
    let _ = s.update(Message::Settings(SettingsMsg::Query("theme".into())));
    assert_eq!(s.settings_dim_targets(), [0.0; 7]);
}

#[test]
fn section_picks_scroll_there_and_clear_the_search() {
    let mut s = test_state();
    open_settings(&mut s, None);
    let _ = s.update(Message::Settings(SettingsMsg::Measured {
        geom: geom(),
        jump: None,
    }));
    let _ = s.update(Message::Settings(SettingsMsg::Section(
        SettingsSection::Appearance,
    )));
    assert_eq!(s.settings.section, SettingsSection::Appearance);
    assert_eq!(s.settings.offset, 900.0, "scrolled to its top");
    // From a search: cleared, then the measured list lands the section.
    let _ = s.update(Message::Settings(SettingsMsg::Query("volume".into())));
    let _ = s.update(Message::Settings(SettingsMsg::Section(
        SettingsSection::About,
    )));
    assert!(s.settings.query.is_empty());
    let _ = s.update(Message::Settings(SettingsMsg::Measured {
        geom: geom(),
        jump: Some(SettingsSection::About),
    }));
    assert_eq!(s.settings.section, SettingsSection::About);
    assert_eq!(s.settings.offset, 1800.0);
    // The section list sends the same message.
    let msgs = sim_messages(&s, "Appearance");
    assert!(
        msgs.iter().any(|m| matches!(
            m,
            Message::Settings(SettingsMsg::Section(SettingsSection::Appearance))
        )),
        "{msgs:?}"
    );
}

#[test]
fn a_picked_short_section_stays_lit_until_the_reader_scrolls() {
    // Language is short: at its top, the next section's title already
    // passed the read line, so plain tracking would light Scrobbling.
    let short = SectionGeom {
        sections: vec![
            (SettingsSection::Appearance, 0.0, 600.0),
            (SettingsSection::Language, 640.0, 80.0),
            (SettingsSection::Connections, 760.0, 400.0),
            (SettingsSection::About, 1200.0, 300.0),
        ],
        view_h: 500.0,
    };
    let mut s = test_state();
    open_settings(&mut s, None);
    let measured = |s: &mut AppState| {
        let _ = s.update(Message::Settings(SettingsMsg::Measured {
            geom: short.clone(),
            jump: None,
        }));
    };
    measured(&mut s);
    let _ = s.update(Message::Settings(SettingsMsg::Section(
        SettingsSection::Language,
    )));
    // The jump's own scroll echo (clamped a little) and its probe.
    let _ = s.update(Message::Settings(SettingsMsg::Scrolled(639.0)));
    measured(&mut s);
    assert_eq!(s.settings.section, SettingsSection::Language);
    // Re-measures while resting keep it.
    let _ = s.update(Message::Settings(SettingsMsg::Scrolled(639.5)));
    measured(&mut s);
    assert_eq!(s.settings.section, SettingsSection::Language);
    // A real scroll hands it back to tracking.
    let _ = s.update(Message::Settings(SettingsMsg::Scrolled(700.0)));
    measured(&mut s);
    assert_eq!(s.settings.section, SettingsSection::Connections);
}

#[test]
fn reopening_on_a_section_ignores_the_fresh_lists_zero() {
    let geom = SectionGeom {
        sections: vec![
            (SettingsSection::Appearance, 0.0, 600.0),
            (SettingsSection::Language, 640.0, 80.0),
            (SettingsSection::Connections, 760.0, 400.0),
        ],
        view_h: 500.0,
    };
    let mut s = test_state();
    // Read once down at Language, then close: the old offset lingers.
    open_settings(&mut s, None);
    let _ = s.update(Message::Settings(SettingsMsg::Scrolled(640.0)));
    let _ = s.update(Message::Settings(SettingsMsg::Close));
    open_settings(&mut s, Some(SettingsSection::Language));
    assert_eq!(s.settings.offset, 0.0, "a reopened list starts at the top");
    let _ = s.update(Message::Settings(SettingsMsg::Measured {
        geom: geom.clone(),
        jump: Some(SettingsSection::Language),
    }));
    // The new list reports its 0 before the jump lands: not the reader.
    let _ = s.update(Message::Settings(SettingsMsg::Scrolled(0.0)));
    let _ = s.update(Message::Settings(SettingsMsg::Scrolled(640.0)));
    let _ = s.update(Message::Settings(SettingsMsg::Measured {
        geom,
        jump: None,
    }));
    assert_eq!(s.settings.section, SettingsSection::Language);
}

#[test]
fn volume_is_not_a_setting() {
    // The player bar owns the volume: no slider in Settings.
    let s = test_state();
    let label = crate::settings::fold(&s.language.volume(0.0));
    for item in s.settings_items() {
        assert!(!s.setting_keywords(item).contains(&label), "{item:?}");
    }
}

#[test]
fn search_finds_settings_across_sections() {
    let mut s = test_state();
    open_settings(&mut s, Some(SettingsSection::About));
    let search = |s: &mut AppState, q: &str| {
        let _ = s.update(Message::Settings(SettingsMsg::Query(q.into())));
        s.settings_visible()
    };
    assert_eq!(search(&mut s, "romaji"), vec![SettingItem::Romaji]);
    assert_eq!(search(&mut s, "LEVEL"), vec![SettingItem::Leveling]);
    // A section title finds every setting in it.
    assert_eq!(
        search(&mut s, "lyrics"),
        vec![
            SettingItem::Romaji,
            #[cfg(feature = "lyrics")]
            SettingItem::Translate,
        ]
    );
    assert!(search(&mut s, "full catalog").is_empty());
    assert!(search(&mut s, "last.fm").is_empty(), "Last.fm is gone");
    // The section title finds every setting in it.
    assert_eq!(
        search(&mut s, "connections"),
        vec![SettingItem::Scrobbling, SettingItem::Discord]
    );
    assert_eq!(
        search(&mut s, "listenbrainz token"),
        vec![SettingItem::Scrobbling]
    );
    assert!(search(&mut s, "zzz nothing").is_empty());
    let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), SIZE, s.view());
    assert!(sim
        .find(s.language.settings_no_match("zzz nothing").as_str())
        .is_ok());
}

#[test]
fn search_follows_the_ui_language_and_ignores_accents() {
    let mut s = test_state();
    s.language = Language::Spanish;
    open_settings(&mut s, None);
    let _ = s.update(Message::Settings(SettingsMsg::Query("animacion".into())));
    assert_eq!(s.settings_visible(), vec![SettingItem::Animations]);
}

#[cfg(feature = "innertube")]
#[test]
fn sync_settings_show_only_signed_in() {
    let mut s = test_state();
    assert!(!s.settings_items().contains(&SettingItem::Sync));
    s.cookie_logged_in = true;
    assert!(s.settings_items().contains(&SettingItem::Sync));
}

#[test]
fn esc_closes_a_dropdown_then_the_dialog() {
    let mut s = test_state();
    open_settings(&mut s, Some(SettingsSection::Language));
    let _ = s.update(Message::OpenSelectMenu(SelectMenu::Language));
    assert!(s.sort_menu.is_some());
    let _ = s.view();
    let _ = s.update(Message::CloseContext);
    assert!(s.sort_menu.is_none());
    assert!(s.settings.open, "the dropdown goes first");
    // The sign-out confirm opens over Settings and closes first.
    #[cfg(feature = "innertube")]
    {
        s.cookie_logged_in = true;
        let _ = s.update(Message::RequestSignOut);
        let _ = s.update(Message::CloseContext);
        assert!(!s.pending_signout && s.settings.open);
    }
    let _ = s.update(Message::CloseContext);
    assert!(!s.settings.open);
}

#[test]
fn every_section_renders_at_every_layout() {
    let mut s = test_state();
    for size in [
        iced::Size::new(360.0, 480.0),
        iced::Size::new(900.0, 700.0),
        iced::Size::new(1920.0, 1080.0),
    ] {
        let _ = s.update(Message::WindowResized(size));
        for section in SettingsSection::ALL {
            open_settings(&mut s, Some(section));
            let _ = s.view();
        }
        let _ = s.update(Message::Settings(SettingsMsg::Query("theme".into())));
        let _ = s.view();
    }
}

#[test]
fn narrow_drawer_settings_row_opens_the_dialog() {
    let mut s = test_state();
    let _ = s.update(Message::WindowResized(iced::Size::new(600.0, 800.0)));
    let _ = s.update(Message::ToggleLibraryDrawer);
    let _ = s.update(Message::Settings(SettingsMsg::Open(None)));
    assert!(s.settings.open);
    assert!(!s.drawers_open(), "the drawer closes behind the dialog");
}

#[test]
fn control_settings_and_account_menu() {
    use crate::control::ReplySlot;
    use crate::{ControlCall, ControlReply};
    let call = |s: &mut AppState, line: &str| -> Result<serde_json::Value, String> {
        let words: Vec<String> = line.split_whitespace().map(str::to_string).collect();
        let command = yutu_core::control::parse_command(&words)?;
        let (tx, mut rx) = futures::channel::oneshot::channel();
        let _ = s.update(Message::Control(ControlCall {
            command,
            reply: ReplySlot::new(tx),
        }));
        match rx.try_recv() {
            Ok(Some(ControlReply::Json(r))) => r,
            _ => Err("no reply".into()),
        }
    };
    let mut s = test_state();
    let r = call(&mut s, "settings lyrics").unwrap();
    assert_eq!(r["settings_open"], true);
    let st = call(&mut s, "state").unwrap();
    assert_eq!(st["settings"]["section"], "lyrics");
    call(&mut s, "settings search romaji").unwrap();
    let st = call(&mut s, "state").unwrap();
    assert_eq!(st["settings"]["shown"], serde_json::json!(["romaji"]));
    assert!(call(&mut s, "settings nowhere").is_err());
    call(&mut s, "settings close").unwrap();
    assert!(!s.settings.open);
    let r = call(&mut s, "account-menu on").unwrap();
    assert_eq!(r["account_menu"], true);
}

#[test]
fn clicking_a_selector_opens_its_menu() {
    let mut s = test_state();
    open_settings(&mut s, None);
    let _ = s.update(Message::Settings(SettingsMsg::Query("language".into())));
    let msgs = sim_messages(&s, "English");
    for m in msgs {
        let _ = s.update(m);
    }
    assert_eq!(s.sort_menu, Some(SelectMenu::Language));
    let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), SIZE, s.view());
    assert!(sim.find("Español").is_ok(), "the menu shows its picks");
}

#[test]
fn esc_from_the_focused_search_closes_the_dialog() {
    use iced::keyboard::{key::Named, Event as K, Key, Location, Modifiers};
    let press = |key: Key| {
        iced::Event::Keyboard(K::KeyPressed {
            key: key.clone(),
            modified_key: key,
            physical_key: iced::keyboard::key::Physical::Unidentified(
                iced::keyboard::key::NativeCode::Unidentified,
            ),
            location: Location::Standard,
            modifiers: Modifiers::default(),
            text: None,
            repeat: false,
        })
    };
    let esc = press(Key::Named(Named::Escape));
    let captured = iced::event::Status::Captured;
    let msg = crate::settings::captured_esc(&esc, captured).expect("a captured Esc is ours");
    // Only captured Escs: the app's key listener already hears the rest.
    assert!(crate::settings::captured_esc(&esc, iced::event::Status::Ignored).is_none());
    assert!(crate::settings::captured_esc(&press(Key::Character("a".into())), captured).is_none());
    let mut s = test_state();
    open_settings(&mut s, None);
    let _ = s.update(msg);
    assert!(!s.settings.open);
}

/// Reads the Settings scroll offset and search focus out of a built
/// interface.
#[derive(Default)]
struct ScrollRead {
    offset: Option<f32>,
    search_focused: bool,
}

impl iced::advanced::widget::Operation for ScrollRead {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation)) {
        operate(self);
    }

    fn focusable(
        &mut self,
        id: Option<&iced::widget::Id>,
        _bounds: iced::Rectangle,
        state: &mut dyn iced::advanced::widget::operation::Focusable,
    ) {
        if id == Some(&iced::widget::Id::new(crate::settings::SETTINGS_SEARCH_ID)) {
            self.search_focused = state.is_focused();
        }
    }

    fn scrollable(
        &mut self,
        id: Option<&iced::widget::Id>,
        _bounds: iced::Rectangle,
        _content_bounds: iced::Rectangle,
        translation: iced::Vector,
        _state: &mut dyn iced::advanced::widget::operation::Scrollable,
    ) {
        if id == Some(&iced::widget::Id::new(crate::settings::SETTINGS_SCROLL_ID)) {
            self.offset = Some(translation.y);
        }
    }
}

/// Frames of the real runtime: the widget tree persists between views
/// (scroll offset, input focus), unlike `Simulator`, which starts over.
struct Frames {
    renderer: iced_test::renderer::Renderer,
    cache: Option<iced_test::runtime::user_interface::Cache>,
}

impl Frames {
    fn new() -> Self {
        use iced::advanced::renderer::Headless;
        let renderer = iced_test::futures::futures::executor::block_on(
            iced_test::renderer::Renderer::new(iced::Font::DEFAULT, iced::Pixels(16.0), None),
        )
        .expect("headless renderer");
        Self {
            renderer,
            cache: Some(Default::default()),
        }
    }

    /// Build one frame of `s`, run `op` on it, keep its state.
    fn frame(&mut self, s: &AppState, op: &mut dyn iced::advanced::widget::Operation) {
        let mut ui = iced_test::runtime::UserInterface::build(
            s.view(),
            SIZE,
            self.cache.take().unwrap_or_default(),
            &mut self.renderer,
        );
        ui.operate(&self.renderer, op);
        self.cache = Some(ui.into_cache());
    }

    fn read(&mut self, s: &AppState) -> ScrollRead {
        let mut read = ScrollRead::default();
        self.frame(s, &mut read);
        read
    }
}

#[test]
fn the_settings_scroll_and_focus_survive_the_entrance() {
    use iced::advanced::widget::operation::{focusable, scrollable};
    let mut s = test_state();
    open_settings(&mut s, None);
    assert_eq!(s.modal_anim, 0.0, "the card rises in");
    let mut f = Frames::new();
    assert_eq!(f.read(&s).offset, Some(0.0));
    let mut jump = scrollable::scroll_to::<()>(
        iced::widget::Id::new(crate::settings::SETTINGS_SCROLL_ID),
        scrollable::AbsoluteOffset {
            x: None,
            y: Some(500.0),
        },
    );
    f.frame(&s, &mut jump);
    let mut focus =
        focusable::focus::<()>(iced::widget::Id::new(crate::settings::SETTINGS_SEARCH_ID));
    f.frame(&s, &mut focus);
    for anim in [0.5, 1.0] {
        s.modal_anim = anim;
        let read = f.read(&s);
        assert_eq!(read.offset, Some(500.0), "the scroll stays at {anim}");
        assert!(read.search_focused, "the search keeps focus at {anim}");
    }
}
