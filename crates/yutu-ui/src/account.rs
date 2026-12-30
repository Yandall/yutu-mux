//! The header's account button and its menu.
//!
//! The top-right button shows who is signed in: the account's profile
//! photo (YouTube Music's own avatar menu, `yutu_core::raw_account`),
//! its initial until the photo lands, or a person placeholder while
//! signed out. A press opens a small menu anchored under it: the
//! account (name and handle), Settings, and Sign in with Google or
//! Sign out (the confirm dialog, like the Settings button).
//!
//! The profile is read once per session (`session_gen`) from Tick, only
//! once this run read the keychain (`session_unlocked`: never the cause
//! of a password prompt), and saved as the `account_profile` pref so the
//! avatar paints at boot. Signing out drops it.

#[allow(unused_imports)]
use super::*;
use crate::dropdown::dropdown;
#[cfg(feature = "innertube")]
use crate::row_button::row_button;
#[allow(unused_imports)]
use yutu_core::LibraryStore;

/// Saved profile (JSON: name, handle, photo).
pub(crate) const ACCOUNT_PROFILE_PREF: &str = "account_profile";
/// Header button box (the avatar plus its hover ring).
pub(crate) const ACCOUNT_BTN_W: f32 = 30.0;
/// Avatar inside the header button.
const ACCOUNT_AVATAR: f32 = 26.0;
/// Avatar in the menu's account row.
const MENU_AVATAR: f32 = 40.0;
/// Menu card width.
const ACCOUNT_MENU_W: f32 = 264.0;
/// A failed profile read waits this long before the next try.
#[cfg_attr(not(feature = "innertube"), allow(dead_code))]
const PROFILE_RETRY: std::time::Duration = std::time::Duration::from_secs(5 * 60);

/// Who is signed in, as the header shows it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Profile {
    pub(crate) name: String,
    pub(crate) handle: Option<String>,
    pub(crate) photo_url: Option<String>,
}

impl Profile {
    /// Saved form (the `account_profile` pref).
    pub(crate) fn to_pref(&self) -> String {
        serde_json::json!({
            "name": self.name,
            "handle": self.handle,
            "photo": self.photo_url,
        })
        .to_string()
    }

    /// Read the saved form; `None` for anything unusable.
    pub(crate) fn from_pref(raw: &str) -> Option<Self> {
        let v: serde_json::Value = serde_json::from_str(raw).ok()?;
        let name = v.get("name")?.as_str()?.trim().to_string();
        if name.is_empty() {
            return None;
        }
        let text = |k: &str| {
            v.get(k)
                .and_then(serde_json::Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        };
        Some(Self {
            name,
            handle: text("handle"),
            photo_url: text("photo"),
        })
    }

    /// Capital first letter of the name (the avatar until the photo
    /// lands).
    pub(crate) fn initial(&self) -> String {
        self.name
            .chars()
            .find(|c| c.is_alphanumeric())
            .map(|c| c.to_uppercase().collect())
            .unwrap_or_default()
    }
}

#[derive(Default)]
#[cfg_attr(not(feature = "innertube"), allow(dead_code))]
pub(crate) struct AccountUi {
    /// The header menu is open.
    pub(crate) menu_open: bool,
    /// The signed-in account (saved copy until this run reads it).
    pub(crate) profile: Option<Profile>,
    /// `session_gen` the profile was read for this run.
    pub(crate) profile_gen: Option<u64>,
    pub(crate) busy: bool,
    /// Last read attempt that failed (paces retries).
    pub(crate) failed_at: Option<std::time::Instant>,
}

#[derive(Debug, Clone)]
pub enum AccountMsg {
    /// Open (`Some(true)`), close or toggle (`None`) the menu.
    Menu(Option<bool>),
    /// Menu: open the Settings dialog.
    OpenSettings,
    /// Menu: Sign in with Google.
    #[cfg(feature = "innertube")]
    SignIn,
    /// Menu: Sign out (asks first).
    #[cfg(feature = "innertube")]
    SignOut,
    #[cfg(feature = "innertube")]
    Loaded {
        gen: u64,
        result: Result<yutu_core::AccountInfo, String>,
    },
}

impl AppState {
    pub(crate) fn update_account(&mut self, msg: AccountMsg) -> iced::Task<Message> {
        match msg {
            AccountMsg::Menu(want) => {
                let open = want.unwrap_or(!self.account.menu_open);
                if open {
                    self.close_menu();
                    self.show_suggest = false;
                    self.clear_hovers();
                }
                self.account.menu_open = open;
            }
            AccountMsg::OpenSettings => {
                self.account.menu_open = false;
                return self.update_settings(crate::settings::SettingsMsg::Open(None));
            }
            #[cfg(feature = "innertube")]
            AccountMsg::SignIn => {
                self.account.menu_open = false;
                return self.update(Message::SignInWithGoogle);
            }
            #[cfg(feature = "innertube")]
            AccountMsg::SignOut => {
                self.account.menu_open = false;
                return self.update(Message::RequestSignOut);
            }
            #[cfg(feature = "innertube")]
            AccountMsg::Loaded { gen, result } => {
                self.account.busy = false;
                if gen != self.session_gen || !self.signed_in() {
                    return iced::Task::none();
                }
                match result {
                    Ok(info) => {
                        let profile = Profile {
                            name: info.name,
                            handle: info.handle,
                            photo_url: info.photo_url,
                        };
                        self.account.profile_gen = Some(gen);
                        self.account.failed_at = None;
                        self.save_profile_pref(Some(&profile));
                        let photo = profile.photo_url.clone();
                        self.account.profile = Some(profile);
                        if let Some(url) = photo {
                            return iced::Task::batch(self.artwork_tasks_for_urls(&[url]));
                        }
                    }
                    Err(e) => {
                        yutu_core::app_log::info("yutu-login", format!("account info: {e}"));
                        self.account.failed_at = Some(std::time::Instant::now());
                    }
                }
            }
        }
        iced::Task::none()
    }

    /// Keep the header's profile in step with the session (Tick): drop
    /// it once signed out, read it once per session otherwise. The saved
    /// photo is asked for on the way (the fetch skips cached art).
    #[cfg(feature = "innertube")]
    pub(crate) fn account_tick(&mut self, now: std::time::Instant) -> iced::Task<Message> {
        if !self.signed_in() {
            if self.account.profile.is_some() {
                self.account.profile = None;
                self.account.profile_gen = None;
                self.save_profile_pref(None);
            }
            return iced::Task::none();
        }
        if self.connection.offline
            || self.account.busy
            || self.account.profile_gen == Some(self.session_gen)
            || !crate::storage::session_unlocked()
            || self
                .account
                .failed_at
                .is_some_and(|at| now.duration_since(at) < PROFILE_RETRY)
        {
            return iced::Task::none();
        }
        self.account.busy = true;
        let gen = self.session_gen;
        let mut tasks = Vec::new();
        if let Some(url) = self
            .account
            .profile
            .as_ref()
            .and_then(|p| p.photo_url.clone())
        {
            tasks.extend(self.artwork_tasks_for_urls(&[url]));
        }
        tasks.push(iced::Task::perform(
            async move {
                let auth = Self::session_search_auth();
                yutu_core::fetch_account_info(&auth).await
            },
            move |result| Message::Account(AccountMsg::Loaded { gen, result }),
        ));
        iced::Task::batch(tasks)
    }

    /// Save (or with `None`, clear) the profile pref.
    #[cfg_attr(not(feature = "innertube"), allow(dead_code))]
    fn save_profile_pref(&self, profile: Option<&Profile>) {
        if let Ok(store) = LibraryStore::open(&self.library_path) {
            let raw = profile.map(Profile::to_pref).unwrap_or_default();
            let _ = store.set_pref(ACCOUNT_PROFILE_PREF, &raw);
        }
    }

    /// The account's picture at `size`: photo, else its initial on the
    /// accent, else the person placeholder (signed out).
    pub(crate) fn account_avatar(&self, size: f32) -> iced::Element<'_, Message> {
        use iced::widget::{container, text};
        let profile = self.account.profile.as_ref().filter(|_| self.signed_in());
        let photo = profile.and_then(|p| p.photo_url.as_deref());
        if photo.and_then(|u| self.art_handle(u)).is_some() {
            return self.artist_art(photo, size);
        }
        match profile.map(Profile::initial).filter(|s| !s.is_empty()) {
            Some(initial) => container(
                text(initial)
                    .size(size * 0.46)
                    .font(bold_font())
                    .color(tk().on_accent),
            )
            .style(move |_: &iced::Theme| iced::widget::container::Style {
                background: Some(iced::Background::Color(tk().accent)),
                border: iced::Border {
                    radius: (size / 2.0).into(),
                    ..Default::default()
                },
                ..Default::default()
            })
            .width(iced::Length::Fixed(size))
            .height(iced::Length::Fixed(size))
            .align_x(iced::alignment::Horizontal::Center)
            .align_y(iced::alignment::Vertical::Center)
            .into(),
            // Signed out: a person on the card color, large enough to
            // read at header size (the artist placeholder's glyph is
            // sized for big tiles).
            None => container(icon("user-round", size * 0.6, tk().text_muted))
                .style(art_bg_round(size))
                .width(iced::Length::Fixed(size))
                .height(iced::Length::Fixed(size))
                .align_x(iced::alignment::Horizontal::Center)
                .align_y(iced::alignment::Vertical::Center)
                .into(),
        }
    }

    /// Settings: the signed-in account's picture, name and handle
    /// (`None` until the profile is known).
    pub(crate) fn account_who(&self) -> Option<iced::Element<'_, Message>> {
        use iced::widget::{column, row, text};
        let p = self.account.profile.as_ref().filter(|_| self.signed_in())?;
        let name = column![text(p.name.clone()).size(15).font(bold_font())]
            .push(
                p.handle
                    .clone()
                    .map(|h| text(h).size(12).color(tk().text_muted)),
            )
            .spacing(2);
        Some(
            row![self.account_avatar(48.0), name]
                .spacing(12)
                .align_y(iced::alignment::Vertical::Center)
                .into(),
        )
    }

    /// Header button (where the settings gear was) with its menu.
    pub(crate) fn account_button(&self) -> iced::Element<'_, Message> {
        use iced::widget::{button, container};
        let face: iced::Element<'_, Message> = button(
            container(self.account_avatar(ACCOUNT_AVATAR))
                .width(iced::Length::Fixed(ACCOUNT_BTN_W))
                .height(iced::Length::Fixed(ACCOUNT_BTN_W))
                .align_x(iced::alignment::Horizontal::Center)
                .align_y(iced::alignment::Vertical::Center),
        )
        .style(icon_hover)
        .on_press(Message::Account(AccountMsg::Menu(None)))
        .padding(0)
        .into();
        let face = self.key_hint(face, crate::keybinds::KeyAction::Settings);
        let menu = self.account.menu_open.then(|| self.account_menu_card());
        dropdown(face, menu).gap(6.0).align_end().into()
    }

    /// The open menu: who is signed in, Settings, History, sign in or
    /// out.
    fn account_menu_card(&self) -> iced::Element<'_, Message> {
        use iced::widget::{column, container, row, text};
        use iced::Fill;
        let profile = self.account.profile.as_ref().filter(|_| self.signed_in());
        let (title, sub) = match profile {
            Some(p) => (p.name.clone(), p.handle.clone()),
            None if self.signed_in() => (self.language.signed_in_cookies(), None),
            None => (self.language.account_not_signed_in(), None),
        };
        let mut who = column![text(title).size(15).font(bold_font())].spacing(2);
        if let Some(sub) = sub {
            who = who.push(text(sub).size(12).color(tk().text_muted));
        }
        let header = row![self.account_avatar(MENU_AVATAR), who.width(Fill)]
            .spacing(10)
            .align_y(iced::alignment::Vertical::Center);
        #[cfg_attr(not(feature = "innertube"), allow(unused_mut))]
        let mut items: Vec<iced::Element<'_, Message>> = vec![
            menu_item(
                "settings",
                self.language.settings_title(),
                Message::Account(AccountMsg::OpenSettings),
            ),
            menu_item(
                "history",
                self.language.nav_history(),
                Message::Navigate(Route::History),
            ),
        ];
        #[cfg(feature = "innertube")]
        items.push(self.account_session_item());
        container(column![header, column(items).spacing(0)].spacing(8))
            .style(card_bg)
            .padding(16)
            .width(iced::Length::Fixed(ACCOUNT_MENU_W))
            .into()
    }

    /// Sign out while signed in; Sign in with Google otherwise (muted
    /// while a sign-in or import runs, or without the sign-in window).
    #[cfg(feature = "innertube")]
    fn account_session_item(&self) -> iced::Element<'_, Message> {
        use iced::widget::row;
        use iced::Fill;
        if self.signed_in() {
            return menu_item(
                "log-out",
                self.language.sign_out(),
                Message::Account(AccountMsg::SignOut),
            );
        }
        if self.sign_in_helper.is_some() && !self.pipeline_busy() {
            return menu_item(
                "log-in",
                self.language.sign_in_google(),
                Message::Account(AccountMsg::SignIn),
            );
        }
        row_button(
            row![
                btn_icon("log-in", 14.0, tk().text_muted),
                btn_text(self.language.sign_in_google(), 14).color(tk().text_muted),
            ]
            .spacing(8)
            .align_y(iced::alignment::Vertical::Center)
            .width(Fill),
        )
        .style(hover_row)
        .padding(8)
        .width(Fill)
        .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_pref_round_trips() {
        let p = Profile {
            name: "Jane Doe".into(),
            handle: Some("@jane".into()),
            photo_url: Some("https://yt3.ggpht.com/a".into()),
        };
        assert_eq!(Profile::from_pref(&p.to_pref()), Some(p));
        let bare = Profile {
            name: "Jane".into(),
            ..Default::default()
        };
        assert_eq!(Profile::from_pref(&bare.to_pref()), Some(bare));
        assert_eq!(Profile::from_pref(""), None);
        assert_eq!(Profile::from_pref(r#"{"name":"  "}"#), None);
    }

    #[test]
    fn initial_is_the_first_letter() {
        let p = |name: &str| Profile {
            name: name.into(),
            ..Default::default()
        };
        assert_eq!(p("jane").initial(), "J");
        assert_eq!(p("  (álvaro)").initial(), "Á");
        assert_eq!(p("--").initial(), "");
    }
}
