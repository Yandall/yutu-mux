//! yutu-ui romaji: romanized lines under Japanese lyrics.
//!
//! Rules:
//! - One switch (`lyrics_romaji` pref): Settings toggle, the lyrics
//!   stepper's quick toggle and `ctl lyrics romaji` all dispatch
//!   `Message::SetLyricsRomaji`.
//! - The first enable downloads + builds the dictionary once (see
//!   `yutu_core::romaji`); later launches never touch it until
//!   Japanese lyrics show up.
//! - The dictionary is never kept loaded: a job maps it, romanizes
//!   the queued lines and drops it (~115 MB of mapped pages that a
//!   kept analyzer would pin for the whole session). Mapping again
//!   takes milliseconds, and the page cache keeps it warm.
//! - Romaji is computed when lyrics land (or when the option turns
//!   on), never in `view`: views read `romaji_line` lookups only.
//!   Generated lines are saved (`lyric_romaji` table, keyed by
//!   `ROMAJI_CACHE_VERSION`) and read back before any dictionary load.
//! - Only songs whose lyrics contain kana are romanized; lines with no
//!   Japanese characters get no second line.
//! - A provider's own romanization (`LyricLine::romanized`, Better
//!   Lyrics) needs no dictionary, covers any language and wins over the
//!   generated romaji for its line; the same switch shows it.

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use std::collections::HashMap;
#[allow(unused_imports)]
use yutu_core::{LibraryStore, LyricsProvider, LyricsResult};

/// Romanized lines kept in memory (line text keyed, shared by every
/// view). Past the cap the map rebuilds from the cached lyrics.
pub(crate) const ROMAJI_LINES_CAP: usize = 4000;

/// Where a line's romaji came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RomajiSource {
    /// The lyrics provider's own romanization (Better Lyrics).
    Provider,
    /// Generated from the Japanese dictionary.
    Dictionary,
}

/// One romanized line: its text, its source and, when generated, which
/// characters of the original each romaji word reads (so it can follow
/// the verse's word-by-word fill). A provider's word timing lives on the
/// lyric line itself (`LyricLine::romanized_words`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RomajiLine {
    pub(crate) text: String,
    pub(crate) source: RomajiSource,
    pub(crate) words: Vec<yutu_core::romaji::RomajiWord>,
}

impl From<&str> for RomajiLine {
    /// Untimed generated romaji (tests, fixtures).
    fn from(text: &str) -> Self {
        Self {
            text: text.to_string(),
            source: RomajiSource::Dictionary,
            words: Vec::new(),
        }
    }
}

/// Dictionary setup progress (the Settings row reads it).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum RomajiSetup {
    #[default]
    Idle,
    /// Downloading/building (first enable) or a romanize job running.
    #[cfg_attr(not(feature = "romaji"), allow(dead_code))]
    Preparing,
    /// Setup failed: the toggle stays on, Settings offers a retry.
    Failed,
}

/// Where the built dictionary lives.
#[cfg(feature = "romaji")]
pub(crate) fn romaji_data_dir() -> std::path::PathBuf {
    std::path::PathBuf::from(storage::data_dir()).join("romaji")
}

/// What a romanize job hands back (`Message::RomajiReady`): each
/// queued line with its romaji and word ranges (`None` for no
/// Japanese in it).
#[cfg(feature = "romaji")]
pub(crate) type RomajiBatch = Vec<(String, Option<RomajiLine>)>;

/// Japanese lines of `lyrics` missing from `known`, deduped into `out`.
pub(crate) fn missing_romaji_lines(
    lyrics: &LyricsResult,
    known: &HashMap<String, Option<RomajiLine>>,
    out: &mut Vec<String>,
) {
    if lyrics.instrumental || !lyrics_are_japanese(lyrics) {
        return;
    }
    let synced = lyrics.synced.iter().map(|l| l.text.as_str());
    for line in synced.chain(lyrics.plain.lines()) {
        let line = line.trim();
        if line.is_empty() || known.contains_key(line) || out.iter().any(|l| l == line) {
            continue;
        }
        out.push(line.to_string());
    }
}

/// The provider's own romanized lines of `lyrics` into `lines` (line
/// text keyed, overriding generated romaji).
pub(crate) fn provider_romaji_into(
    lyrics: &LyricsResult,
    lines: &mut HashMap<String, Option<RomajiLine>>,
) {
    for l in &lyrics.synced {
        if let Some(roman) = l.romanized.as_deref().filter(|r| !r.trim().is_empty()) {
            let key = l.text.trim();
            if !key.is_empty() {
                lines.insert(
                    key.to_string(),
                    Some(RomajiLine {
                        text: roman.trim().to_string(),
                        source: RomajiSource::Provider,
                        words: Vec::new(),
                    }),
                );
            }
        }
    }
}

/// True when the provider shipped a romanization for any line.
pub(crate) fn lyrics_have_romanization(lyrics: &LyricsResult) -> bool {
    lyrics.synced.iter().any(|l| l.romanized.is_some())
}

/// True when the lyrics contain kana anywhere (see
/// `yutu_core::romaji::is_japanese`).
pub(crate) fn lyrics_are_japanese(lyrics: &LyricsResult) -> bool {
    yutu_core::romaji::is_japanese(&lyrics.plain)
        || lyrics
            .synced
            .iter()
            .any(|l| yutu_core::romaji::is_japanese(&l.text))
}

impl AppState {
    /// Romaji to show under `line`, when the option is on and the line
    /// has one.
    pub(crate) fn romaji_line(&self, line: &str) -> Option<&str> {
        self.romaji_entry(line).map(|r| r.text.as_str())
    }

    /// [`Self::romaji_line`] with its source and word mapping.
    pub(crate) fn romaji_entry(&self, line: &str) -> Option<&RomajiLine> {
        if !self.lyrics_romaji {
            return None;
        }
        self.romaji_lines.get(line.trim())?.as_ref()
    }

    /// Fill levels for the romaji under the current verse `l` (one per
    /// char of its romaji), so it sweeps with the singing: the
    /// provider's own word timing when it sent one, else generated
    /// romaji following the verse's fill (`verse_levels`) word by word.
    /// `None` keeps it still (no timing either way).
    pub(crate) fn romaji_sung_levels(
        &self,
        l: &yutu_core::LyricLine,
        verse_levels: Option<&[f32]>,
    ) -> Option<Vec<f32>> {
        let entry = self.romaji_entry(&l.text)?;
        match entry.source {
            RomajiSource::Provider => {
                let same = l.romanized.as_deref().map(str::trim) == Some(entry.text.as_str());
                same.then(|| {
                    l.romanized_sung_levels(
                        self.karaoke_pos_ms(),
                        crate::karaoke::KARAOKE_EDGE_CHARS,
                        crate::karaoke::KARAOKE_MIN_FADE_MS,
                    )
                })
                .flatten()
            }
            RomajiSource::Dictionary => {
                let levels = verse_levels?;
                if entry.words.is_empty() {
                    return None;
                }
                // Word ranges count from the trimmed line.
                let lead = l.text.chars().take_while(|c| c.is_whitespace()).count();
                Some(yutu_core::romaji::follow_levels(
                    &entry.words,
                    &levels[lead.min(levels.len())..],
                ))
            }
        }
    }

    /// True when the lyrics shown for `id` are Japanese (the stepper
    /// shows its romaji toggle only then).
    pub(crate) fn lyrics_shown_japanese(&self, id: &str) -> bool {
        self.lyrics_display_entry(id)
            .is_some_and(|(_, l)| !l.instrumental && lyrics_are_japanese(l))
    }

    /// True when the lyrics shown for `id` can show a romanized line:
    /// Japanese (with the `romaji` feature) or carrying the provider's
    /// own romanization. Gates the stepper's quick toggle.
    pub(crate) fn lyrics_shown_romanizable(&self, id: &str) -> bool {
        (cfg!(feature = "romaji") && self.lyrics_shown_japanese(id))
            || self
                .lyrics_display_entry(id)
                .is_some_and(|(_, l)| !l.instrumental && lyrics_have_romanization(l))
    }

    /// Take the provider's own romanization of one freshly cached entry
    /// (no dictionary needed) and queue its Japanese lines still missing
    /// (the job starts after the message, see [`Self::romaji_job_task`]).
    pub(crate) fn romanize_cached(&mut self, id: &str, provider: LyricsProvider) {
        if self.romaji_lines.len() > ROMAJI_LINES_CAP {
            self.romanize_all();
            return;
        }
        let Some(lyrics) = self.lyrics_cache.get(&(id.to_string(), provider)) else {
            return;
        };
        provider_romaji_into(lyrics, &mut self.romaji_lines);
        // Builds without the analyzer never run a job: queue nothing.
        if self.lyrics_romaji && cfg!(feature = "romaji") {
            missing_romaji_lines(lyrics, &self.romaji_lines, &mut self.romaji_queue);
        }
    }

    /// Take every cached entry's provider romanization and queue its
    /// missing Japanese lines (the map starts over when it passed its
    /// cap).
    pub(crate) fn romanize_all(&mut self) {
        if self.romaji_lines.len() > ROMAJI_LINES_CAP {
            self.romaji_lines.clear();
        }
        for lyrics in self.lyrics_cache.values() {
            provider_romaji_into(lyrics, &mut self.romaji_lines);
        }
        if !self.lyrics_romaji || !cfg!(feature = "romaji") {
            return;
        }
        let mut queue = std::mem::take(&mut self.romaji_queue);
        for lyrics in self.lyrics_cache.values() {
            missing_romaji_lines(lyrics, &self.romaji_lines, &mut queue);
        }
        self.romaji_queue = queue;
    }

    /// Persist the switch.
    pub(crate) fn persist_lyrics_romaji(&self) {
        if let Ok(store) = LibraryStore::open(&self.library_path) {
            let _ = store.set_pref("lyrics_romaji", if self.lyrics_romaji { "1" } else { "0" });
        }
    }

    /// Start a job when the option is on, nothing is in flight and
    /// either lines wait or the dictionary was never set up (first
    /// enable downloads it up front, so the first Japanese song does
    /// not wait on 46 MB). Builds without the feature never start one.
    pub(crate) fn romaji_job_task(&mut self) -> Option<iced::Task<Message>> {
        #[cfg(feature = "romaji")]
        {
            if !self.lyrics_romaji
                || self.romaji_setup != RomajiSetup::Idle
                || (self.romaji_queue.is_empty() && self.romaji_dict_checked)
            {
                return None;
            }
            self.romaji_from_disk();
            if self.romaji_queue.is_empty() && self.romaji_dict_checked {
                return None;
            }
            self.romaji_setup = RomajiSetup::Preparing;
            self.romaji_dict_checked = true;
            let lines = std::mem::take(&mut self.romaji_queue);
            let dir = romaji_data_dir();
            Some(iced::Task::perform(
                async move {
                    yutu_core::romaji::ensure_dictionary(dir.clone()).await?;
                    if lines.is_empty() {
                        return Ok(Vec::new());
                    }
                    tokio::task::spawn_blocking(move || -> Result<RomajiBatch, String> {
                        // Dropped at the end of the job: nothing stays mapped.
                        let romanizer = yutu_core::romaji::Romanizer::load(&dir)?;
                        Ok(lines
                            .into_iter()
                            .map(|line| {
                                let romaji =
                                    romanizer
                                        .romanize_line_words(&line)
                                        .map(|words| RomajiLine {
                                            text: words.iter().map(|w| w.text.as_str()).collect(),
                                            source: RomajiSource::Dictionary,
                                            words,
                                        });
                                (line, romaji)
                            })
                            .collect())
                    })
                    .await
                    .map_err(|e| format!("romaji load failed: {e}"))?
                },
                Message::RomajiReady,
            ))
        }
        #[cfg(not(feature = "romaji"))]
        None
    }

    /// Queued lines with romaji saved on disk (`lyric_romaji` table)
    /// take it from there and leave the queue: only the rest needs the
    /// dictionary (none left, and none is loaded).
    #[cfg(feature = "romaji")]
    fn romaji_from_disk(&mut self) {
        if self.romaji_queue.is_empty() {
            return;
        }
        let Ok(store) = LibraryStore::open(&self.library_path) else {
            return;
        };
        let saved =
            store.cached_romaji(yutu_core::romaji::ROMAJI_CACHE_VERSION, &self.romaji_queue);
        if saved.is_empty() {
            return;
        }
        self.romaji_queue.retain(|l| !saved.contains_key(l));
        for (line, entry) in saved {
            let romaji = entry.map(|(text, words)| RomajiLine {
                text,
                source: RomajiSource::Dictionary,
                words,
            });
            self.keep_generated_romaji(line, romaji);
        }
    }

    /// Store generated romaji for `line` unless the provider's own
    /// romanization holds it (it may have landed while a job ran).
    #[cfg(feature = "romaji")]
    fn keep_generated_romaji(&mut self, line: String, romaji: Option<RomajiLine>) {
        let provider = matches!(
            self.romaji_lines.get(&line),
            Some(Some(RomajiLine {
                source: RomajiSource::Provider,
                ..
            }))
        );
        if !provider {
            self.romaji_lines.insert(line, romaji);
        }
    }

    /// `Message::SetLyricsRomaji`: flip the switch, persist, queue what
    /// is cached (the job runs after the message).
    pub(crate) fn set_lyrics_romaji(&mut self, on: bool) {
        if self.lyrics_romaji != on {
            self.lyrics_romaji = on;
            self.persist_lyrics_romaji();
            self.publish_mpris();
            // Turning it on checks the dictionary (first enable downloads).
            self.romaji_dict_checked = !on;
        }
        if on && self.romaji_setup == RomajiSetup::Failed {
            // Turning it on again is the retry.
            self.romaji_setup = RomajiSetup::Idle;
            self.romaji_dict_checked = false;
        }
        if on {
            self.romanize_all();
        } else {
            self.romaji_queue.clear();
        }
    }

    /// `Message::RomajiReady`: keep the job's lines; failures log and
    /// show in Settings.
    #[cfg(feature = "romaji")]
    pub(crate) fn romaji_ready(&mut self, result: Result<RomajiBatch, String>) {
        match result {
            Ok(batch) => {
                self.romaji_setup = RomajiSetup::Idle;
                // Saved for next time: the same lines need no dictionary.
                let rows: Vec<(String, yutu_core::lyric_cache::CachedRomaji)> = batch
                    .iter()
                    .map(|(line, r)| {
                        (
                            line.clone(),
                            r.as_ref().map(|r| (r.text.clone(), r.words.clone())),
                        )
                    })
                    .collect();
                if !rows.is_empty() {
                    if let Ok(store) = LibraryStore::open(&self.library_path) {
                        let _ = store.save_romaji(yutu_core::romaji::ROMAJI_CACHE_VERSION, &rows);
                    }
                }
                for (line, romaji) in batch {
                    self.keep_generated_romaji(line, romaji);
                }
            }
            Err(e) => {
                yutu_core::app_log::warn("romaji", &e);
                self.romaji_setup = RomajiSetup::Failed;
                self.romaji_queue.clear();
                #[cfg(feature = "debug-panel")]
                {
                    self.status = e;
                }
            }
        }
    }
}

/// Width of [`AppState::romaji_quick_toggle`] (the stepper mirrors it
/// with a spacer so the provider label stays centered).
pub(crate) const ROMAJI_TOGGLE_W: f32 = 26.0;

/// Romaji line size for a verse of `size` (smaller, never tiny).
pub(crate) fn romaji_size(size: f32) -> f32 {
    (size * 0.62).max(11.0)
}

impl AppState {
    /// Settings row: the switch plus its hint or setup status.
    pub(crate) fn romaji_settings(&self) -> iced::Element<'_, Message> {
        #[cfg(feature = "romaji")]
        {
            use iced::widget::{column, container, row, text, toggler, tooltip};
            let note = match self.romaji_setup {
                RomajiSetup::Preparing => self.language.lyrics_romaji_preparing(),
                RomajiSetup::Failed => self.language.lyrics_romaji_failed(),
                RomajiSetup::Idle => self.language.lyrics_romaji_hint(),
            };
            let note_color = if self.romaji_setup == RomajiSetup::Failed {
                warn_color()
            } else {
                tk().text_muted
            };
            // Romaji is machine-made: the info tooltip says so, so a
            // wrong reading is no surprise.
            let info = tooltip(
                btn_icon("info", 14.0, tk().text_muted),
                container(
                    text(self.language.lyrics_romaji_tooltip())
                        .size(12)
                        .color(tk().text),
                )
                .style(floating_panel_bg)
                .padding([8, 10])
                .max_width(260),
                tooltip::Position::Top,
            )
            .gap(6);
            column![
                row![
                    toggler(self.lyrics_romaji)
                        .label(self.language.lyrics_romaji())
                        .on_toggle(Message::SetLyricsRomaji)
                        .text_size(13)
                        .style(red_toggle),
                    info,
                ]
                .spacing(8)
                .align_y(iced::alignment::Vertical::Center),
                text(note).size(12).color(note_color),
            ]
            .spacing(4)
            .into()
        }
        #[cfg(not(feature = "romaji"))]
        iced::widget::Space::new().into()
    }

    /// Lyrics stepper quick toggle (Japanese lyrics only): filled red
    /// while on, quiet outline while off.
    pub(crate) fn romaji_quick_toggle(&self) -> iced::Element<'_, Message> {
        use iced::widget::button;
        let on = self.lyrics_romaji;
        let glyph = btn_icon(
            "languages",
            14.0,
            if on { tk().on_accent } else { tk().text_muted },
        );
        let b = button(ctrl_box(glyph))
            .on_press(Message::SetLyricsRomaji(!on))
            .padding(4);
        if on {
            b.style(accent_button).into()
        } else {
            b.style(icon_hover).into()
        }
    }

    /// One lyric verse with its romaji line beneath (when it has one).
    /// `main` is the styled original; the romaji follows its alpha and
    /// sits on the same side (`align`).
    pub(crate) fn verse_with_romaji<'a>(
        &self,
        main: impl Into<iced::Element<'a, Message>>,
        raw: &str,
        size: f32,
        color: iced::Color,
        align: iced::alignment::Horizontal,
    ) -> iced::Element<'a, Message> {
        self.verse_with_romaji_in(main, raw, size, color, None, None, align)
    }

    /// [`Self::verse_with_romaji`] for a synced verse in a lyrics
    /// column `col_w` wide: the romaji is pre-broken like the verse
    /// (`AppState::lyric_romaji_lines`), so it never reflows mid-glide.
    /// On the current verse it sweeps with `levels` (see
    /// [`Self::romaji_sung_levels`]).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn verse_with_romaji_sweeping<'a>(
        &self,
        main: impl Into<iced::Element<'a, Message>>,
        raw: &str,
        size: f32,
        color: iced::Color,
        col_w: f32,
        levels: Option<Vec<f32>>,
        align: iced::alignment::Horizontal,
    ) -> iced::Element<'a, Message> {
        self.verse_with_romaji_in(main, raw, size, color, Some(col_w), levels, align)
    }

    #[allow(clippy::too_many_arguments)]
    fn verse_with_romaji_in<'a>(
        &self,
        main: impl Into<iced::Element<'a, Message>>,
        raw: &str,
        size: f32,
        color: iced::Color,
        col_w: Option<f32>,
        levels: Option<Vec<f32>>,
        align: iced::alignment::Horizontal,
    ) -> iced::Element<'a, Message> {
        use iced::widget::column;
        // The note: romaji, translation, or both (one per row group).
        let Some(note) = self.lyric_note(raw) else {
            return main.into();
        };
        let roma = note.as_ref();
        let broken = match col_w {
            Some(w) => self.lyric_romaji_lines(roma, w),
            None => roma.to_string(),
        };
        let color = color.scale_alpha(0.75);
        let levels = levels.filter(|l| l.len() == roma.chars().count());
        // Debug builds tag each romaji line with its source.
        #[cfg(feature = "debug-panel")]
        let tag = self.romaji_entry(raw).map(|entry| match entry.source {
            RomajiSource::Provider => "  [API]",
            RomajiSource::Dictionary => "  [auto]",
        });
        #[cfg(not(feature = "debug-panel"))]
        let tag: Option<&str> = None;
        let romaji: iced::Element<'a, Message> = if levels.is_none() && tag.is_none() {
            // Still romaji: plain text, as always.
            iced::widget::text(broken)
                .size(romaji_size(size))
                .color(color)
                .align_x(align)
                .width(iced::Fill)
                .into()
        } else {
            let mut runs = match levels {
                Some(levels) => crate::karaoke::karaoke_runs(&broken, roma, &levels),
                // Fully lit runs draw like plain text.
                None => vec![(broken, 1.0)],
            };
            if let Some(tag) = tag {
                runs.push((tag.to_string(), 0.0));
            }
            crate::karaoke::karaoke_text(
                runs,
                romaji_size(size),
                None,
                color,
                lyric_rest_color(color),
                iced::widget::text::Wrapping::default(),
                align,
            )
        };
        column![main.into(), romaji]
            .spacing(2)
            .width(iced::Fill)
            .into()
    }
}
