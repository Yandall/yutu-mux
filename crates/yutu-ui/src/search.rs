//! yutu-ui search: split from lib.rs (no behavior change).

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

/// One ranked search hit across result types. The unified search
/// list mixes songs, albums, artists and playlists, so each row carries
/// its own value (no per-type sections anymore).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SearchHit<'a> {
    Song(&'a Track),
    Album(&'a Album),
    Artist(&'a Artist),
    Playlist(&'a PlaylistHit),
}

/// One search round trip: the server-ordered All response plus the
/// filtered per-type depth behind the Songs/Albums/Artists/Playlists
/// tabs. The cache stores the bundle; keystroke narrowing filters both
/// halves (order-preserving, so server rank survives typing). Boxed at
/// the `SearchCompleted` edge: nine vecs would bloat the `Message` enum.
#[derive(Debug, Clone, Default)]
pub struct SearchBundle {
    pub all: SearchAll,
    pub filtered: SearchResults,
}

/// True when the unfiltered response holds nothing renderable.
pub(crate) fn all_empty(all: &SearchAll) -> bool {
    all.tracks.is_empty()
        && all.artists.is_empty()
        && all.albums.is_empty()
        && all.playlists.is_empty()
}

/// Lowercase with edge punctuation trimmed, so "Chop Suey!" matches
/// a "Chop Suey" top hit when resolving the hero play target.
/// Diacritics fold too ("Héroes" matches "heroes"), like the server.
pub(crate) fn norm_title(s: &str) -> String {
    fold_diacritics(&s.to_lowercase())
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_string()
}

/// Accent-insensitive fold for search matching: the server ranks
/// "Héroes del Silencio" first for "heroes", so the client narrow
/// must too (a raw `contains` drops every accented hit). Latin
/// diacritics map to their base letter; anything else passes through.
pub(crate) fn fold_diacritics(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' | 'ǎ' | 'ȁ' | 'ȃ' => {
                out.push('a')
            }
            'æ' => out.push_str("ae"),
            'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => out.push('c'),
            'ď' | 'đ' | 'ð' => out.push('d'),
            'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' | 'ȅ' | 'ȇ' => {
                out.push('e')
            }
            'ĝ' | 'ğ' | 'ġ' | 'ģ' => out.push('g'),
            'ĥ' | 'ħ' => out.push('h'),
            'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' | 'ǐ' | 'ȉ' | 'ȋ' => {
                out.push('i')
            }
            'ĵ' => out.push('j'),
            'ķ' => out.push('k'),
            'ĺ' | 'ļ' | 'ľ' | 'ŀ' | 'ł' => out.push('l'),
            'ñ' | 'ń' | 'ņ' | 'ň' => out.push('n'),
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ŏ' | 'ő' | 'ǒ' | 'ȍ' | 'ȏ' => {
                out.push('o')
            }
            'œ' => out.push_str("oe"),
            'ŕ' | 'ŗ' | 'ř' => out.push('r'),
            'ś' | 'ŝ' | 'ş' | 'š' => out.push('s'),
            'ß' => out.push_str("ss"),
            'ţ' | 'ť' | 'ŧ' => out.push('t'),
            'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' | 'ǔ' | 'ȕ' | 'ȗ' => {
                out.push('u')
            }
            'ŵ' => out.push('w'),
            'ý' | 'ÿ' | 'ŷ' => out.push('y'),
            'ź' | 'ż' | 'ž' => out.push('z'),
            _ => out.push(c),
        }
    }
    out
}

/// What picking a search row does: songs play, the rest open.
pub(crate) fn hit_message(hit: &SearchHit) -> Message {
    match hit {
        SearchHit::Song(t) => Message::PlayNow(t.id.clone()),
        SearchHit::Album(a) => Message::OpenAlbum(a.id.clone()),
        SearchHit::Artist(a) => Message::OpenArtist(a.id.clone()),
        SearchHit::Playlist(p) => Message::OpenSearchPlaylist(p.id.clone()),
    }
}

/// Hero for the unified search list: the server's top hit resolved by
/// id into the shelves (the card tap target is directly actionable),
/// falling back to a title match and then the first row. The shelves
/// below supply the play button.
pub(crate) fn top_hero<'a>(all: &'a SearchAll) -> Option<SearchHit<'a>> {
    let by_id = all.top.as_ref().and_then(|top| match top.kind {
        TopKind::Song | TopKind::Video => all
            .tracks
            .iter()
            .find(|t| t.id == top.id)
            .map(SearchHit::Song),
        TopKind::Artist => all
            .artists
            .iter()
            .find(|a| a.id == top.id)
            .map(SearchHit::Artist),
        TopKind::Album => all
            .albums
            .iter()
            .find(|a| a.id == top.id)
            .map(SearchHit::Album),
        TopKind::Playlist => all
            .playlists
            .iter()
            .find(|p| p.id == top.id)
            .map(SearchHit::Playlist),
        TopKind::Other => None,
    });
    if by_id.is_some() {
        return by_id;
    }
    let matched = all.top.as_ref().and_then(|top| {
        let title = norm_title(&top.title);
        let artist = norm_title(&top.artist);
        match top.kind {
            TopKind::Song | TopKind::Video => all
                .tracks
                .iter()
                .find(|t| {
                    norm_title(&t.title) == title
                        && (artist.is_empty() || norm_title(&t.artist) == artist)
                })
                .map(SearchHit::Song),
            TopKind::Artist => all
                .artists
                .iter()
                .find(|a| norm_title(&a.name) == title || norm_title(&a.name) == artist)
                .map(SearchHit::Artist),
            TopKind::Album => all
                .albums
                .iter()
                .find(|a| norm_title(&a.title) == title)
                .map(SearchHit::Album),
            TopKind::Playlist => all
                .playlists
                .iter()
                .find(|p| norm_title(&p.title) == title)
                .map(SearchHit::Playlist),
            TopKind::Other => None,
        }
    });
    matched.or_else(|| {
        all.tracks
            .first()
            .map(SearchHit::Song)
            .or_else(|| all.artists.first().map(SearchHit::Artist))
            .or_else(|| all.albums.first().map(SearchHit::Album))
            .or_else(|| all.playlists.first().map(SearchHit::Playlist))
    })
}

/// Row order for the unified search list: the exact web mixed order
/// (`mixed` refs into the typed vecs), hero excluded and capped for
/// page speed. Narrowed-away refs are skipped. No client re-sort, so
/// official hits stay where the server put them.
pub(crate) fn order_all_hits<'a>(all: &'a SearchAll) -> Vec<SearchHit<'a>> {
    let hero_id: Option<&str> = match top_hero(all) {
        Some(SearchHit::Song(t)) => Some(t.id.as_str()),
        Some(SearchHit::Album(a)) => Some(a.id.as_str()),
        Some(SearchHit::Artist(a)) => Some(a.id.as_str()),
        Some(SearchHit::Playlist(p)) => Some(p.id.as_str()),
        None => None,
    };
    let mut rows: Vec<SearchHit<'a>> = Vec::new();
    for m in &all.mixed {
        let hit = match m.kind {
            0 => all
                .tracks
                .iter()
                .find(|t| t.id == m.id)
                .map(SearchHit::Song),
            1 => all
                .artists
                .iter()
                .find(|a| a.id == m.id)
                .map(SearchHit::Artist),
            2 => all
                .albums
                .iter()
                .find(|a| a.id == m.id)
                .map(SearchHit::Album),
            3 => all
                .playlists
                .iter()
                .find(|p| p.id == m.id)
                .map(SearchHit::Playlist),
            _ => None,
        };
        if let Some(hit) = hit {
            let id = match hit {
                SearchHit::Song(t) => t.id.as_str(),
                SearchHit::Album(a) => a.id.as_str(),
                SearchHit::Artist(a) => a.id.as_str(),
                SearchHit::Playlist(p) => p.id.as_str(),
            };
            if hero_id != Some(id) {
                rows.push(hit);
            }
        }
        if rows.len() >= MIXED_SEARCH_CAP {
            break;
        }
    }
    rows
}

/// One section of the All tab under the top block: the server's hits
/// of one kind, in server order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AllSection<'a> {
    Songs(Vec<&'a Track>),
    Videos(Vec<&'a Track>),
    Albums(Vec<&'a Album>),
    Artists(Vec<&'a Artist>),
    Playlists(Vec<&'a PlaylistHit>),
}

impl AllSection<'_> {
    /// The filter chip its "Show all" opens.
    pub(crate) fn filter(&self) -> SearchFilter {
        match self {
            AllSection::Songs(_) => SearchFilter::Songs,
            AllSection::Videos(_) => SearchFilter::Videos,
            AllSection::Albums(_) => SearchFilter::Albums,
            AllSection::Artists(_) => SearchFilter::Artists,
            AllSection::Playlists(_) => SearchFilter::Playlists,
        }
    }
}

/// What the All tab shows, decided once for the view and the art
/// slots alike: the top result, the songs beside it (the top card's
/// own songs first, like YouTube Music, topped up with the best song
/// rows), then one section per kind in the order the server ranked
/// each kind's best hit (a query that finds an album first lists
/// albums first). The side list stands in for its kind's section
/// (songs or videos), so that kind never gets a second list below.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct AllPlan<'a> {
    pub(crate) hero: Option<SearchHit<'a>>,
    pub(crate) side: Vec<&'a Track>,
    pub(crate) sections: Vec<AllSection<'a>>,
}

impl AllPlan<'_> {
    /// The side list is all videos (a video top result's other cuts).
    pub(crate) fn side_videos(&self) -> bool {
        !self.side.is_empty() && self.side.iter().all(|t| t.is_video)
    }
}

/// Build the [`AllPlan`] for a response; `hidden` drops songs the
/// explicit filter hides (everywhere, hero included).
pub(crate) fn all_plan<'a>(all: &'a SearchAll, hidden: impl Fn(&Track) -> bool) -> AllPlan<'a> {
    let hero = top_hero(all).filter(|h| !matches!(h, SearchHit::Song(t) if hidden(t)));
    let hero_id = hero.map(|h| match h {
        SearchHit::Song(t) => t.id.as_str(),
        SearchHit::Album(a) => a.id.as_str(),
        SearchHit::Artist(a) => a.id.as_str(),
        SearchHit::Playlist(p) => p.id.as_str(),
    });
    let rows: Vec<SearchHit<'a>> = order_all_hits(all)
        .into_iter()
        .filter(|h| !matches!(h, SearchHit::Song(t) if hidden(t)))
        .collect();
    let mut side: Vec<&'a Track> = Vec::new();
    if hero.is_some() {
        for t in &all.top_tracks {
            if side.len() < SEARCH_SIDE_MAX
                && !hidden(t)
                && hero_id != Some(t.id.as_str())
                && !side.iter().any(|s| s.id == t.id)
            {
                side.push(t);
            }
        }
        // Top up with the best song rows (videos stay in their own
        // section unless the card itself listed videos).
        let card_videos = !side.is_empty() && side.iter().all(|t| t.is_video);
        for h in &rows {
            if side.len() >= SEARCH_SIDE_MAX {
                break;
            }
            if let SearchHit::Song(t) = h {
                if t.is_video == card_videos && !side.iter().any(|s| s.id == t.id) {
                    side.push(t);
                }
            }
        }
    }
    let mut sections: Vec<AllSection<'a>> = Vec::new();
    fn slot<'a, 'b>(
        sections: &'b mut Vec<AllSection<'a>>,
        same: impl Fn(&AllSection<'a>) -> bool,
        make: impl FnOnce() -> AllSection<'a>,
    ) -> &'b mut AllSection<'a> {
        let i = match sections.iter().position(same) {
            Some(i) => i,
            None => {
                sections.push(make());
                sections.len() - 1
            }
        };
        &mut sections[i]
    }
    // The side list is that kind's section: its "Show all" opens the
    // rest, so no second list of the same kind repeats under it.
    let side_kind = (!side.is_empty()).then(|| side.iter().all(|t| t.is_video));
    for h in rows {
        match h {
            SearchHit::Song(t) if side.iter().any(|s| s.id == t.id) => {}
            SearchHit::Song(t) if side_kind == Some(t.is_video) => {}
            SearchHit::Song(t) if t.is_video => {
                if let AllSection::Videos(v) = slot(
                    &mut sections,
                    |s| matches!(s, AllSection::Videos(_)),
                    || AllSection::Videos(Vec::new()),
                ) {
                    v.push(t);
                }
            }
            SearchHit::Song(t) => {
                if let AllSection::Songs(v) = slot(
                    &mut sections,
                    |s| matches!(s, AllSection::Songs(_)),
                    || AllSection::Songs(Vec::new()),
                ) {
                    v.push(t);
                }
            }
            SearchHit::Album(a) => {
                if let AllSection::Albums(v) = slot(
                    &mut sections,
                    |s| matches!(s, AllSection::Albums(_)),
                    || AllSection::Albums(Vec::new()),
                ) {
                    v.push(a);
                }
            }
            SearchHit::Artist(a) => {
                if let AllSection::Artists(v) = slot(
                    &mut sections,
                    |s| matches!(s, AllSection::Artists(_)),
                    || AllSection::Artists(Vec::new()),
                ) {
                    v.push(a);
                }
            }
            SearchHit::Playlist(p) => {
                if let AllSection::Playlists(v) = slot(
                    &mut sections,
                    |s| matches!(s, AllSection::Playlists(_)),
                    || AllSection::Playlists(Vec::new()),
                ) {
                    v.push(p);
                }
            }
        }
    }
    AllPlan {
        hero,
        side,
        sections,
    }
}

/// The chip row after "All": YouTube Music's own chips for the query
/// (server order), else the fixed set. The active filter always keeps
/// its chip, so a pick the new query lacks still shows as picked.
pub(crate) fn search_chip_row(all: &SearchAll, active: SearchFilter) -> Vec<SearchFilter> {
    let mut row: Vec<SearchFilter> = if all.chips.is_empty() {
        vec![
            SearchFilter::Songs,
            SearchFilter::Albums,
            SearchFilter::Artists,
            SearchFilter::Playlists,
        ]
    } else {
        all.chips
            .iter()
            .map(|k| SearchFilter::from_chip(*k))
            .collect()
    };
    if active != SearchFilter::All && !row.contains(&active) {
        row.push(active);
    }
    row
}

/// True when every result list is empty (drives the search page
/// loading/empty states, never per-type placeholders).
pub(crate) fn results_empty(results: &SearchResults) -> bool {
    results.tracks.is_empty()
        && results.albums.is_empty()
        && results.artists.is_empty()
        && results.playlists.is_empty()
}

/// Accent-insensitive match for a narrowed query `q` (already
/// folded): every word of the query appears somewhere in the fields
/// (title + artist), so "una muchacha y una guitarra sandro" keeps
/// Sandro's "Una Muchacha y una Guitarra" (the words span both).
/// "Héroes" matches a "heroes" query.
pub(crate) fn hit_matches(fields: &[&str], q: &str) -> bool {
    let hay = fold_diacritics(&fields.join(" ").to_lowercase());
    q.split_whitespace().all(|w| hay.contains(w))
}

/// Order-preserving substring narrow of an unfiltered response (the
/// keystroke path for the All tab): same predicates as
/// `filter_results`, server order untouched. The top hit survives only
/// while it still matches the narrower query.
pub(crate) fn filter_all(base: &SearchAll, query: &str) -> SearchAll {
    let q = fold_diacritics(&query.to_lowercase());
    if q.trim().is_empty() {
        return SearchAll::default();
    }
    let top = base
        .top
        .clone()
        .filter(|t| hit_matches(&[&t.title, &t.artist], &q));
    SearchAll {
        // The card's songs go with the card.
        top_tracks: if top.is_some() {
            base.top_tracks.clone()
        } else {
            Vec::new()
        },
        top,
        chips: base.chips.clone(),
        mixed: base.mixed.clone(),
        tracks: base
            .tracks
            .iter()
            .filter(|t| hit_matches(&[&t.title, &t.artist], &q))
            .cloned()
            .collect(),
        artists: base
            .artists
            .iter()
            .filter(|a| hit_matches(&[&a.name], &q))
            .cloned()
            .collect(),
        albums: base
            .albums
            .iter()
            .filter(|a| hit_matches(&[&a.title, &a.artist], &q))
            .cloned()
            .collect(),
        playlists: base
            .playlists
            .iter()
            .filter(|p| hit_matches(&[&p.title, &p.author], &q))
            .cloned()
            .collect(),
    }
}

/// Case-insensitive substring filter over a full search result set.
pub(crate) fn filter_results(base: &SearchResults, query: &str) -> SearchResults {
    let q = fold_diacritics(&query.to_lowercase());
    if q.trim().is_empty() {
        return SearchResults::default();
    }
    SearchResults {
        tracks: base
            .tracks
            .iter()
            .filter(|t| hit_matches(&[&t.title, &t.artist], &q))
            .cloned()
            .collect(),
        albums: base
            .albums
            .iter()
            .filter(|a| hit_matches(&[&a.title, &a.artist], &q))
            .cloned()
            .collect(),
        artists: base
            .artists
            .iter()
            .filter(|a| hit_matches(&[&a.name], &q))
            .cloned()
            .collect(),
        playlists: base
            .playlists
            .iter()
            .filter(|p| hit_matches(&[&p.title, &p.author], &q))
            .cloned()
            .collect(),
        videos: base
            .videos
            .iter()
            .filter(|t| hit_matches(&[&t.title, &t.artist], &q))
            .cloned()
            .collect(),
        featured_playlists: base
            .featured_playlists
            .iter()
            .filter(|p| hit_matches(&[&p.title, &p.author], &q))
            .cloned()
            .collect(),
    }
}

/// Offline builds: only the yt-dlp path exists; without the binary installed
/// there is nothing else to try.
#[cfg(not(feature = "innertube"))]
pub(crate) async fn resolve_via_raw(video_id: &str) -> Result<Vec<u8>, String> {
    Err(format!(
        "yt-dlp not found and this is an offline build ({video_id}). Install yt-dlp or rebuild with `--features innertube`."
    ))
}

/// [`yutu_core::find_yt_dlp`] off the async workers.
pub(crate) async fn yt_dlp_bin() -> Option<String> {
    tokio::task::spawn_blocking(yutu_core::find_yt_dlp)
        .await
        .ok()?
}

/// Stream URL only (no fetch): the path behind instant playback. The
/// direct resolver goes first (one request, see [`direct_stream_url`]),
/// then yt-dlp `--get-url`. Failures name the track; the caller decides
/// bytes-vs-stream.
/// The sidecar runs on the blocking pool (it takes seconds, and on an
/// async worker it would also starve the caller's timeout). The URL is
/// then warmed: some clients' fresh URLs answer 403 for a few seconds,
/// and mpv opening one at once fails the load.
pub(crate) async fn resolve_stream_url(video_id: &str) -> Result<String, String> {
    let bin = yt_dlp_bin().await;
    #[cfg(feature = "innertube")]
    if let Some(url) = direct_stream_url(video_id, bin.is_some()).await {
        return Ok(url);
    }
    let bin = bin.ok_or_else(|| "yt-dlp not installed: install it to play music.".to_string())?;
    let url = ytdlp_resolve(&bin, video_id).await?;
    yutu_player::warm_stream_url(&url, std::time::Duration::from_secs(STREAM_WARM_SECS))
        .await
        .map_err(|e| e.to_string())?;
    Ok(url)
}

/// `yutu_core::resolve_audio_url` on the blocking pool: the sidecar
/// takes seconds (two runs when the pinned client fails), which on an
/// async worker would stall it and starve the caller's timeout.
/// A cookie session (read from the secure store on that same thread,
/// never kept in app state) asks for Premium 256 kbps audio first;
/// without one, or when that fails, it is the anonymous path.
pub(crate) async fn ytdlp_resolve(bin: &str, video_id: &str) -> Result<String, String> {
    let (bin, id) = (bin.to_string(), video_id.to_string());
    tokio::task::spawn_blocking(move || {
        let session = playback_session();
        yutu_core::resolve_audio_url_with_session(&bin, &id, session.as_ref())
    })
    .await
    .map_err(|e| format!("stream resolver stopped: {e}"))?
    .map_err(|e| {
        // An outdated yt-dlp updates behind the scenes: the song's
        // retry or the next one gets the new version.
        tokio::spawn(yutu_core::ytdlp_update::run_if_needed());
        e.to_string()
    })
}

/// Files past this size get the late-byte probe (the cutoff some
/// networks see starts at 1 MiB).
#[cfg(feature = "innertube")]
const CUTOFF_PROBE_FROM: u64 = 1024 * 1024 + 1;

/// The fast paths, before any yt-dlp run. A signed-in session still
/// owed a Premium attempt asks [`premium_stream_url`] first (256 kbps,
/// ~1s); then the anonymous direct `player` request
/// (`yutu_core::direct_player`, ~0.3s). `None` means "use yt-dlp": a
/// Premium engine failure (yt-dlp's signed-in run may still work), a
/// resting or failed direct resolve, a URL that never goes live, or one
/// refused past 1 MiB (which also rests the path, so the next songs go
/// straight to yt-dlp). Each path has its own time budget.
#[cfg(feature = "innertube")]
async fn direct_stream_url(video_id: &str, have_ytdlp: bool) -> Option<String> {
    let session = tokio::task::spawn_blocking(playback_session)
        .await
        .ok()
        .flatten()
        .filter(yutu_core::ytdlp::premium_pending);
    if let Some(auth) = session {
        let budget = std::time::Duration::from_secs(PREMIUM_RESOLVE_BUDGET_SECS);
        let step = tokio::time::timeout(budget, premium_stream_url(video_id, &auth))
            .await
            .unwrap_or_else(|_| {
                yutu_core::premium_player::back_off("Premium resolve ran out of time");
                PremiumStep::AskYtdlp
            });
        match step {
            PremiumStep::Url(url) => return Some(url),
            PremiumStep::Standard => {}
            // yt-dlp's signed-in run is the Premium fallback; without
            // it, standard quality is all there is.
            PremiumStep::AskYtdlp if have_ytdlp => return None,
            PremiumStep::AskYtdlp => {}
        }
    }
    let budget = std::time::Duration::from_secs(DIRECT_RESOLVE_BUDGET_SECS);
    match tokio::time::timeout(budget, direct_stream_url_inner(video_id)).await {
        Ok(url) => url,
        Err(_) => {
            yutu_core::direct_player::back_off("direct resolve ran out of time");
            None
        }
    }
}

/// What the native Premium attempt decided.
#[cfg(feature = "innertube")]
enum PremiumStep {
    /// Premium audio, warmed and checked.
    Url(String),
    /// No Premium audio for this song (or the account): standard paths.
    Standard,
    /// The native engine failed: yt-dlp's signed-in run next.
    AskYtdlp,
}

/// Signed-in Premium audio without yt-dlp (`yutu_core::premium_player`).
/// A plain song without Premium audio on a session that never had it
/// records "not Premium" (shared with the yt-dlp path's backoff, so
/// neither asks again for a while).
#[cfg(feature = "innertube")]
async fn premium_stream_url(video_id: &str, auth: &yutu_core::CookieAuth) -> PremiumStep {
    use yutu_core::premium_player::{self, PremiumMiss};
    if premium_player::backed_off() {
        return PremiumStep::AskYtdlp;
    }
    let started = std::time::Instant::now();
    let stream = match premium_player::resolve(video_id, auth, &player_cache_dir()).await {
        Ok(s) => s,
        Err(PremiumMiss::NotPremium) => {
            yutu_core::ytdlp::record_premium(auth, false);
            yutu_core::app_log::info(
                "yutu-stream",
                "signed-in account has no Premium audio; standard quality",
            );
            return PremiumStep::Standard;
        }
        Err(PremiumMiss::NoPremiumAudio) => return PremiumStep::Standard,
        Err(PremiumMiss::Engine(e)) => {
            yutu_core::app_log::info(
                "yutu-stream",
                format_args!("native Premium resolve of {video_id} failed ({e})"),
            );
            return PremiumStep::AskYtdlp;
        }
    };
    if !stream_is_live(&stream.url, stream.content_length).await {
        premium_player::back_off("Premium stream URL refused");
        return PremiumStep::AskYtdlp;
    }
    yutu_core::ytdlp::record_premium(auth, true);
    yutu_core::app_log::info(
        "yutu-stream",
        format_args!(
            "Premium audio for {video_id}: itag 141 in {} ms",
            started.elapsed().as_millis()
        ),
    );
    PremiumStep::Url(stream.url)
}

/// Startup warm-up of the fast resolvers, off the window's path: the
/// anonymous visitor token (`direct`, skipped when an autoload is about
/// to fetch it anyway) and, for a signed-in session still owed Premium,
/// the preprocessed player, so the first song is one request.
#[cfg(feature = "innertube")]
pub(crate) async fn warm_resolvers(direct: bool) {
    let premium = tokio::task::spawn_blocking(|| {
        playback_session().is_some_and(|s| yutu_core::ytdlp::premium_pending(&s))
    })
    .await
    .unwrap_or(false);
    let premium_warm = async {
        if premium {
            yutu_core::premium_player::warm(player_cache_dir()).await;
        }
    };
    let direct_warm = async {
        if direct {
            yutu_core::direct_player::warm().await;
        }
    };
    tokio::join!(premium_warm, direct_warm);
}

/// Where the preprocessed player lives between launches.
#[cfg(feature = "innertube")]
pub(crate) fn player_cache_dir() -> std::path::PathBuf {
    std::path::PathBuf::from(crate::storage::data_dir()).join("player")
}

/// Fresh-URL warm-up, then the late-byte probe on files past 1 MiB:
/// true when the URL serves its first and last bytes (transport errors
/// fail open, like the warm-up).
#[cfg(feature = "innertube")]
async fn stream_is_live(url: &str, content_length: Option<u64>) -> bool {
    let warm = std::time::Duration::from_secs(STREAM_WARM_SECS);
    if yutu_player::warm_stream_url(url, warm).await.is_err() {
        return false;
    }
    match content_length.filter(|l| *l >= CUTOFF_PROBE_FROM) {
        Some(len) => !matches!(
            yutu_player::stream_serves_byte(url, len - 1).await,
            Ok(false)
        ),
        None => true,
    }
}

#[cfg(feature = "innertube")]
async fn direct_stream_url_inner(video_id: &str) -> Option<String> {
    use yutu_core::direct_player;
    if direct_player::backed_off() {
        return None;
    }
    let started = std::time::Instant::now();
    let stream = match direct_player::resolve(video_id).await {
        Ok(s) => s,
        Err(e) => {
            yutu_core::app_log::info(
                "yutu-stream",
                format_args!("direct resolve of {video_id} failed ({e}); using yt-dlp"),
            );
            return None;
        }
    };
    let warm = std::time::Duration::from_secs(STREAM_WARM_SECS);
    if let Err(e) = yutu_player::warm_stream_url(&stream.url, warm).await {
        yutu_core::app_log::info(
            "yutu-stream",
            format_args!("direct URL for {video_id} never went live ({e}); using yt-dlp"),
        );
        return None;
    }
    if let Some(len) = stream.content_length.filter(|l| *l >= CUTOFF_PROBE_FROM) {
        if let Ok(false) = yutu_player::stream_serves_byte(&stream.url, len - 1).await {
            direct_player::back_off("stream refused past 1 MiB on this network");
            return None;
        }
    }
    yutu_core::app_log::info(
        "yutu-stream",
        format_args!(
            "direct audio for {video_id}: itag {} in {} ms",
            stream.itag,
            started.elapsed().as_millis()
        ),
    );
    Some(stream.url)
}

/// [`resolve_video_blocking`] off the async workers. When it fails and
/// yt-dlp turns out to be outdated, waits for the update and tries once
/// more.
pub(crate) async fn resolve_video(
    video_id: String,
    height: u32,
) -> Result<(String, String), String> {
    let run = || {
        let id = video_id.clone();
        async move {
            tokio::task::spawn_blocking(move || resolve_video_blocking(&id, height))
                .await
                .map_err(|e| e.to_string())?
        }
    };
    match run().await {
        Err(_) if yutu_core::ytdlp_update::run_if_needed().await => run().await,
        result => result,
    }
}

/// Video and soundtrack URLs of a music video (blocking: yt-dlp runs),
/// as the account when YouTube turns anonymous requests away.
pub(crate) fn resolve_video_blocking(
    video_id: &str,
    height: u32,
) -> Result<(String, String), String> {
    let bin = yutu_core::find_yt_dlp().ok_or("yt-dlp not found")?;
    let session = playback_session();
    yutu_core::ytdlp::resolve_video_urls_with_session(&bin, video_id, height, session.as_ref())
        .map_err(|e| match session {
            Some(_) => format!("signed out and signed in both failed: {e}"),
            None => format!("no signed-in session to retry with: {e}"),
        })
}

/// The signed-in cookie session for playback, if any.
#[cfg(feature = "innertube")]
fn playback_session() -> Option<yutu_core::CookieAuth> {
    if !crate::storage::cookie_session_exists() {
        return None;
    }
    let header = crate::storage::load_cookie_header().ok()?;
    yutu_core::CookieAuth::from_header_str(&header).ok()
}

/// Offline builds have no sign-in, so playback is always anonymous.
#[cfg(not(feature = "innertube"))]
fn playback_session() -> Option<yutu_core::CookieAuth> {
    None
}

/// Best-effort warm-up on the bytes path: a still-refused URL falls
/// through to the fetch, whose 403 handling owns the fallback chain.
pub(crate) async fn warm_for_fetch(url: &str) {
    let _ =
        yutu_player::warm_stream_url(url, std::time::Duration::from_secs(STREAM_WARM_SECS)).await;
}

/// Real search over the live Innertube API: the web-style unfiltered
/// search (server relevance order for the All tab) plus one raw
/// filtered search per type (depth for the filter tabs, same `params`
/// the web client sends). Seven round trips in parallel, each failing
/// open; only a total failure errors. Uses the signed-in session when one exists
/// (the server then ranks like the logged-in web client, from the
/// account's own activity), else anonymous.
#[cfg(feature = "innertube")]
pub(crate) async fn live_search(query: &str) -> Result<Box<SearchBundle>, String> {
    use yutu_core::{raw_search_all, raw_search_filtered, SearchFilterKind};
    let auth = AppState::session_search_auth();
    let (all, songs, albums, artists, playlists, videos, featured) = tokio::join!(
        raw_search_all(query, &auth),
        raw_search_filtered(query, &auth, SearchFilterKind::Songs),
        raw_search_filtered(query, &auth, SearchFilterKind::Albums),
        raw_search_filtered(query, &auth, SearchFilterKind::Artists),
        raw_search_filtered(query, &auth, SearchFilterKind::Playlists),
        raw_search_filtered(query, &auth, SearchFilterKind::Videos),
        raw_search_filtered(query, &auth, SearchFilterKind::FeaturedPlaylists),
    );
    if [&songs, &albums, &artists, &playlists, &videos, &featured]
        .iter()
        .all(|r| r.is_err())
    {
        if let Err(e) = &all {
            return Err(e.clone());
        }
    }
    let all = all.unwrap_or_default();
    let filtered = SearchResults {
        tracks: songs.map(|s| s.tracks).unwrap_or_default(),
        albums: albums.map(|s| s.albums).unwrap_or_default(),
        artists: artists.map(|s| s.artists).unwrap_or_default(),
        playlists: playlists.map(|s| s.playlists).unwrap_or_default(),
        // The Videos tab lists videos only (an odd song row stays in
        // the Songs tab).
        videos: videos
            .map(|s| s.tracks.into_iter().filter(|t| t.is_video).collect())
            .unwrap_or_default(),
        featured_playlists: featured.map(|s| s.playlists).unwrap_or_default(),
    };
    // Either half backs the other: a failed raw response still leaves
    // server-ordered filtered shelves for All, and failed filtered
    // queries fall back to the raw shelves for the tabs.
    let all = if all_empty(&all) {
        all_from_filtered(&filtered)
    } else {
        all
    };
    let filtered = SearchResults {
        tracks: if filtered.tracks.is_empty() {
            all.tracks.clone()
        } else {
            filtered.tracks
        },
        albums: if filtered.albums.is_empty() {
            all.albums.clone()
        } else {
            filtered.albums
        },
        artists: if filtered.artists.is_empty() {
            all.artists.clone()
        } else {
            filtered.artists
        },
        playlists: if filtered.playlists.is_empty() {
            all.playlists.clone()
        } else {
            filtered.playlists
        },
        videos: if filtered.videos.is_empty() {
            all.tracks.iter().filter(|t| t.is_video).cloned().collect()
        } else {
            filtered.videos
        },
        featured_playlists: filtered.featured_playlists,
    };
    Ok(Box::new(SearchBundle { all, filtered }))
}

/// All response derived from filtered shelves (raw failure fallback):
/// per-type server order concatenated, no top hit.
#[cfg(feature = "innertube")]
pub(crate) fn all_from_filtered(filtered: &SearchResults) -> SearchAll {
    use yutu_core::MixedRef;
    let mut mixed = Vec::new();
    for t in &filtered.tracks {
        mixed.push(MixedRef {
            kind: 0,
            id: t.id.clone(),
        });
    }
    for a in &filtered.artists {
        mixed.push(MixedRef {
            kind: 1,
            id: a.id.clone(),
        });
    }
    for a in &filtered.albums {
        mixed.push(MixedRef {
            kind: 2,
            id: a.id.clone(),
        });
    }
    for p in &filtered.playlists {
        mixed.push(MixedRef {
            kind: 3,
            id: p.id.clone(),
        });
    }
    SearchAll {
        top: None,
        tracks: filtered.tracks.clone(),
        artists: filtered.artists.clone(),
        albums: filtered.albums.clone(),
        playlists: filtered.playlists.clone(),
        mixed,
        ..SearchAll::default()
    }
}

/// Fetch one remote playlist (search result, Home card) into playable
/// tracks: the click path behind playlist heroes, rows and cards. As the
/// saved session first, so private "Made for you" lists (Recaps, mixes)
/// read like on YouTube Music; anonymous when signed out, or when the
/// session read fails or comes back empty.
#[cfg(feature = "innertube")]
pub(crate) async fn live_playlist_tracks(id: &str) -> Result<Vec<Track>, String> {
    use yutu_core::InnertubeBackend;
    let signed = match crate::AppState::session_backend().await {
        Ok(backend) => Some(backend.playlist_tracks(id).await),
        Err(_) => None,
    };
    match signed {
        Some(Ok(tracks)) if !tracks.is_empty() => Ok(tracks),
        signed => {
            let anon = InnertubeBackend::connect_anonymous().await?;
            match anon.playlist_tracks(id).await {
                Ok(tracks) if tracks.is_empty() => signed.unwrap_or(Ok(tracks)),
                Ok(tracks) => Ok(tracks),
                Err(e) => match signed {
                    Some(Ok(tracks)) => Ok(tracks),
                    _ => Err(e),
                },
            }
        }
    }
}

/// Hydrate one bare id (liked/history rows from installs that only
/// stored ids, or catalog rows missing art) into a full Track: a
/// watch-playlist probe whose panel contains the seed, keeping only the
/// exact-id match (neighbours stay out so a small lazy batch never
/// explodes into 100+ rows of DB writes + art).
#[cfg(feature = "innertube")]
pub(crate) async fn hydrate_one(id: String) -> Vec<Track> {
    use yutu_core::InnertubeBackend;
    let Ok(backend) = InnertubeBackend::connect_anonymous().await else {
        return Vec::new();
    };
    match backend.recommendations_for(&id).await {
        Ok(tracks) => tracks.into_iter().filter(|t| t.id == id).collect(),
        Err(e) => {
            yutu_core::app_log::warn("yutu-hydrate", format_args!("{id}: {e}"));
            Vec::new()
        }
    }
}

/// Offline builds cannot hydrate (no Innertube): the SQLite track cache
/// is the only source, so callers just get nothing new.
#[cfg(not(feature = "innertube"))]
pub(crate) async fn hydrate_one(_id: String) -> Vec<Track> {
    Vec::new()
}

/// Resolve a video ID to bytes. yt-dlp goes first (maintained decipher, no
/// feature gate, license-clean); then the raw WEB_REMIX probes with sidecar
/// mint + retry on PO-gating. A bare-URL 403 retries once with a freshly
/// resolved URL (Google edges transiently reject single URL instances),
/// then falls back to a direct sidecar fetch (memory-only) (`-o -`, whose own HTTP
/// stack handles the headers/retries a bare GET lacks).
pub(crate) async fn resolve_and_fetch(video_id: &str) -> Result<Vec<u8>, String> {
    let bin = yt_dlp_bin().await;
    #[cfg(feature = "innertube")]
    if let Some(url) = direct_stream_url(video_id, bin.is_some()).await {
        match yutu_player::fetch_bytes(&url).await {
            Ok(bytes) => return Ok(bytes),
            Err(e) => yutu_core::app_log::warn(
                "yutu-stream",
                format_args!("direct URL fetch failed ({e}); using yt-dlp"),
            ),
        }
    }
    if let Some(bin) = bin {
        let resolved = ytdlp_resolve(&bin, video_id).await;
        if let Ok(url) = &resolved {
            warm_for_fetch(url).await;
        }
        match resolved {
            Ok(url) => match yutu_player::fetch_bytes(&url).await {
                Ok(bytes) => return Ok(bytes),
                Err(first) => {
                    let msg = first.to_string();
                    if msg.contains("403") {
                        yutu_core::app_log::warn(
                            "yutu-stream",
                            format_args!("chunked fetch 403 ({msg}); re-resolving once"),
                        );
                        if let Ok(fresh) = ytdlp_resolve(&bin, video_id).await {
                            warm_for_fetch(&fresh).await;
                            if let Ok(bytes) = yutu_player::fetch_bytes(&fresh).await {
                                return Ok(bytes);
                            }
                        }
                        yutu_core::app_log::warn(
                            "yutu-stream",
                            "fresh URL also failed; yt-dlp direct fetch (memory-only)",
                        );
                        let (b, id) = (bin.clone(), video_id.to_string());
                        let direct = tokio::task::spawn_blocking(move || {
                            yutu_core::download_audio_bytes(&b, &id).map_err(|e| e.to_string())
                        })
                        .await
                        .unwrap_or_else(|e| Err(format!("direct fetch stopped: {e}")));
                        match direct {
                            Ok(bytes) => return Ok(bytes),
                            Err(e) => {
                                yutu_core::app_log::warn(
                                    "yutu-stream",
                                    format_args!("yt-dlp fetch failed ({e}); trying raw probes"),
                                );
                            }
                        }
                    } else {
                        yutu_core::app_log::warn(
                            "yutu-stream",
                            format_args!("yt-dlp path failed ({msg}); trying raw probes"),
                        );
                    }
                }
            },
            Err(e) => {
                yutu_core::app_log::warn(
                    "yutu-stream",
                    format_args!("yt-dlp path failed ({e}); trying raw probes"),
                );
            }
        }
    }
    resolve_via_raw(video_id).await
}

/// Raw-probe path (needs the `innertube` feature): anonymous connect,
/// fallback chain, sidecar mint + `poToken` retry on PO-gating.
#[cfg(feature = "innertube")]
pub(crate) async fn resolve_via_raw(video_id: &str) -> Result<Vec<u8>, String> {
    use yutu_core::{InnertubeBackend, StreamError, StreamRequest};
    let backend = InnertubeBackend::connect_anonymous().await?;
    let mut req = StreamRequest::new(video_id);
    match backend.resolve_stream(&mut req).await {
        Ok(url) => yutu_player::fetch_bytes(&url)
            .await
            .map_err(|e| e.to_string()),
        Err(StreamError::PoTokenRequired { .. }) => {
            let Some(bin) = yutu_core::find_botguard_bin() else {
                return Err("PO token required and rustypipe-botguard is not installed.".into());
            };
            let mut retry = StreamRequest::new(video_id);
            let resolved = backend
                .resolve_stream_with_sidecar(&mut retry, &bin)
                .await
                .map_err(|e| format!("{e}: {}", e.hint()))?;
            match yutu_player::fetch_bytes(&resolved.url).await {
                Ok(bytes) => Ok(bytes),
                Err(first) => match resolved.pot_token {
                    Some(pot) => {
                        let sep = if resolved.url.contains('?') { '&' } else { '?' };
                        let url = format!("{}{}pot={}", resolved.url, sep, pot);
                        yutu_player::fetch_bytes(&url)
                            .await
                            .map_err(|e| e.to_string())
                    }
                    None => Err(first.to_string()),
                },
            }
        }
        Err(e) => Err(format!("{e}: {}", e.hint())),
    }
}
