//! Word-by-word (karaoke) highlight for lyrics that carry word timing
//! (`LyricLine::words`, Better Lyrics today).
//!
//! Rules:
//! - Only the current verse sweeps: its sung part draws at the verse's
//!   own color, the rest at `KARAOKE_REST_ALPHA` of it, and the current
//!   word fills letter by letter (`LyricLine::sung_chars`). Every other
//!   verse, and every line-timed provider, looks exactly as before.
//! - The verse keeps its pre-broken text (`verse_breaks`): the split is
//!   mapped onto it (`broken_split`), so words never reflow mid-sweep.
//! - The 500ms Tick is too coarse for words: while word-timed lyrics are
//!   on screen and playing (`karaoke_running`), a `KARAOKE_TICK_MS`
//!   clock refreshes the position, and only in the free-running state
//!   (no drag, load, queued seek, seek hold or pause: those keep their
//!   own clocks in the Tick handler).

#[allow(unused_imports)]
use super::*;

/// Word clock period while word-timed lyrics are on screen.
pub(crate) const KARAOKE_TICK_MS: u64 = 50;

/// Alpha of the not-yet-sung part of the current verse, relative to the
/// verse's own alpha.
pub(crate) const KARAOKE_REST_ALPHA: f32 = 0.45;

/// Byte index into `broken` (the verse after `verse_breaks`: some spaces
/// turned into line breaks, maybe extra breaks inside a long word) where
/// the first `sung` characters of `original` end.
pub(crate) fn broken_split(broken: &str, original: &str, sung: usize) -> usize {
    if sung == 0 {
        return 0;
    }
    let mut orig = original.trim().chars().peekable();
    let mut taken = 0usize;
    for (i, c) in broken.char_indices() {
        let Some(&o) = orig.peek() else {
            break;
        };
        if o == c || (c == '\n' && o.is_whitespace()) {
            orig.next();
            taken += 1;
            if taken >= sung {
                return i + c.len_utf8();
            }
        }
        // Anything else is a break the wrapper inserted: skip it.
    }
    broken.len()
}

/// A verse drawn in two colors: `broken[..split]` sung, the rest dim.
pub(crate) fn karaoke_text<'a>(
    broken: &str,
    split: usize,
    size: f32,
    bold: bool,
    sung: iced::Color,
    rest: iced::Color,
    wrapping: iced::widget::text::Wrapping,
) -> iced::Element<'a, Message> {
    use iced::widget::{rich_text, span, text::Span};
    let split = split.min(broken.len());
    let split = (0..=split)
        .rev()
        .find(|i| broken.is_char_boundary(*i))
        .unwrap_or(0);
    let (a, b) = broken.split_at(split);
    let spans: Vec<Span<'a, (), iced::Font>> = vec![
        span(a.to_string()).color(sung),
        span(b.to_string()).color(rest),
    ];
    let mut r = rich_text(spans)
        .size(size)
        .align_x(iced::alignment::Horizontal::Center)
        .wrapping(wrapping)
        .width(iced::Fill);
    if bold {
        r = r.font(bold_font());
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
