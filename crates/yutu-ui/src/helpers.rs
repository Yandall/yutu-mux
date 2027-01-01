//! yutu-ui helpers: split from lib.rs (no behavior change).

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

/// Parse a googlevideo `expire` query param (`…&expire=1791411186&…`) into a
/// unix timestamp. Unknown shapes → None (caller re-resolves every time).
pub(crate) fn url_expiry(url: &str) -> Option<u64> {
    url.split(['?', '&'])
        .find_map(|p| p.strip_prefix("expire=").and_then(|v| v.parse().ok()))
}

/// Scheduled sync cadence + startup grace (see [`sync_due`]): pulls
/// are cheap (staged, fail-open) but still network, so 15 minutes with
/// a 90s grace after launch.
#[cfg(feature = "innertube")]
pub(crate) const AUTO_SYNC_INTERVAL_SECS: u64 = 15 * 60;
#[cfg(feature = "innertube")]
pub(crate) const AUTO_SYNC_STARTUP_GRACE_SECS: u64 = 90;

/// True when a scheduled pull is due (pure time math, unit-tested; the
/// caller additionally requires a session and an idle pipeline).
#[cfg(feature = "innertube")]
pub(crate) fn sync_due(
    auto_sync: bool,
    last_sync: Option<std::time::Instant>,
    started_at: std::time::Instant,
    now: std::time::Instant,
) -> bool {
    if !auto_sync {
        return false;
    }
    match last_sync {
        Some(t) => now.duration_since(t).as_secs() >= AUTO_SYNC_INTERVAL_SECS,
        None => now.duration_since(started_at).as_secs() >= AUTO_SYNC_STARTUP_GRACE_SECS,
    }
}

/// True when a cookie refresh is due (pure, unit-tested): `ready` is
/// signed in with a cookie session and none in flight, `unlocked` the
/// keychain already read this run; then at once, and every
/// [`yutu_core::cookie_refresh::REFRESH_INTERVAL_SECS`] after.
#[cfg(feature = "innertube")]
pub(crate) fn refresh_due(
    ready: bool,
    unlocked: bool,
    last: Option<std::time::Instant>,
    now: std::time::Instant,
) -> bool {
    let interval = yutu_core::cookie_refresh::REFRESH_INTERVAL_SECS;
    ready && unlocked && last.is_none_or(|t| now.duration_since(t).as_secs() >= interval)
}

/// Places a context menu card at the cursor (`menu_anchor`: below,
/// else above, else shifted on screen, from the card's measured size).
/// The card scrolls only when it is taller than the window. `anim` is
/// how far it has opened (`AppState::menu_anim`, eased out here).
pub(crate) fn place_menu<'a>(
    menu: iced::Element<'a, Message>,
    cursor: Option<iced::Point>,
    anim: f32,
) -> iced::Element<'a, Message> {
    use iced::widget::scrollable;
    let at = cursor.unwrap_or(iced::Point::new(200.0, 150.0));
    menu_anchor::anchored(
        scrollable(menu)
            .direction(scrollable::Direction::Vertical(slim_bar()))
            .height(iced::Length::Shrink),
        at,
        1.0 - (1.0 - anim.clamp(0.0, 1.0)).powi(3),
    )
    .into()
}

/// Commit mapping for an insertion slot: `slot == from` and `slot ==
/// from + 1` are the item's own spot (no-op); anything else maps to a
/// `move_to` index. `None` on no-op or out-of-range.
/// Insertion slots live between rows plus both edges (0 before the
/// first row, len after the last) so every song, including the middle
/// of 3, always has a committable move.
pub(crate) fn slot_commit(len: usize, from: usize, slot: usize) -> Option<usize> {
    if from >= len || slot > len {
        return None;
    }
    let to = if slot <= from { slot } else { slot - 1 };
    if to == from {
        None
    } else {
        Some(to)
    }
}

/// Drag edge auto-scroll speed (px per second, negative = up) for a
/// cursor over a list's viewport. Zero outside the list's columns, in
/// its middle, or when the list cannot move further that way. Inside a
/// zone the speed eases in with depth; at the edge and past it (over a
/// header or the player bar) it holds the maximum. Zones shrink on short
/// lists so top and bottom never overlap.
pub(crate) fn drag_edge_speed(view: ScrollView, cursor: iced::Point) -> f32 {
    let b = view.bounds;
    if b.height <= 0.0 || cursor.x < b.x || cursor.x > b.x + b.width {
        return 0.0;
    }
    let zone = DRAG_EDGE_ZONE_PX.min(b.height / 4.0).max(1.0);
    let max_y = (view.content_h - b.height).max(0.0);
    let ramp = |depth: f32| {
        let t = (depth / zone).clamp(0.0, 1.0);
        DRAG_EDGE_MAX_SPEED * t * t
    };
    let top_depth = b.y + zone - cursor.y;
    let bottom_depth = cursor.y - (b.y + b.height - zone);
    if top_depth > 0.0 && view.offset_y > 0.5 {
        -ramp(top_depth)
    } else if bottom_depth > 0.0 && view.offset_y < max_y - 0.5 {
        ramp(bottom_depth)
    } else {
        0.0
    }
}

/// Preview order for an insertion slot (test helper for the commit map).
#[cfg(test)]
pub(crate) fn drag_slot_preview(len: usize, from: usize, slot: Option<usize>) -> Vec<usize> {
    let mut order: Vec<usize> = (0..len).collect();
    if let Some(slot) = slot {
        if let Some(to) = slot_commit(len, from, slot) {
            let item = order.remove(from);
            order.insert(to, item);
        }
    }
    order
}

/// Display assembly for a live YouTube-style drag: the origin row is held
/// by the floating ghost, so the list shows every other row plus one gap
/// at the commit target `to` (resolved with [`slot_commit`], own spot
/// falls back to `from`): `Some(row)` per row, `None` for the gap.
pub(crate) fn drag_display_order(len: usize, from: usize, to: usize) -> Vec<Option<usize>> {
    let to = to.min(len.saturating_sub(1));
    let mut seq: Vec<Option<usize>> = (0..len).filter(|&k| k != from).map(Some).collect();
    seq.insert(to.min(seq.len()), None);
    seq
}

/// Grab offset of the floating ghost from the press point: the held row
/// keeps the exact grab offset it was picked up with, so it never jumps
/// on grab and then glides per-pixel with the cursor.
pub(crate) const GHOST_GRAB_DX_FALLBACK: f32 = 28.0;

/// Floating ghost origin from the live cursor, clamped to the window
/// (Space-offset idiom): the held row glides
/// per-pixel under the pointer while the list snaps discretely beneath
/// it (Iced never reports widget geometry, so the slot itself stays
/// row-half discrete). `None` while the cursor is still unknown (no ghost
/// until it can be placed).
pub(crate) fn drag_ghost_pos(
    cursor: Option<iced::Point>,
    window: Option<iced::Size>,
    w: f32,
    h: f32,
    press_x: Option<f32>,
    list_left: f32,
) -> Option<(f32, f32)> {
    let c = cursor?;
    let (ww, hh) = window
        .map(|s| (s.width, s.height))
        .unwrap_or((1280.0, 800.0));
    let grab = press_x
        .map(|px| px - list_left)
        .unwrap_or(GHOST_GRAB_DX_FALLBACK)
        .clamp(0.0, w);
    Some((
        (c.x - grab).clamp(0.0, (ww - w).max(0.0)),
        (c.y - h / 2.0).clamp(0.0, (hh - h).max(0.0)),
    ))
}

/// Search cache TTL (s) and cap (queries, evict-all when full).
pub(crate) const SEARCH_CACHE_TTL_SECS: u64 = 300;
pub(crate) const SEARCH_CACHE_CAP: usize = 30;

/// Retry cooldown (s) for failed artwork/metadata fetches: completion
/// chaining re-scans the visible screenful on every arrival, so without
/// this a permanently failing URL or video would refetch in a loop.
pub(crate) const FAILED_COOLDOWN_SECS: u64 = 120;
/// Seconds between scans for rows missing a length (Tick-driven).
pub(crate) const DURATION_SCAN_SECS: u64 = 2;

/// Normalize a query for cache keys (case, edges, inner runs).
pub(crate) fn search_cache_key(query: &str) -> String {
    query
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// An all-capitals label ("SIMILAR TO") in sentence case. Anything with
/// a lowercase letter, or a single word (it may be a name), stays.
pub(crate) fn sentence_case(label: &str) -> String {
    let shouts = label.trim().contains(' ')
        && label.chars().any(char::is_uppercase)
        && !label.chars().any(char::is_lowercase);
    if !shouts {
        return label.to_owned();
    }
    let lower = label.to_lowercase();
    let mut chars = lower.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// Truncate a title to `max` chars with an ellipsis (menu rows).
pub(crate) fn truncate_title(title: &str, max: usize) -> String {
    if title.chars().count() <= max {
        title.to_owned()
    } else {
        format!("{}…", title.chars().take(max).collect::<String>())
    }
}

/// Fit `s` into at most `max_lines` wrapped lines `width` px wide at
/// `size` px (default font, word-or-glyph wrapping), cutting it with
/// "…" when it would spill onto another line. Measured with the
/// renderer's own font system, so the cut matches what is drawn.
/// The last few (text, width, size, lines, font) results are memoized:
/// the view re-runs on every frame and the inputs rarely change.
pub(crate) fn fit_lines(s: &str, width: f32, size: f32, max_lines: usize) -> String {
    fit_lines_font(s, width, size, max_lines, crate::fonts::body_font())
}

/// Height of `s` wrapped (word or glyph) into `width` px at `size` px
/// in `font`, measured with the renderer's own font system. The last
/// few results are memoized. Tests only: views draw pre-broken text.
#[cfg(test)]
pub(crate) fn wrapped_height(s: &str, width: f32, size: f32, font: iced::Font) -> f32 {
    use iced::advanced::text::Paragraph as _;
    use std::cell::RefCell;
    type Key = (String, u32, u32, iced::Font);
    const KEEP: usize = 8;
    thread_local! {
        static RECENT: RefCell<Vec<(Key, f32)>> = const { RefCell::new(Vec::new()) };
    }
    let key: Key = (s.to_owned(), width.to_bits(), size.to_bits(), font);
    if let Some(hit) = RECENT.with(|c| c.borrow().iter().find(|(k, _)| *k == key).map(|(_, v)| *v))
    {
        return hit;
    }
    crate::fonts::ensure_bundled_fonts();
    let p = iced::advanced::graphics::text::Paragraph::with_text(iced::advanced::Text {
        content: s,
        bounds: iced::Size::new(width.max(1.0), f32::INFINITY),
        size: iced::Pixels(size),
        line_height: iced::widget::text::LineHeight::default(),
        font,
        align_x: iced::advanced::text::Alignment::Default,
        align_y: iced::alignment::Vertical::Top,
        shaping: iced::widget::text::Shaping::default(),
        wrapping: iced::widget::text::Wrapping::WordOrGlyph,
    });
    let h = p.min_bounds().height;
    RECENT.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() >= KEEP {
            c.remove(0);
        }
        c.push((key, h));
    });
    h
}

/// [`fit_lines`] measured in a given font (bold lines wrap sooner).
pub(crate) fn fit_lines_font(
    s: &str,
    width: f32,
    size: f32,
    max_lines: usize,
    font: iced::Font,
) -> String {
    use iced::advanced::text::Paragraph as _;
    use std::cell::RefCell;
    type Key = (String, u32, u32, usize, iced::Font);
    const KEEP: usize = 8;
    thread_local! {
        static RECENT: RefCell<Vec<(Key, String)>> = const { RefCell::new(Vec::new()) };
    }
    if !width.is_finite() || width <= 0.0 || max_lines == 0 {
        return s.to_owned();
    }
    let key: Key = (
        s.to_owned(),
        width.to_bits(),
        size.to_bits(),
        max_lines,
        font,
    );
    if let Some(hit) = RECENT.with(|c| {
        c.borrow()
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| v.clone())
    }) {
        return hit;
    }
    let line_h = iced::widget::text::LineHeight::default()
        .to_absolute(iced::Pixels(size))
        .0;
    let fits = |content: &str| -> bool {
        crate::fonts::ensure_bundled_fonts();
        let p = iced::advanced::graphics::text::Paragraph::with_text(iced::advanced::Text {
            content,
            bounds: iced::Size::new(width, f32::INFINITY),
            size: iced::Pixels(size),
            line_height: iced::widget::text::LineHeight::default(),
            font,
            align_x: iced::advanced::text::Alignment::Default,
            align_y: iced::alignment::Vertical::Top,
            shaping: iced::widget::text::Shaping::default(),
            wrapping: iced::widget::text::Wrapping::WordOrGlyph,
        });
        p.min_bounds().height <= line_h * max_lines as f32 + 0.5
    };
    let out = if fits(s) {
        s.to_owned()
    } else {
        // Longest char prefix that still fits with the ellipsis.
        let chars: Vec<char> = s.chars().collect();
        let (mut lo, mut hi) = (0usize, chars.len());
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            let cand: String = chars[..mid].iter().collect();
            if fits(&format!("{}…", cand.trim_end())) {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        let head: String = chars[..lo].iter().collect();
        format!("{}…", head.trim_end())
    };
    RECENT.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() >= KEEP {
            c.remove(0);
        }
        c.push((key, out.clone()));
    });
    out
}

/// Room kept free when lyric lines are pre-broken, so the drawn text
/// never needs one more wrap at the real width (scrollbars, rounding).
pub(crate) const VERSE_BREAK_SLACK: f32 = 6.0;

/// `s` with a newline at every wrap point it gets `width` px wide at
/// `size` px in `font` (word-or-glyph wrapping, measured with the
/// renderer's own font system). Lyric verses are broken once at their
/// largest (highlighted) style and drawn from this text at every
/// size: glyph advances scale with the size, so the breaks still fit
/// smaller or lighter, and words never hop between lines while a verse
/// grows or shrinks. Memoized (a lyrics view draws every verse on
/// every animation frame).
pub(crate) fn verse_breaks(s: &str, width: f32, size: f32, font: iced::Font) -> String {
    use iced::advanced::text::Paragraph as _;
    use std::cell::RefCell;
    type Key = (String, u32, u32, iced::Font);
    const KEEP: usize = 2048;
    thread_local! {
        static CACHE: RefCell<HashMap<Key, String>> = RefCell::new(HashMap::new());
    }
    let s = s.trim();
    if !width.is_finite() || width <= 0.0 || s.is_empty() {
        return s.to_owned();
    }
    let key: Key = (s.to_owned(), width.to_bits(), size.to_bits(), font);
    if let Some(hit) = CACHE.with(|c| c.borrow().get(&key).cloned()) {
        return hit;
    }
    crate::fonts::ensure_bundled_fonts();
    let p = iced::advanced::graphics::text::Paragraph::with_text(iced::advanced::Text {
        content: s,
        bounds: iced::Size::new(width, f32::INFINITY),
        size: iced::Pixels(size),
        line_height: iced::widget::text::LineHeight::default(),
        font,
        align_x: iced::advanced::text::Alignment::Default,
        align_y: iced::alignment::Vertical::Top,
        shaping: iced::widget::text::Shaping::default(),
        wrapping: iced::widget::text::Wrapping::WordOrGlyph,
    });
    let rows: Vec<&str> = p
        .buffer()
        .layout_runs()
        .filter_map(|run| {
            let (a, b) = run
                .glyphs
                .iter()
                .fold((usize::MAX, 0), |(a, b), g| (a.min(g.start), b.max(g.end)));
            let row = run.text.get(a..b)?.trim();
            (!row.is_empty()).then_some(row)
        })
        .collect();
    let out = if rows.len() <= 1 {
        s.to_owned()
    } else {
        rows.join("\n")
    };
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() >= KEEP {
            c.clear();
        }
        c.insert(key, out.clone());
    });
    out
}
