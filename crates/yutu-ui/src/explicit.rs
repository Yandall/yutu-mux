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
        self.refresh_home_shelves();
    }

    /// Playback section row: the switch plus what it does.
    pub(crate) fn hide_explicit_setting(&self) -> iced::Element<'_, Message> {
        use iced::widget::{column, text, toggler};
        column![
            toggler(self.hide_explicit)
                .label(self.language.hide_explicit_label())
                .on_toggle(Message::SetHideExplicit)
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
    use iced::widget::{container, text};
    container(
        text("E")
            .size(9.0)
            .font(bold_font())
            .color(tk().window)
            .line_height(iced::widget::text::LineHeight::Absolute(11.0.into())),
    )
    .padding([1, 4])
    .style(|_: &iced::Theme| container::Style {
        background: Some(tk().text_muted.into()),
        border: iced::Border {
            radius: card_r(2.0).into(),
            ..Default::default()
        },
        ..Default::default()
    })
    .into()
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

/// A large wrapping title (Now Playing), centered, with the "E" label
/// flowing inline after its last word when `explicit`, so a long title
/// wraps with the label instead of pushing it out of the column. A
/// clean title stays a plain `text`.
pub(crate) fn title_with_explicit_badge<'a>(
    title: &str,
    size: f32,
    explicit: bool,
    align: iced::alignment::Horizontal,
) -> iced::Element<'a, Message> {
    use iced::widget::{rich_text, span, text, text::Span};
    if !explicit {
        return text(title.to_string()).size(size).align_x(align).into();
    }
    let badge = (size * 0.5).max(9.0);
    let spans: Vec<Span<'a, (), iced::Font>> = vec![
        span(title.to_string()),
        // Span padding only paints, so spaces hold the chip's room;
        // no-break spaces keep the label on the last word's line.
        span("\u{202F}\u{202F}"),
        span("\u{202F}E\u{202F}")
            .size(badge)
            .font(bold_font())
            .color(tk().window)
            .background(tk().text_muted)
            .border(iced::Border {
                radius: card_r(badge * 0.25).into(),
                ..Default::default()
            })
            // Shifted down: the chip hangs from the baseline.
            .padding(iced::Padding {
                top: -badge * 0.25,
                right: 2.0,
                bottom: badge * 0.45,
                left: 2.0,
            }),
    ];
    rich_text(spans).size(size).align_x(align).into()
}
