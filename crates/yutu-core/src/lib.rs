//! yutu-core: models, backend trait, auth + library store.

pub mod activation;
pub mod app_log;
pub mod audio_format;
pub mod auth;
pub mod backdrop;
pub mod backend;
pub mod better_lyrics;
pub mod better_lyrics_api;
pub mod better_lyrics_theme;
#[cfg(feature = "innertube")]
pub mod cloud_queue;
pub mod control;
mod cookie_jar;
#[cfg(feature = "innertube")]
pub mod cookie_refresh;
#[cfg(feature = "innertube")]
pub mod direct_player;
pub mod discovery;
pub mod downloads;
mod helper_answer;
pub mod history;
#[cfg(feature = "innertube")]
pub mod innertube;
#[cfg(all(test, feature = "innertube"))]
mod innertube_tests;
pub mod karaoke_assets;
pub mod library;
#[cfg(test)]
mod library_tests;
pub mod lyric_cache;
pub mod lyrics_providers;
#[cfg(test)]
mod lyrics_tests;
pub mod lyrics_translate;
pub mod models;
pub mod net;
pub mod play_report;
pub mod playlist_sources;
pub mod pot;
#[cfg(feature = "innertube")]
pub mod premium_player;
#[cfg(feature = "innertube")]
pub mod raw_account;
#[cfg(feature = "innertube")]
pub mod raw_artist;
#[cfg(all(test, feature = "innertube"))]
mod raw_artist_tests;
#[cfg(feature = "innertube")]
pub mod raw_browse;
#[cfg(feature = "innertube")]
pub mod raw_explore;
#[cfg(all(test, feature = "innertube"))]
mod raw_explore_tests;
#[cfg(feature = "innertube")]
pub mod raw_home;
#[cfg(all(test, feature = "innertube"))]
mod raw_home_tests;
#[cfg(feature = "innertube")]
pub mod raw_info;
#[cfg(all(test, feature = "innertube"))]
mod raw_info_tests;
#[cfg(feature = "innertube")]
pub mod raw_lyrics;
#[cfg(feature = "innertube")]
pub mod raw_queue;
#[cfg(feature = "innertube")]
pub mod raw_search;
#[cfg(all(test, feature = "innertube"))]
mod raw_search_tests;
#[cfg(feature = "innertube")]
pub mod raw_suggest;
#[cfg(feature = "innertube")]
pub mod raw_watch_next;
#[cfg(feature = "recognize")]
pub mod recognize;
pub mod romaji;
pub mod scrobble;
pub mod secure_store;
pub mod security;
#[cfg(feature = "innertube")]
pub mod server_history;
#[cfg(feature = "innertube")]
pub use server_history::{fetch_server_history, ClientClock};
#[cfg(feature = "innertube")]
pub mod server_library;
#[cfg(feature = "innertube")]
pub use server_library::{fetch_server_library, ServerLibrary};
pub mod share;
pub mod sign_in_window;
pub mod skin_museum;
pub mod song_match;
pub mod stream;
#[cfg(all(test, unix))]
mod test_exec;
pub mod theme;
mod theme_css;
pub mod theme_style;
pub mod update;
#[cfg(all(test, feature = "update"))]
mod update_install_tests;
#[cfg(test)]
mod update_tests;
pub mod video_version;
pub mod winamp;
pub mod ytdlp;
pub mod ytdlp_update;

static CACHE_DIR: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// Directory for small caches that outlive a run (the app's data dir;
/// set once at startup). Unset (tests, tools) keeps them in memory.
pub fn set_cache_dir(dir: impl Into<std::path::PathBuf>) {
    let _ = CACHE_DIR.set(dir.into());
}

pub(crate) fn cache_dir() -> Option<&'static std::path::Path> {
    CACHE_DIR.get().map(|p| p.as_path())
}

/// Builder for the process-wide HTTP clients. The app runs every
/// request on one tokio runtime, so pooled connections stay valid; each
/// `#[tokio::test]` has its own runtime, and a connection pooled by a
/// finished test fails the next one ("error sending request"), so test
/// builds keep no idle connections.
#[cfg(any(feature = "innertube", feature = "lyrics", feature = "recognize"))]
pub(crate) fn static_client_builder() -> reqwest::ClientBuilder {
    let builder = net::client_builder();
    #[cfg(test)]
    let builder = builder.pool_max_idle_per_host(0);
    builder
}

/// Shared HTTP client for Innertube POSTs (search, player): one pool per
/// process instead of one per request (a search fans out to five POSTs,
/// and a fresh client per POST burns handshakes plus pool memory).
/// Hardened: 15s timeout, no redirects (API POSTs carrying cookies must
/// never follow a 302 off-domain with the headers).
#[cfg(feature = "innertube")]
pub(crate) fn shared_client() -> &'static reqwest::Client {
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    CLIENT.get_or_init(|| {
        static_client_builder()
            .timeout(std::time::Duration::from_secs(15))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap_or_else(|_| net::plain_client())
    })
}

/// Shared `ytmapi-rs` HTTP client: every Innertube connect used to build
/// its own (`YtMusic::from_auth_token`), re-parsing the system root
/// certificates and opening fresh connections each time. Same settings
/// as ytmapi's own default client; clones share one pool.
#[cfg(feature = "innertube")]
pub(crate) fn ytm_client() -> ytmapi_rs::Client {
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    let inner = CLIENT.get_or_init(|| {
        static_client_builder()
            .build()
            .unwrap_or_else(|_| net::plain_client())
    });
    ytmapi_rs::Client::new_from_reqwest_client(inner.clone())
}

pub use audio_format::{AudioCodec, AudioFormat};
#[cfg(feature = "innertube")]
pub use auth::{begin_google_login, poll_google_login, GoogleLogin, OAuthPersist};
pub use auth::{AuthState, CookieAuth};
#[cfg(any(test, feature = "test-fixtures"))]
pub use backend::MockBackend;
pub use backend::MusicBackend;
#[cfg(feature = "lyrics")]
pub use better_lyrics::fetch_better_lyrics;
#[cfg(feature = "innertube")]
pub use cloud_queue::{
    append_cloud_queue, fetch_cloud_queue, push_cloud_queue, CloudQueue, PushedQueue,
};
pub use discovery::{forgotten_favorites, weekly_mix};
pub use downloads::{OfflineCollection, OfflineKind, OfflineTrack, OfflineVideo};
pub use history::{
    history_date, history_day, history_hhmm, history_section, history_section_label,
    history_section_local, history_week, history_ymd, month_name, server_period, HistorySection,
    ServerHistoryEntry, ServerPeriod,
};
#[cfg(feature = "innertube")]
pub use innertube::connect_error_is_transient;
#[cfg(feature = "innertube")]
pub use innertube::split_library_status;
#[cfg(feature = "innertube")]
pub use innertube::InnertubeBackend;
#[cfg(feature = "innertube")]
pub use innertube::PlaylistKeep;
#[cfg(feature = "innertube")]
pub use innertube::PlaylistRead;
#[cfg(feature = "innertube")]
pub use innertube::ResolvedStream;
#[cfg(feature = "innertube")]
pub use innertube::ServerPlaylist;
pub use library::AddedTimes;
pub use library::LibraryStore;
pub use library::{
    browse_playlist_id, canonical_playlist_id, edit_playlist_id, is_handle, parse_music_link,
    parse_playlist_link, parse_video_link, LinkKind, MusicLink, PendingOp, VideoRef,
};
#[cfg(feature = "lyrics")]
pub use lyrics_providers::fetch_lrclib;
pub use lyrics_providers::{
    line_at, normalize_for_match, parse_lrc, score_candidate, ytm_lyrics_to_result,
    ytm_timed_to_result, LyricLine, LyricWord, LyricsProvider, LyricsResult, MatchCandidate,
    MatchQuery,
};
pub use models::{
    banner_thumb_url, hires_thumb_url, thumb_size, AboutText, Album, AlbumAbout, Artist,
    ArtistAbout, ArtistActions, ArtistPage, ArtistRecs, ArtistShelf, ArtistSongList, ChartTrend,
    Comment, CommentsPage, CreditGroup, ExploreItems, ExploreLink, ExploreMore, ExplorePage,
    ExploreSection, ExploreTarget, HistoryEntry, HomeChip, HomePage, HomeShelf, Lyrics, LyricsLine,
    MixedRef, NewPlaylistSpec, Playlist, PlaylistHit, PlaylistPrivacy, QueueSnapshot, Ranked,
    SearchAll, SearchChipKind, SearchResults, ShelfItem, ShelfItemKind, ShelfMore, SongCredits,
    Suggestion, TopHit, TopKind, Track, WatchTabs,
};
pub use play_report::{is_video_id, should_report};
#[cfg(feature = "innertube")]
pub use play_report::{report_play, start_play, PlaySession};
pub use pot::{fetch_po_token, find_botguard_bin, parse_po_output, PoToken};
#[cfg(feature = "innertube")]
pub use raw_account::{fetch_account_info, AccountInfo};
#[cfg(feature = "innertube")]
pub use raw_search::{
    lookup_search_all, lookup_search_filtered, parse_search_all, raw_search_all,
    raw_search_filtered, SearchAuth, SearchFilterKind,
};
#[cfg(feature = "innertube")]
pub use raw_suggest::{raw_search_suggestions, remove_search_history};
pub use scrobble::{
    build_feedback_payload, build_listen_payload, build_playing_now_payload, clean_artist,
    find_recording_msid, parse_lookup_mbid, should_scrobble, LbRecording,
};
#[cfg(feature = "submit")]
pub use scrobble::{
    listenbrainz_lookup, submit_listenbrainz_feedback, submit_listenbrainz_listen,
    submit_listenbrainz_playing_now,
};
#[cfg(feature = "innertube")]
pub use secure_store::{
    cookie_session_exists as secure_session_exists, delete_cookie_session, load_cookie_session,
    save_cookie_session, SecureBackend, COOKIE_ACCOUNT, COOKIE_SERVICE,
};
pub use secure_store::{
    delete_secret, load_secret, save_secret, LEGACY_LASTFM_SECRETS, SCROBBLE_LB_TOKEN,
};
pub use stream::{save_report, StreamClient, StreamError, StreamRequest};
#[cfg(feature = "update")]
pub use update::{
    download_release_asset, fetch_update_info, install_linux_tarball_to, install_macos_dmg,
    install_update_asset, open_path, relaunch_at, verify_sha256,
};
pub use update::{
    find_parent_app, is_newer_version, release_asset_for, release_asset_for_os,
    update_scratch_name, AssetKind, DownloadedAsset, Relaunch, UpdateAsset, UpdateInfo,
    RELEASES_API_URL, RELEASES_PAGE_URL,
};
pub use ytdlp::{
    download_audio_bytes, find_yt_dlp, resolve_audio_url, resolve_audio_url_with_session,
};
#[cfg(feature = "innertube")]
pub mod ytm_token;
#[cfg(feature = "innertube")]
pub use ytmapi_rs::auth::oauth::OAuthToken;
