//! yutu-ui lyrics translation: a translated line under each verse.
//!
//! Rules:
//! - One switch (`lyrics_translate` pref, off by default): Settings,
//!   the Now Playing options menu and `ctl lyrics translate` all send
//!   `TranslateMsg::SetOn`.
//! - Target language: the Now Playing menu pick for this run
//!   (`lang_override`, `ctl lyrics translate-lang`), else the Settings
//!   default (`lyrics_translate_lang` pref, empty = the app language).
//!   A new default drops the run's pick.
//! - Translations come from `yutu_core::lyrics_translate` (Google's free
//!   endpoint), one job at a time, only for the lyrics on screen (the
//!   playing song, plus a lyrics page opened for another song), only
//!   while the switch is on. Started after every update
//!   ([`AppState::translate_job_task`]), never in `view`.
//! - Lines are keyed by language then trimmed line text; `None` = no
//!   translation (already in that language). A failed job marks its
//!   lyrics so they are not retried until the switch or the language
//!   changes.
//! - The translation draws under the verse like romaji, after it when
//!   both show ([`AppState::lyric_note`]): every lyrics view (page,
//!   Now Playing, mini ticker) reads the note, so row heights count it.

#[allow(unused_imports)]
use super::*;
use std::borrow::Cow;
use std::collections::HashMap;
use yutu_core::lyrics_translate::{
    known_language, language_label, target_for_ui_language, TRANSLATE_LANGUAGES,
};
use yutu_core::LibraryStore;

/// Pref keys.
pub(crate) const TRANSLATE_PREF: &str = "lyrics_translate";
pub(crate) const TRANSLATE_LANG_PREF: &str = "lyrics_translate_lang";

/// Translated lines kept in memory (all languages); past it the map
/// starts over (the lyrics on screen translate again).
pub(crate) const TRANSLATED_LINES_CAP: usize = 4000;

/// Height cap of the Now Playing menu's language list (it scrolls).
const LANG_LIST_MAX_H: f32 = 320.0;

#[derive(Debug, Clone)]
pub enum TranslateMsg {
    /// The switch.
    SetOn(bool),
    /// Now Playing menu pick for this run (`None` = the default).
    SetLanguage(Option<String>),
    /// Settings default (`""` = the app language). Saved.
    SetDefault(String),
    /// Now Playing menu: the language list (`true`) or the options.
    ShowLanguages(bool),
    /// A translate job finished.
    #[cfg_attr(not(feature = "lyrics"), allow(dead_code))]
    Ready {
        lang: String,
        key: String,
        sent: Vec<String>,
        result: Result<Vec<Option<String>>, String>,
    },
}

#[derive(Default)]
pub(crate) struct TranslateUi {
    /// The switch (saved).
    pub(crate) on: bool,
    /// Settings default language code, empty = the app language (saved).
    pub(crate) default_lang: String,
    /// Now Playing menu pick, this run only.
    pub(crate) lang_override: Option<String>,
    /// language -> trimmed line -> translation (`None` = none needed).
    pub(crate) lines: HashMap<String, HashMap<String, Option<String>>>,
    /// A job is in flight.
    pub(crate) running: bool,
    /// Lyrics (see [`translate_key`]) whose last job failed.
    pub(crate) failed: Option<String>,
    /// The Now Playing menu shows the language list.
    pub(crate) menu_langs: bool,
}

impl TranslateUi {
    /// Read the saved switch and default language.
    pub(crate) fn load(&mut self, store: &LibraryStore) {
        self.on = store.get_pref(TRANSLATE_PREF).unwrap_or(None).as_deref() == Some("1");
        self.default_lang = store
            .get_pref(TRANSLATE_LANG_PREF)
            .unwrap_or(None)
            .and_then(|c| known_language(&c))
            .unwrap_or_default()
            .to_string();
    }
}

/// Identity of one lyrics result in one language (failure marker).
fn translate_key(lang: &str, id: &str, provider: yutu_core::LyricsProvider) -> String {
    format!("{lang}|{id}|{}", provider.label())
}

/// Visible lines of `lyrics` to translate: synced verses (stanza
/// markers skipped), else the plain text's lines; trimmed, deduped.
pub(crate) fn lines_to_translate(lyrics: &yutu_core::LyricsResult) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let synced = lyrics.synced.iter().map(|l| l.text.as_str());
    let source: Box<dyn Iterator<Item = &str>> = if lyrics.synced.is_empty() {
        Box::new(lyrics.plain.lines())
    } else {
        Box::new(synced)
    };
    for line in source {
        let line = line.trim();
        if !line.is_empty() && !out.iter().any(|l| l == line) {
            out.push(line.to_string());
        }
    }
    out
}

/// A note (romaji and/or translation, one per `\n`) broken like a
/// verse: each part on its own, so a translation never joins the
/// romaji's last row.
pub(crate) fn note_breaks(note: &str, width: f32, size: f32, font: iced::Font) -> String {
    note.split('\n')
        .map(|part| verse_breaks(part, width, size, font))
        .collect::<Vec<_>>()
        .join("\n")
}

impl AppState {
    /// Language the lyrics translate into right now.
    pub(crate) fn translate_lang(&self) -> &str {
        self.translate
            .lang_override
            .as_deref()
            .or_else(|| Some(self.translate.default_lang.as_str()).filter(|c| !c.is_empty()))
            .unwrap_or_else(|| target_for_ui_language(self.language.stored()))
    }

    /// Translation to show under `line`, when the switch is on and the
    /// line has one.
    pub(crate) fn translation_line(&self, line: &str) -> Option<&str> {
        if !self.translate.on {
            return None;
        }
        self.translate
            .lines
            .get(self.translate_lang())?
            .get(line.trim())?
            .as_deref()
    }

    /// What shows under a verse: its romaji, its translation, or both
    /// (romaji first, one `\n` between them).
    pub(crate) fn lyric_note(&self, line: &str) -> Option<Cow<'_, str>> {
        match (self.romaji_line(line), self.translation_line(line)) {
            (None, None) => None,
            (Some(r), None) => Some(Cow::Borrowed(r)),
            (None, Some(t)) => Some(Cow::Borrowed(t)),
            (Some(r), Some(t)) => Some(Cow::Owned(format!("{r}\n{t}"))),
        }
    }

    /// Fill levels for the note under the current verse: the romaji's
    /// sweep (see [`Self::romaji_sung_levels`]), the translation after
    /// it fully lit (it has no timing of its own).
    pub(crate) fn note_sung_levels(
        &self,
        l: &yutu_core::LyricLine,
        verse_levels: Option<&[f32]>,
    ) -> Option<Vec<f32>> {
        let mut levels = self.romaji_sung_levels(l, verse_levels)?;
        if let Some(t) = self.translation_line(&l.text) {
            levels.extend(std::iter::repeat_n(1.0, 1 + t.chars().count()));
        }
        Some(levels)
    }

    /// True when the last job for the lyrics shown for `id` failed.
    #[cfg_attr(not(feature = "lyrics"), allow(dead_code))]
    pub(crate) fn translate_failed_for(&self, id: &str) -> bool {
        let Some((provider, _)) = self.lyrics_display_entry(id) else {
            return false;
        };
        self.translate.failed.as_deref()
            == Some(translate_key(self.translate_lang(), id, provider).as_str())
    }

    /// Lyrics ids on screen: a lyrics page's song, then the playing one.
    fn translate_targets(&self) -> Vec<String> {
        let mut ids = Vec::new();
        if let Route::Lyrics(id) = &self.route {
            ids.push(id.clone());
        }
        if let Some(t) = self.queue.current() {
            if !ids.contains(&t.id) {
                ids.push(t.id.clone());
            }
        }
        ids
    }

    /// Start a translate job when the switch is on, none runs and the
    /// lyrics on screen have untranslated lines. Builds without the
    /// `lyrics` feature never start one.
    pub(crate) fn translate_job_task(&mut self) -> Option<iced::Task<Message>> {
        if !self.translate.on || self.translate.running {
            return None;
        }
        let lang = self.translate_lang().to_string();
        let known = self.translate.lines.get(&lang);
        let (key, missing) = self.translate_targets().into_iter().find_map(|id| {
            let (provider, lyrics) = self.lyrics_display_entry(&id)?;
            if lyrics.instrumental {
                return None;
            }
            let key = translate_key(&lang, &id, provider);
            if self.translate.failed.as_deref() == Some(key.as_str()) {
                return None;
            }
            let missing: Vec<String> = lines_to_translate(lyrics)
                .into_iter()
                .filter(|l| known.is_none_or(|k| !k.contains_key(l)))
                .collect();
            (!missing.is_empty()).then_some((key, missing))
        })?;
        #[cfg(feature = "lyrics")]
        {
            self.translate.running = true;
            let sent = missing.clone();
            let target = lang.clone();
            Some(iced::Task::perform(
                yutu_core::lyrics_translate::translate_lines(missing, target),
                move |result| {
                    Message::Translate(TranslateMsg::Ready {
                        lang: lang.clone(),
                        key: key.clone(),
                        sent: sent.clone(),
                        result,
                    })
                },
            ))
        }
        #[cfg(not(feature = "lyrics"))]
        {
            let _ = (key, missing);
            None
        }
    }

    pub(crate) fn update_translate(&mut self, msg: TranslateMsg) -> iced::Task<Message> {
        match msg {
            TranslateMsg::SetOn(on) => {
                self.translate.failed = None;
                if self.translate.on == on {
                    return iced::Task::none();
                }
                self.translate.on = on;
                if let Ok(store) = LibraryStore::open(&self.library_path) {
                    let _ = store.set_pref(TRANSLATE_PREF, if on { "1" } else { "0" });
                }
            }
            TranslateMsg::SetLanguage(code) => {
                self.translate.menu_langs = false;
                let code = code.and_then(|c| known_language(&c)).map(str::to_string);
                if self.translate.lang_override == code {
                    return iced::Task::none();
                }
                self.translate.lang_override = code;
                self.translate.failed = None;
            }
            TranslateMsg::SetDefault(code) => {
                self.sort_menu = None;
                let code = known_language(&code).unwrap_or_default().to_string();
                self.translate.lang_override = None;
                self.translate.failed = None;
                if self.translate.default_lang != code {
                    self.translate.default_lang = code;
                    if let Ok(store) = LibraryStore::open(&self.library_path) {
                        let _ = store.set_pref(TRANSLATE_LANG_PREF, &self.translate.default_lang);
                    }
                }
            }
            TranslateMsg::ShowLanguages(show) => {
                self.translate.menu_langs = show;
                return iced::Task::none();
            }
            TranslateMsg::Ready {
                lang,
                key,
                sent,
                result,
            } => {
                self.translate.running = false;
                match result {
                    Ok(got) if got.len() == sent.len() => {
                        let total: usize = self.translate.lines.values().map(HashMap::len).sum();
                        if total > TRANSLATED_LINES_CAP {
                            self.translate.lines.clear();
                        }
                        self.translate
                            .lines
                            .entry(lang)
                            .or_default()
                            .extend(sent.into_iter().zip(got));
                    }
                    Ok(_) => self.translate_failed(key, "translate answer misaligned".into()),
                    Err(e) => self.translate_failed(key, e),
                }
            }
        }
        // Rows changed height: re-center the live verse.
        if self.lyrics_follow {
            self.lyrics_follow_at = None;
            return self.lyric_follow_task();
        }
        iced::Task::none()
    }

    fn translate_failed(&mut self, key: String, e: String) {
        yutu_core::app_log::warn("translate", &e);
        self.translate.failed = Some(key);
        #[cfg(feature = "debug-panel")]
        {
            self.status = e;
        }
    }

    /// Picker rows for the default language (Settings): the app
    /// language first, then every offered language.
    pub(crate) fn translate_default_rows(&self) -> Vec<(String, bool, Message)> {
        let app = target_for_ui_language(self.language.stored());
        std::iter::once((
            self.language
                .lyrics_translate_app_language(language_label(app)),
            self.translate.default_lang.is_empty(),
            Message::Translate(TranslateMsg::SetDefault(String::new())),
        ))
        .chain(TRANSLATE_LANGUAGES.iter().map(|(code, label)| {
            (
                label.to_string(),
                self.translate.default_lang == *code,
                Message::Translate(TranslateMsg::SetDefault(code.to_string())),
            )
        }))
        .collect()
    }

    /// Settings label of the default language pick.
    #[cfg_attr(not(feature = "lyrics"), allow(dead_code))]
    pub(crate) fn translate_default_label(&self) -> String {
        if self.translate.default_lang.is_empty() {
            let app = target_for_ui_language(self.language.stored());
            self.language
                .lyrics_translate_app_language(language_label(app))
        } else {
            language_label(&self.translate.default_lang).to_string()
        }
    }

    /// Settings block: the switch, its note, the default language.
    pub(crate) fn translate_settings(&self) -> iced::Element<'_, Message> {
        #[cfg(feature = "lyrics")]
        {
            use iced::widget::{column, text, toggler};
            let l = self.language;
            column![
                column![
                    toggler(self.translate.on)
                        .label(l.lyrics_translate())
                        .on_toggle(|on| Message::Translate(TranslateMsg::SetOn(on)))
                        .style(red_toggle),
                    text(l.lyrics_translate_hint())
                        .size(12)
                        .color(tk().text_muted),
                ]
                .spacing(4),
                column![
                    text(l.lyrics_translate_default()).size(13),
                    self.settings_select(
                        SelectMenu::TranslateLanguage,
                        self.translate_default_label()
                    ),
                ]
                .spacing(6),
            ]
            .spacing(12)
            .into()
        }
        #[cfg(not(feature = "lyrics"))]
        iced::widget::Space::new().into()
    }

    /// Now Playing menu rows: the switch, then (while on) the language
    /// button that opens the list.
    #[cfg_attr(not(feature = "lyrics"), allow(dead_code))]
    pub(crate) fn translate_menu_rows(
        &self,
        line: &dyn Fn(String, iced::Element<'static, Message>) -> iced::Element<'static, Message>,
    ) -> Vec<iced::Element<'static, Message>> {
        use iced::widget::{button, row, text};
        let mut rows = vec![line(
            self.language.np_translate(),
            iced::widget::toggler(self.translate.on)
                .on_toggle(|on| Message::Translate(TranslateMsg::SetOn(on)))
                .style(red_toggle)
                .into(),
        )];
        if self.translate.on {
            let pick: iced::Element<'static, Message> = button(
                row![
                    text(language_label(self.translate_lang()).to_string())
                        .size(12)
                        .color(tk().text_muted),
                    btn_icon("chevron-right", 14.0, tk().text_muted),
                ]
                .spacing(6)
                .align_y(iced::alignment::Vertical::Center),
            )
            .style(icon_hover)
            .on_press(Message::Translate(TranslateMsg::ShowLanguages(true)))
            .padding([4, 6])
            .into();
            rows.push(line(self.language.np_translate_language(), pick));
        }
        rows
    }

    /// Now Playing menu page: back to the options, the default, then
    /// every offered language (the current one checked).
    pub(crate) fn translate_language_page(&self) -> iced::Element<'static, Message> {
        use iced::widget::{button, column, row, scrollable, text};
        use iced::Fill;
        let current = self.translate_lang();
        let pick_row = |label: String, on: bool, msg: Message| -> iced::Element<'static, Message> {
            let mark: iced::Element<'static, Message> = if on {
                btn_icon("check", 14.0, tk().accent)
            } else {
                iced::widget::Space::new()
                    .width(iced::Length::Fixed(14.0))
                    .into()
            };
            button(
                row![
                    text(label)
                        .size(13)
                        .color(if on { tk().accent } else { tk().text })
                        .width(Fill),
                    mark,
                ]
                .spacing(8)
                .align_y(iced::alignment::Vertical::Center),
            )
            .style(hover_row)
            .on_press(msg)
            .padding([7, 8])
            .width(Fill)
            .into()
        };
        let default = if self.translate.default_lang.is_empty() {
            target_for_ui_language(self.language.stored())
        } else {
            self.translate.default_lang.as_str()
        };
        let mut list: Vec<iced::Element<'static, Message>> = vec![pick_row(
            self.language
                .lyrics_translate_default_pick(language_label(default)),
            self.translate.lang_override.is_none(),
            Message::Translate(TranslateMsg::SetLanguage(None)),
        )];
        list.extend(TRANSLATE_LANGUAGES.iter().map(|(code, label)| {
            pick_row(
                label.to_string(),
                self.translate.lang_override.is_some() && current == *code,
                Message::Translate(TranslateMsg::SetLanguage(Some(code.to_string()))),
            )
        }));
        let header = row![
            button(btn_icon("chevron-left", 14.0, tk().text))
                .style(icon_hover)
                .on_press(Message::Translate(TranslateMsg::ShowLanguages(false)))
                .padding(4),
            text(self.language.np_translate_language())
                .size(13)
                .color(tk().text),
        ]
        .spacing(8)
        .align_y(iced::alignment::Vertical::Center)
        .height(iced::Length::Fixed(32.0));
        column![
            header,
            iced::widget::container(
                scrollable(column(list).spacing(0).width(Fill))
                    .direction(iced::widget::scrollable::Direction::Vertical(slim_bar()))
                    .width(Fill),
            )
            .max_height(LANG_LIST_MAX_H),
        ]
        .spacing(4)
        .into()
    }
}
