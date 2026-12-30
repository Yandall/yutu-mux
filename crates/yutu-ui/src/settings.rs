//! The Settings dialog: sections on the left, every setting on the
//! right in one continuous scroll, and a search box that filters them.
//!
//! Opened from the header's account menu (`account.rs`), the Narrow
//! library drawer, `ctl settings` and `ctl nav settings`. Each setting
//! is one [`SettingItem`]: its section, the words a search matches
//! (its labels in the UI language, plus the section title), and its
//! view. The section list scrolls to a section; the section the scroll
//! is in (measured by [`SectionProbe`]) stays lit while the others dim
//! (eased on the Animate tick). A search shows only the matching
//! settings, grouped under their section titles, nothing dimmed; a
//! section pick clears it.

#[allow(unused_imports)]
use super::*;
use crate::dropdown::dropdown;
use crate::pointing_slider::pointing_slider;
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
pub(crate) const SETTINGS_SCROLL_ID: &str = "settings-scroll";
/// Search field id (focused when the dialog opens).
pub(crate) const SETTINGS_SEARCH_ID: &str = "settings-search";

/// Dialog sections, in list order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsSection {
    #[default]
    Account,
    Playback,
    Downloads,
    Lyrics,
    Appearance,
    Shortcuts,
    Language,
    Connections,
    About,
}

impl SettingsSection {
    pub(crate) const ALL: [SettingsSection; 9] = [
        SettingsSection::Account,
        SettingsSection::Playback,
        SettingsSection::Downloads,
        SettingsSection::Lyrics,
        SettingsSection::Appearance,
        SettingsSection::Shortcuts,
        SettingsSection::Language,
        SettingsSection::Connections,
        SettingsSection::About,
    ];

    pub(crate) fn title(self, lang: Language) -> String {
        match self {
            SettingsSection::Account => lang.cookie_section_title(),
            SettingsSection::Playback => lang.playback_section(),
            SettingsSection::Downloads => lang.downloads_tab(),
            SettingsSection::Lyrics => lang.lyrics_section(),
            SettingsSection::Appearance => lang.appearance_section(),
            SettingsSection::Shortcuts => lang.shortcuts_section(),
            SettingsSection::Language => lang.language_section(),
            SettingsSection::Connections => lang.connections_section(),
            SettingsSection::About => lang.about_section(),
        }
    }

    pub(crate) fn icon(self) -> &'static str {
        match self {
            SettingsSection::Account => "user-round",
            SettingsSection::Playback => "volume",
            SettingsSection::Downloads => "download",
            SettingsSection::Lyrics => "mic-vocal",
            SettingsSection::Appearance => "palette",
            SettingsSection::Shortcuts => "keyboard",
            SettingsSection::Language => "languages",
            SettingsSection::Connections => "link",
            SettingsSection::About => "info",
        }
    }

    /// The word `ctl settings <section>` takes.
    pub(crate) fn word(self) -> &'static str {
        match self {
            SettingsSection::Account => "account",
            SettingsSection::Playback => "playback",
            SettingsSection::Downloads => "downloads",
            SettingsSection::Lyrics => "lyrics",
            SettingsSection::Appearance => "appearance",
            SettingsSection::Shortcuts => "shortcuts",
            SettingsSection::Language => "language",
            SettingsSection::Connections => "connections",
            SettingsSection::About => "about",
        }
    }

    pub(crate) fn parse(word: &str) -> Option<Self> {
        let word = word.trim();
        // The section's old name still opens it.
        if word.eq_ignore_ascii_case("scrobbling") {
            return Some(SettingsSection::Connections);
        }
        if ["keys", "keybinds", "keyboard"]
            .iter()
            .any(|w| w.eq_ignore_ascii_case(word))
        {
            return Some(SettingsSection::Shortcuts);
        }
        Self::ALL
            .into_iter()
            .find(|s| s.word().eq_ignore_ascii_case(word))
    }
}

/// One setting (or a small group that belongs together).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SettingItem {
    SignIn,
    Sync,
    Leveling,
    LogVolume,
    HideExplicit,
    Equalizer,
    KaraokeCpu,
    DownloadFolder,
    DownloadedPlaylist,
    DownloadVideos,
    DownloadStorage,
    Romaji,
    Translate,
    Theme,
    Backdrop,
    Font,
    Scale,
    Animations,
    Shortcuts,
    Language,
    Scrobbling,
    Discord,
    About,
    Debug,
}

impl SettingItem {
    /// Every item in display order.
    pub(crate) const ALL: [SettingItem; 24] = [
        SettingItem::SignIn,
        SettingItem::Sync,
        SettingItem::Leveling,
        SettingItem::LogVolume,
        SettingItem::HideExplicit,
        SettingItem::Equalizer,
        SettingItem::KaraokeCpu,
        SettingItem::DownloadFolder,
        SettingItem::DownloadedPlaylist,
        SettingItem::DownloadVideos,
        SettingItem::DownloadStorage,
        SettingItem::Romaji,
        SettingItem::Translate,
        SettingItem::Theme,
        SettingItem::Backdrop,
        SettingItem::Font,
        SettingItem::Scale,
        SettingItem::Animations,
        SettingItem::Shortcuts,
        SettingItem::Language,
        SettingItem::Scrobbling,
        SettingItem::Discord,
        SettingItem::About,
        SettingItem::Debug,
    ];

    pub(crate) fn section(self) -> SettingsSection {
        use SettingItem as I;
        match self {
            I::SignIn | I::Sync => SettingsSection::Account,
            I::Leveling | I::LogVolume | I::HideExplicit | I::Equalizer | I::KaraokeCpu => {
                SettingsSection::Playback
            }
            I::DownloadFolder | I::DownloadedPlaylist | I::DownloadVideos | I::DownloadStorage => {
                SettingsSection::Downloads
            }
            I::Romaji | I::Translate => SettingsSection::Lyrics,
            I::Theme | I::Backdrop | I::Font | I::Scale | I::Animations => {
                SettingsSection::Appearance
            }
            I::Language => SettingsSection::Language,
            I::Shortcuts => SettingsSection::Shortcuts,
            I::Scrobbling | I::Discord => SettingsSection::Connections,
            I::About | I::Debug => SettingsSection::About,
        }
    }
}

/// Dim veil strength over the sections the scroll is not in.
const DIM_ALPHA: f32 = 0.62;
/// A section counts as the one being read once its top passes this
/// share of the view (from the top): it lights up well before its
/// title reaches the top edge.
const ACTIVE_FRAC: f32 = 0.35;
/// Gap on each side of the divider between sections.
const SECTION_GAP: f32 = 32.0;
/// Gap between a section title and its first setting.
const TITLE_GAP: f32 = 18.0;
/// Gap between two settings of a section (the same everywhere).
const ITEM_GAP: f32 = 28.0;
/// Gap between the parts of one setting (rows of a group).
const INNER_GAP: f32 = 12.0;

#[derive(Default)]
pub(crate) struct SettingsUi {
    pub(crate) open: bool,
    /// The section being read (lit; the rest dim).
    pub(crate) section: SettingsSection,
    pub(crate) query: String,
    /// Last measured section layout (see [`SectionProbe`]).
    pub(crate) geom: Option<SectionGeom>,
    /// Scroll offset of the content.
    pub(crate) offset: f32,
    /// Veil level per section (index of [`SettingsSection::ALL`]),
    /// gliding toward 0 (lit) or 1 (dim).
    pub(crate) dim: [f32; 9],
    /// A section picked from the list stays lit while the scroll rests
    /// where the jump put it (a short section never reaches the read
    /// line, so tracking would light its neighbor): the jump's offset.
    pub(crate) pinned_at: Option<f32>,
    /// Until then the jump's own scroll event may still arrive: other
    /// offsets meanwhile are echoes from before it (a reopened list
    /// reports its fresh 0), never the reader moving on.
    pub(crate) jump_until: Option<std::time::Instant>,
    /// Scrobbling secrets as the dialog opened: closing writes them to
    /// the keychain only when they changed (a write per close would
    /// stall every close on a slow or locked keychain).
    pub(crate) secrets_at_open: Option<String>,
    /// The shortcut slot listening for keys (`keybinds.rs`).
    pub(crate) recording: Option<(crate::keybinds::KeyAction, usize)>,
}

/// Scroll drift that still counts as resting where a jump landed.
const PIN_DRIFT: f32 = 2.0;
/// How long a jump waits for its own scroll event.
const JUMP_LAND: std::time::Duration = std::time::Duration::from_millis(500);

/// Where each section sits in the scroll content.
#[derive(Debug, Clone, PartialEq)]
pub struct SectionGeom {
    /// Section, top (from the content top) and height, in order.
    pub(crate) sections: Vec<(SettingsSection, f32, f32)>,
    /// Visible height of the scroll.
    pub(crate) view_h: f32,
}

#[derive(Debug, Clone)]
pub enum SettingsMsg {
    /// Open the dialog (scrolled to a section when given).
    Open(Option<SettingsSection>),
    Close,
    /// Scroll to a section (clears the search).
    Section(SettingsSection),
    /// Search field edits.
    Query(String),
    /// The content scrolled.
    Scrolled(f32),
    /// Section layout measured; scroll to `jump` when set.
    Measured {
        geom: SectionGeom,
        jump: Option<SettingsSection>,
    },
}

/// Container id of a section's block in the scroll.
fn section_id(s: SettingsSection) -> iced::widget::Id {
    iced::widget::Id::from(format!("settings-sec-{}", s.word()))
}

/// Widget operation that finds the settings scrollable and the blocks
/// of every section inside it (child bounds inside a scrollable are
/// unscrolled, so a top is its y minus the content's y).
pub(crate) struct SectionProbe {
    scroll_id: iced::widget::Id,
    ids: Vec<(SettingsSection, iced::widget::Id)>,
    scroll: Option<(iced::Rectangle, iced::Rectangle)>,
    found: Vec<(SettingsSection, iced::Rectangle)>,
}

impl SectionProbe {
    fn new() -> Self {
        Self {
            scroll_id: iced::widget::Id::new(SETTINGS_SCROLL_ID),
            ids: SettingsSection::ALL
                .into_iter()
                .map(|s| (s, section_id(s)))
                .collect(),
            scroll: None,
            found: Vec::new(),
        }
    }
}

impl iced::advanced::widget::Operation<SectionGeom> for SectionProbe {
    fn traverse(
        &mut self,
        operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation<SectionGeom>),
    ) {
        operate(self);
    }

    fn container(&mut self, id: Option<&iced::widget::Id>, bounds: iced::Rectangle) {
        if self.scroll.is_none() {
            return;
        }
        if let Some((s, _)) = self.ids.iter().find(|(_, i)| Some(i) == id) {
            if !self.found.iter().any(|(f, _)| f == s) {
                self.found.push((*s, bounds));
            }
        }
    }

    fn scrollable(
        &mut self,
        id: Option<&iced::widget::Id>,
        bounds: iced::Rectangle,
        content_bounds: iced::Rectangle,
        _translation: iced::Vector,
        _state: &mut dyn iced::advanced::widget::operation::Scrollable,
    ) {
        if self.scroll.is_none() && id == Some(&self.scroll_id) {
            self.scroll = Some((bounds, content_bounds));
        }
    }

    fn finish(&self) -> iced::advanced::widget::operation::Outcome<SectionGeom> {
        use iced::advanced::widget::operation::Outcome;
        let Some((bounds, content)) = self.scroll else {
            return Outcome::None;
        };
        if self.found.is_empty() {
            return Outcome::None;
        }
        let mut sections: Vec<(SettingsSection, f32, f32)> = self
            .found
            .iter()
            .map(|(s, r)| (*s, r.y - content.y, r.height))
            .collect();
        sections.sort_by(|a, b| a.1.total_cmp(&b.1));
        Outcome::Some(SectionGeom {
            sections,
            view_h: bounds.height,
        })
    }
}

impl SectionGeom {
    /// The section being read at scroll `offset`: the last one whose
    /// top passed [`ACTIVE_FRAC`] of the view.
    pub(crate) fn active_at(&self, offset: f32) -> Option<SettingsSection> {
        let line = offset + self.view_h * ACTIVE_FRAC;
        self.sections
            .iter()
            .take_while(|(_, top, _)| *top <= line)
            .last()
            .or_else(|| self.sections.first())
            .map(|(s, _, _)| *s)
    }

    /// Room below the last section so it can scroll up to the top.
    pub(crate) fn tail_room(&self) -> f32 {
        self.sections
            .last()
            .map_or(0.0, |(_, _, h)| (self.view_h - h).max(0.0))
    }

    fn top_of(&self, s: SettingsSection) -> Option<f32> {
        self.sections
            .iter()
            .find(|(x, _, _)| *x == s)
            .map(|(_, top, _)| *top)
    }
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
        // The page moves: a held removal button is no longer under the
        // pointer.
        self.downloads.holding = None;
        match msg {
            SettingsMsg::Open(section) => {
                if self.modal_target() == 0.0 {
                    self.modal_anim = 0.0;
                }
                self.close_menu();
                self.account.menu_open = false;
                self.downloads.close_settings();
                self.count_space();
                self.show_suggest = false;
                self.clear_hovers();
                // The Narrow drawer's Settings row opens it.
                self.close_drawers();
                let was_open = self.settings.open;
                if let Some(section) = section {
                    self.settings.section = section;
                    self.settings.query.clear();
                }
                if !was_open {
                    // Opening lights the section it lands on at once.
                    self.settings.dim = self.settings_dim_targets();
                    // A new dialog's list starts at the top.
                    self.settings.offset = 0.0;
                    self.settings.pinned_at = None;
                    self.settings.secrets_at_open = Some(self.scrobble_secrets());
                }
                self.settings.open = true;
                let focus =
                    iced::widget::operation::focus(SETTINGS_SEARCH_ID).chain(Self::focus_probe());
                let jump = section.or((!was_open).then_some(self.settings.section));
                return iced::Task::batch([focus, Self::settings_probe(jump)]);
            }
            SettingsMsg::Close => {
                self.close_menu();
                self.settings.open = false;
                self.settings.recording = None;
                self.settings.query.clear();
                self.settings.pinned_at = None;
                self.settings.jump_until = None;
                // Scrobbling secrets go to the keychain once, on close,
                // and only when edited.
                if self.settings.secrets_at_open.take() != Some(self.scrobble_secrets()) {
                    self.persist_scrobble_secrets();
                }
            }
            SettingsMsg::Section(section) => {
                self.close_menu();
                self.settings.section = section;
                let was_searching = !self.settings.query.trim().is_empty();
                self.settings.query.clear();
                // From a search the full list must lay out first; the
                // probe then lands on the section.
                if was_searching || self.settings.geom.is_none() {
                    return Self::settings_probe(Some(section));
                }
                return self.settings_jump(section);
            }
            SettingsMsg::Query(query) => {
                self.close_menu();
                let was_empty = self.settings.query.trim().is_empty();
                self.settings.query = query;
                let now_empty = self.settings.query.trim().is_empty();
                self.settings.pinned_at = None;
                if was_empty && !now_empty {
                    // A new search reads from the top.
                    self.scroll_offsets.remove(SETTINGS_SCROLL);
                    return iced::widget::operation::snap_to(
                        SETTINGS_SCROLL_ID,
                        iced::widget::scrollable::RelativeOffset::START,
                    );
                }
                if !was_empty && now_empty {
                    // Back to the full list, where the reader was.
                    return Self::settings_probe(Some(self.settings.section));
                }
            }
            SettingsMsg::Scrolled(offset) => {
                self.settings.offset = offset;
                self.scroll_offsets.insert(SETTINGS_SCROLL, offset);
                if let Some(at) = self.settings.pinned_at {
                    let landed = (offset - at).abs() <= PIN_DRIFT;
                    let pending = self
                        .settings
                        .jump_until
                        .is_some_and(|t| std::time::Instant::now() < t);
                    if landed {
                        self.settings.jump_until = None;
                    } else if !pending {
                        // The reader scrolled on: track again.
                        self.settings.pinned_at = None;
                        self.settings.jump_until = None;
                    }
                }
                if self.settings_searching() {
                    return iced::Task::none();
                }
                // Layout can change under the scroll (a note appears, a
                // resize): measure again rather than trust the old tops.
                return Self::settings_probe(None);
            }
            SettingsMsg::Measured { geom, jump } => {
                if self.settings_searching() {
                    return iced::Task::none();
                }
                self.settings.geom = Some(geom);
                if let Some(section) = jump {
                    return self.settings_jump(section);
                }
                if self.settings.pinned_at.is_some() {
                    return iced::Task::none();
                }
                if let Some(active) = self
                    .settings
                    .geom
                    .as_ref()
                    .and_then(|g| g.active_at(self.settings.offset))
                {
                    self.settings.section = active;
                }
            }
        }
        iced::Task::none()
    }

    /// Measure the sections (see [`SectionProbe`]).
    fn settings_probe(jump: Option<SettingsSection>) -> iced::Task<Message> {
        iced::advanced::widget::operate(SectionProbe::new())
            .map(move |geom| Message::Settings(SettingsMsg::Measured { geom, jump }))
    }

    /// Scroll the content so `section` starts at the top.
    fn settings_jump(&mut self, section: SettingsSection) -> iced::Task<Message> {
        self.settings.section = section;
        let Some(top) = self.settings.geom.as_ref().and_then(|g| g.top_of(section)) else {
            return iced::Task::none();
        };
        self.settings.jump_until = Some(std::time::Instant::now() + JUMP_LAND);
        self.settings.pinned_at = Some(top);
        self.settings.offset = top;
        iced::widget::operation::scroll_to(
            SETTINGS_SCROLL_ID,
            iced::advanced::widget::operation::scrollable::AbsoluteOffset {
                x: None,
                y: Some(top),
            },
        )
    }

    pub(crate) fn settings_searching(&self) -> bool {
        !fold(&self.settings.query).is_empty()
    }

    /// Veil targets: the section being read lit, the rest dim (nothing
    /// dims during a search or while the dialog is closed).
    pub(crate) fn settings_dim_targets(&self) -> [f32; 9] {
        let mut out = [0.0; 9];
        if !self.settings.open || self.settings_searching() {
            return out;
        }
        for (i, s) in SettingsSection::ALL.into_iter().enumerate() {
            if s != self.settings.section {
                out[i] = 1.0;
            }
        }
        out
    }

    /// True while a section veil still glides.
    pub(crate) fn settings_dim_animating(&self) -> bool {
        self.settings.dim != self.settings_dim_targets()
    }

    /// One Animate step of the section veils (`unit_step` per tick, or
    /// a snap with animations off).
    pub(crate) fn step_settings_dim(&mut self, unit_step: Option<f32>) {
        let targets = self.settings_dim_targets();
        for (d, t) in self.settings.dim.iter_mut().zip(targets) {
            *d = match unit_step {
                Some(step) => ease_toward(*d, t, step),
                None => t,
            };
        }
    }

    /// Items this build and session show (sync only signed in, the
    /// debug census only with `debug-panel`, translation only with
    /// `lyrics`).
    pub(crate) fn settings_items(&self) -> Vec<SettingItem> {
        SettingItem::ALL
            .into_iter()
            .filter(|item| match item {
                SettingItem::Sync => self.signed_in(),
                SettingItem::Debug => cfg!(feature = "debug-panel"),
                SettingItem::Translate => cfg!(feature = "lyrics"),
                SettingItem::KaraokeCpu => cfg!(feature = "karaoke"),
                SettingItem::DownloadVideos => crate::download_videos::AVAILABLE,
                // Mica, Mica Alt and Acrylic exist on Windows only.
                SettingItem::Backdrop => cfg!(target_os = "windows"),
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
            SettingItem::Leveling => {
                words.extend([l.volume_leveling(), l.volume_leveling_hint()]);
            }
            SettingItem::KaraokeCpu => words.extend([
                l.karaoke_cpu(),
                l.karaoke_cpu_hint(),
                l.np_karaoke(),
                "CPU GPU".into(),
            ]),
            SettingItem::LogVolume => {
                words.extend([l.log_volume_label(), l.log_volume_hint()]);
            }
            SettingItem::HideExplicit => {
                words.extend([l.hide_explicit_label(), l.hide_explicit_hint()]);
            }
            SettingItem::DownloadedPlaylist => {
                words.extend([l.downloaded_playlist_label(), l.downloaded_playlist_hint()]);
            }
            SettingItem::DownloadFolder => {
                words.extend([l.download_folder(), l.open_folder(), l.change_folder()]);
            }
            SettingItem::DownloadVideos => {
                words.extend([
                    l.download_videos(),
                    l.download_videos_hint(),
                    l.video_quality(),
                ]);
            }
            SettingItem::DownloadStorage => {
                words.extend([
                    l.storage_used(),
                    l.remove_all_downloads(),
                    l.remove_all_videos(),
                ]);
            }
            SettingItem::Equalizer => {
                words.extend([l.enable_custom_eq(), l.eq_preamp(0.0), "EQ".into()]);
                words.extend(EqPreset::builtin_presets().into_iter().map(|p| p.name));
            }
            SettingItem::Romaji => {
                words.extend([l.lyrics_romaji(), l.lyrics_romaji_hint(), "romaji".into()])
            }
            SettingItem::Translate => {
                words.extend([
                    l.lyrics_translate(),
                    l.lyrics_translate_default(),
                    "Google Translate".into(),
                    "Better Lyrics".into(),
                ]);
                words.extend(
                    yutu_core::lyrics_translate::TRANSLATE_LANGUAGES
                        .iter()
                        .map(|(_, label)| label.to_string()),
                );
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
            SettingItem::Backdrop => {
                words.push(l.window_backdrop());
                words.extend(
                    yutu_core::backdrop::WindowBackdrop::ALL
                        .into_iter()
                        .map(|b| l.window_backdrop_pick(b)),
                );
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
                words.extend(Language::ALL.iter().map(|l| l.label().to_string()));
            }
            SettingItem::Scrobbling => words.extend([
                l.enable_scrobbling().to_string(),
                l.scrobble_lb_placeholder().to_string(),
                l.connections_section(),
                "ListenBrainz scrobble scrobbling".into(),
            ]),
            SettingItem::Discord => words.extend([
                l.discord_presence_label(),
                l.discord_presence_hint(),
                "Discord Rich Presence".into(),
            ]),
            SettingItem::About => words.extend([
                l.about_version(),
                l.check_for_updates(),
                l.about_license(),
                l.about_source(),
                l.about_notices(),
                l.about_backend(),
                "GitHub".into(),
            ]),
            SettingItem::Shortcuts => words.extend(self.keybind_keywords()),
            SettingItem::Debug => {
                words.extend([l.error_section_title(), l.cache_section_title()]);
            }
        }
        fold(&words.join(" "))
    }

    /// Items on screen: all of them, or every match of the search.
    pub(crate) fn settings_visible(&self) -> Vec<SettingItem> {
        let query = fold(&self.settings.query);
        self.settings_items()
            .into_iter()
            .filter(|item| query.is_empty() || matches(&self.setting_keywords(*item), &query))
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

        // Content: every section in one scroll (or the matches of a
        // search), each a measured block with its title on top. Blocks
        // other than the one being read sit under a fading veil.
        let mut content = column![].spacing(SECTION_GAP).width(Fill);
        if searching && visible.is_empty() {
            content = content.push(
                text(self.language.settings_no_match(self.settings.query.trim()))
                    .size(13)
                    .color(tk().text_muted),
            );
        }
        let mut first = true;
        for (i, s) in SettingsSection::ALL.into_iter().enumerate() {
            let items: Vec<SettingItem> = visible
                .iter()
                .copied()
                .filter(|it| it.section() == s)
                .collect();
            if items.is_empty() {
                continue;
            }
            // A divider between sections (never above the first).
            if !first {
                content = content.push(
                    container(Space::new())
                        .style(hairline)
                        .width(Fill)
                        .height(iced::Length::Fixed(1.0)),
                );
            }
            first = false;
            let mut settings = column![].spacing(ITEM_GAP).width(Fill);
            for item in items {
                settings = settings.push(self.setting_view(item));
            }
            let block = column![
                text(s.title(self.language)).size(18).font(bold_font()),
                settings,
            ]
            .spacing(TITLE_GAP)
            .width(Fill);
            let block: iced::Element<'_, Message> =
                container(block).id(section_id(s)).width(Fill).into();
            let dim = if searching { 0.0 } else { self.settings.dim[i] };
            // Always the same Stack (a clear veil when lit): swapping
            // the tree between a Stack and the bare block would rebuild
            // every widget state inside the section.
            let veil = tk().surface;
            content = content.push(Stack::with_children(vec![
                block,
                container(Space::new())
                    .style(move |_: &iced::Theme| iced::widget::container::Style {
                        background: (dim > 0.0).then_some(iced::Background::Color(iced::Color {
                            a: DIM_ALPHA * dim,
                            ..veil
                        })),
                        ..Default::default()
                    })
                    .width(Fill)
                    .height(Fill)
                    .into(),
            ]));
        }
        // Room after the last section so the list can land it on top.
        if !searching {
            let room = self.settings.geom.as_ref().map_or(0.0, |g| g.tail_room());
            content = content
                .push(Space::new().height(iced::Length::Fixed((room - SECTION_GAP).max(0.0))));
        }
        let body = scrollable(content.padding(iced::Padding {
            right: SCROLL_GUTTER,
            bottom: 8.0,
            ..Default::default()
        }))
        .id(SETTINGS_SCROLL_ID)
        .direction(iced::widget::scrollable::Direction::Vertical(slim_bar()))
        .style(move |t, s| slim_scroll_alpha(t, s, self.scroll_opacity(SETTINGS_SCROLL)))
        .on_scroll(|v| Message::Settings(SettingsMsg::Scrolled(v.absolute_offset().y)))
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
        // The Stack is there either way: wrapping the dialog only while
        // a menu is open would rebuild its tree and reset the scroll.
        let scrim: iced::Element<'_, Message> = if self.sort_menu.is_some() {
            mouse_area(container(text("").size(1)).width(Fill).height(Fill))
                .on_press(Message::CloseContext)
                .interaction(iced::mouse::Interaction::Idle)
                .into()
        } else {
            Space::new().into()
        };
        Some(Stack::with_children(vec![framed, scrim]).into())
    }

    /// Dropdown select face for a settings picker.
    pub(crate) fn settings_select(
        &self,
        kind: SelectMenu,
        label: String,
    ) -> iced::Element<'_, Message> {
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
                let mut block = column![].spacing(INNER_GAP + 4.0);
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
                column![text(l.sync_section_title()).size(13), self.sync_section(),]
                    .spacing(INNER_GAP)
                    .into()
            }
            SettingItem::Leveling => column![
                toggler(self.volume_leveling)
                    .label(l.volume_leveling())
                    .on_toggle(Message::VolumeLevelingToggled)
                    .text_size(13)
                    .style(red_toggle),
                text(l.volume_leveling_hint())
                    .size(12)
                    .color(tk().text_muted),
            ]
            .spacing(4)
            .into(),
            SettingItem::LogVolume => column![
                toggler(self.log_volume)
                    .label(l.log_volume_label())
                    .on_toggle(Message::SetLogVolume)
                    .text_size(13)
                    .style(red_toggle),
                text(l.log_volume_hint()).size(12).color(tk().text_muted),
            ]
            .spacing(4)
            .into(),
            SettingItem::HideExplicit => self.hide_explicit_setting(),
            SettingItem::DownloadFolder => self.download_folder_setting(),
            SettingItem::DownloadedPlaylist => self.downloaded_playlist_setting(),
            SettingItem::DownloadVideos => self.download_videos_setting(),
            SettingItem::DownloadStorage => self.download_storage_setting(),
            SettingItem::Equalizer => self.equalizer_setting(),
            SettingItem::KaraokeCpu => self.karaoke_cpu_setting(),
            SettingItem::Romaji => self.romaji_settings(),
            SettingItem::Translate => self.translate_settings(),
            SettingItem::Theme => self.theme_settings(),
            SettingItem::Backdrop => {
                let mut block = column![
                    text(l.window_backdrop()).size(13),
                    self.settings_select(
                        SelectMenu::WindowBackdrop,
                        l.window_backdrop_pick(self.window_backdrop)
                    ),
                ]
                .spacing(6);
                // Picked after launch: the see-through surface needs a
                // fresh start (the queue restores paused, like Font).
                if self.backdrop_needs_relaunch() {
                    block = block.push(
                        button(pill_label(l.relaunch_to_apply()))
                            .style(ghost_button)
                            .on_press(Message::RelaunchNow)
                            .padding([12, 16])
                            .height(iced::Length::Fixed(PILL_H)),
                    );
                }
                if self.backdrop_unsupported() {
                    block = block.push(
                        text(l.window_backdrop_unsupported())
                            .size(12)
                            .color(tk().text_muted),
                    );
                }
                block.into()
            }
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
                        button(pill_label(l.relaunch_to_apply()))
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
                    .text_size(13)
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
            SettingItem::Scrobbling => settings_input(self.scrobble_fields()),
            SettingItem::Discord => self.discord_presence_setting(),
            SettingItem::About => column![
                text(l.about_version()).size(13),
                self.update_section(),
                text(l.about_license()).size(12).color(tk().text_muted),
                button(pill_label(l.about_source()))
                    .style(ghost_button)
                    .on_press(Message::OpenUrl(GITHUB_URL.to_string()))
                    .padding([12, 16])
                    .height(iced::Length::Fixed(PILL_H)),
                text(l.about_notices()).size(12).color(tk().text_muted),
                text(l.about_backend()).size(12).color(tk().text_muted),
            ]
            .spacing(4)
            .into(),
            SettingItem::Shortcuts => self.keybinds_setting(),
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

/// A captured Esc (a focused input took it to unfocus) as the app's
/// Esc, for the open Settings dialog; anything else is not ours.
pub(crate) fn captured_esc(event: &iced::Event, status: iced::event::Status) -> Option<Message> {
    match event {
        iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
            key: iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
            ..
        }) if status == iced::event::Status::Captured => Some(Message::CloseContext),
        _ => None,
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
