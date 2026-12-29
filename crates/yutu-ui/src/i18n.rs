//! App language: the system locale picks one of the catalogs on first
//! launch, Settings switches it. User-facing strings live in Fluent
//! catalogs (`assets/locales/<lang>/app.ftl`, one message per
//! [`Language`] method below); the UI resolves them through
//! [`Language::tr`] with an English fallback, so a missing key in a
//! new language can never blank the UI. Translators only edit `.ftl`
//! files.
//!
//! Adding a language: copy `en/app.ftl`, translate the values (keep
//! `{ $placeables }` verbatim, plural forms through Fluent selectors
//! when the language needs them, `failure-markers` listing the words
//! every failure message uses), add a [`Language`] variant and its
//! row in `SPECS` (same order), then run
//! `scripts/i18n/verify_translations.py <lang>` to check the catalog
//! against YouTube Music's own labels, Unicode CLDR and GNOME's
//! translations. Tests pin that every catalog has exactly the
//! English keys and placeables, and the same failure verdicts.
//!
//! Proper nouns (third-party feature names, EQ preset names, font
//! names) stay untranslated at the call site. Log output stays English.

use fluent_bundle::{FluentArgs, FluentBundle, FluentResource, FluentValue};
use unic_langid::LanguageIdentifier;

/// One row per [`Language`], in picker order (index = variant order).
struct Spec {
    /// Stored pref value and Fluent locale (`en`, `pt-BR`, `zh-CN`).
    code: &'static str,
    /// Picker label: the language's own name (Unicode CLDR), with the
    /// capital a picker row takes.
    label: &'static str,
    /// Innertube `hl`: server-side shelf titles and subtitles come
    /// back in the UI language.
    hl: &'static str,
    /// Lowercase locale tags (`LANG`'s part before `_`, `.` or `@`)
    /// and names that pick this language.
    tags: &'static [&'static str],
    /// The catalog itself.
    source: &'static str,
}

const SPECS: [Spec; 12] = [
    Spec {
        code: "en",
        label: "English",
        hl: "en",
        tags: &["en", "english"],
        source: include_str!("../assets/locales/en/app.ftl"),
    },
    Spec {
        code: "es",
        label: "Español",
        hl: "es",
        tags: &["es", "espanol", "español", "spanish", "castellano"],
        source: include_str!("../assets/locales/es/app.ftl"),
    },
    Spec {
        code: "pt-BR",
        label: "Português (Brasil)",
        hl: "pt",
        tags: &["pt", "português", "portugues", "portuguese"],
        source: include_str!("../assets/locales/pt-BR/app.ftl"),
    },
    Spec {
        code: "fr",
        label: "Français",
        hl: "fr",
        tags: &["fr", "français", "francais", "french"],
        source: include_str!("../assets/locales/fr/app.ftl"),
    },
    Spec {
        code: "de",
        label: "Deutsch",
        hl: "de",
        tags: &["de", "deutsch", "german"],
        source: include_str!("../assets/locales/de/app.ftl"),
    },
    Spec {
        code: "it",
        label: "Italiano",
        hl: "it",
        tags: &["it", "italiano", "italian"],
        source: include_str!("../assets/locales/it/app.ftl"),
    },
    Spec {
        code: "ru",
        label: "Русский",
        hl: "ru",
        tags: &["ru", "русский", "russian"],
        source: include_str!("../assets/locales/ru/app.ftl"),
    },
    Spec {
        code: "tr",
        label: "Türkçe",
        hl: "tr",
        tags: &["tr", "türkçe", "turkce", "turkish"],
        source: include_str!("../assets/locales/tr/app.ftl"),
    },
    Spec {
        code: "id",
        label: "Bahasa Indonesia",
        hl: "id",
        tags: &["id", "in", "bahasa indonesia", "indonesia", "indonesian"],
        source: include_str!("../assets/locales/id/app.ftl"),
    },
    Spec {
        code: "ja",
        label: "日本語",
        hl: "ja",
        tags: &["ja", "日本語", "japanese"],
        source: include_str!("../assets/locales/ja/app.ftl"),
    },
    Spec {
        code: "ko",
        label: "한국어",
        hl: "ko",
        tags: &["ko", "한국어", "korean"],
        source: include_str!("../assets/locales/ko/app.ftl"),
    },
    Spec {
        code: "zh-CN",
        label: "简体中文",
        hl: "zh-CN",
        tags: &["zh", "简体中文", "中文", "chinese"],
        source: include_str!("../assets/locales/zh-CN/app.ftl"),
    },
];

// Per-thread bundles, built once on first use: `FluentBundle` is
// deliberately `!Send` (memoized formatters), and every lookup here
// runs on the calling thread, so thread-locals are the honest home
// for them (no lock, no rebuild per string).
thread_local! {
    static BUNDLES: Vec<FluentBundle<FluentResource>> = SPECS
        .iter()
        .map(|spec| load_bundle(spec.code.parse().expect("valid locale code"), spec.source))
        .collect();
}

#[cfg(test)]
thread_local! {
    /// Test-only pseudo-locale switch (this thread): every looked-up
    /// string comes back stretched (`pseudo_stretch`), so layout tests
    /// catch labels that only fit English before a longer language
    /// ships.
    pub(crate) static PSEUDO_LOCALE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Pseudo-locale text: every vowel doubled inside brackets, about a
/// third longer than English, like German or Finnish labels.
#[cfg(test)]
pub(crate) fn pseudo_stretch(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2 + 2);
    out.push('[');
    for c in s.chars() {
        out.push(c);
        if "aeiouAEIOU".contains(c) {
            out.push(c);
        }
    }
    out.push(']');
    out
}

#[cfg(test)]
fn pseudo_finish(s: String) -> String {
    if PSEUDO_LOCALE.with(|p| p.get()) {
        pseudo_stretch(&s)
    } else {
        s
    }
}

#[cfg(not(test))]
fn pseudo_finish(s: String) -> String {
    s
}

/// Parse one catalog; a broken `.ftl` file is a programming error and
/// fails fast at first use (tests render views in every language).
fn load_bundle(locale: LanguageIdentifier, src: &'static str) -> FluentBundle<FluentResource> {
    let resource = FluentResource::try_new(src.to_string()).expect("valid app.ftl catalog");
    let mut bundle = FluentBundle::new(vec![locale]);
    // No bidi isolation: the extra markers would leak into labels and
    // break width-sensitive truncation.
    bundle.set_use_isolating(false);
    bundle
        .add_resource(resource)
        .expect("no duplicate message ids");
    bundle
}

/// A placeable value: plain counts go in as numbers so catalogs can
/// pick plural forms (`{ $n -> [one] ... *[other] ... }`); everything
/// else (titles, ids, `007`) stays text.
fn arg_value(value: &str) -> FluentValue<'_> {
    let canonical = !value.is_empty()
        && value.len() <= 15
        && value.bytes().all(|b| b.is_ascii_digit())
        && (value == "0" || !value.starts_with('0'));
    match value.parse::<i64>() {
        Ok(n) if canonical => FluentValue::from(n),
        _ => FluentValue::from(value),
    }
}

/// UI language: persisted in SQLite (`language` pref), defaulting to
/// the system locale on first launch. Applies instantly (views read it
/// every frame, so no relaunch is needed).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Language {
    #[default]
    English,
    Spanish,
    Portuguese,
    French,
    German,
    Italian,
    Russian,
    Turkish,
    Indonesian,
    Japanese,
    Korean,
    ChineseSimplified,
}

impl Language {
    /// Every language, in picker order.
    pub const ALL: [Language; 12] = [
        Self::English,
        Self::Spanish,
        Self::Portuguese,
        Self::French,
        Self::German,
        Self::Italian,
        Self::Russian,
        Self::Turkish,
        Self::Indonesian,
        Self::Japanese,
        Self::Korean,
        Self::ChineseSimplified,
    ];

    fn spec(self) -> &'static Spec {
        &SPECS[self as usize]
    }

    /// Format one message from one bundle (`None` when the id is
    /// missing there).
    fn format_one(
        bundle: &FluentBundle<FluentResource>,
        id: &str,
        args: Option<&FluentArgs<'_>>,
    ) -> Option<String> {
        let message = bundle.get_message(id)?;
        let pattern = message.value()?;
        let mut errors = Vec::new();
        let value = bundle.format_pattern(pattern, args, &mut errors);
        // Tests render views in every language, so a bad placeable or
        // a missing arg fails there, not in a user's face.
        debug_assert!(errors.is_empty(), "fluent {id}: {errors:?}");
        Some(value.into_owned())
    }

    /// Look up `id` in `primary`, falling back to `fallback`.
    fn resolve_in(
        primary: &FluentBundle<FluentResource>,
        fallback: &FluentBundle<FluentResource>,
        id: &str,
        args: Option<&FluentArgs<'_>>,
    ) -> Option<String> {
        Self::format_one(primary, id, args).or_else(|| Self::format_one(fallback, id, args))
    }

    /// Resolve a message (with optional `$placeable` arguments),
    /// falling back to English and then to the id itself (a missing
    /// key degrades to English, never to blank).
    fn resolve(self, id: &str, args: Option<&FluentArgs<'_>>) -> String {
        let s = BUNDLES.with(|all| {
            Self::resolve_in(&all[self as usize], &all[0], id, args)
                .unwrap_or_else(|| id.to_string())
        });
        pseudo_finish(s)
    }

    /// Resolve a plain message id.
    fn tr(&self, id: &str) -> String {
        self.resolve(id, None)
    }

    /// Resolve a message with `$placeable` arguments (same fallback).
    fn tr_args(&self, id: &str, args: &[(&str, &str)]) -> String {
        let mut map = FluentArgs::new();
        for (key, value) in args {
            map.set(*key, arg_value(value));
        }
        self.resolve(id, Some(&map))
    }

    /// Picker label: language names stay in their own language, the
    /// same whatever the UI language (standard picker convention).
    pub fn label(self) -> &'static str {
        self.spec().label
    }

    /// Stored pref value (`en`, `es`, `pt-BR`, ...).
    pub fn stored(self) -> &'static str {
        self.spec().code
    }

    /// Parse a stored value, picker label, or locale-ish tag; unknown
    /// input falls back to English (prefs must never break the UI).
    pub fn parse(raw: &str) -> Self {
        let key = raw.trim().to_lowercase();
        Self::ALL
            .into_iter()
            .find(|lang| {
                let spec = lang.spec();
                spec.code.eq_ignore_ascii_case(&key)
                    || spec.label.to_lowercase() == key
                    || spec.tags.contains(&key.as_str())
            })
            .unwrap_or_else(|| Self::from_locale_value(raw))
    }

    /// Match a locale value (`es_ES.UTF-8`, `pt-BR`, `zh_TW`, `en_US`):
    /// the part before any `:`, `_`, `.`, `-` or `@` decides. Every
    /// Chinese locale gets Simplified Chinese (the one Chinese catalog),
    /// every Portuguese one Brazilian Portuguese. Pure so tests can pin
    /// it without env mutation.
    pub fn from_locale_value(value: &str) -> Self {
        let tag = value
            .split(':')
            .next()
            .unwrap_or("")
            .split(['_', '.', '@', '-'])
            .next()
            .unwrap_or("")
            .trim()
            .to_lowercase();
        if tag.is_empty() {
            return Self::English;
        }
        Self::ALL
            .into_iter()
            .find(|lang| lang.spec().tags.contains(&tag.as_str()))
            .unwrap_or(Self::English)
    }

    /// Innertube `hl` code: server-side shelf titles and subtitles
    /// come back in the UI language.
    pub fn hl(self) -> &'static str {
        self.spec().hl
    }

    /// First-launch default from the system locale (`LANGUAGE`, then
    /// `LC_ALL`, `LC_MESSAGES`, then `LANG`): the first tag the app
    /// has a catalog for, English otherwise (including unset or
    /// unreadable).
    pub fn system_default() -> Self {
        for key in ["LANGUAGE", "LC_ALL", "LC_MESSAGES", "LANG"] {
            if let Ok(value) = std::env::var(key) {
                // `LANGUAGE` may list several (`es:en`): the first wins.
                let first = value.split(':').next().unwrap_or("").trim();
                if !first.is_empty() {
                    return Self::from_locale_value(first);
                }
            }
        }
        Self::English
    }

    // Settings: language section.
    pub fn language_section(self) -> String {
        self.tr("language-section")
    }

    // Settings dialog title.
    pub fn settings_title(self) -> String {
        self.tr("settings-title")
    }
    pub fn settings_search_placeholder(self) -> String {
        self.tr("settings-search-placeholder")
    }
    pub fn settings_no_match(self, query: &str) -> String {
        self.tr_args("settings-no-match", &[("query", query)])
    }
    // Account menu while signed out.
    pub fn account_not_signed_in(self) -> String {
        self.tr("account-not-signed-in")
    }

    // Home greeting for a 24h local hour (same 5/12/18 bounds as before).
    pub fn greeting(self, hour: u8) -> String {
        match hour {
            5..12 => self.tr("greeting-morning"),
            12..18 => self.tr("greeting-day"),
            18..23 => self.tr("greeting-evening"),
            _ => self.tr("greeting-night"),
        }
    }

    /// Release status filter: only failures surface. Each catalog
    /// lists its own failure words (`failure-markers`, comma separated,
    /// lowercase): every failure message contains one, no info line
    /// does (queued, cleared, gone-air honest notes stay silent). A
    /// test pins the same verdicts in every language.
    pub fn is_failure_line(self, status: &str) -> bool {
        let lower = status.to_lowercase();
        self.tr("failure-markers")
            .split(',')
            .map(str::trim)
            .filter(|m| !m.is_empty())
            .any(|m| lower.contains(m))
    }

    /// Relative sync time (`never`, `just now`, `5m ago` ...).
    pub fn sync_ago(self, last_sync_unix: Option<i64>, now_unix: i64) -> String {
        match last_sync_unix {
            None => self.tr("sync-never"),
            Some(t) => {
                let ago = now_unix.saturating_sub(t);
                if ago < 60 {
                    self.tr("sync-just-now")
                } else if ago < 3_600 {
                    self.tr_args("sync-m", &[("n", &(ago / 60).to_string())])
                } else if ago < 86_400 {
                    self.tr_args("sync-h", &[("n", &(ago / 3_600).to_string())])
                } else {
                    self.tr_args("sync-d", &[("n", &(ago / 86_400).to_string())])
                }
            }
        }
    }

    /// History group header for a section (older months read
    /// `septiembre de 2026` in Spanish).
    pub fn history_section(self, section: &yutu_core::HistorySection) -> String {
        use yutu_core::HistorySection as S;
        match section {
            S::Today => self.tr("history-today"),
            S::Yesterday => self.tr("history-yesterday"),
            S::ThisWeek => self.tr("history-this-week"),
            S::ThisMonth => self.tr("history-this-month"),
            S::Older { year, month } => {
                let name = self.tr(&format!("month-{month}"));
                self.tr_args(
                    "history-older",
                    &[("month", &name), ("year", &year.to_string())],
                )
            }
        }
    }

    // Sidebar + header nav.
    pub fn nav_home(self) -> String {
        self.tr("nav-home")
    }
    pub fn nav_explore(self) -> String {
        self.tr("nav-explore")
    }
    pub fn explore_failed(self) -> String {
        self.tr("explore-failed")
    }
    pub fn nav_search(self) -> String {
        self.tr("nav-search")
    }
    pub(crate) fn history_header(self, header: &crate::views_search::HistoryHeader) -> String {
        use crate::views_search::HistoryHeader as H;
        match header {
            H::Bucket(s) => self.history_section(s),
            H::LastWeek => self.tr("history-last-week"),
            H::Named(name) => name.clone(),
        }
    }
    pub fn history_songs(self, total: usize) -> String {
        self.tr_args("history-songs", &[("total", &total.to_string())])
    }
    pub fn nav_history(self) -> String {
        self.tr("nav-history")
    }
    pub fn search_placeholder(self) -> String {
        self.tr("search-placeholder")
    }
    pub fn history_filter_placeholder(self) -> String {
        self.tr("history-filter-placeholder")
    }
    pub fn playlist_filter_placeholder(self) -> String {
        self.tr("playlist-filter-placeholder")
    }
    /// Text field right-click menu: Cut, Copy, Paste, Select all.
    pub fn edit_menu_labels(self) -> [String; 4] {
        [
            self.tr("edit-cut"),
            self.tr("edit-copy"),
            self.tr("edit-paste"),
            self.tr("edit-select-all"),
        ]
    }
    pub fn export_playlist_csv(self) -> String {
        self.tr("export-playlist-csv")
    }
    pub fn fail_export(self, title: &str) -> String {
        self.tr_args("fail-export", &[("title", title)])
    }
    // Downloads and the Library page.
    pub fn nav_library(self) -> String {
        self.tr("nav-library")
    }
    pub fn download(self) -> String {
        self.tr("download")
    }
    pub fn remove_download(self) -> String {
        self.tr("remove-download")
    }
    pub fn downloads_tab(self) -> String {
        self.tr("downloads-tab")
    }
    pub fn sort_recent(self) -> String {
        self.tr("sort-recent")
    }
    pub fn sort_az(self) -> String {
        self.tr("sort-az")
    }
    pub fn sort_za(self) -> String {
        self.tr("sort-za")
    }
    pub fn library_empty(self) -> String {
        self.tr("library-empty")
    }
    pub fn downloads_empty(self) -> String {
        self.tr("downloads-empty")
    }
    pub fn downloads_saved(self) -> String {
        self.tr("downloads-saved")
    }
    pub fn downloaded_playlist_label(self) -> String {
        self.tr("downloaded-playlist-label")
    }
    pub fn show_more_count(self, n: usize) -> String {
        self.tr_args("show-more-count", &[("n", &n.to_string())])
    }
    pub fn downloaded_playlist_hint(self) -> String {
        self.tr("downloaded-playlist-hint")
    }
    pub fn download_folder(self) -> String {
        self.tr("download-folder")
    }
    pub fn open_folder(self) -> String {
        self.tr("open-folder")
    }
    pub fn change_folder(self) -> String {
        self.tr("change-folder")
    }
    pub fn default_folder(self) -> String {
        self.tr("default-folder")
    }
    pub fn moving_downloads(self) -> String {
        self.tr("moving-downloads")
    }
    pub fn download_folder_missing(self) -> String {
        self.tr("download-folder-missing")
    }
    pub fn download_videos(self) -> String {
        self.tr("download-videos")
    }
    pub fn download_videos_hint(self) -> String {
        self.tr("download-videos-hint")
    }
    pub fn storage_used(self) -> String {
        self.tr("storage-used")
    }
    pub fn hide_downloads(self) -> String {
        self.tr("hide-downloads")
    }
    pub fn remove_all_downloads(self) -> String {
        self.tr("remove-all-downloads")
    }
    pub fn remove_all_videos(self) -> String {
        self.tr("remove-all-videos")
    }
    pub fn remove_all_downloads_ask(self) -> String {
        self.tr("remove-all-downloads-ask")
    }
    pub fn remove_all_videos_ask(self) -> String {
        self.tr("remove-all-videos-ask")
    }
    pub fn remove_word(self) -> String {
        self.tr("remove-word")
    }
    pub fn fail_download_folder(self) -> String {
        self.tr("fail-download-folder")
    }
    pub fn downloads_progress(self, done: usize, total: usize) -> String {
        self.tr_args(
            "downloads-progress",
            &[("done", &done.to_string()), ("total", &total.to_string())],
        )
    }
    pub fn fail_download(self, title: &str) -> String {
        self.tr_args("fail-download", &[("title", title)])
    }
    pub fn fail_remove_download(self, title: &str) -> String {
        self.tr_args("fail-remove-download", &[("title", title)])
    }
    pub fn playlist_exported(self, title: &str, path: &str) -> String {
        self.tr_args("playlist-exported", &[("title", title), ("path", path)])
    }
    pub fn new_playlist(self) -> String {
        self.tr("new-playlist")
    }
    pub fn new_playlist_tab_create(self) -> String {
        self.tr("new-playlist-tab-create")
    }
    pub fn new_playlist_tab_import(self) -> String {
        self.tr("new-playlist-tab-import")
    }
    pub fn new_playlist_title_label(self) -> String {
        self.tr("new-playlist-title-label")
    }
    pub fn new_playlist_description_label(self) -> String {
        self.tr("new-playlist-description-label")
    }
    pub fn new_playlist_link_label(self) -> String {
        self.tr("new-playlist-link-label")
    }
    pub fn new_playlist_title_placeholder(self) -> String {
        self.tr("new-playlist-title-placeholder")
    }
    pub fn new_playlist_title_optional(self) -> String {
        self.tr("new-playlist-title-optional")
    }
    pub fn new_playlist_description_placeholder(self) -> String {
        self.tr("new-playlist-description-placeholder")
    }
    pub fn new_playlist_visibility(self) -> String {
        self.tr("new-playlist-visibility")
    }
    pub fn privacy_label(self, privacy: yutu_core::PlaylistPrivacy) -> String {
        use yutu_core::PlaylistPrivacy;
        self.tr(match privacy {
            PlaylistPrivacy::Public => "privacy-public",
            PlaylistPrivacy::Unlisted => "privacy-unlisted",
            PlaylistPrivacy::Private => "privacy-private",
        })
    }
    pub fn new_playlist_local_hint(self) -> String {
        self.tr("new-playlist-local-hint")
    }
    pub fn new_playlist_link_placeholder(self) -> String {
        self.tr("new-playlist-link-placeholder")
    }
    pub fn new_playlist_import_hint(self) -> String {
        self.tr("new-playlist-import-hint")
    }
    pub fn new_playlist_create(self) -> String {
        self.tr("new-playlist-create")
    }
    pub fn new_playlist_import(self) -> String {
        self.tr("new-playlist-import")
    }
    pub fn new_playlist_importing(self) -> String {
        self.tr("new-playlist-importing")
    }
    pub fn new_playlist_cancel(self) -> String {
        self.tr("new-playlist-cancel")
    }
    pub fn new_playlist_bad_link(self) -> String {
        self.tr("new-playlist-bad-link")
    }
    pub fn new_playlist_import_failed(self) -> String {
        self.tr("new-playlist-import-failed")
    }
    pub fn new_playlist_import_empty(self) -> String {
        self.tr("new-playlist-import-empty")
    }
    pub fn new_playlist_imported_title(self) -> String {
        self.tr("new-playlist-imported-title")
    }
    pub fn playlist_imported(self, title: &str, n: usize, swapped: usize) -> String {
        if swapped == 0 {
            return self.tr_args(
                "playlist-imported",
                &[("title", title), ("n", &n.to_string())],
            );
        }
        self.tr_args(
            "playlist-imported-swapped",
            &[
                ("title", title),
                ("n", &n.to_string()),
                ("swapped", &swapped.to_string()),
            ],
        )
    }
    pub fn new_playlist_link_tooltip(self) -> String {
        self.tr("new-playlist-link-tooltip")
    }
    pub fn new_playlist_choose_file(self) -> String {
        self.tr("new-playlist-choose-file")
    }
    /// Source read failure, per platform (YouTube and files have their
    /// own wording).
    pub fn new_playlist_import_failed_from(self, platform: &str) -> String {
        match platform {
            "YouTube Music" => self.tr("new-playlist-import-failed"),
            "file" => self.tr("new-playlist-file-failed"),
            _ => self.tr_args("new-playlist-import-failed-from", &[("platform", platform)]),
        }
    }
    pub fn new_playlist_none_found(self) -> String {
        self.tr("new-playlist-none-found")
    }
    pub fn import_summary_title(self, title: &str) -> String {
        self.tr_args("import-summary-title", &[("title", title)])
    }
    pub fn import_summary_added(self, added: usize, total: usize) -> String {
        self.tr_args(
            "import-summary-added",
            &[("added", &added.to_string()), ("total", &total.to_string())],
        )
    }
    pub fn import_summary_repeats(self, n: usize) -> String {
        self.tr_args("import-summary-repeats", &[("n", &n.to_string())])
    }
    pub fn import_summary_missing(self, n: usize) -> String {
        self.tr_args("import-summary-missing", &[("n", &n.to_string())])
    }
    pub fn import_summary_more(self, n: usize) -> String {
        self.tr_args("import-summary-more", &[("n", &n.to_string())])
    }
    pub fn import_summary_limit(self, limit: yutu_core::playlist_sources::ReadLimit) -> String {
        use yutu_core::playlist_sources::ReadLimit;
        match limit {
            ReadLimit::Partial { got, total } => self.tr_args(
                "import-summary-partial",
                &[("got", &got.to_string()), ("total", &total.to_string())],
            ),
            ReadLimit::SpotifyCap(n) => {
                self.tr_args("import-summary-spotify-cap", &[("n", &n.to_string())])
            }
        }
    }
    pub fn new_playlist_progress(self, done: usize, total: usize) -> String {
        self.tr_args(
            "new-playlist-progress",
            &[("done", &done.to_string()), ("total", &total.to_string())],
        )
    }
    pub fn history_title(self) -> String {
        self.tr("history-title")
    }
    pub fn history_plays(self, total: usize) -> String {
        self.tr_args("history-plays", &[("total", &total.to_string())])
    }
    pub fn history_matches(self, total: usize) -> String {
        self.tr_args("history-matches", &[("total", &total.to_string())])
    }
    pub fn no_playlists_sidebar(self) -> String {
        self.tr("no-playlists-sidebar")
    }
    pub fn no_playlists_above(self) -> String {
        self.tr("no-playlists-above")
    }
    // Queue panel tabs + headers.
    pub fn queue_tab(self) -> String {
        self.tr("queue-tab")
    }
    pub fn now_playing(self) -> String {
        self.tr("now-playing")
    }
    pub fn mini_player(self) -> String {
        self.tr("mini-player")
    }
    pub fn mini_open(self) -> String {
        self.tr("mini-open")
    }
    pub fn mini_close(self) -> String {
        self.tr("mini-close")
    }
    pub fn np_song(self) -> String {
        self.tr("np-song")
    }
    pub fn np_video(self) -> String {
        self.tr("np-video")
    }
    pub fn video_fullscreen(self) -> String {
        self.tr("video-fullscreen")
    }
    pub fn video_exit_fullscreen(self) -> String {
        self.tr("video-exit-fullscreen")
    }
    pub fn video_pip(self) -> String {
        self.tr("video-pip")
    }
    pub fn video_pip_back(self) -> String {
        self.tr("video-pip-back")
    }
    pub fn video_pip_title(self) -> String {
        self.tr("video-pip-title")
    }
    pub fn video_in_pip(self) -> String {
        self.tr("video-in-pip")
    }
    pub fn video_play_here(self) -> String {
        self.tr("video-play-here")
    }
    pub fn video_quality(self) -> String {
        self.tr("video-quality")
    }
    pub fn nothing_queued(self) -> String {
        self.tr("nothing-queued")
    }
    pub fn up_next(self) -> String {
        self.tr("up-next")
    }
    pub fn autoplay(self) -> String {
        self.tr("autoplay")
    }
    pub fn clear_queue(self, n: usize) -> String {
        self.tr_args("clear-queue", &[("n", &n.to_string())])
    }
    pub fn save_queue(self) -> String {
        self.tr("save-queue")
    }
    pub fn save_queue_songs(self, n: usize) -> String {
        self.tr_args("save-queue-songs", &[("n", &n.to_string())])
    }
    pub fn save_queue_cta(self) -> String {
        self.tr("save-queue-cta")
    }
    pub fn save_queue_empty(self) -> String {
        self.tr("save-queue-empty")
    }
    pub fn save_queue_include_autoplay(self) -> String {
        self.tr("save-queue-include-autoplay")
    }
    pub fn save_queue_is_playlist(self) -> String {
        self.tr("save-queue-is-playlist")
    }
    pub fn nothing_playing(self) -> String {
        self.tr("nothing-playing")
    }
    // Home shelves.
    pub fn quick_picks(self) -> String {
        self.tr("quick-picks")
    }
    pub fn play_all(self) -> String {
        self.tr("play-all")
    }
    pub fn from_library(self) -> String {
        self.tr("from-library")
    }
    pub fn recommended_albums(self) -> String {
        self.tr("recommended-albums")
    }
    pub fn more_from(self, artist: &str) -> String {
        self.tr_args("more-from", &[("artist", artist)])
    }
    pub fn jump_back_in(self) -> String {
        self.tr("jump-back-in")
    }
    pub fn home_empty_hint(self) -> String {
        self.tr("home-empty-hint")
    }
    pub fn home_empty_hint2(self) -> String {
        self.tr("home-empty-hint2")
    }
    pub fn made_for_you(self) -> String {
        self.tr("made-for-you")
    }
    pub fn discovery_link(self) -> String {
        self.tr("discovery-link")
    }
    pub fn weekly_mix(self) -> String {
        self.tr("weekly-mix")
    }
    pub fn forgotten(self) -> String {
        self.tr("forgotten")
    }
    pub fn track_count(self, n: usize) -> String {
        self.tr_args("track-count", &[("n", &n.to_string())])
    }
    pub fn playlist_sub(self, n: usize) -> String {
        self.tr_args("playlist-sub", &[("n", &n.to_string())])
    }
    // Search page.
    pub fn search_hint_empty(self) -> String {
        self.tr("search-hint-empty")
    }
    pub fn search_hint_short(self) -> String {
        self.tr("search-hint-short")
    }
    pub fn no_results(self) -> String {
        self.tr("no-results")
    }
    pub fn suggest_hint(self) -> String {
        self.tr("suggest-hint")
    }
    pub fn link_hint(self) -> String {
        self.tr("link-hint")
    }
    pub fn link_hint_open(self) -> String {
        self.tr("link-hint-open")
    }
    pub fn song_count(self, n: usize) -> String {
        self.tr_args("link-songs", &[("n", &n.to_string())])
    }
    pub fn playlist_sub_detail(self, detail: &str) -> String {
        self.tr_args("playlist-sub-detail", &[("detail", detail)])
    }
    pub fn artist_search_hint(self) -> String {
        self.tr("artist-search-hint")
    }
    pub fn link_not_found(self) -> String {
        self.tr("link-not-found")
    }
    pub fn searching_for(self, q: &str) -> String {
        self.tr_args("searching-for", &[("q", q)])
    }
    pub fn type_to_search(self) -> String {
        self.tr("type-to-search")
    }
    pub fn top_result(self) -> String {
        self.tr("top-result")
    }
    pub fn artist_label(self) -> String {
        self.tr("artist-label")
    }
    pub fn album_label(self) -> String {
        self.tr("album-label")
    }
    pub fn playlist_label(self) -> String {
        self.tr("playlist-label")
    }
    /// Playlist header meta: song count and total length.
    pub fn playlist_meta(self, n: usize, time: &str) -> String {
        self.tr_args("playlist-meta", &[("n", &n.to_string()), ("time", time)])
    }
    /// Playlist header info tooltip: songs YouTube Music counts but
    /// cannot play (private or removed videos).
    pub fn playlist_unavailable(self, n: usize) -> String {
        if n == 1 {
            self.tr("playlist-unavailable-one")
        } else {
            self.tr_args("playlist-unavailable-other", &[("n", &n.to_string())])
        }
    }
    /// Song vs video kind tag for rows (same separator as Playing status).
    pub fn track_kind(self, is_video: bool) -> String {
        if is_video {
            self.tr("track-video")
        } else {
            self.tr("track-song")
        }
    }
    pub fn filter_all(self) -> String {
        self.tr("filter-all")
    }
    pub fn filter_songs(self) -> String {
        self.tr("filter-songs")
    }
    pub fn filter_albums(self) -> String {
        self.tr("filter-albums")
    }
    pub fn filter_artists(self) -> String {
        self.tr("filter-artists")
    }
    pub fn filter_playlists(self) -> String {
        self.tr("filter-playlists")
    }
    pub fn filter_videos(self) -> String {
        self.tr("filter-videos")
    }
    pub fn filter_community_playlists(self) -> String {
        self.tr("filter-community-playlists")
    }
    pub fn filter_featured_playlists(self) -> String {
        self.tr("filter-featured-playlists")
    }
    pub fn no_songs_for(self, q: &str) -> String {
        self.tr_args("no-songs-for", &[("q", q)])
    }
    pub fn no_albums_for(self, q: &str) -> String {
        self.tr_args("no-albums-for", &[("q", q)])
    }
    pub fn no_artists_for(self, q: &str) -> String {
        self.tr_args("no-artists-for", &[("q", q)])
    }
    pub fn no_playlists_for(self, q: &str) -> String {
        self.tr_args("no-playlists-for", &[("q", q)])
    }
    pub fn album_sub_year(self, artist: &str, year: u16) -> String {
        self.tr_args(
            "album-sub-year",
            &[("artist", artist), ("year", &year.to_string())],
        )
    }
    pub fn album_sub(self, artist: &str) -> String {
        self.tr_args("album-sub", &[("artist", artist)])
    }
    /// "Playlist · author · detail"; with no author (Home cards, whose
    /// subtitle already reads "Playlist · Made for you · 100 songs"),
    /// the detail alone, never an empty " · · " gap.
    pub fn playlist_sub_full(self, author: &str, detail: &str) -> String {
        if author.trim().is_empty() && !detail.trim().is_empty() {
            return detail.trim().to_string();
        }
        self.tr_args(
            "playlist-sub-full",
            &[("author", author), ("detail", detail)],
        )
    }
    // Detail pages (artist / album / playlist / lyrics / radio).
    pub fn popular(self) -> String {
        self.tr("popular")
    }
    pub fn albums_section(self) -> String {
        self.tr("albums-section")
    }
    pub fn loading_album_songs(self) -> String {
        self.tr("loading-album-songs")
    }
    pub fn loading_playlist(self, label: &str) -> String {
        self.tr_args("loading-playlist", &[("label", label)])
    }
    /// Artist shelf "More" pill (opens the full list).
    pub fn shelf_more(self) -> String {
        self.tr("shelf-more")
    }
    pub fn show_all(self) -> String {
        self.tr("show-all")
    }
    pub fn show_more_older(self, n: usize) -> String {
        self.tr_args("show-more-older", &[("n", &n.to_string())])
    }
    pub fn play_label(self) -> String {
        self.tr("play-label")
    }
    pub fn shuffle_label(self) -> String {
        self.tr("shuffle-label")
    }
    pub fn playing_from(self) -> String {
        self.tr("playing-from")
    }
    pub fn mix_of(self, title: &str, artist: &str) -> String {
        self.tr_args("mix-of", &[("title", title), ("artist", artist)])
    }
    pub fn radio_of(self, title: &str, artist: &str) -> String {
        self.tr_args("radio-of", &[("title", title), ("artist", artist)])
    }
    pub fn artist_songs_albums(self, songs: usize, albums: usize, total: &str) -> String {
        self.tr_args(
            "artist-songs-albums",
            &[
                ("songs", &songs.to_string()),
                ("albums", &albums.to_string()),
                ("total", total),
            ],
        )
    }
    pub fn playlist_not_found(self, id: &str) -> String {
        self.tr_args("playlist-not-found", &[("id", id)])
    }
    pub fn playlist_not_found_plain(self) -> String {
        self.tr("playlist-not-found-plain")
    }
    pub fn lyrics_for(self, title: &str) -> String {
        self.tr_args("lyrics-for", &[("title", title)])
    }
    pub fn instrumental(self) -> String {
        self.tr("instrumental")
    }
    pub fn no_lyrics(self) -> String {
        self.tr("no-lyrics")
    }
    pub fn loading_lyrics(self, provider: &str) -> String {
        self.tr_args("loading-lyrics", &[("provider", provider)])
    }
    pub fn fetching_lyrics(self, provider: &str) -> String {
        self.tr_args("fetching-lyrics", &[("provider", provider)])
    }
    pub fn no_track_selected(self) -> String {
        self.tr("no-track-selected")
    }
    // Context menu rows.
    pub fn play_now(self) -> String {
        self.tr("play-now")
    }
    pub fn play_next(self) -> String {
        self.tr("play-next")
    }
    pub fn add_to_queue(self) -> String {
        self.tr("add-to-queue")
    }
    pub fn start_mix(self) -> String {
        self.tr("start-mix")
    }
    pub fn subscribe(self) -> String {
        self.tr("subscribe")
    }
    pub fn subscribed(self) -> String {
        self.tr("subscribed")
    }
    pub fn fail_subscribe(self, name: &str) -> String {
        self.tr_args("fail-subscribe", &[("name", name)])
    }
    pub fn fail_unsubscribe(self, name: &str) -> String {
        self.tr_args("fail-unsubscribe", &[("name", name)])
    }
    pub fn fail_remove_search_history(self, query: &str) -> String {
        self.tr_args("fail-remove-search-history", &[("query", query)])
    }
    pub fn fail_hide_artist(self, name: &str) -> String {
        self.tr_args("fail-hide-artist", &[("name", name)])
    }
    pub fn fail_unhide_artist(self, name: &str) -> String {
        self.tr_args("fail-unhide-artist", &[("name", name)])
    }
    pub fn copy_link(self) -> String {
        self.tr("copy-link")
    }
    pub fn link_copied(self) -> String {
        self.tr("link-copied")
    }
    pub fn lyrics_menu(self) -> String {
        self.tr("lyrics-menu")
    }
    pub fn add_to_favorites(self) -> String {
        self.tr("add-to-favorites")
    }
    pub fn remove_from_favorites(self) -> String {
        self.tr("remove-from-favorites")
    }
    pub fn dont_recommend(self) -> String {
        self.tr("dont-recommend")
    }
    pub fn recommend_again(self) -> String {
        self.tr("recommend-again")
    }
    pub fn go_to_album(self) -> String {
        self.tr("go-to-album")
    }
    pub fn go_to_artist(self) -> String {
        self.tr("go-to-artist")
    }
    pub fn remove_from_queue(self) -> String {
        self.tr("remove-from-queue")
    }
    pub fn shuffle_play(self) -> String {
        self.tr("shuffle-play")
    }
    pub fn delete_playlist(self) -> String {
        self.tr("delete-playlist")
    }
    pub fn rename_playlist(self) -> String {
        self.tr("rename-playlist")
    }
    pub fn rename_playlist_title(self) -> String {
        self.tr("rename-playlist-title")
    }
    pub fn rename_playlist_save(self) -> String {
        self.tr("rename-playlist-save")
    }
    pub fn rename_playlist_cancel(self) -> String {
        self.tr("rename-playlist-cancel")
    }
    pub fn rename_playlist_placeholder(self) -> String {
        self.tr("rename-playlist-placeholder")
    }
    /// Every row label the context menus can show (song, playlist,
    /// album, artist): the menus share one width wide enough for the
    /// longest of them in this language (`widgets::menu_width`). New
    /// menu rows add their label here.
    pub fn context_menu_labels(self) -> Vec<String> {
        vec![
            self.play_now(),
            self.play_next(),
            self.add_to_queue(),
            self.start_mix(),
            self.lyrics_menu(),
            self.add_to_favorites(),
            self.remove_from_favorites(),
            self.dont_recommend(),
            self.recommend_again(),
            self.go_to_album(),
            self.go_to_artist(),
            self.song_info(),
            self.copy_link(),
            self.remove_from_queue(),
            self.move_to_autoplay(),
            self.add_to_playlist(),
            self.play_label(),
            self.shuffle_play(),
            self.export_playlist_csv(),
            self.upload_playlist(),
            self.stop_playlist_sync(),
            self.rename_playlist(),
            self.delete_playlist(),
            self.album_info(),
            self.artist_info(),
            self.download(),
            self.remove_download(),
        ]
    }
    pub fn add_to_playlist(self) -> String {
        self.tr("add-to-playlist")
    }
    // Add to playlist dialog.
    pub fn save_search(self) -> String {
        self.tr("save-search")
    }
    pub fn save_no_match(self, query: &str) -> String {
        self.tr_args("save-no-match", &[("query", query)])
    }
    pub fn no_playlists_menu(self) -> String {
        self.tr("no-playlists-menu")
    }
    // Confirm dialogs.
    pub fn signout_title(self) -> String {
        self.tr("signout-title")
    }
    pub fn signout_body(self) -> String {
        self.tr("signout-body")
    }
    pub fn sign_out(self) -> String {
        self.tr("sign-out")
    }
    pub fn stay_signed_in(self) -> String {
        self.tr("stay-signed-in")
    }
    pub fn delete_playlist_title(self) -> String {
        self.tr("delete-playlist-title")
    }
    pub fn delete_playlist_body(self, title: &str, n: usize) -> String {
        self.tr_args(
            "delete-playlist-body",
            &[("title", title), ("n", &n.to_string())],
        )
    }
    pub fn import_choice_title(self) -> String {
        self.tr("import-choice-title")
    }
    pub fn import_choice_body(self, favorites: usize, playlists: usize) -> String {
        self.tr_args(
            "import-choice-body",
            &[
                ("favorites", &favorites.to_string()),
                ("playlists", &playlists.to_string()),
            ],
        )
    }
    pub fn import_choice_keep(self) -> String {
        self.tr("import-choice-keep")
    }
    pub fn import_choice_keep_hint(self) -> String {
        self.tr("import-choice-keep-hint")
    }
    pub fn import_choice_fresh(self) -> String {
        self.tr("import-choice-fresh")
    }
    pub fn import_choice_fresh_hint(self) -> String {
        self.tr("import-choice-fresh-hint")
    }
    pub fn import_choice_cancel(self) -> String {
        self.tr("import-choice-cancel")
    }
    pub fn playlist_synced(self) -> String {
        self.tr("playlist-synced")
    }
    pub fn playlist_synced_offline(self) -> String {
        self.tr("playlist-synced-offline")
    }
    pub fn playlist_uploading(self) -> String {
        self.tr("playlist-uploading")
    }
    pub fn playlist_local(self) -> String {
        self.tr("playlist-local")
    }
    pub fn upload_playlist(self) -> String {
        self.tr("upload-playlist")
    }
    pub fn stop_playlist_sync(self) -> String {
        self.tr("stop-playlist-sync")
    }
    pub fn playlist_sync_stopped(self, title: &str) -> String {
        self.tr_args("playlist-sync-stopped", &[("title", title)])
    }
    pub fn upload_needs_signin(self) -> String {
        self.tr("upload-needs-signin")
    }
    pub fn uploading_playlist(self, title: &str) -> String {
        self.tr_args("uploading-playlist", &[("title", title)])
    }
    pub fn keep_playlist(self) -> String {
        self.tr("keep-playlist")
    }
    // Settings sections.
    pub fn playback_section(self) -> String {
        self.tr("playback-section")
    }
    pub fn volume_muted(self, pct: f32) -> String {
        self.tr_args("volume-muted", &[("pct", &format!("{pct:.0}"))])
    }
    pub fn volume(self, pct: f32) -> String {
        self.tr_args("volume", &[("pct", &format!("{pct:.0}"))])
    }
    pub fn lyrics_section(self) -> String {
        self.tr("lyrics-section")
    }
    pub fn lyrics_back_to_autoscroll(self) -> String {
        self.tr("lyrics-back-to-autoscroll")
    }
    pub fn lyrics_romaji(self) -> String {
        self.tr("lyrics-romaji")
    }
    pub fn lyrics_romaji_tooltip(self) -> String {
        self.tr("lyrics-romaji-tooltip")
    }
    pub fn lyrics_romaji_hint(self) -> String {
        self.tr("lyrics-romaji-hint")
    }
    pub fn lyrics_romaji_preparing(self) -> String {
        self.tr("lyrics-romaji-preparing")
    }
    pub fn lyrics_romaji_failed(self) -> String {
        self.tr("lyrics-romaji-failed")
    }
    pub fn np_tab_up_next(self) -> String {
        self.tr("up-next")
    }
    pub fn lyrics_translate(self) -> String {
        self.tr("lyrics-translate")
    }
    pub fn lyrics_translate_default(self) -> String {
        self.tr("lyrics-translate-default")
    }
    pub fn lyrics_translate_app_language(self, lang: &str) -> String {
        self.tr_args("lyrics-translate-app-language", &[("lang", lang)])
    }
    pub fn lyrics_translate_default_pick(self, lang: &str) -> String {
        self.tr_args("lyrics-translate-default-pick", &[("lang", lang)])
    }
    pub fn lyrics_translate_offline(self) -> String {
        self.tr("lyrics-translate-offline")
    }
    pub fn lyrics_translate_refused(self) -> String {
        self.tr("lyrics-translate-refused")
    }
    pub fn lyrics_translate_unreadable(self) -> String {
        self.tr("lyrics-translate-unreadable")
    }
    pub fn np_translate(self) -> String {
        self.tr("np-translate")
    }
    pub fn np_translate_language(self) -> String {
        self.tr("np-translate-language")
    }
    pub fn np_tab_lyrics(self) -> String {
        self.tr("lyrics-menu")
    }
    pub fn np_tab_comments(self) -> String {
        self.tr("np-tab-comments")
    }
    pub fn np_tab_related(self) -> String {
        self.tr("np-tab-related")
    }
    pub fn np_lyrics_provider(self) -> String {
        self.tr("np-lyrics-provider")
    }
    pub fn np_romaji(self) -> String {
        self.tr("np-romaji")
    }
    pub fn np_lyrics_size(self) -> String {
        self.tr("np-lyrics-size")
    }
    pub fn np_karaoke(self) -> String {
        self.tr("np-karaoke")
    }
    pub fn np_karaoke_vocals(self) -> String {
        self.tr("np-karaoke-vocals")
    }
    pub fn np_karaoke_lead(self) -> String {
        self.tr("np-karaoke-lead")
    }
    pub fn np_karaoke_downloading(self, pct: u8) -> String {
        self.tr_args("np-karaoke-downloading", &[("pct", &pct.to_string())])
    }
    pub fn np_karaoke_preparing(self) -> String {
        self.tr("np-karaoke-preparing")
    }
    pub fn np_karaoke_failed(self) -> String {
        self.tr("np-karaoke-failed")
    }
    pub fn comments_loading(self) -> String {
        self.tr("comments-loading")
    }
    pub fn comments_none(self) -> String {
        self.tr("comments-none")
    }
    pub fn comments_error(self) -> String {
        self.tr("comments-error")
    }
    pub fn comments_more(self) -> String {
        self.tr("comments-more")
    }
    /// `n` is the server's count text ("10", "1.2K").
    pub fn comment_replies(self, n: &str) -> String {
        self.tr_args("comment-replies", &[("n", n)])
    }
    pub fn related_loading(self) -> String {
        self.tr("related-loading")
    }
    pub fn related_none(self) -> String {
        self.tr("related-none")
    }
    pub fn related_error(self) -> String {
        self.tr("related-error")
    }
    pub fn up_next_empty(self) -> String {
        self.tr("up-next-empty")
    }
    pub fn report_plays_label(self) -> String {
        self.tr("report-plays-label")
    }
    pub fn report_plays_hint(self) -> String {
        self.tr("report-plays-hint")
    }
    pub fn log_volume_label(self) -> String {
        self.tr("log-volume-label")
    }
    pub fn log_volume_hint(self) -> String {
        self.tr("log-volume-hint")
    }
    pub fn hide_explicit_label(self) -> String {
        self.tr("hide-explicit-label")
    }
    pub fn hide_explicit_hint(self) -> String {
        self.tr("hide-explicit-hint")
    }
    pub fn discord_presence_label(self) -> String {
        self.tr("discord-presence-label")
    }
    pub fn discord_presence_hint(self) -> String {
        self.tr("discord-presence-hint")
    }
    pub fn appearance_section(self) -> String {
        self.tr("appearance-section")
    }
    pub fn display_font(self) -> String {
        self.tr("display-font")
    }
    pub fn stale_font_note(self) -> String {
        self.tr("stale-font-note")
    }
    pub fn relaunch_to_apply(self) -> String {
        self.tr("relaunch-to-apply")
    }
    pub fn theme_label(self) -> String {
        self.tr("theme-label")
    }
    pub fn theme_system(self) -> String {
        self.tr("theme-system")
    }
    pub fn window_backdrop(self) -> String {
        self.tr("window-backdrop")
    }
    pub fn window_backdrop_off(self) -> String {
        self.tr("window-backdrop-off")
    }
    pub fn window_backdrop_unsupported(self) -> String {
        self.tr("window-backdrop-unsupported")
    }
    /// A backdrop pick as Settings names it: Microsoft's product names
    /// stay untranslated, only `Off` is.
    pub fn window_backdrop_pick(self, pick: yutu_core::backdrop::WindowBackdrop) -> String {
        pick.name()
            .map_or_else(|| self.window_backdrop_off(), str::to_string)
    }
    pub fn theme_light_pick(self) -> String {
        self.tr("theme-light-pick")
    }
    pub fn theme_dark_pick(self) -> String {
        self.tr("theme-dark-pick")
    }
    pub fn theme_import(self) -> String {
        self.tr("theme-import")
    }
    pub fn theme_open_folder(self) -> String {
        self.tr("theme-open-folder")
    }
    pub fn theme_reload(self) -> String {
        self.tr("theme-reload")
    }
    pub fn theme_hint(self) -> String {
        self.tr("theme-hint")
    }
    pub fn theme_failures(self) -> String {
        self.tr("theme-failures")
    }
    pub fn theme_folder_failed(self) -> String {
        self.tr("theme-folder-failed")
    }
    pub fn accent_from_art(self) -> String {
        self.tr("accent-from-art")
    }
    pub fn skin_resize_hint(self) -> String {
        self.tr("skin-resize-hint")
    }
    pub fn skin_unreadable(self) -> String {
        self.tr("skin-unreadable")
    }
    pub fn theme_font_restart(self) -> String {
        self.tr("theme-font-restart")
    }
    pub fn theme_warnings(self) -> String {
        self.tr("theme-warnings")
    }
    pub fn theme_import_failed(self, reason: &str) -> String {
        self.tr_args("theme-import-failed", &[("reason", reason)])
    }
    pub fn interface_scale(self, pct: f32) -> String {
        self.tr_args("interface-scale", &[("pct", &format!("{pct:.0}"))])
    }
    pub fn scale_hint(self) -> String {
        self.tr("scale-hint")
    }
    pub fn animations_section(self) -> String {
        self.tr("animations-section")
    }
    pub fn enable_animations(self) -> String {
        self.tr("enable-animations")
    }
    pub fn animation_duration(self, ms: u64) -> String {
        self.tr_args("animation-duration", &[("ms", &ms.to_string())])
    }
    pub fn connections_section(self) -> String {
        self.tr("connections-section")
    }
    pub fn enable_scrobbling(self) -> String {
        self.tr("enable-scrobbling")
    }
    pub fn scrobble_lb_placeholder(self) -> String {
        self.tr("scrobble-lb-placeholder")
    }
    pub fn done_button(self) -> String {
        self.tr("done-button")
    }
    pub fn cookie_section_title(self) -> String {
        self.tr("cookie-section-title")
    }
    pub fn signed_in_cookies(self) -> String {
        self.tr("signed-in-cookies")
    }
    pub fn sign_in_google(self) -> String {
        self.tr("sign-in-google")
    }
    pub fn sign_in_explainer(self) -> String {
        self.tr("sign-in-explainer")
    }
    pub fn sign_in_unavailable(self) -> String {
        self.tr("sign-in-unavailable")
    }
    pub fn sign_in_window_title(self) -> String {
        self.tr("sign-in-window-title")
    }
    pub fn sign_in_waiting(self) -> String {
        self.tr("sign-in-waiting")
    }
    pub fn session_revoked(self) -> String {
        self.tr("session-revoked")
    }
    pub fn sync_section_title(self) -> String {
        self.tr("sync-section-title")
    }
    pub fn sync_now(self) -> String {
        self.tr("sync-now")
    }
    pub fn auto_sync_label(self) -> String {
        self.tr("auto-sync-label")
    }
    pub fn last_sync(self, ago: &str) -> String {
        self.tr_args("last-sync", &[("ago", ago)])
    }
    pub fn error_section_title(self) -> String {
        self.tr("error-section-title")
    }
    pub fn no_errors(self) -> String {
        self.tr("no-errors")
    }
    pub fn cache_section_title(self) -> String {
        self.tr("cache-section-title")
    }
    pub fn shortcuts_section(self) -> String {
        self.tr("shortcuts-section")
    }
    pub fn shortcuts_help(self) -> String {
        self.tr("shortcuts-help")
    }
    pub fn shortcut_press(self) -> String {
        self.tr("shortcut-press")
    }
    pub fn shortcut_not_set(self) -> String {
        self.tr("shortcut-not-set")
    }
    pub fn shortcut_reset_all(self) -> String {
        self.tr("shortcut-reset-all")
    }
    /// A shortcut action's label (`shortcut-<word>`, see `keybinds.rs`).
    pub fn shortcut_action(self, word: &str) -> String {
        self.tr(&format!("shortcut-{word}"))
    }
    /// The label of the shortcuts that jump to a share of the song.
    pub fn shortcut_seek_percent(self, percent: u8) -> String {
        self.tr_args("shortcut-seek-percent", &[("pct", &percent.to_string())])
    }
    pub fn about_section(self) -> String {
        self.tr("about-section")
    }
    pub fn about_version(self) -> String {
        self.tr_args("about-version", &[("version", crate::APP_VERSION)])
    }
    pub fn about_license(self) -> String {
        self.tr("about-license")
    }
    pub fn about_source(self) -> String {
        self.tr("about-source")
    }
    pub fn about_notices(self) -> String {
        self.tr("about-notices")
    }
    pub fn about_backend(self) -> String {
        self.tr("about-backend")
    }
    pub fn check_for_updates(self) -> String {
        self.tr("check-for-updates")
    }
    pub fn checking_for_updates(self) -> String {
        self.tr("checking-for-updates")
    }
    pub fn update_available(self, tag: &str) -> String {
        self.tr_args("update-available", &[("tag", tag)])
    }
    pub fn update_title(self) -> String {
        self.tr("update-title")
    }
    pub fn update_and_restart(self) -> String {
        self.tr("update-and-restart")
    }
    pub fn omit_version(self) -> String {
        self.tr("omit-version")
    }
    pub fn update_later(self) -> String {
        self.tr("update-later")
    }
    pub fn update_progress(self, pct: u64) -> String {
        self.tr_args("update-progress", &[("pct", &pct.to_string())])
    }
    pub fn update_progress_unknown(self) -> String {
        self.tr("update-progress-unknown")
    }
    pub fn update_installing(self) -> String {
        self.tr("update-installing")
    }
    pub fn update_no_build(self) -> String {
        self.tr("update-no-build")
    }
    pub fn up_to_date(self, version: &str) -> String {
        self.tr_args("up-to-date", &[("version", version)])
    }
    pub fn needs_update_check(self) -> String {
        self.tr("needs-update-check")
    }
    pub fn eq_preamp(self, db: f32) -> String {
        self.tr_args("eq-preamp", &[("db", &format!("{db:+.1}"))])
    }
    pub fn enable_custom_eq(self) -> String {
        self.tr("enable-custom-eq")
    }
    pub fn eq_needs_mpv(self) -> String {
        self.tr("eq-needs-mpv")
    }
    pub fn eq_no_device(self) -> String {
        self.tr("eq-no-device")
    }
    /// Repeat mode tag for the desktop status line.
    pub fn repeat_mode(self, mode: yutu_player::RepeatMode) -> String {
        use yutu_player::RepeatMode as R;
        match mode {
            R::Off => self.tr("repeat-off"),
            R::All => self.tr("repeat-all"),
            R::One => self.tr("repeat-one"),
        }
    }
    // Discovery page.
    pub fn discovery_hint_play(self) -> String {
        self.tr("discovery-hint-play")
    }
    pub fn discovery_hint_like(self) -> String {
        self.tr("discovery-hint-like")
    }
    pub fn needs_innertube_sync(self) -> String {
        self.tr("needs-innertube-sync")
    }
    pub fn needs_innertube_import(self) -> String {
        self.tr("needs-innertube-import")
    }
    pub fn needs_innertube_search_offline(self) -> String {
        self.tr("needs-innertube-search-offline")
    }
    pub fn needs_innertube_playlists(self) -> String {
        self.tr("needs-innertube-playlists")
    }
    pub fn needs_innertube_radio(self) -> String {
        self.tr("needs-innertube-radio")
    }
    pub fn searching_short(self) -> String {
        self.tr("searching-short")
    }
    pub fn section_empty(self) -> String {
        self.tr("section-empty")
    }
    pub fn album_song_meta(self, artist: &str, n: usize, time: &str) -> String {
        self.tr_args(
            "album-song-meta",
            &[("artist", artist), ("n", &n.to_string()), ("time", time)],
        )
    }
    pub fn album_song_meta_year(self, artist: &str, year: &str, n: usize, time: &str) -> String {
        self.tr_args(
            "album-song-meta-year",
            &[
                ("artist", artist),
                ("year", year),
                ("n", &n.to_string()),
                ("time", time),
            ],
        )
    }
    pub fn importing_title(self) -> String {
        self.tr("importing-title")
    }
    pub fn import_progress_songs(self, shown: usize, expected: usize) -> String {
        self.tr_args(
            "import-progress-songs",
            &[
                ("shown", &shown.to_string()),
                ("expected", &expected.to_string()),
            ],
        )
    }
    pub fn import_progress_songs_simple(self, shown: usize) -> String {
        self.tr_args(
            "import-progress-songs-simple",
            &[("shown", &shown.to_string())],
        )
    }
    pub fn import_progress_detail(
        self,
        songs: &str,
        liked: usize,
        done: usize,
        total: usize,
    ) -> String {
        self.tr_args(
            "import-progress-detail",
            &[
                ("songs", songs),
                ("liked", &liked.to_string()),
                ("done", &done.to_string()),
                ("total", &total.to_string()),
            ],
        )
    }
    pub fn import_progress_reading(self, shown: usize, liked: usize) -> String {
        self.tr_args(
            "import-progress-reading",
            &[("shown", &shown.to_string()), ("liked", &liked.to_string())],
        )
    }
    pub fn cache_census(
        self,
        art: usize,
        catalog: usize,
        lyrics: usize,
        urls: usize,
        history: usize,
        searches: usize,
    ) -> String {
        self.tr_args(
            "cache-census",
            &[
                ("art", &art.to_string()),
                ("catalog", &catalog.to_string()),
                ("lyrics", &lyrics.to_string()),
                ("urls", &urls.to_string()),
                ("history", &history.to_string()),
                ("searches", &searches.to_string()),
            ],
        )
    }
    /// Hero start-mix pill.
    pub fn mix_pill_label(self) -> String {
        self.tr("mix-pill-label")
    }
    // Queue action labels (doubled as status heads).
    pub fn search_results_label(self) -> String {
        self.tr("search-results-label")
    }
    pub fn artist_queue_label(self, name: &str) -> String {
        self.tr_args("artist-queue-label", &[("name", name)])
    }
    pub fn album_queue_label(self, title: &str) -> String {
        self.tr_args("album-queue-label", &[("title", title)])
    }
    pub fn playlist_queue_label(self, title: &str) -> String {
        self.tr_args("playlist-queue-label", &[("title", title)])
    }
    // Import heads per kind (the noun itself translates).
    #[cfg(feature = "innertube")]
    pub fn import_head(self, kind: crate::ImportKind) -> String {
        match kind {
            crate::ImportKind::Cookie => self.tr("import-head-cookie"),
            crate::ImportKind::SignIn => self.tr("import-head-signin"),
            crate::ImportKind::Library => self.tr("import-head-library"),
            crate::ImportKind::Sync => self.tr("import-head-sync"),
        }
    }
    #[cfg(feature = "innertube")]
    pub fn import_failed(self, kind: crate::ImportKind) -> String {
        match kind {
            crate::ImportKind::Cookie => self.tr("import-failed-cookie"),
            crate::ImportKind::SignIn => self.tr("import-failed-signin"),
            crate::ImportKind::Library => self.tr("import-failed-library"),
            crate::ImportKind::Sync => self.tr("import-failed-sync"),
        }
    }
    #[cfg(feature = "innertube")]
    pub fn import_done_line(self, kind: crate::ImportKind, n: usize, m: usize) -> String {
        let head = self.import_head(kind);
        self.tr_args(
            "import-done-line",
            &[
                ("head", &head),
                ("n", &n.to_string()),
                ("m", &m.to_string()),
            ],
        )
    }
    #[cfg(feature = "innertube")]
    pub fn import_fetching_line(
        self,
        kind: crate::ImportKind,
        n: usize,
        m: usize,
        total: usize,
    ) -> String {
        let head = self.import_head(kind);
        self.tr_args(
            "import-fetching-line",
            &[
                ("head", &head),
                ("n", &n.to_string()),
                ("m", &m.to_string()),
                ("total", &total.to_string()),
            ],
        )
    }
    #[cfg(feature = "innertube")]
    pub fn import_done_lists(
        self,
        kind: crate::ImportKind,
        songs: usize,
        liked: usize,
        total: usize,
    ) -> String {
        let head = self.import_head(kind);
        self.tr_args(
            "import-done-lists",
            &[
                ("head", &head),
                ("songs", &songs.to_string()),
                ("liked", &liked.to_string()),
                ("total", &total.to_string()),
            ],
        )
    }
    #[cfg(feature = "innertube")]
    pub fn import_done_lists_errors(
        self,
        kind: crate::ImportKind,
        songs: usize,
        liked: usize,
        done: usize,
        total: usize,
    ) -> String {
        let head = self.import_head(kind);
        self.tr_args(
            "import-done-lists-errors",
            &[
                ("head", &head),
                ("songs", &songs.to_string()),
                ("liked", &liked.to_string()),
                ("done", &done.to_string()),
                ("total", &total.to_string()),
            ],
        )
    }
    #[cfg(feature = "innertube")]
    pub fn playlist_fetch_progress(
        self,
        title: &str,
        n: usize,
        done: usize,
        total: usize,
    ) -> String {
        self.tr_args(
            "playlist-fetch-progress",
            &[
                ("title", title),
                ("n", &n.to_string()),
                ("done", &done.to_string()),
                ("total", &total.to_string()),
            ],
        )
    }
    // Playback + queue statuses.
    pub fn loading_track(self, title: &str, artist: &str) -> String {
        self.tr_args("loading-track", &[("title", title), ("artist", artist)])
    }
    pub fn stream_retrying(self, attempt: u8, max: u8) -> String {
        self.tr_args(
            "stream-retrying",
            &[("attempt", &attempt.to_string()), ("max", &max.to_string())],
        )
    }
    pub fn stream_skipped(self, title: &str, max: u8) -> String {
        self.tr_args(
            "stream-skipped",
            &[("title", title), ("max", &max.to_string())],
        )
    }
    pub fn playing_line(self, title: &str, artist: &str) -> String {
        self.tr_args("playing-line", &[("title", title), ("artist", artist)])
    }
    pub fn paused_line(self, title: &str, artist: &str) -> String {
        self.tr_args("paused-line", &[("title", title), ("artist", artist)])
    }
    pub fn stream_no_device(self) -> String {
        self.tr("stream-no-device")
    }
    pub fn stream_fetched_no_device(self, video_id: &str) -> String {
        self.tr_args("stream-fetched-no-device", &[("video_id", video_id)])
    }
    pub fn queued_tracks(self, label: &str, n: usize) -> String {
        self.tr_args("queued-tracks", &[("label", label), ("n", &n.to_string())])
    }
    pub fn nothing_to_queue(self, label: &str) -> String {
        self.tr_args("nothing-to-queue", &[("label", label)])
    }
    pub fn nothing_to_play_yet(self, label: &str) -> String {
        self.tr_args("nothing-to-play-yet", &[("label", label)])
    }
    pub fn nothing_to_play(self, label: &str) -> String {
        self.tr_args("nothing-to-play", &[("label", label)])
    }
    pub fn no_track_at(self, i: usize) -> String {
        self.tr_args("no-track-at", &[("i", &i.to_string())])
    }
    pub fn album_not_cached(self, album: &str) -> String {
        self.tr_args("album-not-cached", &[("album", album)])
    }
    pub fn album_gone(self) -> String {
        self.tr("album-gone")
    }
    pub fn result_gone(self) -> String {
        self.tr("result-gone")
    }
    pub fn no_audio_device(self) -> String {
        self.tr("no-audio-device")
    }
    pub fn paused_word(self) -> String {
        self.tr("paused-word")
    }
    pub fn resumed_word(self) -> String {
        self.tr("resumed-word")
    }
    pub fn stopped_word(self) -> String {
        self.tr("stopped-word")
    }
    pub fn desktop_paused(self) -> String {
        self.tr("desktop-paused")
    }
    pub fn desktop_resumed(self) -> String {
        self.tr("desktop-resumed")
    }
    pub fn desktop_stopped(self) -> String {
        self.tr("desktop-stopped")
    }
    pub fn desktop_repeat(self, mode: yutu_player::RepeatMode) -> String {
        self.tr_args("desktop-repeat", &[("mode", &format!("{mode:?}"))])
    }
    pub fn repeat_line(self, mode: yutu_player::RepeatMode) -> String {
        self.tr_args("repeat-line", &[("mode", &format!("{mode:?}"))])
    }
    // EQ statuses.
    pub fn eq_saved(self, name: &str) -> String {
        self.tr_args("eq-saved", &[("name", name)])
    }
    pub fn eq_preset_invalid(self, e: impl std::fmt::Display) -> String {
        self.tr_args("eq-preset-invalid", &[("e", &e.to_string())])
    }
    pub fn eq_preset_unknown(self, name: &str) -> String {
        self.tr_args("eq-preset-unknown", &[("name", name)])
    }
    pub fn eq_adjusting(self, name: &str) -> String {
        self.tr_args("eq-adjusting", &[("name", name)])
    }
    pub fn eq_no_device_name(self, name: &str) -> String {
        self.tr_args("eq-no-device-name", &[("name", name)])
    }
    pub fn eq_active(self, name: &str, backend: &str) -> String {
        self.tr_args("eq-active", &[("name", name), ("backend", backend)])
    }
    pub fn eq_failed(self, name: &str, e: &str) -> String {
        self.tr_args("eq-failed", &[("name", name), ("e", e)])
    }
    pub fn eq_off_no_device(self) -> String {
        self.tr("eq-off-no-device")
    }
    pub fn eq_off_skipped(self, backend: &str) -> String {
        self.tr_args("eq-off-skipped", &[("backend", backend)])
    }
    pub fn eq_off_failed(self, e: &str) -> String {
        self.tr_args("eq-off-failed", &[("e", e)])
    }
    pub fn volume_leveling(self) -> String {
        self.tr("volume-leveling")
    }
    pub fn volume_leveling_hint(self) -> String {
        self.tr("volume-leveling-hint")
    }
    pub fn karaoke_cpu(self) -> String {
        self.tr("karaoke-cpu")
    }
    pub fn karaoke_cpu_hint(self) -> String {
        self.tr("karaoke-cpu-hint")
    }
    pub fn karaoke_gpu_failed(self) -> String {
        self.tr("karaoke-gpu-failed")
    }
    pub fn leveling_on(self) -> String {
        self.tr("leveling-on")
    }
    pub fn leveling_off(self) -> String {
        self.tr("leveling-off")
    }
    pub fn leveling_saved(self) -> String {
        self.tr("leveling-saved")
    }
    pub fn leveling_failed(self, e: &str) -> String {
        self.tr_args("leveling-failed", &[("e", e)])
    }
    pub fn karaoke_saved(self) -> String {
        self.tr("karaoke-saved")
    }
    pub fn karaoke_unavailable(self) -> String {
        self.tr("karaoke-unavailable")
    }
    pub fn karaoke_failed(self, e: &str) -> String {
        self.tr_args("karaoke-failed", &[("e", e)])
    }
    // Likes, radio, playlists.
    pub fn removed_favorite(self, id: &str) -> String {
        self.tr_args("removed-favorite", &[("id", id)])
    }
    pub fn added_favorite(self, id: &str) -> String {
        self.tr_args("added-favorite", &[("id", id)])
    }
    pub fn added_favorite_fetching(self, id: &str) -> String {
        self.tr_args("added-favorite-fetching", &[("id", id)])
    }
    pub fn undislike_removed(self, id: &str) -> String {
        self.tr_args("undislike-removed", &[("id", id)])
    }
    pub fn disliked(self, id: &str) -> String {
        self.tr_args("disliked", &[("id", id)])
    }
    pub fn fetching_info(self, id: &str) -> String {
        self.tr_args("fetching-info", &[("id", id)])
    }
    pub fn lyrics_failed(self, e: &str) -> String {
        self.tr_args("lyrics-failed", &[("e", e)])
    }
    pub fn starting_mix(self, title: &str, artist: &str) -> String {
        self.tr_args("starting-mix", &[("title", title), ("artist", artist)])
    }
    pub fn mix_no_results(self, seed: &str) -> String {
        self.tr_args("mix-no-results", &[("seed", seed)])
    }
    pub fn playlist_nothing_playable(self, label: &str) -> String {
        self.tr_args("playlist-nothing-playable", &[("label", label)])
    }
    pub fn playlist_detail_error(self, label: &str, id: &str, e: &str) -> String {
        self.tr_args(
            "playlist-detail-error",
            &[("label", label), ("id", id), ("e", e)],
        )
    }
    pub fn playlist_name_empty(self) -> String {
        self.tr("playlist-name-empty")
    }
    pub fn playlist_created(self, title: &str, id: &str) -> String {
        self.tr_args("playlist-created", &[("title", title), ("id", id)])
    }
    pub fn already_in_favorites(self, title: &str) -> String {
        self.tr_args("already-in-favorites", &[("title", title)])
    }
    pub fn added_to_favorites(self, title: &str) -> String {
        self.tr_args("added-to-favorites", &[("title", title)])
    }
    pub fn playlist_readonly(self, id: &str) -> String {
        self.tr_args("playlist-readonly", &[("id", id)])
    }
    pub fn already_in_playlist(self, title: &str, list: &str) -> String {
        self.tr_args("already-in-playlist", &[("list", list), ("title", title)])
    }
    pub fn added_to_playlist(self, title: &str, list: &str) -> String {
        self.tr_args("added-to-playlist", &[("title", title), ("list", list)])
    }
    pub fn album_added_to_playlist(self, title: &str, list: &str, n: usize) -> String {
        self.tr_args(
            "album-added-to-playlist",
            &[("n", &n.to_string()), ("title", title), ("list", list)],
        )
    }
    pub fn track_not_in_favorites(self, id: &str) -> String {
        self.tr_args("track-not-in-favorites", &[("id", id)])
    }
    pub fn removed_track_favorites(self, id: &str) -> String {
        self.tr_args("removed-track-favorites", &[("id", id)])
    }
    pub fn removed_track_playlist(self, id: &str, title: &str) -> String {
        self.tr_args("removed-track-playlist", &[("id", id), ("title", title)])
    }
    pub fn favorites_locked(self) -> String {
        self.tr("favorites-locked")
    }
    pub fn playlist_locked(self, id: &str) -> String {
        self.tr_args("playlist-locked", &[("id", id)])
    }
    pub fn deleted_playlist(self, id: &str) -> String {
        self.tr_args("deleted-playlist", &[("id", id)])
    }
    pub fn renamed_playlist(self, title: &str) -> String {
        self.tr_args("renamed-playlist", &[("title", title)])
    }
    pub fn weekly_empty(self) -> String {
        self.tr("weekly-empty")
    }
    pub fn forgotten_empty(self) -> String {
        self.tr("forgotten-empty")
    }
    pub fn quick_empty(self) -> String {
        self.tr("quick-empty")
    }
    pub fn queue_next(self, title: &str, artist: &str) -> String {
        self.tr_args("queue-next", &[("title", title), ("artist", artist)])
    }
    pub fn queued_confirm(self, title: &str, artist: &str, press_play: bool) -> String {
        if press_play {
            self.tr_args(
                "queued-confirm-press",
                &[("title", title), ("artist", artist)],
            )
        } else {
            self.tr_args("queued-confirm", &[("title", title), ("artist", artist)])
        }
    }
    pub fn no_autoplay_at(self, i: usize) -> String {
        self.tr_args("no-autoplay-at", &[("i", &i.to_string())])
    }
    pub fn removed_from_queue(self, id: &str) -> String {
        self.tr_args("removed-from-queue", &[("id", id)])
    }
    pub fn not_in_queue(self, id: &str) -> String {
        self.tr_args("not-in-queue", &[("id", id)])
    }
    pub fn removed_from_autoplay(self, title: &str) -> String {
        self.tr_args("removed-from-autoplay", &[("title", title)])
    }
    pub fn move_to_autoplay(self) -> String {
        self.tr("move-to-autoplay")
    }
    pub fn moved_to_autoplay(self, title: &str) -> String {
        self.tr_args("moved-to-autoplay", &[("title", title)])
    }
    pub fn queue_reordered(self) -> String {
        self.tr("queue-reordered")
    }
    pub fn playlist_reordered(self) -> String {
        self.tr("playlist-reordered")
    }
    pub fn playlist_nothing_to_queue(self, title: &str) -> String {
        self.tr_args("playlist-nothing-to-queue", &[("title", title)])
    }
    pub fn playlist_queued(self, title: &str, n: usize) -> String {
        self.tr_args(
            "playlist-queued",
            &[("title", title), ("n", &n.to_string())],
        )
    }
    pub fn no_album_for(self, title: &str, artist: &str) -> String {
        self.tr_args("no-album-for", &[("title", title), ("artist", artist)])
    }
    pub fn relaunch_cancelled(self) -> String {
        self.tr("relaunch-cancelled")
    }
    pub fn cookie_session_lost(self) -> String {
        self.tr("cookie-session-lost")
    }
    pub fn importing_library(self) -> String {
        self.tr("importing-library")
    }
    pub fn importing_tracks(self) -> String {
        self.tr("importing-tracks")
    }
    pub fn cookie_cleared(self) -> String {
        self.tr("cookie-cleared")
    }
    pub fn created_on_youtube(self, title: &str, server_id: &str) -> String {
        self.tr_args(
            "created-on-youtube",
            &[("title", title), ("server_id", server_id)],
        )
    }
    pub fn created_synced(self, title: &str) -> String {
        self.tr_args("created-synced", &[("title", title)])
    }
    pub fn google_device_code(self) -> String {
        self.tr("google-device-code")
    }
    pub fn google_signin_first(self) -> String {
        self.tr("google-signin-first")
    }
    pub fn checking_approval(self) -> String {
        self.tr("checking-approval")
    }
    pub fn signed_in_importing(self) -> String {
        self.tr("signed-in-importing")
    }
    pub fn signed_out_token(self) -> String {
        self.tr("signed-out-token")
    }
    pub fn google_signin_needed(self) -> String {
        self.tr("google-signin-needed")
    }
    pub fn reading_library(self) -> String {
        self.tr("reading-library")
    }
    pub fn playlist_fetch_failed(self, title: &str, e: &str, done: usize, total: usize) -> String {
        self.tr_args(
            "playlist-fetch-failed",
            &[
                ("title", title),
                ("e", e),
                ("done", &done.to_string()),
                ("total", &total.to_string()),
            ],
        )
    }
    pub fn restored_songs(self, n: usize) -> String {
        self.tr_args("restored-songs", &[("n", &n.to_string())])
    }
    pub fn ready_status(self) -> String {
        self.tr("ready-status")
    }
    pub fn home_album_sub(self, artist: &str, n: usize) -> String {
        self.tr_args(
            "home-album-sub",
            &[("artist", artist), ("n", &n.to_string())],
        )
    }
    pub fn sync_needs_signin(self) -> String {
        self.tr("sync-needs-signin")
    }
    // `failure_status` human labels (never provider internals).
    pub fn fail_search(self) -> String {
        self.tr("fail-search")
    }
    pub fn fail_mix(self) -> String {
        self.tr("fail-mix")
    }
    pub fn fail_sync(self) -> String {
        self.tr("fail-sync")
    }
    pub fn fail_signout(self) -> String {
        self.tr("fail-signout")
    }
    pub fn fail_signin(self) -> String {
        self.tr("fail-signin")
    }
    /// `label` with a hint appended when `detail` is a cause users
    /// can act on: today YouTube's "unusual traffic" block (wait a few
    /// minutes). Other failures keep the bare label.
    pub fn with_failure_hint(self, label: String, detail: &str) -> String {
        #[cfg(feature = "innertube")]
        if yutu_core::ytm_token::is_rate_limited(detail) {
            return format!("{label} · {}", self.tr("fail-hint-rate-limited"));
        }
        let _ = detail;
        label
    }
    pub fn fail_check(self) -> String {
        self.tr("fail-check")
    }
    pub fn fail_update_check(self) -> String {
        self.tr("fail-update-check")
    }
    pub fn fail_update_download(self) -> String {
        self.tr("fail-update-download")
    }
    pub fn fail_update_install(self) -> String {
        self.tr("fail-update-install")
    }
    pub fn fail_update_restart(self) -> String {
        self.tr("fail-update-restart")
    }
    pub fn fail_artist_shelves(self) -> String {
        self.tr("fail-artist-shelves")
    }
    pub fn fail_live_top(self) -> String {
        self.tr("fail-live-top")
    }
    pub fn fail_live_album(self) -> String {
        self.tr("fail-live-album")
    }
    pub fn fail_live_playlist(self) -> String {
        self.tr("fail-live-playlist")
    }
    pub fn fail_artist_lookup(self) -> String {
        self.tr("fail-artist-lookup")
    }
    pub fn fail_album_lookup(self) -> String {
        self.tr("fail-album-lookup")
    }
    pub fn fail_scrobble_save(self) -> String {
        self.tr("fail-scrobble-save")
    }
    pub fn fail_scrobble_target(self, target: &str) -> String {
        self.tr_args("fail-scrobble-target", &[("target", target)])
    }
    pub fn scrobbled_to(self, target: &str) -> String {
        self.tr_args("scrobbled-to", &[("target", target)])
    }
    // Info dialogs and the lyrics credits footnote.
    pub fn song_info(self) -> String {
        self.tr("song-info")
    }
    pub fn album_info(self) -> String {
        self.tr("album-info")
    }
    pub fn artist_info(self) -> String {
        self.tr("artist-info")
    }
    pub fn info_credits(self) -> String {
        self.tr("info-credits")
    }
    pub fn info_loading(self) -> String {
        self.tr("info-loading")
    }
    pub fn info_no_credits(self) -> String {
        self.tr("info-no-credits")
    }
    pub fn info_no_details(self) -> String {
        self.tr("info-no-details")
    }
    pub fn info_failed(self) -> String {
        self.tr("info-failed")
    }
    pub fn info_album(self) -> String {
        self.tr("info-album")
    }
    pub fn info_artist(self) -> String {
        self.tr("info-artist")
    }
    pub fn info_length(self) -> String {
        self.tr("info-length")
    }
    pub fn info_plays(self) -> String {
        self.tr("info-plays")
    }
    pub fn info_audio(self) -> String {
        self.tr("info-audio")
    }
    pub fn info_type(self) -> String {
        self.tr("info-type")
    }
    pub fn info_type_song(self) -> String {
        self.tr("info-type-song")
    }
    pub fn info_type_video(self) -> String {
        self.tr("info-type-video")
    }
    pub fn info_explicit(self) -> String {
        self.tr("info-explicit")
    }
    pub fn info_release(self) -> String {
        self.tr("info-release")
    }
    pub fn info_tracks(self) -> String {
        self.tr("info-tracks")
    }
    pub fn info_audience(self) -> String {
        self.tr("info-audience")
    }
    pub fn info_views(self) -> String {
        self.tr("info-views")
    }
    pub fn info_subscribers(self) -> String {
        self.tr("info-subscribers")
    }
    pub fn info_about(self) -> String {
        self.tr("info-about")
    }
    // Cast picker and session.
    pub fn recognize_song(self) -> String {
        self.tr("recognize-song")
    }
    pub fn recognize_this_computer(self) -> String {
        self.tr("recognize-this-computer")
    }
    pub fn recognize_microphone(self) -> String {
        self.tr("recognize-microphone")
    }
    /// What the dialog asks for, per source.
    pub fn recognize_hint(self, mic: bool) -> String {
        self.tr(if mic {
            "recognize-hint-mic"
        } else {
            "recognize-hint-system"
        })
    }
    pub fn recognize_listen(self) -> String {
        self.tr("recognize-listen")
    }
    pub fn recognize_listen_again(self) -> String {
        self.tr("recognize-listen-again")
    }
    pub fn recognize_listening(self) -> String {
        self.tr("recognize-listening")
    }
    pub fn recognize_paused_note(self) -> String {
        self.tr("recognize-paused-note")
    }
    pub fn recognize_stop(self) -> String {
        self.tr("recognize-stop")
    }
    pub fn recognize_no_match(self) -> String {
        self.tr("recognize-no-match")
    }
    pub fn recognize_no_match_hint(self) -> String {
        self.tr("recognize-no-match-hint")
    }
    pub fn recognize_unsupported_system(self) -> String {
        self.tr("recognize-unsupported-system")
    }
    pub fn recognize_unsupported_mic(self) -> String {
        self.tr("recognize-unsupported-mic")
    }
    pub fn recognize_no_device(self) -> String {
        self.tr("recognize-no-device")
    }
    pub fn recognize_nothing_playing(self) -> String {
        self.tr("recognize-nothing-playing")
    }
    pub fn recognize_nothing_heard(self) -> String {
        self.tr("recognize-nothing-heard")
    }
    pub fn recognize_offline(self) -> String {
        self.tr("recognize-offline")
    }
    pub fn recognize_rate_limited(self, secs: u64) -> String {
        self.tr_args("recognize-rate-limited", &[("secs", &secs.to_string())])
    }
    pub fn recognize_recorder_failed(self) -> String {
        self.tr("recognize-recorder-failed")
    }
    pub fn recognize_privacy(self) -> String {
        self.tr("recognize-privacy")
    }
    pub fn cast_to_device(self) -> String {
        self.tr("cast-to-device")
    }
    pub fn cast_experimental(self) -> String {
        self.tr("cast-experimental")
    }
    pub fn cast_this_computer(self) -> String {
        self.tr("cast-this-computer")
    }
    pub fn cast_hint(self) -> String {
        self.tr("cast-hint")
    }
    pub fn cast_searching(self) -> String {
        self.tr("cast-searching")
    }
    pub fn cast_none_found(self) -> String {
        self.tr("cast-none-found")
    }
    pub fn cast_search_again(self) -> String {
        self.tr("cast-search-again")
    }
    pub fn cast_connecting(self) -> String {
        self.tr("cast-connecting")
    }
    pub fn cast_playing_on(self, name: &str) -> String {
        self.tr_args("cast-playing-on", &[("name", name)])
    }
    pub fn cast_eq_note(self) -> String {
        self.tr("cast-eq-note")
    }
    pub fn cast_connect_failed(self, name: &str) -> String {
        self.tr_args("cast-connect-failed", &[("name", name)])
    }
    pub fn cast_lost(self, name: &str) -> String {
        self.tr_args("cast-lost", &[("name", name)])
    }
    pub fn cast_play_failed(self, name: &str) -> String {
        self.tr_args("cast-play-failed", &[("name", name)])
    }
    pub fn fail_playback(self, title: &str) -> String {
        self.tr_args("fail-playback", &[("title", title)])
    }
    pub fn fail_playback_tail(self, title: &str) -> String {
        self.tr_args("fail-playback-tail", &[("title", title)])
    }
    /// Server like/dislike push that failed locally-kept (verb is the
    /// pending-op name: like, unlike, don't-recommend, clear-dislike).
    pub fn fail_youtube_op(self, verb: &str, track_id: &str) -> String {
        let what = match verb {
            "like" => self.tr("verb-like"),
            "unlike" => self.tr("verb-unlike"),
            "don't-recommend" => self.tr("verb-dont-recommend"),
            "clear-dislike" => self.tr("verb-clear-dislike"),
            _ => verb.to_string(),
        };
        self.tr_args("fail-youtube-op", &[("what", &what), ("track", track_id)])
    }
    pub fn fail_created_local(self, title: &str) -> String {
        self.tr_args("fail-created-local", &[("title", title)])
    }
    /// Sync-op detail stays technical; only the kept-locally note translates.
    pub fn fail_kept_locally(self, detail: &str) -> String {
        self.tr_args("fail-kept-locally", &[("detail", detail)])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "innertube")]
    #[test]
    fn rate_limit_failures_say_why_in_every_language() {
        let detail = format!(
            "connect failed: {} (HTTP 302)",
            yutu_core::ytm_token::RATE_LIMITED
        );
        for lang in Language::ALL {
            let label = lang.fail_live_top();
            let line = lang.with_failure_hint(label.clone(), &detail);
            assert!(line.starts_with(&label), "{line}");
            assert!(line.len() > label.len() + 3, "{line}");
            // Still classified as a failure, so release builds show it.
            assert!(lang.is_failure_line(&line), "{line}");
            // Other failures keep the bare label.
            assert_eq!(lang.with_failure_hint(label.clone(), "timed out"), label);
        }
    }

    /// Messages declared in a catalog source: top-level `id = value`
    /// lines, with indented continuation lines (selector variants)
    /// joined to their message.
    fn catalog_messages(src: &str) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = vec![];
        for line in src.lines() {
            if line.starts_with(' ') {
                if let Some((_, value)) = out.last_mut() {
                    value.push('\n');
                    value.push_str(line);
                }
                continue;
            }
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((id, value)) = line.split_once(" = ") {
                out.push((id.trim().to_string(), value.to_string()));
            } else if let Some(id) = line.strip_suffix(" =") {
                out.push((id.trim().to_string(), String::new()));
            }
        }
        out
    }

    fn catalog_ids(src: &str) -> Vec<String> {
        catalog_messages(src)
            .into_iter()
            .map(|(id, _)| id)
            .collect()
    }

    /// `$variables` a message refers to.
    fn variables(value: &str) -> std::collections::BTreeSet<String> {
        value
            .split('$')
            .skip(1)
            .map(|rest| {
                rest.chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                    .collect::<String>()
            })
            .filter(|name| !name.is_empty())
            .collect()
    }

    #[test]
    fn catalogs_parse_without_duplicates() {
        for spec in &SPECS {
            let ids = catalog_ids(spec.source);
            let mut seen = std::collections::HashSet::new();
            for id in &ids {
                assert!(
                    seen.insert(id.clone()),
                    "{}: duplicate message id: {id}",
                    spec.code
                );
            }
            assert!(!ids.is_empty());
        }
    }

    #[test]
    fn every_catalog_has_exactly_the_english_keys() {
        let en = catalog_ids(SPECS[0].source);
        for spec in &SPECS[1..] {
            let ids: std::collections::HashSet<String> =
                catalog_ids(spec.source).into_iter().collect();
            // A missing key degrades to English at runtime; the test
            // keeps the catalogs in lockstep instead.
            let missing: Vec<&String> = en.iter().filter(|id| !ids.contains(*id)).collect();
            assert!(
                missing.is_empty(),
                "missing in {}/app.ftl: {missing:?}",
                spec.code
            );
            // No strays either: translators work from the English file.
            assert_eq!(ids.len(), en.len(), "{} catalog has extra keys", spec.code);
        }
    }

    #[test]
    fn every_catalog_keeps_the_english_placeables() {
        let en: std::collections::HashMap<String, String> =
            catalog_messages(SPECS[0].source).into_iter().collect();
        for spec in &SPECS[1..] {
            for (id, value) in catalog_messages(spec.source) {
                let Some(en_value) = en.get(&id) else {
                    continue;
                };
                assert_eq!(
                    variables(&value),
                    variables(en_value),
                    "{}: {id} must use the English placeables",
                    spec.code
                );
            }
        }
    }

    #[test]
    fn every_message_formats_cleanly_in_every_language() {
        for lang in Language::ALL {
            for (id, value) in catalog_messages(lang.spec().source) {
                let vars = variables(&value);
                let pairs: Vec<(&str, &str)> = vars.iter().map(|v| (v.as_str(), "3")).collect();
                let one: Vec<(&str, &str)> = vars.iter().map(|v| (v.as_str(), "1")).collect();
                for args in [&pairs, &one] {
                    let text = lang.tr_args(&id, args);
                    assert!(!text.trim().is_empty(), "{lang:?}: {id} is blank");
                    assert!(
                        !text.contains('$'),
                        "{lang:?}: {id} leaks a placeable: {text}"
                    );
                }
            }
        }
    }

    /// English message ids under a `## Statuses` / `## Errors`
    /// header: the lines the release status filter reads.
    fn status_ids() -> std::collections::HashSet<String> {
        let mut out = std::collections::HashSet::new();
        let mut in_status = false;
        for line in SPECS[0].source.lines() {
            if let Some(head) = line.strip_prefix("## ") {
                in_status = head.starts_with("Statuses") || head.starts_with("Errors");
            } else if in_status {
                if let Some((id, _)) = line.split_once(" = ") {
                    out.insert(id.trim().to_string());
                }
            }
        }
        out
    }

    /// Release builds show only failure lines, found by each
    /// catalog's `failure-markers`: every message that is a failure in
    /// English is one in every language, and no status line that is
    /// not one in English turns into one.
    #[test]
    fn failure_markers_give_the_english_verdict_for_every_message() {
        let en: std::collections::HashMap<String, String> =
            catalog_messages(SPECS[0].source).into_iter().collect();
        let status = status_ids();
        assert!(status.contains("fail-search") && status.contains("queued-tracks"));
        for lang in Language::ALL {
            let mut wrong = vec![];
            for (id, value) in catalog_messages(lang.spec().source) {
                if id == "failure-markers" {
                    continue;
                }
                let en_value = &en[&id];
                let expected = Language::English.is_failure_line(en_value);
                let checked = expected || status.contains(&id);
                if checked && lang.is_failure_line(&value) != expected {
                    wrong.push(format!("{id} (failure in English: {expected}): {value}"));
                }
            }
            assert!(
                wrong.is_empty(),
                "{lang:?} failure verdicts differ:\n{}",
                wrong.join("\n")
            );
        }
    }

    #[test]
    fn every_language_round_trips_its_code_label_and_locale() {
        for lang in Language::ALL {
            assert_eq!(Language::parse(lang.stored()), lang);
            assert_eq!(Language::parse(lang.label()), lang);
            assert_eq!(SPECS[lang as usize].code, lang.stored());
            let tag = lang.spec().tags[0];
            assert_eq!(Language::from_locale_value(&format!("{tag}.UTF-8")), lang);
            assert_ne!(lang.tr("failure-markers").trim(), "", "{lang:?}");
        }
        assert_eq!(
            Language::from_locale_value("pt_BR.UTF-8"),
            Language::Portuguese
        );
        assert_eq!(
            Language::from_locale_value("pt_PT.UTF-8"),
            Language::Portuguese
        );
        assert_eq!(
            Language::from_locale_value("zh_CN.UTF-8"),
            Language::ChineseSimplified
        );
        assert_eq!(
            Language::from_locale_value("zh-Hans"),
            Language::ChineseSimplified
        );
        assert_eq!(Language::from_locale_value("de_AT@euro"), Language::German);
        assert_eq!(
            Language::from_locale_value("ja_JP.UTF-8"),
            Language::Japanese
        );
        assert_eq!(
            Language::from_locale_value("nl_NL.UTF-8"),
            Language::English
        );
        assert_eq!(Language::from_locale_value("C"), Language::English);
        assert_eq!(Language::parse("pt-br"), Language::Portuguese);
        assert_eq!(Language::Portuguese.hl(), "pt");
        assert_eq!(Language::ChineseSimplified.hl(), "zh-CN");
    }

    #[test]
    fn counts_reach_catalogs_as_numbers_and_text_stays_text() {
        assert!(matches!(arg_value("3"), FluentValue::Number(_)));
        assert!(matches!(arg_value("0"), FluentValue::Number(_)));
        for text in ["007", "", "Gym", "3a", "-1", "12345678901234567890"] {
            assert!(matches!(arg_value(text), FluentValue::String(_)), "{text}");
        }
        // Numbers print as written (no grouping, no decimals).
        let mut b = FluentBundle::new(vec!["ru".parse().unwrap()]);
        b.set_use_isolating(false);
        b.add_resource(
            FluentResource::try_new(
                "n = { $n -> \n    [one] { $n } песня\n    [few] { $n } песни\n   *[many] { $n } песен\n}\n"
                    .to_string(),
            )
            .unwrap(),
        )
        .unwrap();
        let fmt = |n: &str| {
            let mut args = FluentArgs::new();
            args.set("n", arg_value(n));
            Language::format_one(&b, "n", Some(&args)).unwrap()
        };
        assert_eq!(fmt("1"), "1 песня");
        assert_eq!(fmt("3"), "3 песни");
        assert_eq!(fmt("5"), "5 песен");
        assert_eq!(fmt("2026"), "2026 песен");
    }

    #[test]
    fn missing_keys_fall_back_to_english() {
        fn bundle(locale: &str, src: &str) -> FluentBundle<FluentResource> {
            let mut b = FluentBundle::new(vec![locale.parse().unwrap()]);
            b.set_use_isolating(false);
            b.add_resource(FluentResource::try_new(src.to_string()).unwrap())
                .unwrap();
            b
        }
        let en = bundle("en-US", "only-here = English value\nshared = en { $n }");
        let es = bundle("es", "shared = es { $n }");
        // Present in Spanish: Spanish wins.
        let mut args = FluentArgs::new();
        args.set("n", FluentValue::from(3i64));
        assert_eq!(
            Language::resolve_in(&es, &en, "shared", Some(&args)),
            Some("es 3".to_string())
        );
        // Missing in Spanish: English fallback, same args.
        assert_eq!(
            Language::resolve_in(&es, &en, "only-here", Some(&args)),
            Some("English value".to_string())
        );
        // Missing everywhere: no value (callers show the id).
        assert_eq!(Language::resolve_in(&es, &en, "ghost-key", None), None);
    }

    #[test]
    fn formatted_messages_render_in_both_languages() {
        assert_eq!(Language::English.track_count(3), "3 tracks");
        assert_eq!(Language::Spanish.track_count(3), "3 canciones");
        assert_eq!(
            Language::English.queued_tracks("Mezcla semanal", 2),
            "Mezcla semanal: 2 tracks queued."
        );
        assert_eq!(
            Language::Spanish.history_section(&yutu_core::HistorySection::Older {
                year: 2026,
                month: 9
            }),
            "septiembre de 2026"
        );
    }
}
