//! yutu-ui tasks: async task constructors and sync helpers (split from lib.rs, no behavior change).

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

/// Live search debounce: the typed search waits this long after the
/// last keystroke. Signed in, every search lands in the account's
/// YouTube Music search history, so a short pause mid-word (slow
/// typists) must not record a half-typed query. Enter skips the wait.
pub(crate) const SEARCH_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(1000);

/// Suggestion debounce: suggestions never enter the history, so they
/// keep a short pause (a typing burst still fetches nothing mid-word).
#[cfg(feature = "innertube")]
pub(crate) const SUGGEST_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(300);

impl AppState {
    /// Debounced keystroke: wait [`SEARCH_DEBOUNCE`] for the user to keep
    /// typing, then fire; repeats are cache-served. Only the latest
    /// generation fires a real search.
    #[cfg(feature = "innertube")]
    pub(crate) fn search_debounce_task(gen: u64, query: String) -> iced::Task<Message> {
        iced::Task::perform(
            async move {
                tokio::time::sleep(SEARCH_DEBOUNCE).await;
                (gen, query)
            },
            |(gen, query)| Message::SearchDebounced { gen, query },
        )
    }

    /// Real YouTube Music search (needs the `innertube` feature): one
    /// anonymous connection, three category queries run in sequence.
    /// Partial success is kept: only a total failure errors.
    #[cfg(feature = "innertube")]
    pub(crate) fn search_task(query: String) -> iced::Task<Message> {
        iced::Task::perform(
            async move {
                let result = live_search(&query).await;
                (query, result)
            },
            |(query, result)| Message::SearchCompleted { query, result },
        )
    }

    /// Live artist top songs for a channel id (typed 5-song head
    /// with counts): paints the Popular head fast. The full ranked
    /// shelf loads lazily on expand ([`Self::artist_full_task`]).
    /// Anonymous fallback when signed out (artist browse needs no
    /// login).
    #[cfg(feature = "innertube")]
    pub(crate) fn artist_top_task(channel_id: String) -> iced::Task<Message> {
        iced::Task::perform(
            async move {
                let result = async {
                    let backend = Self::detail_backend().await?;
                    backend.artist_top_songs(&channel_id).await
                }
                .await;
                (channel_id, result)
            },
            |(channel_id, result)| Message::ArtistTopLoaded { channel_id, result },
        )
    }

    /// First page of the YouTube Music home feed (raw browse as the
    /// session, in the UI language; `chip` = a mood chip's params).
    #[cfg(feature = "innertube")]
    pub(crate) fn home_feed_task(
        gen: u64,
        chip: Option<String>,
        hl: &'static str,
    ) -> iced::Task<Message> {
        iced::Task::perform(
            async move {
                // Signed-in sessions get their personalized feed.
                let auth = Self::session_search_auth();
                yutu_core::raw_home::raw_home(chip.as_deref(), hl, &auth).await
            },
            move |result| Message::HomeFeedLoaded {
                gen,
                more: false,
                result,
            },
        )
    }

    /// One Explore page (raw browse as the session, in the UI language).
    #[cfg(feature = "innertube")]
    pub(crate) fn explore_task(
        gen: u64,
        target: yutu_core::ExploreTarget,
        hl: &'static str,
    ) -> iced::Task<Message> {
        iced::Task::perform(
            async move {
                let auth = Self::session_search_auth();
                let result = yutu_core::raw_explore::raw_explore(&target, hl, &auth).await;
                (target, result)
            },
            move |(target, result)| Message::ExploreLoaded {
                gen,
                target,
                result,
            },
        )
    }

    /// The next home feed page behind a continuation token.
    #[cfg(feature = "innertube")]
    pub(crate) fn home_feed_more_task(
        gen: u64,
        token: String,
        visitor: Option<String>,
        hl: &'static str,
    ) -> iced::Task<Message> {
        iced::Task::perform(
            async move {
                let auth = Self::session_search_auth();
                yutu_core::raw_home::raw_home_more(&token, visitor.as_deref(), hl, &auth).await
            },
            move |result| Message::HomeFeedLoaded {
                gen,
                more: true,
                result,
            },
        )
    }

    /// Every shelf of an artist page (raw browse as the session, in the
    /// UI language).
    #[cfg(feature = "innertube")]
    pub(crate) fn artist_page_task(channel_id: String, hl: &'static str) -> iced::Task<Message> {
        iced::Task::perform(
            async move {
                // Signed-in sessions get the personalized shelves.
                let auth = Self::session_search_auth();
                let result = yutu_core::raw_artist::raw_artist_page(&channel_id, hl, &auth).await;
                (channel_id, result)
            },
            |(channel_id, result)| Message::ArtistPageLoaded { channel_id, result },
        )
    }

    /// A shelf's "More" grid (full discography).
    #[cfg(feature = "innertube")]
    pub(crate) fn artist_grid_task(
        key: String,
        browse_id: String,
        params: String,
        hl: &'static str,
    ) -> iced::Task<Message> {
        iced::Task::perform(
            async move {
                let auth = Self::session_search_auth();
                let result =
                    yutu_core::raw_artist::raw_artist_grid(&browse_id, &params, hl, &auth).await;
                (key, result)
            },
            |(key, result)| Message::ArtistGridLoaded { key, result },
        )
    }

    /// Full ranked top-songs shelf for an expanded artist page:
    /// runs only on "Show more" (one connect + typed shelf lookup +
    /// raw rows, with the 5-song head as fallback).
    #[cfg(feature = "innertube")]
    pub(crate) fn artist_full_task(channel_id: String) -> iced::Task<Message> {
        iced::Task::perform(
            async move {
                let result = async {
                    let backend = Self::detail_backend().await?;
                    backend.artist_top_full(&channel_id).await
                }
                .await;
                (channel_id, result)
            },
            |(channel_id, result)| Message::ArtistFullLoaded { channel_id, result },
        )
    }

    /// Live album tracklist for an album browse id (`track_no` order
    /// + counts). Same anonymous fallback as [`Self::artist_top_task`].
    #[cfg(feature = "innertube")]
    pub(crate) fn album_live_task(album_id: String) -> iced::Task<Message> {
        iced::Task::perform(
            async move {
                let result = async {
                    let backend = Self::detail_backend().await?;
                    backend.album_tracklist(&album_id).await
                }
                .await;
                (album_id, result)
            },
            |(album_id, result)| Message::AlbumLiveLoaded { album_id, result },
        )
    }

    /// Live tracklist for a search-result playlist page (anonymous,
    /// same fetch as the play path).
    #[cfg(feature = "innertube")]
    pub(crate) fn remote_playlist_task(id: String) -> iced::Task<Message> {
        iced::Task::perform(
            async move {
                let result = live_playlist_tracks(&id).await;
                (id, result)
            },
            |(id, result)| Message::RemotePlaylistLoaded { id, result },
        )
    }

    /// Bare artist name → channel id through one scoped filtered
    /// search (anonymous: exact matches need no personalization).
    #[cfg(feature = "innertube")]
    pub(crate) fn artist_resolve_task(route_id: String, name: String) -> iced::Task<Message> {
        use yutu_core::{lookup_search_filtered, SearchFilterKind};
        iced::Task::perform(
            async move {
                let result = async {
                    let bundle = lookup_search_filtered(&name, SearchFilterKind::Artists).await?;
                    Self::pick_artist_channel(&bundle.artists, &name)
                        .ok_or_else(|| format!("no artist named {name}"))
                }
                .await;
                (route_id, name, result)
            },
            |(route_id, name, result)| Message::ArtistChannelResolved {
                route_id,
                name,
                result,
            },
        )
    }

    /// Bare album title → browse id through a scoped album search
    /// (exact title, owner-disambiguated): unblocks title routes with
    /// no known browse id.
    #[cfg(feature = "innertube")]
    pub(crate) fn album_resolve_task(
        route_id: String,
        title: String,
        owner: Option<String>,
    ) -> iced::Task<Message> {
        use yutu_core::{lookup_search_filtered, SearchFilterKind};
        iced::Task::perform(
            async move {
                let result = async {
                    // The owner narrows the search to that artist's
                    // albums (a bare title is crowded by namesakes).
                    let query = match owner.as_deref() {
                        Some(o) if !o.trim().is_empty() => format!("{title} {o}"),
                        _ => title.clone(),
                    };
                    let bundle = lookup_search_filtered(&query, SearchFilterKind::Albums).await?;
                    Self::pick_album_browse(&bundle.albums, &title, owner.as_deref())
                        .ok_or_else(|| format!("no album titled {title}"))
                }
                .await;
                (route_id, title, result)
            },
            |(route_id, title, result)| Message::AlbumBrowseResolved {
                route_id,
                title,
                result,
            },
        )
    }

    /// Resolve a track to a stream URL fast (yt-dlp only, no download).
    /// mpv plays the URL progressively; the rodio path uses `resolve_task`
    /// (full bytes) instead. A hung yt-dlp cannot wedge the loader: the
    /// timeout error flows through the normal retry path.
    pub(crate) fn resolve_url_task(track_id: String) -> iced::Task<Message> {
        iced::Task::perform(
            async move {
                let result = match tokio::time::timeout(
                    std::time::Duration::from_secs(RESOLVE_TIMEOUT_SECS),
                    resolve_stream_url(&track_id),
                )
                .await
                {
                    Ok(r) => r,
                    Err(_) => Err(format!(
                        "stream resolve timed out after {RESOLVE_TIMEOUT_SECS}s"
                    )),
                };
                (track_id, result)
            },
            |(track_id, result)| Message::UrlResolved { track_id, result },
        )
    }

    /// Lyrics fetch for one catalog track from one provider: LRCLIB
    /// retries up to 3 attempts with search fallback, so a transient
    /// error never loses the chance to show lyrics; Better Lyrics asks
    /// Unison once by video id; YouTube Music
    /// prefers its timed model (synced) and falls back to plain lines
    /// when the track has no timed model. Callers spawn one task per
    /// provider up front (see [`Self::start_lyrics_fetch`]) and the view
    /// displays whichever result is cached, so provider switches never
    /// refetch mid-song.
    #[cfg(any(feature = "lyrics", feature = "innertube"))]
    pub(crate) fn lyrics_task(track: Track, provider: LyricsProvider) -> iced::Task<Message> {
        iced::Task::perform(
            async move {
                let result = match provider {
                    LyricsProvider::Lrclib => {
                        #[cfg(feature = "lyrics")]
                        {
                            yutu_core::fetch_lrclib(
                                &track.artist,
                                &track.title,
                                track.album.as_deref(),
                                track.duration_secs,
                            )
                            .await
                        }
                        #[cfg(not(feature = "lyrics"))]
                        {
                            Err("lyrics unavailable".to_string())
                        }
                    }
                    LyricsProvider::BetterLyrics => {
                        #[cfg(feature = "lyrics")]
                        {
                            yutu_core::fetch_better_lyrics(
                                &track.id,
                                &track.artist,
                                &track.title,
                                track.album.as_deref(),
                                track.duration_secs,
                            )
                            .await
                        }
                        #[cfg(not(feature = "lyrics"))]
                        {
                            Err("lyrics unavailable".to_string())
                        }
                    }
                    LyricsProvider::YouTubeMusic => {
                        #[cfg(feature = "innertube")]
                        {
                            match Self::detail_backend().await {
                                Ok(backend) => {
                                    // Timed model first (synced lines);
                                    // plain description shelf when the
                                    // track has no timed model.
                                    match backend.song_timed_lyrics(&track.id).await {
                                        Ok(lines) => match yutu_core::ytm_timed_to_result(lines) {
                                            ok @ Ok(_) => ok,
                                            Err(_) => match backend.song_lyrics(&track.id).await {
                                                Ok(plain) => yutu_core::ytm_lyrics_to_result(plain),
                                                Err(e) => Err(e),
                                            },
                                        },
                                        Err(timed_err) => {
                                            match backend.song_lyrics(&track.id).await {
                                                Ok(plain) => yutu_core::ytm_lyrics_to_result(plain),
                                                Err(_) => Err(timed_err),
                                            }
                                        }
                                    }
                                }
                                Err(e) => Err(e),
                            }
                        }
                        #[cfg(not(feature = "innertube"))]
                        {
                            Err("lyrics unavailable".to_string())
                        }
                    }
                };
                (track.id, provider, result)
            },
            |(track_id, provider, result)| Message::LyricsReady {
                track_id,
                provider,
                result,
            },
        )
    }

    /// Background prefetch of the next song's URL (never auto-plays).
    /// Same timeout as resolves: a hung prefetch must neither wedge
    /// the loader nor poison the slot (failures simply miss it).
    pub(crate) fn prefetch_task(track_id: String) -> iced::Task<Message> {
        iced::Task::perform(
            async move {
                let result = match tokio::time::timeout(
                    std::time::Duration::from_secs(RESOLVE_TIMEOUT_SECS),
                    resolve_stream_url(&track_id),
                )
                .await
                {
                    Ok(r) => r,
                    Err(_) => Err(format!(
                        "stream resolve timed out after {RESOLVE_TIMEOUT_SECS}s"
                    )),
                };
                (track_id, result)
            },
            |(track_id, result)| Message::UrlPrefetched { track_id, result },
        )
    }

    /// Google device-flow: request the code pair (network I/O).
    #[cfg(feature = "innertube")]
    pub(crate) fn google_begin_task() -> iced::Task<Message> {
        iced::Task::perform(
            async move { yutu_core::begin_google_login().await },
            |result| Message::GoogleLoginBegan { result },
        )
    }

    /// Google device-flow: one approval poll (caller retries on pending).
    #[cfg(feature = "innertube")]
    pub(crate) fn google_poll_task(login: yutu_core::GoogleLogin) -> iced::Task<Message> {
        iced::Task::perform(
            async move { yutu_core::poll_google_login(&login).await },
            |result| Message::GoogleLoginPolled { result },
        )
    }

    /// Signed-in library import, base stage: songs + liked + playlist
    /// headers over OAuth. Playlist tracks stream in next like cookies.
    #[cfg(feature = "innertube")]
    pub(crate) fn library_import_task(library_path: String) -> iced::Task<Message> {
        iced::Task::perform(
            async move {
                let persist =
                    yutu_core::OAuthPersist::load_from_file(std::path::Path::new(&oauth_path()))?;
                let backend = yutu_core::InnertubeBackend::connect_with_oauth(&persist)?;
                let base = Self::fetch_base(&backend).await?;
                if base.tracks.is_empty() && base.headers.is_empty() {
                    return Err("library is empty: like songs or make a playlist on music.youtube.com, then import again".to_string());
                }
                Self::persist_base_pull(&library_path, &base);
                Ok(Self::staged_of(backend, base))
            },
            |result| Message::ImportStageReady {
                kind: ImportKind::Library,
                result,
            },
        )
    }

    /// Disk half of a base pull (background): track cache plus the
    /// server-wins like/dislike replace, so restarts keep the base even
    /// if playlist stages never finish.
    #[cfg(feature = "innertube")]
    pub(crate) fn persist_base_pull(library_path: &str, base: &BasePull) {
        Self::persist_imported(library_path, &base.tracks, &[], &[]);
        Self::apply_sync_ratings(library_path, base);
    }

    /// Server-wins replace of the stored like/dislike sets after a base
    /// pull (background): still-pending rates ride over the server sets
    /// so unpushed intent survives. Skipped when the library fetch
    /// failed open (an empty pull must never wipe local state).
    #[cfg(feature = "innertube")]
    pub(crate) fn apply_sync_ratings(library_path: &str, base: &BasePull) {
        if !base.library_ok {
            return;
        }
        let Ok(store) = LibraryStore::open(library_path) else {
            return;
        };
        let _ = store.apply_sync_pull(&base.liked_ids, &base.disliked_ids, true, &[]);
    }

    /// [`StagedImport`] from a fetched [`BasePull`] (moves every field).
    #[cfg(feature = "innertube")]
    pub(crate) fn staged_of(backend: yutu_core::InnertubeBackend, base: BasePull) -> StagedImport {
        StagedImport {
            backend,
            tracks: base.tracks,
            liked_ids: base.liked_ids,
            disliked_ids: base.disliked_ids,
            headers: base.headers,
            headers_clean: base.headers_clean,
            library_ok: base.library_ok,
        }
    }

    /// Any saved login: OAuth token first, else the cookie session.
    /// Powers best-effort server sync (likes, playlist writes) without
    /// caring which flow signed the user in. A broken OAuth file falls
    /// back to a valid cookie session instead of failing outright.
    #[cfg(feature = "innertube")]
    pub(crate) async fn session_backend() -> Result<yutu_core::InnertubeBackend, String> {
        if std::path::Path::new(&oauth_path()).exists() {
            match yutu_core::OAuthPersist::load_from_file(std::path::Path::new(&oauth_path())) {
                Ok(persist) => {
                    return yutu_core::InnertubeBackend::connect_with_oauth(&persist);
                }
                Err(e) => {
                    yutu_core::app_log::warn(
                        "yutu-login",
                        format_args!("saved OAuth token unusable ({e}): trying cookie session"),
                    );
                }
            }
        }
        if cookie_session_exists() {
            return Self::connect_saved_cookie().await;
        }
        Err("sign in first (cookies or Google)".into())
    }

    /// Backend for detail fetches (artist top songs, album tracklists):
    /// saved login first, anonymous fallback (both endpoints are
    /// `AuthToken`, so signed-out users still get live lists).
    #[cfg(feature = "innertube")]
    pub(crate) async fn detail_backend() -> Result<yutu_core::InnertubeBackend, String> {
        match Self::session_backend().await {
            Ok(backend) => Ok(backend),
            Err(_) => yutu_core::InnertubeBackend::connect_anonymous()
                .await
                .map_err(|e| format!("connect failed: {e}")),
        }
    }

    /// Auth headers for raw search, mirroring [`Self::session_backend`]
    /// precedence (OAuth file, else the saved cookie session, else
    /// anonymous). The server personalizes ranking for signed-in
    /// sessions, like the logged-in web client.
    #[cfg(feature = "innertube")]
    pub(crate) fn session_search_auth() -> yutu_core::SearchAuth {
        use yutu_core::SearchAuth;
        if std::path::Path::new(&oauth_path()).exists() {
            if let Ok(persist) =
                yutu_core::OAuthPersist::load_from_file(std::path::Path::new(&oauth_path()))
            {
                if let Some(auth) = SearchAuth::from_oauth(&persist) {
                    return auth;
                }
            }
        }
        if cookie_session_exists() {
            if let Ok(header) = load_cookie_header() {
                if let Ok(auth) = yutu_core::CookieAuth::from_header_str(&header) {
                    return SearchAuth::from_cookie(&auth);
                }
            }
        }
        SearchAuth::anonymous()
    }

    /// True when a like/playlist write can attempt a server sync.
    #[cfg(feature = "innertube")]
    pub(crate) fn has_session() -> bool {
        std::path::Path::new(&oauth_path()).exists() || cookie_session_exists()
    }

    /// Import base read: library songs + liked ids + playlist headers
    /// (tracks stream in next, one task per list). Each list fails open
    /// (empty vec), so one bad endpoint cannot sink the import; callers
    /// reject a fully-empty result with an account-specific hint.
    #[cfg(feature = "innertube")]
    pub(crate) async fn fetch_base(
        backend: &yutu_core::InnertubeBackend,
    ) -> Result<BasePull, String> {
        let (lib, status_liked, status_disliked, library_ok) =
            match backend.library_songs_with_status().await {
                Ok(rows) => {
                    let mut lib = Vec::with_capacity(rows.len());
                    for (t, _) in &rows {
                        lib.push(t.clone());
                    }
                    let (liked, disliked) = yutu_core::split_library_status(&rows);
                    (lib, liked, disliked, true)
                }
                Err(_) => (Vec::new(), Vec::new(), Vec::new(), false),
            };
        // Liked playlist union: either source may miss rows the other has.
        let liked_songs = backend.liked_songs().await.unwrap_or_default();
        let mut liked_ids = status_liked;
        for t in &liked_songs {
            if !liked_ids.iter().any(|x| x == &t.id) {
                liked_ids.push(t.id.clone());
            }
        }
        let mut all = lib;
        for t in liked_songs {
            if !all.iter().any(|x| x.id == t.id) {
                all.push(t);
            }
        }
        let (headers, failed) = match backend.library_playlists_report().await {
            Ok((h, f)) => (h, f),
            Err(_) => (Vec::new(), 1),
        };
        Ok(BasePull {
            tracks: all,
            liked_ids,
            disliked_ids: status_disliked,
            headers,
            headers_clean: failed == 0,
            library_ok,
        })
    }

    /// Push one like/unlike to YouTube Music (best effort: the local
    /// state is already applied, so only failures report back).
    /// Sends `like/like` vs `like/removelike` with a `videoId` target.
    #[cfg(feature = "innertube")]
    pub(crate) fn like_sync_task(track_id: String, liked: bool) -> iced::Task<Message> {
        if !Self::has_session() {
            return iced::Task::none();
        }
        iced::Task::perform(
            async move {
                let result = match Self::session_backend().await {
                    Ok(b) => b.rate_like(&track_id, liked).await,
                    Err(e) => Err(e),
                };
                (track_id, liked, result)
            },
            |(track_id, liked, result)| Message::LikeSynced {
                track_id,
                liked,
                result,
            },
        )
    }

    /// The History page shows the account's YouTube Music history while
    /// signed in: fetch it when the page is open and the copy is from
    /// another session or older than [`SERVER_HISTORY_REFRESH_SECS`]
    /// (failures wait the same interval; one fetch at a time).
    #[cfg(feature = "innertube")]
    pub(crate) fn server_history_tick(&mut self, now: std::time::Instant) -> iced::Task<Message> {
        if self.route != Route::History
            || !(self.logged_in || self.cookie_logged_in)
            || self.server_history_busy
        {
            return iced::Task::none();
        }
        let other_session = self
            .server_history
            .as_ref()
            .is_some_and(|s| s.gen != self.session_gen);
        let stale = self
            .server_history_tried
            .is_none_or(|at| now.duration_since(at).as_secs() >= SERVER_HISTORY_REFRESH_SECS);
        if !other_session && !stale {
            return iced::Task::none();
        }
        self.server_history_busy = true;
        self.server_history_tried = Some(now);
        Self::server_history_task(self.session_gen)
    }

    /// Read the account's YouTube Music history (see
    /// [`Self::server_history_tick`]).
    #[cfg(feature = "innertube")]
    pub(crate) fn server_history_task(gen: u64) -> iced::Task<Message> {
        iced::Task::perform(
            async move {
                let fetched_at = now_unix();
                let auth = Self::session_search_auth();
                let result = yutu_core::fetch_server_history(&auth, &local_client_clock()).await;
                (fetched_at, result)
            },
            move |(fetched_at, result)| Message::ServerHistoryLoaded {
                gen,
                fetched_at,
                result,
            },
        )
    }

    /// Push one dislike/clear ("don't recommend") to YouTube Music
    /// (best effort, same local-first contract as [`Self::like_sync_task`]).
    /// Sends `like/dislike` vs `like/removelike` with a `videoId` target.
    #[cfg(feature = "innertube")]
    pub(crate) fn dislike_sync_task(track_id: String, disliked: bool) -> iced::Task<Message> {
        if !Self::has_session() {
            return iced::Task::none();
        }
        iced::Task::perform(
            async move {
                let result = match Self::session_backend().await {
                    Ok(b) => b.rate_dislike(&track_id, disliked).await,
                    Err(e) => Err(e),
                };
                (track_id, disliked, result)
            },
            |(track_id, disliked, result)| Message::DislikeSynced {
                track_id,
                disliked,
                result,
            },
        )
    }

    /// Subscribe to (or unsubscribe from) an artist channel as the
    /// session; the answer may revert the optimistic button state.
    #[cfg(feature = "innertube")]
    pub(crate) fn artist_subscribe_task(
        channel_id: String,
        subscribe: bool,
    ) -> iced::Task<Message> {
        iced::Task::perform(
            async move {
                let result = match Self::session_backend().await {
                    Ok(b) if subscribe => b.subscribe_artist(&channel_id).await,
                    Ok(b) => {
                        b.unsubscribe_artists(std::slice::from_ref(&channel_id))
                            .await
                    }
                    Err(e) => Err(e),
                };
                (channel_id, subscribe, result)
            },
            |(channel_id, subscribed, result)| Message::ArtistSubscribeSynced {
                channel_id,
                subscribed,
                result,
            },
        )
    }

    /// Send the artist page's hide/unhide recommendations token.
    #[cfg(feature = "innertube")]
    pub(crate) fn artist_recs_task(
        channel_id: String,
        hidden: bool,
        token: String,
    ) -> iced::Task<Message> {
        iced::Task::perform(
            async move {
                let auth = Self::session_search_auth();
                let result = yutu_core::raw_artist::raw_feedback(&token, &auth).await;
                (channel_id, hidden, result)
            },
            |(channel_id, hidden, result)| Message::ArtistRecsSynced {
                channel_id,
                hidden,
                result,
            },
        )
    }

    /// Create the playlist on YouTube Music (best effort): success
    /// migrates the local `u{seq}` shell to the real server id. The
    /// create carries the spec's songs; the ones that landed come back
    /// as `seeded` so the post-create flush only retries the rest.
    #[cfg(feature = "innertube")]
    pub(crate) fn playlist_create_sync_task(
        local_id: String,
        spec: NewPlaylistSpec,
    ) -> iced::Task<Message> {
        if !Self::has_session() {
            return iced::Task::none();
        }
        iced::Task::perform(
            async move {
                let backend = Self::session_backend().await;
                let result = match backend {
                    Ok(b) => b.create_server_playlist(&spec).await,
                    Err(e) => Err(e),
                };
                let (result, seeded) = match result {
                    Ok((id, landed)) => (Ok(id), landed),
                    Err(e) => (Err(e), Vec::new()),
                };
                (local_id, spec.title, seeded, result)
            },
            |(local_id, title, seeded, result)| Message::ServerPlaylistCreated {
                local_id,
                title,
                seeded,
                result,
            },
        )
    }

    /// Playlist import read, any source, with progress ticks forwarded
    /// to the dialog:
    /// - YouTube Music: the source's title and tracks, then each music
    ///   video swapped for its song version. Saved login first (private
    ///   lists of the signed-in account read), anonymous fallback.
    /// - Spotify / Apple Music / Deezer / CSV: the source's rows, each
    ///   found on YouTube Music (songs first, a video only when no song
    ///   matches); unmatched rows come back as `missing`.
    ///
    /// A failed source read fails the import; a failed song search keeps
    /// the video (YouTube) or counts the row as missing (others).
    #[cfg(feature = "innertube")]
    pub(crate) fn link_import_task(
        generation: u64,
        source: yutu_core::playlist_sources::ImportSource,
    ) -> iced::Task<Message> {
        use yutu_core::playlist_sources::{fetch_foreign, ImportSource};
        let (tick_tx, mut tick_rx) = tokio::sync::mpsc::unbounded_channel::<(usize, usize)>();
        let platform = source.platform().to_string();
        let fetch = iced::Task::perform(
            async move {
                let tick = |done, total| {
                    let _ = tick_tx.send((done, total));
                };
                let result = match &source {
                    ImportSource::YouTube(id) => match Self::detail_backend().await {
                        Ok(b) => match b.playlist_tracks(id).await {
                            Ok(tracks) => {
                                let title = b.playlist_title(id).await.unwrap_or_default();
                                let (tracks, swapped) =
                                    yutu_core::song_match::resolve_song_versions(tracks, tick)
                                        .await;
                                Ok(LinkImport {
                                    title,
                                    source_rows: tracks.len(),
                                    tracks,
                                    swapped,
                                    missing: Vec::new(),
                                    limit: None,
                                    repeats: 0,
                                })
                            }
                            Err(e) => Err(e),
                        },
                        Err(e) => Err(e),
                    },
                    other => match fetch_foreign(other).await {
                        Ok(pl) => {
                            let source_rows = pl.tracks.len();
                            // One search per distinct song: repeats would
                            // land on the same match anyway.
                            let (rows, repeats) = yutu_core::song_match::dedupe_foreign(pl.tracks);
                            let (tracks, missing) =
                                yutu_core::song_match::resolve_foreign(rows, tick).await;
                            Ok(LinkImport {
                                title: pl.title,
                                tracks,
                                swapped: 0,
                                missing: missing.iter().map(|m| m.label()).collect(),
                                limit: pl.limit,
                                source_rows,
                                repeats,
                            })
                        }
                        Err(e) => Err(e),
                    },
                };
                (generation, platform, result)
            },
            |(generation, platform, result)| Message::PlaylistImportFetched {
                generation,
                platform,
                result,
            },
        );
        // Ends when the fetch drops its sender.
        let forward = iced::Task::stream(futures::stream::poll_fn(move |cx| {
            tick_rx.poll_recv(cx).map(|opt| {
                opt.map(|(done, total)| Message::PlaylistImportProgress {
                    generation,
                    done,
                    total,
                })
            })
        }));
        iced::Task::batch([fetch, forward])
    }

    /// Append one track to a server playlist (best effort).
    #[cfg(feature = "innertube")]
    pub(crate) fn playlist_add_sync_task(
        playlist_id: String,
        track_id: String,
    ) -> iced::Task<Message> {
        if !Self::is_server_playlist(&playlist_id) || !Self::has_session() {
            return iced::Task::none();
        }
        iced::Task::perform(
            async move {
                let result = match Self::session_backend().await {
                    Ok(b) => b.add_to_server_playlist(&playlist_id, &track_id).await,
                    Err(e) => Err(e),
                };
                (playlist_id, track_id, result)
            },
            |(playlist_id, track_id, result)| Self::added_msg(playlist_id, track_id, result),
        )
    }

    /// Delete a server playlist (best effort).
    /// Sends `playlist/delete` with the server `playlistId`.
    #[cfg(feature = "innertube")]
    pub(crate) fn playlist_delete_sync_task(playlist_id: String) -> iced::Task<Message> {
        if !Self::is_server_playlist(&playlist_id) || !Self::has_session() {
            return iced::Task::none();
        }
        iced::Task::perform(
            async move {
                let result = match Self::session_backend().await {
                    Ok(b) => b.delete_server_playlist(&playlist_id).await,
                    Err(e) => Err(e),
                };
                (playlist_id, result)
            },
            |(playlist_id, result)| Self::deleted_msg(playlist_id, result),
        )
    }

    /// Remove one track from a server playlist (best effort).
    /// Sends `browse/edit_playlist` with `ACTION_REMOVE_VIDEO` after
    /// resolving the per-membership `setVideoId` from raw browse JSON.
    #[cfg(feature = "innertube")]
    pub(crate) fn playlist_remove_sync_task(
        playlist_id: String,
        track_id: String,
    ) -> iced::Task<Message> {
        if !Self::is_server_playlist(&playlist_id) || !Self::has_session() {
            return iced::Task::none();
        }
        iced::Task::perform(
            async move {
                let result = match Self::session_backend().await {
                    Ok(b) => b.remove_from_server_playlist(&playlist_id, &track_id).await,
                    Err(e) => Err(e),
                };
                (playlist_id, track_id, result)
            },
            |(playlist_id, track_id, result)| Self::removed_msg(playlist_id, track_id, result),
        )
    }

    /// Remove one copy of a song a server playlist holds more than once
    /// (best effort). `copy` is the pending row's `occurrence/keep`:
    /// the server drops that copy only while more than `keep` remain.
    #[cfg(feature = "innertube")]
    pub(crate) fn playlist_remove_one_sync_task(
        playlist_id: String,
        track_id: String,
        copy: String,
    ) -> iced::Task<Message> {
        if !Self::is_server_playlist(&playlist_id) || !Self::has_session() {
            return iced::Task::none();
        }
        iced::Task::perform(
            async move {
                let result = match Self::session_backend().await {
                    Ok(b) => Self::remove_copy(&b, &playlist_id, &track_id, Some(&copy)).await,
                    Err(e) => Err(e),
                };
                (playlist_id, track_id, copy, result)
            },
            |(playlist_id, track_id, copy, result)| {
                Self::removed_copy_msg(playlist_id, track_id, Some(copy), result)
            },
        )
    }

    /// `occurrence/keep` (a one-copy remove's pending title) as the
    /// server's keep rule; anything else reads as no rule.
    #[cfg(feature = "innertube")]
    pub(crate) fn parse_remove_copy(copy: &str) -> Option<yutu_core::PlaylistKeep> {
        let (occurrence, keep) = copy.split_once('/')?;
        Some(yutu_core::PlaylistKeep {
            occurrence: occurrence.trim().parse().ok()?,
            keep: keep.trim().parse().ok()?,
        })
    }

    /// Server remove for a pending or fresh row: every copy without
    /// `copy`, one copy with it. A `copy` that does not parse removes
    /// nothing (never every copy: the user asked for one).
    #[cfg(feature = "innertube")]
    pub(crate) async fn remove_copy(
        backend: &yutu_core::InnertubeBackend,
        playlist_id: &str,
        track_id: &str,
        copy: Option<&str>,
    ) -> Result<(), String> {
        match copy {
            None => {
                backend
                    .remove_from_server_playlist(playlist_id, track_id)
                    .await
            }
            Some(c) => match Self::parse_remove_copy(c) {
                Some(keep) => {
                    backend
                        .remove_from_server_playlist_keeping(playlist_id, track_id, Some(keep))
                        .await
                }
                None => Ok(()),
            },
        }
    }

    /// Rename a server playlist (best effort).
    /// Sends `browse/edit_playlist` with `ACTION_SET_PLAYLIST_NAME`.
    #[cfg(feature = "innertube")]
    pub(crate) fn playlist_rename_sync_task(
        playlist_id: String,
        title: String,
    ) -> iced::Task<Message> {
        if !Self::is_server_playlist(&playlist_id) || !Self::has_session() {
            return iced::Task::none();
        }
        iced::Task::perform(
            async move {
                let result = match Self::session_backend().await {
                    Ok(b) => b.rename_server_playlist(&playlist_id, &title).await,
                    Err(e) => Err(e),
                };
                (playlist_id, title, result)
            },
            |(playlist_id, title, result)| Self::renamed_msg(playlist_id, title, result),
        )
    }

    /// Push a playlist's manual order (best effort): moves planned
    /// against the server's current order, `browse/edit_playlist` with
    /// `ACTION_MOVE_VIDEO_BEFORE`.
    #[cfg(feature = "innertube")]
    pub(crate) fn playlist_order_sync_task(
        playlist_id: String,
        order: Vec<String>,
    ) -> iced::Task<Message> {
        if !Self::is_server_playlist(&playlist_id) || !Self::has_session() {
            return iced::Task::none();
        }
        iced::Task::perform(
            async move {
                let result = match Self::session_backend().await {
                    Ok(b) => b.reorder_server_playlist(&playlist_id, &order).await,
                    Err(e) => Err(e),
                };
                (playlist_id, order, result)
            },
            |(playlist_id, order, result)| Self::ordered_msg(playlist_id, order, result),
        )
    }

    /// Result message for one server playlist reorder.
    #[cfg(feature = "innertube")]
    pub(crate) fn ordered_msg(
        playlist_id: String,
        order: Vec<String>,
        result: Result<(), String>,
    ) -> Message {
        Message::ServerPlaylistSynced {
            detail: format!("YouTube reorder of {playlist_id} failed"),
            op: PlaylistSyncOp::Order { playlist_id, order },
            result,
        }
    }

    /// Offline builds: server sync is a no-op (local state is the truth).
    #[cfg(not(feature = "innertube"))]
    pub(crate) fn playlist_order_sync_task(
        _playlist_id: String,
        _order: Vec<String>,
    ) -> iced::Task<Message> {
        iced::Task::none()
    }

    /// Offline builds: server sync is a no-op (local state is the truth).
    #[cfg(not(feature = "innertube"))]
    pub(crate) fn like_sync_task(_track_id: String, _liked: bool) -> iced::Task<Message> {
        iced::Task::none()
    }

    /// Offline builds: no session, nothing to send.
    #[cfg(not(feature = "innertube"))]
    pub(crate) fn artist_subscribe_task(
        _channel_id: String,
        _subscribe: bool,
    ) -> iced::Task<Message> {
        iced::Task::none()
    }

    /// Offline builds: no session, nothing to send.
    #[cfg(not(feature = "innertube"))]
    pub(crate) fn artist_recs_task(
        _channel_id: String,
        _hidden: bool,
        _token: String,
    ) -> iced::Task<Message> {
        iced::Task::none()
    }

    /// Offline builds: server sync is a no-op (local state is the truth).
    #[cfg(not(feature = "innertube"))]
    pub(crate) fn dislike_sync_task(_track_id: String, _disliked: bool) -> iced::Task<Message> {
        iced::Task::none()
    }

    /// Offline builds: server sync is a no-op (local state is the truth).
    #[cfg(not(feature = "innertube"))]
    pub(crate) fn playlist_create_sync_task(
        _local_id: String,
        _spec: NewPlaylistSpec,
    ) -> iced::Task<Message> {
        iced::Task::none()
    }

    /// Offline builds: server sync is a no-op (local state is the truth).
    #[cfg(not(feature = "innertube"))]
    pub(crate) fn playlist_add_sync_task(
        _playlist_id: String,
        _track_id: String,
    ) -> iced::Task<Message> {
        iced::Task::none()
    }

    /// Offline builds: server sync is a no-op (local state is the truth).
    #[cfg(not(feature = "innertube"))]
    pub(crate) fn playlist_delete_sync_task(_playlist_id: String) -> iced::Task<Message> {
        iced::Task::none()
    }

    /// Offline builds: server sync is a no-op (local state is the truth).
    #[cfg(not(feature = "innertube"))]
    pub(crate) fn playlist_remove_one_sync_task(
        _playlist_id: String,
        _track_id: String,
        _copy: String,
    ) -> iced::Task<Message> {
        iced::Task::none()
    }

    /// Offline builds: server sync is a no-op (local state is the truth).
    #[cfg(not(feature = "innertube"))]
    pub(crate) fn playlist_remove_sync_task(
        _playlist_id: String,
        _track_id: String,
    ) -> iced::Task<Message> {
        iced::Task::none()
    }

    /// Offline builds: no HTTP client, nothing to probe.
    #[cfg(not(feature = "update"))]
    pub(crate) fn update_check_task(_current: String) -> iced::Task<Message> {
        iced::Task::none()
    }

    /// Self-update probe (best effort): latest GitHub release tag vs
    /// this build. Silent unless newer (see the completion handler).
    #[cfg(feature = "update")]
    pub(crate) fn update_check_task(current: String) -> iced::Task<Message> {
        iced::Task::perform(
            async move { yutu_core::fetch_update_info(&current).await },
            |result| Message::UpdateCheckCompleted { result },
        )
    }

    /// Self-update download (best effort): the release artifact for
    /// this machine plus its checksum sidecar, with per-chunk progress
    /// forwarded like the playlist import ticks. `gen` quarantines
    /// stale progress after the modal is dismissed mid-download.
    #[cfg(feature = "update")]
    pub(crate) fn update_download_task(tag: String, gen: u64) -> iced::Task<Message> {
        let (tick_tx, tick_rx) = tokio::sync::mpsc::unbounded_channel();
        let fetch = iced::Task::perform(
            async move {
                let result = async {
                    let asset = yutu_core::release_asset_for(&tag)
                        .ok_or_else(|| "no update build for this platform".to_string())?;
                    let dir = std::env::temp_dir().join(yutu_core::update_scratch_name(&tag));
                    yutu_core::download_release_asset(&asset, &dir, &|downloaded, total| {
                        let _ = tick_tx.send((downloaded, total));
                    })
                    .await
                }
                .await;
                (gen, result)
            },
            |(gen, result)| Message::UpdateDownloaded { gen, result },
        );
        // Progress ticks end when the download drops its sender; late
        // ticks after completion are quarantined by generation.
        let forward = iced::Task::stream(Self::update_tick_stream(tick_rx, gen));
        iced::Task::batch([fetch, forward])
    }

    /// Forward update download ticks as messages (same combinator as
    /// the import ticks: order preserved, ends when the download drops
    /// its sender).
    #[cfg(feature = "update")]
    pub(crate) fn update_tick_stream(
        mut tick_rx: tokio::sync::mpsc::UnboundedReceiver<(u64, Option<u64>)>,
        gen: u64,
    ) -> impl futures::Stream<Item = Message> {
        futures::stream::poll_fn(move |cx| {
            tick_rx.poll_recv(cx).map(|opt| {
                opt.map(|(downloaded, total)| Message::UpdateProgress {
                    gen,
                    downloaded,
                    total,
                })
            })
        })
    }

    /// Self-update install (blocking file work on a background task):
    /// verify, unpack/replace per platform, then the completion
    /// handler relaunches (or exits for the Windows installer).
    #[cfg(feature = "update")]
    pub(crate) fn update_install_task(
        downloaded: yutu_core::DownloadedAsset,
    ) -> iced::Task<Message> {
        iced::Task::perform(
            async move { yutu_core::install_update_asset(&downloaded) },
            |result| Message::UpdateInstalled { result },
        )
    }

    /// Offline builds: update installs never start (no HTTP client, so
    /// no download can complete into one).
    #[cfg(not(feature = "update"))]
    pub(crate) fn update_install_task(
        _downloaded: yutu_core::DownloadedAsset,
    ) -> iced::Task<Message> {
        iced::Task::none()
    }

    /// Offline builds: server sync is a no-op (local state is the truth).
    #[cfg(not(feature = "innertube"))]
    pub(crate) fn playlist_rename_sync_task(
        _playlist_id: String,
        _title: String,
    ) -> iced::Task<Message> {
        iced::Task::none()
    }

    /// Start a sync pull (manual or scheduled): replays pending pushes,
    /// then pulls web changes through the saved session (OAuth preferred,
    /// cookie fallback). Silent no-op while busy; honest status when
    /// signed out.
    #[cfg(feature = "innertube")]
    pub(crate) fn start_sync(&mut self, auto: bool) -> iced::Task<Message> {
        if self.import_active || self.login_busy {
            return iced::Task::none();
        }
        let pull = if std::path::Path::new(&oauth_path()).exists() {
            Some(Self::sync_oauth_task(self.library_path.clone()))
        } else if cookie_session_exists() {
            Some(Self::sync_cookie_task(self.library_path.clone()))
        } else {
            None
        };
        let Some(pull) = pull else {
            self.status = self.language.sync_needs_signin();
            self.publish_mpris();
            return iced::Task::none();
        };
        self.login_busy = true;
        self.import_active = true;
        self.sync_active = true;
        self.status = if auto {
            "Auto-syncing with YouTube Music…".into()
        } else {
            "Syncing with YouTube Music…".into()
        };
        self.publish_mpris();
        iced::Task::batch([self.replay_pending_tasks(), pull])
    }

    /// Re-fire every pending push (sync replays leftovers before the
    /// pull reads; successes clear their rows, failures stay queued).
    /// One task over one connection, pushes applied in record order:
    /// firing one login per row (hundreds after a long offline stretch)
    /// overran the connection and every push failed at once. A failed
    /// connect pushes nothing (the rows stay queued for the next sync).
    /// Rows a push would ignore anyway (local lists, gone shells) are
    /// skipped up front. Results arrive as the usual per-push messages.
    #[cfg(feature = "innertube")]
    pub(crate) fn replay_pending_tasks(&self) -> iced::Task<Message> {
        if !Self::has_session() {
            return iced::Task::none();
        }
        let Ok(store) = LibraryStore::open(&self.library_path) else {
            return iced::Task::none();
        };
        let ops: Vec<yutu_core::PendingOp> = store
            .pending_ops()
            .unwrap_or_default()
            .into_iter()
            .filter(|op| self.replayable(op))
            .collect();
        if ops.is_empty() {
            return iced::Task::none();
        }
        iced::Task::perform(
            async move {
                let backend = match Self::session_backend().await {
                    Ok(b) => b,
                    Err(e) => {
                        yutu_core::app_log::warn(
                            "yutu-sync",
                            format!("replay of {} pending changes skipped: {e}", ops.len()),
                        );
                        return Vec::new();
                    }
                };
                let mut out = Vec::with_capacity(ops.len());
                for op in ops {
                    if let Some(msg) = Self::run_pending_op(&backend, op).await {
                        out.push(msg);
                    }
                }
                out
            },
            std::convert::identity,
        )
        .then(|msgs: Vec<Message>| iced::Task::batch(msgs.into_iter().map(iced::Task::done)))
    }

    /// Whether a pending row would push anything: rates always, list
    /// edits only for server lists, create/rename only while the list
    /// still exists locally (same gates the single-push tasks apply).
    #[cfg(feature = "innertube")]
    pub(crate) fn replayable(&self, op: &yutu_core::PendingOp) -> bool {
        let pid = op.playlist_id.as_deref();
        let exists = |id: &str| self.user_playlists.iter().any(|p| p.id == id);
        match op.op.as_str() {
            "like" | "unlike" | "dislike" | "undislike" => op.track_id.is_some(),
            "add" | "remove" => op.track_id.is_some() && pid.is_some_and(Self::is_server_playlist),
            "delete" => pid.is_some_and(Self::is_server_playlist),
            "rename" => {
                op.title.is_some()
                    && pid.is_some_and(|id| Self::is_server_playlist(id) && exists(id))
            }
            "create" => op.title.is_some() && pid.is_some_and(exists),
            "order" => {
                op.title.is_some()
                    && pid.is_some_and(|id| Self::is_server_playlist(id) && exists(id))
            }
            _ => false,
        }
    }

    /// Push one pending row over a shared backend and build the same
    /// result message its single-push task would.
    #[cfg(feature = "innertube")]
    pub(crate) async fn run_pending_op(
        backend: &yutu_core::InnertubeBackend,
        op: yutu_core::PendingOp,
    ) -> Option<Message> {
        let yutu_core::PendingOp {
            op,
            playlist_id,
            track_id,
            title,
        } = op;
        Some(match op.as_str() {
            "like" | "unlike" => {
                let track_id = track_id?;
                let liked = op == "like";
                let result = backend.rate_like(&track_id, liked).await;
                Message::LikeSynced {
                    track_id,
                    liked,
                    result,
                }
            }
            "dislike" | "undislike" => {
                let track_id = track_id?;
                let disliked = op == "dislike";
                let result = backend.rate_dislike(&track_id, disliked).await;
                Message::DislikeSynced {
                    track_id,
                    disliked,
                    result,
                }
            }
            "add" => {
                let (pid, tid) = (playlist_id?, track_id?);
                let result = backend.add_to_server_playlist(&pid, &tid).await;
                Self::added_msg(pid, tid, result)
            }
            "remove" => {
                // A title makes it a one-copy remove (`occurrence/keep`).
                let (pid, tid) = (playlist_id?, track_id?);
                let result = Self::remove_copy(backend, &pid, &tid, title.as_deref()).await;
                Self::removed_copy_msg(pid, tid, title, result)
            }
            "delete" => {
                let pid = playlist_id?;
                let result = backend.delete_server_playlist(&pid).await;
                Self::deleted_msg(pid, result)
            }
            "rename" => {
                let (pid, title) = (playlist_id?, title?);
                let result = backend.rename_server_playlist(&pid, &title).await;
                Self::renamed_msg(pid, title, result)
            }
            "order" => {
                // The order to push rides in `title`, one id per line.
                let pid = playlist_id?;
                let order: Vec<String> = title?.lines().map(str::to_string).collect();
                let result = backend.reorder_server_playlist(&pid, &order).await;
                Self::ordered_msg(pid, order, result)
            }
            "create" => {
                let (local_id, title) = (playlist_id?, title?);
                let spec = NewPlaylistSpec::titled(title.clone());
                let (result, seeded) = match backend.create_server_playlist(&spec).await {
                    Ok((id, landed)) => (Ok(id), landed),
                    Err(e) => (Err(e), Vec::new()),
                };
                Message::ServerPlaylistCreated {
                    local_id,
                    title,
                    seeded,
                    result,
                }
            }
            _ => return None,
        })
    }

    /// Result message for one server playlist add.
    #[cfg(feature = "innertube")]
    pub(crate) fn added_msg(
        playlist_id: String,
        track_id: String,
        result: Result<(), String>,
    ) -> Message {
        Message::ServerPlaylistSynced {
            detail: format!("YouTube add of {track_id} to {playlist_id} failed"),
            op: PlaylistSyncOp::Add {
                playlist_id,
                track_id,
            },
            result,
        }
    }

    /// Result message for one server playlist remove.
    #[cfg(feature = "innertube")]
    pub(crate) fn removed_msg(
        playlist_id: String,
        track_id: String,
        result: Result<(), String>,
    ) -> Message {
        Self::removed_copy_msg(playlist_id, track_id, None, result)
    }

    /// Result message for one server playlist remove, every copy
    /// (`copy` None) or one copy (`occurrence/keep`).
    #[cfg(feature = "innertube")]
    pub(crate) fn removed_copy_msg(
        playlist_id: String,
        track_id: String,
        copy: Option<String>,
        result: Result<(), String>,
    ) -> Message {
        Message::ServerPlaylistSynced {
            detail: format!("YouTube remove of {track_id} from {playlist_id} failed"),
            op: PlaylistSyncOp::Remove {
                playlist_id,
                track_id,
                copy,
            },
            result,
        }
    }

    /// Result message for one server playlist delete.
    #[cfg(feature = "innertube")]
    pub(crate) fn deleted_msg(playlist_id: String, result: Result<(), String>) -> Message {
        Message::ServerPlaylistSynced {
            detail: format!("YouTube delete of {playlist_id} failed"),
            op: PlaylistSyncOp::Delete { playlist_id },
            result,
        }
    }

    /// Result message for one server playlist rename.
    #[cfg(feature = "innertube")]
    pub(crate) fn renamed_msg(
        playlist_id: String,
        title: String,
        result: Result<(), String>,
    ) -> Message {
        Message::ServerPlaylistSynced {
            detail: format!("YouTube rename of {playlist_id} failed"),
            op: PlaylistSyncOp::Rename { playlist_id, title },
            result,
        }
    }

    /// Record a completed pull (any kind) for the scheduler + label.
    #[cfg(feature = "innertube")]
    pub(crate) fn mark_synced(&mut self) {
        self.last_sync = Some(std::time::Instant::now());
        let unix = now_unix();
        self.last_sync_unix = Some(unix);
        if let Ok(store) = LibraryStore::open(&self.library_path) {
            let _ = store.set_pref("last_sync_unix", &unix.to_string());
        }
    }

    /// Suggestion popup: one light query (texts only, no tracks), as
    /// the session so the account's search history rows come first
    /// (with the tokens that remove them). Empty `query` = recent
    /// searches only.
    #[cfg(feature = "innertube")]
    pub(crate) async fn live_suggest(query: &str) -> Result<Vec<yutu_core::Suggestion>, String> {
        let auth = Self::session_search_auth();
        yutu_core::raw_search_suggestions(query, &auth).await
    }

    /// Recent searches for the empty, focused search box (no debounce:
    /// nothing is being typed).
    #[cfg(feature = "innertube")]
    pub(crate) fn search_history_task(gen: u64) -> iced::Task<Message> {
        iced::Task::perform(
            async move { (gen, Self::live_suggest("").await) },
            |(gen, result)| Message::SuggestCompleted { gen, result },
        )
    }

    /// Remove one search from the account's history.
    #[cfg(feature = "innertube")]
    pub(crate) fn remove_search_history_task(text: String, token: String) -> iced::Task<Message> {
        iced::Task::perform(
            async move {
                let auth = Self::session_search_auth();
                let result = yutu_core::remove_search_history(&token, &auth).await;
                (text, result)
            },
            |(text, result)| Message::SearchHistoryRemoved { text, result },
        )
    }

    /// Show the account's recent searches under the empty search box
    /// (focus, or the query cleared while typing), like the web
    /// player. Signed-out sessions have no synced history: nothing.
    pub(crate) fn open_search_history(&mut self) -> iced::Task<Message> {
        if !self.signed_in() || !self.search_query.trim().is_empty() {
            return iced::Task::none();
        }
        self.suggest_gen = self.suggest_gen.wrapping_add(1);
        self.suggest_idx = None;
        self.show_suggest = true;
        #[cfg(feature = "innertube")]
        {
            Self::search_history_task(self.suggest_gen)
        }
        #[cfg(not(feature = "innertube"))]
        {
            iced::Task::none()
        }
    }

    /// Trash button on a history row: gone from the popup at once, and
    /// from the account (a failure brings it back on the next fetch).
    /// The search box keeps focus, like the web player.
    pub(crate) fn remove_search_history(&mut self, text: String) -> iced::Task<Message> {
        self.history_removed.insert(text.clone());
        let token = self.history_tokens.remove(&text);
        self.suggest.retain(|s| *s != text);
        self.suggest_idx = None;
        let refocus = iced::widget::operation::focus(SEARCH_INPUT_ID).chain(Self::focus_probe());
        #[cfg(feature = "innertube")]
        if let Some(token) = token {
            return iced::Task::batch([refocus, Self::remove_search_history_task(text, token)]);
        }
        #[cfg(not(feature = "innertube"))]
        let _ = token;
        refocus
    }

    /// Store a suggestion answer: removed searches stay hidden, history
    /// rows remember their removal token. Recent searches (empty box)
    /// list up to [`HISTORY_SUGGEST_MAX`], typed ones six rows.
    pub(crate) fn store_suggestions(&mut self, rows: Vec<yutu_core::Suggestion>) {
        let cap = if self.search_query.trim().is_empty() {
            HISTORY_SUGGEST_MAX
        } else {
            6
        };
        self.history_tokens.clear();
        self.suggest = rows
            .into_iter()
            .filter(|r| !self.history_removed.contains(&r.text))
            .take(cap)
            .map(|r| {
                if let Some(token) = r.history_token {
                    self.history_tokens.insert(r.text.clone(), token);
                }
                r.text
            })
            .collect();
    }

    /// Suggestion debounce ([`SUGGEST_DEBOUNCE`], shorter than the
    /// search's: suggestions are not recorded in the search history).
    #[cfg(feature = "innertube")]
    pub(crate) fn suggest_debounce_task(gen: u64, query: String) -> iced::Task<Message> {
        iced::Task::perform(
            async move {
                tokio::time::sleep(SUGGEST_DEBOUNCE).await;
                let result = Self::live_suggest(&query).await;
                (gen, result)
            },
            |(gen, result)| Message::SuggestCompleted { gen, result },
        )
    }

    /// Shared keystroke/pick flow for the search input: keystrokes keep
    /// the popup open, picks close it. Either way the highlight resets
    /// (it indexes the previous suggestion list). One paint per query:
    /// keystrokes clear the old rows and schedule the debounced live
    /// search, so the live payload is the only paint (no premature
    /// catalog snapshot that the server order then replaces).
    /// Pasted links and ids (songs, albums, artists, playlists,
    /// `@handle`s) and `@name` artist searches: a link (never a useful
    /// query) skips the text search and only looks up what it names; a
    /// bare id also searches as text, and the lookup adds its row on
    /// top once it proves real.
    pub(crate) fn apply_search_input(
        &mut self,
        q: String,
        popup_open: bool,
    ) -> iced::Task<Message> {
        self.link_gen = self.link_gen.wrapping_add(1);
        self.link_hits.clear();
        self.link_lookup = None;
        self.link_missing = false;
        self.link_enter_pending = false;
        let found = yutu_core::parse_music_link(&q);
        if let Some(link) = found.clone().filter(|l| l.link) {
            self.search_query = q;
            self.search_gen = self.search_gen.wrapping_add(1);
            self.suggest_gen = self.suggest_gen.wrapping_add(1);
            self.suggest_idx = None;
            self.suggest.clear();
            self.results = SearchResults::default();
            self.all_results = SearchAll::default();
            self.searching = false;
            self.show_suggest = true;
            return self.start_link_lookup(link);
        }
        let task = self.apply_search_query(q, popup_open);
        match found {
            Some(link) => iced::Task::batch([task, self.start_link_lookup(link)]),
            None => task,
        }
    }

    /// Find what a link / id names: known songs, albums, artists and
    /// playlists answer at once, else one lookup
    /// ([`Message::LinkResolved`] / [`Message::LinkCollectionResolved`]).
    /// `@name` searches wait out the typing debounce first.
    pub(crate) fn start_link_lookup(&mut self, link: yutu_core::MusicLink) -> iced::Task<Message> {
        use yutu_core::LinkKind;
        let known = match link.kind {
            LinkKind::Video => self
                .find_track(&link.id)
                .filter(|t| !t.title.is_empty())
                .map(LinkHit::Song),
            LinkKind::Album => self.album_hit(&link.id).cloned().map(LinkHit::Album),
            LinkKind::Artist => self.artist_hit(&link.id).cloned().map(LinkHit::Artist),
            LinkKind::Playlist => self.remote_playlist_hit(&link.id).map(LinkHit::Playlist),
            LinkKind::AlbumPlaylist | LinkKind::Handle | LinkKind::ArtistSearch => None,
        };
        if let Some(hit) = known {
            self.link_hits = vec![hit];
            self.suggest_idx = None;
            return iced::Task::batch(self.popup_art_tasks());
        }
        let gen = self.link_gen;
        let id = link.id.clone();
        let kind = link.kind;
        self.link_lookup = Some(link);
        match kind {
            LinkKind::Video => iced::Task::perform(
                async move { (hydrate_one(id.clone()).await, id) },
                move |(tracks, id)| Message::LinkResolved { gen, id, tracks },
            ),
            LinkKind::ArtistSearch => {
                // The timer is built inside the task (it needs the runtime).
                iced::Task::perform(
                    async { tokio::time::sleep(SEARCH_DEBOUNCE).await },
                    move |()| Message::LinkDebounced { gen },
                )
            }
            _ => self.link_fetch(gen),
        }
    }

    /// The pending lookup's network half (album / artist / playlist /
    /// handle / `@name`). Offline builds browse nothing: links say so.
    pub(crate) fn link_fetch(&mut self, gen: u64) -> iced::Task<Message> {
        if gen != self.link_gen {
            return iced::Task::none();
        }
        let Some(link) = self.link_lookup.clone() else {
            return iced::Task::none();
        };
        #[cfg(feature = "innertube")]
        {
            Self::link_collection_task(gen, link.kind, link.id, self.language.hl())
        }
        #[cfg(not(feature = "innertube"))]
        {
            let _ = link;
            self.link_finished(Vec::new())
        }
    }

    /// Album / artist / playlist / handle / `@name` lookup. Album
    /// playlists (`OLAK5uy_`) open as their album, like YouTube Music
    /// does, and fall back to a plain playlist when no album shows.
    #[cfg(feature = "innertube")]
    fn link_collection_task(
        gen: u64,
        kind: yutu_core::LinkKind,
        id: String,
        hl: &'static str,
    ) -> iced::Task<Message> {
        use yutu_core::raw_browse::{raw_album_browse_id, raw_resolve_handle};
        use yutu_core::LinkKind;
        async fn album(id: String) -> LinkLanded {
            let result = async {
                let backend = AppState::detail_backend().await?;
                backend.album_tracklist(&id).await
            }
            .await;
            LinkLanded::Album { id, result }
        }
        async fn playlist(id: String) -> LinkLanded {
            let title = async {
                let backend = AppState::detail_backend().await?;
                backend.playlist_title(&id).await
            }
            .await
            .ok()
            .filter(|t| !t.trim().is_empty());
            let result = live_playlist_tracks(&id).await;
            LinkLanded::Playlist { id, title, result }
        }
        async fn artist(id: String, hl: &'static str) -> LinkLanded {
            let auth = AppState::session_search_auth();
            let result = yutu_core::raw_artist::raw_artist_page(&id, hl, &auth).await;
            LinkLanded::Artist { id, result }
        }
        async fn artist_search(name: String, hl: &'static str) -> LinkLanded {
            let auth = AppState::session_search_auth();
            let (channel, found) = tokio::join!(
                async {
                    if yutu_core::is_handle(&name) {
                        raw_resolve_handle(&name).await.ok().flatten()
                    } else {
                        None
                    }
                },
                yutu_core::lookup_search_filtered(&name, yutu_core::SearchFilterKind::Artists),
            );
            let artists = found.map(|r| r.artists);
            // The exact handle leads; its page is fetched only when the
            // search did not already bring its card.
            let listed = |ch: &str| {
                artists
                    .as_ref()
                    .is_ok_and(|list| list.iter().any(|a| a.id == ch))
            };
            let page = match &channel {
                Some(ch) if !listed(ch) => yutu_core::raw_artist::raw_artist_page(ch, hl, &auth)
                    .await
                    .ok(),
                _ => None,
            };
            LinkLanded::Artists {
                channel,
                page,
                artists,
            }
        }
        iced::Task::perform(
            async move {
                match kind {
                    LinkKind::Album => album(id).await,
                    LinkKind::AlbumPlaylist => match raw_album_browse_id(&id).await {
                        Ok(browse) => album(browse).await,
                        Err(_) => playlist(id).await,
                    },
                    LinkKind::Artist => artist(id, hl).await,
                    LinkKind::Handle => match raw_resolve_handle(&id).await {
                        Ok(Some(channel)) => artist(channel, hl).await,
                        Ok(None) => LinkLanded::Artist {
                            id,
                            result: Err("no channel for this handle".into()),
                        },
                        Err(e) => LinkLanded::Artist { id, result: Err(e) },
                    },
                    LinkKind::ArtistSearch => artist_search(id, hl).await,
                    LinkKind::Playlist | LinkKind::Video => playlist(id).await,
                }
            },
            move |landed| Message::LinkCollectionResolved { gen, landed },
        )
    }

    /// A song lookup came back: the song becomes the popup's first
    /// row; a link that names nothing says so, a bare id just stays a
    /// text query.
    pub(crate) fn link_resolved(
        &mut self,
        gen: u64,
        id: String,
        tracks: Vec<Track>,
    ) -> iced::Task<Message> {
        if gen != self.link_gen || self.link_lookup.as_ref().is_none_or(|v| v.id != id) {
            return iced::Task::none();
        }
        let hits = match tracks.into_iter().find(|t| t.id == id) {
            Some(t) => {
                let tracks = self.register_tracks_mem(vec![t]);
                self.cache_tracks_background(tracks.clone());
                tracks.into_iter().map(LinkHit::Song).collect()
            }
            None => Vec::new(),
        };
        self.link_finished(hits)
    }

    /// An album / artist / playlist / handle / `@name` lookup came
    /// back: its cards head the popup, and what it fetched lands in
    /// the same caches the pages read (the page opens with no second
    /// fetch, and its right-click menu knows it).
    pub(crate) fn link_collection_resolved(
        &mut self,
        gen: u64,
        landed: LinkLanded,
    ) -> iced::Task<Message> {
        if gen != self.link_gen || self.link_lookup.is_none() {
            return iced::Task::none();
        }
        let mut tasks = Vec::new();
        let hits: Vec<LinkHit> = match landed {
            LinkLanded::Album { id, result } => {
                let album = result.as_ref().ok().and_then(|tracks| {
                    let first = tracks.first()?;
                    let title = first.album.clone().filter(|t| !t.is_empty())?;
                    Some(Album {
                        id: id.clone(),
                        title,
                        artist: first.artist.clone(),
                        year: None,
                        thumbnail_url: Self::album_art_from_tracks(tracks),
                    })
                });
                if let Some(a) = &album {
                    self.album_meta.insert(id.clone(), a.clone());
                    self.absorb_page_entities([], [a.clone()]);
                    tasks.push(self.update(Message::AlbumLiveLoaded {
                        album_id: id,
                        result,
                    }));
                }
                album.map(LinkHit::Album).into_iter().collect()
            }
            LinkLanded::Artist { id, result } => match result {
                Ok(page) if !page.name.is_empty() => {
                    let artist = self.adopt_link_artist(id, page, &mut tasks);
                    vec![LinkHit::Artist(artist)]
                }
                _ => Vec::new(),
            },
            LinkLanded::Artists {
                channel,
                page,
                artists,
            } => {
                let mut list = artists.unwrap_or_default();
                match (channel, page) {
                    (Some(ch), Some(page)) if !page.name.is_empty() => {
                        let artist = self.adopt_link_artist(ch, page, &mut tasks);
                        list.retain(|a| a.id != artist.id);
                        list.insert(0, artist);
                    }
                    (Some(ch), _) => {
                        if let Some(pos) = list.iter().position(|a| a.id == ch) {
                            let artist = list.remove(pos);
                            list.insert(0, artist);
                        }
                    }
                    _ => {}
                }
                list.truncate(POPUP_HITS);
                for a in &list {
                    self.artist_meta.insert(a.id.clone(), a.clone());
                }
                self.absorb_page_entities(list.clone(), []);
                list.into_iter().map(LinkHit::Artist).collect()
            }
            LinkLanded::Playlist { id, title, result } => {
                let tracks = result.as_ref().map(Vec::as_slice).unwrap_or_default();
                match title {
                    Some(title) if !tracks.is_empty() => {
                        let hit = PlaylistHit {
                            id: id.clone(),
                            title,
                            author: String::new(),
                            detail: self.language.song_count(tracks.len()),
                            thumbnail_url: Self::album_art_from_tracks(tracks),
                        };
                        self.remote_playlist_meta.insert(id.clone(), hit.clone());
                        tasks.push(self.update(Message::RemotePlaylistLoaded { id, result }));
                        vec![LinkHit::Playlist(hit)]
                    }
                    _ => Vec::new(),
                }
            }
        };
        tasks.push(self.link_finished(hits));
        iced::Task::batch(tasks)
    }

    /// Register an artist a link named (its page feeds the page cache).
    fn adopt_link_artist(
        &mut self,
        id: String,
        page: yutu_core::ArtistPage,
        tasks: &mut Vec<iced::Task<Message>>,
    ) -> Artist {
        let artist = Artist {
            id: id.clone(),
            name: page.name.clone(),
            thumbnail_url: page.thumbnail_url.clone(),
        };
        self.artist_meta.insert(id.clone(), artist.clone());
        self.absorb_page_entities([artist.clone()], []);
        tasks.push(self.update(Message::ArtistPageLoaded {
            channel_id: id,
            result: Ok(page),
        }));
        artist
    }

    /// Settle the pending lookup: its rows replace the skeleton (the
    /// first is the default pick), or a link says nothing was found.
    /// An Enter pressed while it loaded acts now: the first row plays
    /// or opens; a bare id that named nothing searches as text.
    fn link_finished(&mut self, hits: Vec<LinkHit>) -> iced::Task<Message> {
        let Some(link) = self.link_lookup.take() else {
            return iced::Task::none();
        };
        let enter = std::mem::take(&mut self.link_enter_pending);
        if hits.is_empty() {
            self.link_missing = link.link;
            if enter && !link.link {
                return self.update(Message::SearchStay);
            }
            return iced::Task::none();
        }
        self.link_hits = hits;
        // The new rows are the default pick: earlier highlights
        // indexed the list without them.
        self.suggest_idx = None;
        let mut tasks = self.popup_art_tasks();
        if enter {
            self.show_suggest = false;
            let msg = self.link_hits[0].open_message();
            tasks.push(self.update(msg));
        }
        iced::Task::batch(tasks)
    }

    /// Skeleton rows stand in for a link still loading.
    pub(crate) fn link_loading(&self) -> bool {
        self.link_lookup.as_ref().is_some_and(|l| l.link)
    }

    /// Top results under the suggestions: the server's mixed order
    /// (top hit first, then songs, artists, albums and playlists as
    /// ranked), or the song rows alone before a mixed answer lands.
    pub(crate) fn popup_hits(&self) -> Vec<SearchHit<'_>> {
        // Hidden explicit songs never surface (one list feeds both the
        // rows and the keyboard selection, so they stay in step).
        let shown = |h: &SearchHit<'_>| !matches!(h, SearchHit::Song(t) if self.hides_track(t));
        if all_empty(&self.all_results) {
            return self
                .results
                .tracks
                .iter()
                .map(SearchHit::Song)
                .filter(shown)
                .take(POPUP_HITS)
                .collect();
        }
        top_hero(&self.all_results)
            .into_iter()
            .chain(order_all_hits(&self.all_results))
            .filter(shown)
            .take(POPUP_HITS)
            .collect()
    }

    /// The text-query half of [`Self::apply_search_input`].
    fn apply_search_query(&mut self, q: String, popup_open: bool) -> iced::Task<Message> {
        self.search_query = q.clone();
        let trimmed = q.trim().to_string();
        self.search_gen = self.search_gen.wrapping_add(1);
        self.suggest_gen = self.suggest_gen.wrapping_add(1);
        self.suggest_idx = None;
        if !popup_open {
            // Explicit submit (Enter on a highlighted suggestion or a
            // suggestion click): land on the Search page like SearchStay,
            // which drops the now-playing drawer so results take focus.
            self.go(Route::Search);
        }
        if trimmed.is_empty() {
            // Cleared box: the last results stay on the page until the
            // next search replaces them (never the empty hint).
            self.suggest.clear();
            self.show_suggest = false;
            self.searching = false;
            if popup_open {
                // Cleared while typing: recent searches, like the web.
                return self.open_search_history();
            }
        } else if trimmed.len() >= 2 {
            self.show_suggest = popup_open;
            // Clear, never preview: the live payload paints once below.
            // Text suggestions stay until the fresh list lands (standard
            // autocomplete); result rows clear so nothing stale or
            // premature flashes before the server order arrives.
            self.results = SearchResults::default();
            self.all_results = SearchAll::default();
            #[cfg(feature = "innertube")]
            {
                let gen = self.search_gen;
                let sgen = self.suggest_gen;
                let q2 = trimmed.clone();
                self.searching = true;
                self.publish_mpris();
                let mut tasks = vec![
                    Self::search_debounce_task(gen, trimmed),
                    Self::suggest_debounce_task(sgen, q2),
                ];
                if !popup_open {
                    // Picks replace the whole query: park the cursor at
                    // the end (it keeps its old position otherwise).
                    tasks.push(Self::search_cursor_end());
                }
                return iced::Task::batch(tasks);
            }
        } else {
            // Single character: no network yet, the last results stay.
            self.suggest.clear();
            self.searching = false;
        }
        if !popup_open && self.search_query.trim().len() >= 2 {
            return Self::search_cursor_end();
        }
        iced::Task::none()
    }

    /// Ask which search field holds keyboard focus (Iced 0.14 inputs
    /// report no focus/blur): the answers drive the collapsed vs
    /// expanded widths. A field missing from the page answers nothing,
    /// so navigation resets the playlist flag itself.
    pub(crate) fn focus_probe() -> iced::Task<Message> {
        iced::Task::batch([
            iced::widget::operation::is_focused(SEARCH_INPUT_ID).map(Message::SearchFocused),
            iced::widget::operation::is_focused(PL_SEARCH_INPUT_ID)
                .map(Message::PlaylistSearchFocused),
        ])
    }

    /// Park the search input cursor at the end (picks replace the
    /// whole query; without this the cursor keeps its old position).
    pub(crate) fn search_cursor_end() -> iced::Task<Message> {
        iced::widget::operation::move_cursor_to_end(SEARCH_INPUT_ID)
    }

    /// Focus the top search field and select its whole query, so the
    /// Search tab and the `/` key (which keeps the page) let typing replace it at once (an
    /// empty field just gets the caret). Probes focus after so the
    /// pill takes its expanded width.
    pub(crate) fn focus_search_select_all() -> iced::Task<Message> {
        iced::widget::operation::focus(SEARCH_INPUT_ID)
            .chain(iced::widget::operation::select_all(SEARCH_INPUT_ID))
            .chain(Self::focus_probe())
    }

    /// Drop keyboard focus (one place): arming any modal returns this
    /// so a background input never keeps its focus ring (or keystrokes)
    /// behind the dialog. There is no Task-level unfocus helper, so
    /// this focuses a sentinel Id no widget carries: the focus walk
    /// unfocuses every non-matching widget, leaving nothing focused.
    /// Same task mechanism as the cursor-end helper.
    pub(crate) fn unfocus_task() -> iced::Task<Message> {
        Self::unfocus_raw().chain(Self::focus_probe())
    }

    fn unfocus_raw() -> iced::Task<Message> {
        iced::widget::operation::focus(iced::widget::Id::new("__yutu_modal_unfocus"))
    }

    /// Rows behind the open suggest popup: link rows, text
    /// suggestions, then the top results. Zero when the popup is closed.
    pub(crate) fn suggest_count(&self) -> usize {
        if !self.suggest_open() {
            return 0;
        }
        self.link_hits.len() + self.suggest.len() + self.popup_hits().len()
    }

    /// The query is a pasted link (not a bare id): Enter never searches
    /// it as text.
    pub(crate) fn query_is_link(&self) -> bool {
        yutu_core::parse_music_link(&self.search_query).is_some_and(|l| l.link)
    }

    /// Same gate as the popup layer: the query is searchable and there
    /// is something to show.
    pub(crate) fn suggest_open(&self) -> bool {
        let qnow = self.search_query.trim().to_string();
        if qnow.is_empty() {
            // Recent searches under the empty box.
            return self.show_suggest && !self.suggest.is_empty();
        }
        self.show_suggest
            && qnow.len() >= 2
            && (!self.suggest.is_empty()
                || !self.results.tracks.is_empty()
                || !all_empty(&self.all_results)
                || !self.link_hits.is_empty()
                || self.link_loading()
                || self.link_missing)
    }

    /// Arrow-key step over the open popup (wraps both ends). Dead
    /// when the popup is closed, so arrows never hijack other views.
    pub(crate) fn move_suggest(&mut self, down: bool) {
        let n = self.suggest_count();
        if n == 0 {
            return;
        }
        self.suggest_idx = Some(match self.suggest_idx {
            None => {
                if down {
                    0
                } else {
                    n - 1
                }
            }
            Some(i) => {
                if down {
                    (i + 1) % n
                } else {
                    (i + n - 1) % n
                }
            }
        });
    }

    /// Enter with the popup open: text suggestions search, result rows
    /// play (songs) or open (the rest), and no highlight submits the
    /// raw query. A pasted link acts instead: its row plays or opens,
    /// or, still loading, it acts once it lands. Fired from the input
    /// submit (single path, never doubled) when the popup is open; a
    /// closed popup submits normally.
    pub(crate) fn pick_suggest(&mut self) -> iced::Task<Message> {
        let lo = self.link_hits.len();
        if lo > 0 {
            let pick = match self.suggest_idx {
                _ if !self.suggest_open() => Some(0),
                None => Some(0),
                Some(i) if i < lo => Some(i),
                Some(_) => None,
            };
            if let Some(i) = pick {
                let msg = self.link_hits[i].open_message();
                self.suggest_idx = None;
                self.show_suggest = false;
                return self.update(msg);
            }
        } else if self.link_lookup.is_some() && self.suggest_idx.is_none() {
            // Still loading: act once it lands (`link_finished`).
            self.link_enter_pending = true;
            return iced::Task::none();
        } else if self.query_is_link() {
            // Nothing found: a URL is no query.
            self.suggest_idx = None;
            return iced::Task::none();
        }
        if !self.suggest_open() {
            self.suggest_idx = None;
            return self.update(Message::SearchStay);
        }
        let n_text = self.suggest.len();
        match self.suggest_idx.map(|i| i - lo) {
            Some(i) if i < n_text => {
                let sug = self.suggest[i].clone();
                self.apply_search_input(sug, false)
            }
            Some(i) => match self.popup_hits().get(i - n_text).map(hit_message) {
                Some(msg) => {
                    self.suggest_idx = None;
                    self.show_suggest = false;
                    self.update(msg)
                }
                None => iced::Task::none(),
            },
            None => {
                self.suggest_idx = None;
                self.update(Message::SearchStay)
            }
        }
    }

    /// Clamp a stale highlight after fresh suggestions/results land.
    pub(crate) fn clamp_suggest(&mut self) {
        let n = self.suggest_count();
        if self.suggest_idx.is_some_and(|i| i >= n) {
            self.suggest_idx = None;
        }
    }

    /// Autoplay tail for [`Message::PlayNow`]: the same YouTube Music
    /// mix as Start mix (the caller strips the seed and anything already
    /// queued), so a clicked song keeps going like the web player.
    #[cfg(feature = "innertube")]
    pub(crate) fn autoplay_task(seed: String) -> iced::Task<Message> {
        iced::Task::perform(
            async move {
                let result = Self::live_mix(&seed).await;
                (seed, result)
            },
            |(seed, result)| Message::AutoplayReady { seed, result },
        )
    }

    /// Save a playlist CSV: the system save dialog (suggesting
    /// `<title>.csv`), then the write. Cancelling is `Ok(None)`.
    #[cfg(feature = "innertube")]
    pub(crate) fn export_csv_task(title: String, csv: String) -> iced::Task<Message> {
        iced::Task::perform(
            async move {
                let picked = rfd::AsyncFileDialog::new()
                    .set_title("Export playlist")
                    .set_file_name(yutu_core::playlist_sources::export_file_name(&title))
                    .add_filter("CSV", &["csv"])
                    .save_file()
                    .await;
                let result = match picked {
                    None => Ok(None),
                    Some(handle) => {
                        let path = handle.path().to_path_buf();
                        std::fs::write(&path, csv)
                            .map(|_| Some(path.to_string_lossy().into_owned()))
                            .map_err(|e| e.to_string())
                    }
                };
                (title, result)
            },
            |(title, result)| Message::PlaylistExported { title, result },
        )
    }

    /// System file picker for a playlist export (CSV / TSV / text).
    /// Cancellation is `None`, never an error.
    #[cfg(feature = "innertube")]
    pub(crate) fn import_file_browse_task() -> iced::Task<Message> {
        iced::Task::perform(
            async move {
                rfd::AsyncFileDialog::new()
                    .set_title("Choose a playlist export")
                    .add_filter("Playlist export", &["csv", "tsv", "txt"])
                    .pick_file()
                    .await
                    .map(|h| h.path().to_string_lossy().into_owned())
            },
            Message::ImportFilePicked,
        )
    }

    /// Import with the session a "Sign in with Google" window handed
    /// back: validate, stash in the keychain, then the staged pull.
    #[cfg(feature = "innertube")]
    pub(crate) fn signed_in_import_task(
        auth: yutu_core::CookieAuth,
        library_path: String,
    ) -> iced::Task<Message> {
        iced::Task::perform(Self::import_cookie_header(auth, library_path), |result| {
            Message::ImportStageReady {
                kind: ImportKind::SignIn,
                result,
            }
        })
    }

    /// Shared fresh-sign-in base stage: connect, pull the library, then
    /// stash the session in the OS keychain (0600 file fallback) only
    /// once that worked, so failures leave no session behind.
    #[cfg(feature = "innertube")]
    async fn import_cookie_header(
        auth: yutu_core::CookieAuth,
        library_path: String,
    ) -> Result<StagedImport, String> {
        let backend =
            yutu_core::InnertubeBackend::connect_with_cookie_str(auth.header_value()).await?;
        let base = Self::fetch_base(&backend).await?;
        if base.tracks.is_empty() && base.headers.is_empty() {
            return Err("library is empty: like songs or make a playlist on music.youtube.com, then import again".to_string());
        }
        let stash = yutu_core::save_cookie_session(
            auth.header_value(),
            std::path::Path::new(&cookie_session_path()),
            std::path::Path::new(&cookie_keyring_marker_path()),
        );
        match stash {
            Ok(yutu_core::SecureBackend::File) => {
                crate::storage::mark_session_unlocked();
                yutu_core::app_log::warn(
                    "yutu-login",
                    "keychain unavailable: session saved to file",
                );
            }
            Ok(yutu_core::SecureBackend::Keyring) => crate::storage::mark_session_unlocked(),
            Err(e) => {
                yutu_core::app_log::error("yutu-login", format_args!("session stash failed: {e}"));
            }
        }
        Self::persist_base_pull(&library_path, &base);
        Ok(Self::staged_of(backend, base))
    }

    /// A cookie refresh is due: signed in with a cookie session, the
    /// keychain already read this run (a refresh never causes a password
    /// prompt), none in flight, and the interval passed since the last.
    #[cfg(feature = "innertube")]
    pub(crate) fn cookie_refresh_due(&self, now: std::time::Instant) -> bool {
        refresh_due(
            self.cookie_logged_in && !self.cookie_refresh_busy,
            crate::storage::session_unlocked(),
            self.cookie_refresh_at,
            now,
        )
    }

    /// Start a cookie refresh (see [`Self::cookie_refresh_due`]).
    #[cfg(feature = "innertube")]
    pub(crate) fn start_cookie_refresh(&mut self, now: std::time::Instant) -> iced::Task<Message> {
        self.cookie_refresh_busy = true;
        self.cookie_refresh_at = Some(now);
        Self::cookie_refresh_task(self.session_gen)
    }

    /// Refresh the saved session's cookies (see
    /// [`yutu_core::cookie_refresh`]): read it, rotate, hand back the new
    /// header when Google replaced any (saved by the handler, which
    /// knows whether the user signed out meanwhile).
    #[cfg(feature = "innertube")]
    pub(crate) fn cookie_refresh_task(gen: u64) -> iced::Task<Message> {
        use yutu_core::cookie_refresh::{refresh, RefreshError};
        iced::Task::perform(
            async move {
                let header = load_cookie_header().map_err(RefreshError::Failed)?;
                match refresh(&header).await? {
                    Some(new) => yutu_core::CookieAuth::from_header_str(&new)
                        .map(Some)
                        .map_err(RefreshError::Failed),
                    None => Ok(None),
                }
            },
            move |result| Message::CookieRefreshed { gen, result },
        )
    }

    /// Open the "Sign in with Google" window (the `yutu-mux-login`
    /// helper) and wait for it on a worker thread: the UI keeps running
    /// while the user signs in.
    #[cfg(feature = "innertube")]
    pub(crate) fn sign_in_window_task(
        helper: std::path::PathBuf,
        title: String,
    ) -> iced::Task<Message> {
        use yutu_core::sign_in_window::{run, Outcome};
        iced::Task::perform(
            async move {
                tokio::task::spawn_blocking(move || run(&helper, &title))
                    .await
                    .unwrap_or_else(|e| Outcome::Failed(format!("sign-in window: {e}")))
            },
            Message::SignInWindowClosed,
        )
    }

    /// Connect with the saved cookie session (keychain first, legacy file
    /// migrates). One place so import, sync, and search share the error.
    #[cfg(feature = "innertube")]
    pub(crate) async fn connect_saved_cookie() -> Result<yutu_core::InnertubeBackend, String> {
        let header = load_cookie_header()?;
        yutu_core::InnertubeBackend::connect_with_cookie_str(&header)
            .await
            .map_err(|e| format!("saved cookie session failed ({e}): sign in again"))
    }

    /// Re-import base stage via the saved cookie session (no file picker
    /// round trip). Playlist tracks stream in next like a fresh import.
    #[cfg(feature = "innertube")]
    pub(crate) fn cookie_session_import_task(library_path: String) -> iced::Task<Message> {
        iced::Task::perform(
            async move {
                let backend = Self::connect_saved_cookie().await?;
                let base = Self::fetch_base(&backend).await?;
                if base.tracks.is_empty() && base.headers.is_empty() {
                    return Err("library is empty: like songs or make a playlist on music.youtube.com, then import again".to_string());
                }
                Self::persist_base_pull(&library_path, &base);
                Ok(Self::staged_of(backend, base))
            },
            |result| Message::ImportStageReady {
                kind: ImportKind::Cookie,
                result,
            },
        )
    }

    /// Sync base stage over OAuth (same pull as an import, "Sync"
    /// wording): replays pending pushes first via [`Self::start_sync`]
    /// tasks, then reconciles web changes. Empty pulls succeed (an
    /// empty account has nothing to reconcile; the flags guard wipes).
    #[cfg(feature = "innertube")]
    pub(crate) fn sync_oauth_task(library_path: String) -> iced::Task<Message> {
        iced::Task::perform(
            async move {
                let persist =
                    yutu_core::OAuthPersist::load_from_file(std::path::Path::new(&oauth_path()))?;
                let backend = yutu_core::InnertubeBackend::connect_with_oauth(&persist)?;
                let base = Self::fetch_base(&backend).await?;
                Self::persist_base_pull(&library_path, &base);
                Ok(Self::staged_of(backend, base))
            },
            |result| Message::ImportStageReady {
                kind: ImportKind::Sync,
                result,
            },
        )
    }

    /// Sync base stage via the saved cookie session (same pull as an
    /// import, "Sync" wording). See [`Self::sync_oauth_task`].
    #[cfg(feature = "innertube")]
    pub(crate) fn sync_cookie_task(library_path: String) -> iced::Task<Message> {
        iced::Task::perform(
            async move {
                let backend = Self::connect_saved_cookie().await?;
                let base = Self::fetch_base(&backend).await?;
                Self::persist_base_pull(&library_path, &base);
                Ok(Self::staged_of(backend, base))
            },
            |result| Message::ImportStageReady {
                kind: ImportKind::Sync,
                result,
            },
        )
    }

    /// One playlist's tracks over the stage's reused backend (no
    /// reconnect per list). Each mapped page sends its cumulative song
    /// count through a channel (forwarded as [`Message::PlaylistTick`]),
    /// so the banner bar moves song by song; the full merge still lands
    /// once via [`Message::PlaylistImported`]. Failures report per list;
    /// the import continues with the rest.
    #[cfg(feature = "innertube")]
    pub(crate) fn playlist_import_task(
        backend: yutu_core::InnertubeBackend,
        library_path: String,
        kind: ImportKind,
        gen: u64,
        header: yutu_core::ServerPlaylist,
        index: usize,
        total: usize,
    ) -> iced::Task<Message> {
        let (tick_tx, tick_rx) = tokio::sync::mpsc::unbounded_channel();
        let fetch = iced::Task::perform(
            async move {
                let count = backend.playlist_details_count(&header.id).await.ok();
                let _ = tick_tx.send((0usize, count));
                let result = backend
                    .playlist_read_live(&header.id, |arrived| {
                        let _ = tick_tx.send((arrived, count));
                    })
                    .await
                    .map(|read| {
                        let yutu_core::PlaylistRead { tracks, added } = read;
                        // Disk first (off the GUI thread): the handler only
                        // touches memory, so arrivals never stall events.
                        // Lists with unpushed edits are not persisted:
                        // the server copy predates local intent. A pending
                        // rename also blocks the persist (the server title
                        // predates the local one); the memory merge keeps
                        // the local title with fresh tracks.
                        let playlist = Playlist {
                            id: header.id,
                            title: header.title.clone(),
                            tracks,
                        };
                        if !Self::playlist_has_pending_store(&library_path, &playlist.id)
                            && !Self::playlist_has_rename_pending_store(&library_path, &playlist.id)
                        {
                            Self::persist_imported(
                                &library_path,
                                &playlist.tracks,
                                &[],
                                std::slice::from_ref(&playlist),
                            );
                            // YouTube Music's add times, so Newest/Oldest
                            // first match the website.
                            if let Ok(store) = LibraryStore::open(&library_path) {
                                let _ = store.apply_server_added_times(&playlist.id, &added);
                            }
                        }
                        playlist
                    });
                (kind, gen, header.title, index, total, count, result)
            },
            |(kind, gen, title, index, total, count, result)| Message::PlaylistImported {
                kind,
                gen,
                title,
                index,
                total,
                count,
                result,
            },
        );
        // Channel ticks end when the fetch drops its sender; late ticks
        // after completion are quarantined by generation + finished set.
        let forward = iced::Task::stream(Self::tick_forward_stream(tick_rx, gen, index));
        iced::Task::batch([fetch, forward])
    }

    /// Forward import tick channel items as messages (split out for
    /// headless testing of the combinator: order preserved, ends when
    /// the fetch drops its sender).
    #[cfg(feature = "innertube")]
    pub(crate) fn tick_forward_stream(
        mut tick_rx: tokio::sync::mpsc::UnboundedReceiver<(usize, Option<usize>)>,
        gen: u64,
        index: usize,
    ) -> impl futures::Stream<Item = Message> {
        futures::stream::poll_fn(move |cx| {
            tick_rx.poll_recv(cx).map(|opt| {
                opt.map(|(arrived, count)| Message::PlaylistTick {
                    gen,
                    index,
                    arrived,
                    count,
                })
            })
        })
    }

    /// YouTube Music mix for a seed: the same watch radio the web app's
    /// "Start radio" plays (`next` with playlist `RDAMVM<seed>`), seed
    /// first then the server's curated picks. Uses the saved login when
    /// there is one, so the mix is personalized like the signed-in web
    /// client; anonymous otherwise.
    #[cfg(feature = "innertube")]
    pub(crate) fn mix_task(gen: u64, seed: String) -> iced::Task<Message> {
        iced::Task::perform(
            async move {
                let result = Self::live_mix(&seed).await;
                (seed, result)
            },
            move |(seed, result)| Message::MixReady { gen, seed, result },
        )
    }

    /// Fetch the YouTube Music mix for `seed` (see [`Self::mix_task`]):
    /// saved login first for personalization; an expired login retries
    /// signed out, since the mix itself is public.
    #[cfg(feature = "innertube")]
    pub(crate) async fn live_mix(seed: &str) -> Result<Vec<Track>, String> {
        let result = match Self::detail_backend().await {
            Ok(backend) => backend.recommendations_for(seed).await,
            Err(e) => Err(e),
        };
        match result {
            Ok(tracks) => Ok(tracks),
            Err(e) => match yutu_core::InnertubeBackend::connect_anonymous().await {
                Ok(anon) => anon.recommendations_for(seed).await,
                Err(_) => Err(e),
            },
        }
    }

    /// Search-result playlist fetch: tracks arrive via
    /// [`Message::SearchPlaylistReady`], which queues or reports.
    #[cfg(feature = "innertube")]
    pub(crate) fn search_playlist_task(
        id: String,
        label: String,
        shuffle: bool,
    ) -> iced::Task<Message> {
        iced::Task::perform(
            async move {
                let result = live_playlist_tracks(&id).await;
                (id, label, shuffle, result)
            },
            |(id, label, shuffle, result)| Message::SearchPlaylistReady {
                id,
                label,
                shuffle,
                result,
            },
        )
    }
}

/// This machine's clock for YouTube (offset + IANA zone), so the
/// history's "Today" is the local day (see `yutu_core::ClientClock`).
#[cfg(feature = "innertube")]
pub(crate) fn local_client_clock() -> yutu_core::ClientClock {
    yutu_core::ClientClock {
        utc_offset_minutes: chrono::Local::now().offset().local_minus_utc() / 60,
        time_zone: iana_time_zone::get_timezone().ok(),
    }
}
