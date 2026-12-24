//! The header account menu and the Settings dialog: menu entries for
//! each session state, opening and closing, section picks, search,
//! Esc order, and the profile's lifecycle.

use super::*;
use crate::account::AccountMsg;
#[cfg(feature = "innertube")]
use crate::account::Profile;
use crate::settings::{SettingItem, SettingsMsg, SettingsSection};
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

#[test]
fn settings_open_on_a_section_and_picks_clear_the_search() {
    let mut s = test_state();
    open_settings(&mut s, Some(SettingsSection::Lyrics));
    assert!(s.settings.open);
    assert!(s.modal_open());
    assert_eq!(
        s.settings_visible(),
        vec![SettingItem::LyricsProvider, SettingItem::Romaji]
    );
    let _ = s.update(Message::Settings(SettingsMsg::Query("volume".into())));
    let _ = s.update(Message::Settings(SettingsMsg::Section(
        SettingsSection::About,
    )));
    assert!(s.settings.query.is_empty());
    assert_eq!(s.settings.section, SettingsSection::About);
    // The section list sends the same message.
    let msgs = sim_messages(&s, "Appearance");
    assert!(
        msgs.iter().any(|m| matches!(
            m,
            Message::Settings(SettingsMsg::Section(SettingsSection::Appearance))
        )),
        "{msgs:?}"
    );
    // Reopening without a section keeps the last one.
    let _ = s.update(Message::Settings(SettingsMsg::Close));
    open_settings(&mut s, None);
    assert_eq!(s.settings.section, SettingsSection::About);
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
    let vol = search(&mut s, "VOLUME");
    assert!(vol.contains(&SettingItem::Volume) && vol.contains(&SettingItem::Leveling));
    // A section title finds every setting in it.
    assert_eq!(
        search(&mut s, "lyrics"),
        vec![SettingItem::LyricsProvider, SettingItem::Romaji]
    );
    assert_eq!(search(&mut s, "last.fm"), vec![SettingItem::Scrobbling]);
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
    // Scrobbling opens over Settings and closes first.
    let _ = s.update(Message::OpenScrobbleModal);
    let _ = s.update(Message::CloseContext);
    assert!(!s.scrobble_modal_open && s.settings.open);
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
