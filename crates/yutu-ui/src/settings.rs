//! The Settings dialog: sections on the left, the picked section's
//! settings on the right, and a search box that filters every setting
//! across sections.
//!
//! Opened from the header's account menu (`account.rs`), the Narrow
//! library drawer, `ctl settings` and `ctl nav settings`. Each setting
//! is one [`SettingItem`]: its section, the words a search matches
//! (its labels in the UI language, plus the section title), and its
//! view. An empty search shows the picked section; a search shows the
//! matching settings of every section, grouped under their section
//! titles. Picking a section clears the search.

#[allow(unused_imports)]
use super::*;
use crate::dropdown::dropdown;
use crate::pointing_slider::pointing_slider;
use yutu_core::LyricsProvider;
use yutu_player::{EqPreset, MAX_GAIN_DB, MIN_GAIN_DB};

/// Card size caps (clamped to the window).
const SETTINGS_MAX_W: f32 = 880.0;
const SETTINGS_MAX_H: f32 = 680.0;
/// Section list width (side layout).
const NAV_W: f32 = 196.0;
/// Below this card width the section list turns into an icon strip
/// above the content.
const SIDE_NAV_MIN_W: f32 = 620.0;
/// Card padding.
const CARD_PAD: f32 = 18.0;
/// Room the scrollbar keeps right of the content.
const SCROLL_GUTTER: f32 = 14.0;
/// Scroll key of the content (scrollbar fade).
pub(crate) const SETTINGS_SCROLL: &str = "settings-body";
/// Content scrollable id (back to the top on a section change).
const SETTINGS_SCROLL_ID: &str = "settings-scroll";
/// Search field id (focused when the dialog opens).
pub(crate) const SETTINGS_SEARCH_ID: &str = "settings-search";

/// Dialog sections, in list order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsSection {
    #[default]
    Account,
    Playback,
    Lyrics,
    Appearance,
    Language,
    Scrobbling,
    About,
}

impl SettingsSection {
    pub(crate) const ALL: [SettingsSection; 7] = [
        SettingsSection::Account,
        SettingsSection::Playback,
        SettingsSection::Lyrics,
        SettingsSection::Appearance,
        SettingsSection::Language,
        SettingsSection::Scrobbling,
        SettingsSection::About,
    ];

    pub(crate) fn title(self, lang: Language) -> String {
        match self {
            SettingsSection::Account => lang.cookie_section_title(),
            SettingsSection::Playback => lang.playback_section(),
            SettingsSection::Lyrics => lang.lyrics_section(),
            SettingsSection::Appearance => lang.appearance_section(),
            SettingsSection::Language => lang.language_section(),
            SettingsSection::Scrobbling => lang.scrobbling_section(),
            SettingsSection::About => lang.about_section(),
        }
    }

    pub(crate) fn icon(self) -> &'static str {
        match self {
            SettingsSection::Account => "user-round",
            SettingsSection::Playback => "volume",
            SettingsSection::Lyrics => "mic-vocal",
            SettingsSection::Appearance => "palette",
            SettingsSection::Language => "languages",
            SettingsSection::Scrobbling => "audio-lines",
            SettingsSection::About => "info",
        }
    }

    /// The word `ctl settings <section>` takes.
    pub(crate) fn word(self) -> &'static str {
        match self {
            SettingsSection::Account => "account",
            SettingsSection::Playback => "playback",
            SettingsSection::Lyrics => "lyrics",
            SettingsSection::Appearance => "appearance",
            SettingsSection::Language => "language",
            SettingsSection::Scrobbling => "scrobbling",
            SettingsSection::About => "about",
        }
    }

    pub(crate) fn parse(word: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|s| s.word().eq_ignore_ascii_case(word.trim()))
    }
}

/// One setting (or a small group that belongs together).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SettingItem {
    SignIn,
    Sync,
    Volume,
    Leveling,
    HideExplicit,
    Equalizer,
    LyricsProvider,
    Romaji,
    Theme,
    Font,
    Scale,
    Animations,
    Language,
    Scrobbling,
    About,
    Shortcuts,
    Debug,
}

impl SettingItem {
    /// Every item in display order.
    pub(crate) const ALL: [SettingItem; 17] = [
        SettingItem::SignIn,
        SettingItem::Sync,
        SettingItem::Volume,
        SettingItem::Leveling,
        SettingItem::HideExplicit,
        SettingItem::Equalizer,
        SettingItem::LyricsProvider,
        SettingItem::Romaji,
        SettingItem::Theme,
        SettingItem::Font,
        SettingItem::Scale,
        SettingItem::Animations,
        SettingItem::Language,
        SettingItem::Scrobbling,
        SettingItem::About,
        SettingItem::Shortcuts,
        SettingItem::Debug,
    ];

    pub(crate) fn section(self) -> SettingsSection {
        use SettingItem as I;
        match self {
            I::SignIn | I::Sync => SettingsSection::Account,
            I::Volume | I::Leveling | I::HideExplicit | I::Equalizer => SettingsSection::Playback,
            I::LyricsProvider | I::Romaji => SettingsSection::Lyrics,
            I::Theme | I::Font | I::Scale | I::Animations => SettingsSection::Appearance,
            I::Language => SettingsSection::Language,
            I::Scrobbling => SettingsSection::Scrobbling,
            I::About | I::Shortcuts | I::Debug => SettingsSection::About,
        }
    }
}

#[derive(Default)]
pub(crate) struct SettingsUi {
    pub(crate) open: bool,
    pub(crate) section: SettingsSection,
    pub(crate) query: String,
}

#[derive(Debug, Clone)]
pub enum SettingsMsg {
    /// Open the dialog (on a section when given; else where it was).
    Open(Option<SettingsSection>),
    Close,
    /// Show a section (clears the search).
    Section(SettingsSection),
    /// Search field edits.
    Query(String),
}

/// Lowercase, accents folded, only letters, digits and single spaces:
/// "Énergie: 100%" reads "energie 100".
pub(crate) fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut space = true;
    for c in text.chars().flat_map(char::to_lowercase) {
        let c = match c {
            'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            c => c,
        };
        if c.is_alphanumeric() {
            out.push(c);
            space = false;
        } else if !space {
            out.push(' ');
            space = true;
        }
    }
    out.trim_end().to_string()
}

/// True when every word of `query` starts a word of `haystack` or sits
/// inside one (both already folded): "eq pre" finds "eq preamp".
pub(crate) fn matches(haystack: &str, query: &str) -> bool {
    query
        .split(' ')
        .filter(|w| !w.is_empty())
        .all(|w| haystack.contains(w))
}

impl AppState {
    pub(crate) fn update_settings(&mut self, msg: SettingsMsg) -> iced::Task<Message> {
        match msg {
            SettingsMsg::Open(section) => {
                if self.modal_target() == 0.0 {
                    self.modal_anim = 0.0;
                }
                self.close_menu();
                self.account.menu_open = false;
                self.show_suggest = false;
                self.clear_hovers();
                // The Narrow drawer's Settings row opens it.
                self.close_drawers();
                if let Some(section) = section {
                    self.settings.section = section;
                    self.settings.query.clear();
                }
                self.settings.open = true;
                return iced::widget::operation::focus(SETTINGS_SEARCH_ID)
                    .chain(Self::focus_probe());
            }
            SettingsMsg::Close => {
                self.close_menu();
                self.settings.open = false;
                self.settings.query.clear();
            }
            SettingsMsg::Section(section) => {
                self.close_menu();
                self.settings.section = section;
                self.settings.query.clear();
                self.scroll_offsets.remove(SETTINGS_SCROLL);
                return iced::widget::operation::snap_to(
                    SETTINGS_SCROLL_ID,
                    iced::widget::scrollable::RelativeOffset::START,
                );
            }
            SettingsMsg::Query(query) => {
                self.close_menu();
                let was_empty = self.settings.query.trim().is_empty();
                self.settings.query = query;
                // A new search reads from the top.
                if was_empty != self.settings.query.trim().is_empty() {
                    self.scroll_offsets.remove(SETTINGS_SCROLL);
                    return iced::widget::operation::snap_to(
                        SETTINGS_SCROLL_ID,
                        iced::widget::scrollable::RelativeOffset::START,
                    );
                }
            }
        }
        iced::Task::none()
    }

    /// Items this build and session show (sync only signed in, the
    /// debug census only with `debug-panel`).
    pub(crate) fn settings_items(&self) -> Vec<SettingItem> {
        SettingItem::ALL
            .into_iter()
            .filter(|item| match item {
                SettingItem::Sync => self.signed_in(),
                SettingItem::Debug => cfg!(feature = "debug-panel"),
                _ => true,
            })
            .collect()
    }

    /// What a search matches for an item: its labels in the UI language,
    /// its section title and a few names that read the same everywhere.
    pub(crate) fn setting_keywords(&self, item: SettingItem) -> String {
        let l = self.language;
        let mut words: Vec<String> = vec![item.section().title(l)];
        match item {
            SettingItem::SignIn => words.extend([
                l.signed_in_cookies(),
                l.sign_in_google(),
                l.sign_out(),
                l.sign_in_explainer(),
                "Google YouTube Music".into(),
            ]),
            SettingItem::Sync => words.extend([
                l.sync_section_title(),
                l.sync_now(),
                l.auto_sync_label(),
                l.report_plays_label(),
                l.report_plays_hint(),
            ]),
            SettingItem::Volume => words.extend([l.volume(0.0), l.volume_muted(0.0)]),
            SettingItem::Leveling => {
                words.extend([l.volume_leveling(), l.volume_leveling_hint()]);
            }
            SettingItem::HideExplicit => {
                words.extend([l.hide_explicit_label(), l.hide_explicit_hint()]);
            }
            SettingItem::Equalizer => {
                words.extend([l.enable_custom_eq(), l.eq_preamp(0.0), "EQ".into()]);
                words.extend(EqPreset::builtin_presets().into_iter().map(|p| p.name));
            }
            SettingItem::LyricsProvider => {
                words.push(l.default_lyrics_provider());
                words.extend(LyricsProvider::all().iter().map(|p| p.label().to_string()));
            }
            SettingItem::Romaji => {
                words.extend([l.lyrics_romaji(), l.lyrics_romaji_hint(), "romaji".into()])
            }
            SettingItem::Theme => {
                words.extend([
                    l.theme_label(),
                    l.theme_system(),
                    l.theme_light_pick(),
                    l.theme_dark_pick(),
                    l.theme_import(),
                    l.theme_open_folder(),
                    l.theme_reload(),
                    l.accent_from_art(),
                    "Winamp".into(),
                ]);
                words.extend(self.themes.iter().map(|t| t.name.clone()));
            }
            SettingItem::Font => {
                words.extend([l.display_font(), self.font_family.label().to_string()]);
            }
            SettingItem::Scale => words.extend([l.interface_scale(0.0), l.scale_hint()]),
            SettingItem::Animations => words.extend([
                l.animations_section(),
                l.enable_animations(),
                l.animation_duration(0),
            ]),
            SettingItem::Language => {
                words.extend(Language::ALL_LABELS.iter().map(|s| s.to_string()));
            }
            SettingItem::Scrobbling => {
                words.extend([l.setup_scrobbling(), "Last.fm ListenBrainz".into()])
            }
            SettingItem::About => words.extend([
                l.about_version(),
                l.check_for_updates(),
                l.about_license(),
                l.about_source(),
                l.about_notices(),
                l.about_backend(),
                "GitHub".into(),
            ]),
            SettingItem::Shortcuts => words.push(l.shortcuts_hint()),
            SettingItem::Debug => {
                words.extend([l.error_section_title(), l.cache_section_title()]);
            }
        }
        fold(&words.join(" "))
    }

    /// Items on screen: the picked section's, or every match of the
    /// search.
    pub(crate) fn settings_visible(&self) -> Vec<SettingItem> {
        let query = fold(&self.settings.query);
        self.settings_items()
            .into_iter()
            .filter(|item| {
                if query.is_empty() {
                    item.section() == self.settings.section
                } else {
                    matches(&self.setting_keywords(*item), &query)
                }
            })
            .collect()
    }

    /// Dialog card size for the window.
    fn settings_card_size(&self) -> (f32, f32) {
        let ww = self.window_w();
        let wh = self.window.map(|s| s.height).unwrap_or(800.0);
        (
            SETTINGS_MAX_W.min(ww - 32.0).max(280.0),
            SETTINGS_MAX_H.min(wh - 32.0).max(300.0),
        )
    }

    fn settings_side_nav(&self) -> bool {
        self.settings_card_size().0 >= SIDE_NAV_MIN_W
    }

    /// Width the settings content gets (EQ preset rows wrap to it).
    pub(crate) fn settings_body_w(&self) -> f32 {
        let (w, _) = self.settings_card_size();
        let nav = if self.settings_side_nav() {
            NAV_W + 1.0 + 2.0 * CARD_PAD
        } else {
            0.0
        };
        (w - 2.0 * CARD_PAD - nav - SCROLL_GUTTER).max(200.0)
    }

    /// The open Settings dialog (scrim/Esc/close button dismiss it).
    pub(crate) fn settings_dialog(&self) -> Option<iced::Element<'_, Message>> {
        use iced::widget::{
            button, column, container, mouse_area, row, scrollable, text, text_input, Space, Stack,
        };
        use iced::Fill;
        if !self.settings.open {
            return None;
        }
        let (card_w, card_h) = self.settings_card_size();
        let side = self.settings_side_nav();
        let searching = !fold(&self.settings.query).is_empty();
        let close = button(btn_icon("x", 16.0, tk().text))
            .style(icon_hover)
            .on_press(Message::Settings(SettingsMsg::Close))
            .padding(8);
        let search = self.edit_menu(
            text_input(
                &self.language.settings_search_placeholder(),
                &self.settings.query,
            )
            .id(SETTINGS_SEARCH_ID)
            .style(rounded_input)
            .on_input(|q| Message::Settings(SettingsMsg::Query(q)))
            .width(Fill)
            .padding(10),
            &self.settings.query,
            Some(|q| Message::Settings(SettingsMsg::Query(q))),
            false,
        );
        let header = row![
            text(self.language.settings_title())
                .size(20)
                .font(bold_font()),
            Space::new().width(Fill),
            container(search).max_width(300.0).width(Fill),
            close,
        ]
        .spacing(10)
        .align_y(iced::alignment::Vertical::Center);

        // Sections with something to show for the search (the rest dim).
        let visible = self.settings_visible();
        let has_hits = |s: SettingsSection| visible.iter().any(|i| i.section() == s);
        let nav_button = |s: SettingsSection, wide: bool| {
            let active = !searching && self.settings.section == s;
            let color = if searching && !has_hits(s) {
                tk().text_muted
            } else {
                tk().text
            };
            let body: iced::Element<'_, Message> = if wide {
                row![
                    btn_icon(s.icon(), 16.0, color),
                    btn_text(s.title(self.language), 14).color(color),
                ]
                .spacing(10)
                .align_y(iced::alignment::Vertical::Center)
                .into()
            } else {
                btn_icon(s.icon(), 18.0, color)
            };
            let b = button(body)
                .style(nav_style(active))
                .on_press(Message::Settings(SettingsMsg::Section(s)))
                .padding(if wide { 10 } else { 9 });
            if wide {
                b.width(Fill).into()
            } else {
                iced::Element::from(b)
            }
        };

        // Content: the section (title on top) or the grouped matches.
        let mut content = column![].spacing(14).width(Fill);
        if searching {
            if visible.is_empty() {
                content = content.push(
                    text(self.language.settings_no_match(self.settings.query.trim()))
                        .size(13)
                        .color(tk().text_muted),
                );
            }
            for s in SettingsSection::ALL {
                let items: Vec<SettingItem> = visible
                    .iter()
                    .copied()
                    .filter(|i| i.section() == s)
                    .collect();
                if items.is_empty() {
                    continue;
                }
                content = content.push(text(s.title(self.language)).size(17).font(bold_font()));
                for item in items {
                    content = content.push(self.setting_view(item));
                }
            }
        } else {
            content = content.push(
                text(self.settings.section.title(self.language))
                    .size(18)
                    .font(bold_font()),
            );
            for item in visible.iter().copied() {
                content = content.push(self.setting_view(item));
            }
        }
        let body = scrollable(content.padding(iced::Padding {
            right: SCROLL_GUTTER,
            bottom: 8.0,
            ..Default::default()
        }))
        .id(SETTINGS_SCROLL_ID)
        .direction(iced::widget::scrollable::Direction::Vertical(slim_bar()))
        .style(move |t, s| slim_scroll_alpha(t, s, self.scroll_opacity(SETTINGS_SCROLL)))
        .on_scroll(|v| Message::Scrolled(SETTINGS_SCROLL, v.absolute_offset().y))
        .width(Fill)
        .height(Fill);

        let main: iced::Element<'_, Message> = if side {
            let nav = column(
                SettingsSection::ALL
                    .into_iter()
                    .map(|s| nav_button(s, true))
                    .collect::<Vec<_>>(),
            )
            .spacing(2)
            .width(iced::Length::Fixed(NAV_W));
            row![
                nav,
                container(Space::new())
                    .style(hairline)
                    .width(iced::Length::Fixed(1.0))
                    .height(Fill),
                body,
            ]
            .spacing(CARD_PAD)
            .height(Fill)
            .into()
        } else {
            column![
                row(SettingsSection::ALL
                    .into_iter()
                    .map(|s| nav_button(s, false))
                    .collect::<Vec<_>>())
                .spacing(2)
                .wrap(),
                body,
            ]
            .spacing(12)
            .height(Fill)
            .into()
        };
        let card: iced::Element<'_, Message> = container(column![header, main].spacing(16))
            .style(card_bg)
            .padding(CARD_PAD)
            .width(iced::Length::Fixed(card_w))
            .height(iced::Length::Fixed(card_h))
            .into();
        let framed = self.modal_frame(card, Message::Settings(SettingsMsg::Close));
        // An open dropdown inside the dialog: a press anywhere else
        // closes it (the app-level selector scrim sits under the dialog).
        if self.sort_menu.is_some() {
            let scrim: iced::Element<'_, Message> =
                mouse_area(container(text("").size(1)).width(Fill).height(Fill))
                    .on_press(Message::CloseContext)
                    .interaction(iced::mouse::Interaction::Idle)
                    .into();
            return Some(Stack::with_children(vec![framed, scrim]).into());
        }
        Some(framed)
    }

    /// Dropdown select face for a settings picker.
    fn settings_select(&self, kind: SelectMenu, label: String) -> iced::Element<'_, Message> {
        use iced::widget::{button, row};
        use iced::Fill;
        let face: iced::Element<'_, Message> = button(
            row![
                btn_text(label, 13).width(Fill),
                btn_icon("chevron-down", 13.0, tk().text_muted),
            ]
            .align_y(iced::alignment::Vertical::Center)
            .width(Fill),
        )
        .style(select_face)
        .on_press(Message::OpenSelectMenu(kind.clone()))
        .padding(8)
        .width(Fill)
        .into();
        let menu =
            (self.sort_menu.as_ref() == Some(&kind)).then(|| self.select_menu_card(&kind, 240.0));
        settings_input(dropdown(face, menu).into())
    }

    /// One setting's controls.
    pub(crate) fn setting_view(&self, item: SettingItem) -> iced::Element<'_, Message> {
        use iced::widget::{button, column, row, text, toggler};
        use iced::Fill;
        let l = self.language;
        match item {
            SettingItem::SignIn => {
                let mut block = column![].spacing(10);
                if let Some(p) = self.account.profile.as_ref().filter(|_| self.signed_in()) {
                    let mut who =
                        column![text(p.name.clone()).size(15).font(bold_font())].spacing(2);
                    if let Some(h) = &p.handle {
                        who = who.push(text(h.clone()).size(12).color(tk().text_muted));
                    }
                    block = block.push(
                        row![self.account_avatar(48.0), who]
                            .spacing(12)
                            .align_y(iced::alignment::Vertical::Center),
                    );
                }
                block.push(self.cookie_section()).into()
            }
            SettingItem::Sync => {
                column![text(l.sync_section_title()).size(15), self.sync_section(),]
                    .spacing(8)
                    .into()
            }
            SettingItem::Volume => column![
                text(if self.muted {
                    l.volume_muted(self.volume * 100.0)
                } else {
                    l.volume(self.volume * 100.0)
                })
                .size(13),
                settings_input(
                    row![
                        pointing_slider(0.0..=1.0, self.volume, Message::SetVolume)
                            .step(0.01_f32)
                            .style(themed_slider)
                            .width(Fill),
                        self.mute_button(),
                    ]
                    .spacing(6)
                    .align_y(iced::alignment::Vertical::Center)
                    .into(),
                ),
            ]
            .spacing(4)
            .into(),
            SettingItem::Leveling => column![
                toggler(self.volume_leveling)
                    .label(l.volume_leveling())
                    .on_toggle(Message::VolumeLevelingToggled)
                    .style(red_toggle),
                text(l.volume_leveling_hint())
                    .size(12)
                    .color(tk().text_muted),
            ]
            .spacing(4)
            .into(),
            SettingItem::HideExplicit => self.hide_explicit_setting(),
            SettingItem::Equalizer => self.equalizer_setting(),
            SettingItem::LyricsProvider => column![
                text(l.default_lyrics_provider()).size(13),
                self.settings_select(
                    SelectMenu::LyricsProvider,
                    self.lyrics_provider.label().to_string()
                ),
            ]
            .spacing(6)
            .into(),
            SettingItem::Romaji => self.romaji_settings(),
            SettingItem::Theme => self.theme_settings(),
            SettingItem::Font => {
                let mut block = column![
                    text(l.display_font()).size(13),
                    self.settings_select(
                        SelectMenu::FontFamily,
                        self.font_family.label().to_string()
                    ),
                ]
                .spacing(6);
                // Pending pick: one click restarts into the new font
                // (the queue snapshot restores paused, so nothing a
                // manual quit would keep is lost).
                if font_pending(self.font_family, effective_font()) {
                    block = block.push(
                        button(btn_text(l.relaunch_to_apply(), 12))
                            .style(ghost_button)
                            .on_press(Message::RelaunchNow)
                            .padding([12, 16])
                            .height(iced::Length::Fixed(PILL_H)),
                    );
                }
                // Uninstalled pick: the stored custom family is gone, so
                // body text silently uses the fallback until repicked.
                if is_font_missing(self.font_family, &self.system_font_rows) {
                    block = block.push(text(l.stale_font_note()).size(12).color(tk().text_muted));
                }
                block.into()
            }
            SettingItem::Scale => column![
                text(l.interface_scale(self.ui_scale * 100.0)).size(13),
                settings_input(
                    pointing_slider(
                        UI_SCALE_MIN..=UI_SCALE_MAX,
                        self.ui_scale,
                        Message::UiScaleChanged
                    )
                    .step(0.05_f32)
                    .style(themed_slider)
                    .width(Fill)
                    .into(),
                ),
                text(l.scale_hint()).size(12).color(tk().text_muted),
            ]
            .spacing(4)
            .into(),
            SettingItem::Animations => column![
                toggler(self.animations_enabled)
                    .label(l.enable_animations())
                    .on_toggle(Message::AnimationsToggled)
                    .style(red_toggle),
                text(l.animation_duration(self.anim_ms)).size(13),
                settings_input(
                    pointing_slider(
                        ANIM_MIN_MS as f32..=ANIM_MAX_MS as f32,
                        self.anim_ms as f32,
                        Message::AnimMsChanged
                    )
                    .step(5.0_f32)
                    .style(themed_slider)
                    .width(Fill)
                    .into(),
                ),
            ]
            .spacing(6)
            .into(),
            SettingItem::Language => {
                self.settings_select(SelectMenu::Language, l.label().to_string())
            }
            SettingItem::Scrobbling => button(btn_text(l.setup_scrobbling(), 12))
                .style(accent_button)
                .on_press(Message::OpenScrobbleModal)
                .padding([12, 16])
                .height(iced::Length::Fixed(PILL_H))
                .into(),
            SettingItem::About => column![
                text(l.about_version()).size(13),
                self.update_section(),
                text(l.about_license()).size(12).color(tk().text_muted),
                button(btn_text(l.about_source(), 12))
                    .style(ghost_button)
                    .on_press(Message::OpenUrl(GITHUB_URL.to_string()))
                    .padding([12, 16])
                    .height(iced::Length::Fixed(PILL_H)),
                text(l.about_notices()).size(12).color(tk().text_muted),
                text(l.about_backend()).size(12).color(tk().text_muted),
            ]
            .spacing(4)
            .into(),
            SettingItem::Shortcuts => text(l.shortcuts_hint())
                .size(12)
                .color(tk().text_muted)
                .into(),
            SettingItem::Debug => column![self.error_section(), self.cache_section()]
                .spacing(10)
                .into(),
        }
    }

    /// EQ presets (segmented, flex-wrapped), the rodio note, and the
    /// graphic EQ with its bypass toggle and preamp.
    fn equalizer_setting(&self) -> iced::Element<'_, Message> {
        use iced::widget::{button, column, container, row, text, toggler};
        use iced::Fill;
        let eq_names: Vec<String> = EqPreset::builtin_presets()
            .into_iter()
            .map(|p| p.name)
            .collect();
        // Segmented preset picker: one boxed group with the kept preset
        // filled even while bypassed (the toggle owns on/off). Rows flow
        // like flex-wrap: greedy fill per row.
        let eq_body_w = self.settings_body_w().min(SETTINGS_INPUT_W);
        let eq_group: iced::Element<'_, Message> = container(
            iced::widget::Column::with_children(
                eq_flow_rows(&eq_names, eq_body_w)
                    .into_iter()
                    .map(|row_names| {
                        iced::widget::Row::with_children(
                            row_names
                                .iter()
                                .map(|n| {
                                    let active = *n == self.eq_preset;
                                    button(btn_text(n.clone(), 12))
                                        .style(seg_button(active))
                                        .on_press(Message::SelectEqPreset(n.clone()))
                                        .padding(8)
                                        .into()
                                })
                                .collect::<Vec<iced::Element<'_, Message>>>(),
                        )
                        .spacing(2)
                        .into()
                    })
                    .collect::<Vec<iced::Element<'_, Message>>>(),
            )
            .spacing(2),
        )
        .style(seg_group)
        .padding(4)
        .into();
        let mut block = column![settings_input(eq_group)].spacing(10);
        // Rodio/no-device honesty note only (mpv shows nothing).
        let note = self.eq_note();
        if !note.is_empty() {
            block = block.push(settings_input(
                text(note).size(12).color(tk().text_muted).into(),
            ));
        }
        let eq_panel: iced::Element<'_, Message> = container(
            column![
                row![
                    iced::widget::Space::new().width(Fill),
                    text(self.language.enable_custom_eq())
                        .size(12)
                        .color(tk().text_muted),
                    toggler(self.eq_enabled)
                        .on_toggle(Message::EqToggled)
                        .style(red_toggle),
                ]
                .spacing(8)
                .align_y(iced::alignment::Vertical::Center),
                eq_graph::eq_graph(self.eq_gains),
                column![
                    text(self.language.eq_preamp(self.eq_preamp)).size(12),
                    pointing_slider(
                        MIN_GAIN_DB..=MAX_GAIN_DB,
                        self.eq_preamp,
                        Message::SetEqPreamp
                    )
                    .step(0.5_f32)
                    .style(themed_slider)
                    .width(Fill),
                ]
                .spacing(4),
            ]
            .spacing(8),
        )
        .style(card_bg)
        .padding(12)
        .width(Fill)
        .into();
        block.push(settings_input(eq_panel)).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fold_lowercases_strips_accents_and_punctuation() {
        assert_eq!(fold("Énergie: 100%"), "energie 100");
        assert_eq!(fold("  Cerrar   sesión "), "cerrar sesion");
        assert_eq!(fold("Last.fm"), "last fm");
        assert_eq!(fold(""), "");
    }

    #[test]
    fn every_query_word_must_match() {
        let hay = fold("Playback Volume leveling between songs");
        assert!(matches(&hay, &fold("vol")));
        assert!(matches(&hay, &fold("LEVEL songs")));
        assert!(!matches(&hay, &fold("volume theme")));
    }

    #[test]
    fn section_words_round_trip() {
        for s in SettingsSection::ALL {
            assert_eq!(SettingsSection::parse(s.word()), Some(s));
        }
        assert_eq!(
            SettingsSection::parse("APPEARANCE"),
            Some(SettingsSection::Appearance)
        );
        assert_eq!(SettingsSection::parse("nope"), None);
    }

    #[test]
    fn every_section_has_an_item() {
        for s in SettingsSection::ALL {
            assert!(SettingItem::ALL.iter().any(|i| i.section() == s), "{s:?}");
        }
    }
}
