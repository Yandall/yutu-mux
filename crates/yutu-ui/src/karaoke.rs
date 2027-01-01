//! Word-by-word (karaoke) highlight for lyrics that carry word timing
//! (`LyricLine::words`, Better Lyrics today).
//!
//! Rules:
//! - Only the current verse sweeps: a soft edge `KARAOKE_EDGE_CHARS`
//!   wide fills the word being sung like a loading bar, each letter
//!   taking at least `KARAOKE_MIN_FADE_MS` to light so fast words never
//!   flash (`LyricLine::sung_levels`), sung text at the verse's own color, the
//!   rest at `KARAOKE_REST_ALPHA` of it. Every glyph blends smoothly
//!   (eased, `KARAOKE_SHADES` steps); equal shades share one span.
//! - The verse keeps its pre-broken text (`verse_breaks`): the levels
//!   are mapped onto it (`karaoke_runs`), so words never reflow mid-sweep.
//! - The 500ms Tick is too coarse for a sweep: while word-timed lyrics
//!   are on screen and playing (`karaoke_running`), a `KARAOKE_TICK_MS`
//!   clock (the animation rate) refreshes the position, and only in the
//!   free-running state (no drag, load, queued seek, seek hold or pause:
//!   those keep their own clocks in the Tick handler).
//! - Every other verse, and every line-timed provider, looks exactly as
//!   before.

#[allow(unused_imports)]
use super::*;

/// Word clock period while word-timed lyrics are on screen (the
/// animation rate: the sweep must glide, not tick).
pub(crate) const KARAOKE_TICK_MS: u64 = ANIM_TICK_MS;

/// Alpha of the not-yet-sung part of the current verse, relative to the
/// verse's own alpha.
pub(crate) const KARAOKE_REST_ALPHA: f32 = 0.45;

/// Width of the soft edge that sweeps through a word, in characters.
pub(crate) const KARAOKE_EDGE_CHARS: f32 = 3.0;

/// Shortest time a letter takes to light fully, so short, fast words
/// fade in softly instead of flashing on.
pub(crate) const KARAOKE_MIN_FADE_MS: f32 = 350.0;

/// Shade steps a glyph blends through (finer than the eye can tell
/// apart, coarse enough that neighbors share spans).
pub(crate) const KARAOKE_SHADES: f32 = 32.0;

/// Smoothstep easing for a glyph's blend (the edge has no hard start or
/// end).
fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// `broken` (the verse after `verse_breaks`: some spaces turned into
/// line breaks, maybe extra breaks inside a long word) cut into runs of
/// equal shade, from `levels` (one per char of `original`, see
/// `LyricLine::sung_levels`). Each run carries its eased, quantized lit
/// level (0 dim, 1 sung). Whitespace and inserted breaks take the shade
/// of the glyph before them (they are invisible), so they never split a
/// run. The runs concatenate back to `broken`.
pub(crate) fn karaoke_runs(broken: &str, original: &str, levels: &[f32]) -> Vec<(String, f32)> {
    // Indices stay those of `original` (levels are per its chars) while
    // leading whitespace, which `verse_breaks` trims, is skipped.
    let mut orig = original
        .chars()
        .enumerate()
        .skip_while(|(_, c)| c.is_whitespace())
        .peekable();
    let mut runs: Vec<(String, f32)> = Vec::new();
    let mut last = 0.0f32;
    for c in broken.chars() {
        let mapped = match orig.peek() {
            Some(&(i, o)) if o == c || (c == '\n' && o.is_whitespace()) => {
                orig.next();
                Some(i)
            }
            _ => None,
        };
        let shade = match mapped {
            Some(i) if !c.is_whitespace() => {
                let lit = ease(levels.get(i).copied().unwrap_or(0.0));
                (lit * KARAOKE_SHADES).round() / KARAOKE_SHADES
            }
            _ => last,
        };
        last = shade;
        match runs.last_mut() {
            Some((text, s)) if *s == shade => text.push(c),
            _ => runs.push((c.to_string(), shade)),
        }
    }
    runs
}

/// `runs` (from [`karaoke_runs`]) cut at the verse's row breaks: one
/// run list per pre-broken row, the breaks themselves dropped, so each
/// row's runs concatenate to exactly that row's text.
pub(crate) fn karaoke_row_runs(runs: Vec<(String, f32)>) -> Vec<Vec<(String, f32)>> {
    let mut rows: Vec<Vec<(String, f32)>> = vec![Vec::new()];
    for (text, shade) in runs {
        let mut parts = text.split('\n');
        if let Some(first) = parts.next() {
            if let (false, Some(row)) = (first.is_empty(), rows.last_mut()) {
                row.push((first.to_string(), shade));
            }
        }
        for part in parts {
            rows.push(Vec::new());
            if !part.is_empty() {
                if let Some(row) = rows.last_mut() {
                    row.push((part.to_string(), shade));
                }
            }
        }
    }
    rows
}

/// A verse drawn from its shade runs: each run blends from the dim rest
/// color to `color` by its level. `font` is the verse's weight (`None`:
/// the default font), placed on the `align` side.
pub(crate) fn karaoke_text<'a>(
    runs: Vec<(String, f32)>,
    size: f32,
    font: Option<iced::Font>,
    color: iced::Color,
    wrapping: iced::widget::text::Wrapping,
    align: iced::alignment::Horizontal,
) -> iced::Element<'a, Message> {
    use iced::widget::{span, text::Span};
    let spans: Vec<Span<'a, (), iced::Font>> = runs
        .into_iter()
        .map(|(text, lit)| {
            let alpha = KARAOKE_REST_ALPHA + (1.0 - KARAOKE_REST_ALPHA) * lit;
            span(text).color(color.scale_alpha(alpha))
        })
        .collect();
    let mut r = crate::select_text::RichLine::new(spans)
        .size(size)
        .align_x(align)
        .wrapping(wrapping)
        .width(iced::Fill);
    if let Some(font) = font {
        r = r.font(font);
    }
    r.into()
}

impl AppState {
    /// Position the word highlight reads (same +1ms guard as the line
    /// cursor).
    pub(crate) fn karaoke_pos_ms(&self) -> u64 {
        (self.position_secs * 1000.0 + 1.0) as u64
    }

    /// True while word-timed lyrics of the playing song are on screen
    /// (drawer, its lyrics page or the modern mini ticker) and playing:
    /// gates the fast word clock.
    pub(crate) fn karaoke_running(&self) -> bool {
        if self.paused || self.loading_track.is_some() {
            return false;
        }
        let Some(t) = self.queue.current() else {
            return false;
        };
        let on_screen = self.drawer_open
            || matches!(&self.route, Route::Lyrics(id) if *id == t.id)
            || self.mini.as_ref().is_some_and(|m| m.lyrics && !m.classic);
        on_screen
            && self.lyrics_display_entry(&t.id).is_some_and(|(_, l)| {
                !l.instrumental && l.synced.iter().any(|line| !line.words.is_empty())
            })
    }

    /// `Message::KaraokeTick`: refresh the position from the backend,
    /// only when the Tick handler would (the free-running branch).
    pub(crate) fn karaoke_tick(&mut self, now: std::time::Instant) {
        if self.seek_drag.is_some()
            || self.loading_track.is_some()
            || self.pending_seek.is_some()
            || self.paused
            || self.seek_hold_until.is_some_and(|until| now < until)
        {
            return;
        }
        self.position_secs = self.audio_position();
    }
}
