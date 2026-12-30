//! Karaoke mode (vocals lowered by the separation engine): the toggle,
//! the one-time engine download, and the state the Now Playing menu
//! shows. The engine itself lives in `yutu_player::karaoke`; the files
//! come from `yutu_core::karaoke_assets` (the UI never touches HTTP).
//! Not to be confused with `karaoke.rs`, the word-by-word lyrics sweep.

use super::*;
use yutu_core::LibraryStore;

/// Engine download progress (first enable only).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum KaraokeSetup {
    #[default]
    Idle,
    Downloading {
        done: u64,
        total: u64,
    },
    /// The download failed: toggling karaoke off and on retries.
    Failed,
}

/// What the engine reports for the song playing (polled on Tick).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(not(feature = "karaoke"), allow(dead_code))]
pub(crate) enum KaraokeEngineState {
    #[default]
    Idle,
    Preparing,
    Playing,
    Failed,
}

/// Where the engine files and the separated-vocals cache live.
#[cfg(feature = "karaoke")]
pub(crate) fn karaoke_data_dir() -> std::path::PathBuf {
    // Tests never touch (or download into) the real data dir.
    if cfg!(test) {
        return std::env::temp_dir().join(format!("yutu-test-karaoke-{}", std::process::id()));
    }
    std::path::PathBuf::from(storage::data_dir()).join("karaoke")
}

/// Default vocals level: low enough to sing over, the voice still
/// faintly there to follow.
pub(crate) const KARAOKE_VOCALS_DEFAULT: f32 = 0.1;

impl AppState {
    /// Karaoke toggle (menu, `ctl`): saves the choice and starts or
    /// stops the engine (downloading it first if needed).
    pub(crate) fn toggle_karaoke(&mut self, on: bool) -> iced::Task<Message> {
        if on && self.karaoke_setup == KaraokeSetup::Failed {
            // Turning it on again is the retry.
            self.karaoke_setup = KaraokeSetup::Idle;
        }
        self.karaoke = on;
        self.persist_karaoke();
        self.apply_karaoke()
    }

    /// Bring the engine in line with [`Self::karaoke`] (toggle, launch).
    pub(crate) fn apply_karaoke(&mut self) -> iced::Task<Message> {
        let mpv = self.audio.as_ref().is_some_and(|a| a.supports_eq());
        if !self.karaoke {
            self.karaoke_engine = KaraokeEngineState::Idle;
            if let Some(audio) = &self.audio {
                match audio.karaoke_off() {
                    Ok(true) => self.heard_audio = false,
                    Ok(false) => {}
                    Err(e) => self.status = self.language.karaoke_failed(&e),
                }
            }
            self.karaoke_standby();
            return iced::Task::none();
        }
        if !mpv {
            self.status = self.language.karaoke_saved();
            return iced::Task::none();
        }
        #[cfg(feature = "karaoke")]
        {
            let dir = karaoke_data_dir();
            if yutu_core::karaoke_assets::bundle().is_none() {
                self.status = self.language.karaoke_unavailable();
                return iced::Task::none();
            }
            if let Some(files) =
                yutu_core::karaoke_assets::ready_files_with(&dir, self.karaoke_lead)
            {
                self.start_karaoke_engine(files);
                return iced::Task::none();
            }
            if matches!(
                self.karaoke_setup,
                KaraokeSetup::Downloading { .. } | KaraokeSetup::Failed
            ) {
                return iced::Task::none();
            }
            let total = yutu_core::karaoke_assets::missing_bytes(&dir, self.karaoke_lead);
            self.karaoke_setup = KaraokeSetup::Downloading { done: 0, total };
            self.karaoke_gen += 1;
            Self::karaoke_download_task(dir, self.karaoke_lead, self.karaoke_gen)
        }
        #[cfg(not(feature = "karaoke"))]
        {
            self.status = self.language.karaoke_unavailable();
            iced::Task::none()
        }
    }

    /// Karaoke off but downloaded: keep the idle engine, so a song
    /// prepared earlier plays through it and toggling on is instant.
    pub(crate) fn karaoke_standby(&self) {
        #[cfg(feature = "karaoke")]
        if let Some(audio) = &self.audio {
            let dir = karaoke_data_dir();
            if let Some(files) = yutu_core::karaoke_assets::ready_files(&dir) {
                audio.karaoke_standby(
                    files,
                    dir.join(yutu_core::karaoke_assets::WORK_DIR),
                    dir.join(yutu_core::karaoke_assets::CACHE_DIR),
                );
            }
        }
    }

    #[cfg(feature = "karaoke")]
    fn start_karaoke_engine(&mut self, files: yutu_core::karaoke_assets::KaraokeFiles) {
        let Some(audio) = &self.audio else { return };
        let dir = karaoke_data_dir();
        let work = dir.join(yutu_core::karaoke_assets::WORK_DIR);
        let cache = dir.join(yutu_core::karaoke_assets::CACHE_DIR);
        let lead = self.karaoke_lead && files.lead_model.is_some();
        let result = audio.karaoke_on(files, work, cache, self.karaoke_vocals);
        // After the engine has the files (the lead model may be new);
        // it is set before the first model loads (the decode comes first).
        audio.set_karaoke_lead(lead);
        match result {
            Ok(reloaded) => {
                if reloaded {
                    // The song reloads through the engine: the EOF net
                    // waits for its audio again.
                    self.heard_audio = false;
                }
                self.status.clear();
            }
            Err(e) => self.status = self.language.karaoke_failed(&e),
        }
    }

    /// The engine download with per-chunk progress (same pattern as
    /// the update download: `gen` drops stale ticks).
    #[cfg(feature = "karaoke")]
    fn karaoke_download_task(dir: std::path::PathBuf, lead: bool, gen: u64) -> iced::Task<Message> {
        let (tick_tx, mut tick_rx) = tokio::sync::mpsc::unbounded_channel::<(u64, u64)>();
        let fetch = iced::Task::perform(
            async move {
                let result = yutu_core::karaoke_assets::ensure_files(dir, lead, &|done, total| {
                    let _ = tick_tx.send((done, total));
                })
                .await;
                (gen, result)
            },
            |(gen, result)| Message::KaraokeFilesReady { gen, result },
        );
        let forward = iced::Task::stream(futures::stream::poll_fn(move |cx| {
            tick_rx.poll_recv(cx).map(|opt| {
                opt.map(|(done, total)| Message::KaraokeDownloadProgress { gen, done, total })
            })
        }));
        iced::Task::batch([fetch, forward])
    }

    /// `Message::KaraokeDownloadProgress`.
    pub(crate) fn karaoke_download_progress(&mut self, gen: u64, done: u64, total: u64) {
        if gen == self.karaoke_gen && matches!(self.karaoke_setup, KaraokeSetup::Downloading { .. })
        {
            self.karaoke_setup = KaraokeSetup::Downloading { done, total };
        }
    }

    /// `Message::KaraokeFilesReady`: start the engine if karaoke is
    /// still on.
    pub(crate) fn karaoke_files_ready(
        &mut self,
        gen: u64,
        result: Result<yutu_core::karaoke_assets::KaraokeFiles, String>,
    ) {
        if gen != self.karaoke_gen {
            return;
        }
        match result {
            Ok(files) => {
                self.karaoke_setup = KaraokeSetup::Idle;
                #[cfg(feature = "karaoke")]
                if self.karaoke {
                    self.start_karaoke_engine(files);
                }
                #[cfg(not(feature = "karaoke"))]
                let _ = files;
            }
            Err(e) => {
                yutu_core::app_log::warn("karaoke", &e);
                self.karaoke_setup = KaraokeSetup::Failed;
                if self.karaoke {
                    self.status = self.language.karaoke_failed(&e);
                }
            }
        }
    }

    /// Now Playing menu: lower only the lead vocal, or all vocals. The
    /// lead model downloads the first time (karaoke on); until then all
    /// vocals stay lowered.
    pub(crate) fn set_karaoke_lead(&mut self, on: bool) -> iced::Task<Message> {
        if on == self.karaoke_lead {
            return iced::Task::none();
        }
        self.karaoke_lead = on;
        if let Ok(store) = LibraryStore::open(&self.library_path) {
            let _ = store.set_pref("karaoke_lead", if on { "1" } else { "0" });
        }
        self.sync_karaoke_lead();
        let missing = on && !self.karaoke_lead_ready();
        if self.karaoke && missing && self.karaoke_setup != KaraokeSetup::Failed {
            // Downloads the lead model, then restarts the engine on it.
            return self.apply_karaoke();
        }
        iced::Task::none()
    }

    /// Whether the lead vocal model is downloaded.
    pub(crate) fn karaoke_lead_ready(&self) -> bool {
        #[cfg(feature = "karaoke")]
        {
            yutu_core::karaoke_assets::ready_files_with(&karaoke_data_dir(), true).is_some()
        }
        #[cfg(not(feature = "karaoke"))]
        {
            false
        }
    }

    /// Tell the player which vocals to lower: the lead vocal only once
    /// its model is on disk (all vocals until then).
    pub(crate) fn sync_karaoke_lead(&self) {
        if let Some(audio) = &self.audio {
            audio.set_karaoke_lead(self.karaoke_lead && self.karaoke_lead_ready());
        }
    }

    /// Settings: run karaoke on the CPU. Turning it off tries the GPU
    /// again (and clears the alert of a GPU that failed).
    pub(crate) fn set_karaoke_cpu(&mut self, cpu: bool) {
        self.karaoke_cpu = cpu;
        if !cpu {
            self.karaoke_gpu_alert = false;
        }
        if let Some(audio) = &self.audio {
            audio.set_karaoke_cpu(cpu);
        }
        self.persist_karaoke_device();
    }

    fn persist_karaoke_device(&self) {
        if let Ok(store) = LibraryStore::open(&self.library_path) {
            let flag = |on: bool| if on { "1" } else { "0" };
            let _ = store.set_pref("karaoke_cpu", flag(self.karaoke_cpu));
            let _ = store.set_pref("karaoke_gpu_failed", flag(self.karaoke_gpu_alert));
        }
    }

    /// Tick: follow the engine, and report a song that fell back to
    /// plain playback.
    pub(crate) fn karaoke_poll(&mut self) {
        if !self.karaoke {
            return;
        }
        let Some(audio) = &self.audio else { return };
        // The GPU cannot run the model: the CPU setting turns on (and
        // stays), with an alert beside it.
        if !self.karaoke_cpu {
            if let Some(e) = audio.karaoke_gpu_problem() {
                yutu_core::app_log::warn("karaoke", format!("GPU unavailable: {e}"));
                self.karaoke_cpu = true;
                self.karaoke_gpu_alert = true;
                audio.set_karaoke_cpu(true);
                self.persist_karaoke_device();
            }
        }
        if let Some(e) = audio.karaoke_check() {
            yutu_core::app_log::warn("karaoke", &e);
            self.heard_audio = false;
            self.status = self.language.karaoke_failed(&e);
        }
        self.karaoke_engine = audio.karaoke_state();
        // The next song's URL may be known without a prefetch (cached,
        // or karaoke turned on after it): keep it prepared either way.
        if let Some((id, url)) = self.next_known_url() {
            self.karaoke_prepare_next(&id, &url);
        }
    }

    /// The upcoming song and a fresh stream URL for it, once the
    /// current song plays (never while one loads).
    pub(crate) fn next_known_url(&self) -> Option<(String, String)> {
        if self.loading_track.is_some() || !self.heard_audio {
            return None;
        }
        let next = self.peek_next_id()?;
        if let Some((id, url)) = &self.prefetched {
            if *id == next {
                return Some((next, url.clone()));
            }
        }
        let fresh_after = crate::storage::now_unix() as u64 + crate::layout::URL_FRESH_MARGIN_SECS;
        let (url, expires) = self.url_cache.get(&next)?;
        (*expires > fresh_after).then(|| (next.clone(), url.clone()))
    }

    /// The upcoming song's URL is known: separate it ahead of time.
    pub(crate) fn karaoke_prepare_next(&self, track_id: &str, url: &str) {
        if self.karaoke {
            if let Some(audio) = &self.audio {
                audio.karaoke_prepare(url, track_id);
            }
        }
    }

    /// Short note under the karaoke switch (empty when nothing to say).
    pub(crate) fn karaoke_note(&self) -> Option<(String, bool)> {
        if !self.karaoke {
            return None;
        }
        match self.karaoke_setup {
            KaraokeSetup::Downloading { done, total } => {
                let pct = done
                    .saturating_mul(100)
                    .checked_div(total)
                    .unwrap_or(0)
                    .min(99);
                return Some((self.language.np_karaoke_downloading(pct as u8), false));
            }
            KaraokeSetup::Failed => return Some((self.language.np_karaoke_failed(), true)),
            KaraokeSetup::Idle => {}
        }
        match self.karaoke_engine {
            KaraokeEngineState::Preparing => Some((self.language.np_karaoke_preparing(), false)),
            KaraokeEngineState::Failed => Some((self.language.np_karaoke_failed(), true)),
            KaraokeEngineState::Idle | KaraokeEngineState::Playing => None,
        }
    }

    /// Karaoke vocals level from the menu slider or `ctl`: changes the
    /// running filter live (no re-init) while karaoke is on.
    pub(crate) fn set_karaoke_vocals(&mut self, vocals: f32) {
        let v = if vocals.is_finite() {
            vocals.clamp(0.0, 1.0)
        } else {
            KARAOKE_VOCALS_DEFAULT
        };
        if v == self.karaoke_vocals {
            return;
        }
        self.karaoke_vocals = v;
        if self.karaoke {
            if let Some(audio) = &self.audio {
                if let Err(e) = audio.set_karaoke_vocals(v) {
                    self.status = self.language.karaoke_failed(&e);
                }
            }
        }
    }

    /// Write the karaoke pair when it changed since the last save.
    pub(crate) fn persist_karaoke(&mut self) {
        let now = (self.karaoke, self.karaoke_vocals);
        if self.karaoke_saved == Some(now) {
            return;
        }
        if let Ok(store) = LibraryStore::open(&self.library_path) {
            let _ = store.set_pref("karaoke", if now.0 { "1" } else { "0" });
            let pct = (now.1 * 100.0).round() as u8;
            let _ = store.set_pref("karaoke_vocals", &pct.to_string());
        }
        self.karaoke_saved = Some(now);
    }

    /// Settings: the CPU switch, with an alert when the GPU failed.
    pub(crate) fn karaoke_cpu_setting(&self) -> iced::Element<'_, Message> {
        use iced::widget::{column, container, row, text, toggler, tooltip};
        let l = self.language;
        let mut line = row![toggler(self.karaoke_cpu)
            .label(l.karaoke_cpu())
            .on_toggle(Message::KaraokeCpuToggled)
            .text_size(13)
            .style(red_toggle)]
        .spacing(6)
        .align_y(iced::alignment::Vertical::Center);
        if self.karaoke_gpu_alert {
            line = line.push(
                tooltip(
                    container(btn_icon("triangle-alert", 14.0, warn_color())).padding(4),
                    container(text(l.karaoke_gpu_failed()).size(12).color(tk().text))
                        .style(floating_panel_bg)
                        .padding([8, 10])
                        .max_width(240),
                    tooltip::Position::Bottom,
                )
                .gap(6),
            );
        }
        column![
            line,
            text(l.karaoke_cpu_hint()).size(12).color(tk().text_muted),
        ]
        .spacing(4)
        .into()
    }

    /// `ctl state` name of what karaoke is doing.
    pub(crate) fn karaoke_state_name(&self) -> &'static str {
        if !self.karaoke {
            return "off";
        }
        match (self.karaoke_setup, self.karaoke_engine) {
            (KaraokeSetup::Downloading { .. }, _) => "downloading",
            (KaraokeSetup::Failed, _) | (_, KaraokeEngineState::Failed) => "failed",
            (_, KaraokeEngineState::Preparing) => "preparing",
            (_, KaraokeEngineState::Playing) => "playing",
            (_, KaraokeEngineState::Idle) => "on",
        }
    }
}
