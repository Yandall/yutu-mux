//! yutu-ui explicit: the "E" label on explicit songs and the switch
//! that hides them.
//!
//! Rules:
//! - A song is explicit when YouTube Music badges it (`Track.explicit`,
//!   read by yutu-core from every source) or the catalog learned it
//!   (sticky: a source without the badge never clears it).
//! - Every song row shows the "E" label beside the title
//!   (`explicit_badge`), themed through tokens like any glyph.
//! - One switch (`hide_explicit` pref, off by default): the Playback
//!   settings toggle and `ctl hide-explicit` dispatch
//!   `Message::SetHideExplicit`. While on, explicit songs leave the
//!   browse lists (search, albums, artists, playlists) and every
//!   recommendation (autoplay, mixes, home picks), and bulk plays
//!   (play all, shuffle, play from a row, add to queue) skip them.
//!   A single song played or queued by name (its own row, a link)
//!   still plays: that is the user's explicit pick. History and the
//!   queue keep what is already there.

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use yutu_core::{LibraryStore, Track};

impl AppState {
    /// True when `t` is known explicit (its own flag or the catalog's).
    pub(crate) fn is_explicit(&self, t: &Track) -> bool {
        t.explicit || self.catalog.get(&t.id).is_some_and(|c| c.explicit)
    }

    /// True when the hide switch is on and `t` is explicit.
    pub(crate) fn hides_track(&self, t: &Track) -> bool {
        self.hide_explicit && self.is_explicit(t)
    }

    /// `tracks` without the hidden ones (everything when the switch is
    /// off), keeping each row's index in the full list.
    pub(crate) fn shown_tracks<'a>(&self, tracks: &'a [Track]) -> Vec<(usize, &'a Track)> {
        tracks
            .iter()
            .enumerate()
            .filter(|(_, t)| !self.hides_track(t))
            .collect()
    }

    /// Bulk play filter: drops hidden songs, returning the kept list
    /// and where playback starts in it (`start`'s song, or the next
    /// shown one when `start` itself is hidden; past the end clamps
    /// later, like any start index).
    pub(crate) fn drop_hidden(&self, tracks: Vec<Track>, start: usize) -> (Vec<Track>, usize) {
        if !self.hide_explicit {
            return (tracks, start);
        }
        let mut at = 0;
        let mut out = Vec::with_capacity(tracks.len());
        for (i, t) in tracks.into_iter().enumerate() {
            if i < start && !self.hides_track(&t) {
                at += 1;
            }
            if !self.hides_track(&t) {
                out.push(t);
            }
        }
        (out, at)
    }

    /// `Message::SetHideExplicit`: flip the switch and persist it.
    /// Home shelves re-rank at once (they cache their picks); the
    /// autoplay tail drops songs the switch now hides.
    pub(crate) fn set_hide_explicit(&mut self, on: bool) {
        self.hide_explicit = on;
        if let Ok(store) = LibraryStore::open(&self.library_path) {
            let _ = store.set_pref("hide_explicit", if on { "1" } else { "0" });
        }
        if on {
            let autoplay = std::mem::take(&mut self.autoplay);
            self.autoplay = autoplay
                .into_iter()
                .filter(|t| !self.hides_track(t))
                .collect();
        }
        self.refresh_discovery_shelves();
    }

    /// Playback section row: the switch plus what it does.
    pub(crate) fn hide_explicit_setting(&self) -> iced::Element<'_, Message> {
        use iced::widget::{column, text, toggler};
        column![
            toggler(self.hide_explicit)
                .label(self.language.hide_explicit_label())
                .on_toggle(Message::SetHideExplicit)
                .text_size(13)
                .style(red_toggle),
            text(self.language.hide_explicit_hint())
                .size(12)
                .color(tk().text_muted),
        ]
        .spacing(4)
        .into()
    }
}

/// Characters the "E" label takes from a row title's budget, so the
/// label stays inside the row instead of being clipped.
pub(crate) const EXPLICIT_TITLE_CHARS: usize = 3;

/// The small "E" label shown beside explicit song titles: muted chip,
/// window-colored letter (the pair keeps the text contrast floor).
pub(crate) fn explicit_badge<'a>() -> iced::Element<'a, Message> {
    explicit_badge_sized(9.0)
}

/// [`explicit_badge`] with its letter at `px` (9 in rows): every
/// dimension of the row chip scales by `px / 9`, so a larger label
/// keeps the same near-square shape.
pub(crate) fn explicit_badge_sized<'a>(px: f32) -> iced::Element<'a, Message> {
    use iced::widget::{container, text};
    let k = px / 9.0;
    container(
        text("E")
            .size(px)
            .font(bold_font())
            .color(tk().window)
            .line_height(iced::widget::text::LineHeight::Absolute((11.0 * k).into())),
    )
    .padding([k, 4.0 * k])
    .style(move |_: &iced::Theme| container::Style {
        background: Some(tk().text_muted.into()),
        border: iced::Border {
            radius: card_r(2.0 * k).into(),
            ..Default::default()
        },
        ..Default::default()
    })
    .into()
}

/// Width of [`explicit_badge_sized`] at `px` (the letter measured in
/// the button font, close enough to bold for a layout reserve).
fn explicit_badge_width(px: f32) -> f32 {
    crate::fonts::button_text_width("E", px) + 8.0 * px / 9.0
}

/// `title` followed by the "E" label when `explicit` (the title as-is
/// otherwise), on one line.
pub(crate) fn with_explicit_badge<'a>(
    title: impl Into<iced::Element<'a, Message>>,
    explicit: bool,
) -> iced::Element<'a, Message> {
    use iced::widget::row;
    if !explicit {
        return title.into();
    }
    row![title.into(), explicit_badge()]
        .spacing(6)
        .align_y(iced::alignment::Vertical::Center)
        .into()
}

/// A wrapping title (Now Playing) with the "E" label after its last
/// word when `explicit`. The title is broken into lines here, at the
/// real width, so the label rides the last line centered on it (and
/// never drops onto a line of its own). A clean title stays a plain
/// `text`.
pub(crate) fn title_with_explicit_badge<'a>(
    title: &str,
    size: f32,
    explicit: bool,
    align: iced::alignment::Horizontal,
) -> iced::Element<'a, Message> {
    use iced::widget::{column, responsive, row, text, text::Wrapping};
    if !explicit {
        return text(title.to_string()).size(size).align_x(align).into();
    }
    let title = title.to_string();
    let badge_px = (size * 0.55).round().max(9.0);
    let gap = (size * 0.3).round().max(6.0);
    let badge_w = explicit_badge_width(badge_px);
    responsive(move |bounds| {
        let mut lines = wrap_words(&title, bounds.width, size, gap + badge_w);
        let last = lines.pop().unwrap_or_default();
        let line = |s: String| text(s).size(size).wrapping(Wrapping::None);
        let mut col = column(lines.into_iter().map(|l| line(l).into()));
        col = col.push(
            row![line(last), explicit_badge_sized(badge_px)]
                .spacing(gap)
                .align_y(iced::alignment::Vertical::Center),
        );
        col.width(iced::Fill).align_x(align).into()
    })
    .height(iced::Length::Shrink)
    .into()
}

/// Greedy word wrap of `s` into lines at most `width` px wide at
/// `size` px, the last line keeping `tail` px free (for a label after
/// it). A word wider than the line stays whole on its own line.
pub(crate) fn wrap_words(s: &str, width: f32, size: f32, tail: f32) -> Vec<String> {
    let fits = |l: &str, room: f32| crate::fonts::body_text_width(l, size) <= room;
    let mut lines: Vec<String> = Vec::new();
    let mut cur = String::new();
    for word in s.split_whitespace() {
        let next = if cur.is_empty() {
            word.to_string()
        } else {
            format!("{cur} {word}")
        };
        if cur.is_empty() || fits(&next, width) {
            cur = next;
        } else {
            lines.push(std::mem::replace(&mut cur, word.to_string()));
        }
    }
    // The label needs room on the last line: move its last word down
    // when it does not fit (a lone word keeps it, overflowing).
    if !fits(&cur, width - tail) {
        if let Some((head, word)) = cur.rsplit_once(' ') {
            lines.push(head.to_string());
            cur = word.to_string();
        }
    }
    lines.push(cur);
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn now_playing_title_wraps_and_keeps_room_for_the_label() {
        let title = "Song title number 1 with a longer name";
        let w = crate::fonts::body_text_width("Song title number 1 with a longer", 24.0) + 1.0;
        let tail = 40.0;
        let lines = wrap_words(title, w, 24.0, tail);
        // Every word kept, in order, no line wider than the column.
        assert_eq!(lines.join(" "), title);
        for l in &lines {
            assert!(crate::fonts::body_text_width(l, 24.0) <= w, "{l:?}");
        }
        // The last line leaves room for the label beside it.
        let last = lines.last().unwrap();
        assert!(crate::fonts::body_text_width(last, 24.0) <= w - tail);
        // Wide enough: one line. A lone long word stays whole.
        assert_eq!(wrap_words(title, 10_000.0, 24.0, tail).len(), 1);
        assert_eq!(
            wrap_words("Supercalifragilistic", 20.0, 24.0, tail),
            vec!["Supercalifragilistic"]
        );
    }

    #[test]
    fn label_moves_the_last_word_down_when_it_would_not_fit() {
        let title = "alpha beta";
        let w = crate::fonts::body_text_width(title, 20.0) + 1.0;
        assert_eq!(wrap_words(title, w, 20.0, 0.0), vec!["alpha beta"]);
        assert_eq!(wrap_words(title, w, 20.0, 30.0), vec!["alpha", "beta"]);
    }
}
