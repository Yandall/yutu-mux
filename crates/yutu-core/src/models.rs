//! Core data models (serde-stable,_backend-agnostic).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Track {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    /// The album's browse id (`MPRE...`) when the source named it, so
    /// album links, menus and pages need no title lookup. Missing on
    /// old rows and on sources without one: always `#[serde(default)]`.
    #[serde(default)]
    pub album_id: Option<String>,
    pub duration_secs: u32,
    /// Small artwork URL (YTM thumbnail) if the source provided one.
    /// Missing on old rows: always `#[serde(default)]`.
    #[serde(default)]
    pub thumbnail_url: Option<String>,
    /// Largest artwork URL (hero views); same default policy as above.
    #[serde(default)]
    pub thumbnail_large_url: Option<String>,
    /// Play count text from search hits (e.g. `"213M plays"`).
    /// Search-only metadata: only the Innertube search mapping populates
    /// it, everything else leaves it `None`, and the SQLite cache never
    /// persists it (stale counts must not survive restarts).
    #[serde(default)]
    pub plays: Option<String>,
    /// True when the hit is a music video rather than a song. The raw
    /// search keeps songs and videos in one `tracks` vec, so the UI
    /// needs this to label rows (`Song` vs `Video`). Defaults to false
    /// for old caches and non-search sources.
    #[serde(default)]
    pub is_video: bool,
    /// True when YouTube Music marks the song explicit (the "E" badge).
    /// Defaults to false for old caches and sources without the badge
    /// (uploads, plain videos).
    #[serde(default)]
    pub explicit: bool,
}

/// Rewrite a YTM `=wNN-hNN` thumbnail URL to the requested width (same
/// backing image, larger raster; YTM serves arbitrary sizes server-side).
/// Non-matching URLs (other hosts, mocks, empty) pass through unchanged.
pub fn hires_thumb_url(url: &str, width: u32) -> String {
    let Some(eq) = url.find("=w") else {
        return url.to_owned();
    };
    let after_w = &url[eq + 2..];
    let w_end = after_w
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(after_w.len());
    if w_end == 0 {
        return url.to_owned();
    }
    let rest = &after_w[w_end..];
    let Some(h_digits) = rest.strip_prefix("-h") else {
        return url.to_owned();
    };
    let h_end = h_digits
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(h_digits.len());
    if h_end == 0 {
        return url.to_owned();
    }
    format!("{}=w{width}-h{width}{}", &url[..eq], &h_digits[h_end..])
}

/// Pixel size a thumbnail URL asks for (`=wN-hN`), `None` without one.
pub fn thumb_size(url: &str) -> Option<(u32, u32)> {
    let after_w = &url[url.rfind("=w")? + 2..];
    let w_end = after_w
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(after_w.len());
    let w = after_w[..w_end].parse().ok()?;
    let h_digits = after_w[w_end..].strip_prefix("-h")?;
    let h_end = h_digits
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(h_digits.len());
    Some((w, h_digits[..h_end].parse().ok()?))
}

/// Banner art (wide artist header images) at `width`, keeping the
/// image's own aspect ratio (`hires_thumb_url` would square it).
/// URLs without a `=wN-hN` size come back unchanged.
pub fn banner_thumb_url(url: &str, width: u32) -> String {
    let Some(eq) = url.find("=w") else {
        return url.to_owned();
    };
    let after_w = &url[eq + 2..];
    let w_end = after_w
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(after_w.len());
    let Ok(w) = after_w[..w_end].parse::<u32>() else {
        return url.to_owned();
    };
    let Some(h_digits) = after_w[w_end..].strip_prefix("-h") else {
        return url.to_owned();
    };
    let h_end = h_digits
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(h_digits.len());
    let Ok(h) = h_digits[..h_end].parse::<u32>() else {
        return url.to_owned();
    };
    if w == 0 {
        return url.to_owned();
    }
    let height = (u64::from(width) * u64::from(h) / u64::from(w)).max(1);
    format!("{}=w{width}-h{height}{}", &url[..eq], &h_digits[h_end..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn banner_keeps_its_aspect_ratio() {
        assert_eq!(
            banner_thumb_url("https://lh3.example/abc=w2880-h1200-p-l90-rj", 1440),
            "https://lh3.example/abc=w1440-h600-p-l90-rj"
        );
        assert_eq!(
            banner_thumb_url("https://i.ytimg.com/vi/x/hq.jpg", 1440),
            "https://i.ytimg.com/vi/x/hq.jpg"
        );
        assert_eq!(
            banner_thumb_url("https://x/a=w0-h10", 100),
            "https://x/a=w0-h10"
        );
        assert_eq!(
            thumb_size("https://x/a=w1440-h600-p-l90-rj"),
            Some((1440, 600))
        );
        assert_eq!(thumb_size("https://i.ytimg.com/vi/x/hq.jpg"), None);
    }

    #[test]
    fn hires_rewrites_ytm_sizes_and_keeps_suffix() {
        assert_eq!(
            hires_thumb_url("https://yt3.googleusercontent.com/abc=w60-h60-l90-rj", 544),
            "https://yt3.googleusercontent.com/abc=w544-h544-l90-rj"
        );
        assert_eq!(
            hires_thumb_url(
                "https://yt3.googleusercontent.com/abc=w120-h120-l90-rj",
                544
            ),
            "https://yt3.googleusercontent.com/abc=w544-h544-l90-rj"
        );
    }

    #[test]
    fn hires_passes_through_non_matching() {
        let other = "https://i.ytimg.com/vi/x/hqdefault.jpg";
        assert_eq!(hires_thumb_url(other, 544), other);
        assert_eq!(hires_thumb_url("", 544), "");
        let no_digits = "https://example.invalid/img=w-h10-rj";
        assert_eq!(hires_thumb_url(no_digits, 544), no_digits);
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Album {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub year: Option<u16>,
    /// Cover art URL when the source provided one.
    #[serde(default)]
    pub thumbnail_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Artist {
    pub id: String,
    pub name: String,
    /// Artist photo URL when the source provided one.
    #[serde(default)]
    pub thumbnail_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Playlist {
    pub id: String,
    pub title: String,
    pub tracks: Vec<Track>,
}

/// Who can see a playlist on YouTube Music (the create dialog's
/// visibility choice). New playlists default to private, like the web.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlaylistPrivacy {
    Public,
    Unlisted,
    #[default]
    Private,
}

impl PlaylistPrivacy {
    /// Every choice in display order (public first, like YouTube).
    pub const ALL: [PlaylistPrivacy; 3] = [
        PlaylistPrivacy::Public,
        PlaylistPrivacy::Unlisted,
        PlaylistPrivacy::Private,
    ];
}

/// Everything a server playlist create needs: the title plus the
/// optional YouTube settings, and the songs to start it with (link
/// imports send the whole resolved list in the create).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NewPlaylistSpec {
    pub title: String,
    pub description: Option<String>,
    pub privacy: PlaylistPrivacy,
    pub video_ids: Vec<String>,
}

impl NewPlaylistSpec {
    /// Plain private playlist with only a title (sync replays, menus).
    pub fn titled(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LyricsLine {
    pub start_ms: u64,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lyrics {
    pub track_id: String,
    pub lines: Vec<LyricsLine>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub track_id: String,
    pub played_at_unix: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchResults {
    pub tracks: Vec<Track>,
    pub albums: Vec<Album>,
    pub artists: Vec<Artist>,
    /// Community playlists (the web's "Community playlists" tab).
    pub playlists: Vec<PlaylistHit>,
    /// The Videos tab (music videos and uploads). Missing on older
    /// caches.
    #[serde(default)]
    pub videos: Vec<Track>,
    /// The "Featured playlists" tab (YouTube Music's own lists).
    #[serde(default)]
    pub featured_playlists: Vec<PlaylistHit>,
}

/// One community playlist search hit: id + title + author + a detail
/// line (view or song count) + art. Tracks stay unfetched until the
/// user plays it (one live fetch, then it queues like anything else).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaylistHit {
    pub id: String,
    pub title: String,
    pub author: String,
    pub detail: String,
    pub thumbnail_url: Option<String>,
}

/// What an artist-page card opens (the server's page type). Kinds
/// the app cannot open (podcasts, episodes, user channels) never
/// become items.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShelfItemKind {
    /// Album, single or EP (album browse id, `MPRE...`).
    Album,
    /// Music video (video id): plays on click.
    Video,
    /// Playlist (playlist id, no `VL` prefix).
    Playlist,
    /// Artist channel (`UC...`).
    Artist,
}

/// One card of an artist-page shelf.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShelfItem {
    pub kind: ShelfItemKind,
    pub id: String,
    pub title: String,
    /// Server subtitle, runs joined with `·` ("EP · 2026",
    /// "Queen · 63M views"). Empty when the server sent none.
    pub subtitle: String,
    /// Release year when the subtitle carries one (albums, singles).
    pub year: Option<u16>,
    /// Largest thumbnail the server sent.
    pub thumbnail_url: Option<String>,
    /// Artist names linked in the subtitle ("Song · Artist"), when
    /// any: a video card on Home plays under this name, an album card
    /// records it. `None` on old caches and artist-less cards.
    #[serde(default)]
    pub artist: Option<String>,
}

/// Where a shelf's "More" button leads. Only targets that work
/// without a signed-in session are kept (the artist's discography
/// grids and plain playlists); other shelves just scroll.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShelfMore {
    /// Full grid page (`MPAD...` discography plus its params).
    Grid { browse_id: String, params: String },
    /// A playlist page (the Videos shelf), id without `VL`.
    Playlist(String),
}

/// One titled carousel of an artist page (Albums, Singles & EPs,
/// Videos, Featured on, Fans might also like, ...), server order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtistShelf {
    pub title: String,
    pub items: Vec<ShelfItem>,
    pub more: Option<ShelfMore>,
}

/// An artist's full top songs list (every page of the shelf) and the
/// song count its header states ("150 songs"): the server's own total,
/// which can be a little above the rows (songs it cannot play are left
/// out). `None` when the header gave no count.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ArtistSongList {
    pub tracks: Vec<Track>,
    pub total: Option<u32>,
}

/// Every carousel of an artist page plus its header (name, photo).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtistPage {
    pub name: String,
    pub thumbnail_url: Option<String>,
    pub shelves: Vec<ArtistShelf>,
    /// Header actions (subscribe button, hide-recommendations toggle):
    /// empty on old caches and pages that offer none.
    #[serde(default)]
    pub actions: ArtistActions,
    /// The page's About block (biography, views, monthly audience):
    /// empty on old caches and pages without one.
    #[serde(default)]
    pub about: ArtistAbout,
}

/// Prose from YouTube Music (artist biography, album notes), split
/// into the text itself and its source line ("From Wikipedia under
/// Creative Commons Attribution CC-BY-SA 3.0"), whose link opens
/// `source_url`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AboutText {
    pub body: String,
    pub attribution: Option<String>,
    pub source_url: Option<String>,
}

/// An artist page's About block, as the server words it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtistAbout {
    pub description: Option<AboutText>,
    /// Lifetime views (e.g. `"11,695,203,861 views"`).
    pub views: Option<String>,
    /// Monthly audience (e.g. `"152M monthly audience"`).
    pub audience: Option<String>,
}

/// An album page's header facts, as the server words them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlbumAbout {
    pub title: String,
    pub artist: String,
    /// Release type and year (e.g. `"Album · 1975"`).
    pub kind: Option<String>,
    /// Length (e.g. `"12 songs · 43 minutes"`).
    pub stats: Option<String>,
    pub description: Option<AboutText>,
}

/// One credit line of a song: a role ("Written by") and its people,
/// both in the server's words (localized by the request language).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreditGroup {
    pub role: String,
    pub names: Vec<String>,
}

/// A song's credits (YouTube Music's "View song credits"), server
/// order. Music videos usually have none.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SongCredits {
    pub groups: Vec<CreditGroup>,
}

impl SongCredits {
    pub fn is_empty(&self) -> bool {
        self.groups.is_empty()
    }
}

/// Artist header actions as the server offers them to this session.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtistActions {
    /// Subscription state; `None` when the page has no subscribe button.
    pub subscribed: Option<bool>,
    /// Short subscriber count shown on the button (e.g. `"19.2M"`).
    pub subscribers: Option<String>,
    /// "Hide artist recommendations" toggle, when offered.
    pub recs: Option<ArtistRecs>,
}

/// One mood/genre chip above the YouTube Music home feed ("Relax",
/// "Energize", ...). Picking it reloads the feed with `params`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HomeChip {
    pub title: String,
    pub params: String,
}

/// One shelf of the YouTube Music home feed, in server order: either
/// a card strip (albums, playlists, artists, videos) or a song grid
/// (Quick picks style rows). Exactly one of `cards` / `songs` holds
/// items.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HomeShelf {
    pub title: String,
    /// Small line above the title ("HITS FROM EVERY DECADE", the
    /// account name over "Listen again", "SIMILAR TO").
    pub strapline: Option<String>,
    /// Header art when the shelf has one (the artist of "Similar to").
    pub thumbnail_url: Option<String>,
    pub cards: Vec<ShelfItem>,
    pub songs: Vec<Track>,
    /// Song rows per column of a song grid (the server's own count).
    pub rows: u8,
    /// The full page behind the shelf's "More" button, when YouTube
    /// Music shows one. `None` on old caches.
    #[serde(default)]
    pub more: Option<ExploreMore>,
}

/// One page of the home feed. The first page carries the chips; each
/// page may point at the next (`continuation`, plus the visitor id
/// the server ties it to).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HomePage {
    pub chips: Vec<HomeChip>,
    pub shelves: Vec<HomeShelf>,
    pub continuation: Option<String>,
    pub visitor: Option<String>,
}

/// Where an Explore button leads: Explore itself, New releases, Charts,
/// Moods & genres, or one mood (told apart by `params`). Also the full
/// page of a home shelf ("Listen again"), which has the same shape.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ExploreTarget {
    pub browse_id: String,
    pub params: Option<String>,
}

impl Default for ExploreTarget {
    fn default() -> Self {
        Self {
            browse_id: "FEmusic_explore".into(),
            params: None,
        }
    }
}

impl ExploreTarget {
    /// Full pages of home shelves (signed-in sessions only).
    const HOME_PAGES: [&'static str; 2] = ["FEmusic_listen_again", "FEmusic_mixed_for_you"];

    /// The full page of a home shelf, not part of Explore.
    pub fn is_home_page(&self) -> bool {
        Self::HOME_PAGES.contains(&self.browse_id.as_str())
    }

    /// `None` when `browse_id` is not one of the Explore pages.
    pub fn new(browse_id: &str, params: Option<String>) -> Option<Self> {
        const PAGES: [&str; 4] = [
            "FEmusic_explore",
            "FEmusic_new_releases",
            "FEmusic_charts",
            "FEmusic_moods_and_genres",
        ];
        PAGES
            .iter()
            .chain(&Self::HOME_PAGES)
            .any(|p| browse_id.starts_with(p))
            .then(|| Self {
                browse_id: browse_id.to_string(),
                params: params.filter(|p| !p.is_empty()),
            })
    }
}

/// A button to another Explore page: the three at the top (with the
/// server's icon name) or a mood or genre (with its stripe color, ARGB).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExploreLink {
    pub title: String,
    pub target: ExploreTarget,
    pub color: Option<u32>,
    pub icon: Option<String>,
}

/// What a section's "More" opens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExploreMore {
    Page(ExploreTarget),
    /// The full list as a playlist (charts), id without `VL`.
    Playlist(String),
}

/// How a chart entry moved since the last chart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChartTrend {
    Up,
    Down,
    Same,
}

/// A list row with its chart position, when it has one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ranked<T> {
    pub rank: Option<u32>,
    pub trend: Option<ChartTrend>,
    pub item: T,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExploreItems {
    Links(Vec<ExploreLink>),
    Cards(Vec<ShelfItem>),
    Songs(Vec<Ranked<Track>>),
    Artists(Vec<Ranked<ShelfItem>>),
}

/// One section of an Explore page, in server order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExploreSection {
    /// Empty when the server gives none (the page is the title).
    pub title: String,
    pub more: Option<ExploreMore>,
    pub items: ExploreItems,
    /// A wrapping grid instead of a sideways strip.
    pub grid: bool,
    /// Rows per column of a strip of links, songs or artists.
    pub rows: u8,
}

/// One Explore page (`raw_explore`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExplorePage {
    /// Empty on Explore itself.
    pub title: String,
    pub sections: Vec<ExploreSection>,
}

/// Feedback tokens of the header's hide-recommendations toggle: each
/// is sent once to `youtubei/v1/feedback` to flip the state.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtistRecs {
    pub hide_token: String,
    pub unhide_token: String,
    /// True while the artist is hidden from recommendations.
    pub hidden: bool,
}

/// Server-ranked top result kind (the web's "Top result" hero).
/// Station/podcast kinds are not playable here and collapse to Other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TopKind {
    Song,
    Video,
    Artist,
    Album,
    Playlist,
    Other,
}

/// The unfiltered search's top result: display metadata plus the
/// playable/browse id from the card tap target (the card itself is
/// directly actionable, unlike ytmapi's id-less top result).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TopHit {
    pub kind: TopKind,
    pub id: String,
    pub title: String,
    pub artist: String,
    pub thumbnail_url: Option<String>,
    /// Play/view count from the card subtitle (e.g. `"1.6B views"`):
    /// the hero is often synthesized with no shelf row, so the card is
    /// the only source. Missing on older caches.
    #[serde(default)]
    pub plays: Option<String>,
}

/// Position of one row in the web mixed order: kind + id into the
/// typed vecs below. Ids survive keystroke narrowing; dangling refs
/// (narrowed away) are skipped when rendering.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MixedRef {
    /// 0 = track (song or video), 1 = artist, 2 = album, 3 = playlist.
    pub kind: u8,
    pub id: String,
}

/// One unfiltered (web-style "All") search response: every shelf in
/// server relevance order plus the top hit. Songs and videos share
/// `tracks` (each shelf server-ordered); featured playlists lead
/// community ones; `mixed` is the exact web row order. The All tab
/// renders this order as-is: no client re-sort, so official hits stay
/// on top. Flat items carry no durations (the API omits them), so
/// rows hide zero durations.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchAll {
    pub top: Option<TopHit>,
    pub tracks: Vec<Track>,
    pub artists: Vec<Artist>,
    pub albums: Vec<Album>,
    pub playlists: Vec<PlaylistHit>,
    pub mixed: Vec<MixedRef>,
    /// The filter chips above the results, in the server's order for
    /// this query (it puts the likeliest kind first). Only kinds the
    /// app can list; empty on older caches and failed parses.
    #[serde(default)]
    pub chips: Vec<SearchChipKind>,
    /// Songs the top result card lists under itself (an artist's top
    /// songs, a video's other versions), in card order. Kept apart
    /// from `tracks`/`mixed`: they belong to the card, not the list.
    #[serde(default)]
    pub top_tracks: Vec<Track>,
}

/// One search filter chip kind (the web's chip row: Songs, Videos,
/// Albums, ...). Read from each chip's `params`, never its label (the
/// label is localized). Episodes, podcasts and profiles are not music
/// the app lists, so they never become a chip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SearchChipKind {
    Songs,
    Videos,
    Albums,
    Artists,
    CommunityPlaylists,
    FeaturedPlaylists,
}

/// Persisted playback session: the queue as track ids in order, the
/// current index, the position in seconds, shuffle/repeat/volume/mute.
/// Tracks resolve back through the track cache on launch; unknown ids
/// are dropped.
#[derive(Debug, Clone, PartialEq)]
pub struct QueueSnapshot {
    pub ids: Vec<String>,
    pub index: Option<usize>,
    pub position_secs: f64,
    pub shuffle: bool,
    pub repeat: String,
    pub volume: f32,
    pub muted: bool,
    /// "Playing from" context label (e.g. a started mix), if any.
    pub playing_from: Option<String>,
    /// The queue is a playlist played as-is (no "Save as playlist").
    pub playing_from_playlist: bool,
}

impl Default for QueueSnapshot {
    fn default() -> Self {
        Self {
            ids: Vec::new(),
            index: None,
            position_secs: 0.0,
            shuffle: false,
            repeat: "off".into(),
            volume: 0.8,
            muted: false,
            playing_from: None,
            playing_from_playlist: false,
        }
    }
}

/// One search-box text suggestion (`raw_suggest`). `history_token` is
/// set on rows from the account's search history: the token that
/// removes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    pub text: String,
    pub history_token: Option<String>,
}

impl Suggestion {
    /// A row from the account's search history (removable).
    pub fn is_history(&self) -> bool {
        self.history_token.is_some()
    }
}

impl From<&str> for Suggestion {
    fn from(text: &str) -> Self {
        Self {
            text: text.to_string(),
            history_token: None,
        }
    }
}

/// What YouTube Music's player page offers for one song beside its
/// queue (the `next` answer's tabs): the comments' first continuation
/// token (`None` when the song has none or they are turned off, which
/// the server marks as an unselectable tab) and the Related page's
/// browse id (`MPTRt_...`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WatchTabs {
    pub comments: Option<String>,
    pub related: Option<String>,
}

/// One top-level comment, as the server words it (counts and times
/// in the request language).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comment {
    pub id: String,
    pub author: String,
    pub avatar_url: Option<String>,
    pub text: String,
    /// "2 years ago", "3 days ago (edited)".
    pub published: String,
    /// Like count text ("1.2K"), `None` at zero.
    pub likes: Option<String>,
    /// Reply count text, `None` without replies.
    pub replies: Option<String>,
    /// "Pinned by @artist".
    pub pinned: Option<String>,
    /// Written by the channel that uploaded the song.
    pub by_creator: bool,
}

/// One page of comments: the header count on the first page ("810
/// Comments"), the comments, and the token of the next page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommentsPage {
    pub count: Option<String>,
    pub comments: Vec<Comment>,
    pub more: Option<String>,
}
