//! yutu-ui app_state: split from lib.rs (no behavior change).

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
    QueueSnapshot, SearchAll, SearchResults, TopKind, Track, UpdateInfo,
};
#[cfg(feature = "mpv")]
#[allow(unused_imports)]
use yutu_player::MpvBackend;
#[allow(unused_imports)]
use yutu_player::{EqPreset, Queue, RodioBackend, BAND_COUNT, MAX_GAIN_DB, MIN_GAIN_DB};

/// One fetch of the account's YouTube Music history: the session it
/// belongs to (`session_gen`), when it was read (unix secs: local plays
/// after it are not on it yet) and its rows, newest first, as
/// (server period, track id). Tracks live in the catalog.
#[cfg(feature = "innertube")]
#[derive(Debug, Clone, Default)]
pub(crate) struct ServerHistorySnap {
    pub gen: u64,
    pub fetched_at: i64,
    pub rows: Vec<(yutu_core::ServerPeriod, String)>,
}

pub struct AppState {
    pub route: Route,
    pub search_query: String,
    pub results: SearchResults,
    /// Server-ordered All response for the current query (keystroke
    /// narrowed like `results`; the All tab renders it as-is).
    pub all_results: SearchAll,
    /// Searched artists and albums the artist and album pages resolve
    /// against (name, photo, channel, album cards). Every search merges
    /// in (newest copy wins) and nothing is dropped, so a page shows the
    /// latest data about its own artist and never loses it to a search
    /// for someone else.
    pub(crate) page_artists: Vec<Artist>,
    pub(crate) page_albums: Vec<Album>,
    pub queue: Queue,
    pub liked: HashSet<String>,
    /// Liked ids in add order (membership stays in `liked`).
    pub liked_order: Vec<String>,
    /// Disliked ("don't recommend") ids: membership plus add order below.
    pub disliked: HashSet<String>,
    /// Disliked ids in add order (membership stays in `disliked`).
    pub disliked_order: Vec<String>,
    pub history: Vec<String>,
    /// Timestamped play log, newest first (drives the History page).
    /// Capped in memory; the database keeps every play ever.
    pub history_full: Vec<HistoryEntry>,
    /// History page search text (in-memory only, never persisted).
    pub history_filter: String,
    /// Playlist detail search text (in-memory only, cleared on any
    /// navigation). Display-only: clicks still queue the full list.
    pub playlist_filter: String,
    /// History page render window (newest first; "Show more" pages in
    /// older plays). Full rows are built on every view, so an uncapped
    /// multi-thousand log stalls frames.
    pub history_limit: usize,
    pub volume: f32,
    /// Muted: the backend plays silence while `volume` (slider, session)
    /// stays untouched, so unmuting restores the exact level.
    pub muted: bool,
    pub status: String,
    pub user_playlists: Vec<Playlist>,
    pub playlist_seq: u64,
    /// Selected EQ preset name (persisted pref; restored at startup).
    /// "Custom" when the band gains match no built-in curve.
    pub eq_preset: String,
    /// Live EQ band gains in dB, band order matches `EQ_FREQUENCIES`
    /// (persisted pref as JSON; restored at startup). Preset buttons
    /// overwrite all ten; band sliders edit one and relabel to the
    /// matching preset (or "Custom").
    pub eq_gains: [f32; BAND_COUNT],
    /// EQ apply throttle: slider drags push at most one `af` re-init per
    /// 600 ms (each push rebuilds mpv's filter graph: a per-tick storm
    /// would stutter). `eq_cooldown_until` gates immediate pushes;
    /// `eq_dirty` defers the trailing edge to the Tick flush.
    pub eq_cooldown_until: Option<std::time::Instant>,
    pub eq_dirty: bool,
    /// EQ bypass toggle (persisted pref, default on). Off applies a
    /// flat chain but keeps `eq_gains` + labels, so the curve survives.
    pub eq_enabled: bool,
    /// EQ preamp in dB (pref `eq_preamp`, clamped like the bands): a
    /// gain stage in front of the bands, bypassed with them.
    pub eq_preamp: f32,
    /// Last persisted EQ curve (preset name, gains, bypass, preamp):
    /// the Tick saver writes prefs on change, so drags settle without
    /// storms.
    pub eq_saved: Option<(String, [f32; BAND_COUNT], bool, f32)>,
    /// Volume leveling (persisted pref, default off): an mpv loudness
    /// stage after the EQ so every song plays near one loudness.
    pub volume_leveling: bool,
    /// Karaoke (persisted pref, default off): songs play with their
    /// vocals separated and lowered to [`Self::karaoke_vocals`].
    pub karaoke: bool,
    /// Karaoke vocals level `0.0..=1.0` (1 = as mixed).
    pub karaoke_vocals: f32,
    /// Last persisted karaoke pair: the Tick saver writes on change, so
    /// slider drags settle without a write per step.
    pub karaoke_saved: Option<(bool, f32)>,
    /// Karaoke engine download (first enable).
    pub(crate) karaoke_setup: crate::KaraokeSetup,
    /// Download generation (stale progress drops).
    pub(crate) karaoke_gen: u64,
    /// What the engine does for the song playing (polled on Tick).
    pub(crate) karaoke_engine: crate::KaraokeEngineState,
    /// The Now Playing menu shows its Vocals page (the level slider).
    pub(crate) karaoke_menu_vocals: bool,
    /// Karaoke's model runs on the CPU (`karaoke_cpu` pref, default
    /// off: the GPU first).
    pub karaoke_cpu: bool,
    /// The GPU could not run karaoke, so the CPU took over
    /// (`karaoke_gpu_failed` pref; cleared by trying the GPU again).
    pub karaoke_gpu_alert: bool,
    /// Lower only the lead vocal (`karaoke_lead` pref, default off: all
    /// vocals): the KARA_2 model, downloaded when first picked.
    pub karaoke_lead: bool,
    /// Logarithmic volume slider (`log_volume` pref, off by default):
    /// equal slider steps are equal dB steps on local output.
    pub log_volume: bool,
    /// Windows 11 backdrop behind the main window (`window_backdrop`
    /// pref, off by default; the setting shows on Windows only).
    pub window_backdrop: yutu_core::backdrop::WindowBackdrop,
    /// What `backdrop_sync` last asked DWM for: the main window, the
    /// pick and its dark mode. A new window or a light/dark switch
    /// asks again.
    pub backdrop_asked: Option<(iced::window::Id, yutu_core::backdrop::WindowBackdrop, bool)>,
    /// Windows draws the picked backdrop (false while off, and when
    /// this Windows refused it): the main window clears see-through.
    pub backdrop_live: bool,
    /// Seek-bar drag preview in seconds (Some while held): display only
    /// (time label, lyrics, MPRIS follow it). The backend seek and the
    /// auto-advance wait for release; in-memory only, never persisted.
    pub seek_drag: Option<f32>,
    /// Last preview motion (orphaned drags, e.g. a layout switch that
    /// dropped the canvas flag, expire from Tick instead of gating the
    /// advance forever).
    pub seek_drag_at: Option<std::time::Instant>,
    /// The drag paused playback (resume on release only in this case).
    pub seek_paused: bool,
    /// Scrobble toggle (`scrobble_enabled` pref; see `scrobbling.rs`).
    pub scrobble_enabled: bool,
    /// ListenBrainz user token (keychain; never logged).
    pub scrobble_lb_token: String,
    pub(crate) paused: bool,
    pub(crate) audio: Option<AudioOut>,
    /// Last Tick-observed playback position (drives the progress bar).
    pub(crate) position_secs: f64,
    /// Track id currently being fetched (stale arrivals are dropped).
    pub(crate) loading_track: Option<String>,
    /// Resolved stream URLs by track id: (url, expire_unix). Fresh hits
    /// play instantly: back/prev/replay never re-resolve.
    pub(crate) url_cache: HashMap<String, (String, u64)>,
    /// Next song's stream, resolved early (played instantly on advance).
    pub(crate) prefetched: Option<(String, String)>,
    /// Next song's audio, downloaded early (`preload.rs`).
    pub(crate) preload: crate::preload::Preload,
    /// Lyrics by (track id, provider) + in-flight fetches. Every provider
    /// is fetched up front in parallel when a song starts, so the drawer
    /// `< >` stepper switches instantly with no reload flash, and the
    /// automatic pick can compare them (`lyrics_display_entry`).
    pub(crate) lyrics_cache: HashMap<(String, LyricsProvider), LyricsResult>,
    pub(crate) lyrics_loading: HashSet<(String, LyricsProvider)>,
    /// Provider picked by the drawer/page `< >` stepper, per track: a
    /// pinned track shows only that provider's result (loading, or the
    /// no-lyrics state when it has none). Unpinned tracks pick the
    /// richest result automatically (`lyrics_display_entry`). Capped;
    /// a dropped pin goes back to automatic.
    pub(crate) lyrics_manual: HashMap<String, LyricsProvider>,
    /// When each track's lyrics fetches started: the automatic pick
    /// waits up to `LYRICS_AUTO_WAIT` for a richer provider still in
    /// flight before showing a poorer one.
    pub(crate) lyrics_started: HashMap<String, std::time::Instant>,
    /// Romaji under Japanese lyrics (persisted `lyrics_romaji` pref).
    pub(crate) lyrics_romaji: bool,
    /// Report plays to YouTube Music (persisted `report_plays` pref,
    /// on by default; see `play_report.rs`).
    pub(crate) report_plays: bool,
    /// The queue follows the account (persisted `sync_queue` pref, on by
    /// default; see `cloud_queue.rs`).
    pub(crate) cloud: crate::cloud_queue::CloudSync,
    /// Hide songs YouTube Music marks explicit (persisted
    /// `hide_explicit` pref, off by default; see `explicit.rs`).
    pub(crate) hide_explicit: bool,
    /// Songs saved on this device (`downloads.rs`).
    pub(crate) downloads: crate::downloads::Downloads,
    pub(crate) connection: crate::connection::Connection,
    /// Library page state (`library_page.rs`).
    pub(crate) library_page: crate::library_page::LibraryPage,
    /// Discord Rich Presence (persisted `discord_presence` pref, off by
    /// default; see `discord_presence.rs`).
    pub(crate) discord_presence: bool,
    /// Autoplay switch (persisted `autoplay` pref, on by default; see
    /// `autoplay.rs`).
    pub(crate) autoplay_enabled: bool,
    /// Seconds of real playback heard in the current load.
    pub(crate) report_listened: f64,
    /// The current load already reached its report point.
    pub(crate) report_sent: bool,
    /// Seconds of real playback heard in the current load, for
    /// scrobbling (`scrobbling.rs`).
    pub(crate) scrobble_listened: f64,
    /// When the current load was first heard (the scrobble timestamp).
    pub(crate) scrobble_started_at: Option<i64>,
    /// The current load already reached its scrobble point.
    pub(crate) scrobble_sent: bool,
    /// "Now playing" already went out for the current load.
    pub(crate) now_playing_sent: bool,
    /// ListenBrainz ids of songs announced this session (track id to
    /// `recording_msid`), for love/hate without a lookup.
    pub(crate) lb_msids: std::collections::HashMap<String, String>,
    /// Love/hate score last sent per song this session (1, -1 or 0).
    pub(crate) lb_feedback: std::collections::HashMap<String, i8>,
    /// Dictionary setup progress for the romaji option.
    pub(crate) romaji_setup: RomajiSetup,
    /// Romanized lyric lines keyed by line text (`None`: nothing to
    /// romanize), filled when lyrics land, read by every lyrics view.
    pub(crate) romaji_lines: HashMap<String, Option<crate::romaji::RomajiLine>>,
    /// Lines waiting for the next romanize job (see `romaji.rs`).
    pub(crate) romaji_queue: Vec<String>,
    /// The dictionary was set up (or a job ran) this session.
    pub(crate) romaji_dict_checked: bool,
    /// Lyrics follow: auto-scroll the drawer so the current verse stays
    /// centered. Manual scrolling disengages (proximity, seek, or track
    /// change re-engages); never persisted.
    pub(crate) lyrics_follow: bool,
    /// Last followed (track id, verse index): detects track/verse
    /// changes so snaps fire once per change, never per tick.
    pub(crate) lyrics_follow_at: Option<(String, usize)>,
    /// Last issued follow target (drawer y): tells manual scrolls apart
    /// from our own snaps (snaps land exactly, so they never trip it).
    /// Unclamped (negative for verses near the top): readers clamp it
    /// with `clamp_follow`, steps to the next verse add to it as is.
    pub(crate) lyrics_target: f32,
    /// Commanded scroll offsets not yet superseded by a later echo,
    /// newest first: glide echoes match one of these exactly, so only
    /// real user scrolls disengage follow. Every pending command is
    /// kept (capped at [`LYRICS_CMDS_CAP`]), not just the last few: a
    /// stall can run many glide ticks before the scrollable reports
    /// back, and a dropped command's late echo would read as a user
    /// scroll. A user scroll bit-exactly equal to one is negligible.
    pub(crate) lyrics_cmds: std::collections::VecDeque<f32>,
    /// Browser-style back/forward stacks (Route history, capped).
    pub(crate) nav_back: Vec<Route>,
    pub(crate) nav_forward: Vec<Route>,
    /// Page scroll saved with each history entry (parallel to
    /// `nav_back` / `nav_forward`): Back/Forward bring it back like a
    /// browser, new pages open at the top.
    pub(crate) nav_back_scroll: Vec<f32>,
    pub(crate) nav_forward_scroll: Vec<f32>,
    /// Body scroll the next `update` commands (set by navigation).
    pub(crate) body_scroll_to: Option<f32>,
    /// Memoized Discovery shelves (weekly mix, forgotten): ranking scans the whole catalog plus a
    /// history query, so views read this instead of recomputing per
    /// frame. Refreshed on navigation and on Tick while visible.
    pub(crate) discovery_shelves: DiscoveryShelves,
    /// Input fingerprint and time of the last shelf refresh: Tick
    /// skips the ranking (catalog scans plus SQLite history reads on
    /// the GUI thread) while the inputs are unchanged.
    pub(crate) discovery_shelves_key: Option<(u64, std::time::Instant)>,
    /// Queue id order before shuffle was turned on. Toggling off restores
    /// it (ids added while shuffled append at the end); the playing song
    /// never skips: [`Queue::reorder`] retargets its index by identity.
    pub(crate) pre_shuffle: Option<Vec<String>>,
    /// Current track when shuffle turned on (id + occurrence rank): if it
    /// is still current at restore time, this exact occurrence is
    /// re-seated (`reorder` alone retargets duplicates by first match).
    pub(crate) pre_shuffle_cur: Option<(String, usize)>,
    /// Suggestion popup: texts + generation + visibility.
    pub(crate) suggest: Vec<String>,
    pub(crate) suggest_gen: u64,
    pub(crate) show_suggest: bool,
    /// Keyboard highlight into the open suggest popup (`None` = the
    /// query itself submits on Enter). Indexes text suggestions first,
    /// then the top-track rows; reset on every query change.
    pub(crate) suggest_idx: Option<usize>,
    /// Text rows from the account's search history (text -> the
    /// token that removes it), filled from every suggestion answer:
    /// those rows show the history icon and the trash button.
    pub(crate) history_tokens: HashMap<String, String>,
    /// Searches removed from history this run, kept out of later
    /// answers while the server catches up.
    pub(crate) history_removed: HashSet<String>,
    /// Pasted link / id / `@name` in the search field: the songs,
    /// albums, artists or playlists it names (the popup's first rows,
    /// Enter plays or opens the first), the link still being looked
    /// up, a lookup that found nothing, and the generation that drops
    /// answers for an older query.
    pub(crate) link_hits: Vec<LinkHit>,
    pub(crate) link_lookup: Option<yutu_core::MusicLink>,
    pub(crate) link_missing: bool,
    pub(crate) link_gen: u64,
    /// Enter pressed while the link was still loading: it plays or
    /// opens the first row once the lookup lands.
    pub(crate) link_enter_pending: bool,
    /// Last persisted queue snapshot (changed-identity check for the Tick
    /// saver: queue writes land within one tick, positions within 30s).
    pub(crate) queue_saved: Option<QueueSnapshot>,
    /// Last queue save time (positions refresh at most every 30s).
    pub(crate) queue_saved_at: Option<std::time::Instant>,
    /// Saved position to seek after a restored queue starts playing
    /// (dropped on any other load or failure).
    pub(crate) pending_resume: Option<f64>,
    /// User seek requested while the track was still resolving
    /// (mpv has no file yet, so an immediate seek fails). Remembered
    /// and applied once the load lands, instead of erroring.
    pub(crate) pending_seek: Option<f64>,
    /// Startup autoload in flight: the restored track buffers paused
    /// at the saved position, so the first play/seek is instant.
    /// Successful landings pause the backend instead of playing;
    /// any explicit user transport clears it (the user took over).
    pub(crate) autoload: bool,
    /// A session restore is waiting for its first play (the play button
    /// loads the saved track instead of resuming an empty backend).
    pub(crate) restored_pending: bool,
    /// Opt-in control socket listener (`--control` / `YUTU_CONTROL=1`),
    /// set once at startup.
    pub(crate) control_enabled: bool,
    /// Context menu open for this track id (None = closed).
    pub(crate) context_menu: Option<String>,
    /// The playlist row copy the open song menu belongs to (set only by
    /// playlist page rows), so removing acts on that copy alone.
    pub(crate) context_entry: Option<PlaylistEntry>,
    /// Playlist menu open for this playlist id (None = closed).
    pub(crate) pl_menu: Option<String>,
    /// Selector menu open (None = closed): sort picks and settings picks
    /// share one dropdown idiom.
    pub(crate) sort_menu: Option<SelectMenu>,
    /// Search collection menu open (None = closed).
    pub(crate) coll_menu: Option<CollectionMenu>,
    /// Cursor position frozen when the menu opened (the menu must not
    /// chase the mouse while the user aims at it).
    pub(crate) menu_at: Option<iced::Point>,
    /// Last cursor position (window coords: anchors the context menu).
    pub(crate) cursor: Option<iced::Point>,
    /// Last window size (clamps the context menu on screen).
    pub(crate) window: Option<iced::Size>,
    /// Pinned sidebars stay open; unpinned ones reveal on edge hover.
    pub(crate) sidebar_pinned: bool,
    pub(crate) right_pinned: bool,
    /// Latched hover states (updated in `CursorMoved`; see `sidebar_open`).
    pub(crate) sidebar_latched: bool,
    pub(crate) right_latched: bool,
    /// Animated sidebar widths (ease toward the open/closed targets).
    pub(crate) sidebar_w: f32,
    pub(crate) right_w: f32,
    /// Bottom drawer (Now Playing + lyrics): open flag + slide 0..1.
    pub(crate) drawer_open: bool,
    pub(crate) drawer_anim: f32,
    /// Now Playing fills the whole window (window fullscreen, no
    /// panels or header; the player bar slides up on hover at the
    /// bottom). Only while the drawer is open: closing it leaves
    /// fullscreen. This is the target; `np_fs_anim` glides toward it.
    pub(crate) np_fullscreen: bool,
    /// Fullscreen progress 0..1: panels, header and player bar slide
    /// away as it grows (one layout tree at every value).
    pub(crate) np_fs_anim: f32,
    /// The main window is in fullscreen mode. Set on entry right away;
    /// on exit cleared once `np_fs_anim` is back to 0 (the chrome
    /// slides back first, then the window shrinks).
    pub(crate) np_window_full: bool,
    /// Main window size before it went fullscreen (Now Playing or
    /// video): a main window reopened fullscreen after the mini player
    /// leaves fullscreen at this size, not the screen's.
    pub(crate) windowed_size: Option<iced::Size>,
    /// Fullscreen hover player bar slide 0 (hidden) .. 1 (shown).
    pub(crate) np_fs_bar: f32,
    /// The player bar's volume card is open: it keeps the fullscreen
    /// hover bar up while the cursor travels to the card above it.
    pub(crate) volume_popup_open: bool,
    /// Fullscreen top controls reveal, 0..1 (`np_fs_top_target`).
    pub(crate) np_fs_top: f32,
    /// Fullscreen Song / Video switch and hero heart reveals, 0..1.
    pub(crate) np_fs_face: f32,
    pub(crate) np_fs_heart: f32,
    /// Cover play / pause glyph fade, 0..1 (`np_art_hover_target`).
    pub(crate) np_art_hover: f32,
    /// Now Playing tab panel, 1 open .. 0 cover only (`np_panel_target`).
    pub(crate) np_panel: f32,
    /// Search fields grow while focused: focus flags come from the
    /// focus probe (Iced 0.14 text inputs have no focus callbacks),
    /// and the 0..1 expand values ease toward them on `Animate`.
    pub(crate) search_focused: bool,
    pub(crate) search_expand: f32,
    pub(crate) pl_search_focused: bool,
    pub(crate) pl_search_expand: f32,
    /// Animation prefs (in-memory; never persisted): master toggle plus
    /// a duration in ms for panel glides.
    pub(crate) animations_enabled: bool,
    pub(crate) anim_ms: u64,
    /// Display font pick (persisted pref `font_family`; relaunch to
    /// apply, since the renderer font is fixed at startup).
    pub(crate) font_family: FontFamily,
    /// Theme catalog: built-ins then user files (`themes.rs`).
    pub(crate) themes: Vec<yutu_core::theme::Theme>,
    /// User theme files that could not be read (Settings note).
    pub(crate) theme_failures: Vec<yutu_core::theme::LoadFailure>,
    /// Theme pick (persisted pref `theme`): a theme id or `system`.
    pub(crate) theme_pick: String,
    /// Follow-system pair (prefs `theme_light` / `theme_dark`).
    pub(crate) theme_light: String,
    pub(crate) theme_dark: String,
    /// The OS asks for light mode (from iced's system theme events).
    pub(crate) system_light: bool,
    /// Accent from album art: `None` follows the theme's default
    /// (pref `accent_from_art`).
    pub(crate) accent_from_art: Option<bool>,
    /// Accent picked from the playing song's cover, when one was found.
    pub(crate) art_accent: Option<yutu_core::theme::Rgba>,
    /// Cover URL `art_accent` was read from (stale results are dropped).
    pub(crate) art_accent_url: Option<String>,
    /// The active theme's background picture, icons and font pref
    /// (`theme_assets.rs`).
    pub(crate) theme_assets: crate::theme_assets::ThemeAssets,
    /// Better Lyrics theme list and import.
    pub(crate) theme_store: crate::better_lyrics_themes::ThemeStore,
    pub(crate) theme_grid: crate::theme_grid::ThemeGrid,
    /// Decoded classic skin of the active theme (path + modification
    /// time as the cache key), drawn by the mini player.
    pub(crate) classic: Option<(
        (std::path::PathBuf, u128),
        std::sync::Arc<crate::classic::ClassicAssets>,
    )>,
    /// Classic window scale (pref `skin_scale`, 1 to 4; corner drag).
    pub(crate) skin_scale: f32,
    /// Classic equalizer / playlist windows shown (prefs `skin_eq`,
    /// `skin_pl`).
    pub(crate) skin_eq: bool,
    pub(crate) skin_pl: bool,
    /// Classic windows shaded (prefs `skin_*_shade`), and the time
    /// display counting down (pref `skin_remaining`).
    pub(crate) skin_main_shade: bool,
    pub(crate) skin_eq_shade: bool,
    pub(crate) skin_pl_shade: bool,
    pub(crate) classic_remaining: bool,
    /// Windowshade VU meter, left / right (0..1, smoothed).
    pub(crate) classic_vis: crate::classic::ClassicVis,
    /// A compositor-driven (Hyprland) resize of the classic window is
    /// running: when the last size change arrived.
    pub(crate) classic_native_resize: Option<std::time::Instant>,
    /// Title marquee position (characters scrolled).
    pub(crate) classic_marquee: u32,
    /// Accent glide on song change: the accent it started from and when.
    pub(crate) accent_glide: Option<(yutu_core::theme::Rgba, std::time::Instant)>,
    /// UI language (persisted pref `language`; system locale on first
    /// launch; applies instantly, views read it every frame).
    pub(crate) language: Language,
    /// UI scale 0.8..=1.5 (persisted pref `ui_scale`; instant via
    /// the application scale factor).
    pub(crate) ui_scale: f32,
    /// Installed families for the font picker (async startup scan;
    /// empty until it lands).
    pub(crate) system_font_rows: Vec<String>,
    /// Picker rows (pinned heads plus installed families): rebuilt
    /// when the scan lands, borrowed by the view (never rebuilt or
    /// cloned per frame).
    pub(crate) font_rows: Vec<String>,
    /// Live artist top songs: server-ranked ids per channel id (play
    /// counts included). Merged into the catalog on arrival; views
    /// prefer these over the alphabetical catalog fallback. Holds the
    /// head 5 until "Show all" swaps in the full shelf.
    pub(crate) artist_top: HashMap<String, Vec<String>>,
    /// Channels whose full ranked shelf has landed (see
    /// [`Self::artist_full_task`]): the expanded view reads all rows,
    /// the collapsed head reads the first 5.
    pub(crate) artist_full: HashSet<String>,
    /// Song count the server states for a channel's full list ("150
    /// songs"): the artist header shows it in place of the local
    /// catalog count. Dropped with the list on eviction.
    pub(crate) artist_full_count: HashMap<String, u32>,
    /// Live album tracklists: `track_no`-ordered ids per album browse
    /// id. Same merge-then-prefer rule as [`Self::artist_top`].
    pub(crate) album_live: HashMap<String, Vec<String>>,
    /// Live search-result playlist tracklists (server order) per
    /// playlist id, plus the hit metadata captured on open so the
    /// page header survives later searches replacing `results`.
    pub(crate) remote_playlist_live: HashMap<String, Vec<String>>,
    pub(crate) remote_playlist_live_order: Vec<String>,
    pub(crate) remote_playlist_meta: HashMap<String, yutu_core::PlaylistHit>,
    /// Songs YouTube Music counts in a synced playlist but sends no
    /// playable row for (private, deleted or copyright-removed videos):
    /// header count minus rows read, per playlist id, only when above
    /// zero. Set on every sync that reads the count; persisted in the
    /// `playlist_unavailable` pref. The playlist header shows an info
    /// icon explaining the gap.
    pub(crate) playlist_unavailable: HashMap<String, usize>,
    /// In-flight search-result playlist fetch (playlist id).
    pub(crate) remote_playlist_loading: Option<String>,
    /// Route-to-browse aliases (name/title routes → channel/album
    /// browse ids): written at fetch launch and arrival, so cached
    /// lists survive later searches replacing `results` (which the
    /// resolvers read first). Plain overwrites (latest wins); tiny
    /// strings, so no cap needed unlike the lists below.
    pub(crate) artist_alias: HashMap<String, String>,
    pub(crate) album_alias: HashMap<String, String>,
    /// Insertion order for the two live-list maps above (FIFO eviction
    /// past the cap; `HashMap` alone cannot age keys).
    pub(crate) artist_top_order: Vec<String>,
    pub(crate) album_live_order: Vec<String>,
    /// In-flight detail fetches (channel / album browse id): arrival
    /// clears only its own marker, so quick page hops never strand it.
    pub(crate) artist_loading: Option<String>,
    pub(crate) album_loading: Option<String>,
    /// In-flight full-shelf fetch (expanded artist page): separate
    /// marker so a late head arrival never cancels or is cancelled by
    /// the expand fetch.
    pub(crate) artist_full_loading: Option<String>,
    /// In-flight bare-name resolves (route id): one scoped search at
    /// a time per kind, chained into the list fetch on success.
    pub(crate) artist_resolving: Option<String>,
    pub(crate) album_resolving: Option<String>,
    /// Album/artist menu action waiting on its fetch (instant menus).
    pub(crate) pending_menu: Option<PendingMenu>,
    /// Slow action in flight (mix, playlist or album fetch): drives the
    /// spinner where it started and in the play button (`pending.rs`).
    pub(crate) pending: Option<PendingAction>,
    /// Every shelf of an artist page (Albums, Singles & EPs, Videos,
    /// Featured on, ...) per channel id, server order. Capped like the
    /// live lists (FIFO via `artist_pages_order`).
    pub(crate) artist_pages: HashMap<String, yutu_core::ArtistPage>,
    /// The YouTube Music home feed (`home_feed.rs`).
    pub(crate) home_feed: crate::home_feed::HomeFeed,
    /// YouTube Music's Explore pages (`explore.rs`).
    pub(crate) explore: crate::explore::Explore,
    /// Home's top glow: a gradient picked once per launch
    /// (`home_backdrop.rs`), rastered once.
    pub(crate) home_backdrop: crate::home_backdrop::HomeGlow,
    /// Lava lamp clock (seconds the glows' blobs have moved) and its
    /// last tick (`lava.rs`).
    pub(crate) lava_t: f32,
    pub(crate) lava_at: Option<std::time::Instant>,
    /// Live song visualizer clock (`live_vis.rs`) and its last tick.
    pub(crate) live_vis_t: f32,
    pub(crate) live_vis_at: Option<std::time::Instant>,
    /// A visualizer was drawn in the last main window frame (set by
    /// the view, gates the clock).
    pub(crate) live_vis_drawn: std::cell::Cell<bool>,
    /// The main window has focus (the glows only move then).
    pub(crate) main_focused: bool,
    /// Pixel that makes iced evict off-screen covers from the GPU.
    pub(crate) image_sweep: crate::image_sweep::ImageSweep,
    pub(crate) artist_pages_order: Vec<String>,
    /// In-flight shelf page fetch (channel id).
    pub(crate) artist_page_loading: Option<String>,
    /// "More" grids (full discography) per `browse_id` + params key.
    pub(crate) artist_grids: HashMap<String, Vec<yutu_core::ShelfItem>>,
    /// In-flight grid fetch (grid key).
    pub(crate) artist_grid_loading: Option<String>,
    /// Page a reload started on: it shows its skeleton while that
    /// reload is in flight (`reload.rs`).
    pub(crate) reloading: Option<Route>,
    /// Albums and artists met on artist shelves (browse id -> card),
    /// so album and artist pages, menus and headers resolve them like
    /// search hits after later searches replace `results`.
    pub(crate) album_meta: HashMap<String, Album>,
    pub(crate) artist_meta: HashMap<String, Artist>,
    /// Drawer lyrics scroll offset (sticky compact header past 200px).
    pub(crate) drawer_scroll: f32,
    /// Measured drawer lyrics viewport height (the scrollable's own
    /// bounds, reported with every scroll and every resize). None
    /// until the first report; follow centering falls back to a
    /// window-height estimate then.
    pub(crate) drawer_view_h: Option<f32>,
    /// Measured drawer lyrics content height (reported with the
    /// viewport). Bounds the follow target, and a change marks a
    /// layout echo (rows resizing), never a user scroll.
    pub(crate) drawer_content_h: Option<f32>,
    /// A verse resize was running on the last animation frame: probe
    /// the followed verse once more on the settled layout.
    pub(crate) lyric_probe_settle: bool,
    /// Drawer offset where the follow scroll of the running verse
    /// change started (it eases on the verse resize clock from here).
    pub(crate) lyrics_glide_from: Option<(std::time::Instant, f32)>,
    /// Verse `lyrics_target` was computed for (estimate, measurement or
    /// step): the next verse steps from it only when it matches.
    pub(crate) lyrics_target_for: Option<(String, usize)>,
    /// Scrollbar fade per scrollable key (last motion + opacity 0..1):
    /// scroll motion lights the bar, the ticker fades it after idle.
    /// Never persisted; missing keys read as invisible.
    pub(crate) scroll_hint: HashMap<String, (std::time::Instant, f32)>,
    /// Scroll y offset per scrollable key: drives lazy art visibility
    /// (the component fetches only what the viewport covers).
    pub(crate) scroll_offsets: HashMap<&'static str, f32>,
    /// Last viewport per drag-target scrollable (queue list, page body):
    /// window-space bounds plus offset and content height, republished
    /// by the widget on every redraw that changes them. Drives the edge
    /// auto-scroll while a row drag is live.
    pub(crate) scroll_views: HashMap<&'static str, ScrollView>,
    /// Position of every sideways strip seen, by strip id, and the ones
    /// an arrow press is sliding (`strips.rs`).
    pub(crate) strips: HashMap<String, crate::strips::StripPos>,
    pub(crate) strip_glides: HashMap<String, crate::strips::StripGlide>,
    /// The expanded queue list was on screen after the last update.
    /// The collapsed rail is a different widget tree, so the list's
    /// scrollable is rebuilt (at the top) each time the panel expands:
    /// the rising edge anchors it on the live song (`queue_anchor_y`).
    pub(crate) queue_list_shown: bool,
    /// Last fetched scroll bucket per key (scroll storms collapse).
    pub(crate) art_buckets: HashMap<&'static str, i64>,
    /// Last art sweep per key (minimum gap between sweeps, per list).
    pub(crate) art_sweep_at: HashMap<&'static str, std::time::Instant>,
    /// Last artwork dir prune (bounded on-disk cache).
    pub(crate) art_pruned_at: Option<std::time::Instant>,
    /// Autoplay tail belongs to this seed (stale arrivals drop).
    pub(crate) autoplay_for: Option<String>,
    /// Spotify-style split: manual queue (user picks) plays first, then
    /// this radio-picked tail ("Next up"). Never persisted.
    pub(crate) autoplay: Vec<Track>,
    /// Queue row under the cursor (right panel hover reveals its remove).
    pub(crate) hovered_queue: Option<usize>,
    /// History-page row under the cursor (per-row index, like the
    /// queue: repeat plays share a track id).
    pub(crate) hovered_history: Option<usize>,
    /// Cursor over a row remove button (presses there must never arm a
    /// drag: slipping off delete must not become a reorder).
    pub(crate) hover_remove: Option<usize>,
    /// Track-row hover by id (reveals full-row highlight where lists are
    /// not index-stable: search/library/discovery rows). Recent has its
    /// own hover so the same track in the sidebar and the center never
    /// light up together.
    pub(crate) hovered_track: Option<String>,
    /// Search collection hover by id (album/artist/playlist rows).
    pub(crate) hovered_album: Option<String>,
    pub(crate) hovered_artist: Option<String>,
    pub(crate) hovered_search_playlist: Option<String>,
    /// Autoplay row under the cursor (same reveal, separate index space).
    pub(crate) hovered_auto: Option<usize>,
    /// Autoplay row whose buttons the cursor is over (no drag arming).
    pub(crate) hover_auto_actions: Option<usize>,
    /// Right-panel drag in progress (row press to slot hover to release).
    pub(crate) drag: Option<DragState>,
    /// Press snapshot for click detection (cleared on every release).
    pub(crate) press_snap: Option<PressSnap>,
    /// Sidebar playlist under the cursor (hover play affordance).
    pub(crate) hovered_playlist: Option<String>,
    /// Last committing reorder time: a shared press/release with the
    /// drop eats the row click that follows it (150ms window).
    pub(crate) just_reordered_at: Option<std::time::Instant>,
    /// Eased drop-slot gap 0..1 (opens room for the ghost chip).
    pub(crate) drag_gap: f32,
    /// Recent playback/fetch failures (capped, surfaced in Settings).
    pub(crate) error_log: Vec<String>,
    /// Manual position clock deadline after a user seek (anti-flicker).
    pub(crate) seek_hold_until: Option<std::time::Instant>,
    /// A seek landed while paused (backend clock stays stale until resume).
    pub(crate) paused_seek: bool,
    /// Last Tick instant (drives the manual clock during a seek hold).
    pub(crate) last_tick: Option<std::time::Instant>,
    /// Smoothed frames-per-second for the debug readout (0 = unmeasured).
    pub(crate) fps: f32,
    /// Last frame instant the meter saw (EMA needs the interval).
    pub(crate) last_frame: Option<std::time::Instant>,
    /// Last view() build cost in milliseconds (FPS readout, flag only).
    #[cfg(feature = "debug-panel")]
    pub(crate) view_build_ms: std::cell::Cell<f32>,
    /// Cleanup-modal entrance 0..1 (slides up from below while the
    /// ticker runs, snaps when animations are off). Shared by every
    /// modal dialog.
    pub(crate) modal_anim: f32,
    /// Playlist awaiting a delete/keep decision (modal). `None` hides
    /// the dialog; the menu row arms it, the dialog confirms it.
    pub(crate) pending_playlist_delete: Option<String>,
    /// Playlist awaiting a rename (modal). `None` hides the dialog;
    /// the menu row arms it with the current title in
    /// `rename_playlist_name`, the dialog confirms it.
    pub(crate) pending_playlist_rename: Option<String>,
    /// Rename dialog input (prefilled on arm, edited per keystroke).
    pub(crate) rename_playlist_name: String,
    /// New-playlist dialog (create or import). `None` hides it.
    pub(crate) new_playlist: Option<NewPlaylistForm>,
    /// Import fetch generation: bumped on every submit and close so a
    /// late fetch for a dismissed dialog never creates a playlist.
    pub(crate) new_playlist_gen: u64,
    /// Self-update probe in flight (About spinner + startup check).
    pub(crate) update_checking: bool,
    /// Manual check requested (the silent startup probe reports only
    /// newer releases; manual checks also confirm up-to-date).
    pub(crate) update_manual: bool,
    /// A probe completed at least once (drives the up-to-date line).
    pub(crate) update_checked: bool,
    /// Latest release when it is newer than this build (`None` clears
    /// on up-to-date or failed probes, so stale badges never linger).
    pub(crate) update_available: Option<UpdateInfo>,
    /// Update modal open for this release (`None` hides it). Armed by
    /// the silent startup probe, never by manual checks (those report
    /// inline in the settings row + status).
    pub(crate) pending_update: Option<UpdateInfo>,
    /// The open modal's release notes, parsed once when it opens.
    pub(crate) update_notes: Vec<iced::widget::markdown::Item>,
    /// Install phase for the modal progress UI (`Idle` otherwise).
    pub(crate) update_phase: UpdatePhase,
    /// Download progress: `(bytes, total)` (`None` total reads as
    /// indeterminate).
    pub(crate) update_progress: Option<(u64, Option<u64>)>,
    /// Download/install generation: dismissing the modal bumps it so
    /// stale progress and arrivals drop instead of reopening work.
    pub(crate) update_gen: u64,
    /// Omitted release tag (persisted `update_skipped_tag` pref): the
    /// auto-modal never shows it again; manual checks still report it.
    pub(crate) update_skipped_tag: Option<String>,
    /// Sign-out confirm dialog open (Settings row arms it).
    #[cfg(feature = "innertube")]
    pub(crate) pending_signout: bool,
    /// Library-choice dialog (sign-in over a local library).
    #[cfg(feature = "innertube")]
    pub(crate) pending_import_choice: Option<ImportChoicePrompt>,
    /// Library choice made for the sign-in window now open: applied
    /// only once it signs in, dropped on cancel or failure.
    #[cfg(feature = "innertube")]
    pub(crate) sign_in_choice: Option<ImportChoice>,
    /// The running import was started with "Keep my playlists": its
    /// base reconcile turns synced lists missing from the account into
    /// device-only copies instead of pruning them. Consumed there.
    #[cfg(feature = "innertube")]
    pub(crate) import_keep_local: bool,
    /// Device-only playlists whose upload to YouTube Music is in flight
    /// (the header reads "Uploading", the menu hides Upload).
    #[cfg(feature = "innertube")]
    pub(crate) uploading_playlists: HashSet<String>,
    /// Server playlists the user stopped syncing (persisted, see
    /// `LibraryStore::unsynced_playlists`): imports and syncs skip them.
    #[cfg(feature = "innertube")]
    pub(crate) unsynced_playlists: HashSet<String>,
    /// Cast picker + session (`cast.rs`).
    #[cfg(feature = "cast")]
    pub(crate) cast: crate::cast::CastUi,
    /// Song / Video switch, the buffered music video and its windows.
    pub(crate) video: crate::video_view::VideoUi,
    /// Recognize song dialog + run (`recognize.rs`).
    #[cfg(feature = "recognize")]
    pub(crate) recognize: crate::recognize::RecognizeUi,
    /// Song / album / artist info dialog and its reads (`info.rs`).
    pub(crate) info: crate::info::InfoUi,
    pub(crate) np_tabs: crate::np_tabs::NpTabsUi,
    /// Lyrics translation (`lyrics_translate.rs`).
    pub(crate) translate: crate::lyrics_translate::TranslateUi,
    /// Header account button: menu, signed-in profile (`account.rs`).
    pub(crate) account: crate::account::AccountUi,
    /// Settings dialog (`settings.rs`).
    pub(crate) settings: crate::settings::SettingsUi,
    /// Keyboard shortcuts (`keybinds.rs`, the `keybinds` pref).
    pub(crate) keymap: crate::keybinds::Keymap,
    /// Shortcut keycaps on the controls while Alt is held (`key_hint.rs`).
    pub(crate) key_hints: bool,
    /// Add to playlist dialog (`save_to_playlist.rs`).
    pub(crate) save: crate::save_to_playlist::SaveUi,
    /// Scrobbling credentials dialog open (Settings button).
    /// Artwork by thumbnail URL (iced image handles) + in-flight set.
    /// In-memory artwork handles with their fetch time: entries older
    /// than the TTL read as missing (see [`art_mem`]); the count cap
    /// still bounds the map, expiry only decides what renders.
    pub(crate) artwork: HashMap<String, (iced::widget::image::Handle, std::time::Instant)>,
    pub(crate) artwork_loading: HashSet<String>,
    /// Now Playing backdrops: cover URL to a tiny (8x8) downscale that
    /// the drawer stretches with linear filtering into soft color blobs.
    pub(crate) art_blur: HashMap<String, iced::widget::image::Handle>,
    /// Light and dark tones of each decoded glow (`art_tones`), so the
    /// backdrop veils can keep text readable over bright or dark art.
    pub(crate) art_blur_tone: HashMap<String, (yutu_core::theme::Rgba, yutu_core::theme::Rgba)>,
    /// Lava blobs drifting over each decoded glow (`lava.rs`).
    pub(crate) art_lava: HashMap<String, crate::lava::Lava>,
    pub(crate) art_blur_loading: HashSet<String>,
    /// Failed artwork URLs with the failure instant: sketchy or removed
    /// covers are not refetched for a cooldown (stops retry loops when
    /// completion chaining re-scans the visible screenful).
    pub(crate) artwork_failed: HashMap<String, std::time::Instant>,
    /// Ids whose metadata probe came back empty, with the instant:
    /// unresolvable videos are not re-probed for a cooldown.
    pub(crate) hydrate_cooldown: HashMap<String, std::time::Instant>,
    /// Ids with a metadata probe in flight (dedups lazy batches
    /// across navigations and ticks: no repeat fetch while pending).
    pub(crate) hydrating: HashSet<String>,
    /// Ids with a length probe in flight (rows from sources that carry
    /// no duration: see [`Self::duration_tasks`]).
    pub(crate) duration_probing: HashSet<String>,
    /// Ids whose length probe answered nothing, with the instant
    /// (blocked or live videos): not re-probed for a cooldown.
    pub(crate) duration_cooldown: HashMap<String, std::time::Instant>,
    /// Last length scan (Tick throttle: the scan walks whole lists).
    pub(crate) duration_scan_at: Option<std::time::Instant>,
    /// First Tick after launch runs the Home lazy batch (startup
    /// itself does zero network so the window appears instantly).
    pub(crate) lazy_init_done: bool,
    /// Failed resolve attempts for the loading track: a few retries,
    /// then skip forward (never silently stuck, never an error loop).
    pub(crate) resolve_attempts: u8,
    /// Backend audio actually heard for the current load (nonzero raw
    /// position): distinguishes a finished track from a load that never
    /// started, so the EOF-idle net never fires on gaps or failures.
    pub(crate) heard_audio: bool,
    /// When the current stream URL was handed to mpv, until audio is
    /// heard: the watchdog for loads the backend accepted but never
    /// opened (see [`STREAM_OPEN_GRACE`]). Cleared wherever
    /// `heard_audio` resets (new loads, both Stops).
    /// Bound to the track id it was armed for: it only ever fires for
    /// that track (queue edits that shift `current()` cannot retarget it).
    pub(crate) stream_opened_at: Option<(std::time::Instant, String)>,
    /// Track id a prefetch was already attempted for (no Tick spam).
    pub(crate) prefetch_attempted: Option<String>,
    /// Google device-flow login in progress (cloned into poll tasks).
    #[cfg(feature = "innertube")]
    pub(crate) google_login: Option<yutu_core::GoogleLogin>,
    /// A saved OAuth token exists on disk (signed in).
    #[cfg(feature = "innertube")]
    pub(crate) logged_in: bool,
    /// A saved cookie session exists on disk (stay signed in).
    #[cfg(feature = "innertube")]
    pub(crate) cookie_logged_in: bool,
    /// A login/library network task is in flight.
    #[cfg(feature = "innertube")]
    pub(crate) login_busy: bool,
    /// The `yutu-mux-login` helper, found once at startup. `None` (not
    /// installed, a plain `cargo run`) hides "Sign in with Google" and
    /// leaves cookie-file import as the way in.
    #[cfg(feature = "innertube")]
    pub(crate) sign_in_helper: Option<std::path::PathBuf>,
    /// The sign-in window is open (its button shows the spinner).
    #[cfg(feature = "innertube")]
    pub(crate) sign_in_open: bool,
    /// Cookie refresh: when the last one started, whether one is in
    /// flight, and the session generation (bumped on every sign-in and
    /// sign-out, so a late answer never saves over another session).
    #[cfg(feature = "innertube")]
    pub(crate) cookie_refresh_at: Option<std::time::Instant>,
    #[cfg(feature = "innertube")]
    pub(crate) cookie_refresh_busy: bool,
    #[cfg(feature = "innertube")]
    pub(crate) session_gen: u64,
    /// The account's YouTube Music history as last fetched (History
    /// page source while signed in), whether a fetch is in flight, and
    /// when the last one started (refetch pacing, failures included).
    #[cfg(feature = "innertube")]
    pub(crate) server_history: Option<ServerHistorySnap>,
    #[cfg(feature = "innertube")]
    pub(crate) server_history_busy: bool,
    #[cfg(feature = "innertube")]
    pub(crate) server_history_tried: Option<std::time::Instant>,
    /// Session (`session_gen`) whose first history fetch failed: the
    /// page stops waiting on it and shows the local log instead.
    #[cfg(feature = "innertube")]
    pub(crate) server_history_failed: Option<u64>,
    /// Staged import progress: songs (liked) in the base stage, playlists
    /// done/total, plus the run generation (stale playlist arrivals from
    /// an older run are ignored). Powers the per-playlist status line.
    #[cfg(feature = "innertube")]
    pub(crate) import_songs: usize,
    #[cfg(feature = "innertube")]
    pub(crate) import_likes: usize,
    #[cfg(feature = "innertube")]
    pub(crate) import_done: usize,
    #[cfg(feature = "innertube")]
    pub(crate) import_total: usize,
    #[cfg(feature = "innertube")]
    pub(crate) import_gen: u64,
    /// An import is in flight: the top banner shows live progress.
    /// Sync pulls set this too (the pipeline is shared), but the banner
    /// stays down for them via `sync_active`: they surface only through
    /// the sidebar spinner.
    #[cfg(feature = "innertube")]
    pub(crate) import_active: bool,
    /// A sync pull (manual or scheduled) is in flight: no top banner,
    /// the sidebar title carries the spinner instead. Always paired
    /// with `import_active` (the pipeline is shared); cleared on every
    /// path that clears `import_active`.
    #[cfg(feature = "innertube")]
    pub(crate) sync_active: bool,
    /// Spinner frame for loading states: advanced one step per
    /// `Animate` tick while the pipeline runs (the ticker runs then,
    /// see [`Self::animating`]). Wraps around the precomputed frames.
    /// Shared by the sidebar sync glyph, busy buttons, and the artist
    /// Show-more loader.
    pub(crate) spin_frame: u64,
    /// Expected import songs (base songs plus known playlist totals) and
    /// playlist songs already finished: banner bar math. Per-list live
    /// counts arrive via ticks; finished indices quarantine late ticks.
    #[cfg(feature = "innertube")]
    pub(crate) import_expected: usize,
    #[cfg(feature = "innertube")]
    pub(crate) import_live: HashMap<usize, PlaylistLive>,
    #[cfg(feature = "innertube")]
    pub(crate) import_finished: HashSet<usize>,
    /// Banner display count, eased toward [`Self::import_song_target`]
    /// every Tick (see [`Self::ease_import_shown`]).
    #[cfg(feature = "innertube")]
    pub(crate) import_shown: usize,
    /// Scheduled sync: pulls web changes every [`AUTO_SYNC_INTERVAL`]
    /// while signed in (plus a manual Sync button in Settings).
    #[cfg(feature = "innertube")]
    pub(crate) auto_sync: bool,
    /// Last completed pull (any kind): drives the scheduler and the
    /// Settings "Last synced" line.
    #[cfg(feature = "innertube")]
    pub(crate) last_sync: Option<std::time::Instant>,
    /// Same, as unix time, persisted so the label survives restarts.
    #[cfg(feature = "innertube")]
    pub(crate) last_sync_unix: Option<i64>,
    /// Launch instant: the first auto-sync waits for a grace period so
    /// startup stays instant.
    #[cfg(feature = "innertube")]
    pub(crate) started_at: std::time::Instant,
    /// End-of-track auto-advance already fired for the current song.
    pub(crate) end_advanced: bool,
    pub(crate) library_path: String,
    /// Real-track catalog: every track the app has seen (search, radio,
    /// playlists). ID lookups resolve here: never fixtures.
    pub(crate) catalog: HashMap<String, Track>,
    /// Last complete real search (local filtering base for `SearchChanged`).
    pub(crate) search_base: SearchResults,
    /// Last complete unfiltered search (same narrowing base for All).
    pub(crate) search_all_base: SearchAll,
    /// Query cache: normalized query to (arrival time, results). Repeat
    /// searches (backspace/retype, Enter-after-popup) skip the network.
    pub(crate) search_cache: HashMap<String, (std::time::Instant, SearchBundle)>,
    /// A real search is in flight (loading indicator).
    pub(crate) searching: bool,
    /// Keystroke generation: each input bumps it; only the latest
    /// debounced task may fire (no search spam while typing).
    pub(crate) search_gen: u64,
    /// Search page type filter (chip row): kept across queries.
    pub(crate) search_filter: SearchFilter,
    /// "Playing from" context shown atop the queue sidebar (e.g. "Mix
    /// of Song - Artist"). Set by a started mix, dropped whenever the
    /// queue is replaced or cleared ([`AppState::clear_queue`]).
    pub(crate) playing_from: Option<String>,
    /// The queue is a playlist played as-is (Favorites, own or
    /// community playlists): the queue panel hides "Save as playlist".
    /// Cleared with `playing_from`, set by [`AppState::mark_playlist_source`].
    pub(crate) playing_from_playlist: bool,
    /// Mix request generation: bumped by every mix start and queue
    /// replacement so only the latest in-flight mix may land.
    pub(crate) mix_gen: u64,
    /// Live track id when the pending mix was started: if playback
    /// moved on (next/prev/jump) before the reply, the mix is dropped.
    pub(crate) mix_from: Option<String>,
    /// MPRIS handle for live desktop propagation (`None` in tests/headless).
    pub(crate) mpris: Option<yutu_desktop::SharedPlayer>,
    /// Per-playlist sort pick (own playlists): display-only except Manual,
    /// which is the stored order and the only draggable mode. Persisted
    /// via `playlist_sort_<id>` prefs, default Manual.
    pub(crate) playlist_sorts: HashMap<String, PlaylistSort>,
    /// Favorites' hand-made (Manual) order as track ids, local only
    /// (YouTube Music cannot reorder liked songs). Likes missing from it
    /// show after it in like order; unliked ids are skipped. Persisted
    /// in the `favorites_manual_order` pref.
    pub(crate) favorites_order: Vec<String>,
    /// Favorites' saved gradient (random on first launch, then kept).
    pub(crate) favorites_spec: Option<crate::favorites_cover::CoverSpec>,
    /// Its rendered cover + glow, built on first display (see
    /// [`Self::favorites_cover`]).
    pub(crate) favorites_cover: std::sync::OnceLock<crate::favorites_cover::FavoritesCover>,
    /// Insertion times per playlist (track id to added_at, one per row
    /// in stored order, see `yutu_core::AddedTimes`): loaded once
    /// at startup, kept in step on add/remove/sync/reorder. Manual
    /// reorders move positions but never touch these, so oldest/newest
    /// stay on add time.
    pub(crate) playlist_added: HashMap<String, yutu_core::AddedTimes>,
    /// Manual playlist reorder drag: same slot model as the queue drag
    /// (grip press, slot hover, release anywhere), but scoped to the
    /// open PlaylistDetail list. Only Manual mode arms it.
    pub(crate) pl_drag: Option<DragState>,
    pub(crate) pl_press_snap: Option<PressSnap>,
    /// Playlist detail row under the cursor (index into the ordered view):
    /// arms the manual drag and renders the hover highlight.
    pub(crate) pl_hover: Option<usize>,
    /// Cursor over a playlist row action button (heart or ellipsis):
    /// presses there must never arm a manual drag (slipping off like or
    /// menu must not become a reorder, same contract as the queue
    /// remove guard). Index into the ordered view, like `pl_hover`.
    pub(crate) pl_action_hover: Option<usize>,
    /// Which playlist the in-flight manual drag belongs to (stale drags
    /// from a navigated-away list never commit).
    pub(crate) pl_drag_id: Option<String>,
    /// The main window (None in tests, which run without windows): its
    /// events alone drive the app's cursor, layout and drag tracking,
    /// and closing it quits the app.
    pub(crate) main_window: Option<iced::window::Id>,
    /// macOS: where the traffic lights were last placed (points from
    /// the window's left edge); `None` places them again (resize,
    /// reopen: AppKit lays them out anew).
    #[cfg(target_os = "macos")]
    pub(crate) mac_lights_x: Option<f32>,
    /// The mini player closed the main window (`main_window` is None
    /// then): no window event drives the app until it reopens.
    pub(crate) main_closed: bool,
    /// Windows: the mini player hid the main window (off screen and
    /// taskbar, `main_window` still set) until its Close or Open.
    pub(crate) main_hidden: bool,
    /// The main window was maximized when the mini player closed it.
    pub(crate) main_maximized: bool,
    /// The picture-in-picture mini player window, while open.
    pub(crate) mini: Option<crate::mini_player::MiniPlayer>,
    /// The mini window just closed but not yet gone: it draws nothing
    /// until the compositor unmaps it (never the main view).
    pub(crate) mini_closing: Option<(iced::window::Id, crate::mini_player::MiniPlatform)>,
    /// Mini player lyrics ticker open last time (`mini_lyrics` pref).
    pub(crate) mini_lyrics_pref: bool,
    /// Last reported mini window position (window moves on X11, macOS,
    /// Windows), shown in `ctl state`. Every open recenters it on the
    /// main window.
    pub(crate) mini_pos: Option<iced::Point>,
    /// The main window's outer top-left (logical), where the platform
    /// reports it (X11, macOS, Windows; never Wayland): the mini
    /// player's first open centers on the main window from it.
    pub(crate) main_pos: Option<iced::Point>,
    /// The ring cover for the current song: the hero art downscaled
    /// once (filtered), keyed by its hero URL; and the URL in flight.
    pub(crate) mini_cover: Option<(String, iced::widget::image::Handle)>,
    pub(crate) mini_cover_loading: Option<String>,
    /// Synced ticker: the song and current line last shown, and the
    /// wheel glide toward it while one runs.
    pub(crate) verse_at: Option<(String, Option<usize>)>,
    pub(crate) verse_glide: Option<crate::mini_player::TickerGlide>,
}
