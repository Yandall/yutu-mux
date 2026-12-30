//! yutu-ui state: split from lib.rs (no behavior change).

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
    forgotten_favorites, history_section, should_scrobble, weekly_mix, Album, Artist,
    DownloadedAsset, HistoryEntry, HistorySection, LibraryStore, LyricsProvider, LyricsResult,
    Playlist, PlaylistHit, QueueSnapshot, Relaunch, SearchAll, SearchResults, TopKind, Track,
    UpdateInfo,
};
pub use yutu_core::{NewPlaylistSpec, PlaylistPrivacy};
#[cfg(feature = "mpv")]
#[allow(unused_imports)]
use yutu_player::MpvBackend;
#[allow(unused_imports)]
use yutu_player::{EqPreset, Queue, RodioBackend, BAND_COUNT, MAX_GAIN_DB, MIN_GAIN_DB};

/// What a pasted link in the search field turned out to name: the
/// popup's first row.
#[derive(Debug, Clone, PartialEq)]
pub enum LinkHit {
    Song(Track),
    Album(Album),
    Artist(Artist),
    Playlist(PlaylistHit),
}

impl LinkHit {
    /// Enter / click: a song plays, the rest open their page.
    pub(crate) fn open_message(&self) -> Message {
        hit_message(&self.as_hit())
    }

    /// The same row as a search result (one popup row renderer).
    pub(crate) fn as_hit(&self) -> SearchHit<'_> {
        match self {
            LinkHit::Song(t) => SearchHit::Song(t),
            LinkHit::Album(a) => SearchHit::Album(a),
            LinkHit::Artist(a) => SearchHit::Artist(a),
            LinkHit::Playlist(p) => SearchHit::Playlist(p),
        }
    }
}

/// A pasted album / artist / playlist link's lookup (see
/// [`Message::LinkCollectionResolved`]).
#[derive(Debug, Clone)]
pub enum LinkLanded {
    Album {
        id: String,
        result: Result<Vec<Track>, String>,
    },
    Artist {
        id: String,
        result: Result<yutu_core::ArtistPage, String>,
    },
    Playlist {
        id: String,
        title: Option<String>,
        result: Result<Vec<Track>, String>,
    },
    /// `@name` search: artist results, the channel the exact handle
    /// names (it leads) and that channel's page when the results did
    /// not bring it.
    Artists {
        channel: Option<String>,
        page: Option<yutu_core::ArtistPage>,
        artists: Result<Vec<Artist>, String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Route {
    #[default]
    Home,
    Search,
    History,
    /// Playlists, songs, albums and artists of the user's library, and
    /// what is saved on this device.
    Library,
    Discovery,
    /// Explore, or a page its buttons open (New releases, Charts,
    /// Moods & genres, one mood).
    Explore(yutu_core::ExploreTarget),
    Artist(String),
    Album(String),
    PlaylistDetail(String),
    /// Read-only page for a search-result (community or featured)
    /// playlist: tracks fetch live on open, nothing is editable.
    RemotePlaylist(String),
    /// Full list behind an artist shelf's "More" (the discography
    /// grid): channel id + shelf index on its cached page.
    ArtistShelf {
        channel: String,
        shelf: usize,
    },
    /// Every top song of an artist (Popular's "Show more"), laid out
    /// like a playlist page: artist route id.
    ArtistSongs(String),
    Lyrics(String),
}

/// In-progress right-panel drag: source index + insertion slot.
/// Slots sit between rows plus both edges (0 before the first row, len
/// after the last) so every song always has a committable move. A press
/// first arms the drag invisibly (`live` false, no layout change) so a
/// plain click never shifts rows; the row halves only pick a slot once the
/// cursor moves past click slop (`live` true). While live the origin row
/// is held by the floating ghost and the list opens one full-row gap at
/// the commit target, so siblings shift by exactly one row to make room.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DragState {
    pub(crate) from: usize,
    pub(crate) slot: Option<usize>,
    /// Armed (press held) vs live (moved past slop, slots live).
    pub(crate) live: bool,
    /// The held song is an autoplay one (`from` indexes `autoplay`):
    /// `auto_slot` then reorders the autoplay list and `slot` drops it
    /// into the queue at that insertion slot (the latest hover wins).
    /// A held queue song (not the one playing) drops into autoplay at
    /// `auto_slot` the same way.
    pub(crate) auto: bool,
    pub(crate) auto_slot: Option<usize>,
}

/// Geometry of a scrollable as its last viewport reported it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ScrollView {
    /// Visible area in window coordinates.
    pub(crate) bounds: iced::Rectangle,
    /// Scroll y offset (px from the top of the content).
    pub(crate) offset_y: f32,
    /// Full content height.
    pub(crate) content_h: f32,
}

impl ScrollView {
    pub(crate) fn from_viewport(v: iced::widget::scrollable::Viewport) -> Self {
        Self {
            bounds: v.bounds(),
            offset_y: v.absolute_offset().y,
            content_h: v.content_bounds().height,
        }
    }
}

/// Press snapshot for click-vs-drag: a release with no committed move
/// over the same unmutated row counts as a click (plays it).
#[derive(Debug, Clone)]
pub(crate) struct PressSnap {
    pub(crate) from: usize,
    pub(crate) pos: Option<iced::Point>,
    pub(crate) id: String,
    pub(crate) len: usize,
}

/// Press within slop of release (px): hand tremor must not kill a click.
pub(crate) const CLICK_SLOP_PX: f32 = 6.0;

/// Press and release positions match for click purposes (exact when the
/// cursor never moved, slop-tolerant otherwise).
pub(crate) fn release_is_click_at(
    press: Option<iced::Point>,
    release: Option<iced::Point>,
) -> bool {
    match (press, release) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            let dx = a.x - b.x;
            let dy = a.y - b.y;
            dx * dx + dy * dy < CLICK_SLOP_PX * CLICK_SLOP_PX
        }
        _ => false,
    }
}

/// Home shelf contents, recomputed on navigation and on Tick while
/// the shelves are visible (never per frame: the ranking scans the
/// whole catalog plus a history query, ~ms in debug builds).
#[derive(Debug, Clone, Default)]
pub(crate) struct HomeShelves {
    pub(crate) quick: Vec<Track>,
    pub(crate) albums: Vec<AlbumGroup>,
    pub(crate) more_artist: Option<String>,
    pub(crate) more: Vec<Track>,
    pub(crate) weekly: Vec<Track>,
    pub(crate) forgotten: Vec<Track>,
}

/// One recommended-album shelf group: catalog tracks sharing an
/// (album, artist) name, scored by summed plays. Art comes from the
/// first track; playback queues every track in id order.
#[derive(Debug, Clone, Default)]
pub(crate) struct AlbumGroup {
    pub(crate) title: String,
    pub(crate) artist: String,
    /// Summed plays (the shelf rank; the scoring tests read it).
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) plays: usize,
    pub(crate) tracks: Vec<Track>,
}

/// Borrowed summary of one playlist (built-in Favorites first), for
/// views that run every frame: no track list clone.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PlaylistHead<'a> {
    pub(crate) id: &'a str,
    pub(crate) title: &'a str,
    pub(crate) len: usize,
    /// Stored first row (Favorites: first resolvable liked track).
    pub(crate) first: Option<&'a Track>,
    /// Stored rows in order (empty for Favorites): the cover mosaic.
    pub(crate) tracks: &'a [Track],
}

/// Click behavior for a numbered song row: plain `PlayNow`, or play
/// from here (artists: the clicked song plus the suffix behind it;
/// albums and playlists: the whole list, starting at the click)
/// anchored at a list position. The route id re-resolves
/// the displayed list at click time, so live arrivals between render
/// and click still queue what the row showed.
#[derive(Debug, Clone)]
pub(crate) enum RowPlay {
    Now,
    ArtistAt(String),
    AlbumAt(String),
    RemotePlaylistAt(String),
}

impl RowPlay {
    pub(crate) fn message(&self, track_id: &str, n: usize) -> Message {
        // `n` is the 1-based row number; suffixes are 0-based.
        let index = n.saturating_sub(1);
        match self {
            Self::Now => Message::PlayNow(track_id.to_string()),
            Self::ArtistAt(id) => Message::PlayArtistAt {
                artist_id: id.clone(),
                index,
                track_id: track_id.to_string(),
            },
            Self::AlbumAt(id) => Message::PlayAlbumAt {
                album_id: id.clone(),
                index,
                track_id: track_id.to_string(),
            },
            Self::RemotePlaylistAt(id) => Message::PlayRemotePlaylistAt {
                playlist_id: id.clone(),
                index,
                track_id: track_id.to_string(),
            },
        }
    }
}

/// Hover key for one track-row instance: `scope:id`. The same track id
/// renders in several lists at once (Quick picks + More-from,
/// Discovery shelves, search + detail), so a bare id would light
/// them all up; joining the list scope keeps the highlight (plus the
/// reveal-on-hover actions) on the row under the cursor only.
pub(crate) fn track_hover_key(scope: &str, id: &str) -> String {
    format!("{scope}:{id}")
}

/// True for a hover key of a search popup row (`suggest` and
/// `suggest-link` scopes).
pub(crate) fn is_suggest_hover_key(key: &str) -> bool {
    key.starts_with("suggest:") || key.starts_with("suggest-link:")
}

/// Playlist page row hover key: the track key plus the row index, so a
/// song the list holds twice lights only the row under the cursor.
pub(crate) fn playlist_row_hover_key(id: &str, index: usize) -> String {
    format!("{}#{index}", track_hover_key("playlist", id))
}

/// The copy of a song a playlist page menu was opened for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PlaylistEntry {
    pub(crate) playlist_id: String,
    pub(crate) track_id: String,
    /// Which copy of `track_id` in the playlist's stored order.
    pub(crate) occurrence: usize,
}

/// Search page type filter (chip row above the results). The row
/// follows YouTube Music's own chips for the query (their order, only
/// kinds the app lists), else this fixed set (see `search_chip_row`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SearchFilter {
    #[default]
    All,
    Songs,
    Videos,
    Albums,
    Artists,
    /// Community playlists.
    Playlists,
    /// YouTube Music's own playlists.
    FeaturedPlaylists,
}

impl SearchFilter {
    /// The filter behind one of YouTube Music's chips.
    pub(crate) fn from_chip(kind: yutu_core::SearchChipKind) -> Self {
        use yutu_core::SearchChipKind as K;
        match kind {
            K::Songs => Self::Songs,
            K::Videos => Self::Videos,
            K::Albums => Self::Albums,
            K::Artists => Self::Artists,
            K::CommunityPlaylists => Self::Playlists,
            K::FeaturedPlaylists => Self::FeaturedPlaylists,
        }
    }

    /// `ctl` spelling (`search-filter <name>`, `state`'s filter).
    pub(crate) fn ctl_name(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Songs => "songs",
            Self::Videos => "videos",
            Self::Albums => "albums",
            Self::Artists => "artists",
            Self::Playlists => "playlists",
            Self::FeaturedPlaylists => "featured",
        }
    }
}

/// Own-playlist sort pick (PlaylistDetail header): display-only except
/// Manual, which is the stored position order and the only draggable
/// mode. Oldest/newest read insertion time (`added_at`, not position),
/// so manual reorders never move them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlaylistSort {
    #[default]
    Manual,
    NewestFirst,
    OldestFirst,
    Title,
    Artist,
    Album,
    LikedFirst,
}

impl PlaylistSort {
    /// All picks in picker order (matches the request list).
    pub const ALL: [Self; 7] = [
        Self::NewestFirst,
        Self::OldestFirst,
        Self::Title,
        Self::Artist,
        Self::Album,
        Self::LikedFirst,
        Self::Manual,
    ];

    /// Favorites picks: no Liked first (every row is liked); Manual is
    /// its own local hand-made order. Oldest first is its default, the
    /// like order it always showed.
    pub const FAVORITES: [Self; 6] = [
        Self::NewestFirst,
        Self::OldestFirst,
        Self::Title,
        Self::Artist,
        Self::Album,
        Self::Manual,
    ];

    /// Downloaded picks: no Manual (saved order has no hand-made one).
    pub const DOWNLOADED: [Self; 6] = [
        Self::NewestFirst,
        Self::OldestFirst,
        Self::Title,
        Self::Artist,
        Self::Album,
        Self::LikedFirst,
    ];

    /// `self` when Favorites offers it, else its default (Oldest first).
    pub fn for_favorites(self) -> Self {
        if Self::FAVORITES.contains(&self) {
            self
        } else {
            Self::OldestFirst
        }
    }

    /// Picker label (user-facing, stays English like other glue labels).
    pub fn label(self) -> &'static str {
        match self {
            Self::NewestFirst => "Newest first",
            Self::OldestFirst => "Oldest first",
            Self::Title => "Title",
            Self::Artist => "Artist",
            Self::Album => "Album",
            Self::LikedFirst => "Liked first",
            Self::Manual => "Manual",
        }
    }

    /// Stored pref value.
    pub fn stored(self) -> &'static str {
        match self {
            Self::NewestFirst => "newest",
            Self::OldestFirst => "oldest",
            Self::Title => "title",
            Self::Artist => "artist",
            Self::Album => "album",
            Self::LikedFirst => "liked",
            Self::Manual => "manual",
        }
    }

    /// Parse a stored value (unknown falls back to Manual, so prefs never
    /// break the view).
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_lowercase().as_str() {
            "newest" | "newest-first" | "newest first" => Self::NewestFirst,
            "oldest" | "oldest-first" | "oldest first" => Self::OldestFirst,
            "title" => Self::Title,
            "artist" => Self::Artist,
            "album" => Self::Album,
            "liked" | "liked-first" | "liked first" => Self::LikedFirst,
            _ => Self::Manual,
        }
    }
}

/// Which selector menu is open (None = closed): at most one at a time.
/// The open card floats from its button (input-anchored dropdown
/// overlay); dismissal stays top-level (scrim + Esc) like the menus.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectMenu {
    /// Sort picks for this playlist id (detail header).
    Sort(String),
    /// Library page sort pick.
    Library,
    /// Settings language pick.
    Language,
    /// Settings display-font pick.
    FontFamily,
    /// Settings Windows backdrop pick.
    WindowBackdrop,
    /// Settings theme pick, and the Follow system light/dark pair.
    Theme,
    ThemeLight,
    ThemeDark,
    /// Now Playing options (lyrics provider, romaji, translation,
    /// lyrics size).
    NowPlaying,
    /// Settings default translation language pick.
    TranslateLanguage,
    /// Settings quality of downloaded videos.
    DownloadQuality,
}

/// Which sign-in started an import (status wording only). `Sync` is a
/// manual or scheduled refresh (same pipeline, "Sync" wording).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg(feature = "innertube")]
pub enum ImportKind {
    Cookie,
    /// "Sign in with Google": a cookie session from the sign-in window
    /// (no export file, so no cleanup prompt).
    SignIn,
    Library,
    Sync,
}

/// Library-choice dialog armed by a fresh cookie import over an
/// existing local library: the import waits for the user's pick.
/// Counts are captured when it arms (the dialog body names them).
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg(feature = "innertube")]
pub(crate) struct ImportChoicePrompt {
    pub(crate) favorites: usize,
    pub(crate) playlists: usize,
}

/// What a fresh cookie import does with the existing local library.
/// Both drop favorites, dislikes and stale pending pushes (YouTube
/// Music's favorites replace them); they differ on playlists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg(feature = "innertube")]
pub enum ImportChoice {
    /// Delete every local playlist, then import.
    StartFresh,
    /// Keep every playlist: lists still on the account stay synced,
    /// the rest become device-only copies (never pushed, never pruned).
    KeepPlaylists,
}

/// One in-flight playlist fetch for the banner bar: cumulative arrived
/// songs plus the best-effort total (unknown when details disagrees).
#[derive(Debug, Clone, Default)]
#[cfg(feature = "innertube")]
pub(crate) struct PlaylistLive {
    pub(crate) arrived: usize,
    pub(crate) count: Option<usize>,
}

#[cfg(feature = "innertube")]
impl ImportKind {
    /// A fresh sign-in (cookie file or the sign-in window): it saves
    /// the session that marks the app signed in.
    pub(crate) fn signs_in(self) -> bool {
        matches!(self, ImportKind::Cookie | ImportKind::SignIn)
    }

    /// Short source name for failure lines ("Cookie import failed").
    pub(crate) fn label(self) -> &'static str {
        match self {
            ImportKind::Cookie => "Cookie",
            ImportKind::SignIn => "Sign-in",
            ImportKind::Library => "Library",
            ImportKind::Sync => "Sync",
        }
    }
}

/// Base pull payload: the staged import plus the flags sync needs to
/// reconcile safely (see [`StagedImport`]).
#[derive(Debug, Clone, Default)]
#[cfg(feature = "innertube")]
pub(crate) struct BasePull {
    pub(crate) tracks: Vec<Track>,
    pub(crate) liked_ids: Vec<String>,
    pub(crate) disliked_ids: Vec<String>,
    pub(crate) headers: Vec<yutu_core::ServerPlaylist>,
    pub(crate) headers_clean: bool,
    pub(crate) library_ok: bool,
}

/// First import stage: songs + liked + playlist headers, plus the
/// connected backend so per-playlist fetches reuse it (no reconnect per
/// list). Playlists then stream in next, one task each, keeping the
/// window alive with progress instead of freezing on one long future.
/// `headers_clean` is false when header pages failed (sync must not
/// prune then: absence may be a failed page, not a web deletion);
/// `library_ok` is false when the library fetch failed open (sync must
/// not replace likes/dislikes then).
#[derive(Debug, Clone)]
#[cfg(feature = "innertube")]
pub struct StagedImport {
    pub backend: yutu_core::InnertubeBackend,
    pub tracks: Vec<Track>,
    pub liked_ids: Vec<String>,
    pub disliked_ids: Vec<String>,
    pub headers: Vec<yutu_core::ServerPlaylist>,
    pub headers_clean: bool,
    pub library_ok: bool,
}

/// New-playlist dialog tab: a blank playlist, or a copy of a linked one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum NewPlaylistMode {
    #[default]
    Create,
    Import,
}

/// A fetched link import: the source title, its tracks with music
/// videos swapped for their song versions, and how many were swapped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkImport {
    pub title: String,
    pub tracks: Vec<Track>,
    pub swapped: usize,
    /// Rows from another platform with no confident YouTube Music
    /// match (`Artist - Title` labels, source order).
    pub missing: Vec<String>,
    /// The source handed over fewer songs than the playlist has.
    pub limit: Option<yutu_core::playlist_sources::ReadLimit>,
    /// Rows the source handed over (before repeats were dropped).
    pub source_rows: usize,
    /// Source rows dropped as repeats of an earlier row.
    pub repeats: usize,
}

/// Finished import with something to tell (songs not found, a capped
/// source): the dialog shows it after the playlist is created.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ImportSummary {
    pub(crate) title: String,
    /// Rows the source handed over: always `imported + repeats +
    /// missing.len()`, so the numbers on screen add up.
    pub(crate) total: usize,
    pub(crate) imported: usize,
    /// Repeats of a song already in the list (in the source, or two
    /// rows that found the same YouTube Music song).
    pub(crate) repeats: usize,
    pub(crate) missing: Vec<String>,
    pub(crate) limit: Option<yutu_core::playlist_sources::ReadLimit>,
}

/// New-playlist dialog state (`None` on the app hides the dialog).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct NewPlaylistForm {
    pub(crate) mode: NewPlaylistMode,
    pub(crate) title: String,
    pub(crate) description: String,
    pub(crate) privacy: PlaylistPrivacy,
    /// Import mode: a pasted playlist link (YouTube Music, Spotify,
    /// Apple Music, Deezer) or a picked CSV / text export path.
    pub(crate) link: String,
    /// Import fetch in flight (CTA shows progress, inputs stay).
    pub(crate) busy: bool,
    /// Song-version search progress (`done`, `total` videos) while busy.
    pub(crate) progress: Option<(usize, usize)>,
    /// Inline failure (bad link, fetch error), cleared on edit.
    pub(crate) error: Option<String>,
    /// Import done with notes to show (replaces the form until closed).
    pub(crate) summary: Option<ImportSummary>,
    /// Save-queue dialog (queue panel "Save as playlist"): Create
    /// only (no Import tab), the playlist starts with `seed`.
    pub(crate) saving_queue: bool,
    /// Save-queue dialog: the manual queue's songs, in order.
    pub(crate) seed: Vec<Track>,
    /// Save-queue dialog: the autoplay tail, saved after the queue
    /// while `include_autoplay` is on.
    pub(crate) seed_autoplay: Vec<Track>,
    pub(crate) include_autoplay: bool,
}

impl NewPlaylistForm {
    /// Songs a queue save keeps: the queue, then the autoplay tail when
    /// included, repeats dropped.
    pub(crate) fn seed_tracks(&self) -> Vec<Track> {
        let tail: &[Track] = if self.include_autoplay {
            &self.seed_autoplay
        } else {
            &[]
        };
        let mut seen = std::collections::HashSet::new();
        self.seed
            .iter()
            .chain(tail)
            .filter(|t| seen.insert(t.id.as_str()))
            .cloned()
            .collect()
    }
}

/// What a home album card action does once the album's real
/// tracklist is known (Play replaces the queue, Queue appends).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlbumIntent {
    Play,
    Shuffle,
    Queue,
}

/// A home album action waiting on its live tracklist fetch: runs on
/// arrival (or with the cached songs when the fetch fails).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PendingAlbum {
    /// Synthetic album route (`album_route(album, artist)`).
    pub(crate) route: String,
    pub(crate) album: String,
    pub(crate) artist: String,
    pub(crate) intent: AlbumIntent,
}

/// Album menu action. Every entry shows the moment the menu opens;
/// one pressed before the tracklist (or the album's browse id, for
/// Copy link) is known waits for it (see [`PendingMenu`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AlbumMenuAction {
    Play,
    Shuffle,
    Queue,
    Radio,
    CopyLink,
    /// Save every song on this device.
    Download,
    /// Flyout press: add the whole album to this playlist (the menu
    /// stays open for more adds).
    AddToPlaylist(String),
}

/// Playlist menu action for the entries that work on any playlist
/// (own or public): same instant-menu rule as albums, a public list
/// whose songs are not fetched yet waits for them (see [`PendingMenu`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaylistMenuAction {
    /// Insert every song right after the one playing.
    Next,
    /// Append every song to the queue.
    Queue,
    /// Save every song on this device.
    Download,
    /// Add every song to this playlist (Add to playlist dialog: the
    /// dialog stays open for more adds).
    AddToPlaylist(String),
}

/// Artist menu action, same instant-menu rule: songs (Shuffle, Start
/// mix) or the page's feedback token (Don't recommend) are waited for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArtistMenuAction {
    Shuffle,
    Radio,
    Recs,
}

/// A menu action waiting on the fetch it needs: runs when that fetch
/// settles (landed or failed), never waits twice. Offline builds
/// fetch no artist data, so nothing waits on an artist there.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(feature = "innertube"), allow(dead_code))]
pub(crate) enum PendingMenu {
    Album {
        route: String,
        action: AlbumMenuAction,
    },
    Artist {
        id: String,
        action: ArtistMenuAction,
    },
    Playlist {
        id: String,
        action: PlaylistMenuAction,
    },
}

/// Collection menu target: which search album/artist hit,
/// community playlist, or home recommended-album group the open menu
/// belongs to (track menus and user playlist menus keep their own
/// id-keyed state).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CollectionMenu {
    Album(String),
    Artist(String),
    Playlist(String),
    HomeAlbum { album: String, artist: String },
}

#[derive(Debug, Clone)]
pub enum Message {
    /// Command from the opt-in control socket (`control.rs`).
    Control(ControlCall),
    /// Cast picker and session (`cast.rs`).
    #[cfg(feature = "cast")]
    Cast(crate::cast::CastMsg),
    /// Now Playing's Song / Video switch and video windows
    /// (`video_view.rs`).
    Video(crate::video_view::VideoMsg),
    /// Recognize song dialog and runs (`recognize.rs`).
    #[cfg(feature = "recognize")]
    Recognize(crate::recognize::RecognizeMsg),
    /// Song / album / artist info dialog (`info.rs`).
    Info(crate::info::InfoMsg),
    /// Now Playing tabs (Up next, Lyrics, Comments, Related) and their menu.
    NpTabs(crate::np_tabs::NpTabsMsg),
    /// Lyrics translation switch, language and jobs (`lyrics_translate.rs`).
    Translate(crate::lyrics_translate::TranslateMsg),
    /// Header account button and its menu (`account.rs`).
    Account(crate::account::AccountMsg),
    /// The connection check answered: whether YouTube was reached.
    ConnectionProbed(bool),
    /// A key press no widget took (`keybinds.rs` resolves it).
    /// Key, the same key with Shift applied, modifiers.
    Key(
        iced::keyboard::Key,
        iced::keyboard::Key,
        iced::keyboard::Modifiers,
    ),
    /// Keyboard shortcuts section of Settings (`keybinds.rs`).
    Keybinds(crate::keybinds::KeybindMsg),
    /// Settings dialog (`settings.rs`).
    Settings(crate::settings::SettingsMsg),
    /// Add to playlist dialog (`save_to_playlist.rs`).
    Save(crate::save_to_playlist::SaveMsg),
    Navigate(Route),
    /// Open a URL in the system browser (About page links).
    OpenUrl(String),
    /// Context menu "Copy link": put this YouTube Music link on the
    /// system clipboard and close the menu.
    CopyLink(String),
    /// Explicit no-op (non-dismissing modal scrims eat clicks with
    /// this instead of a dismiss message).
    NoOp,
    /// Manual self-update probe (About section button).
    CheckForUpdates,
    /// Self-update probe done (startup or manual): newer releases
    /// surface, up-to-date stays silent unless manually requested.
    UpdateCheckCompleted {
        result: Result<UpdateInfo, String>,
    },
    /// Start the update download for an available release (modal or
    /// settings "Update and restart" button).
    UpdateAndRestart,
    /// Skip this version forever (modal): persisted, so the auto-modal
    /// never shows it again (manual checks still report it).
    UpdateOmitVersion,
    /// Dismiss the update modal for this session (actions, scrim, Esc):
    /// the settings row keeps offering the update.
    UpdateLater,
    /// One download chunk landed (modal progress bar; stale
    /// generations from a dismissed modal drop).
    UpdateProgress {
        gen: u64,
        downloaded: u64,
        total: Option<u64>,
    },
    /// The release artifact finished downloading (stale generations
    /// drop): verify + install runs next.
    UpdateDownloaded {
        gen: u64,
        result: Result<DownloadedAsset, String>,
    },
    /// The install step finished: success relaunches the app (the
    /// Windows installer relaunches it instead), failure reports
    /// honestly with the old binary untouched.
    UpdateInstalled {
        result: Result<Relaunch, String>,
    },
    SearchChanged(String),
    Search,
    PlayTrack(usize),
    Pause,
    TogglePause,
    EnqueueTrack(String),
    /// Append to the end of the queue without touching playback.
    QueueTrack(String),
    Stop,
    Next,
    Prev,
    Like(String),
    /// Dislike ("don't recommend"): toggles `like/dislike` server-side.
    Dislike(String),
    SetVolume(f32),
    /// The player bar's volume card opened (true) or closed (false).
    VolumePopupOpen(bool),
    ToggleMute,
    QueueClear,
    OpenArtist(String),
    OpenAlbum(String),
    OpenPlaylist(String),
    OpenLyrics(String),
    /// Step the lyrics provider (`+1` next, `-1` previous): the drawer
    /// and lyrics page `< >` stepper. Pins the viewed track to that
    /// provider (no automatic pick) and tops up missing fetches.
    CycleLyricsProvider(i8),
    /// Romaji under Japanese lyrics on/off (Settings toggle, lyrics
    /// stepper quick toggle, `ctl lyrics romaji`).
    SetLyricsRomaji(bool),
    /// Report plays to YouTube Music on/off (Sync toggle,
    /// `ctl report-plays`).
    SetReportPlays(bool),
    /// Hide explicit songs on/off (Settings toggle, `ctl hide-explicit`).
    SetHideExplicit(bool),
    /// Songs saved on this device (`downloads.rs`).
    Downloads(crate::DownloadMsg),
    /// Library page (`library_page.rs`).
    Library(crate::LibraryMsg),
    /// Discord Rich Presence on/off (Settings toggle, `ctl discord`).
    SetDiscordPresence(bool),
    /// Logarithmic volume slider on/off (Settings toggle,
    /// `ctl log-volume`).
    SetLogVolume(bool),
    /// Autoplay on/off (queue panel switch, `ctl autoplay`).
    SetAutoplay(bool),
    /// A play report finished (logged only).
    PlayReported {
        id: String,
        result: Result<(), String>,
    },
    /// Romanize job finished (romaji per queued line, or failure text).
    #[cfg(feature = "romaji")]
    RomajiReady(Result<RomajiBatch, String>),
    StartRadio(String),
    PlayAll,
    CreatePlaylist(String),
    /// Playlist menu "Export to CSV": asks where to save, then writes
    /// the songs in their on-screen order.
    ExportPlaylist(String),
    /// Export finished: the saved path, `None` when the save dialog was
    /// cancelled, or the write error.
    PlaylistExported {
        title: String,
        result: Result<Option<String>, String>,
    },
    /// Library "New playlist" button: opens the create/import dialog.
    OpenNewPlaylist,
    /// Queue panel "Save as playlist": opens the create dialog seeded
    /// with the queue and autoplay songs, titled after "Playing from".
    OpenSaveQueue,
    /// Create a playlist from the queue and autoplay songs right away
    /// (`ctl save-queue <title>`).
    SaveQueueAsPlaylist(String),
    /// Save-queue dialog "Include autoplay" toggle.
    SaveQueueIncludeAutoplay(bool),
    /// Scrim/Esc/Cancel: closes the dialog (an import in flight is
    /// dropped when it lands).
    CloseNewPlaylist,
    NewPlaylistModeChanged(NewPlaylistMode),
    NewPlaylistTitleChanged(String),
    NewPlaylistDescriptionChanged(String),
    NewPlaylistPrivacyChanged(PlaylistPrivacy),
    NewPlaylistLinkChanged(String),
    /// Dialog CTA: create (Create mode) or fetch the linked playlist
    /// (Import mode, lands in [`Message::PlaylistImportFetched`]).
    SubmitNewPlaylist,
    /// Linked playlist fetched for an import (videos already swapped
    /// for their song versions). `generation` drops arrivals from a
    /// closed or resubmitted dialog.
    PlaylistImportFetched {
        generation: u64,
        /// Platform name for logs and messages ("Spotify", ...).
        platform: String,
        result: Result<LinkImport, String>,
    },
    /// Import tab "Choose CSV file": opens the system file picker.
    PickImportFile,
    /// File picker result (`None` = cancelled): fills the link field.
    ImportFilePicked(Option<String>),
    /// Song-version search progress for a running link import: `done`
    /// of `total` videos searched (same generation rule).
    PlaylistImportProgress {
        generation: u64,
        done: usize,
        total: usize,
    },
    AddToPlaylist {
        playlist_id: String,
        track_id: String,
    },
    RemoveFromPlaylist {
        playlist_id: String,
        track_id: String,
    },
    /// Remove one copy of a song a playlist holds more than once (the
    /// row the menu was opened from): `occurrence` counts the song's
    /// copies in stored order. A single copy is a plain remove.
    RemovePlaylistEntry {
        playlist_id: String,
        track_id: String,
        occurrence: usize,
    },
    /// Song menu opened from a playlist page row: `index` is the row in
    /// the displayed order, so the menu knows which copy it is for.
    OpenPlaylistEntryMenu {
        playlist_id: String,
        index: usize,
        track_id: String,
    },
    /// Add every song of an album (displayed tracklist order) to a
    /// playlist, skipping songs already in it (Add to playlist dialog).
    AddAlbumToPlaylist {
        playlist_id: String,
        album_id: String,
    },
    /// Append an album to the queue (album menu): never hijacks
    /// playback, like Add to queue everywhere else.
    QueueAlbum(String),
    /// Delete the playlist, from its confirm dialog (the menu row only
    /// arms the dialog via [`Message::RequestDeletePlaylist`]).
    DeletePlaylist(String),
    /// Arm the playlist-delete confirm dialog (menu row).
    RequestDeletePlaylist(String),
    /// Dismiss the playlist-delete confirm (scrim/Esc/keep: safe default).
    CancelDeletePlaylist,
    /// Arm the playlist-rename dialog (menu row): the dialog edits
    /// `rename_playlist_name`, prefilled with the current title.
    RequestRenamePlaylist(String),
    /// Rename dialog input (one keystroke at a time).
    RenamePlaylistNameChanged(String),
    /// Dismiss the playlist-rename dialog (scrim/Esc: safe default).
    CancelRenamePlaylist,
    /// Confirm a playlist rename from the dialog (title carried
    /// explicitly like [`Message::CreatePlaylist`]).
    RenamePlaylist {
        playlist_id: String,
        title: String,
    },
    SelectEqPreset(String),
    SetEqBand(usize, f32),
    /// EQ preamp in dB (classic equalizer, Settings, `ctl eq preamp`).
    SetEqPreamp(f32),
    EqToggled(bool),
    VolumeLevelingToggled(bool),
    /// Karaoke on/off (Now Playing menu, `ctl karaoke`).
    KaraokeToggled(bool),
    /// Karaoke vocals level `0.0..=1.0` (1 = as mixed), applied live.
    SetKaraokeVocals(f32),
    /// The Now Playing menu's Vocals page (its slider) in or out.
    KaraokeShowVocals(bool),
    /// Settings: run karaoke on the CPU (`false` tries the GPU again).
    KaraokeCpuToggled(bool),
    /// Now Playing menu: lower only the lead vocal (`false`: all vocals).
    KaraokeLeadToggled(bool),
    /// Karaoke engine download progress (stale generations drop).
    KaraokeDownloadProgress {
        gen: u64,
        done: u64,
        total: u64,
    },
    /// The karaoke engine files are installed (or failed to).
    KaraokeFilesReady {
        gen: u64,
        result: Result<yutu_core::karaoke_assets::KaraokeFiles, String>,
    },
    SeekPreview(f32),
    SeekRelease,
    ScrobbleToggled(bool),
    ScrobbleLbTokenChanged(String),
    ScrobbleSubmitted {
        target: String,
        result: Result<(), String>,
    },
    /// ListenBrainz "now playing" sent; carries the recording's
    /// `recording_msid` when ListenBrainz returned one.
    ListenBrainzNowPlaying {
        track_id: String,
        result: Result<Option<String>, String>,
    },
    /// ListenBrainz love/hate sent (`Ok(false)`: no matching recording).
    ListenBrainzFeedback {
        track_id: String,
        score: i8,
        result: Result<bool, String>,
    },
    PlayWeeklyMix,
    PlayForgotten,
    /// Quick picks shelf: queue the heavy-rotation head.
    PlayQuickPicks,
    /// Recommended-album card: queue that album's tracks in order.
    PlayHomeAlbum {
        album: String,
        artist: String,
    },
    /// Recommended-album card right-click menu.
    OpenHomeAlbumMenu {
        album: String,
        artist: String,
    },
    /// Recommended-album menu: append that album's tracks to the queue.
    QueueHomeAlbum {
        album: String,
        artist: String,
    },
    /// Recommended-album menu: shuffle-play that album's tracks.
    ShuffleHomeAlbum {
        album: String,
        artist: String,
    },
    SearchCompleted {
        query: String,
        result: Result<Box<SearchBundle>, String>,
    },
    /// YouTube Music mix (watch radio `RDAMVM<seed>`) arrived. `gen`
    /// pins it to the request: a reply for a superseded mix, or after
    /// the queue was replaced meanwhile, is dropped.
    MixReady {
        gen: u64,
        seed: String,
        result: Result<Vec<Track>, String>,
    },
    QueueJump(usize),
    ToggleShuffle,
    CycleRepeat,
    Tick(std::time::Instant),
    /// Frame redraw tick (drives the debug FPS meter only; the
    /// subscription exists solely with `debug-panel`).
    Frame(std::time::Instant),
    SeekTo(f32),
    /// Exact-ms seek (lyric verse clicks; no f32 truncation).
    SeekToMs(u64),
    NavBack,
    NavForward,
    /// Fetch the page on screen again (header reload button).
    ReloadPage,
    SetSearchFilter(SearchFilter),
    SuggestCompleted {
        gen: u64,
        result: Result<Vec<yutu_core::Suggestion>, String>,
    },
    /// Trash button on a search-history row: drop it from the popup
    /// and from the account's history.
    RemoveSearchHistory(String),
    /// The account's answer to a history removal (a failure only
    /// surfaces a status line; the row stays gone locally).
    SearchHistoryRemoved {
        text: String,
        result: Result<(), String>,
    },
    /// Click-to-play: replace the queue with this track + autoplay tail.
    PlayNow(String),
    AutoplayReady {
        seed: String,
        result: Result<Vec<Track>, String>,
    },
    /// Insert after the current item (context menu: play next).
    PlayNext(String),
    /// Play an autoplay-tail item now (it joins the manual queue).
    PlayAutoplay(usize),
    /// Play-all with shuffle turned on first (hero shuffle buttons).
    PlayAllShuffled,
    /// Play one playlist from the clicked row: the whole playlist
    /// replaces the queue and playback starts at the clicked song
    /// (earlier songs sit behind it). The clicked id anchors the start
    /// (ordered-view inserts between render and click must not shift
    /// it); the index is the fallback when the id left the list.
    PlayPlaylistAt {
        playlist_id: String,
        index: usize,
        track_id: String,
    },
    /// Shuffle-play one search hero artist (known catalog tracks).
    PlayArtistShuffled(String),
    /// Shuffle-play one search hero album (known catalog tracks).
    PlayAlbumShuffled(String),
    /// Open one search-result playlist on its own page (tracks fetch
    /// live on open).
    OpenSearchPlaylist(String),
    /// Search-result playlist page tracks arrived (or failed).
    RemotePlaylistLoaded {
        id: String,
        result: Result<Vec<Track>, String>,
    },
    /// Play a search-result playlist page from the clicked row (same
    /// whole-playlist rule as `PlayPlaylistAt`).
    PlayRemotePlaylistAt {
        playlist_id: String,
        index: usize,
        track_id: String,
    },
    /// Play one search-result playlist now (tracks fetch live first).
    PlaySearchPlaylist(String),
    /// Shuffle-play one search-result playlist (tracks fetch live first).
    PlaySearchPlaylistShuffled(String),
    /// A search-result playlist arrived (or failed): queues on success,
    /// honest status on failure.
    SearchPlaylistReady {
        id: String,
        label: String,
        shuffle: bool,
        result: Result<Vec<Track>, String>,
    },
    /// Remove one occurrence from the manual queue (menu / hover remove).
    RemoveFromQueue(String),
    /// Remove the manual-queue row at this index (row ×, classic Rem):
    /// the exact row clicked, even when the song is queued twice.
    RemoveQueueAt(usize),
    /// Drop an autoplay-tail item by index.
    RemoveAutoplay(usize),
    /// Move one queued song (menu, `ctl move-to-autoplay`) to the top
    /// of the autoplay list. Never the song playing.
    MoveToAutoplay(String),
    /// Row-leave: clears the hover only when it still names this row.
    /// Iced publishes enter/exit in tree order per event, so a fast
    /// multi-row jump emits enter(new) before exit(old): a blind clear
    /// would wipe the fresh hover and leave the cursor on a dead row.
    QueueExit(usize),
    /// History-page hover tracking (per-row index: repeat plays share
    /// a track id, so id-keyed hover would light them all up at once).
    HistoryHover(Option<usize>),
    /// History row-leave (same enter-before-exit ordering; see
    /// [`Message::QueueExit`]).
    HistoryExit(usize),
    /// Scope-keyed row hover (full-row highlight on non-index lists):
    /// the payload is [`AppState::track_hover_key`] (`scope:id`), so
    /// the same track id in two visible lists (Quick picks +
    /// More-from, Discovery shelves, search + detail) highlights only
    /// under the cursor.
    TrackHover(Option<String>),
    /// Track row-leave (same enter-before-exit ordering as
    /// [`Message::QueueExit`]). Carries the same scoped key the row
    /// entered with, so leaving one instance never clears another.
    TrackExit(String),
    /// Sidebar playlist hover (reveals the row play button).
    PlaylistHover(Option<String>),
    /// Sidebar playlist row-leave (same enter-before-exit ordering;
    /// see [`Message::QueueExit`]).
    PlaylistExit(String),
    /// Autoplay hover tracking (reveals the row remove).
    AutoHover(Option<usize>),
    /// Autoplay row-leave (same enter-before-exit ordering; see
    /// [`Message::QueueExit`]).
    AutoExit(usize),
    /// Autoplay insertion slot hovered during an autoplay drag.
    AutoDragSlot(usize),
    /// The cursor is over an autoplay row's own buttons (remove, heart,
    /// `⋮`): a press there never arms a drag.
    AutoActionsHover(Option<usize>),
    /// Search collection hover (reveals the row highlight + menu).
    AlbumHover(Option<String>),
    ArtistHover(Option<String>),
    SearchPlaylistHover(Option<String>),
    /// Search collection row-leaves (same enter-before-exit ordering;
    /// see [`Message::QueueExit`]).
    AlbumExit(String),
    ArtistExit(String),
    SearchPlaylistExit(String),
    /// Right-panel drag reorder (row press, slot hover, release anywhere).
    DragStart(usize),
    /// Global left press: arms a drag when the cursor is over a queue
    /// row (inner buttons swallow the row area press, so the row alone
    /// cannot arm from text/art; this covers the whole row).
    GlobalPress,
    /// Insertion-slot hover while dragging (0..=len, edges included).
    DragSlot(usize),
    /// Manual playlist reorder (own playlists, Manual sort only): grip
    /// press arms, slot hover goes live, release commits. Scoped by
    /// playlist id so stale drags never commit after navigation.
    PlDragStart {
        playlist_id: String,
        index: usize,
    },
    PlDragSlot(usize),
    PlDragEnd,
    /// Playlist detail row hover (index into the ordered view): highlight
    /// plus manual-drag arming.
    PlRowHover(usize),
    PlRowExit(usize),
    /// Cursor over a playlist row action button (heart or ellipsis):
    /// presses there must never arm a manual drag.
    PlActionHover(Option<usize>),
    /// Action-button leave: clears only when it still names this row,
    /// so a fast jump onto another row's action never disarms it (a
    /// press there must delete, never start a drag).
    PlActionExit(usize),
    /// Own-playlist sort pick (PlaylistDetail header picker).
    PlaylistSortSelected {
        playlist_id: String,
        sort: PlaylistSort,
    },
    /// Animation frame (sidebar widths + drawer slide converge).
    Animate,
    /// Bottom drawer open/close.
    ToggleDrawer,
    /// Now Playing fullscreen on/off (opens the drawer when needed).
    ToggleNpFullscreen,
    /// Open the picture-in-picture mini player (focus it when open).
    OpenMiniPlayer,
    /// Player bar button: open the mini player, or close it if open.
    ToggleMiniPlayer,
    /// Close the mini player window (playback continues).
    MiniClose,
    /// macOS: the app gave up activation, now close the mini window.
    MiniCloseYielded(iced::window::Id),
    /// Close the mini player and bring the main window forward.
    MiniRestore,
    /// Grow/shrink the mini player's lyrics ticker.
    MiniToggleLyrics,
    /// Pointer entered/left the mini window (shows its Open/Close chips).
    MiniHover(bool),
    /// Press on the mini player's art/title: move the window.
    MiniDrag,
    /// The mini window moved (or its position was read back): remember
    /// it for the next open.
    MiniMoved(iced::Point),
    /// The main window moved (or its position was read at boot).
    MainMoved(iced::Point),
    /// A window closed (the main one quits the app).
    WindowClosed(iced::window::Id),
    /// Whether the main window was maximized when the mini player
    /// closed it (it reopens the same way).
    MainMaximized(bool),
    /// Bring the main window back (reopen it when the mini player
    /// closed it): a second launch, MPRIS Raise, `ctl show`.
    ShowMainWindow,
    /// macOS (no title bar): a press on the window's blank top strips
    /// or the header's empty space moves the main window.
    DragMainWindow,
    /// macOS: a double-click there zooms the main window, like a
    /// title bar.
    ZoomMainWindow,
    /// Drawer lyrics scroll offset (sticky header past 200px), the
    /// viewport height it was measured in and the content height
    /// (0 = unknown, for both).
    DrawerScrolled(f32, f32, f32),
    /// "Back to autoscroll": re-engage lyrics follow after a manual
    /// scroll and glide back to the current verse.
    LyricsResumeFollow,
    /// Live layout of the followed lyric row (see [`LyricRowProbe`]):
    /// replaces the estimated follow target with the exact center.
    LyricRowMeasured(LyricRowGeom),
    /// A scrollable moved: lights its scrollbar fade, which the ticker
    /// eases out after idle (the key matches a `scroll_hint` entry), and
    /// carries the y offset so art fetches follow the viewport.
    Scrolled(&'static str, f32),
    /// A drag-target scrollable (queue list, page body) moved or changed
    /// size: records its geometry for the drag edge auto-scroll, then
    /// handles the offset like [`Message::Scrolled`].
    ScrolledView(&'static str, ScrollView),
    /// A sideways strip moved or changed size; `fade` is its scrollbar
    /// fade key.
    StripScrolled {
        id: String,
        fade: &'static str,
        pos: crate::strips::StripPos,
    },
    /// Arrow button of a strip: one page along.
    StripPage {
        id: String,
        next: bool,
    },
    DragEnd,
    /// Right-panel row hover: highlight + drag-target tracking.
    PanelHover(usize),
    /// Remove-button hover (presses there never arm a drag).
    RemoveHover(Option<usize>),
    /// Remove-button leave: clears only when it still names this row,
    /// so a fast jump onto another row's remove never disarms it (a
    /// press there must delete, never start a drag).
    RemoveExit(usize),
    /// Context menu open/close: right-click (per-row `mouse_area`) or the
    /// per-row `…` button opens it at the last cursor position.
    OpenContext(String),
    CloseContext,
    /// Dismiss the search popup only (scrim outside the input).
    CloseSuggest,
    /// Lookup for a pasted song link / video id came back (`gen` drops
    /// answers for an older query).
    LinkResolved {
        gen: u64,
        id: String,
        tracks: Vec<Track>,
    },
    /// The `@name` typing debounce ran out (stale `gen` drops it).
    LinkDebounced {
        gen: u64,
    },
    /// Lookup for a pasted album / artist / playlist link came back.
    LinkCollectionResolved {
        gen: u64,
        landed: LinkLanded,
    },
    /// Clear every row hover (scrims swallow hovers so nothing behind
    /// a popup or menu highlights).
    ClearHovers,
    /// Playlist context menu open/close (sidebar rows, detail header).
    OpenPlaylistMenu(String),
    /// Sort menu open for this playlist id (detail header sort button):
    /// same frozen anchor as the other menus, picks send
    /// [`PlaylistSortSelected`](Message::PlaylistSortSelected).
    /// The open card floats from the button itself (input-anchored
    /// dropdown overlay), never from the cursor.
    OpenSelectMenu(SelectMenu),
    /// Search collection menu open (album/artist/community-playlist
    /// rows): right-click or the hover `…` button, same frozen anchor
    /// as the track and playlist menus.
    OpenAlbumMenu(String),
    OpenArtistMenu(String),
    /// Album menu entry (album route or browse id); see
    /// [`AlbumMenuAction`].
    AlbumMenu {
        album_id: String,
        action: AlbumMenuAction,
    },
    /// Artist menu entry (artist route or channel id); see
    /// [`ArtistMenuAction`].
    ArtistMenu {
        id: String,
        action: ArtistMenuAction,
    },
    /// Artist header Subscribe button (channel id): flips the shown
    /// state at once, the server call reverts it on failure.
    ToggleArtistSubscribe(String),
    /// Server answer for [`Message::ToggleArtistSubscribe`].
    ArtistSubscribeSynced {
        channel_id: String,
        subscribed: bool,
        result: Result<(), String>,
    },
    /// Artist menu "Don't recommend" / "Recommend again" (channel id):
    /// sends the page's hide/unhide feedback token, same revert rule.
    ToggleArtistRecs(String),
    /// Server answer for [`Message::ToggleArtistRecs`].
    ArtistRecsSynced {
        channel_id: String,
        hidden: bool,
        result: Result<(), String>,
    },
    OpenSearchPlaylistMenu(String),
    /// Playlist menu entry that works on any playlist (own or public).
    PlaylistMenu {
        id: String,
        action: PlaylistMenuAction,
    },
    /// Play a playlist from the top (clears the queue first).
    PlayPlaylist(String),
    /// Append a whole playlist to the queue (never interrupts).
    QueuePlaylist(String),
    /// Shuffle a playlist then play from the top.
    ShufflePlaylist(String),
    /// Play an artist page list from the clicked song on (clicked song
    /// plus the suffix behind it, like playlists). The clicked id
    /// anchors the suffix: catalog inserts between render and click
    /// must never shift the head to a different song. Index is the
    /// fallback when the id left the list.
    PlayArtistAt {
        artist_id: String,
        index: usize,
        track_id: String,
    },
    /// Play an album tracklist from the clicked song on (same
    /// suffix rule as playlists).
    PlayAlbumAt {
        album_id: String,
        index: usize,
        track_id: String,
    },
    CursorMoved(iced::Point),
    /// The pointer left the main window or the window lost focus:
    /// hover-expanded rails collapse (no motion event would ever
    /// tell them the cursor is gone).
    HoverLost,
    /// Main window gained (true) or lost focus: theme reload on gain,
    /// hover loss on loss, and the Home glow pauses while unfocused.
    MainFocus(bool),
    /// One Home glow lava lamp frame (`home_backdrop.rs`).
    LavaTick,
    /// Live song visualizer frame (cards, album row).
    LiveVisTick(std::time::Instant),
    /// Swap the image sweep pixel (`image_sweep.rs`).
    ImageSweep,
    WindowResized(iced::Size),
    /// Context menu: jump to this track's album/artist detail.
    OpenTrackAlbum(String),
    OpenTrackArtist(String),
    ToggleSidebarPin,
    /// Narrow-mode header buttons: open/close the library or queue
    /// drawer (opening one closes the other).
    ToggleLibraryDrawer,
    ToggleQueueDrawer,
    /// Scrim click / Esc / navigation: close any open drawer.
    CloseDrawers,
    ToggleRightPin,
    /// Animation master toggle (Settings).
    AnimationsToggled(bool),
    /// Animation duration in ms 20..=400 (Settings slider).
    AnimMsChanged(f32),
    /// Display font pick (Settings Appearance): persisted, takes
    /// effect on relaunch (the renderer font is fixed at startup).
    FontFamilyChanged(FontFamily),
    /// Windows backdrop pick (Settings Appearance, `ctl theme
    /// backdrop`): persisted, applies instantly.
    WindowBackdropSelected(yutu_core::backdrop::WindowBackdrop),
    /// DWM's answer for the main window: whether the backdrop asked
    /// for is live (false when off or refused).
    BackdropApplied(yutu_core::backdrop::WindowBackdrop, bool),
    /// Theme pick (Settings Appearance, `ctl theme set`): a theme id
    /// or `system`; persisted, applies instantly.
    ThemeSelected(String),
    /// Follow-system pair picks (shown while the pick is `system`).
    ThemeLightSelected(String),
    ThemeDarkSelected(String),
    /// The OS light/dark mode (startup query + change events).
    SystemThemeChanged(iced::theme::Mode),
    /// Re-read the user themes folder (button, `ctl theme reload`,
    /// main window focus).
    ReloadThemes,
    /// Open the user themes folder in the file manager.
    OpenThemesFolder,
    /// Pick a theme file to import (system file picker).
    ImportThemeBrowse,
    /// The picked theme file (`None` when cancelled).
    ThemeImportPicked(Option<std::path::PathBuf>),
    /// A classic (Winamp skin) mini player button, released over itself.
    ClassicButton(crate::classic::ClassicButton),
    /// Step the classic window's title marquee.
    ClassicMarqueeTick,
    /// Word clock for word-timed lyrics on screen (see `karaoke.rs`).
    KaraokeTick(std::time::Instant),
    /// Read the band levels for the classic skin spectrum analyzer.
    ClassicVisTick,
    /// Classic window scale (`ctl theme size`, clutter bar D).
    SkinScaleSelected(f32),
    /// Classic window corner drag: live scale, then its end.
    ClassicResizeTo(f32),
    ClassicResizeEnd,
    /// Classic window corner drag handed to the compositor (Hyprland).
    ClassicResizeNative,
    /// The mini window's size changed (compositor resize).
    MiniResized(iced::Size),
    /// Accent from album art toggle (Settings Appearance).
    AccentFromArtToggled(bool),
    /// Accent read from a cover (`None`: art too gray or unreadable).
    ArtAccentReady {
        url: String,
        accent: Option<yutu_core::theme::Rgba>,
    },
    /// UI scale 0.8..=1.5 (Settings Appearance slider): persisted,
    /// applies instantly through the application scale factor.
    UiScaleChanged(f32),
    /// UI language (Settings Language picker): persisted, applies
    /// instantly (views read it every frame).
    LanguageChanged(Language),
    /// Installed font families arrived (async startup scan for the
    /// Settings picker; the window never waits for it).
    SystemFontsLoaded(Vec<String>),
    /// One-click restart for a pending font pick (Appearance shows
    /// the button only while the pick differs from the live font).
    RelaunchNow,
    /// One page of the YouTube Music home feed arrived (`more`: a
    /// continuation page; `gen` drops answers of older requests).
    HomeFeedLoaded {
        gen: u64,
        more: bool,
        result: Result<yutu_core::HomePage, String>,
    },
    /// An Explore page arrived (`gen` drops answers of older requests).
    ExploreLoaded {
        gen: u64,
        target: yutu_core::ExploreTarget,
        result: Result<yutu_core::ExplorePage, String>,
    },
    /// Pick a home mood chip by its params (the selected one again, or
    /// `None`, goes back to the plain feed).
    HomeChip(Option<String>),
    /// Fetch the home feed again now.
    ReloadHome,
    /// Play every song of a home song shelf (by shelf index).
    PlayHomeShelf(usize),
    /// Every shelf of an artist page arrived (raw browse).
    ArtistPageLoaded {
        channel_id: String,
        result: Result<yutu_core::ArtistPage, String>,
    },
    /// A shelf's "More" grid (full discography) arrived.
    ArtistGridLoaded {
        key: String,
        result: Result<Vec<yutu_core::ShelfItem>, String>,
    },
    /// Shelf "More": the grid page (discography) or the playlist page
    /// (Videos), by shelf index on the channel's cached page.
    OpenArtistShelfMore {
        channel: String,
        shelf: usize,
    },
    /// Shelf video card: left click plays it (fresh queue, like any
    /// title click), right click opens the track menu.
    ShelfVideo {
        track: Track,
        menu: bool,
    },
    /// Live artist top songs arrived (server rank with play counts).
    ArtistTopLoaded {
        channel_id: String,
        result: Result<Vec<Track>, String>,
    },
    /// Full ranked shelf arrived (raw browse): replaces the head when
    /// the page is expanded.
    ArtistFullLoaded {
        channel_id: String,
        result: Result<yutu_core::ArtistSongList, String>,
    },
    /// Live album tracklist arrived (`track_no` order with counts).
    AlbumLiveLoaded {
        album_id: String,
        result: Result<Vec<Track>, String>,
    },
    /// Bare artist name resolved to a channel id (scoped search);
    /// chains into the top-songs fetch.
    ArtistChannelResolved {
        route_id: String,
        name: String,
        result: Result<String, String>,
    },
    /// Bare album title resolved to a browse id (scoped search);
    /// chains into the tracklist fetch.
    AlbumBrowseResolved {
        route_id: String,
        title: String,
        result: Result<String, String>,
    },
    /// Artist page "Show more": open the full server-ranked top songs
    /// on their own page (artist route id), fetching the shelf once.
    OpenArtistSongs(String),
    HistoryFilterChanged(String),
    /// Playlist detail search text (filters rows only; a click still
    /// queues the whole playlist from that song on).
    PlaylistFilterChanged(String),
    /// Focus probe answers (top search / playlist search): drive the
    /// collapsed vs expanded field width.
    SearchFocused(bool),
    /// A click, Tab or Esc may have moved focus: re-read it.
    FocusProbe,
    /// The `/` key: focus the top search field (query selected) and
    /// stay on the current page.
    FocusSearch,
    /// Focus the open page's own search (playlist, history), else the
    /// top search (`Ctrl+F`).
    FocusPageSearch,
    PlaylistSearchFocused(bool),
    /// History page: render the next window of older plays.
    HistoryMore,
    /// Open the "Sign in with Google" window (Settings button, `ctl
    /// sign-in`). Ignored while signed in or while a sign-in or an
    /// import is already running.
    #[cfg(feature = "innertube")]
    SignInWithGoogle,
    /// The sign-in window closed: signed in, cancelled or failed.
    #[cfg(feature = "innertube")]
    SignInWindowClosed(yutu_core::sign_in_window::Outcome),
    /// A cookie refresh finished: `Some` carries the session with
    /// Google's replaced cookies (redacted `Debug`), `None` means
    /// nothing changed. `gen` drops answers from before a sign-out or
    /// a new sign-in.
    #[cfg(feature = "innertube")]
    CookieRefreshed {
        gen: u64,
        result: Result<Option<yutu_core::CookieAuth>, yutu_core::cookie_refresh::RefreshError>,
    },
    /// First import stage done (songs + liked + playlist headers).
    #[cfg(feature = "innertube")]
    ImportStageReady {
        kind: ImportKind,
        result: Result<StagedImport, String>,
    },
    /// One playlist's tracks arrived (or failed); import continues.
    /// `gen` quarantines stragglers from an older import run.
    #[cfg(feature = "innertube")]
    PlaylistImported {
        kind: ImportKind,
        gen: u64,
        title: String,
        index: usize,
        total: usize,
        count: Option<usize>,
        result: Result<Playlist, String>,
    },
    /// One playlist page mapped (cumulative song count plus the
    /// best-effort total): moves the banner bar song by song. Data
    /// still merges only on [`Message::PlaylistImported`].
    #[cfg(feature = "innertube")]
    PlaylistTick {
        gen: u64,
        index: usize,
        arrived: usize,
        count: Option<usize>,
    },
    HomeSearchChanged(String),
    /// Suggestion picked (click or keyboard): same flow as a keystroke
    /// but the popup closes instead of staying open.
    PickSuggestion(String),
    /// Arrow-key navigation over the open suggest popup (wraps).
    SuggestMoveUp,
    SuggestMoveDown,
    /// Enter with the popup open: plays/picks the highlighted row, or
    /// submits the query when nothing is highlighted.
    SuggestPick,
    SearchStay,
    SearchDebounced {
        gen: u64,
        query: String,
    },
    UrlResolved {
        track_id: String,
        result: Result<String, String>,
    },
    UrlPrefetched {
        track_id: String,
        result: Result<String, String>,
    },
    /// The next song's audio is on disk (`preload.rs`).
    AudioPreloaded {
        track_id: String,
        result: Result<crate::PreloadedAudio, String>,
    },
    LyricsReady {
        track_id: String,
        provider: LyricsProvider,
        result: Result<LyricsResult, String>,
    },
    /// Mini player ring cover downscaled from the hero art (`None`:
    /// the cover did not decode).
    MiniCoverReady {
        url: String,
        rgba: Option<Vec<u8>>,
    },
    /// Backdrop downscale finished (`None`: the cover did not decode).
    ArtBlurReady {
        url: String,
        rgba: Option<Vec<u8>>,
    },
    ArtworkReady {
        url: String,
        result: Result<Vec<u8>, String>,
    },
    #[cfg(feature = "innertube")]
    GoogleLoginStart,
    #[cfg(feature = "innertube")]
    GoogleLoginBegan {
        result: Result<yutu_core::GoogleLogin, String>,
    },
    #[cfg(feature = "innertube")]
    GoogleLoginPoll,
    #[cfg(feature = "innertube")]
    GoogleLoginPolled {
        result: Result<Option<yutu_core::OAuthPersist>, String>,
    },
    #[cfg(feature = "innertube")]
    GoogleLogout,
    #[cfg(feature = "innertube")]
    LibraryImport,
    /// Re-import via the saved cookie session (no file picker needed).
    #[cfg(feature = "innertube")]
    CookieSessionImport,
    /// Delete the saved cookie session (stays out of the account).
    /// Fires from the sign-out confirm dialog (the Settings row only
    /// arms it via [`Message::RequestSignOut`]).
    #[cfg(feature = "innertube")]
    CookieLogout,
    /// Arm the sign-out confirm dialog (Settings row).
    #[cfg(feature = "innertube")]
    RequestSignOut,
    /// Dismiss the sign-out confirm (scrim/Esc/stay: safe default).
    #[cfg(feature = "innertube")]
    CancelSignOut,
    /// Pick for the library-choice dialog (fresh cookie import over an
    /// existing local library): reset as chosen, then import.
    #[cfg(feature = "innertube")]
    ImportChoice(ImportChoice),
    /// Dismiss the library-choice dialog (scrim/Esc/Cancel): nothing is
    /// cleared and nothing is imported (safe default).
    #[cfg(feature = "innertube")]
    CancelImportChoice,
    /// Create a device-only playlist on YouTube Music with its songs
    /// (playlist menu); the local list moves to the new server id.
    #[cfg(feature = "innertube")]
    UploadPlaylist(String),
    /// Stop syncing a YouTube Music playlist (playlist menu): it stays
    /// as a device-only copy and syncs skip the server list from then on.
    #[cfg(feature = "innertube")]
    StopPlaylistSync(String),
    /// Manual refresh from Settings: replays pending pushes, then pulls
    /// web changes (likes, playlist songs/titles, deletions) via the
    /// saved session. Same pipeline as imports, "Sync" wording.
    #[cfg(feature = "innertube")]
    SyncNow,
    /// Scheduled-sync master toggle (Settings).
    #[cfg(feature = "innertube")]
    AutoSyncToggled(bool),
    /// The account's YouTube Music history arrived (History page):
    /// `gen` is the session it was asked for, `fetched_at` when.
    #[cfg(feature = "innertube")]
    ServerHistoryLoaded {
        gen: u64,
        fetched_at: i64,
        result: Result<Vec<yutu_core::ServerHistoryEntry>, String>,
    },
    /// Best-effort server like/unlike result (local state is already
    /// applied: only failures report, so the row never lies).
    #[cfg(feature = "innertube")]
    LikeSynced {
        track_id: String,
        liked: bool,
        result: Result<(), String>,
    },
    /// Best-effort server dislike/clear result (same local-first contract
    /// as [`Message::Like`]).
    #[cfg(feature = "innertube")]
    DislikeSynced {
        track_id: String,
        disliked: bool,
        result: Result<(), String>,
    },
    /// Server playlist creation result: carries the local shell id so the
    /// handler can migrate it to the real server id.
    #[cfg(feature = "innertube")]
    ServerPlaylistCreated {
        local_id: String,
        title: String,
        /// Track ids the server already holds from the create itself
        /// (sent with the create request): the post-create flush skips
        /// them so they never land twice.
        seeded: Vec<String>,
        result: Result<String, String>,
    },
    /// Best-effort server playlist add/remove/delete result (local state
    /// is already applied: only failures report). `op` identifies the
    /// push so the handler can clear its pending row on success.
    #[cfg(feature = "innertube")]
    ServerPlaylistSynced {
        detail: String,
        op: PlaylistSyncOp,
        result: Result<(), String>,
    },
    StreamResolved {
        video_id: String,
        result: Result<Vec<u8>, String>,
    },
    /// Background hydration for ids the catalog lacks (liked/history
    /// rows from older installs, or playlist rows missing art): the
    /// payload registers into the catalog + track cache + artwork.
    TracksHydrated {
        requested: Vec<String>,
        tracks: Vec<Track>,
    },
    /// Length probe landed: `found` holds `(id, seconds)` for the ids
    /// the server answered; the rest of `requested` cool down.
    DurationsFetched {
        requested: Vec<String>,
        found: Vec<(String, u32)>,
    },
}

/// Self-update install phase (modal progress; `Idle` the rest of the
/// time). Download progress rides alongside in
/// [`AppState::update_progress`]. The busy variants only construct
/// with the `update` feature; offline builds keep `Idle`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[cfg_attr(not(feature = "update"), allow(dead_code))]
pub(crate) enum UpdatePhase {
    #[default]
    Idle,
    Downloading,
    Installing,
}

/// Which playlist push a [`Message::ServerPlaylistSynced`] reports, so
/// the handler clears exactly that pending row (a stale in-flight task
/// must never clear a newer intent).
#[derive(Debug, Clone)]
#[cfg(feature = "innertube")]
pub enum PlaylistSyncOp {
    Add {
        playlist_id: String,
        track_id: String,
    },
    Remove {
        playlist_id: String,
        track_id: String,
        /// One-copy removes: the pending row's `occurrence/keep` title.
        copy: Option<String>,
    },
    Delete {
        playlist_id: String,
    },
    Rename {
        playlist_id: String,
        title: String,
    },
    /// Manual order push: `order` is the order sent, so a stale push
    /// cannot clear a newer reorder.
    Order {
        playlist_id: String,
        order: Vec<String>,
    },
}
