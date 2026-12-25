//! Live Innertube backend built on the real `ytmapi-rs` 0.3 client.
//!
//! Feature-gated behind `innertube` so offline builds stay network-free
//! (tests use the test-only `MockBackend` instead).
//!
//! What is live vs stubbed (see `docs/INNERTUBE.md` for the full picture):
//! - LIVE: anonymous + cookie-file + Google-OAuth-device-flow connection,
//!   `search_suggestions`, filtered `search` queries
//!   ([`InnertubeBackend::search_tracks`],
//!   [`InnertubeBackend::search_albums`], [`InnertubeBackend::search_artists`]
//!   via `YtMusic::search_songs` / `search_albums` / `search_artists`),
//!   and the web-style unfiltered search ([`crate::raw_search`]: raw
//!   `youtubei/v1/search` in server rank order, tolerant of the current
//!   flat item layout that `ytmapi-rs` 0.3 can no longer parse),
//!   login-gated library queries ([`InnertubeBackend::library_songs`],
//!   [`InnertubeBackend::liked_songs`] via the `VLLM` playlist,
//!   [`InnertubeBackend::library_albums`]), radio recommendations
//!   ([`InnertubeBackend::recommendations_for`]: there is no home query in
//!   `ytmapi-rs` 0.3, so no `home_feed`), YTM lyrics
//!   ([`InnertubeBackend::song_lyrics`]), and per-video `player`-endpoint
//!   probes (the same endpoint real stream resolution uses) via
//!   [`InnertubeBackend::resolve_stream`].
//! - STUBBED: direct audio-stream URL extraction. `ytmapi-rs` 0.3 exposes no
//!   `streamingData` parser, so [`extract_audio_url`] best-effort scans the raw
//!   `player` JSON for an `adaptiveFormats` audio `url`. Ciphered
//!   (`signatureCipher`) or missing formats exhaust the fallback chain to
//!   [`StreamError::NotFound`](crate::stream::StreamError::NotFound).
//!
//! Cookie safety: cookie material is never logged. [`CookieAuth::from_file`]
//! validates the file locally first; ytmapi errors echoed here contain server
//! responses, never request headers. `ModernBrowserToken`'s `Debug` impl
//! prints only `"[cookie-redacted]"`, so deriving `Debug` below is safe.
//!
//! [`CookieAuth::from_file`]: crate::auth::CookieAuth

use std::path::Path;

use ytmapi_rs::auth::oauth::OAuthToken;
use ytmapi_rs::common::{
    AlbumID, ArtistChannelID, Explicit, PlaylistID, Thumbnail, VideoID, YoutubeID,
};
use ytmapi_rs::parse::{
    AlbumSong, ArtistSong, PlaylistItem, SearchResultAlbum, SearchResultArtist,
    SearchResultFeaturedPlaylist, SearchResultPlaylist, SearchResultSong, TableListSong,
    WatchPlaylistTrack,
};
use ytmapi_rs::query::GetSongTrackingUrlQuery;
use ytmapi_rs::YtMusic;

use crate::auth::{CookieAuth, OAuthPersist};
use crate::models::{Album, Artist, PlaylistHit, Track};
use crate::stream::{StreamClient, StreamError, StreamRequest};
use crate::ytm_token::{ModernAnonymousToken, ModernBrowserToken};

/// Live YouTube Music handle.
///
/// `YtMusic` is generic over its auth token (anonymous vs cookie vs
/// OAuth), so all three are carried in one enum instead of leaking the
/// generic into our public API. The inner client owns a connection
/// pool: clone and re-use it.
#[derive(Debug, Clone)]
pub struct InnertubeBackend {
    pub(crate) inner: Inner,
}

/// Collect every continuation page of a list query (first page plus all
/// follow-ups): single-shot `query()` stops at about 100 items, which
/// silently truncated big playlists and libraries. Page failures fail
/// open (pages already loaded survive, failures go to stderr); only a
/// total failure errors.
async fn collect_pages<A, Q, T>(
    client: &YtMusic<A>,
    query: &Q,
    what: &str,
) -> Result<Vec<T>, String>
where
    A: ytmapi_rs::auth::AuthToken,
    Q: ytmapi_rs::query::Query<A> + ytmapi_rs::query::PostQuery,
    Q::Output: ytmapi_rs::continuations::ParseFromContinuable<Q> + IntoIterator<Item = T>,
{
    collect_pages_report(client, query, what)
        .await
        .map(|(out, _)| out)
}

/// [`collect_pages`] plus the failed-page count, so callers with a
/// lenient fallback (see [`InnertubeBackend::playlist_tracks`]) can tell
/// a clean fetch from a partial one. Total failure (pages errored, none
/// loaded) still errors here.
async fn collect_pages_report<A, Q, T>(
    client: &YtMusic<A>,
    query: &Q,
    what: &str,
) -> Result<(Vec<T>, u32), String>
where
    A: ytmapi_rs::auth::AuthToken,
    Q: ytmapi_rs::query::Query<A> + ytmapi_rs::query::PostQuery,
    Q::Output: ytmapi_rs::continuations::ParseFromContinuable<Q> + IntoIterator<Item = T>,
{
    use futures::StreamExt as _;
    let stream = client.stream(query);
    futures::pin_mut!(stream);
    let mut out = Vec::new();
    let mut pages = 0u32;
    let mut failed = 0u32;
    while let Some(page) = stream.next().await {
        match page {
            Ok(items) => {
                pages += 1;
                out.extend(items);
            }
            Err(e) => {
                failed += 1;
                crate::app_log::warn(
                    "yutu-import",
                    format_args!("{what} page failed ({failed} so far): {e}"),
                );
            }
        }
    }
    if out.is_empty() && failed > 0 {
        return Err(format!("{what} failed: no pages loaded"));
    }
    if failed > 0 {
        crate::app_log::warn(
            "yutu-import",
            format_args!("{what}: partial import ({pages} pages, {failed} failed)"),
        );
    }
    Ok((out, failed))
}

#[derive(Debug, Clone)]
pub(crate) enum Inner {
    Anonymous(YtMusic<ModernAnonymousToken>),
    Cookie(YtMusic<ModernBrowserToken>),
    OAuth(YtMusic<OAuthToken>),
}

/// A YouTube Music library playlist header (id + title). Tracks are fetched
/// separately with [`InnertubeBackend::playlist_tracks`] so imports can
/// fail open per playlist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerPlaylist {
    pub id: String,
    pub title: String,
}

/// Map one `get_library_playlists` row to our [`ServerPlaylist`].
/// The browse `playlist_id` arrives `VL`-prefixed (`VLPL...`); it is
/// stored canonicalised (see [`crate::library::canonical_playlist_id`])
/// so later track/add/delete calls send the per-endpoint form.
pub(crate) fn server_playlist_of(list: &ytmapi_rs::parse::LibraryPlaylist) -> ServerPlaylist {
    ServerPlaylist {
        id: crate::library::canonical_playlist_id(list.playlist_id.get_raw()),
        title: list.title.clone(),
    }
}

/// `YtMusic` handle on the process-wide client ([`crate::ytm_client`]).
/// Building on an existing client cannot fail (ytmapi only errors while
/// constructing its own), so this is infallible like `from_auth_token`.
fn ytm_with_token<A: ytmapi_rs::auth::AuthToken>(token: A) -> YtMusic<A> {
    ytmapi_rs::YtMusicBuilder::new_with_client(crate::ytm_client())
        .with_auth_token(token)
        .build()
        .expect("ytmapi build with an existing client never fails")
}

impl InnertubeBackend {
    /// Connect without credentials (fewer queries supported server-side).
    ///
    /// Performs network I/O (fetches visitor data), so failures surface as a
    /// plain string without secret material (there is none here).
    pub async fn connect_anonymous() -> Result<Self, String> {
        let token = ModernAnonymousToken::fetch()
            .await
            .map_err(|e| format!("innertube anonymous connect failed: {e}"))?;
        Ok(Self {
            inner: Inner::Anonymous(ytm_with_token(token)),
        })
    }

    /// Connect with a browser cookie file.
    ///
    /// Accepts Netscape `cookies.txt` or a raw `Cookie` header file (see
    /// [`CookieAuth::from_file`], which normalises both to a header value).
    /// The cookie value itself is never logged; only the ytmapi error
    /// (server response, no request headers) is echoed.
    pub async fn connect_with_cookie_file(path: &Path) -> Result<Self, String> {
        let auth = CookieAuth::from_file(path).map_err(|e| format!("cookie file: {e}"))?;
        Self::connect_with_cookie_str(auth.header_value()).await
    }

    /// Connect with an already-normalised `Cookie` header value (see
    /// [`CookieAuth::header_value`]). This is the stay-signed-in path: the
    /// saved session file holds the header, so no re-export is needed.
    pub async fn connect_with_cookie_str(header: &str) -> Result<Self, String> {
        let token = ModernBrowserToken::from_cookie_header(header)
            .await
            .map_err(|e| format!("innertube cookie login failed ({e}; bad/expired cookie?)"))?;
        Ok(Self {
            inner: Inner::Cookie(ytm_with_token(token)),
        })
    }

    /// Connect with a Google OAuth token bundle (see
    /// [`crate::auth::poll_google_login`]).
    ///
    /// Synchronous: building the `YtMusic` handle performs no network I/O
    /// (unlike the cookie path, which fetches the login page up front).
    /// The token material is never logged.
    pub fn connect_with_oauth(persist: &OAuthPersist) -> Result<Self, String> {
        Ok(Self {
            inner: Inner::OAuth(ytm_with_token(persist.to_token())),
        })
    }

    /// Refresh the OAuth access token in place and return the fresh bundle.
    ///
    /// `ytmapi-rs` rejects queries made with an expiring token client-side,
    /// so callers holding a long-lived [`OAuthPersist`] should call this when
    /// library/lyrics queries start failing, then re-save the result with
    /// [`OAuthPersist::save_to_file`]. Errors on non-OAuth backends.
    pub async fn refresh_oauth(&mut self) -> Result<OAuthPersist, String> {
        match &mut self.inner {
            Inner::OAuth(client) => client
                .refresh_token()
                .await
                .map(OAuthPersist::from_token)
                .map_err(|e| format!("oauth refresh failed: {e}")),
            _ => Err("refresh_oauth needs a Google-OAuth backend (see connect_with_oauth)".into()),
        }
    }

    /// One real read query, proving the client is wired: returns suggestion
    /// texts for `q` (concatenated runs, formatting stripped).
    pub async fn search_suggestions(&self, q: &str) -> Result<Vec<String>, String> {
        let suggestions = match &self.inner {
            Inner::Anonymous(client) => client
                .get_search_suggestions(q)
                .await
                .map_err(|e| format!("search suggestions failed: {e}"))?,
            Inner::Cookie(client) => client
                .get_search_suggestions(q)
                .await
                .map_err(|e| format!("search suggestions failed: {e}"))?,
            Inner::OAuth(client) => client
                .get_search_suggestions(q)
                .await
                .map_err(|e| format!("search suggestions failed: {e}"))?,
        };
        Ok(suggestions.iter().map(|s| s.get_text()).collect())
    }

    /// Live song search: filtered `search` endpoint returning song hits mapped
    /// to [`Track`] (`id` = `videoId`, `artist` = the API's joined artist
    /// string, `album` = song album name or `None`, unparseable duration → 0).
    ///
    /// Works on both variants: filtered search is `impl<A: AuthToken>` in
    /// `ytmapi-rs` 0.3 (unlike login-gated library queries), so anonymous
    /// clients get full results, not just suggestions.
    pub async fn search_tracks(&self, query: &str) -> Result<Vec<Track>, String> {
        let songs = match &self.inner {
            Inner::Anonymous(client) => client
                .search_songs(query)
                .await
                .map_err(|e| format!("search songs failed: {e}"))?,
            Inner::Cookie(client) => client
                .search_songs(query)
                .await
                .map_err(|e| format!("search songs failed: {e}"))?,
            Inner::OAuth(client) => client
                .search_songs(query)
                .await
                .map_err(|e| format!("search songs failed: {e}"))?,
        };
        Ok(songs.iter().map(song_to_track).collect())
    }

    /// Live album search, same endpoint family as [`Self::search_tracks`].
    /// `year` is parsed from the API's year string; garbage → `None`.
    pub async fn search_albums(&self, query: &str) -> Result<Vec<Album>, String> {
        let albums = match &self.inner {
            Inner::Anonymous(client) => client
                .search_albums(query)
                .await
                .map_err(|e| format!("search albums failed: {e}"))?,
            Inner::Cookie(client) => client
                .search_albums(query)
                .await
                .map_err(|e| format!("search albums failed: {e}"))?,
            Inner::OAuth(client) => client
                .search_albums(query)
                .await
                .map_err(|e| format!("search albums failed: {e}"))?,
        };
        Ok(albums.iter().map(album_to_album).collect())
    }

    /// Live artist search, same endpoint family as [`Self::search_tracks`].
    pub async fn search_artists(&self, query: &str) -> Result<Vec<Artist>, String> {
        let artists = match &self.inner {
            Inner::Anonymous(client) => client
                .search_artists(query)
                .await
                .map_err(|e| format!("search artists failed: {e}"))?,
            Inner::Cookie(client) => client
                .search_artists(query)
                .await
                .map_err(|e| format!("search artists failed: {e}"))?,
            Inner::OAuth(client) => client
                .search_artists(query)
                .await
                .map_err(|e| format!("search artists failed: {e}"))?,
        };
        Ok(artists.iter().map(artist_to_artist).collect())
    }

    /// Live artist top songs in server rank order with play counts
    /// (see [`artist_song_to_track`]). Artist browse is `AuthToken`,
    /// so anonymous backends get full results, not an error.
    pub async fn artist_top_songs(&self, channel_id: &str) -> Result<Vec<Track>, String> {
        let artist = match &self.inner {
            Inner::Anonymous(client) => client
                .get_artist(ArtistChannelID::from_raw(channel_id))
                .await
                .map_err(|e| format!("artist songs failed: {e}"))?,
            Inner::Cookie(client) => client
                .get_artist(ArtistChannelID::from_raw(channel_id))
                .await
                .map_err(|e| format!("artist songs failed: {e}"))?,
            Inner::OAuth(client) => client
                .get_artist(ArtistChannelID::from_raw(channel_id))
                .await
                .map_err(|e| format!("artist songs failed: {e}"))?,
        };
        Ok(artist
            .top_releases
            .songs
            .map(|s| s.results)
            .unwrap_or_default()
            .iter()
            .map(artist_song_to_track)
            .collect())
    }

    /// Full artist top-songs shelf in server rank order with play
    /// counts (`track_no`-style rank, durations, albums, and thumbs;
    /// see [`crate::raw_browse`]). The typed shelf behind
    /// [`Self::artist_top_songs`] only carries 5 songs; the shelf's
    /// own browse id resolves the whole list (every page) plus the
    /// header's song count. Anonymous (global counts, no
    /// personalization). Falls back to the typed 5-song shelf (no
    /// count) when the raw list comes back empty.
    pub async fn artist_top_full(
        &self,
        channel_id: &str,
    ) -> Result<crate::models::ArtistSongList, String> {
        let browse_id = match &self.inner {
            Inner::Anonymous(client) => client
                .get_artist(ArtistChannelID::from_raw(channel_id))
                .await
                .map_err(|e| format!("artist songs failed: {e}"))?
                .top_releases
                .songs
                .map(|s| s.browse_id.get_raw().to_string()),
            Inner::Cookie(client) => client
                .get_artist(ArtistChannelID::from_raw(channel_id))
                .await
                .map_err(|e| format!("artist songs failed: {e}"))?
                .top_releases
                .songs
                .map(|s| s.browse_id.get_raw().to_string()),
            Inner::OAuth(client) => client
                .get_artist(ArtistChannelID::from_raw(channel_id))
                .await
                .map_err(|e| format!("artist songs failed: {e}"))?
                .top_releases
                .songs
                .map(|s| s.browse_id.get_raw().to_string()),
        };
        if let Some(browse) = browse_id {
            if let Ok(full) = crate::raw_browse::raw_shelf_tracklist(&browse).await {
                if !full.tracks.is_empty() {
                    return Ok(full);
                }
            }
        }
        Ok(crate::models::ArtistSongList {
            tracks: self.artist_top_songs(channel_id).await?,
            total: None,
        })
    }

    /// Live album tracklist in `track_no` order with play counts (see
    /// [`album_song_to_track`]). Same auth story as
    /// [`Self::artist_top_songs`]: the album browse works anonymously.
    pub async fn album_tracklist(&self, album_id: &str) -> Result<Vec<Track>, String> {
        let album = match &self.inner {
            Inner::Anonymous(client) => client
                .get_album(AlbumID::from_raw(album_id))
                .await
                .map_err(|e| format!("album songs failed: {e}"))?,
            Inner::Cookie(client) => client
                .get_album(AlbumID::from_raw(album_id))
                .await
                .map_err(|e| format!("album songs failed: {e}"))?,
            Inner::OAuth(client) => client
                .get_album(AlbumID::from_raw(album_id))
                .await
                .map_err(|e| format!("album songs failed: {e}"))?,
        };
        let artist = join_names(album.artists.iter().map(|a| a.name.as_str()));
        // Every song wears the album cover (rows carry no art upstream;
        // a song id shared with a music video would otherwise show the
        // video frame from search).
        let small = pick_thumb_url(&album.thumbnails);
        let large = pick_large_thumb_url(&album.thumbnails);
        Ok(album
            .tracks
            .iter()
            .map(|t| {
                let mut track = album_song_to_track(t, &artist, &album.title);
                track.album_id = crate::share::album_browse_id(album_id);
                track.thumbnail_url = small.clone();
                track.thumbnail_large_url = large.clone();
                track
            })
            .collect())
    }

    /// Live community playlist search, same endpoint family as
    /// [`Self::search_tracks`]. Podcast hits are skipped (no podcast
    /// support anywhere else in the app); only real playlists map.
    pub async fn search_community_playlists(
        &self,
        query: &str,
    ) -> Result<Vec<PlaylistHit>, String> {
        let lists = match &self.inner {
            Inner::Anonymous(client) => client
                .search_community_playlists(query)
                .await
                .map_err(|e| format!("search playlists failed: {e}"))?,
            Inner::Cookie(client) => client
                .search_community_playlists(query)
                .await
                .map_err(|e| format!("search playlists failed: {e}"))?,
            Inner::OAuth(client) => client
                .search_community_playlists(query)
                .await
                .map_err(|e| format!("search playlists failed: {e}"))?,
        };
        Ok(lists.iter().filter_map(community_playlist_to_hit).collect())
    }

    /// All songs in the user's library (`FEmusic_liked_videos` browse).
    ///
    /// Streams every continuation page: single-shot queries stop at about
    /// 100 items, which silently truncated big libraries.
    ///
    /// Auth: cookie OR Google OAuth (`GetLibrarySongsQuery` is
    /// `impl<A: LoggedIn>` upstream, and only those two tokens are
    /// `LoggedIn`). Anonymous backends get a local error, no network.
    pub async fn library_songs(&self) -> Result<Vec<Track>, String> {
        Ok(self
            .library_songs_with_status()
            .await?
            .into_iter()
            .map(|(t, _)| t)
            .collect())
    }

    /// [`Self::library_songs`] plus each row's server like status, so
    /// sync can reconcile likes *and* dislikes (the liked `VLLM`
    /// playlist carries no dislikes).
    pub async fn library_songs_with_status(
        &self,
    ) -> Result<Vec<(Track, ytmapi_rs::common::LikeStatus)>, String> {
        use ytmapi_rs::query::GetLibrarySongsQuery;
        let query = GetLibrarySongsQuery::default();
        let songs: Vec<TableListSong> = match &self.inner {
            Inner::Anonymous(_) => {
                return Err("library_songs requires login (cookie or Google OAuth)".into());
            }
            Inner::Cookie(client) => collect_pages(client, &query, "library songs").await?,
            Inner::OAuth(client) => collect_pages(client, &query, "library songs").await?,
        };
        Ok(songs
            .iter()
            .map(|s| (table_song_to_track(s), s.like_status.clone()))
            .collect())
    }

    /// The user's liked-music tracks, via the `VLLM` liked playlist
    /// (see [`Self::playlist_tracks`]: `ytmapi-rs` 0.3 exposes no dedicated
    /// liked-songs query). The browse endpoint wants the `VL`-prefixed
    /// id: bare `LM` 400s (verified live).
    ///
    /// Auth: cookie OR Google OAuth in practice: the query itself is
    /// `impl<A: AuthToken>` so anonymous attempts hit the server and fail
    /// there. Song and video items map to [`Track`]; podcast episodes are
    /// skipped (not music).
    pub async fn liked_songs(&self) -> Result<Vec<Track>, String> {
        self.playlist_tracks("VLLM").await
    }

    /// Tracks of any playlist by id (`VLLM` = liked music, `PL...`/`VL...` =
    /// user playlists). Same mapping as [`Self::liked_songs`]: songs and
    /// videos become [`Track`], podcast episodes are skipped.
    ///
    /// Streams every continuation page (about 100 items each): without
    /// this, playlists over 100 songs import truncated. When a page carries
    /// a row shape the typed parser rejects (e.g. duration in a flex
    /// column instead of `fixedColumns`), the whole fetch restarts over
    /// raw page JSON with a tolerant per-row parser that skips only the
    /// bad rows instead of failing the playlist.
    ///
    /// Auth: the query is `impl<A: AuthToken>` upstream, so this runs on
    /// all backends; private playlists fail server-side without login.
    pub async fn playlist_tracks(&self, playlist_id: &str) -> Result<Vec<Track>, String> {
        self.playlist_tracks_live(playlist_id, |_| {}).await
    }

    /// Playlist tracks with per-page progress (see
    /// [`Self::playlist_tracks`]): `on_page` runs after each mapped page
    /// with the cumulative track count, so importers can move a progress
    /// bar song by song instead of jumping 0 to 100 at the end. Same read
    /// as [`Self::playlist_read_live`], add times dropped.
    pub async fn playlist_tracks_live<F>(
        &self,
        playlist_id: &str,
        on_page: F,
    ) -> Result<Vec<Track>, String>
    where
        F: FnMut(usize) + Send,
    {
        self.playlist_read_live(playlist_id, on_page)
            .await
            .map(|read| read.tracks)
    }

    /// Playlist rows plus the time each was added on YouTube Music (see
    /// [`PlaylistRead`]), with per-page progress like
    /// [`Self::playlist_tracks_live`]. Every page is fetched once as raw
    /// JSON (retried per page, see [`raw_playlist_pages`]) and mapped by
    /// the typed parser (exact mapping); a page the typed parser rejects
    /// is mapped tolerantly instead ([`tolerant_playlist_rows`], rows
    /// already read kept, only new ids appended), so one odd row cannot
    /// sink the list. Errors when a page still fails after retries, or
    /// when a tolerant read found nothing: a partial read must never pass
    /// for the whole playlist (sync would save the shorter list over the
    /// stored one).
    pub async fn playlist_read_live<F>(
        &self,
        playlist_id: &str,
        mut on_page: F,
    ) -> Result<PlaylistRead, String>
    where
        F: FnMut(usize) + Send,
    {
        use ytmapi_rs::query::GetPlaylistTracksQuery;
        // Reads go to `browse`, which wants the `VL`-prefixed browse id.
        let browse = crate::library::browse_playlist_id(playlist_id);
        let query = GetPlaylistTracksQuery::new(PlaylistID::from_raw(browse.as_str()));
        let mut read = PlaylistRead::default();
        let tolerant = match &self.inner {
            Inner::Anonymous(client) => {
                read_playlist_pages(client, &query, &mut on_page, &mut read).await
            }
            Inner::Cookie(client) => {
                read_playlist_pages(client, &query, &mut on_page, &mut read).await
            }
            Inner::OAuth(client) => {
                read_playlist_pages(client, &query, &mut on_page, &mut read).await
            }
        }?;
        if tolerant && read.tracks.is_empty() {
            return Err("playlist tracks failed: empty playlist".to_string());
        }
        Ok(read)
    }

    /// Best-effort total track count for progress bars: leading integer
    /// of the details `track_count_text` ("248 songs"). Callers fall back
    /// to list-level progress when this errors (endpoint quirks, odd
    /// locales); never fatal.
    pub async fn playlist_details_count(&self, playlist_id: &str) -> Result<usize, String> {
        // Same `browse` endpoint as track reads: `VL`-prefixed id.
        let browse = crate::library::browse_playlist_id(playlist_id);
        let typed = match &self.inner {
            Inner::Anonymous(client) => client
                .get_playlist_details(PlaylistID::from_raw(browse.as_str()))
                .await
                .map_err(|e| format!("playlist details failed: {e}")),
            Inner::Cookie(client) => client
                .get_playlist_details(PlaylistID::from_raw(browse.as_str()))
                .await
                .map_err(|e| format!("playlist details failed: {e}")),
            Inner::OAuth(client) => client
                .get_playlist_details(PlaylistID::from_raw(browse.as_str()))
                .await
                .map_err(|e| format!("playlist details failed: {e}")),
        };
        let text = match typed {
            Ok(details) => details.track_count_text,
            Err(e) => {
                crate::app_log::warn("yutu-import", format_args!("{e}, reading header raw"));
                self.raw_playlist_header(&browse)
                    .await?
                    .count_text
                    .ok_or("playlist details failed: no count in header")?
            }
        };
        parse_leading_count(&text).ok_or_else(|| format!("no count in {text:?}"))
    }

    /// All playlists in the user's library (id + title; fetch tracks per
    /// playlist with [`Self::playlist_tracks`]).
    ///
    /// Streams every continuation page like the other list endpoints.
    ///
    /// Auth: cookie OR Google OAuth (same `LoggedIn` bound as
    /// [`Self::library_songs`]); anonymous backends get a local error.
    pub async fn library_playlists(&self) -> Result<Vec<ServerPlaylist>, String> {
        Ok(self.library_playlists_report().await?.0)
    }

    /// [`Self::library_playlists`] plus the failed-page count, so sync
    /// can tell a clean header fetch (safe to prune lists absent from
    /// it) from a partial one (never prune: absence may be a failed
    /// page, not a web deletion).
    pub async fn library_playlists_report(&self) -> Result<(Vec<ServerPlaylist>, u32), String> {
        use ytmapi_rs::query::GetLibraryPlaylistsQuery;
        let query = GetLibraryPlaylistsQuery;
        let (lists, failed): (Vec<ytmapi_rs::parse::LibraryPlaylist>, u32) = match &self.inner {
            Inner::Anonymous(_) => {
                return Err("library_playlists requires login (cookie or Google OAuth)".into());
            }
            Inner::Cookie(client) => {
                collect_pages_report(client, &query, "library playlists").await?
            }
            Inner::OAuth(client) => {
                collect_pages_report(client, &query, "library playlists").await?
            }
        };
        Ok((lists.iter().map(server_playlist_of).collect(), failed))
    }

    /// Push a like/unlike to YouTube Music (`LM` membership on the web).
    ///
    /// Auth: cookie OR Google OAuth (`RateSongQuery` is `LoggedIn`
    /// upstream); anonymous backends get a local error. Callers apply
    /// the local state first and treat this as best-effort sync.
    /// Sends `like/like` for likes, `like/removelike` for unlikes.
    pub async fn rate_like(&self, video_id: &str, liked: bool) -> Result<(), String> {
        let rating = if liked {
            ytmapi_rs::common::LikeStatus::Liked
        } else {
            ytmapi_rs::common::LikeStatus::Indifferent
        };
        match &self.inner {
            Inner::Anonymous(_) => Err("rate_like requires login (cookie or Google OAuth)".into()),
            Inner::Cookie(client) => client
                .rate_song(VideoID::from_raw(video_id), rating)
                .await
                .map_err(|e| format!("rate song failed: {e}")),
            Inner::OAuth(client) => client
                .rate_song(VideoID::from_raw(video_id), rating)
                .await
                .map_err(|e| format!("rate song failed: {e}")),
        }
    }

    /// Push a dislike ("don't recommend") to YouTube Music.
    ///
    /// Sends `like/dislike` for dislikes, `like/removelike` to clear.
    /// Like and dislike are one status server-side: callers clear the
    /// local like when disliking and vice versa.
    ///
    /// Auth: cookie OR Google OAuth, same as [`Self::rate_like`].
    pub async fn rate_dislike(&self, video_id: &str, disliked: bool) -> Result<(), String> {
        let rating = if disliked {
            ytmapi_rs::common::LikeStatus::Disliked
        } else {
            ytmapi_rs::common::LikeStatus::Indifferent
        };
        match &self.inner {
            Inner::Anonymous(_) => {
                Err("rate_dislike requires login (cookie or Google OAuth)".into())
            }
            Inner::Cookie(client) => client
                .rate_song(VideoID::from_raw(video_id), rating)
                .await
                .map_err(|e| format!("rate dislike failed: {e}")),
            Inner::OAuth(client) => client
                .rate_song(VideoID::from_raw(video_id), rating)
                .await
                .map_err(|e| format!("rate dislike failed: {e}")),
        }
    }

    /// Push a playlist like/unlike (`like/like` vs `like/removelike`
    /// with a `playlistId` target). A liked playlist joins the library.
    ///
    /// Auth: cookie OR Google OAuth; anonymous backends get a local error.
    pub async fn rate_playlist_like(&self, playlist_id: &str, liked: bool) -> Result<(), String> {
        let rating = if liked {
            ytmapi_rs::common::LikeStatus::Liked
        } else {
            ytmapi_rs::common::LikeStatus::Indifferent
        };
        // Playlist targets go to `like/*` in edit (raw) form: a `VL...`
        // browse id 400s with `invalid argument`.
        let edit = crate::library::edit_playlist_id(playlist_id);
        match &self.inner {
            Inner::Anonymous(_) => {
                Err("rate_playlist_like requires login (cookie or Google OAuth)".into())
            }
            Inner::Cookie(client) => client
                .rate_playlist(PlaylistID::from_raw(edit.as_str()), rating)
                .await
                .map_err(|e| format!("rate playlist failed: {e}")),
            Inner::OAuth(client) => client
                .rate_playlist(PlaylistID::from_raw(edit.as_str()), rating)
                .await
                .map_err(|e| format!("rate playlist failed: {e}")),
        }
    }

    /// Push a playlist dislike (`like/dislike` with a `playlistId`
    /// target): reduces its recommendations. `false` clears via
    /// `like/removelike`.
    ///
    /// Auth: cookie OR Google OAuth; anonymous backends get a local error.
    pub async fn rate_playlist_dislike(
        &self,
        playlist_id: &str,
        disliked: bool,
    ) -> Result<(), String> {
        let rating = if disliked {
            ytmapi_rs::common::LikeStatus::Disliked
        } else {
            ytmapi_rs::common::LikeStatus::Indifferent
        };
        // Same edit-form rule as [`Self::rate_playlist_like`].
        let edit = crate::library::edit_playlist_id(playlist_id);
        match &self.inner {
            Inner::Anonymous(_) => {
                Err("rate_playlist_dislike requires login (cookie or Google OAuth)".into())
            }
            Inner::Cookie(client) => client
                .rate_playlist(PlaylistID::from_raw(edit.as_str()), rating)
                .await
                .map_err(|e| format!("rate playlist dislike failed: {e}")),
            Inner::OAuth(client) => client
                .rate_playlist(PlaylistID::from_raw(edit.as_str()), rating)
                .await
                .map_err(|e| format!("rate playlist dislike failed: {e}")),
        }
    }

    /// Rename a YouTube Music playlist you own (`browse/edit_playlist`
    /// with `ACTION_SET_PLAYLIST_NAME`).
    ///
    /// Auth: cookie OR Google OAuth; anonymous backends get a local error.
    pub async fn rename_server_playlist(
        &self,
        playlist_id: &str,
        new_title: &str,
    ) -> Result<(), String> {
        use ytmapi_rs::query::EditPlaylistQuery;
        // `browse/edit_playlist` wants the raw id (see edit-form rule).
        let edit = crate::library::edit_playlist_id(playlist_id);
        let outcome = match &self.inner {
            Inner::Anonymous(_) => {
                return Err(
                    "rename_server_playlist requires login (cookie or Google OAuth)".into(),
                );
            }
            Inner::Cookie(client) => client
                .edit_playlist(EditPlaylistQuery::new_title(
                    PlaylistID::from_raw(edit.as_str()),
                    new_title,
                ))
                .await
                .map_err(|e| format!("rename playlist failed: {e}"))?,
            Inner::OAuth(client) => client
                .edit_playlist(EditPlaylistQuery::new_title(
                    PlaylistID::from_raw(edit.as_str()),
                    new_title,
                ))
                .await
                .map_err(|e| format!("rename playlist failed: {e}"))?,
        };
        match outcome {
            ytmapi_rs::common::ApiOutcome::Success => Ok(()),
            ytmapi_rs::common::ApiOutcome::Failure => {
                Err("rename playlist failed: server returned failure".into())
            }
        }
    }

    /// Subscribe to an artist (adds to the library artist list).
    ///
    /// Auth: cookie OR Google OAuth; anonymous backends get a local error.
    pub async fn subscribe_artist(&self, channel_id: &str) -> Result<(), String> {
        use ytmapi_rs::common::ArtistChannelID;
        use ytmapi_rs::common::YoutubeID as _;
        match &self.inner {
            Inner::Anonymous(_) => {
                Err("subscribe_artist requires login (cookie or Google OAuth)".into())
            }
            Inner::Cookie(client) => client
                .subscribe_artist(ArtistChannelID::from_raw(channel_id))
                .await
                .map_err(|e| format!("subscribe artist failed: {e}")),
            Inner::OAuth(client) => client
                .subscribe_artist(ArtistChannelID::from_raw(channel_id))
                .await
                .map_err(|e| format!("subscribe artist failed: {e}")),
        }
    }

    /// Unsubscribe from one or more artists.
    ///
    /// Auth: cookie OR Google OAuth; anonymous backends get a local error.
    pub async fn unsubscribe_artists(&self, channel_ids: &[String]) -> Result<(), String> {
        use ytmapi_rs::common::ArtistChannelID;
        use ytmapi_rs::common::YoutubeID as _;
        match &self.inner {
            Inner::Anonymous(_) => {
                Err("unsubscribe_artists requires login (cookie or Google OAuth)".into())
            }
            Inner::Cookie(client) => client
                .unsubscribe_artists(
                    channel_ids
                        .iter()
                        .map(|c| ArtistChannelID::from_raw(c.as_str())),
                )
                .await
                .map_err(|e| format!("unsubscribe artists failed: {e}")),
            Inner::OAuth(client) => client
                .unsubscribe_artists(
                    channel_ids
                        .iter()
                        .map(|c| ArtistChannelID::from_raw(c.as_str())),
                )
                .await
                .map_err(|e| format!("unsubscribe artists failed: {e}")),
        }
    }

    /// Per-membership ids for one playlist: every `(video_id,
    /// set_video_id)` pair found in the raw browse JSON. `set_video_id`
    /// is what `browse/edit_playlist` removals need; the typed
    /// `PlaylistItem` parse drops it, so this raw pass recovers it.
    ///
    /// Auth: all backends attempt it (private lists fail server-side).
    /// Errors only when zero pairs survive.
    /// Reorder a server playlist to `order` (video ids, the app's manual
    /// order) with `ACTION_MOVE_VIDEO_BEFORE` moves planned by
    /// [`playlist_order_moves`] against the server's current manual
    /// order. Already in order: no request. Requires login.
    pub async fn reorder_server_playlist(
        &self,
        playlist_id: &str,
        order: &[String],
    ) -> Result<(), String> {
        if matches!(self.inner, Inner::Anonymous(_)) {
            return Err("reorder_server_playlist requires login (cookie or Google OAuth)".into());
        }
        let server = self.playlist_set_video_map(playlist_id).await?;
        let moves = playlist_order_moves(&server, order);
        let edit = crate::library::edit_playlist_id(playlist_id);
        for chunk in moves.chunks(MOVES_PER_REQUEST) {
            let actions = chunk
                .iter()
                .map(|(set, successor)| {
                    let mut action = serde_json::json!({
                        "action": "ACTION_MOVE_VIDEO_BEFORE",
                        "setVideoId": set,
                    });
                    if let Some(next) = successor {
                        action["movedSetVideoIdSuccessor"] = next.clone().into();
                    }
                    action
                })
                .collect();
            let query = RawEditPlaylistQuery {
                playlist_id: edit.clone(),
                actions,
            };
            let raw = match &self.inner {
                Inner::Anonymous(_) => {
                    return Err("reorder_server_playlist requires login".into());
                }
                Inner::Cookie(client) => client.raw_json_query(query).await,
                Inner::OAuth(client) => client.raw_json_query(query).await,
            }
            .map_err(|e| format!("reorder playlist failed: {e}"))?;
            if !raw.contains("STATUS_SUCCEEDED") {
                return Err("reorder playlist failed: server returned failure".into());
            }
        }
        Ok(())
    }

    pub async fn playlist_set_video_map(
        &self,
        playlist_id: &str,
    ) -> Result<Vec<(String, String)>, String> {
        use ytmapi_rs::query::GetPlaylistTracksQuery;
        // Read path: `browse` wants the `VL`-prefixed id.
        let browse = crate::library::browse_playlist_id(playlist_id);
        let query = GetPlaylistTracksQuery::new(PlaylistID::from_raw(browse.as_str()));
        let mut out: Vec<(String, String)> = Vec::new();
        match &self.inner {
            Inner::Anonymous(client) => collect_set_video_pairs(client, &query, &mut out).await,
            Inner::Cookie(client) => collect_set_video_pairs(client, &query, &mut out).await,
            Inner::OAuth(client) => collect_set_video_pairs(client, &query, &mut out).await,
        }?;
        if out.is_empty() {
            return Err(format!("playlist setVideoIds failed: {EMPTY_PLAYLIST_ERR}"));
        }
        Ok(out)
    }

    /// Remove every occurrence of a video from a YouTube Music playlist
    /// you own (`browse/edit_playlist` with `ACTION_REMOVE_VIDEO`).
    ///
    /// Resolves the per-membership `setVideoId` first via
    /// [`Self::playlist_set_video_map`], then removes all matching
    /// memberships. Auth: cookie OR Google OAuth. Idempotent: a video
    /// that is no longer on the list (or an emptied list) succeeds.
    pub async fn remove_from_server_playlist(
        &self,
        playlist_id: &str,
        video_id: &str,
    ) -> Result<(), String> {
        self.remove_from_server_playlist_keeping(playlist_id, video_id, None)
            .await
    }

    /// Like [`Self::remove_from_server_playlist`], but `keep` names one
    /// copy to drop from a list holding the video more than once:
    /// `Some(PlaylistKeep { occurrence, keep })` removes the
    /// `occurrence`-th copy only while the list holds more than `keep`
    /// copies, so a replayed push never takes a second one.
    pub async fn remove_from_server_playlist_keeping(
        &self,
        playlist_id: &str,
        video_id: &str,
        keep: Option<PlaylistKeep>,
    ) -> Result<(), String> {
        use ytmapi_rs::common::SetVideoID;
        use ytmapi_rs::common::YoutubeID as _;
        let map = match self.playlist_set_video_map(playlist_id).await {
            Ok(map) => map,
            Err(e) if e.ends_with(EMPTY_PLAYLIST_ERR) => return Ok(()),
            Err(e) => return Err(e),
        };
        let targets: Vec<SetVideoID<'_>> = removal_targets(&map, video_id, keep)
            .into_iter()
            .map(SetVideoID::from_raw)
            .collect();
        // Already gone (removed on the web, or an earlier push landed
        // before its reply): the wanted state holds, so this succeeds.
        // An error here kept the pending row alive and failed again on
        // every sync, forever.
        if targets.is_empty() {
            return Ok(());
        }
        // Removal posts to `browse/edit_playlist`: edit (raw) form.
        let edit = crate::library::edit_playlist_id(playlist_id);
        match &self.inner {
            Inner::Anonymous(_) => {
                Err("remove_from_server_playlist requires login (cookie or Google OAuth)".into())
            }
            Inner::Cookie(client) => client
                .remove_playlist_items(PlaylistID::from_raw(edit.as_str()), targets)
                .await
                .map_err(|e| format!("remove from playlist failed: {e}")),
            Inner::OAuth(client) => client
                .remove_playlist_items(PlaylistID::from_raw(edit.as_str()), targets)
                .await
                .map_err(|e| format!("remove from playlist failed: {e}")),
        }
    }

    /// Create a playlist on YouTube Music from `spec` (title, optional
    /// description, visibility, and the songs to start it with),
    /// returning its server id in canonical (edit-form) storage form plus
    /// the song ids that actually landed on it.
    ///
    /// Songs go in batches: the first rides the create request, the rest
    /// are appended. A failed append stops there and reports only what
    /// landed, so the caller's per-song flush retries the remainder.
    ///
    /// Auth: cookie OR Google OAuth; anonymous backends get a local error.
    pub async fn create_server_playlist(
        &self,
        spec: &crate::models::NewPlaylistSpec,
    ) -> Result<(String, Vec<String>), String> {
        use crate::models::PlaylistPrivacy;
        use ytmapi_rs::query::playlist::PrivacyStatus;
        use ytmapi_rs::query::CreatePlaylistQuery;
        /// Songs per request (create body or append), well under what
        /// the web client sends when saving a long queue.
        const BATCH: usize = 50;
        let privacy = match spec.privacy {
            PlaylistPrivacy::Public => PrivacyStatus::Public,
            PlaylistPrivacy::Unlisted => PrivacyStatus::Unlisted,
            PlaylistPrivacy::Private => PrivacyStatus::Private,
        };
        let description = spec
            .description
            .as_deref()
            .map(str::trim)
            .filter(|d| !d.is_empty());
        let mut batches = spec.video_ids.chunks(BATCH);
        let first: &[String] = batches.next().unwrap_or(&[]);
        let base = CreatePlaylistQuery::new(spec.title.as_str(), description, privacy);
        macro_rules! create {
            ($client:expr) => {
                if first.is_empty() {
                    $client.create_playlist(base).await
                } else {
                    $client
                        .create_playlist(
                            base.with_video_ids(
                                first.iter().map(|v| VideoID::from_raw(v.as_str())),
                            ),
                        )
                        .await
                }
            };
        }
        let id = match &self.inner {
            Inner::Anonymous(_) => {
                return Err("create_server_playlist requires login (cookie or Google OAuth)".into())
            }
            Inner::Cookie(client) => create!(client),
            Inner::OAuth(client) => create!(client),
        }
        .map(|id| crate::library::canonical_playlist_id(id.get_raw()))
        .map_err(|e| format!("create playlist failed: {e}"))?;
        let mut landed: Vec<String> = first.to_vec();
        let edit = crate::library::edit_playlist_id(&id);
        for batch in batches {
            let ids = batch.iter().map(|v| VideoID::from_raw(v.as_str()));
            let added = match &self.inner {
                Inner::Anonymous(_) => break,
                Inner::Cookie(client) => {
                    client
                        .add_video_items_to_playlist(PlaylistID::from_raw(edit.as_str()), ids)
                        .await
                }
                Inner::OAuth(client) => {
                    client
                        .add_video_items_to_playlist(PlaylistID::from_raw(edit.as_str()), ids)
                        .await
                }
            };
            match added {
                Ok(_) => landed.extend(batch.iter().cloned()),
                Err(e) => {
                    crate::app_log::warn(
                        "yutu-sync",
                        format!("create {id}: batch append failed ({e}), rest flushes per song"),
                    );
                    break;
                }
            }
        }
        Ok((id, landed))
    }

    /// Source playlist title for link imports (the default name of the
    /// imported copy). Runs on every backend: public lists read
    /// anonymously, private ones need the owner's session.
    pub async fn playlist_title(&self, playlist_id: &str) -> Result<String, String> {
        let browse = crate::library::browse_playlist_id(playlist_id);
        let details = match &self.inner {
            Inner::Anonymous(client) => {
                client
                    .get_playlist_details(PlaylistID::from_raw(browse.as_str()))
                    .await
            }
            Inner::Cookie(client) => {
                client
                    .get_playlist_details(PlaylistID::from_raw(browse.as_str()))
                    .await
            }
            Inner::OAuth(client) => {
                client
                    .get_playlist_details(PlaylistID::from_raw(browse.as_str()))
                    .await
            }
        }
        .map_err(|e| format!("playlist details failed: {e}"));
        match details {
            Ok(details) => Ok(details.title),
            Err(e) => {
                crate::app_log::warn("yutu-import", format_args!("{e}, reading header raw"));
                self.raw_playlist_header(&browse)
                    .await?
                    .title
                    .ok_or_else(|| "playlist details failed: no title in header".to_string())
            }
        }
    }

    /// Tolerant playlist header read (see [`raw_playlist_header`]): the
    /// typed details parser rejects whole headers over one missing field
    /// (observed live: public lists with no author strapline), which
    /// cost link imports their source title and progress bars their
    /// total. `browse` is the `VL`-prefixed id.
    async fn raw_playlist_header(&self, browse: &str) -> Result<RawPlaylistHeader, String> {
        use ytmapi_rs::query::GetPlaylistDetailsQuery;
        let query = GetPlaylistDetailsQuery::new(PlaylistID::from_raw(browse));
        let raw = match &self.inner {
            Inner::Anonymous(client) => {
                client
                    .raw_json_query::<GetPlaylistDetailsQuery>(query)
                    .await
            }
            Inner::Cookie(client) => {
                client
                    .raw_json_query::<GetPlaylistDetailsQuery>(query)
                    .await
            }
            Inner::OAuth(client) => {
                client
                    .raw_json_query::<GetPlaylistDetailsQuery>(query)
                    .await
            }
        }
        .map_err(|e| format!("playlist details failed: {e}"))?;
        Ok(raw_playlist_header(&raw))
    }

    /// Append a video to a YouTube Music playlist you own.
    ///
    /// Posts to `browse/edit_playlist` (`ACTION_ADD_VIDEO`), which wants
    /// the raw id: a `VL...` browse id 400s with `invalid argument`, so
    /// both stored forms are accepted and converted.
    ///
    /// Auth: cookie OR Google OAuth; anonymous backends get a local error.
    pub async fn add_to_server_playlist(
        &self,
        playlist_id: &str,
        video_id: &str,
    ) -> Result<(), String> {
        let edit = crate::library::edit_playlist_id(playlist_id);
        match &self.inner {
            Inner::Anonymous(_) => {
                Err("add_to_server_playlist requires login (cookie or Google OAuth)".into())
            }
            Inner::Cookie(client) => client
                .add_video_items_to_playlist(
                    PlaylistID::from_raw(edit.as_str()),
                    [VideoID::from_raw(video_id)],
                )
                .await
                .map(|_| ())
                .map_err(|e| format!("add to playlist failed: {e}")),
            Inner::OAuth(client) => client
                .add_video_items_to_playlist(
                    PlaylistID::from_raw(edit.as_str()),
                    [VideoID::from_raw(video_id)],
                )
                .await
                .map(|_| ())
                .map_err(|e| format!("add to playlist failed: {e}")),
        }
    }

    /// Delete a YouTube Music playlist you own (`playlist/delete`).
    ///
    /// Same edit-form rule as [`Self::add_to_server_playlist`]: accepts
    /// either stored form.
    ///
    /// Auth: cookie OR Google OAuth; anonymous backends get a local error.
    /// Single-track removal uses [`Self::remove_from_server_playlist`]
    /// (setVideoId resolved from raw browse JSON).
    pub async fn delete_server_playlist(&self, playlist_id: &str) -> Result<(), String> {
        let edit = crate::library::edit_playlist_id(playlist_id);
        match &self.inner {
            Inner::Anonymous(_) => {
                Err("delete_server_playlist requires login (cookie or Google OAuth)".into())
            }
            Inner::Cookie(client) => client
                .delete_playlist(PlaylistID::from_raw(edit.as_str()))
                .await
                .map_err(|e| format!("delete playlist failed: {e}")),
            Inner::OAuth(client) => client
                .delete_playlist(PlaylistID::from_raw(edit.as_str()))
                .await
                .map_err(|e| format!("delete playlist failed: {e}")),
        }
    }

    /// All albums in the user's library.
    ///
    /// Streams every continuation page like the other list endpoints.
    ///
    /// Auth: cookie OR Google OAuth (same `LoggedIn` bound as
    /// [`Self::library_songs`); anonymous backends get a local error.
    /// Mapping reuses [`album_to_album`].
    pub async fn library_albums(&self) -> Result<Vec<Album>, String> {
        use ytmapi_rs::parse::SearchResultAlbum;
        use ytmapi_rs::query::GetLibraryAlbumsQuery;
        let query = GetLibraryAlbumsQuery::default();
        let albums: Vec<SearchResultAlbum> = match &self.inner {
            Inner::Anonymous(_) => {
                return Err("library_albums requires login (cookie or Google OAuth)".into());
            }
            Inner::Cookie(client) => collect_pages(client, &query, "library albums").await?,
            Inner::OAuth(client) => collect_pages(client, &query, "library albums").await?,
        };
        Ok(albums.iter().map(album_to_album).collect())
    }

    /// Radio/autoplay recommendations seeded by `video_id` (watch playlist).
    ///
    /// There is deliberately no `home_feed`: `ytmapi-rs` 0.3 exposes no home
    /// query (only taste-profile and moods/genre queries under
    /// `FEmusic_home`-adjacent browse ids, none returning a track feed), so
    /// recommendations come from `get_watch_playlist_from_video_id` instead.
    ///
    /// Auth: works on ALL backends including anonymous
    /// (`GetWatchPlaylistQuery` is `impl<A: AuthToken>` upstream).
    ///
    /// Read raw, then parsed by upstream: the typed rows drop the
    /// explicit badge, so it is taken from the raw page first.
    pub async fn recommendations_for(&self, video_id: &str) -> Result<Vec<Track>, String> {
        match &self.inner {
            Inner::Anonymous(client) => watch_playlist(client, video_id).await,
            Inner::Cookie(client) => watch_playlist(client, video_id).await,
            Inner::OAuth(client) => watch_playlist(client, video_id).await,
        }
    }

    /// YouTube Music lyrics for `video_id` as plain text lines.
    ///
    /// Two-step upstream flow: `get_lyrics_id` (watch `next` endpoint) then
    /// `get_lyrics` (browse the lyrics id). Both queries are
    /// `impl<A: AuthToken>`, so this is attempted on all backends; in
    /// practice lyric availability is per-track server-side (many tracks have
    /// none: that surfaces as an API error here). For synced lines see
    /// [`Self::song_timed_lyrics`].
    pub async fn song_lyrics(&self, video_id: &str) -> Result<Vec<String>, String> {
        let lyrics_id = match &self.inner {
            Inner::Anonymous(client) => client
                .get_lyrics_id(VideoID::from_raw(video_id))
                .await
                .map_err(|e| format!("lyrics id failed: {e}"))?,
            Inner::Cookie(client) => client
                .get_lyrics_id(VideoID::from_raw(video_id))
                .await
                .map_err(|e| format!("lyrics id failed: {e}"))?,
            Inner::OAuth(client) => client
                .get_lyrics_id(VideoID::from_raw(video_id))
                .await
                .map_err(|e| format!("lyrics id failed: {e}"))?,
        };
        let lyrics = match &self.inner {
            Inner::Anonymous(client) => client
                .get_lyrics(lyrics_id)
                .await
                .map_err(|e| format!("lyrics failed: {e}"))?,
            Inner::Cookie(client) => client
                .get_lyrics(lyrics_id)
                .await
                .map_err(|e| format!("lyrics failed: {e}"))?,
            Inner::OAuth(client) => client
                .get_lyrics(lyrics_id)
                .await
                .map_err(|e| format!("lyrics failed: {e}"))?,
        };
        Ok(lyrics.lyrics.lines().map(str::to_string).collect())
    }

    /// YouTube Music synced lyrics for `video_id` as timestamped lines.
    ///
    /// Same lyrics `browseId` as [`Self::song_lyrics`] (via the typed
    /// `get_lyrics_id` flow, so the id lookup stays authenticated), then
    /// a raw ANDROID_MUSIC `browse`: only mobile clients are served the
    /// `timedLyricsModel`, while WEB_REMIX gets the plain description
    /// shelf. Empty when the server has no timed model for the track:
    /// callers fall back to the plain [`Self::song_lyrics`] lines.
    pub async fn song_timed_lyrics(
        &self,
        video_id: &str,
    ) -> Result<Vec<crate::lyrics_providers::LyricLine>, String> {
        let lyrics_id = match &self.inner {
            Inner::Anonymous(client) => client
                .get_lyrics_id(VideoID::from_raw(video_id))
                .await
                .map_err(|e| format!("lyrics id failed: {e}"))?,
            Inner::Cookie(client) => client
                .get_lyrics_id(VideoID::from_raw(video_id))
                .await
                .map_err(|e| format!("lyrics id failed: {e}"))?,
            Inner::OAuth(client) => client
                .get_lyrics_id(VideoID::from_raw(video_id))
                .await
                .map_err(|e| format!("lyrics id failed: {e}"))?,
        };
        crate::raw_lyrics::raw_timed_lyrics(lyrics_id.get_raw()).await
    }

    /// Resolve `req.video_id` to a playable URL, walking the
    /// [`StreamClient::fallback_chain`] (`android_vr` first: no PO token
    /// needed; `web_music`/`ios` may 403 without one).
    ///
    /// Each client is recorded in `req.tried` via [`StreamRequest::next_client`].
    /// Per client we hit the live Innertube `player` endpoint (the closest
    /// `ytmapi-rs` 0.3 offers: see [`GetSongTrackingUrlQuery`]) and
    /// best-effort extract an audio URL with [`extract_audio_url`].
    /// HTTP-403-like failures map to [`StreamError::PoTokenRequired`] (see
    /// [`StreamError::hint`](crate::stream::StreamError::hint)); an exhausted
    /// chain maps to [`StreamError::NotFound`](crate::stream::StreamError::NotFound).
    /// A PO-token failure anywhere in the chain takes precedence on exhaustion
    /// because it is the actionable error.
    pub async fn resolve_stream(&self, req: &mut StreamRequest) -> Result<String, StreamError> {
        if !crate::security::is_valid_video_id(&req.video_id) {
            return Err(StreamError::NotFound {
                video_id: crate::security::truncate_for_log(&req.video_id, 64),
            });
        }
        let mut po_token_client: Option<&'static str> = None;
        while let Some(client) = req.next_client() {
            match self.player_url_for_client(client, &req.video_id).await {
                Ok(url) => return Ok(url),
                Err(StreamError::PoTokenRequired { client }) => {
                    po_token_client = Some(client);
                }
                Err(StreamError::NotFound { .. }) | Err(StreamError::Network(_)) => {
                    // This client cannot play the video; fall through to next.
                }
            }
        }
        match po_token_client {
            Some(client) => Err(StreamError::PoTokenRequired { client }),
            None => Err(StreamError::NotFound {
                video_id: req.video_id.clone(),
            }),
        }
    }

    /// Live `player`-endpoint probe for one fallback client.
    ///
    /// `ytmapi-rs` 0.3 pins a single WEB_REMIX client per handle, so `client`
    /// is currently used for error attribution and chain bookkeeping; the GVS
    /// PO-token policy per client is documented in `docs/INNERTUBE.md`.
    async fn player_url_for_client(
        &self,
        client: StreamClient,
        video_id: &str,
    ) -> Result<String, StreamError> {
        let query = GetSongTrackingUrlQuery::new(VideoID::from_raw(video_id))
            .map_err(|e| StreamError::Network(format!("player query setup: {e}")))?;
        let raw = self.raw_player_json(&query).await;
        let raw = raw.map_err(|e| classify_player_error(&e.to_string(), client, video_id))?;
        let value: serde_json::Value = serde_json::from_str(&raw)
            .map_err(|e| StreamError::Network(format!("player JSON: {e}")))?;
        let url =
            extract_audio_url(&value).ok_or_else(|| classify_no_url(&value, client, video_id))?;
        if !crate::security::is_allowed_stream_url(&url) {
            return Err(StreamError::Network(
                "player returned untrusted URL".to_string(),
            ));
        }
        Ok(url)
    }

    /// Raw `player`-endpoint JSON for one probe. The `Q` turbofish is required:
    /// `&GetSongTrackingUrlQuery` satisfies several `Borrow<_>` impls, so
    /// inference alone fails with E0283.
    async fn raw_player_json(
        &self,
        query: &GetSongTrackingUrlQuery<'_>,
    ) -> Result<String, ytmapi_rs::Error> {
        match &self.inner {
            Inner::Anonymous(backend) => {
                backend
                    .raw_json_query::<GetSongTrackingUrlQuery<'_>>(query)
                    .await
            }
            Inner::Cookie(backend) => {
                backend
                    .raw_json_query::<GetSongTrackingUrlQuery<'_>>(query)
                    .await
            }
            Inner::OAuth(backend) => {
                backend
                    .raw_json_query::<GetSongTrackingUrlQuery<'_>>(query)
                    .await
            }
        }
    }

    /// Resolve with automatic PO-token sidecar fallback.
    ///
    /// First tries token-free [`resolve_stream`](Self::resolve_stream) (cheap,
    /// no sidecar latency). On [`StreamError::PoTokenRequired`] it mints tokens
    /// via the sidecar at `botguard_bin` (blocking `Command`, run in
    /// `spawn_blocking`), retries the `player` endpoint as a raw POST carrying
    /// `serviceIntegrityDimensions.poToken`, and returns the audio URL plus a
    /// session token the caller should append as `&pot=` if the bare URL 403s.
    pub async fn resolve_stream_with_sidecar(
        &self,
        req: &mut StreamRequest,
        botguard_bin: &str,
    ) -> Result<ResolvedStream, StreamError> {
        match self.resolve_stream(req).await {
            Ok(url) => Ok(ResolvedStream {
                url,
                pot_token: None,
            }),
            Err(other @ StreamError::NotFound { .. }) | Err(other @ StreamError::Network(_)) => {
                Err(other)
            }
            Err(StreamError::PoTokenRequired { .. }) => {
                let bin = botguard_bin.to_string();
                let video_id = req.video_id.clone();
                crate::app_log::info(
                    "yutu-stream",
                    format_args!("PO-gated; minting via sidecar {bin}"),
                );
                let minted = tokio::task::spawn_blocking({
                    let video_id = video_id.clone();
                    move || crate::pot::fetch_po_token(&bin, &video_id)
                })
                .await
                .map_err(|e| StreamError::Network(format!("sidecar task: {e}")))?
                .map_err(StreamError::Network)?;
                crate::app_log::info(
                    "yutu-stream",
                    format_args!(
                        "minted {} token(s), snapshot={}",
                        minted.tokens.len(),
                        minted.tokens.is_empty()
                    ),
                );
                // Token order (content- vs session-bound) is undocumented, so
                // try each minted token as the player poToken in turn.
                let mut last_err = StreamError::PoTokenRequired {
                    client: "web_music",
                };
                for (i, content_token) in minted.tokens.iter().enumerate() {
                    crate::app_log::info(
                        "yutu-stream",
                        format_args!("player POST attempt with token #{i}"),
                    );
                    match raw_player_with_token(&video_id, content_token).await {
                        Err(e) => {
                            crate::app_log::warn(
                                "yutu-stream",
                                format_args!("token #{i} POST failed: {e}"),
                            );
                            last_err = e;
                        }
                        Ok(raw) => {
                            let value: serde_json::Value =
                                serde_json::from_str(&raw).map_err(|e| {
                                    StreamError::Network(format!("token player JSON: {e}"))
                                })?;
                            crate::app_log::info(
                                "yutu-stream",
                                format_args!(
                                    "token #{i} playability={}",
                                    value
                                        .pointer("/playabilityStatus/status")
                                        .and_then(serde_json::Value::as_str)
                                        .unwrap_or("?"),
                                ),
                            );
                            match extract_audio_url(&value) {
                                Some(url) => {
                                    if !crate::security::is_allowed_stream_url(&url) {
                                        last_err = StreamError::Network(
                                            "player returned untrusted URL".to_string(),
                                        );
                                        crate::app_log::warn(
                                            "yutu-stream",
                                            format_args!("token #{i} untrusted URL blocked"),
                                        );
                                    } else {
                                        crate::app_log::info(
                                            "yutu-stream",
                                            format_args!("token #{i} yielded URL"),
                                        );
                                        return Ok(ResolvedStream {
                                            url,
                                            pot_token: minted.tokens.get(1).cloned(),
                                        });
                                    }
                                }
                                None => {
                                    last_err =
                                        classify_no_url(&value, StreamClient::WebMusic, &video_id);
                                    crate::app_log::warn(
                                        "yutu-stream",
                                        format_args!("token #{i} no URL: {last_err}"),
                                    );
                                }
                            }
                        }
                    }
                }
                Err(last_err)
            }
        }
    }
}

/// One playlist read with add times ([`InnertubeBackend::playlist_read_live`]).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PlaylistRead {
    /// Rows in the order YouTube Music lists them.
    pub tracks: Vec<Track>,
    /// When each row was added to the playlist on YouTube Music, Unix
    /// seconds, by video id in row order: a song listed twice has one
    /// entry per copy. `None` where the server sent no usable time.
    pub added: std::collections::HashMap<String, Vec<Option<i64>>>,
}

/// Resolved audio URL plus an optional session token for `&pot=` retry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedStream {
    pub url: String,
    pub pot_token: Option<String>,
}

/// One page read of [`InnertubeBackend::playlist_read_live`]: each raw
/// page goes through the typed parser, falling back to the tolerant
/// mapping for that page alone, and its add times are collected. Returns
/// true when any page needed the tolerant mapping.
async fn read_playlist_pages<A, F>(
    client: &YtMusic<A>,
    query: &ytmapi_rs::query::GetPlaylistTracksQuery<'_>,
    on_page: &mut F,
    read: &mut PlaylistRead,
) -> Result<bool, String>
where
    A: ytmapi_rs::auth::AuthToken,
    F: FnMut(usize) + Send,
{
    use ytmapi_rs::query::GetContinuationsQuery;
    use ytmapi_rs::query::GetPlaylistTracksQuery;
    let mut first = true;
    let mut tolerant = false;
    raw_playlist_pages(client, query, "playlist tracks", |json| {
        // Continuation params only matter for sending: parsing a page we
        // already hold needs just the query's type.
        let typed = if first {
            ytmapi_rs::process_json::<GetPlaylistTracksQuery, A>(json.to_string(), query)
        } else {
            ytmapi_rs::process_json::<GetContinuationsQuery<GetPlaylistTracksQuery>, A>(
                json.to_string(),
                GetContinuationsQuery::new_mock_unchecked(query),
            )
        };
        first = false;
        match typed {
            Ok(items) => read
                .tracks
                .extend(items.iter().filter_map(playlist_item_to_track)),
            Err(e) => {
                tolerant = true;
                crate::app_log::warn(
                    "yutu-import",
                    format_args!("playlist tracks: typed parse failed ({e}), reading tolerantly"),
                );
                for t in tolerant_playlist_rows(json) {
                    if !read.tracks.iter().any(|x| x.id == t.id) {
                        read.tracks.push(t);
                    }
                }
            }
        }
        for (id, at) in playlist_added_times(json, unix_now()) {
            // One entry per row: each copy of a song listed twice keeps
            // its own time.
            read.added.entry(id).or_default().push(at);
        }
        on_page(read.tracks.len());
    })
    .await?;
    Ok(tolerant)
}

/// Current Unix time in seconds (0 if the clock reads before 1970).
fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Earliest plausible add time (2005-01-01, before YouTube existed):
/// anything lower is not a timestamp (collaborative "Top voted" lists
/// may carry vote counts in the same field).
const MIN_PLAUSIBLE_ADDED: i64 = 1_104_537_600;

/// `(video_id, added)` for every row of one raw playlist page, in row
/// order: the add time is `playlistItemData.voteSortValue`, Unix seconds
/// (YouTube Music's own Newest/Oldest first sort by it). Values outside
/// 2005..`now` + 1 day (see [`MIN_PLAUSIBLE_ADDED`]) and rows without
/// one read `None` but keep their slot, so the n-th copy of a song
/// listed twice still lines up with its n-th row. Rows without a video
/// id are skipped; unparseable JSON yields nothing.
pub(crate) fn playlist_added_times(raw: &str, now: i64) -> Vec<(String, Option<i64>)> {
    let value: serde_json::Value = match serde_json::from_str(raw) {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };
    let rows = value
        .pointer("/contents/twoColumnBrowseResultsRenderer/secondaryContents/sectionListRenderer/contents/0/musicPlaylistShelfRenderer/contents")
        .or_else(|| {
            value.pointer("/onResponseReceivedActions/0/appendContinuationItemsAction/continuationItems")
        })
        .and_then(serde_json::Value::as_array);
    let Some(rows) = rows else {
        return Vec::new();
    };
    rows.iter()
        .filter_map(|row| {
            let data = row.pointer("/musicResponsiveListItemRenderer/playlistItemData")?;
            let id = data.get("videoId")?.as_str().filter(|v| !v.is_empty())?;
            let at = match data.get("voteSortValue") {
                Some(serde_json::Value::String(s)) => s.trim().parse::<i64>().ok(),
                Some(serde_json::Value::Number(n)) => n.as_i64(),
                _ => None,
            }
            .filter(|at| (MIN_PLAUSIBLE_ADDED..=now + 86_400).contains(at));
            Some((id.to_string(), at))
        })
        .collect()
}

/// Browse `params` of a playlist's "Default ordering" (its manual
/// order), the same for every playlist: read from the sort menu's
/// `NO_SORT` reload token (field 3 of the browse request).
pub(crate) const MANUAL_ORDER_PARAMS: &str = "oAYBwgYCIgDaCAA=";

/// True when a first playlist page shows a saved sort other than the
/// manual order: its sort menu has a selected entry whose command key
/// does not name `NO_SORT`. Pages without a sort menu (Liked Music,
/// mixes) and unparseable JSON read as unsorted.
pub(crate) fn playlist_page_sorted(raw: &str) -> bool {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(raw) else {
        return false;
    };
    let Some(items) = value
        .pointer("/contents/twoColumnBrowseResultsRenderer/secondaryContents/sectionListRenderer/contents/0/musicPlaylistShelfRenderer/header/musicSideAlignedItemRenderer/startItems")
        .and_then(serde_json::Value::as_array)
    else {
        return false;
    };
    items
        .iter()
        .filter_map(|i| i.pointer("/sortFilterSubMenuRenderer/subMenuItems"))
        .filter_map(serde_json::Value::as_array)
        .flatten()
        .filter(|item| item.get("selected").and_then(serde_json::Value::as_bool) == Some(true))
        .filter_map(|item| {
            item.pointer("/navigationEndpoint/executeEntityCommand/commandEntityKey")
                .and_then(serde_json::Value::as_str)
        })
        .any(|key| {
            let key = key.replace("%3D", "=").replace("%3d", "=");
            let decoded = decode_base64(&key).unwrap_or_default();
            !String::from_utf8_lossy(&decoded).contains("_NO_SORT")
        })
}

/// Lenient base64 (standard or URL-safe alphabet, padding optional).
/// `None` on any other character.
pub(crate) fn decode_base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in text.bytes().filter(|c| *c != b'=') {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// Moves that turn a server playlist into `target` order, for
/// `ACTION_MOVE_VIDEO_BEFORE`: `(setVideoId, successor setVideoId)`,
/// `None` = to the end. `server` is the manual order as
/// `(video_id, set_video_id)` rows; `target` the wanted video order.
/// Ids on only one side are left alone (a song added here and not yet
/// pushed, or added elsewhere); a song listed twice matches its copies
/// by occurrence (n-th in `target` = n-th server row). Keeps the longest run already in order and moves the rest,
/// back to front, each right before its wanted successor: one drag is
/// one move, and replaying a pushed order is no move at all.
pub(crate) fn playlist_order_moves(
    server: &[(String, String)],
    target: &[String],
) -> Vec<(String, Option<String>)> {
    // A song listed twice: its n-th place in `target` is its n-th
    // server row (copies beyond the other side's count are left alone).
    let mut by_id: std::collections::HashMap<&str, std::collections::VecDeque<(usize, &str)>> =
        std::collections::HashMap::new();
    for (i, (vid, set)) in server.iter().enumerate() {
        by_id
            .entry(vid.as_str())
            .or_default()
            .push_back((i, set.as_str()));
    }
    let rows: Vec<(usize, &str)> = target
        .iter()
        .filter_map(|id| by_id.get_mut(id.as_str())?.pop_front())
        .collect();
    let keep = longest_increasing(&rows.iter().map(|r| r.0).collect::<Vec<_>>());
    let mut moves = Vec::new();
    for i in (0..rows.len()).rev() {
        if !keep[i] {
            let successor = rows.get(i + 1).map(|r| r.1.to_string());
            moves.push((rows[i].1.to_string(), successor));
        }
    }
    moves
}

/// Membership mask of one longest strictly increasing subsequence.
fn longest_increasing(values: &[usize]) -> Vec<bool> {
    // Patience sorting with back links: `tails[k]` = index of the
    // smallest tail of an increasing run of length k + 1.
    let mut tails: Vec<usize> = Vec::new();
    let mut prev = vec![usize::MAX; values.len()];
    for (i, &v) in values.iter().enumerate() {
        let k = tails.partition_point(|&t| values[t] < v);
        if k > 0 {
            prev[i] = tails[k - 1];
        }
        if k == tails.len() {
            tails.push(i);
        } else {
            tails[k] = i;
        }
    }
    let mut keep = vec![false; values.len()];
    let mut at = tails.last().copied();
    while let Some(i) = at {
        keep[i] = true;
        at = (prev[i] != usize::MAX).then_some(prev[i]);
    }
    keep
}

/// `browse/edit_playlist` with raw actions (moves have no typed query
/// upstream). Read with `raw_json_query`; success is checked on the
/// JSON (`status: STATUS_SUCCEEDED`).
struct RawEditPlaylistQuery {
    playlist_id: String,
    actions: Vec<serde_json::Value>,
}

/// Output marker for [`RawEditPlaylistQuery`] (never parsed into).
#[derive(Debug)]
struct RawEditOutcome;

impl ytmapi_rs::query::PostQuery for RawEditPlaylistQuery {
    fn header(&self) -> serde_json::Map<String, serde_json::Value> {
        let mut body = serde_json::Map::new();
        body.insert("playlistId".into(), self.playlist_id.clone().into());
        body.insert("actions".into(), self.actions.clone().into());
        body
    }
    fn params(&self) -> Vec<(&str, std::borrow::Cow<'_, str>)> {
        Vec::new()
    }
    fn path(&self) -> &str {
        "browse/edit_playlist"
    }
}

impl<A: ytmapi_rs::auth::AuthToken> ytmapi_rs::query::Query<A> for RawEditPlaylistQuery {
    type Output = RawEditOutcome;
    type Method = ytmapi_rs::query::PostMethod;
}

impl ytmapi_rs::parse::ParseFrom<RawEditPlaylistQuery> for RawEditOutcome {
    fn parse_from(p: ytmapi_rs::ProcessedResult<RawEditPlaylistQuery>) -> ytmapi_rs::Result<Self> {
        let _ = p;
        Ok(RawEditOutcome)
    }
}

/// Moves sent per `edit_playlist` request.
const MOVES_PER_REQUEST: usize = 50;

/// First page of a playlist read as raw JSON (see [`raw_playlist_pages`]).
///
/// Upstream's `raw_json_stream` finds the next page through the typed
/// parser, so a page it rejects (one odd row) also loses the
/// continuation token and every raw reader stopped at the first 100
/// rows. This query wraps the same `browse` request; the token is read
/// straight from the page JSON ([`playlist_continuation_token`]).
///
/// `params` (see [`MANUAL_ORDER_PARAMS`]) picks a sort for the read.
struct TolerantPlaylistQuery<'q, 'a> {
    base: &'q ytmapi_rs::query::GetPlaylistTracksQuery<'a>,
    params: Option<&'static str>,
}

/// Output marker for the raw playlist queries: pages are read with
/// `raw_json_query`, so nothing is ever parsed into it.
#[derive(Debug)]
struct RawPlaylistPage;

impl ytmapi_rs::query::PostQuery for TolerantPlaylistQuery<'_, '_> {
    fn header(&self) -> serde_json::Map<String, serde_json::Value> {
        let mut body = self.base.header();
        if let Some(params) = self.params {
            body.insert("params".into(), params.into());
        }
        body
    }
    fn params(&self) -> Vec<(&str, std::borrow::Cow<'_, str>)> {
        self.base.params()
    }
    fn path(&self) -> &str {
        self.base.path()
    }
}

impl<A: ytmapi_rs::auth::AuthToken> ytmapi_rs::query::Query<A> for TolerantPlaylistQuery<'_, '_> {
    type Output = RawPlaylistPage;
    type Method = ytmapi_rs::query::PostMethod;
}

impl<'q, 'a> ytmapi_rs::continuations::ParseFromContinuable<TolerantPlaylistQuery<'q, 'a>>
    for RawPlaylistPage
{
    fn parse_from_continuable(
        p: ytmapi_rs::ProcessedResult<TolerantPlaylistQuery<'q, 'a>>,
    ) -> ytmapi_rs::Result<(Self, Option<ytmapi_rs::common::ContinuationParams<'static>>)> {
        let _ = p;
        Ok((RawPlaylistPage, None))
    }
    fn parse_continuation(
        p: ytmapi_rs::ProcessedResult<
            ytmapi_rs::query::GetContinuationsQuery<'_, TolerantPlaylistQuery<'q, 'a>>,
        >,
    ) -> ytmapi_rs::Result<(Self, Option<ytmapi_rs::common::ContinuationParams<'static>>)> {
        let _ = p;
        Ok((RawPlaylistPage, None))
    }
}

/// Next-page token of one raw playlist page: the trailing
/// `continuationItemRenderer` row (first page shelf or appended
/// continuation items), else the legacy shelf `nextContinuationData`.
/// `None` on the last page or unparseable JSON.
pub(crate) fn playlist_continuation_token(raw: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(raw).ok()?;
    let shelf = value
        .pointer(
            "/contents/twoColumnBrowseResultsRenderer/secondaryContents/sectionListRenderer/contents/0/musicPlaylistShelfRenderer",
        )
        .or_else(|| {
            // Artist song shelves can come in the single-column layout.
            value.pointer(
                "/contents/singleColumnBrowseResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents/0/musicPlaylistShelfRenderer",
            )
        });
    let rows = shelf
        .and_then(|s| s.get("contents"))
        .or_else(|| {
            value.pointer(
                "/onResponseReceivedActions/0/appendContinuationItemsAction/continuationItems",
            )
        })
        .and_then(serde_json::Value::as_array);
    rows.and_then(|rows| rows.last())
        .and_then(|last| {
            last.pointer("/continuationItemRenderer/continuationEndpoint/continuationCommand/token")
        })
        .or_else(|| {
            shelf.and_then(|s| s.pointer("/continuations/0/nextContinuationData/continuation"))
        })
        .and_then(serde_json::Value::as_str)
        .filter(|t| !t.is_empty())
        .map(str::to_string)
}

/// One continuation page of a playlist read by token (see
/// [`raw_playlist_pages`]): the same `browse` request as upstream's
/// continuation query, but built here so a failed page can be asked
/// for again with the same token (upstream's stream ends on an error).
struct TolerantContinuationQuery<'q, 'a> {
    base: &'q ytmapi_rs::query::GetPlaylistTracksQuery<'a>,
    token: String,
}

impl ytmapi_rs::query::PostQuery for TolerantContinuationQuery<'_, '_> {
    fn header(&self) -> serde_json::Map<String, serde_json::Value> {
        self.base.header()
    }
    fn params(&self) -> Vec<(&str, std::borrow::Cow<'_, str>)> {
        vec![
            ("ctoken", self.token.as_str().into()),
            ("continuation", self.token.as_str().into()),
        ]
    }
    fn path(&self) -> &str {
        self.base.path()
    }
}

impl<A: ytmapi_rs::auth::AuthToken> ytmapi_rs::query::Query<A>
    for TolerantContinuationQuery<'_, '_>
{
    type Output = RawPlaylistPage;
    type Method = ytmapi_rs::query::PostMethod;
}

impl<'q, 'a> ytmapi_rs::continuations::ParseFromContinuable<TolerantContinuationQuery<'q, 'a>>
    for RawPlaylistPage
{
    fn parse_from_continuable(
        p: ytmapi_rs::ProcessedResult<TolerantContinuationQuery<'q, 'a>>,
    ) -> ytmapi_rs::Result<(Self, Option<ytmapi_rs::common::ContinuationParams<'static>>)> {
        let _ = p;
        Ok((RawPlaylistPage, None))
    }
    fn parse_continuation(
        p: ytmapi_rs::ProcessedResult<
            ytmapi_rs::query::GetContinuationsQuery<'_, TolerantContinuationQuery<'q, 'a>>,
        >,
    ) -> ytmapi_rs::Result<(Self, Option<ytmapi_rs::common::ContinuationParams<'static>>)> {
        let _ = p;
        Ok((RawPlaylistPage, None))
    }
}

/// Tries per page before a read gives up: one transient network error
/// (observed live during sync: "error decoding response body") used to
/// end the read, and the shorter list was saved as the whole playlist.
pub(crate) const PAGE_TRIES: u32 = 3;

/// True when a cookie connect failed on the way to YouTube Music (no
/// connection, dropped or garbled reply, server busy) rather than on
/// the cookies themselves. Such a failure says nothing about the saved
/// session, so callers must keep it and retry later: a burst of
/// parallel logins once failed this way and signed the user out.
pub fn connect_error_is_transient(e: &str) -> bool {
    const TRANSPORT: [&str; 3] = [
        "login page request failed",
        "login page read failed",
        "login http client failed",
    ];
    if TRANSPORT.iter().any(|m| e.contains(m)) {
        return true;
    }
    // Server-side trouble, not a rejected cookie: Google's "unusual
    // traffic" answer (sorry redirect or 429) is about the network.
    crate::ytm_token::is_rate_limited(e)
        || e.contains("login page returned HTTP 429")
        || e.contains("login page returned HTTP 5")
}

/// Tail of the set-video map error for a list with no songs (a remove
/// against it has nothing left to do, so it succeeds).
const EMPTY_PLAYLIST_ERR: &str = "empty playlist";

/// Every raw page of a playlist in order, each handed to `on_page`
/// (paging and retries in [`page_with_retries`]).
async fn raw_playlist_pages<A>(
    client: &YtMusic<A>,
    query: &ytmapi_rs::query::GetPlaylistTracksQuery<'_>,
    what: &str,
    on_page: impl FnMut(&str),
) -> Result<(), String>
where
    A: ytmapi_rs::auth::AuthToken,
{
    // A plain closure returning a future (not an async closure): async
    // closures defeat the `Send` proof of the iced tasks awaiting this.
    let fetch = |token: Option<String>| async move {
        match token {
            None => {
                let first = |params| {
                    client.raw_json_query::<TolerantPlaylistQuery>(TolerantPlaylistQuery {
                        base: query,
                        params,
                    })
                };
                let page = first(None).await.map_err(|e| e.to_string())?;
                // The owner's saved sort (Newest first, Title...) applies
                // to every reader: ask again for the manual order, so the
                // stored order and the Manual pick match YouTube Music.
                if !playlist_page_sorted(&page) {
                    return Ok(page);
                }
                match first(Some(MANUAL_ORDER_PARAMS)).await {
                    Ok(manual) if !playlist_page_sorted(&manual) => Ok(manual),
                    Ok(_) => {
                        crate::app_log::warn(
                            "yutu-import",
                            "playlist manual order refused, keeping the sorted view",
                        );
                        Ok(page)
                    }
                    Err(e) => Err(e.to_string()),
                }
            }
            Some(token) => client
                .raw_json_query::<TolerantContinuationQuery>(TolerantContinuationQuery {
                    base: query,
                    token,
                })
                .await
                .map_err(|e| e.to_string()),
        }
    };
    page_with_retries(fetch, what, 500, on_page).await
}

/// Watch playlist (radio) for `video_id` with explicit flags (see
/// [`InnertubeBackend::recommendations_for`]).
async fn watch_playlist<A>(client: &YtMusic<A>, video_id: &str) -> Result<Vec<Track>, String>
where
    A: ytmapi_rs::auth::AuthToken,
{
    type Q<'a> = ytmapi_rs::query::GetWatchPlaylistQuery<VideoID<'a>>;
    let query = Q::new_from_video_id(VideoID::from_raw(video_id));
    let raw = client
        .raw_json_query::<Q>(&query)
        .await
        .map_err(|e| format!("recommendations failed: {e}"))?;
    let explicit = explicit_watch_ids(&raw);
    let tracks = ytmapi_rs::process_json::<Q, A>(raw, &query)
        .map_err(|e| format!("recommendations failed: {e}"))?;
    Ok(tracks
        .iter()
        .map(|t| {
            let mut track = watch_track_to_track(t);
            track.explicit = explicit.contains(&track.id);
            track
        })
        .collect())
}

/// Paging loop over `fetch` (token `None` = first page): each page goes
/// to `on_page`, then the next token comes from the page itself
/// ([`playlist_continuation_token`]). A failed page is asked for again
/// with the same token up to [`PAGE_TRIES`] times (backoff `backoff_ms`
/// times the try number); if it still fails the read errors, so callers
/// never mistake a partial read for the whole list.
pub(crate) async fn page_with_retries<Fut>(
    mut fetch: impl FnMut(Option<String>) -> Fut,
    what: &str,
    backoff_ms: u64,
    mut on_page: impl FnMut(&str),
) -> Result<(), String>
where
    Fut: std::future::Future<Output = Result<String, String>>,
{
    let mut token: Option<String> = None;
    for page in 0usize.. {
        let mut attempt = 0;
        let json = loop {
            attempt += 1;
            match fetch(token.clone()).await {
                Ok(json) => break json,
                Err(e) if attempt < PAGE_TRIES => {
                    crate::app_log::warn(
                        "yutu-import",
                        format_args!("{what} page {page} failed (try {attempt}), retrying: {e}"),
                    );
                    let wait = backoff_ms * u64::from(attempt);
                    tokio::time::sleep(std::time::Duration::from_millis(wait)).await;
                }
                Err(e) => {
                    crate::app_log::warn(
                        "yutu-import",
                        format_args!("{what} page {page} failed, giving up: {e}"),
                    );
                    return Err(format!("{what} incomplete: page {page} failed ({e})"));
                }
            }
        };
        on_page(&json);
        match playlist_continuation_token(&json) {
            Some(next) => token = Some(next),
            None => return Ok(()),
        }
    }
    Ok(())
}

/// One copy of a song to drop from a playlist that holds it more than
/// once (see [`InnertubeBackend::remove_from_server_playlist_keeping`]):
/// the `occurrence`-th copy in list order, only while more than `keep`
/// copies remain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlaylistKeep {
    pub occurrence: usize,
    pub keep: usize,
}

/// The `setVideoId`s to remove for `video_id` from a playlist's
/// `(video_id, set_video_id)` pairs in list order: every copy without
/// `keep`, else one copy (the wanted occurrence, clamped to the last)
/// while more than `keep.keep` copies remain, none once they don't.
pub(crate) fn removal_targets<'a>(
    pairs: &'a [(String, String)],
    video_id: &str,
    keep: Option<PlaylistKeep>,
) -> Vec<&'a str> {
    let copies: Vec<&'a str> = pairs
        .iter()
        .filter(|(vid, _)| vid == video_id)
        .map(|(_, set)| set.as_str())
        .collect();
    match keep {
        None => copies,
        Some(k) if copies.len() <= k.keep => Vec::new(),
        Some(k) => copies
            .get(k.occurrence)
            .or(copies.last())
            .map(|s| vec![*s])
            .unwrap_or_default(),
    }
}

/// Raw pages scanned for `(video_id, set_video_id)` pairs (see
/// [`InnertubeBackend::playlist_set_video_map`]). Errors when a page
/// cannot be loaded: a missing pair would read as "not on playlist".
async fn collect_set_video_pairs<A>(
    client: &YtMusic<A>,
    query: &ytmapi_rs::query::GetPlaylistTracksQuery<'_>,
    out: &mut Vec<(String, String)>,
) -> Result<(), String>
where
    A: ytmapi_rs::auth::AuthToken,
{
    raw_playlist_pages(client, query, "playlist setVideoIds", |json| {
        for pair in extract_set_video_pairs(json) {
            if !out.contains(&pair) {
                out.push(pair);
            }
        }
    })
    .await
}

/// Every `(video_id, set_video_id)` pair in one raw playlist page.
///
/// Walks every `musicResponsiveListItemRenderer` row and deep-searches
/// inside it for a `videoId` (the track) and a `setVideoId` (the
/// per-membership removal handle). Rows missing either are skipped
/// (deleted, greyed-out, episodes). Unparseable JSON yields no pairs.
pub fn extract_set_video_pairs(raw: &str) -> Vec<(String, String)> {
    let value: serde_json::Value = match serde_json::from_str(raw) {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };
    let mut renderers = Vec::new();
    collect_renderers(&value, &mut renderers);
    renderers
        .iter()
        .filter_map(|r| {
            let video = deep_find_first_string(r, &["videoId"])?;
            let set = deep_find_first_string(r, &["setVideoId", "playlistSetVideoId"])?;
            if video.is_empty() || set.is_empty() {
                return None;
            }
            Some((video, set))
        })
        .collect()
}

/// All `musicResponsiveListItemRenderer` subtrees in a page (both the
/// first-page shelf and continuation items share this row shape).
pub(crate) fn collect_renderers<'v>(
    value: &'v serde_json::Value,
    out: &mut Vec<&'v serde_json::Value>,
) {
    match value {
        serde_json::Value::Object(map) => {
            if let Some(r) = map.get("musicResponsiveListItemRenderer") {
                out.push(r);
            }
            for v in map.values() {
                collect_renderers(v, out);
            }
        }
        serde_json::Value::Array(items) => {
            for v in items {
                collect_renderers(v, out);
            }
        }
        _ => {}
    }
}

/// First non-empty string under any of `keys`, depth-first. Finds
/// `videoId` inside `watchEndpoint` as well as top-level `setVideoId`
/// without depending on the exact nesting upstream uses.
pub(crate) fn deep_find_first_string(value: &serde_json::Value, keys: &[&str]) -> Option<String> {
    match value {
        serde_json::Value::Object(map) => {
            for key in keys {
                if let Some(serde_json::Value::String(s)) = map.get(*key) {
                    if !s.is_empty() {
                        return Some(s.clone());
                    }
                }
            }
            for v in map.values() {
                if let Some(hit) = deep_find_first_string(v, keys) {
                    return Some(hit);
                }
            }
            None
        }
        serde_json::Value::Array(items) => {
            for v in items {
                if let Some(hit) = deep_find_first_string(v, keys) {
                    return Some(hit);
                }
            }
            None
        }
        _ => None,
    }
}

/// Leading integer of a details count text ("248 songs", "1,234
/// videos"): `None` when no leading number exists.
/// Title and track-count text of a playlist header, each optional (see
/// [`InnertubeBackend::raw_playlist_header`]).
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct RawPlaylistHeader {
    pub title: Option<String>,
    pub count_text: Option<String>,
}

/// Tolerant header fields from a raw playlist `browse` page. The header
/// is the responsive header, or the one nested in the editable header
/// (own playlists). Title = title runs joined; count = the third run
/// from the end of `secondSubtitle` ("N songs" before " • " and the
/// duration, as upstream reads it). Missing pieces are `None`.
pub(crate) fn raw_playlist_header(raw: &str) -> RawPlaylistHeader {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(raw) else {
        return RawPlaylistHeader::default();
    };
    let item = value
        .pointer("/contents/twoColumnBrowseResultsRenderer/tabs/0/tabRenderer/content/sectionListRenderer/contents/0");
    let header = item.and_then(|i| {
        i.get("musicResponsiveHeaderRenderer").or_else(|| {
            i.pointer(
                "/musicEditablePlaylistDetailHeaderRenderer/header/musicResponsiveHeaderRenderer",
            )
        })
    });
    let Some(header) = header else {
        return RawPlaylistHeader::default();
    };
    let runs_text = |runs: Option<&serde_json::Value>| -> Vec<String> {
        runs.and_then(serde_json::Value::as_array)
            .map(|runs| {
                runs.iter()
                    .filter_map(|r| r.get("text").and_then(serde_json::Value::as_str))
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    };
    let title = runs_text(header.pointer("/title/runs")).concat();
    let second = runs_text(header.pointer("/secondSubtitle/runs"));
    let count_text = second
        .iter()
        .rev()
        .nth(2)
        .filter(|t| parse_leading_count(t).is_some())
        .or_else(|| second.iter().find(|t| parse_leading_count(t).is_some()))
        .cloned();
    RawPlaylistHeader {
        title: Some(title.trim().to_string()).filter(|t| !t.is_empty()),
        count_text,
    }
}

pub(crate) fn parse_leading_count(text: &str) -> Option<usize> {
    let digits: String = text
        .trim_start()
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == ',')
        .filter(|c| *c != ',')
        .collect();
    if digits.is_empty() {
        return None;
    }
    digits.parse().ok()
}

/// Raw Innertube `player` POST mirroring `ytmapi-rs` (WEB_REMIX context, same
/// API key and signature-timestamp scheme) plus `serviceIntegrityDimensions`,
/// which upstream 0.3 cannot express: hence this bypass exists.
async fn raw_player_with_token(video_id: &str, po_token: &str) -> Result<String, StreamError> {
    let body = player_request_body(video_id, Some(po_token));
    let response = crate::shared_client()
        .post(PLAYER_URL)
        .header("User-Agent", USER_AGENT)
        .header("X-Origin", "https://music.youtube.com")
        .header("Content-Type", "application/json")
        .json(&body)
        .send()
        .await
        .map_err(|e| StreamError::Network(format!("token player request: {e}")))?;
    let status = response.status();
    let text = response
        .text()
        .await
        .map_err(|e| StreamError::Network(format!("token player body: {e}")))?;
    crate::app_log::info("yutu-stream", format_args!("player POST HTTP {status}"));
    if !status.is_success() {
        let snippet = crate::security::truncate_for_log(&text, 500);
        return Err(classify_player_error(
            &format!("{status} {snippet}"),
            StreamClient::WebMusic,
            video_id,
        ));
    }
    Ok(text)
}

const PLAYER_URL: &str =
    "https://music.youtube.com/youtubei/v1/player?alt=json&prettyPrint=false&key=AIzaSyC9XL3ZjWddXya6X74dJoCTL-WEYFDNX30";
pub(crate) const USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/144.0.0.0 Safari/537.36";

/// Rolling WEB_REMIX version, same date-based spirit as upstream's
/// fallback: the web client rolls this daily, and a stale pin drifts
/// ranking. Format `1.YYYYMMDD.01.00`, from days since epoch (no date
/// crate needed).
pub(crate) fn web_remix_version() -> String {
    let days = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() / 86_400)
        .unwrap_or(0) as i64;
    // Howard Hinnant's days-to-civil algorithm (days since 1970-01-01
    // to Gregorian y/m/d).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    let y = (if m <= 2 { y + 1 } else { y }) as u32;
    format!("1.{y:04}{m:02}{d:02}.01.00")
}

/// Web client context exactly as music.youtube.com sends it: WEB_REMIX
/// plus the rolling version and locale, with the safety-mode user as a
/// `context` sibling (never nested inside `client`, which the server
/// ignores).
pub(crate) fn web_context() -> serde_json::Value {
    serde_json::json!({
        "client": {
            "clientName": "WEB_REMIX",
            "clientVersion": web_remix_version(),
            "hl": "en",
            "gl": "US",
        },
        "user": { "lockedSafetyMode": false },
    })
}

/// Android music client context: the lyrics `browse` endpoint only
/// serves the `timedLyricsModel` (line timestamps) to mobile clients.
/// WEB_REMIX gets the plain description shelf instead, which is why the
/// typed `ytmapi-rs` flow is plain-text only. Version pinned to a
/// release known to serve timed lyrics (InnerTube tolerates stale
/// mobile versions on browse).
pub(crate) fn android_music_context() -> serde_json::Value {
    serde_json::json!({
        "client": {
            "clientName": "ANDROID_MUSIC",
            "clientVersion": "7.21.50",
            "hl": "en",
            "gl": "US",
        },
        "user": { "lockedSafetyMode": false },
    })
}

/// Build the raw `player` body. `po_token = None` reproduces the plain probe;
/// `Some` attaches `serviceIntegrityDimensions` per the BotGuard contract.
pub(crate) fn player_request_body(video_id: &str, po_token: Option<&str>) -> serde_json::Value {
    let mut body = serde_json::json!({
        "context": web_context(),
        "videoId": video_id,
        "playbackContext": {
            "contentPlaybackContext": {
                "signatureTimestamp": signature_timestamp_days(),
            },
        },
    });
    if let Some(token) = po_token {
        body["serviceIntegrityDimensions"] = serde_json::json!({ "poToken": token });
    }
    body
}

/// Days since epoch: mirrors upstream's `get_signature_timestamp`.
pub(crate) fn signature_timestamp_days() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() / 86_400)
        .unwrap_or(0)
}

/// Map a `player`-endpoint failure to our error policy: 403-flavoured errors
/// (GVS PO-token enforcement) become [`StreamError::PoTokenRequired`],
/// everything else becomes [`StreamError::Network`].
pub fn classify_player_error(message: &str, client: StreamClient, video_id: &str) -> StreamError {
    let lowered = message.to_lowercase();
    if crate::stream::looks_po_gated(&lowered) {
        StreamError::PoTokenRequired {
            client: client.as_str(),
        }
    } else if lowered.contains("unplayable")
        || lowered.contains("login_required")
        || lowered.contains("login required")
    {
        StreamError::NotFound {
            video_id: video_id.to_string(),
        }
    } else {
        StreamError::Network(message.to_string())
    }
}

/// Classify a `player` response that parsed but yielded no audio URL:
/// explicit unplayable/login-required status becomes `NotFound`, otherwise the
/// client is treated as PO-token-gated (GVS 403s surface as empty
/// `streamingData` for web clients).
pub(crate) fn classify_no_url(
    value: &serde_json::Value,
    client: StreamClient,
    video_id: &str,
) -> StreamError {
    let status = value
        .pointer("/playabilityStatus/status")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("");
    match status {
        "UNPLAYABLE" | "LOGIN_REQUIRED" => StreamError::NotFound {
            video_id: video_id.to_string(),
        },
        _ => StreamError::PoTokenRequired {
            client: client.as_str(),
        },
    }
}

/// Best-effort audio URL extraction from a raw Innertube `player` response.
///
/// Scans `streamingData.adaptiveFormats` (then `streamingData.formats`) for the
/// first entry whose `mimeType` starts with `audio/` and carries a direct
/// `url`. Returns `None` for ciphered (`signatureCipher`-only), missing, or
/// malformed `streamingData`: callers treat that as "this client cannot play
/// it" per the fallback policy.
pub fn extract_audio_url(player: &serde_json::Value) -> Option<String> {
    for pointer in ["/streamingData/adaptiveFormats", "/streamingData/formats"] {
        if let Some(url) = first_audio_url(player.pointer(pointer)) {
            return Some(url);
        }
    }
    None
}

pub(crate) fn first_audio_url(formats: Option<&serde_json::Value>) -> Option<String> {
    formats?.as_array()?.iter().find_map(|f| {
        let mime = f.get("mimeType")?.as_str()?;
        if !mime.starts_with("audio/") {
            return None;
        }
        f.get("url")?.as_str().map(str::to_string)
    })
}

/// Map one `search_songs` hit to our [`Track`].
///
/// The API gives a single joined `artist` string, an optional album (some
/// songs have none: see youtui#174), and a `"m:ss"`/`"h:mm:ss"` duration
/// string; unparseable durations become `0`.
/// Smallest artwork thumbnail (keeps row art light), if any.
pub(crate) fn pick_thumb_url(thumbs: &[Thumbnail]) -> Option<String> {
    thumbs
        .iter()
        .min_by_key(|t| t.width.max(1))
        .map(|t| t.url.clone())
        .filter(|u| !u.is_empty())
}

/// Largest artwork thumbnail (hero views like the Now Playing drawer).
pub(crate) fn pick_large_thumb_url(thumbs: &[Thumbnail]) -> Option<String> {
    thumbs
        .iter()
        .max_by_key(|t| t.width)
        .map(|t| t.url.clone())
        .filter(|u| !u.is_empty())
}

pub(crate) fn song_to_track(song: &SearchResultSong) -> Track {
    Track {
        id: song.video_id.get_raw().to_string(),
        title: song.title.clone(),
        artist: song.artist.clone(),
        album: song.album.as_ref().map(|a| a.name.clone()),
        album_id: song
            .album
            .as_ref()
            .and_then(|a| crate::share::album_browse_id(a.id.get_raw())),
        duration_secs: parse_duration_secs(&song.duration),
        thumbnail_url: pick_thumb_url(&song.thumbnails),
        thumbnail_large_url: pick_large_thumb_url(&song.thumbnails),
        plays: is_play_count(&song.plays).then(|| song.plays.clone()),
        is_video: false,
        explicit: song.explicit == Explicit::IsExplicit,
    }
}

/// True when the server text is a real play/view count ("213M plays",
/// "120M views", "2.7B plays", "2725 M reproducciones"): the same flex
/// column sometimes carries an upload date ("Nov 12, 2025", podcast
/// episodes), which must never pose as a count downstream. Empty fails
/// the keyword test on its own.
pub(crate) fn is_play_count(raw: &str) -> bool {
    let lower = raw.to_lowercase();
    lower.contains("play") || lower.contains("view") || lower.contains("reprodu")
}

/// Map one `search_albums` hit to our [`Album`]. The API year is a plain
/// string (`"1969"`); anything that is not a bare `u16` becomes `None`.
pub(crate) fn album_to_album(album: &SearchResultAlbum) -> Album {
    Album {
        id: album.album_id.get_raw().to_string(),
        title: album.title.clone(),
        artist: album.artist.clone(),
        year: album.year.trim().parse().ok(),
        thumbnail_url: pick_thumb_url(&album.thumbnails),
    }
}

/// Map one `search_artists` hit to our [`Artist`] (`id` = channel `browseId`).
pub(crate) fn artist_to_artist(artist: &SearchResultArtist) -> Artist {
    Artist {
        id: artist.browse_id.get_raw().to_string(),
        name: artist.artist.clone(),
        thumbnail_url: pick_thumb_url(&artist.thumbnails),
    }
}

/// Map one community playlist hit to our [`PlaylistHit`] (featured and
/// community variants; podcasts are `None` and skipped by the caller).
pub(crate) fn community_playlist_to_hit(list: &SearchResultPlaylist) -> Option<PlaylistHit> {
    match list {
        SearchResultPlaylist::Featured(f) => Some(featured_to_hit(f)),
        SearchResultPlaylist::Community(c) => Some(PlaylistHit {
            id: c.playlist_id.get_raw().to_string(),
            title: c.title.clone(),
            author: c.author.clone(),
            detail: c.views.clone(),
            thumbnail_url: pick_thumb_url(&c.thumbnails),
        }),
        SearchResultPlaylist::Podcast(_) => None,
        // Future variants (the enum is non-exhaustive): skip like podcasts.
        _ => None,
    }
}

/// Map one featured playlist (official/web shelves) to our [`PlaylistHit`].
pub(crate) fn featured_to_hit(f: &SearchResultFeaturedPlaylist) -> PlaylistHit {
    PlaylistHit {
        id: f.playlist_id.get_raw().to_string(),
        title: f.title.clone(),
        author: f.author.clone(),
        detail: f.songs.clone(),
        thumbnail_url: pick_thumb_url(&f.thumbnails),
    }
}

/// Map one artist top song to our [`Track`]: server rank order is the
/// true Popular list, and `plays` survives (unlike table listings).
/// Upstream carries no duration or thumbs here, so rows render the
/// bare count (like duration-less search All rows) and art warms from
/// whatever the catalog already holds for the id.
pub(crate) fn artist_song_to_track(song: &ArtistSong) -> Track {
    Track {
        id: song.video_id.get_raw().to_string(),
        title: song.title.clone(),
        artist: join_names(song.artists.iter().map(|a| a.name.as_str())),
        album: Some(song.album.name.clone()).filter(|name| !name.is_empty()),
        album_id: crate::share::album_browse_id(song.album.id.get_raw()),
        duration_secs: 0,
        thumbnail_url: None,
        thumbnail_large_url: None,
        plays: is_play_count(&song.plays).then(|| song.plays.clone()),
        is_video: false,
        explicit: song.explicit == Explicit::IsExplicit,
    }
}

/// Map one album track to our [`Track`]: `track_no` order is the true
/// album order, and `plays` survives. Upstream carries no per-row
/// thumbs or artist (the album context owns both), so the caller passes
/// the album artist and stamps the album cover on each track.
pub(crate) fn album_song_to_track(song: &AlbumSong, artist: &str, album: &str) -> Track {
    Track {
        id: song.video_id.get_raw().to_string(),
        title: song.title.clone(),
        artist: artist.to_string(),
        album: Some(album.to_string()).filter(|name| !name.is_empty()),
        album_id: None,
        duration_secs: parse_duration_secs(&song.duration),
        thumbnail_url: None,
        thumbnail_large_url: None,
        plays: is_play_count(&song.plays).then(|| song.plays.clone()),
        is_video: false,
        explicit: song.explicit == Explicit::IsExplicit,
    }
}

/// Map one library/playlist song row to our [`Track`]: artists joined with
/// `", "` (the search path gets a pre-joined string from the API), album
/// always present in this row type, duration parsed like search hits.
pub(crate) fn table_song_to_track(song: &TableListSong) -> Track {
    Track {
        id: song.video_id.get_raw().to_string(),
        title: song.title.clone(),
        artist: join_names(song.artists.iter().map(|a| a.name.as_str())),
        album: Some(song.album.name.clone()).filter(|name| !name.is_empty()),
        album_id: crate::share::album_browse_id(song.album.id.get_raw()),
        duration_secs: parse_duration_secs(&song.duration),
        thumbnail_url: pick_thumb_url(&song.thumbnails),
        thumbnail_large_url: pick_large_thumb_url(&song.thumbnails),
        plays: None,
        is_video: false,
        explicit: song.explicit == Explicit::IsExplicit,
    }
}

/// Map one liked-playlist item to our [`Track`]. Songs and uploaded songs
/// carry artists + album; plain videos carry a channel name and no album;
/// podcast episodes are not music → `None` (skipped by callers).
pub(crate) fn playlist_item_to_track(item: &PlaylistItem) -> Option<Track> {
    match item {
        PlaylistItem::Song(song) => Some(Track {
            id: song.video_id.get_raw().to_string(),
            title: song.title.clone(),
            artist: join_names(song.artists.iter().map(|a| a.name.as_str())),
            album: Some(song.album.name.clone()).filter(|name| !name.is_empty()),
            album_id: crate::share::album_browse_id(song.album.id.get_raw()),
            duration_secs: parse_duration_secs(&song.duration),
            thumbnail_url: pick_thumb_url(&song.thumbnails),
            thumbnail_large_url: pick_large_thumb_url(&song.thumbnails),
            plays: None,
            is_video: false,
            explicit: song.explicit == Explicit::IsExplicit,
        }),
        PlaylistItem::Video(video) => Some(Track {
            id: video.video_id.get_raw().to_string(),
            title: video.title.clone(),
            artist: video.channel_name.clone(),
            album: None,
            album_id: None,
            duration_secs: parse_duration_secs(&video.duration),
            thumbnail_url: pick_thumb_url(&video.thumbnails),
            thumbnail_large_url: pick_large_thumb_url(&video.thumbnails),
            plays: None,
            is_video: true,
            explicit: false,
        }),
        PlaylistItem::UploadSong(song) => Some(Track {
            id: song.video_id.get_raw().to_string(),
            title: song.title.clone(),
            artist: join_names(song.artists.iter().map(|a| a.name.as_str())),
            album: song
                .album
                .as_ref()
                .map(|a| a.name.clone())
                .filter(|name| !name.is_empty()),
            album_id: None,
            duration_secs: parse_duration_secs(&song.duration),
            thumbnail_url: None,
            thumbnail_large_url: None,
            plays: None,
            is_video: false,
            explicit: false,
        }),
        PlaylistItem::Episode(_) => None,
    }
}

/// Map one watch-playlist (radio) row to our [`Track`]: no album id survives
/// this endpoint, only author + duration text.
pub(crate) fn watch_track_to_track(track: &WatchPlaylistTrack) -> Track {
    Track {
        id: track.video_id.get_raw().to_string(),
        title: track.title.clone(),
        artist: track.author.clone(),
        album: None,
        album_id: None,
        duration_secs: parse_duration_secs(&track.duration),
        thumbnail_url: pick_thumb_url(&track.thumbnails),
        thumbnail_large_url: pick_large_thumb_url(&track.thumbnails),
        plays: None,
        is_video: false,
        explicit: false,
    }
}

/// Tolerant playlist rows from raw page JSON (fallback inside
/// [`InnertubeBackend::playlist_tracks_live`]).
///
/// Upstream's typed parser rejects a whole page on one unknown row shape
/// (observed live: rows with no `fixedColumns` and no `playlistItemData`,
/// duration sitting in a fourth flex column). This maps what it can per
/// row and skips the rest, so one odd row cannot sink a 300-song import:
/// - title = flex column 0 run 0; artist = flex column 1 artist runs
///   (every other run, joined like [`join_names`]).
/// - album and duration share flex columns 2 and 3 in either order
///   (current pages put the duration in 2, older ones the album): a
///   column reading as a time (`looks_like_duration`) is the duration,
///   the other non-empty one the album. `fixedColumns` text wins for the
///   duration when present; unparseable becomes 0.
/// - video id = overlay play-button endpoint, else menu item 0.
/// - deleted songs, greyed-out unavailable rows, podcast episodes and
///   continuation markers are skipped (not music or not rows).
pub(crate) fn tolerant_playlist_rows(raw: &str) -> Vec<Track> {
    let value: serde_json::Value = match serde_json::from_str(raw) {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };
    let rows = value
        .pointer("/contents/twoColumnBrowseResultsRenderer/secondaryContents/sectionListRenderer/contents/0/musicPlaylistShelfRenderer/contents")
        .or_else(|| {
            value.pointer("/onResponseReceivedActions/0/appendContinuationItemsAction/continuationItems")
        });
    match rows.and_then(serde_json::Value::as_array) {
        Some(rows) => rows.iter().filter_map(tolerant_row_to_track).collect(),
        None => Vec::new(),
    }
}

/// One tolerant row (see [`tolerant_playlist_rows`]): `None` means skip.
pub(crate) fn tolerant_row_to_track(item: &serde_json::Value) -> Option<Track> {
    let r = item.get("musicResponsiveListItemRenderer")?;
    let title = flex_run_text(r, 0, 0)?;
    if title.is_empty() || title == "Song deleted" {
        return None;
    }
    if r.get("musicItemRendererDisplayPolicy")
        .and_then(|p| p.as_str())
        == Some("MUSIC_ITEM_RENDERER_DISPLAY_POLICY_GREY_OUT")
    {
        return None;
    }
    // The type sits in the music config today (`musicVideoType`); older
    // pages carried it on the endpoint itself (`videoType`). Reading only
    // the old spot made every row a song, so imports never swapped videos.
    let watch = "/overlay/musicItemThumbnailOverlayRenderer/content/musicPlayButtonRenderer/playNavigationEndpoint/watchEndpoint";
    let video_type = r
        .pointer(&format!(
            "{watch}/watchEndpointMusicSupportedConfigs/watchEndpointMusicConfig/musicVideoType"
        ))
        .or_else(|| r.pointer(&format!("{watch}/videoType")))
        .and_then(|t| t.as_str());
    if video_type == Some("MUSIC_VIDEO_TYPE_PODCAST_EPISODE") {
        return None;
    }
    // Music videos (official `OMV`, user `UGC`): imports look for their
    // song version. Songs (`ATV`) and unknown rows read as songs.
    let is_video = matches!(
        video_type,
        Some("MUSIC_VIDEO_TYPE_OMV" | "MUSIC_VIDEO_TYPE_UGC")
    );
    let video_id = r
        .pointer("/overlay/musicItemThumbnailOverlayRenderer/content/musicPlayButtonRenderer/playNavigationEndpoint/watchEndpoint/videoId")
        .and_then(|v| v.as_str())
        .or_else(|| {
            r.pointer("/menu/menuRenderer/items/0/menuNavigationItemRenderer/navigationEndpoint/watchEndpoint/videoId")
                .and_then(|v| v.as_str())
        })
        .filter(|v| !v.is_empty())?;
    let artist_runs = flex_runs(r, 1);
    let artist = join_names(artist_runs.iter().step_by(2).map(String::as_str));
    if artist.is_empty() {
        return None;
    }
    let (col2, col3) = (flex_run_text(r, 2, 0), flex_run_text(r, 3, 0));
    let is_time = |c: &Option<String>| c.as_deref().is_some_and(looks_like_duration);
    let (album, flex_duration) = if is_time(&col2) && !is_time(&col3) {
        (col3, col2)
    } else {
        (col2, col3.filter(|d| looks_like_duration(d)))
    };
    let album = album.filter(|a| !a.is_empty() && !looks_like_duration(a));
    let album_id = album.as_ref().and_then(|_| row_album_id(r));
    let duration = fixed_text(r)
        .or(flex_duration)
        .map(|d| parse_duration_secs(&d))
        .unwrap_or(0);
    let (small, large) =
        pick_raw_thumbs(r.pointer("/thumbnail/musicThumbnailRenderer/thumbnail/thumbnails"));
    Some(Track {
        id: video_id.to_string(),
        title,
        artist,
        album,
        album_id,
        duration_secs: duration,
        thumbnail_url: small,
        thumbnail_large_url: large,
        plays: None,
        is_video,
        explicit: has_explicit_badge(r),
    })
}

/// True when a raw renderer (list row, two-row card, top card, radio
/// panel row) carries YouTube Music's explicit badge: an inline badge
/// whose icon is `MUSIC_EXPLICIT_BADGE`, under `badges` or
/// `subtitleBadges`.
pub(crate) fn has_explicit_badge(r: &serde_json::Value) -> bool {
    ["badges", "subtitleBadges"]
        .iter()
        .filter_map(|k| r.get(*k).and_then(serde_json::Value::as_array))
        .flatten()
        .any(|b| {
            b.pointer("/musicInlineBadgeRenderer/icon/iconType")
                .and_then(serde_json::Value::as_str)
                == Some("MUSIC_EXPLICIT_BADGE")
        })
}

/// Video ids of every explicit radio row in a raw watch-playlist
/// response (`playlistPanelVideoRenderer`, wrapped or not). Upstream's
/// typed watch rows drop the badge, so this reads it from the raw page.
pub(crate) fn explicit_watch_ids(raw: &str) -> std::collections::HashSet<String> {
    fn walk(v: &serde_json::Value, out: &mut std::collections::HashSet<String>) {
        match v {
            serde_json::Value::Object(map) => {
                if let Some(row) = map.get("playlistPanelVideoRenderer") {
                    if has_explicit_badge(row) {
                        if let Some(id) = row.get("videoId").and_then(serde_json::Value::as_str) {
                            out.insert(id.to_string());
                        }
                    }
                }
                map.values().for_each(|c| walk(c, out));
            }
            serde_json::Value::Array(items) => items.iter().for_each(|c| walk(c, out)),
            _ => {}
        }
    }
    let mut out = std::collections::HashSet::new();
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(raw) {
        walk(&v, &mut out);
    }
    out
}

/// All run texts of flex column `col` (empty when absent).
/// The album browse id a song row's flex column runs link to (the album
/// run's `browseEndpoint`), so the album needs no title lookup later.
pub(crate) fn row_album_id(r: &serde_json::Value) -> Option<String> {
    r.get("flexColumns")?
        .as_array()?
        .iter()
        .filter_map(|c| {
            c.pointer("/musicResponsiveListItemFlexColumnRenderer/text/runs")
                .and_then(serde_json::Value::as_array)
        })
        .flatten()
        .filter_map(|run| {
            run.pointer("/navigationEndpoint/browseEndpoint/browseId")
                .and_then(serde_json::Value::as_str)
        })
        .find_map(crate::share::album_browse_id)
}

pub(crate) fn flex_runs(r: &serde_json::Value, col: usize) -> Vec<String> {
    let pointer = format!("/flexColumns/{col}/musicResponsiveListItemFlexColumnRenderer/text/runs");
    r.pointer(&pointer)
        .and_then(|v| v.as_array())
        .map(|runs| {
            runs.iter()
                .filter_map(|run| run.get("text")?.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// Run `run` text of flex column `col` (`None` when absent).
pub(crate) fn flex_run_text(r: &serde_json::Value, col: usize, run: usize) -> Option<String> {
    let pointer = format!(
        "/flexColumns/{col}/musicResponsiveListItemFlexColumnRenderer/text/runs/{run}/text"
    );
    r.pointer(&pointer)
        .and_then(|v| v.as_str())
        .map(str::to_string)
}

/// Duration text from `fixedColumns` (`None` when the row has none: some
/// playlists carry the duration in a fourth flex column instead).
pub(crate) fn fixed_text(r: &serde_json::Value) -> Option<String> {
    const BASE: &str = "/fixedColumns/0/musicResponsiveListItemFixedColumnRenderer/text";
    r.pointer(&format!("{BASE}/simpleText"))
        .or_else(|| r.pointer(&format!("{BASE}/runs/0/text")))
        .and_then(|v| v.as_str())
        .map(str::to_string)
}

/// Smallest/largest thumbnails from a raw `thumbnails` array (`None`
/// pair on missing input, mirroring [`pick_thumb_url`] pair behavior).
pub(crate) fn pick_raw_thumbs(
    thumbs: Option<&serde_json::Value>,
) -> (Option<String>, Option<String>) {
    let arr = match thumbs.and_then(|v| v.as_array()) {
        Some(a) if !a.is_empty() => a,
        _ => return (None, None),
    };
    let mut by_width: Vec<(u64, &str)> = arr
        .iter()
        .filter_map(|t| {
            let url = t.get("url")?.as_str()?;
            if url.is_empty() {
                return None;
            }
            let width = t.get("width").and_then(|w| w.as_u64()).unwrap_or(0);
            Some((width.max(1), url))
        })
        .collect();
    if by_width.is_empty() {
        return (None, None);
    }
    by_width.sort_by_key(|(w, _)| *w);
    (
        Some(by_width[0].1.to_string()),
        Some(by_width[by_width.len() - 1].1.to_string()),
    )
}

/// Join artist names the way the search API pre-joins them (`, `).
pub(crate) fn join_names<'a>(names: impl Iterator<Item = &'a str>) -> String {
    names.collect::<Vec<_>>().join(", ")
}

/// Parse `"m:ss"` / `"h:mm:ss"` (also bare seconds) to seconds.
/// Empty or malformed input → `0` (never fails: it feeds `duration_secs`).
/// A `m:ss` / `h:mm:ss` time text (digit groups joined by colons, at
/// least one colon): how playlist rows tell the duration column from the
/// album one.
pub(crate) fn looks_like_duration(raw: &str) -> bool {
    let raw = raw.trim();
    raw.contains(':')
        && raw
            .split(':')
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
}

pub(crate) fn parse_duration_secs(raw: &str) -> u32 {
    let raw = raw.trim();
    if raw.is_empty() {
        return 0;
    }
    let mut total: u64 = 0;
    for part in raw.split(':') {
        let n: u64 = match part.trim().parse() {
            Ok(n) => n,
            Err(_) => return 0,
        };
        total = total.saturating_mul(60).saturating_add(n);
    }
    total.min(u64::from(u32::MAX)) as u32
}

/// Fixture/test helper: parse a saved `search_songs` response (a JSON array
/// of `SearchResultSong`, see `fixtures/search_tracks.json`) into our
/// [`Track`]s using the same [`song_to_track`] mapping as the live
/// [`InnertubeBackend::search_tracks`] path. Unparseable JSON → empty vec.
pub fn parse_search_tracks_fixture(json: &str) -> Vec<Track> {
    serde_json::from_str::<Vec<SearchResultSong>>(json)
        .map(|songs| songs.iter().map(song_to_track).collect())
        .unwrap_or_default()
}

/// Fixture/test helper: parse a saved `get_library_songs` response (a JSON
/// array of `TableListSong`, see `fixtures/library_songs.json`) with the
/// same [`table_song_to_track`] mapping as [`InnertubeBackend::library_songs`].
/// Unparseable JSON → empty vec.
pub fn parse_library_songs_fixture(json: &str) -> Vec<Track> {
    serde_json::from_str::<Vec<TableListSong>>(json)
        .map(|songs| songs.iter().map(table_song_to_track).collect())
        .unwrap_or_default()
}

/// Fixture/test helper: parse a saved artist top-songs response (a JSON
/// array of `ArtistSong`, see `fixtures/artist_songs.json`) into our
/// [`Track`]s using the same [`artist_song_to_track`] mapping as the live
/// [`InnertubeBackend::artist_top_songs`] path. Unparseable JSON → empty vec.
pub fn parse_artist_songs_fixture(json: &str) -> Vec<Track> {
    serde_json::from_str::<Vec<ArtistSong>>(json)
        .map(|songs| songs.iter().map(artist_song_to_track).collect())
        .unwrap_or_default()
}

/// Fixture/test helper: parse a saved album tracklist response (a JSON
/// array of `AlbumSong`, see `fixtures/album_songs.json`) with the same
/// [`album_song_to_track`] mapping as [`InnertubeBackend::album_tracklist`].
/// The album context (artist + title) rides alongside because upstream
/// rows carry neither. Unparseable JSON → empty vec.
pub fn parse_album_songs_fixture(json: &str, artist: &str, album: &str) -> Vec<Track> {
    serde_json::from_str::<Vec<AlbumSong>>(json)
        .map(|songs| {
            songs
                .iter()
                .map(|s| album_song_to_track(s, artist, album))
                .collect()
        })
        .unwrap_or_default()
}

/// Split library rows (see
/// [`InnertubeBackend::library_songs_with_status`]) into liked and
/// disliked id sets for sync reconciliation. `Indifferent` rows land in
/// neither set.
pub fn split_library_status(
    rows: &[(Track, ytmapi_rs::common::LikeStatus)],
) -> (Vec<String>, Vec<String>) {
    let mut liked = Vec::new();
    let mut disliked = Vec::new();
    for (t, status) in rows {
        match status {
            ytmapi_rs::common::LikeStatus::Liked => liked.push(t.id.clone()),
            ytmapi_rs::common::LikeStatus::Disliked => disliked.push(t.id.clone()),
            ytmapi_rs::common::LikeStatus::Indifferent => {}
        }
    }
    (liked, disliked)
}

/// Fixture/test helper: parse a saved `get_watch_playlist_from_video_id`
/// response (a JSON array of `WatchPlaylistTrack`, see
/// `fixtures/watch_playlist.json`) with the same [`watch_track_to_track`]
/// mapping as [`InnertubeBackend::recommendations_for`].
/// Unparseable JSON → empty vec.
pub fn parse_watch_playlist_fixture(json: &str) -> Vec<Track> {
    serde_json::from_str::<Vec<WatchPlaylistTrack>>(json)
        .map(|tracks| tracks.iter().map(watch_track_to_track).collect())
        .unwrap_or_default()
}
