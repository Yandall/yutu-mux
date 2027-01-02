//! yutu-ui lifecycle: app lifecycle, navigation and subscriptions (split from lib.rs, no behavior change).

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use pointing_slider::pointing_slider;
#[allow(unused_imports)]
use row_button::row_button;
#[allow(unused_imports)]
use std::collections::{HashMap, HashSet};
#[allow(unused_imports)]
use yutu_core::{
    forgotten_favorites, history_section, should_scrobble, weekly_mix, Album, Artist, HistoryEntry,
    HistorySection, LibraryStore, LyricsProvider, LyricsResult, Playlist, PlaylistHit,
    QueueSnapshot, SearchAll, SearchResults, TopKind, Track,
};
#[cfg(feature = "mpv")]
#[allow(unused_imports)]
use yutu_player::MpvBackend;
#[allow(unused_imports)]
use yutu_player::{EqPreset, Queue, RodioBackend, BAND_COUNT, MAX_GAIN_DB, MIN_GAIN_DB};

impl AppState {
    pub fn new() -> (Self, iced::Task<Message>) {
        Self::with_library_path(default_library_path())
    }

    pub fn with_library_path(library_path: String) -> (Self, iced::Task<Message>) {
        let audio = match AudioOut::try_new() {
            Some(a) => {
                yutu_core::app_log::info(
                    "yutu-audio",
                    format_args!("backend: {}", a.backend_name()),
                );
                Some(a)
            }
            None => {
                yutu_core::app_log::error("yutu-audio", "unavailable: no output device");
                None
            }
        };
        if let Some(parent) = std::path::Path::new(&library_path).parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let (
            liked,
            liked_order,
            disliked,
            disliked_order,
            history_full,
            user_playlists,
            playlist_seq,
            cached,
            playlist_added,
        ) = load_persisted(&library_path);
        let mut state = Self {
            route: Route::Home,
            search_query: String::new(),
            results: SearchResults::default(),
            all_results: SearchAll::default(),
            page_artists: Vec::new(),
            page_albums: Vec::new(),
            queue: Queue::default(),
            liked,
            liked_order,
            disliked,
            disliked_order,
            history: history_full
                .iter()
                .take(HISTORY_CAP)
                .map(|e| e.track_id.clone())
                .collect(),
            history_full,
            history_filter: String::new(),
            playlist_filter: String::new(),
            history_limit: HISTORY_PAGE_SIZE,
            volume: 0.8,
            muted: false,
            status: Language::system_default().ready_status(),
            user_playlists,
            playlist_seq,
            eq_preset: "Flat".into(),
            eq_gains: [0.0; BAND_COUNT],
            eq_cooldown_until: None,
            eq_dirty: false,
            eq_enabled: true,
            volume_leveling: false,
            karaoke: false,
            karaoke_vocals: crate::karaoke_mode::KARAOKE_VOCALS_DEFAULT,
            karaoke_saved: None,
            karaoke_setup: crate::KaraokeSetup::Idle,
            karaoke_gen: 0,
            karaoke_engine: crate::KaraokeEngineState::Idle,
            karaoke_menu_vocals: false,
            karaoke_cpu: false,
            karaoke_gpu_alert: false,
            karaoke_lead: false,
            log_volume: false,
            window_backdrop: yutu_core::backdrop::WindowBackdrop::Off,
            backdrop_asked: None,
            backdrop_live: false,
            eq_saved: None,
            eq_preamp: 0.0,
            seek_drag: None,
            seek_drag_at: None,
            seek_paused: false,
            scrobble_enabled: false,
            scrobble_lb_token: String::new(),
            paused: false,
            audio,
            position_secs: 0.0,
            loading_track: None,
            url_cache: HashMap::new(),
            prefetched: None,
            preload: crate::preload::Preload::new(&library_path),
            lyrics_cache: HashMap::new(),
            lyrics_loading: HashSet::new(),
            lyrics_manual: HashMap::new(),
            lyrics_started: HashMap::new(),
            lyrics_romaji: false,
            report_plays: true,
            cloud: Default::default(),
            hide_explicit: false,
            downloads: crate::downloads::Downloads::new(&library_path),
            connection: Default::default(),
            library_page: Default::default(),
            discord_presence: false,
            autoplay_enabled: true,
            report_listened: 0.0,
            report_sent: false,
            scrobble_listened: 0.0,
            scrobble_started_at: None,
            scrobble_sent: false,
            now_playing_sent: false,
            lb_msids: std::collections::HashMap::new(),
            lb_feedback: std::collections::HashMap::new(),
            romaji_setup: RomajiSetup::Idle,
            romaji_lines: HashMap::new(),
            romaji_queue: Vec::new(),
            romaji_dict_checked: false,
            lyrics_follow: true,
            lyrics_follow_at: None,
            lyrics_target: 0.0,
            lyrics_cmds: std::collections::VecDeque::new(),
            nav_back: Vec::new(),
            nav_forward: Vec::new(),
            nav_back_scroll: Vec::new(),
            nav_forward_scroll: Vec::new(),
            body_scroll_to: None,
            discovery_shelves: DiscoveryShelves::default(),
            discovery_shelves_key: None,
            pre_shuffle: None,
            pre_shuffle_cur: None,
            suggest: Vec::new(),
            suggest_gen: 0,
            show_suggest: false,
            suggest_idx: None,
            history_tokens: HashMap::new(),
            history_removed: HashSet::new(),
            link_hits: Vec::new(),
            link_enter_pending: false,
            link_lookup: None,
            link_missing: false,
            link_gen: 0,
            queue_saved: None,
            queue_saved_at: None,
            pending_resume: None,
            pending_seek: None,
            autoload: false,
            restored_pending: false,
            control_enabled: false,
            context_menu: None,
            context_entry: None,
            pl_menu: None,
            sort_menu: None,
            coll_menu: None,
            menu_at: None,
            cursor: None,
            window: None,
            sidebar_pinned: true,
            right_pinned: true,
            sidebar_latched: true,
            right_latched: true,
            sidebar_w: 235.0,
            right_w: 285.0,
            drawer_open: false,
            drawer_anim: 0.0,
            np_fullscreen: false,
            np_fs_anim: 0.0,
            np_window_full: false,
            windowed_size: None,
            np_fs_bar: 0.0,
            volume_popup_open: false,
            np_fs_top: 1.0,
            np_fs_face: 1.0,
            np_fs_heart: 0.0,
            np_art_hover: 0.0,
            np_panel: 1.0,
            search_focused: false,
            search_expand: 0.0,
            pl_search_focused: false,
            pl_search_expand: 0.0,
            animations_enabled: true,
            anim_ms: ANIM_DEFAULT_MS,
            font_family: FontFamily::Adwaita,
            themes: builtin_themes(),
            theme_failures: Vec::new(),
            theme_pick: THEME_DEFAULT.to_string(),
            theme_light: THEME_DEFAULT_LIGHT.to_string(),
            theme_dark: THEME_DEFAULT.to_string(),
            system_light: false,
            accent_from_art: None,
            art_accent: None,
            art_accent_url: None,
            accent_glide: None,
            classic: None,
            theme_assets: Default::default(),
            theme_store: Default::default(),
            theme_grid: Default::default(),
            skin_scale: SKIN_SCALE_DEFAULT,
            skin_eq: true,
            skin_pl: true,
            skin_main_shade: false,
            skin_eq_shade: false,
            skin_pl_shade: false,
            classic_remaining: false,
            classic_vis: crate::classic::ClassicVis::default(),
            classic_native_resize: None,
            classic_marquee: 0,
            language: Language::system_default(),
            ui_scale: UI_SCALE_DEFAULT,
            system_font_rows: Vec::new(),
            font_rows: font_option_rows(&[]),
            artist_top: HashMap::new(),
            artist_full: HashSet::new(),
            artist_full_count: HashMap::new(),
            album_live: HashMap::new(),
            remote_playlist_live: HashMap::new(),
            remote_playlist_live_order: Vec::new(),
            remote_playlist_meta: HashMap::new(),
            playlist_unavailable: HashMap::new(),
            remote_playlist_loading: None,
            artist_alias: HashMap::new(),
            album_alias: HashMap::new(),
            artist_top_order: Vec::new(),
            album_live_order: Vec::new(),
            artist_loading: None,
            album_loading: None,
            artist_full_loading: None,
            artist_resolving: None,
            album_resolving: None,
            pending_menu: None,
            pending: None,
            artist_pages: HashMap::new(),
            home_feed: Default::default(),
            explore: Default::default(),
            home_backdrop: crate::home_backdrop::HomeGradient::random().glow(),
            lava_t: 0.0,
            lava_at: None,
            live_vis_t: 0.0,
            live_vis_at: None,
            live_vis_drawn: std::cell::Cell::new(false),
            main_focused: true,
            image_sweep: Default::default(),
            artist_pages_order: Vec::new(),
            artist_page_loading: None,
            artist_grids: HashMap::new(),
            artist_grid_loading: None,
            reloading: None,
            album_meta: HashMap::new(),
            artist_meta: HashMap::new(),
            drawer_scroll: 0.0,
            drawer_view_h: None,
            drawer_content_h: None,
            lyric_probe_settle: false,
            lyrics_glide_from: None,
            lyrics_target_for: None,
            scroll_hint: HashMap::new(),
            scroll_offsets: HashMap::new(),
            scroll_views: HashMap::new(),
            strips: HashMap::new(),
            strip_glides: HashMap::new(),
            queue_list_shown: false,
            art_buckets: HashMap::new(),
            art_sweep_at: HashMap::new(),
            art_pruned_at: None,
            autoplay_for: None,
            autoplay: Vec::new(),
            hovered_queue: None,
            hovered_history: None,
            hover_remove: None,
            hovered_track: None,
            hovered_album: None,
            hovered_artist: None,
            hovered_search_playlist: None,
            hovered_auto: None,
            hover_auto_actions: None,
            drag: None,
            press_snap: None,
            hovered_playlist: None,
            just_reordered_at: None,
            drag_gap: 0.0,
            playlist_sorts: HashMap::new(),
            favorites_order: Vec::new(),
            favorites_spec: None,
            favorites_cover: std::sync::OnceLock::new(),
            playlist_added,
            pl_drag: None,
            pl_press_snap: None,
            pl_hover: None,
            pl_action_hover: None,
            pl_drag_id: None,
            main_window: None,
            #[cfg(target_os = "macos")]
            mac_lights_x: None,
            main_closed: false,
            main_hidden: false,
            main_maximized: false,
            mini: None,
            mini_closing: None,
            mini_lyrics_pref: false,
            mini_pos: None,
            main_pos: None,
            mini_cover: None,
            mini_cover_loading: None,
            verse_at: None,
            verse_glide: None,
            error_log: Vec::new(),
            seek_hold_until: None,
            paused_seek: false,
            last_tick: None,
            fps: 0.0,
            last_frame: None,
            #[cfg(feature = "debug-panel")]
            view_build_ms: std::cell::Cell::new(0.0),
            modal_anim: 0.0,
            pending_playlist_delete: None,
            pending_playlist_rename: None,
            new_playlist: None,
            new_playlist_gen: 0,
            rename_playlist_name: String::new(),
            update_checking: false,
            update_manual: false,
            update_checked: false,
            update_available: None,
            pending_update: None,
            update_notes: Vec::new(),
            update_phase: UpdatePhase::Idle,
            update_progress: None,
            update_gen: 0,
            update_skipped_tag: None,
            #[cfg(feature = "innertube")]
            pending_signout: false,
            #[cfg(feature = "innertube")]
            pending_import_choice: None,
            #[cfg(feature = "innertube")]
            sign_in_choice: None,
            #[cfg(feature = "innertube")]
            import_keep_local: false,
            #[cfg(feature = "innertube")]
            uploading_playlists: HashSet::new(),
            #[cfg(feature = "innertube")]
            unsynced_playlists: HashSet::new(),
            #[cfg(feature = "cast")]
            cast: Default::default(),
            video: Default::default(),
            #[cfg(feature = "recognize")]
            recognize: Default::default(),
            info: Default::default(),
            np_tabs: Default::default(),
            translate: Default::default(),
            account: Default::default(),
            settings: Default::default(),
            keymap: Default::default(),
            key_hints: false,
            save: Default::default(),
            artwork: HashMap::new(),
            artwork_loading: HashSet::new(),
            art_blur: HashMap::new(),
            art_blur_tone: HashMap::new(),
            art_lava: HashMap::new(),
            art_blur_loading: HashSet::new(),
            artwork_failed: HashMap::new(),
            hydrate_cooldown: HashMap::new(),
            // Ids with a metadata probe in flight (dedups lazy batches
            // across navigations and ticks: no repeat fetch while pending).
            hydrating: HashSet::new(),
            duration_probing: HashSet::new(),
            duration_cooldown: HashMap::new(),
            duration_scan_at: None,
            // First Tick after launch runs the Home lazy batch (startup
            // itself does zero network so the window appears instantly).
            lazy_init_done: false,
            prefetch_attempted: None,
            resolve_attempts: 0,
            heard_audio: false,
            stream_opened_at: None,
            #[cfg(feature = "innertube")]
            google_login: None,
            #[cfg(feature = "innertube")]
            logged_in: oauth_path_exists(),
            #[cfg(feature = "innertube")]
            cookie_logged_in: cookie_session_exists(),
            #[cfg(feature = "innertube")]
            login_busy: false,
            #[cfg(feature = "innertube")]
            sign_in_helper: yutu_core::sign_in_window::find_helper(),
            #[cfg(feature = "innertube")]
            sign_in_open: false,
            #[cfg(feature = "innertube")]
            cookie_refresh_at: None,
            #[cfg(feature = "innertube")]
            cookie_refresh_busy: false,
            #[cfg(feature = "innertube")]
            session_gen: 0,
            #[cfg(feature = "innertube")]
            server_history: None,
            #[cfg(feature = "innertube")]
            server_history_busy: false,
            #[cfg(feature = "innertube")]
            server_history_tried: None,
            #[cfg(feature = "innertube")]
            server_history_failed: None,
            #[cfg(feature = "innertube")]
            import_songs: 0,
            #[cfg(feature = "innertube")]
            import_likes: 0,
            #[cfg(feature = "innertube")]
            import_done: 0,
            #[cfg(feature = "innertube")]
            import_total: 0,
            #[cfg(feature = "innertube")]
            import_gen: 0,
            #[cfg(feature = "innertube")]
            import_active: false,
            #[cfg(feature = "innertube")]
            sync_active: false,
            spin_frame: 0,
            #[cfg(feature = "innertube")]
            import_expected: 0,
            #[cfg(feature = "innertube")]
            import_live: HashMap::new(),
            #[cfg(feature = "innertube")]
            import_finished: HashSet::new(),
            #[cfg(feature = "innertube")]
            import_shown: 0,
            #[cfg(feature = "innertube")]
            auto_sync: true,
            #[cfg(feature = "innertube")]
            last_sync: None,
            #[cfg(feature = "innertube")]
            last_sync_unix: None,
            #[cfg(feature = "innertube")]
            started_at: std::time::Instant::now(),
            end_advanced: false,
            library_path,
            catalog: HashMap::new(),
            search_base: SearchResults::default(),
            search_all_base: SearchAll::default(),
            search_cache: HashMap::new(),
            searching: false,
            search_gen: 0,
            search_filter: SearchFilter::All,
            playing_from: None,
            playing_from_playlist: false,
            mix_gen: 0,
            mix_from: None,
            mpris: None,
        };
        // Sync prefs: auto-sync toggle + last-sync label survive restarts.
        #[cfg(feature = "innertube")]
        {
            let (auto_sync, last_sync_unix) = load_sync_prefs(&state.library_path);
            if let Ok(store) = LibraryStore::open(&state.library_path) {
                state.unsynced_playlists = store
                    .unsynced_playlists()
                    .unwrap_or_default()
                    .into_iter()
                    .collect();
            }
            state.auto_sync = auto_sync;
            state.last_sync_unix = last_sync_unix;
        }
        // Favorites' manual order survives restarts.
        if let Ok(store) = LibraryStore::open(&state.library_path) {
            // Library albums looked up before: their links are instant.
            if let Some(raw) = store.get_pref(ALBUM_LINKS_PREF).unwrap_or(None) {
                for (route, browse) in Self::parse_album_links(&raw) {
                    state.album_alias.insert(route, browse);
                }
            }
            if let Some(raw) = store.get_pref(PLAYLIST_UNAVAILABLE_PREF).unwrap_or(None) {
                state.playlist_unavailable = Self::parse_playlist_unavailable(&raw);
            }
            if let Some(raw) = store.get_pref(FAVORITES_ORDER_PREF).unwrap_or(None) {
                state.favorites_order = raw
                    .lines()
                    .map(str::trim)
                    .filter(|id| !id.is_empty())
                    .map(str::to_string)
                    .collect();
            }
            // Library and queue panels expanded/collapsed, as the user
            // last left them (pins; overlay modes still start closed).
            for (key, pinned, latched) in [
                (
                    SIDEBAR_PINNED_PREF,
                    &mut state.sidebar_pinned,
                    &mut state.sidebar_latched,
                ),
                (
                    RIGHT_PINNED_PREF,
                    &mut state.right_pinned,
                    &mut state.right_latched,
                ),
            ] {
                if let Some(v) = store.get_pref(key).unwrap_or(None) {
                    *pinned = v != "0";
                    *latched = *pinned;
                }
            }
            // Mini player ticker open/closed, as the user last left it.
            state.mini_lyrics_pref = store
                .get_pref(crate::mini_player::MINI_LYRICS_PREF)
                .unwrap_or(None)
                .is_some_and(|v| v == "1");
            state.video.quality = store
                .get_pref(crate::video_view::VIDEO_QUALITY_PREF)
                .unwrap_or(None)
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
        }
        // Favorites cover: the saved gradient (random on first launch,
        // then kept); rendered lazily on first display.
        if let Ok(store) = LibraryStore::open(&state.library_path) {
            state.favorites_spec = Some(crate::favorites_cover::load_or_create(&store));
        }
        // Last YouTube Music home feed: Home paints it at once, the
        // first Tick refreshes it.
        if let Ok(store) = LibraryStore::open(&state.library_path) {
            state.load_cached_home_feed(&store);
        }
        // Animation duration survives restarts (garbage falls back to
        // the default; the slider clamps, so stored values are in range).
        if let Ok(store) = LibraryStore::open(&state.library_path) {
            if let Some(ms) = store
                .get_pref("anim_ms")
                .unwrap_or(None)
                .and_then(|v| v.parse::<u64>().ok())
            {
                state.anim_ms = ms.clamp(ANIM_MIN_MS, ANIM_MAX_MS);
            }
        }
        // Scrobbling survives restarts: the toggle lives in SQLite with
        // the other prefs, the ListenBrainz token in the OS keychain like
        // the cookie session (one read at launch, silent while the login
        // keychain is unlocked; a failure just means re-entering it).
        if let Ok(store) = LibraryStore::open(&state.library_path) {
            state.scrobble_enabled = store
                .get_pref("scrobble_enabled")
                .unwrap_or(None)
                .as_deref()
                == Some("1");
            // Last.fm support is gone: its keychain entries and username
            // pref are cleared once, off the launch path.
            if store.get_pref("lastfm_removed").unwrap_or(None).is_none() {
                let _ = store.set_pref("lastfm_removed", "1");
                let _ = store.set_pref("scrobble_user", "");
                forget_legacy_lastfm_secrets();
            }
        }
        if let Some(token) = load_scrobble_secret(yutu_core::SCROBBLE_LB_TOKEN) {
            state.scrobble_lb_token = token;
        }
        // Display prefs survive restarts (garbage falls back to the
        // defaults; the scale clamps into range and rejects NaN, which
        // must never reach the renderer). The family applies on
        // relaunch (the renderer font is fixed at startup).
        if let Ok(store) = LibraryStore::open(&state.library_path) {
            if let Some(raw) = store.get_pref("font_family").unwrap_or(None) {
                state.font_family = FontFamily::parse(&raw);
            }
            if let Some(raw) = store.get_pref("ui_scale").unwrap_or(None) {
                if let Ok(parsed) = raw.parse::<f32>() {
                    state.ui_scale = clamp_scale(parsed);
                }
            }
            if let Some(raw) = store.get_pref("language").unwrap_or(None) {
                state.language = Language::parse(&raw);
            }
        }
        state.load_theme_prefs();
        // EQ curve survives restarts (garbage falls back to Flat): the
        // name re-derives from the gains, so nothing stored can lie;
        // the backend push stays silent (startup status belongs to
        // Ready/restore). A fresh backend defaults flat, so Flat pushes
        // nothing (there is no reused handle to carry stale EQ).
        if let Ok(store) = LibraryStore::open(&state.library_path) {
            state.eq_enabled = store.get_pref("eq_enabled").unwrap_or(None).as_deref() != Some("0");
            state.eq_preamp = store
                .get_pref("eq_preamp")
                .unwrap_or(None)
                .and_then(|v| v.parse::<f32>().ok())
                .filter(|v| v.is_finite())
                .map_or(0.0, |v| v.clamp(MIN_GAIN_DB, MAX_GAIN_DB));
            if let Some(gains) = store
                .get_pref("eq_gains")
                .unwrap_or(None)
                .and_then(|v| EqPreset::gains_from_json(&v))
            {
                state.eq_preset =
                    EqPreset::builtin_name_for(&gains).unwrap_or_else(|| "Custom".to_string());
                state.eq_gains = gains;
                if (state.eq_preset != "Flat" || state.eq_preamp != 0.0) && state.eq_enabled {
                    if let Some(audio) = &state.audio {
                        let preset = EqPreset {
                            name: state.eq_preset.clone(),
                            bands: gains,
                        };
                        // A rejected chain falls back to Flat rather
                        // than reopening mislabeled (rodio keeps the
                        // stored choice: it applies on mpv, as always).
                        if audio.supports_eq() && audio.apply_eq(&preset, state.eq_preamp).is_err()
                        {
                            state.eq_preset = "Flat".to_string();
                            state.eq_gains = [0.0; BAND_COUNT];
                        }
                    }
                }
            } else {
                state.eq_gains = [0.0; BAND_COUNT];
                state.eq_preset = "Flat".to_string();
            }
            state.eq_saved = Some((
                state.eq_preset.clone(),
                state.eq_gains,
                state.eq_enabled,
                state.eq_preamp,
            ));
            // Volume leveling survives restarts (silent push, like EQ;
            // rodio keeps the stored choice for when mpv is back).
            state.volume_leveling =
                store.get_pref("volume_leveling").unwrap_or(None).as_deref() == Some("1");
            if state.volume_leveling {
                if let Some(audio) = &state.audio {
                    if audio.supports_eq() {
                        let _ = audio.set_leveling(true);
                    }
                }
            }
            // Karaoke survives restarts too (stored as a percent).
            state.karaoke = store.get_pref("karaoke").unwrap_or(None).as_deref() == Some("1");
            if let Some(pct) = store
                .get_pref("karaoke_vocals")
                .unwrap_or(None)
                .and_then(|raw| raw.parse::<u8>().ok())
            {
                state.karaoke_vocals = (f32::from(pct.min(100)) / 100.0).clamp(0.0, 1.0);
            }
            state.karaoke_saved = Some((state.karaoke, state.karaoke_vocals));
            state.karaoke_cpu =
                store.get_pref("karaoke_cpu").unwrap_or(None).as_deref() == Some("1");
            state.karaoke_gpu_alert = store
                .get_pref("karaoke_gpu_failed")
                .unwrap_or(None)
                .as_deref()
                == Some("1");
            state.karaoke_lead =
                store.get_pref("karaoke_lead").unwrap_or(None).as_deref() == Some("1");
            if let Some(audio) = &state.audio {
                audio.set_karaoke_cpu(state.karaoke_cpu);
            }
            state.sync_karaoke_lead();
            state.log_volume = store.get_pref("log_volume").unwrap_or(None).as_deref() == Some("1");
            state.window_backdrop = store
                .get_pref("window_backdrop")
                .unwrap_or(None)
                .and_then(|raw| yutu_core::backdrop::WindowBackdrop::parse(&raw))
                .unwrap_or_default();
            state.apply_volume();
        }
        if let Ok(store) = LibraryStore::open(&state.library_path) {
            state.load_keymap(&store);
            state.lyrics_romaji =
                store.get_pref("lyrics_romaji").unwrap_or(None).as_deref() == Some("1");
            state.np_tabs.load_lyrics_size(&store);
            state.translate.load(&store);
            // Saved lyrics, translations and romaji: expired rows and old
            // dictionary versions go, once per launch.
            let _ = store.prune_lyric_caches(yutu_core::romaji::ROMAJI_CACHE_VERSION);
            state.load_cloud_sync(&store);
            state.report_plays =
                store.get_pref("report_plays").unwrap_or(None).as_deref() != Some("0");
            state.autoplay_enabled =
                store.get_pref("autoplay").unwrap_or(None).as_deref() != Some("0");
            state.hide_explicit =
                store.get_pref("hide_explicit").unwrap_or(None).as_deref() == Some("1");
            state.discord_presence = store
                .get_pref(crate::discord_presence::DISCORD_PREF)
                .unwrap_or(None)
                .as_deref()
                == Some("1");
            yutu_desktop::discord::set_enabled(state.discord_presence);
            // The header avatar paints at boot (re-read once the session
            // is unlocked; dropped on sign out).
            if state.signed_in() {
                state.account.profile = store
                    .get_pref(crate::account::ACCOUNT_PROFILE_PREF)
                    .unwrap_or(None)
                    .and_then(|raw| crate::account::Profile::from_pref(&raw));
            }
            #[cfg(feature = "recognize")]
            if let Some(source) = store
                .get_pref("recognize_source")
                .unwrap_or(None)
                .and_then(|s| yutu_player::capture::CaptureSource::parse(&s))
            {
                state.recognize.source = source;
            }
        }
        // Omitted update tag survives restarts: the auto-modal never
        // re-shows a version the user skipped (manual checks still do).
        if let Ok(store) = LibraryStore::open(&state.library_path) {
            if let Some(raw) = store.get_pref("update_skipped_tag").unwrap_or(None) {
                let tag = raw.trim().to_string();
                if !tag.is_empty() {
                    state.update_skipped_tag = Some(tag);
                }
            }
        }
        // Seed the in-memory catalog from the track cache plus
        // persisted playlists so Favorites/history/playlist songs render
        // on first launch with no search. Memory-only (no SQLite writes,
        // no network, no artwork fetches): the window appears instantly
        // with cached titles plus disk-cached covers, then the first Tick
        // lazily hydrates only the Home screenful (see ensure_visible).
        let mut seed: Vec<Track> = cached;
        seed.extend(state.user_playlists.iter().flat_map(|p| p.tracks.clone()));
        // Merge duplicates: prefer rows with artwork so covers survive.
        {
            use std::collections::HashMap;
            let mut merged: HashMap<String, Track> = HashMap::new();
            for t in seed {
                merged
                    .entry(t.id.clone())
                    .and_modify(|e| {
                        if e.thumbnail_url.is_none() && t.thumbnail_url.is_some() {
                            e.thumbnail_url = t.thumbnail_url.clone();
                        }
                        if e.thumbnail_large_url.is_none() && t.thumbnail_large_url.is_some() {
                            e.thumbnail_large_url = t.thumbnail_large_url.clone();
                        }
                        if e.plays.is_none() && t.plays.is_some() {
                            e.plays = t.plays.clone();
                        }
                        if e.duration_secs == 0 && t.duration_secs > 0 {
                            e.duration_secs = t.duration_secs;
                        }
                        if e.title.is_empty() && !t.title.is_empty() {
                            e.title = t.title.clone();
                            e.artist = t.artist.clone();
                            e.album = t.album.clone();
                            e.duration_secs = t.duration_secs;
                        }
                    })
                    .or_insert(t);
            }
            seed = merged.into_values().collect();
        }
        state.seed_catalog_mem(seed);
        // Before the session restore: a saved song loads from its file.
        state.load_downloads();
        // Session restore last: the catalog is warm, so saved ids
        // resolve to full rows with art.
        state.restore_queue();
        #[cfg(feature = "innertube")]
        state.cloud_boot();
        // Buffer the restored track paused so the first play/seek is
        // instant (resolving takes ~1s) and the bar never flashes
        // 00:00. Stays silent until the user presses play; skipped
        // with no audio backend (first play loads as before).
        state.connection_boot();
        let mut init = vec![
            system_font_task(),
            iced::system::theme().map(Message::SystemThemeChanged),
        ];
        let autoload = state.audio.is_some() && state.queue.current().is_some();
        if autoload {
            init.push(state.autoload_current_task());
        }
        // Offline, these wait for the connection.
        if !state.connection.offline {
            init.push(state.launch_requests(!autoload));
        }
        // Romaji kept on: nothing loads at boot. The first Japanese
        // lyrics start a job (a missing dictionary downloads again then,
        // e.g. after a data dir wipe).
        state.romaji_dict_checked = true;
        // Karaoke kept on: the engine starts (or finishes downloading)
        // now, so the first song already plays through it.
        if state.karaoke {
            init.push(state.apply_karaoke());
        } else {
            state.karaoke_standby();
        }
        (state, iced::Task::batch(init))
    }

    /// Requests that make the first song quick, plus the update probe.
    /// `direct`: fetch the anonymous stream token too (an autoload does
    /// that on its own).
    pub(crate) fn launch_requests(&mut self, direct: bool) -> iced::Task<Message> {
        #[cfg_attr(not(any(feature = "innertube", feature = "update")), allow(unused_mut))]
        let mut tasks = vec![
            // Better Lyrics' browser check, hidden, so the first song
            // finds the full catalog ready.
            self.better_lyrics_boot_task(),
        ];
        // Fast resolvers' tokens and the Premium player, fetched now so
        // the first click is one request.
        #[cfg(feature = "innertube")]
        tasks.push(iced::Task::future(crate::search::warm_resolvers(direct)).discard());
        #[cfg(not(feature = "innertube"))]
        let _ = direct;
        // Silent probe (best effort): a newer release surfaces in the
        // status + About section, an up-to-date or failed probe stays
        // quiet (see the handler).
        #[cfg(feature = "update")]
        {
            self.update_checking = true;
            tasks.push(Self::update_check_task(APP_VERSION.to_string()));
        }
        iced::Task::batch(tasks)
    }

    /// Browser-style navigation: records back history, clears forward.
    pub fn navigate(&mut self, route: Route) {
        self.go(route);
    }

    pub(crate) fn go(&mut self, route: Route) {
        // Pages opened from the current results must resolve them.
        self.sync_page_entities();
        // Navigation always drops the drawer (it glides shut) and the
        // search popup (results take the page). Playlist manual drags
        // are scoped to one detail list, so any navigation drops them
        // (the queue drag lives in the global panel and survives).
        self.drawer_open = false;
        self.show_suggest = false;
        // The account menu's History opens a page: close it behind.
        self.account.menu_open = false;
        // Picking a page from a floating library panel closes it.
        self.close_drawers();
        self.pl_drag = None;
        self.pl_press_snap = None;
        self.pl_drag_id = None;
        self.pl_hover = None;
        self.pl_action_hover = None;
        if route != self.route {
            self.playlist_filter.clear();
            self.pl_search_focused = false;
            self.nav_back.push(self.route.clone());
            self.nav_back_scroll.push(self.body_scroll());
            if self.nav_back.len() > 50 {
                self.nav_back.remove(0);
                self.nav_back_scroll.remove(0);
            }
            self.nav_forward.clear();
            self.nav_forward_scroll.clear();
            // A new page opens at the top (browser-style): the body
            // scrollable is one widget across routes, so it would keep
            // the old page's offset otherwise.
            self.set_body_scroll(0.0);
        }
        self.route = route;
    }

    /// Current page (body) scroll offset, as last reported.
    pub(crate) fn body_scroll(&self) -> f32 {
        self.scroll_offsets.get("body").copied().unwrap_or(0.0)
    }

    /// Queue a body scroll jump for the page being shown (applied by
    /// `update`); the art sweep reads the new offset right away.
    pub(crate) fn set_body_scroll(&mut self, y: f32) {
        let y = y.max(0.0);
        self.scroll_offsets.insert("body", y);
        self.body_scroll_to = Some(y);
    }

    /// Command the page scrollable to an absolute y.
    pub(crate) fn body_scroll_task(y: f32) -> iced::Task<Message> {
        iced::advanced::widget::operate(iced::advanced::widget::operation::scrollable::scroll_to::<
            Message,
        >(
            iced::widget::Id::new(BODY_SCROLL_ID),
            iced::advanced::widget::operation::scrollable::AbsoluteOffset {
                x: None,
                y: Some(y),
            },
        ))
    }

    pub(crate) fn go_back(&mut self) {
        self.drawer_open = false;
        self.show_suggest = false;
        self.pl_drag = None;
        self.pl_press_snap = None;
        self.pl_drag_id = None;
        self.pl_hover = None;
        self.pl_action_hover = None;
        if let Some(prev) = self.nav_back.pop() {
            self.playlist_filter.clear();
            self.pl_search_focused = false;
            self.nav_forward.push(self.route.clone());
            self.nav_forward_scroll.push(self.body_scroll());
            self.route = prev;
            let y = self.nav_back_scroll.pop().unwrap_or(0.0);
            self.set_body_scroll(y);
        }
    }

    pub(crate) fn go_forward(&mut self) {
        self.drawer_open = false;
        self.show_suggest = false;
        self.pl_drag = None;
        self.pl_press_snap = None;
        self.pl_drag_id = None;
        self.pl_hover = None;
        self.pl_action_hover = None;
        if let Some(next) = self.nav_forward.pop() {
            self.playlist_filter.clear();
            self.pl_search_focused = false;
            self.nav_back.push(self.route.clone());
            self.nav_back_scroll.push(self.body_scroll());
            self.route = next;
            let y = self.nav_forward_scroll.pop().unwrap_or(0.0);
            self.set_body_scroll(y);
        }
    }

    pub fn subscription(&self) -> iced::Subscription<Message> {
        // Keys no widget took; `on_key` resolves them against the
        // keymap (and feeds a shortcut being recorded in Settings).
        let keys = iced::keyboard::listen().filter_map(|event| match event {
            iced::keyboard::Event::KeyPressed {
                key,
                modified_key,
                modifiers,
                ..
            } => (!matches!(
                key,
                iced::keyboard::Key::Named(
                    iced::keyboard::key::Named::Shift
                        | iced::keyboard::key::Named::Control
                        | iced::keyboard::key::Named::Alt
                        | iced::keyboard::key::Named::Super
                        | iced::keyboard::key::Named::Meta
                )
            ))
            .then_some(Message::Key(key, modified_key, modifiers)),
            _ => None,
        });
        // Suggest navigation lives on its own subscription so it only
        // exists while the popup is open: arrows never hijack other
        // views, and Enter stays on the input submit (single path).
        let suggest_keys = if self.suggest_open() {
            iced::keyboard::listen().filter_map(|event| match event {
                iced::keyboard::Event::KeyPressed { key, .. } => match key.as_ref() {
                    iced::keyboard::Key::Named(iced::keyboard::key::Named::ArrowUp) => {
                        Some(Message::SuggestMoveUp)
                    }
                    iced::keyboard::Key::Named(iced::keyboard::key::Named::ArrowDown) => {
                        Some(Message::SuggestMoveDown)
                    }
                    _ => None,
                },
                _ => None,
            })
        } else {
            iced::Subscription::none()
        };
        let tick = iced::time::every(std::time::Duration::from_millis(500)).map(Message::Tick);
        // Frame meter for the debug FPS readout: only with the
        // debug-panel flag, so builds without it never wake up just
        // to count.
        #[cfg(feature = "debug-panel")]
        let frames = iced::window::frames().map(|_| Message::Frame(std::time::Instant::now()));
        #[cfg(not(feature = "debug-panel"))]
        let frames = iced::Subscription::none();
        // Glow lava lamp: only while one can be seen moving.
        let lava = if self.lava_running() {
            iced::time::every(std::time::Duration::from_millis(crate::lava::LAVA_TICK_MS))
                .map(|_| Message::LavaTick)
        } else {
            iced::Subscription::none()
        };
        // Live song visualizer (cards, album row): only while it moves.
        let live_vis = if self.live_vis_running() {
            iced::time::every(std::time::Duration::from_millis(
                crate::live_vis::LIVE_VIS_TICK_MS,
            ))
            .map(Message::LiveVisTick)
        } else {
            iced::Subscription::none()
        };
        // GPU image eviction: two swaps after the last activity.
        let image_sweep = if self.image_sweep.running() {
            iced::time::every(std::time::Duration::from_secs(
                crate::image_sweep::IMAGE_SWEEP_SECS,
            ))
            .map(|_| Message::ImageSweep)
        } else {
            iced::Subscription::none()
        };
        let anim = if self.animating() {
            iced::time::every(std::time::Duration::from_millis(ANIM_TICK_MS))
                .map(|_| Message::Animate)
        } else {
            iced::Subscription::none()
        };
        // Main window only: the mini player's cursor, size and clicks
        // must never move the app's cursor tracking, layout mode or
        // drag arming (tests run windowless, so None accepts all).
        let events = iced::event::listen_with(|event, status, window| {
            if status == iced::event::Status::Captured {
                return None;
            }
            Self::main_event_message(event).map(|msg| (window, msg))
        })
        .with(self.event_window())
        .filter_map(|(main, (window, msg))| main.is_none_or(|m| m == Some(window)).then_some(msg));
        // Focus moves on clicks, Tab and Esc, including ones a widget
        // captured (clicking into an input is captured by the input),
        // so this listens to every status, unlike `events` above.
        // Modifier changes show and hide the shortcut hints (Alt held
        // alone), whatever widget has focus.
        let modifiers = iced::event::listen_with(|event, _status, window| match event {
            iced::Event::Keyboard(iced::keyboard::Event::ModifiersChanged(m)) => Some((
                window,
                Message::Keybinds(crate::keybinds::KeybindMsg::Modifiers(m)),
            )),
            _ => None,
        })
        .with(self.event_window())
        .filter_map(|(main, (window, msg))| main.is_none_or(|m| m == Some(window)).then_some(msg));
        let focus = iced::event::listen_with(|event, _status, window| match event {
            iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)) => {
                Some((window, Message::FocusProbe))
            }
            iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { key, .. })
                if matches!(
                    key.as_ref(),
                    iced::keyboard::Key::Named(
                        iced::keyboard::key::Named::Tab | iced::keyboard::key::Named::Escape
                    )
                ) =>
            {
                Some((window, Message::FocusProbe))
            }
            _ => None,
        })
        .with(self.event_window())
        .filter_map(|(main, (window, msg))| main.is_none_or(|m| m == Some(window)).then_some(msg));
        // Settings focuses its search box, and a focused input captures
        // Esc (to unfocus itself), so the app never hears it: while the
        // dialog is open a captured Esc still closes it (an open
        // dropdown first, like any Esc).
        let settings_esc = if self.settings.open {
            iced::event::listen_with(|event, status, window| {
                crate::settings::captured_esc(&event, status).map(|m| (window, m))
            })
            .with(self.event_window())
            .filter_map(|(main, (window, msg))| {
                main.is_none_or(|m| m == Some(window)).then_some(msg)
            })
        } else {
            iced::Subscription::none()
        };
        let closed = iced::window::close_events().map(Message::WindowClosed);
        // OS light/dark switches (only matters while following system,
        // but cheap enough to always track).
        let system_theme = iced::system::theme_changes().map(Message::SystemThemeChanged);
        // Classic skin spectrum analyzer: only while it moves.
        let vu = if self.classic_vis_running() {
            iced::time::every(std::time::Duration::from_millis(VIS_TICK_MS))
                .map(|_| Message::ClassicVisTick)
        } else {
            iced::Subscription::none()
        };
        // Word-by-word lyrics: a fast position clock, only while
        // word-timed lyrics are on screen and playing.
        let karaoke = if self.karaoke_running() {
            iced::time::every(std::time::Duration::from_millis(KARAOKE_TICK_MS))
                .map(Message::KaraokeTick)
        } else {
            iced::Subscription::none()
        };
        // Classic skin title marquee: only while it scrolls.
        let marquee = if self.classic_marquee_running() {
            iced::time::every(std::time::Duration::from_millis(MARQUEE_STEP_MS))
                .map(|_| Message::ClassicMarqueeTick)
        } else {
            iced::Subscription::none()
        };
        // Mini window moves (X11, macOS and Windows report them, Wayland
        // never does), remembered so it reopens where the user left it.
        let mini_moved = match self.mini {
            Some(mini) => iced::event::listen_with(|event, _status, window| match event {
                iced::Event::Window(iced::window::Event::Moved(at)) => {
                    Some((window, Message::MiniMoved(at)))
                }
                // Compositor resizes (the classic window's Hyprland
                // corner drag).
                iced::Event::Window(iced::window::Event::Resized(size)) => {
                    Some((window, Message::MiniResized(size)))
                }
                _ => None,
            })
            .with(mini.id)
            .filter_map(|(id, (window, msg))| (id == window).then_some(msg)),
            None => iced::Subscription::none(),
        };
        // A second launch shows this instance's main window (not in
        // debug builds, which run beside an installed instance).
        let activation = if yutu_core::activation::enabled() {
            crate::activation::subscription()
        } else {
            iced::Subscription::none()
        };
        let control = if self.control_enabled {
            control::control_subscription()
        } else {
            iced::Subscription::none()
        };
        #[cfg(target_os = "macos")]
        let swipe_nav = crate::macos_nav::subscription();
        #[cfg(not(target_os = "macos"))]
        let swipe_nav = iced::Subscription::none();
        // Music video: the picture follows the song clock, only while
        // it shows.
        let video = if self.video_showing() {
            iced::time::every(std::time::Duration::from_millis(
                crate::video_view::VIDEO_SYNC_MS,
            ))
            .map(|_| Message::Video(crate::video_view::VideoMsg::Sync))
        } else {
            iced::Subscription::none()
        };
        // Picture-in-picture resizes (snapped to the video's shape).
        let pip_resized = match self.video.pip {
            Some(pip) => iced::event::listen_with(|event, _status, window| match event {
                iced::Event::Window(iced::window::Event::Resized(size)) => Some((window, size)),
                _ => None,
            })
            .with(pip)
            .filter_map(|(id, (window, size))| {
                (id == window).then_some(Message::Video(crate::video_view::VideoMsg::PipResized(
                    size,
                )))
            }),
            None => iced::Subscription::none(),
        };
        // A PiP corner drag follows the pointer past the window's edge.
        let pip_drag = match self.video.pip {
            Some(pip) if self.video.pip_drag.is_some() => {
                iced::event::listen_with(|event, _status, window| match event {
                    iced::Event::Mouse(iced::mouse::Event::CursorMoved { position }) => {
                        Some((window, Some(position)))
                    }
                    iced::Event::Mouse(iced::mouse::Event::ButtonReleased(
                        iced::mouse::Button::Left,
                    )) => Some((window, None)),
                    _ => None,
                })
                .with(pip)
                .filter_map(|(id, (window, at))| {
                    use crate::video_view::VideoMsg;
                    (id == window).then_some(Message::Video(match at {
                        Some(at) => VideoMsg::PipResizeMove(at),
                        None => VideoMsg::PipResizeEnd,
                    }))
                })
            }
            _ => iced::Subscription::none(),
        };
        iced::Subscription::batch([
            video,
            pip_resized,
            pip_drag,
            keys,
            swipe_nav,
            suggest_keys,
            tick,
            events,
            anim,
            lava,
            live_vis,
            image_sweep,
            frames,
            focus,
            modifiers,
            settings_esc,
            closed,
            mini_moved,
            control,
            activation,
            system_theme,
            marquee,
            vu,
            karaoke,
        ])
    }

    /// Which window's events drive the app: `None` accepts every
    /// window (tests run windowless), `Some(None)` none at all (the
    /// mini player closed the main window).
    fn event_window(&self) -> Option<Option<iced::window::Id>> {
        if self.main_closed {
            Some(None)
        } else {
            self.main_window.map(Some)
        }
    }

    /// App-level message for a main window event the app tracks
    /// (cursor, size, side buttons, drag press/release).
    pub(crate) fn main_event_message(event: iced::Event) -> Option<Message> {
        match event {
            iced::Event::Mouse(iced::mouse::Event::CursorMoved { position }) => {
                Some(Message::CursorMoved(position))
            }
            // The cursor is gone (left the window, or another window
            // took focus): hover-expanded rails must not stay open.
            iced::Event::Mouse(iced::mouse::Event::CursorLeft) => Some(Message::HoverLost),
            iced::Event::Window(iced::window::Event::Unfocused) => Some(Message::MainFocus(false)),
            iced::Event::Window(iced::window::Event::Resized(size)) => {
                Some(Message::WindowResized(size))
            }
            iced::Event::Window(
                iced::window::Event::Moved(at)
                | iced::window::Event::Opened {
                    position: Some(at), ..
                },
            ) => Some(Message::MainMoved(at)),
            // Back from editing a theme file: pick up the changes.
            iced::Event::Window(iced::window::Event::Focused) => Some(Message::MainFocus(true)),
            // Mouse side buttons navigate like a browser (press, not
            // release, for browser feel and no drag-commit collision).
            iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Back)) => {
                Some(Message::NavBack)
            }
            iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Forward)) => {
                Some(Message::NavForward)
            }
            // Left release only owns the drag: side/right releases must
            // never commit or abort a reorder in progress.
            iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left)) => {
                Some(Message::DragEnd)
            }
            // Left press anywhere: the handler arms a queue drag only
            // when the cursor sits on a queue row.
            iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)) => {
                Some(Message::GlobalPress)
            }
            _ => None,
        }
    }

    /// Repeat mode as stored in the queue snapshot.
    /// Parse a stored repeat mode (unknown falls back to Off).
    pub(crate) fn repeat_parse(s: &str) -> yutu_player::RepeatMode {
        match s {
            "all" => yutu_player::RepeatMode::All,
            "one" => yutu_player::RepeatMode::One,
            _ => yutu_player::RepeatMode::Off,
        }
    }
}
