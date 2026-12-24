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
//! - Only songs whose lyrics contain kana are romanized; lines with no
//!   Japanese characters get no second line.

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use std::collections::HashMap;
#[allow(unused_imports)]
use yutu_core::{LibraryStore, LyricsProvider, LyricsResult};

/// Romanized lines kept in memory (line text keyed, shared by every
/// view). Past the cap the map rebuilds from the cached lyrics.
pub(crate) const ROMAJI_LINES_CAP: usize = 4000;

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
/// queued line with its romaji (`None` for no Japanese in it).
#[cfg(feature = "romaji")]
pub(crate) type RomajiBatch = Vec<(String, Option<String>)>;

/// Japanese lines of `lyrics` missing from `known`, deduped into `out`.
pub(crate) fn missing_romaji_lines(
    lyrics: &LyricsResult,
    known: &HashMap<String, Option<String>>,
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
        if !self.lyrics_romaji {
            return None;
        }
        self.romaji_lines.get(line.trim())?.as_deref()
    }

    /// True when the lyrics shown for `id` are Japanese (the stepper
    /// shows its romaji toggle only then).
    pub(crate) fn lyrics_shown_japanese(&self, id: &str) -> bool {
        self.lyrics_display_entry(id)
            .is_some_and(|(_, l)| !l.instrumental && lyrics_are_japanese(l))
    }

    /// Queue the Japanese lines of one freshly cached entry (the job
    /// starts after the message, see [`Self::romaji_job_task`]).
    pub(crate) fn romanize_cached(&mut self, id: &str, provider: LyricsProvider) {
        // Builds without the analyzer never run a job: queue nothing.
        if !self.lyrics_romaji || !cfg!(feature = "romaji") {
            return;
        }
        if self.romaji_lines.len() > ROMAJI_LINES_CAP {
            self.romanize_all();
            return;
        }
        if let Some(lyrics) = self.lyrics_cache.get(&(id.to_string(), provider)) {
            missing_romaji_lines(lyrics, &self.romaji_lines, &mut self.romaji_queue);
        }
    }

    /// Queue every cached entry's lines (the map starts over when it
    /// passed its cap).
    pub(crate) fn romanize_all(&mut self) {
        if !cfg!(feature = "romaji") {
            return;
        }
        if self.romaji_lines.len() > ROMAJI_LINES_CAP {
            self.romaji_lines.clear();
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
                                let romaji = romanizer.romanize_line(&line);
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
                self.romaji_lines.extend(batch);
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
                tk().accent_hover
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
        main: iced::widget::Text<'a>,
        raw: &str,
        size: f32,
        alpha: f32,
        align: iced::alignment::Horizontal,
    ) -> iced::Element<'a, Message> {
        self.verse_with_romaji_in(main, raw, size, alpha, None, align)
    }

    /// [`Self::verse_with_romaji`] for a synced verse in a lyrics
    /// column `col_w` wide: the romaji is pre-broken like the verse
    /// (`AppState::lyric_romaji_lines`), so it never reflows mid-glide.
    pub(crate) fn verse_with_romaji_broken<'a>(
        &self,
        main: iced::widget::Text<'a>,
        raw: &str,
        size: f32,
        alpha: f32,
        col_w: f32,
        align: iced::alignment::Horizontal,
    ) -> iced::Element<'a, Message> {
        self.verse_with_romaji_in(main, raw, size, alpha, Some(col_w), align)
    }

    fn verse_with_romaji_in<'a>(
        &self,
        main: iced::widget::Text<'a>,
        raw: &str,
        size: f32,
        alpha: f32,
        col_w: Option<f32>,
        align: iced::alignment::Horizontal,
    ) -> iced::Element<'a, Message> {
        use iced::widget::{column, text};
        match self.romaji_line(raw) {
            Some(roma) => column![
                main,
                text(match col_w {
                    Some(w) => self.lyric_romaji_lines(roma, w),
                    None => roma.to_string(),
                })
                .size(romaji_size(size))
                .color(tk().text.scale_alpha(alpha * 0.75))
                .align_x(align)
                .width(iced::Fill),
            ]
            .spacing(2)
            .width(iced::Fill)
            .into(),
            None => main.into(),
        }
    }
}
