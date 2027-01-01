//! Agent/script control bridge: executes `yutu_core::control` commands
//! against the live app. Every action goes through the same `Message`
//! the UI sends (no side doors), so behavioral contracts (same-song
//! no-op, queue replacement, seek holds) hold for scripted input too.
//!
//! Rules:
//! - Opt-in (`--control` / `YUTU_CONTROL=1`): the listener subscription
//!   only exists when `control_enabled` is set at startup.
//! - The socket task (Unix only) forwards each parsed command as
//!   `Message::Control` and waits for the handler's reply; screenshots
//!   come back as raw RGBA and are PNG-encoded off the UI thread.

use super::*;
use crate::account::AccountMsg;
use crate::settings::{SettingsMsg, SettingsSection};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
#[cfg(feature = "cast")]
use yutu_core::control::CastArg;
#[cfg(feature = "recognize")]
use yutu_core::control::RecognizeArg;
use yutu_core::control::{
    Command, HomeArg, InfoArg, KeysArg, MiniArg, PlaylistSyncArg, RepeatArg, SaveToArg,
    SettingsArg, ThemeArg, VideoArg,
};
use yutu_core::Track;

/// What the handler sends back to the socket task.
pub enum ControlReply {
    Json(Result<Value, String>),
    /// Raw window capture, encoded by the socket task.
    Screenshot {
        shot: iced::window::Screenshot,
        path: std::path::PathBuf,
    },
}

/// One-shot reply channel carried inside a (cloneable) `Message`.
#[derive(Clone)]
pub struct ReplySlot(Arc<Mutex<Option<futures::channel::oneshot::Sender<ControlReply>>>>);

impl std::fmt::Debug for ReplySlot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ReplySlot")
    }
}

impl ReplySlot {
    pub fn new(tx: futures::channel::oneshot::Sender<ControlReply>) -> Self {
        Self(Arc::new(Mutex::new(Some(tx))))
    }

    /// First reply wins; later sends are dropped.
    pub fn send(&self, reply: ControlReply) {
        let tx = self
            .0
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .take();
        if let Some(tx) = tx {
            let _ = tx.send(reply);
        }
    }

    fn ok(&self, v: Value) {
        self.send(ControlReply::Json(Ok(v)));
    }

    fn err(&self, e: impl Into<String>) {
        self.send(ControlReply::Json(Err(e.into())));
    }
}

/// A command from the control socket plus where its answer goes.
#[derive(Debug, Clone)]
pub struct ControlCall {
    pub command: Command,
    pub reply: ReplySlot,
}

fn track_json(t: &Track) -> Value {
    json!({
        "id": t.id,
        "title": t.title,
        "artist": t.artist,
        "album": t.album,
        "duration_secs": t.duration_secs,
        "is_video": t.is_video,
        "explicit": t.explicit,
    })
}

fn tracks_json(tracks: &[Track]) -> Value {
    Value::Array(
        tracks
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let mut v = track_json(t);
                v["index"] = json!(i);
                v
            })
            .collect(),
    )
}

/// Route as one word, the same shape `nav` accepts.
pub(crate) fn route_word(r: &Route) -> String {
    match r {
        Route::Home => "home".into(),
        Route::Search => "search".into(),
        Route::History => "history".into(),
        Route::Library => "library".into(),
        Route::Discovery => "discovery".into(),
        Route::Explore(t) if *t == yutu_core::ExploreTarget::default() => "explore".into(),
        Route::Explore(t) => match &t.params {
            Some(p) => format!("explore:{}:{p}", t.browse_id),
            None => format!("explore:{}", t.browse_id),
        },
        Route::Artist(id) => format!("artist:{id}"),
        Route::Album(id) => format!("album:{id}"),
        Route::PlaylistDetail(id) => format!("playlist:{id}"),
        Route::RemotePlaylist(id) => format!("remote-playlist:{id}"),
        Route::ArtistShelf { channel, shelf } => format!("artist-more:{channel}:{shelf}"),
        Route::ArtistSongs(id) => format!("artist-songs:{id}"),
        Route::Lyrics(id) => format!("lyrics:{id}"),
    }
}

impl AppState {
    /// Search-page tracks for the active filter chip.
    fn control_search_tracks(&self) -> &[Track] {
        match self.search_filter {
            SearchFilter::All if !self.all_results.tracks.is_empty() => &self.all_results.tracks,
            SearchFilter::Videos => &self.results.videos,
            _ => &self.results.tracks,
        }
    }

    /// True while something the user would wait on is in flight.
    pub(crate) fn control_busy(&self) -> bool {
        self.searching
            || self.loading_track.is_some()
            || self.artist_loading.is_some()
            || self.album_loading.is_some()
            || self.artist_resolving.is_some()
            || self.album_resolving.is_some()
            || self.remote_playlist_loading.is_some()
            || self.control_cast_busy()
            || self.control_recognize_busy()
    }

    /// A recognize run in flight (`--wait` waits for its answer).
    fn control_recognize_busy(&self) -> bool {
        #[cfg(feature = "recognize")]
        {
            self.recognize.listening()
        }
        #[cfg(not(feature = "recognize"))]
        {
            false
        }
    }

    fn control_recognize_state(&self) -> Value {
        #[cfg(feature = "recognize")]
        {
            self.control_recognize()
        }
        #[cfg(not(feature = "recognize"))]
        {
            Value::Null
        }
    }

    /// A cast scan or connect in flight (`--wait` waits for it).
    fn control_cast_busy(&self) -> bool {
        #[cfg(feature = "cast")]
        {
            self.cast.scanning || self.cast.connecting.is_some()
        }
        #[cfg(not(feature = "cast"))]
        {
            false
        }
    }

    pub(crate) fn control_state(&self) -> Value {
        let now = self.queue.current();
        let layout = self.layout();
        // Built in parts: one `json!` this size passes serde_json's
        // macro recursion limit.
        let mut state = json!({
            "route": route_word(&self.route),
            "settings": {
                "open": self.settings.open,
                "section": self.settings.section.word(),
                "query": self.settings.query,
                "shown": self
                    .settings_visible()
                    .iter()
                    .map(|i| format!("{i:?}").to_ascii_lowercase())
                    .collect::<Vec<_>>(),
            },
            "account_menu": self.account.menu_open,
            "busy": self.control_busy(),
            "status": self.status,
            "window": self.window.map(|s| json!({"width": s.width, "height": s.height})),
            "layout": format!("{layout:?}").to_ascii_lowercase(),
            "now_playing": now.map(|t| {
                let mut v = track_json(t);
                v["liked"] = json!(self.liked.contains(&t.id));
                v["duration_secs"] = json!(self.track_secs(t));
                v
            }),
            "paused": self.paused,
            "loading_track": self.loading_track,
            "position_secs": self.position_secs,
            "volume": self.volume,
            "eq": {
                "enabled": self.eq_enabled,
                "preset": self.eq_preset,
                "preamp_db": self.eq_preamp,
            },
            "muted": self.muted,
            "volume_leveling": self.volume_leveling,
            "karaoke": {
                "enabled": self.karaoke,
                "vocals": self.karaoke_vocals,
                "state": self.karaoke_state_name(),
                "cpu": self.karaoke_cpu,
                "lead": self.karaoke_lead,
                "gpu_failed": self.karaoke_gpu_alert,
            },
            "log_volume": self.log_volume,
            "shuffle": self.queue.shuffle,
            "repeat": format!("{:?}", self.queue.repeat).to_ascii_lowercase(),
            "queue": {
                "index": self.queue.position(),
                "len": self.queue.len(),
                "autoplay_len": self.autoplay.len(),
            },
            "search": {
                "query": self.search_query,
                "searching": self.searching,
                "filter": self.search_filter.ctl_name(),
                "tracks": self.control_search_tracks().len(),
                "popup": self.suggest_open(),
                "suggestions": self.suggest.iter().map(|s| json!({
                    "text": s,
                    "history": self.history_tokens.contains_key(s),
                })).collect::<Vec<_>>(),
            },
            "panels": {
                "now_playing": self.drawer_open,
                "fullscreen": self.np_fullscreen,
                "np_tab": self.np_tabs.tab.name(),
                "library_pinned": self.sidebar_pinned,
                "library_open": self.sidebar_latched,
                "queue_pinned": self.right_pinned,
                "queue_open": self.right_latched,
            },
            "overlays": {
                "context_menu": self.context_menu,
                "new_playlist_dialog": self.new_playlist.is_some(),
                "delete_confirm": self.pending_playlist_delete,
                "rename_dialog": self.pending_playlist_rename,
                "save_to_playlist": self.save.open.is_some(),
            },
            "lyrics": {
                "romaji": self.lyrics_romaji,
                "romaji_setup": format!("{:?}", self.romaji_setup).to_ascii_lowercase(),
                "full_catalog_state": self.better_lyrics_full_state(),
                "translate": self.translate.on,
                "translate_lang": self.translate_lang(),
                "translate_default": self.translate.default_lang,
                "translating": self.translate.running,
                "translate_error": self.translate.failed.as_ref().map(|f| f.error.to_string()),
            },
            "report_plays": self.report_plays,
            "scrobbling": {
                "enabled": self.scrobble_enabled,
                "listenbrainz": self.listenbrainz_ready(),
                "listened_secs": self.scrobble_listened,
                "scrobbled": self.scrobble_sent,
            },
            "hide_explicit": self.hide_explicit,
            "downloads": {
                "songs": self.downloads.saved_ids().len(),
                "playlist": self.downloads.show_playlist,
                "videos": self.downloads.videos_on,
                "video_quality": self.download_quality(),
                "folder": self.downloads.dir.to_string_lossy(),
                "folder_available": self.downloads.available,
                "moving": self.downloads.is_moving(),
                "bytes": {
                    "songs": self.downloads.used().0,
                    "videos": self.downloads.used().1,
                    "lyrics": self.downloads.lyrics_bytes,
                },
                "collections": self.downloads.collections.iter().map(|c| json!({
                    "id": c.id, "title": c.title, "saved": self.control_saved(&c.id),
                })).collect::<Vec<_>>(),
            },
            "discord_presence": self.discord_presence,
            "autoplay": self.autoplay_enabled,
            "theme": self.control_theme(),
            "cast": self.control_cast_state(),
            "recognize": self.control_recognize_state(),
            "account": self.control_account(),
        });
        state["offline"] = json!(self.connection.offline);
        state["sync_queue"] = json!(self.cloud.on);
        #[cfg(feature = "innertube")]
        {
            state["queue_offer"] = json!(self.queue_offer_open());
        }
        state["keys"] = self.control_keys();
        state["video"] = json!({
            "available": self.current_video().is_some(),
            "id": self.current_video().map(|v| v.video_id.clone()),
            "showing": self.showing_video_face(),
            "ready": self.video.ready(),
            "fullscreen": self.video.fullscreen,
            "pip": self.video.pip.is_some(),
            "quality": self.video.quality(),
        });
        state["mini"] = json!({
            "open": self.mini.is_some(),
            "lyrics": self.mini.map_or(self.mini_lyrics_pref, |m| m.lyrics),
            "hovered": self.mini.is_some_and(|m| m.hovered),
            "position": self.mini_pos.map(|p| json!({"x": p.x, "y": p.y})),
        });
        state
    }

    /// Sign-in state: a saved session, the sign-in window, the helper.
    fn control_account(&self) -> Value {
        #[cfg(feature = "innertube")]
        {
            json!({
                "signed_in": self.cookie_logged_in || self.logged_in,
                "sign_in_window": self.sign_in_open,
                "sign_in_available": self.sign_in_helper.is_some(),
                "importing": self.import_active,
            })
        }
        #[cfg(not(feature = "innertube"))]
        {
            Value::Null
        }
    }

    fn control_cast_state(&self) -> Value {
        #[cfg(feature = "cast")]
        {
            self.control_cast()
        }
        #[cfg(not(feature = "cast"))]
        {
            Value::Null
        }
    }

    fn control_page(&self) -> Value {
        let tracks: Vec<Track> = match &self.route {
            Route::Search => self.control_search_tracks().to_vec(),
            Route::PlaylistDetail(id) => self
                .find_playlist(id)
                .map(|p| self.playlist_ordered_tracks(&p))
                .unwrap_or_default(),
            Route::RemotePlaylist(id) => self.remote_playlist_tracks(id),
            Route::Artist(id) | Route::ArtistSongs(id) => self.artist_display_tracks(id),
            Route::Album(id) => self.album_display_tracks(id),
            Route::History => self
                .history_rows(now_unix())
                .into_iter()
                .filter_map(|(_, id)| self.find_track(id))
                .take(self.history_limit)
                .collect(),
            Route::Library => self.library_page_tracks(),
            Route::Explore(target) => self.explore_tracks(target),
            Route::Home => self.home_feed_tracks(),
            _ => Vec::new(),
        };
        json!({ "route": route_word(&self.route), "tracks": tracks_json(&tracks) })
    }

    fn control_results(&self) -> Value {
        let r = &self.all_results;
        json!({
            "query": self.search_query,
            "searching": self.searching,
            "tracks": tracks_json(self.control_search_tracks()),
            "albums": r.albums.iter().chain(&self.results.albums).map(|a| json!({
                "id": a.id, "title": a.title, "artist": a.artist, "year": a.year,
            })).collect::<Vec<_>>(),
            "artists": r.artists.iter().chain(&self.results.artists).map(|a| json!({
                "id": a.id, "name": a.name,
            })).collect::<Vec<_>>(),
            "playlists": r.playlists.iter().chain(&self.results.playlists).map(|p| json!({
                "id": p.id, "title": p.title, "author": p.author,
            })).collect::<Vec<_>>(),
        })
    }

    fn control_playlists(&self) -> Value {
        let mut out = vec![json!({
            "id": Self::FAVORITES_ID,
            "title": "Favorites",
            "tracks": self.favorite_tracks().len(),
            "saved": self.control_saved(Self::FAVORITES_ID),
        })];
        if self.downloaded_listed() {
            out.push(json!({
                "id": Self::DOWNLOADED_ID,
                "title": Self::DOWNLOADED_TITLE,
                "tracks": self.downloads.saved_ids().len(),
            }));
        }
        out.extend(self.user_playlists.iter().map(|p| {
            json!({
                "id": p.id,
                "title": p.title,
                "tracks": p.tracks.len(),
                "sync": self.control_sync_word(&p.id),
                "saved": self.control_saved(&p.id),
            })
        }));
        Value::Array(out)
    }

    /// `true` saved on this device, `"3/10"` on its way, `false` not.
    fn control_saved(&self, id: &str) -> Value {
        use crate::downloads::SavedState;
        match self.downloads.state(id) {
            SavedState::No => json!(false),
            SavedState::Saving { done, total } => json!(format!("{done}/{total}")),
            SavedState::Saved => json!(true),
        }
    }

    /// `download` / `download remove`: a song id, `playlist:<id>` or
    /// `album:<id>`.
    fn control_download(&self, target: &str, save: bool) -> Message {
        use crate::DownloadMsg;
        match target.split_once(':') {
            Some(("playlist", id)) if save => Message::PlaylistMenu {
                id: id.to_string(),
                action: PlaylistMenuAction::Download,
            },
            Some(("playlist", id)) => {
                Message::Downloads(DownloadMsg::RemoveCollection(self.playlist_download_id(id)))
            }
            Some(("album", id)) if save => Message::AlbumMenu {
                album_id: id.to_string(),
                action: AlbumMenuAction::Download,
            },
            Some(("album", id)) => {
                Message::Downloads(DownloadMsg::RemoveCollection(self.album_download_id(id)))
            }
            _ if save => Message::Downloads(DownloadMsg::Song(target.to_string())),
            _ => Message::Downloads(DownloadMsg::RemoveSong(target.to_string())),
        }
    }

    /// `synced` / `uploading` / `local` (offline builds: always local).
    fn control_sync_word(&self, id: &str) -> &'static str {
        #[cfg(feature = "innertube")]
        {
            self.playlist_sync_state(id).map_or("local", |s| s.word())
        }
        #[cfg(not(feature = "innertube"))]
        {
            let _ = id;
            "local"
        }
    }

    /// `playlist-sync <id> upload|stop`: validated here so the caller
    /// gets an honest error instead of a silent no-op, then dispatched
    /// as the playlist menu's own messages.
    fn control_playlist_sync(
        &self,
        id: &str,
        action: PlaylistSyncArg,
    ) -> Result<Vec<Message>, String> {
        #[cfg(feature = "innertube")]
        {
            let id = yutu_core::canonical_playlist_id(id);
            let Some(state) = self.playlist_sync_state(&id) else {
                return Err(format!("no playlist `{id}` (see `playlists`)"));
            };
            match (action, state) {
                (PlaylistSyncArg::Upload, PlaylistSyncState::Local) => {
                    if !self.signed_in() {
                        return Err("sign in first (cookies) to upload playlists".into());
                    }
                    Ok(vec![Message::UploadPlaylist(id)])
                }
                (PlaylistSyncArg::Stop, PlaylistSyncState::Synced) => {
                    Ok(vec![Message::StopPlaylistSync(id)])
                }
                (_, state) => Err(format!("playlist `{id}` is {}", state.word())),
            }
        }
        #[cfg(not(feature = "innertube"))]
        {
            let _ = (id, action);
            Err("playlist sync needs the online build".into())
        }
    }

    fn control_queue(&self) -> Value {
        json!({
            "index": self.queue.position(),
            "items": tracks_json(self.queue.items()),
            "autoplay": tracks_json(&self.autoplay),
        })
    }

    /// Short post-action summary so callers see the effect at once.
    fn control_summary(&self) -> Value {
        json!({
            "route": route_word(&self.route),
            "busy": self.control_busy(),
            "now_playing": self.queue.current().map(track_json),
            "paused": self.paused,
            "status": self.status,
            "settings_open": self.settings.open,
            "account_menu": self.account.menu_open,
        })
    }

    /// The main window (the latest window when windowless tests or an
    /// early boot have not recorded it).
    fn control_main_window(&self) -> iced::Task<Option<iced::window::Id>> {
        match self.main_window {
            Some(id) => iced::Task::done(Some(id)),
            // The mini player closed it: never fall back to the mini.
            None if self.main_closed => iced::Task::done(None),
            None => iced::window::latest(),
        }
    }

    /// Run UI messages in order, then reply with the summary.
    fn control_run(&mut self, msgs: Vec<Message>, reply: &ReplySlot) -> iced::Task<Message> {
        let tasks: Vec<_> = msgs.into_iter().map(|m| self.update(m)).collect();
        reply.ok(self.control_summary());
        iced::Task::batch(tasks)
    }

    pub(crate) fn control_nav(&mut self, page: &str) -> Result<Vec<Message>, String> {
        let (kind, id) = match page.split_once(':') {
            Some((k, id)) if !id.is_empty() => (k, Some(id.to_string())),
            _ => (page, None),
        };
        Ok(match (kind, id) {
            ("home", None) => vec![Message::Navigate(Route::Home)],
            ("search", None) => vec![Message::Navigate(Route::Search)],
            ("history", None) => vec![Message::Navigate(Route::History)],
            ("library", None) => vec![Message::Navigate(Route::Library)],
            ("discovery", None) => vec![Message::Navigate(Route::Discovery)],
            #[cfg(feature = "innertube")]
            ("explore", None) => vec![Message::Navigate(Route::Explore(Default::default()))],
            #[cfg(feature = "innertube")]
            ("explore", Some(rest)) => {
                let (id, params) = match rest.split_once(':') {
                    Some((id, p)) => (id, Some(p.to_string())),
                    None => (rest.as_str(), None),
                };
                let target = yutu_core::ExploreTarget::new(id, params)
                    .ok_or_else(|| format!("unknown explore page `{id}`"))?;
                vec![Message::Navigate(Route::Explore(target))]
            }
            ("settings", None) => vec![Message::Settings(SettingsMsg::Open(None))],
            ("back", None) => vec![Message::NavBack],
            ("forward", None) => vec![Message::NavForward],
            ("reload", None) => vec![Message::ReloadPage],
            ("artist", Some(id)) => vec![Message::OpenArtist(id)],
            ("artist-more", Some(rest)) => {
                let (channel, shelf) = rest
                    .rsplit_once(':')
                    .and_then(|(c, n)| Some((c.to_string(), n.parse::<usize>().ok()?)))
                    .ok_or_else(|| "usage: nav artist-more:<channel>:<shelf>".to_string())?;
                vec![Message::OpenArtistShelfMore { channel, shelf }]
            }
            ("artist-songs", Some(id)) => vec![Message::OpenArtistSongs(id)],
            ("album", Some(id)) => vec![Message::OpenAlbum(id)],
            ("playlist", Some(id)) => {
                if self.find_playlist(&id).is_some() {
                    vec![Message::OpenPlaylist(id)]
                } else {
                    vec![Message::OpenSearchPlaylist(id)]
                }
            }
            ("remote-playlist", Some(id)) => vec![Message::OpenSearchPlaylist(id)],
            ("lyrics", Some(id)) => vec![Message::OpenLyrics(id)],
            _ => return Err(format!("unknown page `{page}`")),
        })
    }

    /// Every shortcut action: its label, keys and default keys
    /// (`keys`, and the `keys` block of `state`).
    pub(crate) fn control_keys(&self) -> Value {
        use crate::keybinds::KeyAction;
        let words = |chords: &[Option<crate::keybinds::Chord>]| -> Vec<String> {
            chords.iter().flatten().map(|c| c.word()).collect()
        };
        let defaults = crate::keybinds::Keymap::default();
        json!({
            "hints": self.key_hints,
            "recording": self.settings.recording.map(|(a, slot)| json!({
                "action": a.word(),
                "slot": slot,
            })),
            "actions": KeyAction::ALL.iter().map(|a| json!({
                "action": a.word(),
                "label": a.label(self.language),
                "keys": words(self.keymap.get(*a)),
                "labels": self.keymap.get(*a).iter().flatten().map(|c| c.label()).collect::<Vec<_>>(),
                "default": words(defaults.get(*a)),
                "changed": !self.keymap.is_default(*a),
            })).collect::<Vec<_>>(),
        })
    }

    /// Theme picks, the active theme and the catalog (`theme list`,
    /// and the `theme` block of `state`).
    pub(crate) fn control_theme(&self) -> Value {
        let active = self.active_theme();
        json!({
            "pick": self.theme_pick,
            "active": active.id,
            "light": self.theme_light,
            "dark": self.theme_dark,
            "system_light": self.system_light,
            "accent_from_art": self.accent_from_art_on(),
            "backdrop": self.window_backdrop.key(),
            "backdrop_live": self.backdrop_live,
            "art_accent": self.art_accent.map(|c| c.to_hex()),
            "skin": active.skin,
            "classic": self.classic_active(),
            "skin_scale": self.skin_scale,
            "skin_eq": self.skin_eq,
            "skin_pl": self.skin_pl,
            "folder": themes_dir(&self.library_path).to_string_lossy(),
            "themes": self.themes.iter().map(|t| json!({
                "id": t.id,
                "name": t.name,
                "base": t.base.key(),
                "builtin": is_builtin(&t.id),
                "accent": t.palette.accent.to_hex(),
                "skin": t.skin,
                "warnings": t.warnings,
            })).collect::<Vec<_>>(),
            "failures": self.theme_failures.iter().map(|f| json!({
                "file": f.file,
                "reason": f.reason,
            })).collect::<Vec<_>>(),
        })
    }

    /// Execute one control command (see `yutu_core::control::HELP`).
    pub(crate) fn control(&mut self, call: ControlCall) -> iced::Task<Message> {
        let ControlCall { command, reply } = call;
        let msgs: Vec<Message> = match command {
            Command::Ping => {
                reply.ok(json!({
                    "app": "yutu-mux",
                    "version": env!("CARGO_PKG_VERSION"),
                    "route": route_word(&self.route),
                }));
                return iced::Task::none();
            }
            Command::State => {
                reply.ok(self.control_state());
                return iced::Task::none();
            }
            Command::Queue => {
                reply.ok(self.control_queue());
                return iced::Task::none();
            }
            Command::Results => {
                reply.ok(self.control_results());
                return iced::Task::none();
            }
            Command::Playlists => {
                reply.ok(self.control_playlists());
                return iced::Task::none();
            }
            Command::Page => {
                reply.ok(self.control_page());
                return iced::Task::none();
            }
            // Typing then Enter: lands on the Search page like the header box.
            Command::Search(q) => vec![Message::SearchChanged(q), Message::SearchStay],
            Command::Play(id) => vec![Message::PlayNow(id)],
            Command::PlayResult(n) => match self.control_search_tracks().get(n) {
                Some(t) => vec![Message::PlayNow(t.id.clone())],
                None => {
                    reply.err(format!(
                        "no search result {n} ({} results)",
                        self.control_search_tracks().len()
                    ));
                    return iced::Task::none();
                }
            },
            Command::PlayPlaylist(id) => {
                if self.find_playlist(&id).is_some() {
                    vec![Message::PlayPlaylist(id)]
                } else {
                    vec![Message::PlaySearchPlaylist(id)]
                }
            }
            Command::QueuePlaylist(id, next) => vec![Message::PlaylistMenu {
                id,
                action: if next {
                    PlaylistMenuAction::Next
                } else {
                    PlaylistMenuAction::Queue
                },
            }],
            Command::Radio(id) => vec![Message::StartRadio(id)],
            Command::Pause => {
                if self.paused {
                    vec![]
                } else {
                    vec![Message::Pause]
                }
            }
            Command::Resume => {
                if self.paused || self.restored_pending {
                    vec![Message::TogglePause]
                } else {
                    vec![]
                }
            }
            Command::Toggle => vec![Message::TogglePause],
            Command::Stop => vec![Message::Stop],
            Command::Next => vec![Message::Next],
            Command::Prev => vec![Message::Prev],
            Command::Seek(s) => vec![Message::SeekTo(s as f32)],
            Command::Volume(v) => vec![Message::SetVolume(v)],
            Command::Mute => vec![Message::ToggleMute],
            Command::Level(want) => vec![Message::VolumeLevelingToggled(
                want.unwrap_or(!self.volume_leveling),
            )],
            Command::Karaoke(want) => {
                vec![Message::KaraokeToggled(want.unwrap_or(!self.karaoke))]
            }
            Command::KaraokeVocals(v) => vec![Message::SetKaraokeVocals(v)],
            Command::KaraokeLead(want) => vec![Message::KaraokeLeadToggled(
                want.unwrap_or(!self.karaoke_lead),
            )],
            Command::KaraokeCpu(want) => vec![Message::KaraokeCpuToggled(
                want.unwrap_or(!self.karaoke_cpu),
            )],
            Command::LogVolume(want) => {
                vec![Message::SetLogVolume(want.unwrap_or(!self.log_volume))]
            }
            Command::Shuffle(want) => {
                if want.is_some_and(|w| w == self.queue.shuffle) {
                    vec![]
                } else {
                    vec![Message::ToggleShuffle]
                }
            }
            Command::Repeat(None) => vec![Message::CycleRepeat],
            Command::Repeat(Some(want)) => {
                let target = match want {
                    RepeatArg::Off => yutu_player::RepeatMode::Off,
                    RepeatArg::All => yutu_player::RepeatMode::All,
                    RepeatArg::One => yutu_player::RepeatMode::One,
                };
                // Cycle order is Off -> All -> One -> Off: at most two
                // steps away from any mode.
                let next = |m| match m {
                    yutu_player::RepeatMode::Off => yutu_player::RepeatMode::All,
                    yutu_player::RepeatMode::All => yutu_player::RepeatMode::One,
                    yutu_player::RepeatMode::One => yutu_player::RepeatMode::Off,
                };
                let mut msgs = Vec::new();
                let mut probe = self.queue.repeat;
                while probe != target {
                    probe = next(probe);
                    msgs.push(Message::CycleRepeat);
                }
                msgs
            }
            Command::Enqueue(id) => vec![Message::QueueTrack(id)],
            Command::PlayNext(id) => vec![Message::PlayNext(id)],
            Command::Jump(i) => {
                if i >= self.queue.len() {
                    reply.err(format!("no queue index {i} ({} items)", self.queue.len()));
                    return iced::Task::none();
                }
                vec![Message::QueueJump(i)]
            }
            Command::Remove(id) => vec![Message::RemoveFromQueue(id)],
            Command::ToAutoplay(id) => vec![Message::MoveToAutoplay(id)],
            Command::ClearQueue => vec![Message::QueueClear],
            Command::SaveQueue(title) => vec![match title {
                Some(t) => Message::SaveQueueAsPlaylist(t),
                None => Message::OpenSaveQueue,
            }],
            Command::Like(id) => match id.or_else(|| self.queue.current().map(|t| t.id.clone())) {
                Some(id) => vec![Message::Like(id)],
                None => {
                    reply.err("nothing is playing; pass a track id");
                    return iced::Task::none();
                }
            },
            Command::Link(id) => {
                let Some(id) = id.or_else(|| self.queue.current().map(|t| t.id.clone())) else {
                    reply.err("nothing is playing; pass a track id");
                    return iced::Task::none();
                };
                match yutu_core::share::song_link(&id) {
                    Some(url) => vec![Message::CopyLink(url)],
                    None => {
                        reply.err(format!("`{id}` is not a YouTube video id"));
                        return iced::Task::none();
                    }
                }
            }
            Command::SearchHistory(None) => {
                if !self.signed_in() {
                    reply.err("search history needs a signed-in session");
                    return iced::Task::none();
                }
                // Empty box, focused: recent searches, like a click in it.
                vec![
                    Message::HomeSearchChanged(String::new()),
                    Message::FocusSearch,
                ]
            }
            Command::SearchHistory(Some(query)) => {
                if !self.history_tokens.contains_key(&query) {
                    reply.err(format!(
                        "`{query}` is not a search history row on screen (try `search-history`)"
                    ));
                    return iced::Task::none();
                }
                vec![Message::RemoveSearchHistory(query)]
            }
            Command::Subscribe(channel, want) => {
                let now = self
                    .artist_pages
                    .get(&channel)
                    .and_then(|p| p.actions.subscribed);
                match now {
                    _ if !self.signed_in() => {
                        reply.err("subscribing needs a signed-in session");
                        return iced::Task::none();
                    }
                    None => {
                        reply.err(format!(
                            "open the artist page first (`nav artist:{channel}`)"
                        ));
                        return iced::Task::none();
                    }
                    Some(now) if want == Some(now) => vec![],
                    Some(_) => vec![Message::ToggleArtistSubscribe(channel)],
                }
            }
            Command::HideArtist(channel, want) => {
                let now = self
                    .artist_pages
                    .get(&channel)
                    .and_then(|p| p.actions.recs.as_ref())
                    .map(|r| r.hidden);
                match now {
                    _ if !self.signed_in() => {
                        reply.err("hiding an artist needs a signed-in session");
                        return iced::Task::none();
                    }
                    None => {
                        reply.err(format!(
                            "open the artist page first (`nav artist:{channel}`)"
                        ));
                        return iced::Task::none();
                    }
                    Some(now) if want == Some(now) => vec![],
                    Some(_) => vec![Message::ToggleArtistRecs(channel)],
                }
            }
            Command::Nav(page) => match self.control_nav(&page) {
                Ok(m) => m,
                Err(e) => {
                    reply.err(e);
                    return iced::Task::none();
                }
            },
            Command::NowPlaying(want) => {
                if want.is_some_and(|w| w == self.drawer_open) {
                    vec![]
                } else {
                    vec![Message::ToggleDrawer]
                }
            }
            Command::Fullscreen(want) => {
                if want.is_some_and(|w| w == self.np_fullscreen) {
                    vec![]
                } else {
                    vec![Message::ToggleNpFullscreen]
                }
            }
            Command::Library(want) => {
                let narrow = self.layout() == LayoutMode::Narrow;
                let open = if narrow {
                    self.sidebar_latched
                } else {
                    self.sidebar_pinned
                };
                if want.is_some_and(|w| w == open) {
                    vec![]
                } else if narrow {
                    vec![Message::ToggleLibraryDrawer]
                } else {
                    vec![Message::ToggleSidebarPin]
                }
            }
            Command::QueuePanel(want) => {
                let narrow = self.layout() == LayoutMode::Narrow;
                let open = if narrow {
                    self.right_latched
                } else {
                    self.right_pinned
                };
                if want.is_some_and(|w| w == open) {
                    vec![]
                } else if narrow {
                    vec![Message::ToggleQueueDrawer]
                } else {
                    vec![Message::ToggleRightPin]
                }
            }
            Command::Escape => vec![Message::CloseContext],
            Command::Resize(w, h) => {
                let size = iced::Size::new(w.max(MIN_WINDOW_W), h.max(MIN_WINDOW_H));
                // Hyprland owns tiled sizes: resize through the
                // compositor (floating windows only, it says so).
                #[cfg(target_os = "linux")]
                if yutu_desktop::hyprland::available() {
                    let (w, h) = (size.width.round() as u32, size.height.round() as u32);
                    return control_blocking(reply, move || {
                        yutu_desktop::hyprland::resize(w, h).map(|win| {
                            json!({
                                "width": win.size.0,
                                "height": win.size.1,
                                "floating": win.floating,
                            })
                        })
                    });
                }
                reply.ok(json!({ "width": size.width, "height": size.height }));
                // The main window, never the mini player (the latest
                // window once it is open).
                return self.control_main_window().then(move |id| match id {
                    Some(id) => iced::window::resize(id, size),
                    None => iced::Task::none(),
                });
            }
            Command::Float(want) => {
                #[cfg(target_os = "linux")]
                if yutu_desktop::hyprland::available() {
                    return control_blocking(reply, move || {
                        yutu_desktop::hyprland::set_floating(want)
                            .map(|floating| json!({ "floating": floating }))
                    });
                }
                let _ = want;
                reply.err("float needs a Hyprland session");
                return iced::Task::none();
            }
            Command::SignIn(library) => {
                #[cfg(feature = "innertube")]
                {
                    let refused = if self.cookie_logged_in {
                        Some("already signed in")
                    } else if self.sign_in_helper.is_none() {
                        Some("the sign-in window (yutu-mux-login) is not installed")
                    } else if self.pipeline_busy() {
                        Some("a sign-in or import is already running")
                    } else {
                        None
                    };
                    if let Some(why) = refused {
                        reply.err(why);
                        return iced::Task::none();
                    }
                    // Over a local library SignInWithGoogle arms the
                    // library choice; a given choice answers it at once
                    // (with nothing local it is ignored: the window is
                    // already open).
                    let mut msgs = vec![Message::SignInWithGoogle];
                    if let Some(library) = library {
                        msgs.push(Message::ImportChoice(match library {
                            yutu_core::control::SignInLibrary::Keep => ImportChoice::KeepPlaylists,
                            yutu_core::control::SignInLibrary::Fresh => ImportChoice::StartFresh,
                        }));
                    }
                    msgs
                }
                #[cfg(not(feature = "innertube"))]
                {
                    let _ = library;
                    reply.err("sign-in needs the innertube feature");
                    return iced::Task::none();
                }
            }
            Command::Quit => {
                // Same savers a manual quit relies on; a failed save
                // keeps the app open instead of losing the session.
                if !(self.persist_eq() && self.persist_queue()) {
                    reply.err("session save failed; the app stays open");
                    return iced::Task::none();
                }
                reply.ok(json!({ "quitting": true }));
                #[cfg(unix)]
                let _ = std::fs::remove_file(yutu_core::control::socket_path());
                #[cfg(feature = "cast")]
                self.close_cast_for_exit();
                // Keep the mini player's spot for the next launch, then a
                // short grace so the reply line reaches the client.
                return self.close_mini_player().chain(
                    iced::Task::future(tokio::time::sleep(std::time::Duration::from_millis(200)))
                        .then(|_| iced::exit()),
                );
            }
            Command::PlaylistSync(id, action) => match self.control_playlist_sync(&id, action) {
                Ok(m) => m,
                Err(e) => {
                    reply.err(e);
                    return iced::Task::none();
                }
            },
            Command::Cast(arg) => {
                #[cfg(feature = "cast")]
                {
                    use crate::cast::CastMsg;
                    match arg {
                        CastArg::Show => {
                            reply.ok(self.control_cast());
                            return iced::Task::none();
                        }
                        CastArg::Scan => vec![Message::Cast(CastMsg::Scan)],
                        CastArg::Off => vec![Message::Cast(CastMsg::Stop)],
                        CastArg::To(name) => match self.cast_find(&name) {
                            Some(id) => vec![Message::Cast(CastMsg::Connect(id))],
                            None => {
                                reply.err(format!(
                                    "no speaker `{name}` in the last scan (run `cast scan`, then `cast`)"
                                ));
                                return iced::Task::none();
                            }
                        },
                    }
                }
                #[cfg(not(feature = "cast"))]
                {
                    let _ = arg;
                    reply.err("this build has no cast support");
                    return iced::Task::none();
                }
            }
            Command::Recognize(arg) => {
                #[cfg(feature = "recognize")]
                {
                    use crate::recognize::RecognizeMsg;
                    use yutu_player::capture::CaptureSource;
                    match arg {
                        RecognizeArg::Show => {
                            reply.ok(self.control_recognize());
                            return iced::Task::none();
                        }
                        RecognizeArg::Listen(source) => {
                            let mut msgs = Vec::new();
                            if let Some(s) = source.and_then(CaptureSource::parse) {
                                msgs.push(Message::Recognize(RecognizeMsg::SetSource(s)));
                            }
                            msgs.push(Message::Recognize(RecognizeMsg::Open));
                            msgs
                        }
                        RecognizeArg::Stop => vec![Message::Recognize(RecognizeMsg::Stop)],
                    }
                }
                #[cfg(not(feature = "recognize"))]
                {
                    let _ = arg;
                    reply.err("this build has no recognize support");
                    return iced::Task::none();
                }
            }
            Command::LyricsRomaji(want) => {
                vec![Message::SetLyricsRomaji(
                    want.unwrap_or(!self.lyrics_romaji),
                )]
            }
            Command::LyricsTranslate(want) => {
                use crate::lyrics_translate::TranslateMsg;
                vec![Message::Translate(TranslateMsg::SetOn(
                    want.unwrap_or(!self.translate.on),
                ))]
            }
            Command::LyricsTranslateLang(code) => {
                use crate::lyrics_translate::TranslateMsg;
                vec![Message::Translate(TranslateMsg::SetLanguage(code))]
            }
            Command::LyricsFollow => vec![Message::LyricsResumeFollow],
            Command::LyricsSize(step) => {
                vec![Message::NpTabs(crate::np_tabs::NpTabsMsg::LyricsSize(step))]
            }
            Command::NpTab(name) => match crate::np_tabs::NpTab::from_name(&name) {
                Some(tab) => vec![Message::NpTabs(crate::np_tabs::NpTabsMsg::Select(tab))],
                None => {
                    reply.err(format!("unknown tab `{name}`"));
                    return iced::Task::none();
                }
            },
            Command::Strip(next, index) => {
                let id = self.page_strip_id(index);
                match id.filter(|id| self.strips.contains_key(id)) {
                    Some(id) => vec![Message::StripPage { id, next }],
                    None => {
                        reply.err(format!("no scrolling shelf {index} on screen"));
                        return iced::Task::none();
                    }
                }
            }
            Command::SaveTo(arg) => {
                use crate::save_to_playlist::{SaveMsg, SaveTarget};
                let add = matches!(arg, SaveToArg::Add(_));
                match arg {
                    SaveToArg::Show => {
                        reply.ok(self.control_save());
                        return iced::Task::none();
                    }
                    SaveToArg::Close => vec![Message::Save(SaveMsg::Close)],
                    SaveToArg::Song(Some(id)) => {
                        vec![Message::Save(SaveMsg::Open(SaveTarget::Song(id)))]
                    }
                    SaveToArg::Song(None) => match self.queue.current() {
                        Some(t) => {
                            vec![Message::Save(SaveMsg::Open(SaveTarget::Song(t.id.clone())))]
                        }
                        None => {
                            reply.err("nothing is playing (pass a song id)");
                            return iced::Task::none();
                        }
                    },
                    SaveToArg::Album(id) => {
                        vec![Message::Save(SaveMsg::Open(SaveTarget::Album(id)))]
                    }
                    SaveToArg::Playlist(id) => {
                        vec![Message::Save(SaveMsg::Open(SaveTarget::Playlist(id)))]
                    }
                    SaveToArg::New(title) => {
                        if self.save.open.is_none() {
                            reply.err("the Add to playlist dialog is not open");
                            return iced::Task::none();
                        }
                        vec![Message::Save(SaveMsg::Create(title))]
                    }
                    SaveToArg::Filter(text) => {
                        if self.save.open.is_none() {
                            reply.err("the Add to playlist dialog is not open");
                            return iced::Task::none();
                        }
                        vec![Message::Save(SaveMsg::Filter(text))]
                    }
                    SaveToArg::Add(pl) | SaveToArg::Remove(pl) => {
                        match self.control_save_press(&pl, add) {
                            Ok(msg) => vec![msg],
                            Err(e) => {
                                reply.err(e);
                                return iced::Task::none();
                            }
                        }
                    }
                }
            }
            Command::Info(arg) => {
                use crate::info::{InfoMsg, InfoTarget};
                let target = match arg {
                    InfoArg::Show => {
                        reply.ok(self.control_info());
                        return iced::Task::none();
                    }
                    InfoArg::Close => None,
                    InfoArg::Song(Some(id)) => Some(InfoTarget::Song(id)),
                    InfoArg::Song(None) => match self.queue.current() {
                        Some(t) => Some(InfoTarget::Song(t.id.clone())),
                        None => {
                            reply.err("nothing is playing (pass a song id)");
                            return iced::Task::none();
                        }
                    },
                    InfoArg::Album(id) => Some(InfoTarget::Album(id)),
                    InfoArg::Artist(id) => Some(InfoTarget::Artist(id)),
                };
                match target {
                    Some(t) => vec![Message::Info(InfoMsg::Open(t))],
                    None => vec![Message::Info(InfoMsg::Close)],
                }
            }
            Command::Home(HomeArg::Reload) => vec![Message::ReloadHome],
            Command::Home(HomeArg::Chip(None)) => vec![Message::HomeChip(None)],
            Command::Home(HomeArg::Chip(Some(name))) => {
                let Some(chip) = self
                    .home_feed
                    .page
                    .chips
                    .iter()
                    .find(|c| c.title.eq_ignore_ascii_case(&name))
                else {
                    reply.err(format!("no home chip named `{name}`"));
                    return iced::Task::none();
                };
                // Already on: keep it (`HomeChip` would toggle it off).
                if self.home_feed.chip.as_deref() == Some(chip.params.as_str()) {
                    vec![Message::ReloadHome]
                } else {
                    vec![Message::HomeChip(Some(chip.params.clone()))]
                }
            }
            #[cfg(feature = "innertube")]
            Command::QueueOffer(go) => vec![Message::CloudQueue(
                crate::cloud_queue::CloudQueueMsg::Answer(go),
            )],
            #[cfg(not(feature = "innertube"))]
            Command::QueueOffer(_) => Vec::new(),
            Command::SyncQueue(want) => {
                vec![Message::SetSyncQueue(want.unwrap_or(!self.cloud.on))]
            }
            Command::ReportPlays(want) => {
                vec![Message::SetReportPlays(want.unwrap_or(!self.report_plays))]
            }
            Command::SearchFilter(name) => {
                const ALL: [SearchFilter; 7] = [
                    SearchFilter::All,
                    SearchFilter::Songs,
                    SearchFilter::Videos,
                    SearchFilter::Albums,
                    SearchFilter::Artists,
                    SearchFilter::Playlists,
                    SearchFilter::FeaturedPlaylists,
                ];
                match ALL.into_iter().find(|f| f.ctl_name() == name) {
                    Some(f) => vec![Message::SetSearchFilter(f)],
                    None => {
                        reply.err(format!("unknown search filter `{name}`"));
                        return iced::Task::none();
                    }
                }
            }
            Command::Autoplay(want) => {
                vec![Message::SetAutoplay(want.unwrap_or(!self.autoplay_enabled))]
            }
            Command::Settings(arg) => match arg {
                SettingsArg::Open(None) => vec![Message::Settings(SettingsMsg::Open(None))],
                SettingsArg::Open(Some(word)) => match SettingsSection::parse(&word) {
                    Some(s) => vec![Message::Settings(SettingsMsg::Open(Some(s)))],
                    None => {
                        let words: Vec<&str> =
                            SettingsSection::ALL.iter().map(|s| s.word()).collect();
                        reply.err(format!(
                            "unknown settings section `{word}` ({})",
                            words.join("|")
                        ));
                        return iced::Task::none();
                    }
                },
                SettingsArg::Search(query) => vec![
                    Message::Settings(SettingsMsg::Open(None)),
                    Message::Settings(SettingsMsg::Query(query)),
                ],
                SettingsArg::Close => vec![Message::Settings(SettingsMsg::Close)],
            },
            Command::Keys(arg) => {
                use crate::keybinds::{Chord, KeyAction, KeybindMsg, SLOTS};
                let action = |word: &str| {
                    KeyAction::parse(word).ok_or_else(|| {
                        let words: Vec<&str> = KeyAction::ALL.iter().map(|a| a.word()).collect();
                        format!("unknown action `{word}` ({})", words.join("|"))
                    })
                };
                let msgs = match arg {
                    KeysArg::List => {
                        reply.ok(self.control_keys());
                        return iced::Task::none();
                    }
                    KeysArg::Set(word, keys) => action(&word).and_then(|a| {
                        if keys.len() > SLOTS {
                            return Err(format!("at most {SLOTS} keys per action"));
                        }
                        let mut chords = [None; SLOTS];
                        for (slot, k) in keys.iter().enumerate() {
                            chords[slot] =
                                Some(Chord::parse(k).ok_or_else(|| {
                                    format!("`{k}` is not a key this app can bind")
                                })?);
                        }
                        Ok(vec![Message::Keybinds(KeybindMsg::Set(a, chords))])
                    }),
                    KeysArg::Hints(want) => Ok(vec![Message::Keybinds(KeybindMsg::Hints(
                        want.unwrap_or(!self.key_hints),
                    ))]),
                    KeysArg::Reset(None) => Ok(vec![Message::Keybinds(KeybindMsg::ResetAll)]),
                    KeysArg::Reset(Some(word)) => {
                        action(&word).map(|a| vec![Message::Keybinds(KeybindMsg::Reset(a))])
                    }
                    KeysArg::Press(word) => {
                        action(&word).map(|a| vec![Message::Keybinds(KeybindMsg::Run(a))])
                    }
                    KeysArg::Record(word, slot) => action(&word).and_then(|a| {
                        if slot >= SLOTS {
                            return Err(format!("slot must be below {SLOTS}"));
                        }
                        let mut msgs = vec![Message::Settings(SettingsMsg::Open(Some(
                            SettingsSection::Shortcuts,
                        )))];
                        if self.settings.recording != Some((a, slot)) {
                            msgs.push(Message::Keybinds(KeybindMsg::Record(a, slot)));
                        }
                        Ok(msgs)
                    }),
                };
                match msgs {
                    Ok(msgs) => msgs,
                    Err(e) => {
                        reply.err(e);
                        return iced::Task::none();
                    }
                }
            }
            Command::AccountMenu(want) => vec![Message::Account(AccountMsg::Menu(want))],
            Command::Scrobble(want) => {
                vec![Message::ScrobbleToggled(
                    want.unwrap_or(!self.scrobble_enabled),
                )]
            }
            Command::HideExplicit(want) => {
                vec![Message::SetHideExplicit(
                    want.unwrap_or(!self.hide_explicit),
                )]
            }
            Command::Download(target) => {
                let target = target.or_else(|| self.queue.current().map(|t| t.id.clone()));
                match target {
                    Some(t) => vec![self.control_download(&t, true)],
                    None => {
                        reply.err("nothing is playing; pass a track id");
                        return iced::Task::none();
                    }
                }
            }
            Command::RemoveDownload(target) => vec![self.control_download(&target, false)],
            Command::DownloadsPlaylist(want) => {
                vec![Message::Downloads(crate::DownloadMsg::ShowPlaylist(
                    want.unwrap_or(!self.downloads.show_playlist),
                ))]
            }
            Command::DownloadVideos(want) => vec![Message::Downloads(crate::DownloadMsg::Videos(
                want.unwrap_or(!self.downloads.videos_on),
            ))],
            Command::DownloadQuality(h) => {
                vec![Message::Downloads(crate::DownloadMsg::VideoQuality(h))]
            }
            Command::DownloadFolder(to) => vec![Message::Downloads(match to.as_deref() {
                None => crate::DownloadMsg::OpenFolder,
                Some("default") => crate::DownloadMsg::ResetFolder,
                Some(path) if std::path::Path::new(path).is_absolute() => {
                    crate::DownloadMsg::FolderPicked(Some(path.into()))
                }
                Some(_) => {
                    reply.err("pass a full path");
                    return iced::Task::none();
                }
            })],
            Command::ClearDownloads { videos } => {
                vec![Message::Downloads(crate::DownloadMsg::RemoveAll(
                    if videos {
                        crate::DownloadGroup::Videos
                    } else {
                        crate::DownloadGroup::Everything
                    },
                ))]
            }
            Command::Discord(want) => {
                vec![Message::SetDiscordPresence(
                    want.unwrap_or(!self.discord_presence),
                )]
            }
            Command::EqPreamp(db) => vec![Message::SetEqPreamp(db)],
            Command::Theme(arg) => match arg {
                ThemeArg::List => {
                    reply.ok(self.control_theme());
                    return iced::Task::none();
                }
                ThemeArg::Set(id) => {
                    let id = if id.eq_ignore_ascii_case(THEME_SYSTEM) {
                        THEME_SYSTEM.to_string()
                    } else if self.themes.iter().any(|t| t.id == id) {
                        id
                    } else {
                        reply.err(format!("unknown theme `{id}` (see `theme list`)"));
                        return iced::Task::none();
                    };
                    vec![Message::ThemeSelected(id)]
                }
                ThemeArg::Reload => vec![Message::ReloadThemes],
                ThemeArg::Import(path) => {
                    vec![Message::ThemeImportPicked(Some(path.into()))]
                }
                ThemeArg::Store(None) => {
                    // The first call asks for the list; call again.
                    let task = if self.theme_store.themes.is_empty() {
                        self.store_theme_update(crate::StoreThemeMsg::Fetch)
                    } else {
                        iced::Task::none()
                    };
                    reply.ok(self.control_theme_store());
                    return task;
                }
                ThemeArg::Store(Some(id)) => {
                    vec![Message::StoreTheme(crate::StoreThemeMsg::Import(id))]
                }
                ThemeArg::Skins(query) => {
                    // Like the store: ask, then call again.
                    let task = self.control_find_skins(&query);
                    reply.ok(self.control_theme_skins());
                    return task;
                }
                ThemeArg::Skin(id) => match self.museum_skin(&id) {
                    Some(skin) => {
                        vec![Message::ThemeGrid(crate::ThemeGridMsg::ImportSkin(skin))]
                    }
                    None => {
                        reply.err(format!("unknown skin `{id}` (see `theme skins`)"));
                        return iced::Task::none();
                    }
                },
                ThemeArg::AccentFromArt(want) => vec![Message::AccentFromArtToggled(
                    want.unwrap_or(!self.accent_from_art_on()),
                )],
                ThemeArg::SkinSize(k) => vec![Message::SkinScaleSelected(k)],
                ThemeArg::Backdrop(pick) => vec![Message::WindowBackdropSelected(pick)],
            },
            Command::Show => vec![Message::ShowMainWindow],
            Command::Mini(arg) => match arg {
                MiniArg::Toggle => vec![Message::ToggleMiniPlayer],
                MiniArg::Open => vec![Message::OpenMiniPlayer],
                MiniArg::Close => vec![Message::MiniClose],
                MiniArg::Restore => vec![Message::MiniRestore],
                MiniArg::Lyrics(want) => match self.mini {
                    None => {
                        reply.err("the mini player is closed (`mini open` first)");
                        return iced::Task::none();
                    }
                    Some(m) if want.is_some_and(|w| w == m.lyrics) => vec![],
                    Some(_) => vec![Message::MiniToggleLyrics],
                },
                MiniArg::Screenshot(path) => {
                    let Some(mini) = self.mini else {
                        reply.err("the mini player is closed (`mini open` first)");
                        return iced::Task::none();
                    };
                    let path = path.unwrap_or_else(yutu_core::control::default_screenshot_path);
                    return control_screenshot(Some(mini.id), path, reply);
                }
            },
            Command::Video(arg) => {
                use crate::video_view::VideoMsg;
                if self.current_video().is_none()
                    && !matches!(
                        arg,
                        VideoArg::Fullscreen(Some(false))
                            | VideoArg::Pip(Some(false))
                            | VideoArg::Quality(_)
                    )
                {
                    reply.err("this song has no video (open Now Playing to look one up)");
                    return iced::Task::none();
                }
                match arg {
                    VideoArg::Show(want) => vec![Message::Video(VideoMsg::Show(
                        want.unwrap_or(!self.showing_video_face()),
                    ))],
                    VideoArg::Fullscreen(want) => vec![Message::Video(VideoMsg::Fullscreen(
                        want.unwrap_or(!self.video.fullscreen),
                    ))],
                    VideoArg::Pip(want) => vec![Message::Video(VideoMsg::Pip(
                        want.unwrap_or(self.video.pip.is_none()),
                    ))],
                    VideoArg::Quality(h) => vec![Message::Video(VideoMsg::Quality(h))],
                }
            }
            Command::Screenshot(path) => {
                let path = path.unwrap_or_else(yutu_core::control::default_screenshot_path);
                return self
                    .control_main_window()
                    .then(move |id| control_screenshot(id, path.clone(), reply.clone()));
            }
        };
        self.control_run(msgs, &reply)
    }
}

/// Capture one window to a PNG and reply with the saved file.
fn control_screenshot(
    id: Option<iced::window::Id>,
    path: std::path::PathBuf,
    reply: ReplySlot,
) -> iced::Task<Message> {
    match id {
        Some(id) => iced::window::screenshot(id).map(move |shot| {
            reply.send(ControlReply::Screenshot {
                shot,
                path: path.clone(),
            });
            Message::NoOp
        }),
        None => {
            reply.err("no window to capture");
            iced::Task::none()
        }
    }
}

/// Run a blocking helper (e.g. `hyprctl`) off the UI thread and reply
/// with its result.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn control_blocking(
    reply: ReplySlot,
    f: impl FnOnce() -> Result<Value, String> + Send + 'static,
) -> iced::Task<Message> {
    iced::Task::perform(
        async move {
            tokio::task::spawn_blocking(f)
                .await
                .unwrap_or_else(|e| Err(format!("worker crashed: {e}")))
        },
        move |r| {
            reply.send(ControlReply::Json(r));
            Message::NoOp
        },
    )
}

/// Socket listener as an Iced subscription (Unix only).
#[cfg(unix)]
pub(crate) fn control_subscription() -> iced::Subscription<Message> {
    iced::Subscription::run(server::stream)
}

#[cfg(not(unix))]
pub(crate) fn control_subscription() -> iced::Subscription<Message> {
    yutu_core::app_log::warn("control", "the control socket is Unix-only");
    iced::Subscription::none()
}

#[cfg(unix)]
mod server {
    use super::{ControlCall, ControlReply, Message, ReplySlot};
    use futures::channel::mpsc::Sender;
    use futures::SinkExt;
    use serde_json::{json, Value};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use yutu_core::control as proto;

    pub(super) fn stream() -> impl futures::Stream<Item = Message> {
        iced::stream::channel(16, async move |out: Sender<Message>| {
            let path = proto::socket_path();
            if let Err(e) = proto::prepare_socket(&path) {
                yutu_core::app_log::warn("control", format_args!("not listening: {e}"));
                return;
            }
            let listener = match tokio::net::UnixListener::bind(&path) {
                Ok(l) => l,
                Err(e) => {
                    yutu_core::app_log::warn(
                        "control",
                        format_args!("bind {}: {e}", path.display()),
                    );
                    return;
                }
            };
            proto::secure_socket(&path);
            yutu_core::app_log::info("control", format_args!("listening on {}", path.display()));
            loop {
                match listener.accept().await {
                    Ok((conn, _)) => {
                        tokio::spawn(serve(conn, out.clone()));
                    }
                    Err(e) => {
                        yutu_core::app_log::warn("control", format_args!("accept: {e}"));
                        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                    }
                }
            }
        })
    }

    async fn serve(conn: tokio::net::UnixStream, mut out: Sender<Message>) {
        let (r, mut w) = conn.into_split();
        let mut lines = BufReader::new(r).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            if line.trim().is_empty() {
                continue;
            }
            let result = handle(&line, &mut out).await;
            let mut reply = proto::reply_line(&result);
            reply.push('\n');
            if w.write_all(reply.as_bytes()).await.is_err() {
                break;
            }
        }
    }

    async fn handle(line: &str, out: &mut Sender<Message>) -> Result<Value, String> {
        let args = proto::decode_request(line)?;
        if args.first().map(String::as_str) == Some("help") {
            return Ok(Value::String(proto::HELP.into()));
        }
        let command = proto::parse_command(&args)?;
        let (tx, rx) = futures::channel::oneshot::channel();
        out.send(Message::Control(ControlCall {
            command,
            reply: ReplySlot::new(tx),
        }))
        .await
        .map_err(|_| "app is shutting down".to_string())?;
        let reply = tokio::time::timeout(std::time::Duration::from_secs(25), rx)
            .await
            .map_err(|_| "app did not answer in time".to_string())?
            .map_err(|_| "app dropped the request".to_string())?;
        match reply {
            ControlReply::Json(r) => r,
            ControlReply::Screenshot { shot, path } => {
                tokio::task::spawn_blocking(move || save_png(shot, path))
                    .await
                    .map_err(|e| format!("encoder crashed: {e}"))?
            }
        }
    }

    fn save_png(shot: iced::window::Screenshot, path: std::path::PathBuf) -> Result<Value, String> {
        let (w, h) = (shot.size.width, shot.size.height);
        let img = image::RgbaImage::from_raw(w, h, shot.rgba.to_vec())
            .ok_or("capture size does not match its pixels")?;
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
        }
        img.save_with_format(&path, image::ImageFormat::Png)
            .map_err(|e| format!("write {}: {e}", path.display()))?;
        Ok(json!({
            "path": path.display().to_string(),
            "width": w,
            "height": h,
            "scale_factor": shot.scale_factor,
        }))
    }
}
