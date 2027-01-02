//! yutu-ui layout: split from lib.rs (no behavior change).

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

/// App version from the package manifest (About section, one place).
pub(crate) const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
/// Project home (About section link, one place).
pub(crate) const GITHUB_URL: &str = "https://github.com/Yandall/yutu-mux";

/// Fixed row/card heights: every card and row keeps one height and long
/// names truncate with an ellipsis instead of stretching the container.
/// Containers pair these with `.clip(true)` as a backstop, so even an
/// untruncated overflow can never move its neighbours.
/// One size for every card (home shelves, search grids, artist pages,
/// skeletons): width and height follow the art (8px padding around
/// it, two label lines below).
pub(crate) const HOME_PICK_ART: f32 = 180.0;
pub(crate) const HOME_CARD_W: f32 = HOME_PICK_ART + 16.0;
/// Gap between the cards of a strip.
pub(crate) const HOME_CARD_GAP: f32 = 10.0;
pub(crate) const HOME_CARD_H: f32 = HOME_PICK_ART + 60.0;
/// Card label budgets (chars) for the title (13px) and subtitle (11px)
/// lines at [`HOME_CARD_W`].
pub(crate) const CARD_TITLE_CHARS: usize = 25;
pub(crate) const CARD_SUB_CHARS: usize = 28;
/// Unified search list cap (songs + albums + artists mixed): the page
/// stays fast while every type keeps its head results visible.
pub(crate) const MIXED_SEARCH_CAP: usize = 30;
/// Search All tab: songs listed beside the top result (wide content).
pub(crate) const SEARCH_SIDE_MAX: usize = 5;
/// Content width from which the top result sits beside its songs
/// (narrower stacks them).
pub(crate) const SEARCH_SPLIT_MIN: f32 = 640.0;
/// Top result card height beside its songs: exactly the side rows.
pub(crate) const SEARCH_TOP_H: f32 = SEARCH_SIDE_MAX as f32 * ROW_PITCH - 2.0;
/// Top result art in the tall card.
pub(crate) const SEARCH_TOP_ART: f32 = 120.0;
/// Top result card width range (a share of the content width).
pub(crate) const SEARCH_TOP_MIN_W: f32 = 320.0;
pub(crate) const SEARCH_TOP_MAX_W: f32 = 460.0;
/// Search section heading row ("Songs ... Show all"), fixed so the art
/// slots know where rows start.
pub(crate) const SEARCH_HEAD_H: f32 = 32.0;
/// Gap under a heading row, and between sections.
pub(crate) const SEARCH_HEAD_GAP: f32 = 10.0;
pub(crate) const SEARCH_SECTION_GAP: f32 = 28.0;
/// Gap between the chip row and the results.
pub(crate) const SEARCH_CHIPS_GAP: f32 = 14.0;
/// Column gap of the two-column song/video rows.
pub(crate) const SEARCH_GRID_GAP: f32 = 12.0;
/// Width held back from a narrow column's title budget: the per-char
/// estimate runs wide on short columns, which clipped a last glyph
/// instead of ellipsizing.
pub(crate) const SEARCH_BUDGET_SLACK: f32 = 40.0;
/// Breathing room below the home pick strip: the floating horizontal
/// scrollbar sits on the strip's bottom edge, clear of the cards above
/// and the next section below.
pub(crate) const HOME_STRIP_GAP: f32 = 14.0;
pub(crate) const TRACK_ROW_H: f32 = 56.0;
/// Album page song row: one text line and no art, so slimmer than
/// [`TRACK_ROW_H`].
pub(crate) const ALBUM_ROW_H: f32 = 48.0;
/// Album row number cell (doubles as the hover play target).
pub(crate) const ALBUM_NUM_W: f32 = 28.0;
/// Sort selector width on playlist detail: fits the longest pick
/// ("Newest first" at button weight) so the `...` trigger never shifts
/// when the pick changes.
pub(crate) const SORT_BUTTON_W: f32 = 144.0;
/// Context menu item height (icon 14 + 14px text at 1.3 line height +
/// 8px padding each side, rounded up): fixed so every menu row keeps
/// one height.
pub(crate) const MENU_ROW_H: f32 = 36.0;
/// Divider between context menu groups (4px air, 1px line, 4px air):
/// fixed for the same reason as `MENU_ROW_H`.
pub(crate) const MENU_DIVIDER_H: f32 = 9.0;
/// Selector menu cap (total card height incl. padding): long pickers
/// (system fonts) stop here and scroll instead of stretching the
/// overlay past the viewport.
pub(crate) const SELECT_MENU_MAX_H: f32 = 320.0;
pub(crate) const SUGGEST_ROW_H: f32 = 44.0;
/// Result rows in the search popup (link rows, top results).
pub(crate) const POPUP_HITS: usize = 5;
/// Recent searches listed under the empty, focused search box.
pub(crate) const HISTORY_SUGGEST_MAX: usize = 10;
/// Queue row height: fits a wrapped 2-line title plus the artist line
/// with room to spare (2 x 12px x 1.25 + 2px gap + 11px x 1.25 +
/// 16px row padding = 61.75px, rounded up). Anything shorter clips
/// the artist on long titles (the row clips instead of growing).
pub(crate) const QUEUE_ROW_H: f32 = 64.0;
/// Right cell of a queue panel row: the duration, or remove (17px)
/// and `⋮` (27px) on hover.
pub(crate) const QUEUE_ROW_END_W: f32 = 44.0;
/// Panel padding, art, gaps and the fixed right end around the title
/// of an autoplay row.
pub(crate) const AUTO_ROW_CHROME: f32 = 136.0;
/// Lazy art sweep: viewport overscan each side (absorbs header-height
/// estimates and fast scrolls), scroll buckets plus minimum gap (scroll
/// storms collapse), fetch cap per sweep.
pub(crate) const ART_OVERSCAN_PX: f32 = 480.0;
pub(crate) const ART_BUCKET_PX: f32 = 120.0;
pub(crate) const ART_SWEEP_MIN_MS: u128 = 250;
pub(crate) const ART_SWEEP_CAP: usize = 48;
/// In-flight fetch ceiling (sweeps pause past it; completions chain).
pub(crate) const ART_INFLIGHT_CAP: usize = 48;
/// In-memory handle cap (evicted entries re-resolve from disk, which
/// the cache keeps, so dropping here never blanks rows). Sized for one
/// viewport plus overscan: visible covers decode once, the rest reads
/// from disk on scroll (cheap) instead of pinning decoded textures.
pub(crate) const ART_MEM_CAP: usize = 128;
/// Playback history cap (drives Home picks, which read the last 8):
/// very long sessions must not grow it without bound.
pub(crate) const HISTORY_CAP: usize = 500;
/// Full timestamped history cap (drives the History page): bounds the
/// in-memory list while the database keeps every play ever.
/// Sized for years of listening; the page renders it grouped.
pub(crate) const HISTORY_FULL_CAP: usize = 5000;
/// History page render window (newest first; "Show more" pages in the
/// rest). Full rows cost ~7 widgets each on every view build, so an
/// uncapped multi-thousand log stalls frames (measured ~65ms/build
/// at 5000 rows against a 16ms frame budget).
pub(crate) const HISTORY_PAGE_SIZE: usize = 100;
/// How often an open History page re-reads the account's YouTube Music
/// history (plays from other devices show up within this).
#[cfg(feature = "innertube")]
pub(crate) const SERVER_HISTORY_REFRESH_SECS: u64 = 120;
/// Lyrics cache cap (entries are KBs of text; a dropped half refetches
/// on demand, never in a loop: plays fetch once per need).
pub(crate) const LYRICS_CACHE_CAP: usize = 100;
/// Manual lyrics-provider pins cap (track ids pinned to strict display
/// by the stepper; a dropped pin simply falls back to automatic).
pub(crate) const LYRICS_MANUAL_CAP: usize = 200;
/// Tie order of the automatic lyrics pick (equal richness): Better
/// Lyrics first (often richer timing), YouTube Music last.
pub(crate) const LYRICS_AUTO_ORDER: [LyricsProvider; 3] = [
    LyricsProvider::BetterLyrics,
    LyricsProvider::Lrclib,
    LyricsProvider::YouTubeMusic,
];
/// How long the automatic lyrics pick waits for a provider still in
/// flight that could beat the richest one already here (word-by-word
/// lyrics never wait). Past it the best so far shows, and a richer
/// late answer still takes over.
pub(crate) const LYRICS_AUTO_WAIT: std::time::Duration = std::time::Duration::from_millis(2500);
/// Resolved stream-URL cap (entries expire in hours; the sweep below
/// drops the dead ones first).
pub(crate) const URL_CACHE_CAP: usize = 200;
/// On-disk art cache cap (LRU by mtime, pruned at most every interval).
pub(crate) const ART_CACHE_MAX_BYTES: u64 = 150 * 1024 * 1024;
pub(crate) const ART_PRUNE_MIN_SECS: u64 = 300;
/// Image cache time-to-live, both tiers: covers older than a day read
/// as missing and are refetched on demand, so browsing history never
/// pins disk (or memory) past a day. Absolute from fetch time: hits
/// do not extend it (wall-clock mtimes are unreliable for atime).
pub(crate) const ART_CACHE_TTL_SECS: u64 = 24 * 60 * 60;
/// Resolve attempts per load before skipping ahead (initial load
/// plus retries): transient yt-dlp/network flakes recover, dead
/// tracks fail over fast instead of hanging the queue.
pub(crate) const MAX_RESOLVE_ATTEMPTS: u8 = 3;
/// A stream-URL resolve that outlives this never returns: the timeout
/// error flows through the normal retry path instead of wedging the
/// loader on a hung yt-dlp. Generous: healthy resolves take seconds
/// (worst case: pinned client fails, default set, then URL warm-up).
pub(crate) const RESOLVE_TIMEOUT_SECS: u64 = 20;
/// Whole budget of the direct resolver (token, `player` request, URL
/// warm-up, late-byte probe): healthy runs take well under a second,
/// and a stalled one must leave yt-dlp most of [`RESOLVE_TIMEOUT_SECS`].
#[cfg(feature = "innertube")]
pub(crate) const DIRECT_RESOLVE_BUDGET_SECS: u64 = 7;
/// Whole budget of the native Premium resolver: a song takes about a
/// second, the first after a new player version a few more (download
/// and preprocessing); a stalled one still leaves yt-dlp's signed-in
/// run time inside [`RESOLVE_TIMEOUT_SECS`].
#[cfg(feature = "innertube")]
pub(crate) const PREMIUM_RESOLVE_BUDGET_SECS: u64 = 10;
/// Prefetch the next song once the current one has played this long:
/// early enough to be warm for any skip, late enough that songs flicked
/// past never fire one.
pub(crate) const PREFETCH_AFTER_SECS: f64 = 5.0;
/// A cached or prefetched URL counts as fresh only with this much life
/// left (a stale URL fails slow in mpv; re-resolving is fast).
pub(crate) const URL_FRESH_MARGIN_SECS: u64 = 60;
/// Longest wait for a fresh stream URL to stop answering 403 (seen:
/// up to ~3.5s on yt-dlp's `tv_samsung` client URLs).
pub(crate) const STREAM_WARM_SECS: u64 = 6;
/// An mpv stream load that is idle this long after `loadfile` without
/// any audible playback never opened (`loadfile` is async, so an edge
/// refusal never reaches the call site): retry it like a failed resolve.
pub(crate) const STREAM_OPEN_GRACE: std::time::Duration = std::time::Duration::from_millis(2500);
/// Same backstop for full-fetch resolves (slow networks fetch
/// for minutes legitimately, so this only catches true stalls).
pub(crate) const RESOLVE_BYTES_TIMEOUT_SECS: u64 = 300;
/// Back-button threshold in seconds: past this the button restarts
/// the song from 00:00 (instant seek, no reload); inside it the
/// previous song plays instead.
pub(crate) const PREV_RESTART_SECS: f64 = 3.0;
/// Divider pitch between uniform rows (1px hairline + 2px breathing
/// room each side, never trailing): row height + 5.
pub(crate) const DIVIDER_PX: f32 = 5.0;
/// Drawer lyrics follow geometry (estimates: verses wrap, so exact
/// per-row heights are unknowable; every constant mirrors its view
/// builder, and error only shifts the center, never loses the verse).
/// Hero block above the lyrics: 300 art + 24/15/12 titles at default
/// line height + like row + spacings.
/// Scrollable id for the drawer lyrics pane (follow snap target).
pub(crate) const LYRICS_SCROLL_ID: &str = "drawer-lyrics";
/// Scrollable id for the expanded queue list (scroll kept across
/// rail collapse / hover expand).
/// Below this panel width the queue draws the thumbnail rail.
pub(crate) const QUEUE_RAIL_CUTOFF_W: f32 = 140.0;
pub(crate) const QUEUE_SCROLL_ID: &str = "queue-list";
/// The center page body scrollable (playlist pages, Favorites).
pub(crate) const BODY_SCROLL_ID: &str = "page-body";
/// Drag edge auto-scroll: a live row drag whose cursor sits within this
/// many px of the list's top or bottom edge (or past it, over the
/// header or player bar) scrolls the list toward that edge, so long
/// lists reorder without a scroll gesture mid-drag (trackpads).
pub(crate) const DRAG_EDGE_ZONE_PX: f32 = 56.0;
/// Edge auto-scroll speed at the very edge and beyond (px per second);
/// it ramps up from zero across the zone.
pub(crate) const DRAG_EDGE_MAX_SPEED: f32 = 900.0;
/// Provider stepper label box: fits "YouTube Music" at 12px with
/// headroom for wider display fonts, so the `< >` arrows never drift
/// when the provider changes. Text centers inside.
pub(crate) const LYRICS_PROVIDER_LABEL_W: f32 = 104.0;
/// Estimated hero block height (see sum above).
pub(crate) const LYRIC_HERO_H: f32 = 428.0 + HERO_ART_SHADOW_PAD;
/// Room above the Now Playing cover for its drop shadow.
pub(crate) const HERO_ART_SHADOW_PAD: f32 = 16.0;
/// Hero-to-lyrics column spacing.
pub(crate) const LYRIC_LIST_GAP: f32 = 16.0;

/// Where the followed verse settles in the lyrics viewport, as a
/// fraction of its height from the top (upper third, so more of the
/// verses to come show below it).
pub(crate) const LYRIC_ANCHOR_FRAC: f32 = 1.0 / 3.0;
/// Stanza separator height (plus the row spacing around it).
pub(crate) const LYRIC_GAP_H: f32 = 10.0;
/// Lyric button vertical padding (4 top + 4 bottom).
pub(crate) const LYRIC_BTN_PAD: f32 = 8.0;
/// Now Playing / Lyrics page text scale over the mini player's lyric
/// sizes (`mini_player::verse_style`): same proportions, larger for
/// the bigger view.
pub(crate) const LYRICS_VIEW_SCALE: f32 = 1.35;
/// Now Playing verse fade: full opacity within this fraction of the
/// room between the follow anchor and each edge, easing to the floor
/// at the edges.
pub(crate) const LYRIC_FADE_START: f32 = 0.2;
/// Opacity factor left at the viewport's top and bottom edges.
pub(crate) const LYRIC_FADE_FLOOR: f32 = 0.08;
/// Even opacity of lyrics with no current line (unsynced text, or a
/// song that is not playing): between the synced current line and its
/// neighbors, so the text reads without any line looking highlighted.
pub(crate) const STATIC_LYRIC_ALPHA: f32 = 0.85;
/// Horizontal chrome beside lyric text (8px button padding; lines are
/// centered with no icon rail, in the mini player's style).
pub(crate) const LYRIC_ROW_CHROME: f32 = 8.0;
/// Window chrome above the drawer viewport (header + player).
pub(crate) const LYRIC_VIEWPORT_PAD: f32 = 260.0;
/// Any user scroll disengages follow (glide echoes match the command
/// exactly, so they never trip it); scrolling back near the live
/// target re-engages.
pub(crate) const LYRIC_RESUME_PX: f32 = 120.0;
/// Most follow scroll commands kept waiting for their echo (a long
/// stall queues one per glide tick; past this the oldest drop).
pub(crate) const LYRICS_CMDS_CAP: usize = 256;
/// Sidebar sync spinner frames (verbatim loader glyph, one rotation
/// step each): 60 steps at the ~60fps `Animate` tick is one turn/sec.
pub(crate) const SPINNER_STEPS: usize = 60;
/// Shared lazy-art geometry: body padding, uniform row pitch (52px
/// rows + 2px spacing), card grid pitch (card height + 10px wrap
/// spacing). Declared once so slot math cannot drift per call site.
pub(crate) const BODY_PAD: f32 = 20.0;
pub(crate) const ROW_PITCH: f32 = TRACK_ROW_H + 2.0;
pub(crate) const GRID_PITCH: f32 = HOME_CARD_H + 10.0;
/// Scrollbar fade: idle delay before the fade starts plus the per-tick
/// step (~8 frames on the Animate tick, matching panel glides).
pub(crate) const SCROLL_FADE_DELAY_MS: u64 = 700;
pub(crate) const SCROLL_FADE_STEP: f32 = 0.12;

/// Hover hysteresis grace (px): how far outside the expanded panel the
/// cursor may roam before an unpinned sidebar collapses.
pub(crate) const SIDEBAR_GRACE: f32 = 16.0;
/// Same contract for the right panel (measured from the window edge).
pub(crate) const RIGHT_GRACE: f32 = 16.0;
/// Collapsed right rail width; the expand zone starts just outside it.
pub(crate) const RIGHT_RAIL_W: f32 = 56.0;
/// How far outside the collapsed rail the expand zone reaches.
pub(crate) const RIGHT_EXPAND_GRACE: f32 = 8.0;
/// Collapsed rail thumb size (matches the thumb_sized call below).
pub(crate) const RAIL_THUMB_PX: f32 = 32.0;
/// Collapsed rail pitch per thumb (thumb plus button padding plus wrapper
/// padding plus column spacing). Idle and live share the same outer box
/// (transparent vs red border) so the pitch never shifts on highlight.
pub(crate) const RAIL_ITEM_PITCH: f32 = RAIL_THUMB_PX + 4.0 + 2.0 + 6.0;
/// Collapsed rail vertical chrome (outer padding plus base spacing plus
/// rail padding). Subtracted with the player reserve to size the fill.
pub(crate) const RAIL_CHROME_PX: f32 = 48.0;
/// Collapsed rail capacity bounds: never fewer than the old fixed 6,
/// never more than a 4K-tall window could show.
pub(crate) const RAIL_MIN_CAP: usize = 6;
pub(crate) const RAIL_MAX_CAP: usize = 50;
/// Bottom strip reserved for the player bar: sidebar hover expand never
/// fires from inside this zone. Measured: status line (~16) + control
/// row (~50) + player padding (2x10) + spacings (~16) with margin.
/// The stacked minimal player is taller (see player_zone_h).
pub(crate) const PLAYER_ZONE_H: f32 = 105.0;
/// Minimal stacked player reserve (4 rows + status + padding).
pub(crate) const PLAYER_ZONE_MINIMAL_H: f32 = 150.0;
/// Player breakpoints on window width: single row down to 700,
/// tight single row down to 600 (below it the title had no room),
/// stacked below that.
pub(crate) const PLAYER_COMPACT_BELOW: f32 = 700.0;
pub(crate) const PLAYER_MINIMAL_BELOW: f32 = 600.0;

/// Player bar layout mode (responsive narrow/medium/wide).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PlayerLayout {
    Wide,
    Compact,
    Minimal,
}

/// Window width to player layout (pure helper, unit-tested).
pub(crate) fn player_layout_mode(window_width: f32) -> PlayerLayout {
    if window_width < PLAYER_MINIMAL_BELOW {
        PlayerLayout::Minimal
    } else if window_width < PLAYER_COMPACT_BELOW {
        PlayerLayout::Compact
    } else {
        PlayerLayout::Wide
    }
}

/// Window layout breakpoints (window width): side panels drop to
/// drawers below `LAYOUT_NARROW_BELOW`, to overlay rails below
/// `LAYOUT_MEDIUM_BELOW`, and grow from `LAYOUT_WIDE_FROM` up.
pub(crate) const LAYOUT_NARROW_BELOW: f32 = 800.0;
pub(crate) const LAYOUT_MEDIUM_BELOW: f32 = 1100.0;
pub(crate) const LAYOUT_WIDE_FROM: f32 = 1600.0;
/// Side panel widths: library rail / full / wide, queue full / wide
/// (the queue rail is `RIGHT_RAIL_W`).
pub(crate) const SIDEBAR_RAIL_W: f32 = 56.0;
pub(crate) const SIDEBAR_FULL_W: f32 = 235.0;
pub(crate) const SIDEBAR_WIDE_W: f32 = 260.0;
pub(crate) const RIGHT_FULL_W: f32 = 285.0;
pub(crate) const RIGHT_WIDE_W: f32 = 320.0;
/// Smallest window the app accepts: below this nothing has room.
pub(crate) const MIN_WINDOW_W: f32 = 360.0;
pub(crate) const MIN_WINDOW_H: f32 = 480.0;
/// Base window padding (left + right) and the row gap beside a side
/// panel slot. Shared by every center-width formula.
/// (Normal density: see [`window_pad_x`] / [`panel_gap`].)
pub(crate) const WINDOW_PAD_X: f32 = 16.0;
pub(crate) const PANEL_GAP: f32 = 8.0;

/// macOS main window: no title bar band, the content runs under a
/// transparent title bar with the traffic lights in its top-left corner
/// (`window_settings`).
pub(crate) const MAC_TITLEBAR: bool = cfg!(target_os = "macos");
/// Smallest top padding under the transparent title bar: the traffic
/// lights sit in this strip, and the header and both panels start
/// below it at the same height (never one panel lower than the other).
pub(crate) const MAC_TOP_PAD: f32 = 34.0;

/// Close button's left edge inside the left panel (its content inset),
/// so the traffic lights line up with the panel below them.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) const MAC_LIGHTS_IN_PANEL: f32 = 10.0;

/// Where the traffic lights go, in points from the window's left edge:
/// the left panel's edge (window side padding `side`) plus
/// `MAC_LIGHTS_IN_PANEL`, times the UI scale (`scale`).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn traffic_lights_x(side: f32, scale: f32) -> f32 {
    (side + MAC_LIGHTS_IN_PANEL) * scale
}

/// Window top padding for a theme's `top`, raised on macOS
/// (`mac_titlebar`) to clear the traffic lights.
pub(crate) fn titlebar_top_pad(top: f32, mac_titlebar: bool) -> f32 {
    if mac_titlebar {
        top.max(MAC_TOP_PAD)
    } else {
        top
    }
}

/// Window edge padding (each side and bottom), top padding and the gap
/// between the main parts, for the theme's `layout.density`.
pub(crate) fn density_pads() -> (f32, f32, f32) {
    use yutu_core::theme_style::Density;
    let (side, top, gap) = match tk().density {
        // Edge to edge (a sliver of top room keeps the header off the
        // window's edge).
        Density::Flush => (0.0, 4.0, 0.0),
        Density::Compact => (4.0, 10.0, 4.0),
        Density::Normal => (WINDOW_PAD_X / 2.0, 16.0, PANEL_GAP),
        Density::Roomy => (14.0, 22.0, 14.0),
    };
    (side, titlebar_top_pad(top, MAC_TITLEBAR), gap)
}

/// Window padding, left + right.
pub(crate) fn window_pad_x() -> f32 {
    2.0 * density_pads().0
}

/// Gap beside a side panel slot and between the body and the player.
pub(crate) fn panel_gap() -> f32 {
    density_pads().2
}
/// Center width below which the header drops its back/forward arrows.
pub(crate) const HEADER_ARROWS_MIN_CENTER: f32 = 480.0;
/// Wide-mode body cap (Normal keeps `CENTER_MAX_W`): exactly seven
/// whole cards of a strip, none cut off at the edge.
pub(crate) const CENTER_MAX_W_WIDE: f32 =
    7.0 * HOME_CARD_W + 6.0 * HOME_CARD_GAP + 2.0 * BODY_PAD_X;
/// Now Playing two-column layout: hero column width (300px art plus
/// breathing room), the gap to the lyrics, the narrowest lyrics column
/// worth putting beside the art, and the body height the fixed hero
/// (art, titles, heart) needs to stay whole. Below either, the page
/// stacks the art above the lyrics.
pub(crate) const NP_HERO_COL_W: f32 = 320.0;
pub(crate) const NP_COL_GAP: f32 = 40.0;
pub(crate) const NP_LYRICS_MIN_W: f32 = 300.0;
pub(crate) const NP_TWO_COL_MIN_CONTENT: f32 = NP_HERO_COL_W + NP_COL_GAP + NP_LYRICS_MIN_W;
pub(crate) const NP_TWO_COL_MIN_BODY_H: f32 = 540.0;
/// Now Playing cover size at scale 1 (stacked layout).
pub(crate) const NP_ART: f32 = 300.0;
/// Two-column Now Playing split: the cover (with its gaps) takes up to
/// this share of the sheet width, the lyrics the rest.
pub(crate) const NP_HERO_SHARE: f32 = 0.4;
/// Two-column Now Playing horizontal gaps: sheet edge to cover, cover
/// to lyrics column, lyrics column to the right edge. Fixed at every
/// window size.
pub(crate) const NP_EDGE_GAP: f32 = 64.0;
/// Now Playing sheet padding around its content (`drawer_sheet`).
pub(crate) const NP_SHEET_PAD: f32 = 16.0;
/// Gap around the tab strip at the bottom (`now_playing.tabs`), and the
/// room a cover leaves beside it.
pub(crate) const NP_STRIP_GAP: f32 = 12.0;
/// Two columns: gap between the Up next / Comments / Related content
/// and the sheet's right edge (the floating scrollbar sits in it).
pub(crate) const NP_TAB_EDGE: f32 = 8.0;
/// Height under the cover for the top pad, shadow room, titles and
/// heart at scale 1 (grows with the scale): the cover never pushes
/// them out of a short body.
pub(crate) const NP_HERO_TEXT_H: f32 = 200.0;
/// The same without the song text (`now_playing.info = false`): the
/// sheet's header and padding, the body's top pad and the shadow's.
/// A cover taller than what is left would show bars beside it.
pub(crate) const NP_HERO_BARE_H: f32 = 148.0;
/// Title, artist and album, one line each, at scale 1.
const NP_HERO_LINES_H: f32 = 96.0;
/// Two-column Now Playing grows past this content size (hero + gap +
/// full 640px lyrics column wide, art + titles + room tall) ...
pub(crate) const NP_SCALE_BASE_W: f32 = 1000.0;
pub(crate) const NP_SCALE_BASE_H: f32 = 640.0;
/// ... up to this factor (art 300 -> 510).
pub(crate) const NP_SCALE_MAX: f32 = 1.7;
/// Share of the Now Playing scale the lyric text follows.
pub(crate) const NP_TEXT_GROWTH: f32 = 0.6;
/// Now Playing backdrop: downscale edge (pixels) and cache size.
pub(crate) const ART_BLUR_PX: u32 = 8;
/// Its side where the theme sets the blur itself: enough to tell shapes
/// apart (36 KB a cover).
pub(crate) const ART_BLUR_SHARP_PX: u32 = 96;
pub(crate) const ART_BLUR_CAP: usize = 256;
/// Library playlist glows decoded ahead per Tick.
pub(crate) const BLUR_PREFETCH_PER_TICK: usize = 4;
/// Collection page backdrop band height and cover strength.
pub(crate) const PAGE_BACKDROP_H: f32 = 460.0;
pub(crate) const PAGE_BACKDROP_OPACITY: f32 = 0.65;
/// Stacked player: horizontal chrome beside the title (art, padding,
/// heart, menu, cast, mini player and Now Playing buttons).
pub(crate) const MINI_INFO_CHROME: f32 = 272.0;
/// Player bar volume card: vertical slider height.
pub(crate) const VOLUME_POPUP_SLIDER_H: f32 = 120.0;
/// Volume card: narrowest content column (room for the slider handle).
pub(crate) const VOLUME_CARD_MIN_CONTENT_W: f32 = 28.0;
/// Mute button width: 18px `ctrl_box` + 6px padding per side.
pub(crate) const MUTE_BUTTON_W: f32 = 30.0;
/// Side slot width in the stacked player: holds the time labels on the
/// seek row and the mute button on the volume row, so both bars line up.
pub(crate) const MINI_SIDE_W: f32 = 40.0;
/// Content width below which album/artist headers stack, and the
/// stacked art size.
pub(crate) const HERO_STACK_BELOW: f32 = 560.0;
pub(crate) const HERO_STACKED_ART: f32 = 140.0;
/// Artist banner: height as a share of the content width, clamped.
pub(crate) const ARTIST_BANNER_RATIO: f32 = 0.34;
pub(crate) const ARTIST_BANNER_MIN_H: f32 = 170.0;
pub(crate) const ARTIST_BANNER_MAX_H: f32 = 360.0;
/// Width the banner image is fetched at (its aspect kept).
pub(crate) const ARTIST_BANNER_FETCH_W: u32 = 1440;
/// Lyrics follow never resumes while the drawer sits within this many
/// pixels of the top (the user scrolled up on purpose).
pub(crate) const LYRIC_TOP_HOLD_PX: f32 = 8.0;
/// Library panel height below which the whole panel scrolls (fixed
/// header, nav and new-playlist button plus ~3 playlist rows).
pub(crate) const SIDEBAR_SHORT_BELOW: f32 = 540.0;
/// Header control height: pills, pill inputs and round buttons share
/// it (the 20px button radius makes a 40px button a true circle).
pub(crate) const PILL_H: f32 = 40.0;
/// Pill input vertical padding (line height fills the rest).
pub(crate) const PILL_INPUT_PAD_Y: f32 = 10.0;
/// Playlist header cover edge (side-by-side layout).
pub(crate) const PLAYLIST_COVER_PX: f32 = 190.0;
/// Content width below which song rows drop the heart button.
pub(crate) const ROW_HEART_MIN_CONTENT: f32 = 480.0;
/// Content width from which playlist rows show the album column.
pub(crate) const ROW_ALBUM_MIN_CONTENT: f32 = 760.0;
/// Title and album shares of a playlist row's free width.
pub(crate) const ROW_TITLE_PORTION: u16 = 3;
pub(crate) const ROW_ALBUM_PORTION: u16 = 2;
/// Fixed chrome beside a song row's title (art, paddings, gaps,
/// duration, ellipsis and heart buttons), for the title budget.
pub(crate) const ROW_TITLE_CHROME: f32 = 200.0;

thread_local! {
    /// Per-frame title budget (chars) for the shared two-line row text:
    /// set from the content width at the top of `view`, read by the
    /// static text helpers, so narrow rows end in "…" instead of being
    /// cut mid-glyph. The UI is single-threaded, so one cell suffices.
    static ROW_TITLE_CHARS: std::cell::Cell<usize> = const { std::cell::Cell::new(45) };
}

/// Current row title budget in characters.
pub(crate) fn row_title_chars() -> usize {
    ROW_TITLE_CHARS.with(std::cell::Cell::get)
}

/// Title budget for a content width: the space left beside the row
/// chrome at ~7.3px per 14px glyph, never above the 45-char default
/// and never below a readable floor.
pub(crate) fn row_title_budget(content_w: f32) -> usize {
    let room = (content_w - ROW_TITLE_CHROME).max(0.0);
    ((room / 7.3) as usize).clamp(12, 45)
}

pub(crate) fn set_row_title_chars(n: usize) {
    ROW_TITLE_CHARS.with(|c| c.set(n));
}

/// [`with_row_title_budget`] for song rows in a column `col_w` wide
/// that show only the art, the title and the length: they leave the
/// title more room than a full-width row.
pub(crate) fn with_column_title_budget<T>(col_w: f32, build: impl FnOnce() -> T) -> T {
    /// Art, paddings, gaps and the length around the title.
    const CHROME: f32 = 116.0;
    with_row_title_budget(col_w - CHROME + ROW_TITLE_CHROME, build)
}

/// Build rows under a narrower title budget (half-width grids, the
/// side list): the per-frame budget is for full-width rows. Restored
/// after, and never raised.
pub(crate) fn with_row_title_budget<T>(width: f32, build: impl FnOnce() -> T) -> T {
    let full = row_title_chars();
    set_row_title_chars(row_title_budget(width).min(full));
    let out = build();
    set_row_title_chars(full);
    out
}

/// Title of a page ("Explore", "History").
pub(crate) const PAGE_TITLE: f32 = 28.0;
/// Title of a section or shelf inside a page.
pub(crate) const SECTION_TITLE: f32 = 18.0;

/// [`SECTION_TITLE`] at the theme's heading size.
pub(crate) fn section_title_size() -> f32 {
    SECTION_TITLE * tk().headings.scale
}

/// [`PAGE_TITLE`] at the theme's heading size: already big, so it
/// follows at half the rate.
pub(crate) fn page_title_size() -> f32 {
    PAGE_TITLE * (1.0 + (tk().headings.scale - 1.0) * 0.5)
}

/// Center body padding (each side), see `center_view`.
pub(crate) const BODY_PAD_X: f32 = 20.0;

/// Whole-window layout mode (responsive narrow/medium/normal/wide).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LayoutMode {
    /// Side panels are drawers opened from header buttons.
    Narrow,
    /// Side panels are rails that expand over the content.
    Medium,
    /// Today's layout: pinned panels push the content.
    Normal,
    /// Wider panels and a wider content cap.
    Wide,
}

impl LayoutMode {
    /// Expanded side panels float over the content instead of
    /// taking space from it.
    pub(crate) fn panels_overlay(self) -> bool {
        matches!(self, LayoutMode::Narrow | LayoutMode::Medium)
    }
}

/// Window width to layout mode (pure helper, unit-tested).
pub(crate) fn layout_mode(window_width: f32) -> LayoutMode {
    if window_width < LAYOUT_NARROW_BELOW {
        LayoutMode::Narrow
    } else if window_width < LAYOUT_MEDIUM_BELOW {
        LayoutMode::Medium
    } else if window_width < LAYOUT_WIDE_FROM {
        LayoutMode::Normal
    } else {
        LayoutMode::Wide
    }
}

impl AppState {
    /// Live window width (1280 before the first resize event).
    pub(crate) fn window_w(&self) -> f32 {
        self.window.map(|s| s.width).unwrap_or(1280.0)
    }

    /// Current whole-window layout mode.
    pub(crate) fn layout(&self) -> LayoutMode {
        layout_mode(self.window_w())
    }

    /// Expanded library panel width for the current mode (the Narrow
    /// drawer leaves a strip of content visible beside it).
    pub(crate) fn sidebar_full_w(&self) -> f32 {
        match self.layout() {
            LayoutMode::Narrow => (self.window_w() - 56.0).min(300.0),
            LayoutMode::Wide => SIDEBAR_WIDE_W,
            _ => SIDEBAR_FULL_W,
        }
    }

    /// Expanded queue panel width for the current mode (the Narrow
    /// drawer goes full width on the smallest windows).
    pub(crate) fn right_full_w(&self) -> f32 {
        let ww = self.window_w();
        match self.layout() {
            LayoutMode::Narrow if ww < 500.0 => (ww - window_pad_x()).max(0.0),
            LayoutMode::Narrow => (ww - 56.0).min(360.0),
            LayoutMode::Wide => RIGHT_WIDE_W,
            _ => RIGHT_FULL_W,
        }
    }

    /// Width the left panel takes from the center row: the animated
    /// panel itself when it pushes the content, the fixed rail when it
    /// floats over it (Medium), nothing at all for a drawer (Narrow).
    pub(crate) fn sidebar_slot_w(&self) -> f32 {
        match self.layout() {
            LayoutMode::Narrow => 0.0,
            LayoutMode::Medium => SIDEBAR_RAIL_W,
            _ => self.sidebar_w,
        }
    }

    /// Width the right panel takes from the center row (same rules).
    pub(crate) fn right_slot_w(&self) -> f32 {
        match self.layout() {
            LayoutMode::Narrow => 0.0,
            LayoutMode::Medium => RIGHT_RAIL_W,
            _ => self.right_w,
        }
    }

    /// A panel floats open over the content (Medium hover expand or a
    /// Narrow drawer).
    pub(crate) fn drawers_open(&self) -> bool {
        self.layout().panels_overlay() && (self.sidebar_latched || self.right_latched)
    }

    /// Close floating panels (scrim click, Esc, navigation). Push
    /// modes keep their hover latch: this only touches overlay modes.
    pub(crate) fn close_drawers(&mut self) {
        if self.layout().panels_overlay() {
            self.sidebar_latched = false;
            self.right_latched = false;
        }
    }

    /// Animated left panel width drawn above the content (Medium hover
    /// expand, Narrow drawer); `None` while nothing floats.
    pub(crate) fn sidebar_overlay_w(&self) -> Option<f32> {
        (self.layout().panels_overlay()
            && self.np_fs_anim <= 0.0
            && self.sidebar_w > self.sidebar_slot_w() + 0.5)
            .then_some(self.sidebar_w)
    }

    /// The expanded queue list (not the thumbnail rail) is drawn:
    /// mirrors `right_panel_inner`'s 140px rail cutoff; the Narrow
    /// drawer always draws the full panel while it is visible.
    pub(crate) fn queue_list_visible(&self) -> bool {
        let w = self.right_overlay_w().unwrap_or(self.right_slot_w());
        if self.layout() == LayoutMode::Narrow {
            w > 0.0
        } else {
            w >= QUEUE_RAIL_CUTOFF_W
        }
    }

    /// Same for the queue panel.
    pub(crate) fn right_overlay_w(&self) -> Option<f32> {
        (self.layout().panels_overlay()
            && self.np_fs_anim <= 0.0
            && self.right_w > self.right_slot_w() + 0.5)
            .then_some(self.right_w)
    }

    /// Center column width: window minus padding, side panel slots
    /// and the gap beside each present slot. One formula for every
    /// caller, so geometry never drifts between views.
    pub(crate) fn center_width(&self) -> f32 {
        let gap = |w: f32| if w > 0.0 { w + panel_gap() } else { 0.0 };
        // Fullscreen Now Playing: the panel slots slide away with it.
        let k = self.np_chrome();
        // The window edge padding goes with them (edge to edge).
        (self.window_w()
            - (window_pad_x() + gap(self.sidebar_slot_w()) + gap(self.right_slot_w())) * k)
            .max(0.0)
    }

    /// Body width cap (very wide windows center a capped body). Wide
    /// mode lets the body grow further before the margins start.
    pub(crate) fn content_cap(&self) -> f32 {
        // Fullscreen Now Playing grows with the screen (np_scale caps
        // it), gliding out of the cap as the chrome slides away.
        let t = 1.0 - self.np_chrome();
        if t > 0.0 {
            let cap = if self.layout() == LayoutMode::Wide {
                CENTER_MAX_W_WIDE
            } else {
                CENTER_MAX_W
            };
            return cap + (self.window_w() - cap).max(0.0) * t;
        }
        if self.layout() == LayoutMode::Wide {
            CENTER_MAX_W_WIDE
        } else {
            CENTER_MAX_W
        }
    }

    /// Play count beside a song row's length, dropped on narrow content
    /// (the title needs the room more).
    pub(crate) fn row_plays<'t>(&self, t: &'t Track) -> Option<&'t str> {
        if self.rows_show_heart() {
            t.plays.as_deref()
        } else {
            None
        }
    }

    /// Library panel too short for its fixed parts plus a few playlist
    /// rows: the whole panel scrolls instead of only the list.
    pub(crate) fn sidebar_short(&self) -> bool {
        let wh = self.window.map(|s| s.height).unwrap_or(800.0);
        let (side, top, gap) = density_pads();
        let avail = wh - top - side - gap - self.player_zone_h();
        avail < SIDEBAR_SHORT_BELOW
    }

    /// Song rows keep their heart button only with room to spare.
    pub(crate) fn rows_show_heart(&self) -> bool {
        self.content_width() >= ROW_HEART_MIN_CONTENT
    }

    /// Album/artist headers stack art above the title when narrow.
    pub(crate) fn hero_stacked(&self) -> bool {
        self.content_width() < HERO_STACK_BELOW
    }

    /// Artist page banner height for the current content width.
    pub(crate) fn artist_banner_h(&self) -> f32 {
        (self.content_width() * ARTIST_BANNER_RATIO).clamp(ARTIST_BANNER_MIN_H, ARTIST_BANNER_MAX_H)
    }

    /// Now Playing lyrics column: the center minus breathing room,
    /// held between a readable floor and a comfortable line length.
    /// Two-column: everything right of the cover gap, less the
    /// right edge gap.
    pub(crate) fn lyrics_col_w(&self) -> f32 {
        if self.np_two_col() {
            (self.np_lyrics_region_w() - (NP_EDGE_GAP - NP_SHEET_PAD)).max(NP_LYRICS_MIN_W)
        } else {
            (self.center_width() - 64.0).clamp(280.0, 560.0)
        }
    }

    /// The open tab runs to the sheet's right edge: every two-column
    /// tab but Lyrics (its text keeps the wide margin).
    pub(crate) fn np_tab_wide(&self) -> bool {
        self.np_two_col() && self.np_tabs.tab != crate::np_tabs::NpTab::Lyrics
    }

    /// Two-column panel width right of the cover column: the lyrics
    /// region, plus the sheet's own right padding for wide tabs.
    pub(crate) fn np_panel_w(&self) -> f32 {
        self.np_lyrics_region_w()
            + if self.np_tab_wide() {
                NP_SHEET_PAD
            } else {
                0.0
            }
    }

    /// Content width of the Up next, Comments and Related tabs.
    pub(crate) fn np_tab_col_w(&self) -> f32 {
        if self.np_tab_wide() {
            (self.np_panel_w() - NP_TAB_EDGE).max(NP_LYRICS_MIN_W)
        } else {
            self.lyrics_col_w()
        }
    }

    /// Now Playing puts art and lyrics side by side whenever both fit:
    /// the lyrics column keeps a readable width and the body is tall
    /// enough for the fixed hero.
    pub(crate) fn np_two_col(&self) -> bool {
        self.content_width() >= NP_TWO_COL_MIN_CONTENT && self.np_body_h() >= NP_TWO_COL_MIN_BODY_H
    }

    /// Two-column Now Playing width inside the sheet padding (the
    /// whole center, no content cap: the gaps are measured from the
    /// sheet's edges).
    pub(crate) fn np_width(&self) -> f32 {
        (self.center_width() - 2.0 * NP_SHEET_PAD).max(0.0)
    }

    /// Cover margins in its column, `(left, right)`: [`NP_EDGE_GAP`]
    /// from the sheet edge (less the sheet padding) and to the
    /// left-aligned lyric text (less the rows' own padding).
    pub(crate) fn np_art_margins(&self) -> (f32, f32) {
        (
            NP_EDGE_GAP - NP_SHEET_PAD,
            NP_EDGE_GAP - LYRIC_ROW_CHROME / 2.0,
        )
    }

    /// Now Playing cover edge as drawn: glides between the panel
    /// layout ([`Self::np_art_open_size`]) and the cover-only one
    /// ([`Self::np_art_cover_size`]) on `np_panel`.
    pub(crate) fn np_art_size(&self) -> f32 {
        let t = self.np_cover_t();
        // The theme's cover size; its column stays as wide.
        let open = match tk().now_playing.cover {
            Some(most) if self.np_two_col() => self.np_art_open_size().min(most),
            _ => self.np_art_open_size(),
        };
        if t <= 0.0 {
            return open;
        }
        open + (self.np_art_cover_size() - open) * t
    }

    /// 0 with the tab panel open, 1 cover only, eased in between.
    pub(crate) fn np_cover_t(&self) -> f32 {
        ease_in_out(1.0 - self.np_panel.clamp(0.0, 1.0))
    }

    /// Song text under the two-column cover: always in fullscreen, where
    /// no player bar names the song.
    pub(crate) fn np_shows_info(&self) -> bool {
        tk().now_playing.info || !self.np_two_col() || self.np_fullscreen
    }

    /// Height kept beside the cover: the song text under it (unless the
    /// theme leaves it out, windowed) and the sheet's own fixed parts.
    fn np_hero_text_h(&self) -> f32 {
        let text = NP_HERO_TEXT_H * self.np_scale();
        let fixed = if tk().now_playing.info {
            NP_HERO_BARE_H + NP_HERO_LINES_H * self.np_scale()
        } else {
            NP_HERO_BARE_H
        };
        // Fullscreen has no sheet header and always names the song.
        let windowed = if tk().now_playing.info {
            text.max(fixed)
        } else {
            fixed
        };
        text + (windowed - text) * self.np_chrome()
    }

    /// The tabs are a strip in the page's bottom corner, with the panel
    /// open or closed and in fullscreen (above its player bar there).
    pub(crate) fn np_tabs_below(&self) -> bool {
        tk().now_playing.tabs == yutu_core::theme_style::TabsPos::Bottom && self.np_two_col()
    }

    /// Cover edge with the tab panel open: two-column fills its share
    /// ([`NP_HERO_SHARE`]) less the gaps, held to the height the body
    /// leaves above the titles; stacked keeps [`NP_ART`].
    pub(crate) fn np_art_open_size(&self) -> f32 {
        if !self.np_two_col() {
            return NP_ART;
        }
        let (l, r) = self.np_art_margins();
        let by_w = self.np_width() * NP_HERO_SHARE - l - r;
        let by_h = self.np_body_h() - self.np_hero_text_h();
        by_w.min(by_h).max(0.0)
    }

    /// Cover edge with the tab panel closed: the whole page less the
    /// titles (and, stacked, the tab bar under them; two columns keep
    /// it in the sheet header).
    pub(crate) fn np_art_cover_size(&self) -> f32 {
        if self.np_two_col() {
            let (l, r) = self.np_art_margins();
            let by_w = self.np_width() - l - r;
            // Fullscreen also keeps the titles above the hover player
            // bar's reveal band (it would cover them).
            let by_h = self.np_body_h() - self.np_hero_text_h() - self.np_fs_bar_reserve();
            return by_w.min(by_h - self.np_strip_room()).max(0.0);
        }
        let by_w = self.content_width() - 2.0 * HERO_ART_SHADOW_PAD;
        let by_h = self.np_body_h()
            - NP_HERO_TEXT_H
            - crate::np_tabs::NP_TAB_BAR_H
            - 2.0 * HERO_ART_SHADOW_PAD
            - self.np_fs_bar_reserve();
        by_w.min(by_h).max(NP_ART.min(by_w)).max(0.0)
    }

    /// Room the strip of tabs takes under the cover alone on the page.
    pub(crate) fn np_strip_room(&self) -> f32 {
        if self.np_tabs_below() {
            crate::np_tabs::NP_TAB_STRIP_H + 2.0 * NP_STRIP_GAP
        } else {
            0.0
        }
    }

    /// Room the fullscreen hover player bar takes from the bottom (its
    /// reveal band), eased in with fullscreen.
    pub(crate) fn np_fs_bar_reserve(&self) -> f32 {
        (self.player_zone_h() + NP_FULLSCREEN_BAR_SLACK) * (1.0 - self.np_chrome())
    }

    /// Two-column Now Playing cover column with the panel open: the
    /// cover plus its gaps (a height-bound cover hands the spare width
    /// to the lyrics, so the gaps never grow). The lyrics geometry
    /// keeps this width while the panel glides.
    pub(crate) fn np_hero_w(&self) -> f32 {
        let (l, r) = self.np_art_margins();
        l + self.np_art_open_size() + r
    }

    /// Two-column Now Playing lyrics share (the rest of the sheet).
    pub(crate) fn np_lyrics_region_w(&self) -> f32 {
        (self.np_width() - self.np_hero_w()).max(0.0)
    }

    /// Height of the center body under the header, above the player.
    fn np_body_h(&self) -> f32 {
        let wh = self.window.map(|s| s.height).unwrap_or(800.0);
        let (_, top, gap) = density_pads();
        // Fullscreen: no header band and no edge padding, the hover
        // player bar floats over (all glide away with the chrome).
        let k = self.np_chrome();
        wh - self.np_top_pad(top) - self.np_edge_pad() - (gap + self.player_zone_h()) * k
    }

    /// Window top padding: the roomy top in the windowed layout, none
    /// once fullscreen Now Playing hides the header (edge to edge).
    pub(crate) fn np_top_pad(&self, top: f32) -> f32 {
        top * self.np_chrome()
    }

    /// Window side and bottom padding: the theme's in the windowed
    /// layout, none in fullscreen Now Playing (no gradient shows
    /// around the sheet), eased in between.
    pub(crate) fn np_edge_pad(&self) -> f32 {
        density_pads().0 * self.np_chrome()
    }

    /// How much of the windowed chrome (panels, header, player bar)
    /// shows: 1 windowed, 0 fullscreen Now Playing, eased in between.
    pub(crate) fn np_chrome(&self) -> f32 {
        1.0 - ease_in_out(self.np_fs_anim)
    }

    /// Fullscreen hover bar target: shown while the cursor is near the
    /// window's bottom edge or its volume card is open (the card floats
    /// above the reveal band), once fullscreen has settled, never while
    /// a song is dragged (it returns once the drag ends).
    pub(crate) fn np_fs_bar_target(&self) -> f32 {
        if self.np_fullscreen
            && self.np_fs_anim >= 1.0
            && (self.np_fullscreen_bar_shown() || self.volume_popup_open)
            && !self.song_drag_held()
        {
            1.0
        } else {
            0.0
        }
    }

    /// Tab panel target: open unless its tab was clicked closed.
    pub(crate) fn np_panel_target(&self) -> f32 {
        if self.np_tabs.hidden {
            0.0
        } else {
            1.0
        }
    }

    /// A fullscreen control's reveal target: shown windowed, while
    /// fullscreen settles, or with the cursor `near` it.
    pub(crate) fn np_fs_reveal_target(&self, near: bool) -> f32 {
        if !self.np_fullscreen || self.np_fs_anim < 1.0 || near {
            1.0
        } else {
            0.0
        }
    }

    /// Fullscreen top controls (sheet header buttons, tab bar) target:
    /// hidden in settled fullscreen until the cursor nears the top
    /// edge; the open options menu keeps them up.
    pub(crate) fn np_fs_top_target(&self) -> f32 {
        let near = self
            .cursor
            .is_some_and(|p| p.y <= NP_FS_TOP_BAND || self.near_bottom_tabs(p.y));
        self.np_fs_reveal_target(near || self.sort_menu == Some(SelectMenu::NowPlaying))
    }

    /// The cursor is near a tab strip at the bottom: on it, or over the
    /// player bar under it.
    fn near_bottom_tabs(&self, y: f32) -> bool {
        let wh = self.window.map(|s| s.height).unwrap_or(800.0);
        let strip = crate::np_tabs::NP_TAB_STRIP_H + 4.0 * NP_STRIP_GAP;
        self.np_tabs_below() && y >= wh - self.player_zone_h() - NP_FULLSCREEN_BAR_SLACK - strip
    }

    /// Song / Video switch target: fullscreen shows it while the
    /// cursor is over the cover.
    pub(crate) fn np_fs_face_target(&self) -> f32 {
        self.np_fs_reveal_target(self.np_tabs.near_face)
    }

    /// Cover heart target (it sits inside the cover, near the bottom):
    /// up while the cover is hovered, a liked heart always (like the
    /// rows' hearts).
    pub(crate) fn np_fs_heart_target(&self) -> f32 {
        let liked = self
            .queue
            .current()
            .is_some_and(|t| self.liked.contains(&t.id));
        if self.np_tabs.near_face || liked {
            1.0
        } else {
            0.0
        }
    }

    /// Cover play / pause glyph target: fades in while hovered.
    pub(crate) fn np_art_hover_target(&self) -> f32 {
        if self.np_tabs.near_face {
            1.0
        } else {
            0.0
        }
    }

    /// Tab bar opacity: it fades with the top controls where it sits
    /// in the sheet header (two columns); under the cover it stays.
    pub(crate) fn np_tab_bar_alpha(&self) -> f32 {
        if self.np_two_col() {
            self.np_fs_top
        } else {
            1.0
        }
    }

    /// A queue or playlist song drag is held (armed or live).
    pub(crate) fn song_drag_held(&self) -> bool {
        self.drag.is_some() || self.pl_drag.is_some()
    }

    /// The cursor is in the band that reveals the fullscreen player bar
    /// (the bar's height plus some slack above it).
    pub(crate) fn np_fullscreen_bar_shown(&self) -> bool {
        let wh = self.window.map(|s| s.height).unwrap_or(800.0);
        self.cursor
            .is_some_and(|p| p.y >= wh - self.player_zone_h() - NP_FULLSCREEN_BAR_SLACK)
    }

    /// Enter or leave Now Playing fullscreen. Entering switches the
    /// window right away (it grows like a maximize with the layout
    /// intact), then the chrome slides away; leaving slides the chrome
    /// back first and `sync_np_window` restores the window after.
    pub(crate) fn set_np_fullscreen(&mut self, on: bool) -> iced::Task<Message> {
        if self.np_fullscreen == on {
            return iced::Task::none();
        }
        self.np_fullscreen = on;
        // The bar's volume popup is rebuilt across the switch, closed.
        self.volume_popup_open = false;
        if !on {
            return iced::Task::none();
        }
        // Floating panels and Narrow drawers have no place over it.
        self.sidebar_latched = false;
        self.right_latched = false;
        if self.np_window_full {
            return iced::Task::none();
        }
        self.np_window_full = true;
        self.windowed_size = self.window;
        self.window_mode_task(iced::window::Mode::Fullscreen)
    }

    /// After fullscreen was left and the chrome is back in place, the
    /// window leaves fullscreen mode.
    pub(crate) fn sync_np_window(&mut self) -> iced::Task<Message> {
        if !self.np_fullscreen && self.np_window_full && self.np_fs_anim <= 0.0 {
            self.np_window_full = false;
            return self.window_mode_task(iced::window::Mode::Windowed);
        }
        iced::Task::none()
    }

    /// Main window mode change (no window yet, as in tests: nothing).
    fn window_mode_task(&self, mode: iced::window::Mode) -> iced::Task<Message> {
        match self.main_window {
            Some(main) => iced::window::set_mode(main, mode),
            None => iced::Task::none(),
        }
    }

    /// Two-column Now Playing size factor: 1 up to the base content
    /// size, then growing with whichever of width and height is
    /// tighter (cover, titles, column gap, lyrics column and text all
    /// follow), capped at [`NP_SCALE_MAX`]. 1 in the stacked layout.
    pub(crate) fn np_scale(&self) -> f32 {
        if !self.np_two_col() {
            return 1.0;
        }
        (self.content_width() / NP_SCALE_BASE_W)
            .min(self.np_body_h() / NP_SCALE_BASE_H)
            .clamp(1.0, NP_SCALE_MAX)
    }

    /// Usable body width inside the center padding, capped.
    pub(crate) fn content_width(&self) -> f32 {
        (self.center_width().min(self.content_cap()) - 2.0 * BODY_PAD_X).max(0.0)
    }
}

/// Bottom-strip reserve for the current player height (the stacked
/// minimal player is taller than the single row).
impl AppState {
    pub(crate) fn player_zone_h(&self) -> f32 {
        let ww = self.window.map(|s| s.width).unwrap_or(1280.0);
        if player_layout_mode(ww) == PlayerLayout::Minimal {
            PLAYER_ZONE_MINIMAL_H
        } else {
            // A seek line on the bar's edge takes no row of its own.
            use yutu_core::theme_style::SeekPos;
            PLAYER_ZONE_H
                + match self.active_theme().style.player_bar.seek {
                    SeekPos::Edge => -crate::seek_bar::SEEK_HEIGHT,
                    // The time over the seek line.
                    SeekPos::Above => 8.0,
                    SeekPos::Center | SeekPos::Top => 0.0,
                }
        }
    }

    /// The player bar floats over the page (`player_bar.floating`): at
    /// the bottom, in one row, with no fullscreen page taking it away.
    pub(crate) fn player_floats(&self) -> bool {
        let ww = self.window.map(|s| s.width).unwrap_or(1280.0);
        self.active_theme().style.player_bar.floating
            && !self.player_on_top()
            && player_layout_mode(ww) != PlayerLayout::Minimal
    }

    /// Room a floating player bar needs under what it must not cover
    /// (the side panels, Now Playing, the end of a page); 0 when docked.
    pub(crate) fn floating_bar_h(&self) -> f32 {
        if self.player_floats() {
            // The zone holds some margin over the bar itself.
            (self.player_zone_h() - 17.0 + panel_gap()) * self.np_chrome()
        } else {
            0.0
        }
    }

    /// The theme puts the library panel on the right (the queue takes
    /// the left).
    pub(crate) fn library_right(&self) -> bool {
        self.active_theme().style.layout.library == yutu_core::theme_style::LibrarySide::Right
    }

    /// Width the panel on the window's left takes from the center row.
    pub(crate) fn left_slot_w(&self) -> f32 {
        if self.library_right() {
            self.right_slot_w()
        } else {
            self.sidebar_slot_w()
        }
    }

    /// Hover latch for one panel from the cursor's x: `Some(true)`
    /// opens (entering the edge strip), `Some(false)` closes (past the
    /// panel plus grace), `None` keeps it. Mirrored for a panel on the
    /// right edge.
    pub(crate) fn edge_latch(&self, library: bool, x: f32, above_player: bool) -> Option<bool> {
        let ww = self.window.map(|s| s.width).unwrap_or(1280.0);
        let (enter, width, grace) = if library {
            (
                72.0,
                self.sidebar_w.max(self.sidebar_target()),
                SIDEBAR_GRACE,
            )
        } else {
            (
                RIGHT_RAIL_W + RIGHT_EXPAND_GRACE,
                self.right_w.max(self.right_target()),
                RIGHT_GRACE,
            )
        };
        let on_right = library == self.library_right();
        // Distance from the panel's own window edge.
        let from_edge = if on_right { ww - x } else { x };
        if from_edge < enter && above_player {
            Some(true)
        } else if from_edge >= width + grace || !above_player {
            Some(false)
        } else {
            None
        }
    }

    /// The theme puts the player bar above the body.
    pub(crate) fn player_on_top(&self) -> bool {
        self.active_theme().style.layout.player == yutu_core::theme_style::PlayerPos::Top
    }

    /// Whether a window y falls in the player bar's strip (top or
    /// bottom, per the theme): hovering there never expands the rails.
    pub(crate) fn in_player_zone(&self, y: f32) -> bool {
        let wh = self.window.map(|s| s.height).unwrap_or(800.0);
        if self.player_on_top() {
            y < density_pads().1 + self.player_zone_h()
        } else {
            y >= wh - self.player_zone_h()
        }
    }
}
/// Animation tick and duration slider bounds (Settings slider, ms).
pub(crate) const ANIM_TICK_MS: u64 = 16;
pub(crate) const ANIM_MIN_MS: u64 = 20;
pub(crate) const ANIM_MAX_MS: u64 = 400;
pub(crate) const ANIM_DEFAULT_MS: u64 = 130;
/// Total travels used to derive per-tick steps for a target duration.
pub(crate) const SIDEBAR_TRAVEL: f32 = 179.0;
/// Right worst case (285 to 0 when the rail is empty) so every right
/// glide finishes within the window; shorter glides snap early.
pub(crate) const RIGHT_TRAVEL: f32 = 285.0;
/// Per-tick steps for a target duration in ms at the 16ms tick:
/// (sidebar px, right px, unit 0..1). Widths floor at 1px.
pub(crate) fn anim_steps(anim_ms: u64) -> (f32, f32, f32) {
    let frames = ((anim_ms as f32 / ANIM_TICK_MS as f32).round() as u32).max(1) as f32;
    (
        (SIDEBAR_TRAVEL / frames).max(1.0),
        (RIGHT_TRAVEL / frames).max(1.0),
        1.0 / frames,
    )
}

/// Header-height reserve above the Now Playing sheet: measured header
/// row (22px icon + 2x10 padding = 42) plus the 4px column spacing.
/// Tied to the header control heights; the fully-open body layer drops
/// it (real header above) so both states meet with no snap.
pub(crate) const DRAWER_TOP_RESERVE: f32 = 46.0;
/// Fullscreen Now Playing: how far above the player bar's band the
/// cursor already reveals it.
pub(crate) const NP_FULLSCREEN_BAR_SLACK: f32 = 40.0;

/// Fullscreen Now Playing: the band under the top edge (sheet header,
/// tab bar, some slack) that brings the top controls back.
pub(crate) const NP_FS_TOP_BAND: f32 = 180.0;
/// Share of the two-column lyrics width cut from the right of the
/// "Back to autoscroll" pill's centering box (pill center at 35%).
pub(crate) const RESUME_PILL_RIGHT_FRAC: f32 = 0.3;
/// Fullscreen hover player bar slide duration.
pub(crate) const NP_FS_BAR_MS: f32 = 220.0;
/// Center content cap on very wide windows (body only, header stays
/// full bleed so search math never drifts).
pub(crate) const CENTER_MAX_W: f32 = 1150.0;

/// Widget id of the header search input (focus probe + cursor ops).
pub(crate) const SEARCH_INPUT_ID: &str = "yutu-search";
/// Widget id of the playlist page search input (focus probe).
pub(crate) const PL_SEARCH_INPUT_ID: &str = "yutu-pl-search";
/// Header pill chrome around the placeholder text: pill padding
/// (8 + 4), magnifier (14), input padding (2 x 10), row gaps (3 x 4),
/// empty clear slot (1), Recognize button (14 + 2 x 6, and its gap),
/// submit button (14 + 2 x 6), plus a little breathing room so the
/// placeholder never touches the button.
pub(crate) const SEARCH_PILL_CHROME: f32 =
    8.0 + 4.0 + 14.0 + 20.0 + 12.0 + 1.0 + (26.0 + 4.0) + 26.0 + 4.0;
/// Playlist input chrome: padding (2 x 10), border, breathing room.
/// Pref holding each synced playlist's unavailable song count (one
/// `id<TAB>count` per line, see `AppState::playlist_unavailable`).
pub(crate) const PLAYLIST_UNAVAILABLE_PREF: &str = "playlist_unavailable";
/// Prefs holding the library / queue panel pins ("1" expanded, "0"
/// collapsed), restored at launch.
pub(crate) const SIDEBAR_PINNED_PREF: &str = "library_pinned";
pub(crate) const RIGHT_PINNED_PREF: &str = "queue_pinned";
/// Pref holding Favorites' manual order (one track id per line).
pub(crate) const FAVORITES_ORDER_PREF: &str = "favorites_manual_order";
/// Library albums' YouTube Music ids found by lookup (JSON pairs of
/// `ax-` route and browse id, newest last), so each album is looked
/// up once and its Copy link is instant afterwards, across restarts.
pub(crate) const ALBUM_LINKS_PREF: &str = "album_links";
/// Most album ids kept (oldest dropped first).
pub(crate) const ALBUM_LINKS_CAP: usize = 3000;
/// Playlist and History search chrome: input padding, border, and room
/// for the text to move over beside the Alt keycap without being cut.
pub(crate) const PL_SEARCH_CHROME: f32 = 20.0 + 2.0 + 32.0;

/// Search field grow/shrink duration: fixed (not the Settings speed,
/// which is tuned for sidebar travel and reads as a jump on a field),
/// still instant when animations are off.
pub(crate) const SEARCH_ANIM_MS: f32 = 120.0;

/// Cubic ease-in-out on 0..1 (search field widths): gentle start and
/// landing, symmetric so a mid-flight reversal never jumps.
pub(crate) fn ease_in_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

/// Ease `current` toward `target` by `step` (frame tick for drawer and
/// sidebar transitions). Snaps when closer than one step.
pub(crate) fn ease_toward(current: f32, target: f32, step: f32) -> f32 {
    if (target - current).abs() <= step {
        target
    } else {
        current + (target - current).signum() * step
    }
}

/// Format seconds as `m:ss`, or `h:mm:ss` from an hour up (like
/// YouTube Music: a one-hour video reads `1:02:26`, never `62:26`).
pub(crate) fn fmt_time(secs: f64) -> String {
    let total = secs.max(0.0) as u64;
    let (h, m, s) = (total / 3_600, (total % 3_600) / 60, total % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// Total length for collection headers: "2 h 51 min", "51 min", or
/// "1 min" for anything shorter (never "0 min" for a non-empty list).
pub(crate) fn fmt_total(secs: u64) -> String {
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    if h > 0 {
        format!("{h} h {m} min")
    } else {
        format!("{} min", m.max(u64::from(secs > 0)))
    }
}

/// Song length for list rows: blank when unknown (0), never a fake
/// "0:00" (several YouTube sources carry no duration).
pub(crate) fn fmt_len(secs: u32) -> String {
    if secs == 0 {
        String::new()
    } else {
        fmt_time(secs as f64)
    }
}

/// Play count plus duration for song rows ("213M plays · 3:45",
/// muted): raw All results carry no durations, so a zero one never
/// appends "· 0:00" (bare count instead). Blank count renders the
/// bare duration (blank when zero); blank both renders blank, so
/// count-less rows keep their exact current layout.
pub(crate) fn song_meta(plays: Option<&str>, duration_secs: u32) -> String {
    let duration = fmt_time(duration_secs as f64);
    match (
        plays.map(str::trim).filter(|s| !s.is_empty()),
        duration_secs,
    ) {
        (Some(p), 0) => p.to_string(),
        (Some(p), _) => format!("{p} · {duration}"),
        (None, 0) => String::new(),
        (None, _) => duration,
    }
}

/// Right-side meta cell for song rows (same "{plays} · {duration}"
/// idiom as the search popup): one widget in the duration slot, so
/// count-less rows render pixel-identical to before.
pub(crate) fn song_meta_text(
    plays: Option<&str>,
    duration_secs: u32,
) -> iced::Element<'static, Message> {
    use iced::widget::text;
    use iced::widget::text::Wrapping;
    text(song_meta(plays, duration_secs))
        .size(12)
        .color(tk().text_muted)
        .wrapping(Wrapping::None)
        .into()
}

/// Container id of visible lyric row `vi` (drawer follow probe target).
pub(crate) fn lyric_row_id(vi: usize) -> iced::widget::Id {
    iced::widget::Id::from(format!("lyric-row-{vi}"))
}

/// Measured drawer geometry for one verse: the row's offset and height
/// inside the scrolled content, the viewport height, and the furthest
/// reachable scroll offset. Read from the live layout, so wrapping and
/// fonts are exact (the estimate in `lyric_follow_y` is only a first
/// guess until this lands).
#[derive(Debug, Clone, PartialEq)]
pub struct LyricRowGeom {
    pub(crate) track: String,
    pub(crate) at: usize,
    pub(crate) top: f32,
    pub(crate) h: f32,
    pub(crate) view_h: f32,
    pub(crate) max_y: f32,
}

impl LyricRowGeom {
    /// Scroll offset that puts the row's center on the follow anchor
    /// ([`LYRIC_ANCHOR_FRAC`] down the viewport), clamped to the content
    /// (where the drawer settles; the follow itself keeps the raw one).
    #[cfg(test)]
    pub(crate) fn center_y(&self) -> f32 {
        self.raw_center_y().clamp(0.0, self.max_y.max(0.0))
    }

    /// [`Self::center_y`] before the clamp: early verses center above
    /// the top (negative). The follow keeps this value so the next
    /// verse's step starts from the true center, not the clamped one.
    pub(crate) fn raw_center_y(&self) -> f32 {
        self.top + self.h / 2.0 - self.view_h * LYRIC_ANCHOR_FRAC
    }
}

/// Widget operation that finds the drawer lyrics scrollable and the
/// container of one lyric row inside it, yielding [`LyricRowGeom`].
/// Child layout bounds inside a scrollable are unscrolled, so the row
/// offset is its y minus the content's y.
pub(crate) struct LyricRowProbe {
    pub(crate) track: String,
    pub(crate) at: usize,
    pub(crate) row_id: iced::widget::Id,
    pub(crate) scroll_id: iced::widget::Id,
    pub(crate) scroll: Option<(iced::Rectangle, iced::Rectangle)>,
    pub(crate) row: Option<iced::Rectangle>,
}

impl iced::advanced::widget::Operation<LyricRowGeom> for LyricRowProbe {
    fn traverse(
        &mut self,
        operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation<LyricRowGeom>),
    ) {
        operate(self);
    }

    fn container(&mut self, id: Option<&iced::widget::Id>, bounds: iced::Rectangle) {
        // Only rows inside the drawer scrollable count (it is visited
        // before its children).
        if self.scroll.is_some() && self.row.is_none() && id == Some(&self.row_id) {
            self.row = Some(bounds);
        }
    }

    fn scrollable(
        &mut self,
        id: Option<&iced::widget::Id>,
        bounds: iced::Rectangle,
        content_bounds: iced::Rectangle,
        _translation: iced::Vector,
        _state: &mut dyn iced::advanced::widget::operation::Scrollable,
    ) {
        if self.scroll.is_none() && id == Some(&self.scroll_id) {
            self.scroll = Some((bounds, content_bounds));
        }
    }

    fn finish(&self) -> iced::advanced::widget::operation::Outcome<LyricRowGeom> {
        use iced::advanced::widget::operation::Outcome;
        match (self.scroll, self.row) {
            (Some((bounds, content)), Some(row)) => Outcome::Some(LyricRowGeom {
                track: self.track.clone(),
                at: self.at,
                top: row.y - content.y,
                h: row.height,
                view_h: bounds.height,
                max_y: content.height - bounds.height,
            }),
            _ => Outcome::None,
        }
    }
}
