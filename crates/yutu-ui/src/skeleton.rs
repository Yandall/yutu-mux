//! yutu-ui skeleton: pulsing placeholders shaped like the content that
//! is loading (song rows, album rows, cards, the search page).
//!
//! Rules:
//! - Placeholders keep the real content's geometry (row heights, art
//!   sizes, card sizes), so nothing jumps when the data lands.
//! - Blocks are `surface_hover` (themes reach them) and pulse on the
//!   shared `spin_frame`, each row a step behind the one above, so the
//!   pulse ripples down. `spinner_running` keeps the frame turning
//!   while `skeleton_showing` holds.
//! - Text widths vary per row (`SKEL_WIDTHS`), so a list reads as a
//!   list instead of a grid of identical bars.

use super::*;

/// Title widths per row, in tenths of the text column.
const SKEL_WIDTHS: [u16; 6] = [7, 5, 8, 6, 4, 7];
/// Pulse speed per `Animate` tick and the lag between rows (radians).
const SKEL_SPEED: f32 = 0.15;
const SKEL_RIPPLE: f32 = 0.6;

/// Which parts a placeholder song row carries (mirrors the real row).
#[derive(Debug, Clone, Copy)]
pub(crate) struct SkelRow {
    /// Track number column (numbered rows, album rows).
    pub(crate) number: bool,
    /// Square row art (`ROW_ART`).
    pub(crate) art: bool,
    /// Second text line (artist).
    pub(crate) sub: bool,
    /// Trailing duration.
    pub(crate) meta: bool,
    pub(crate) height: f32,
}

impl SkelRow {
    /// Numbered song row with art (search, artist Popular, playlists).
    pub(crate) const SONG: SkelRow = SkelRow {
        number: true,
        art: true,
        sub: true,
        meta: true,
        height: TRACK_ROW_H,
    };
    /// History page row: art, two lines and the length, no number.
    pub(crate) const HISTORY: SkelRow = SkelRow {
        number: false,
        art: true,
        sub: true,
        meta: true,
        height: TRACK_ROW_H,
    };
    /// Album page row: number and title only.
    pub(crate) const ALBUM: SkelRow = SkelRow {
        number: true,
        art: false,
        sub: false,
        meta: true,
        height: ALBUM_ROW_H,
    };
    /// Queue panel row: art and two lines.
    pub(crate) const PANEL: SkelRow = SkelRow {
        number: false,
        art: true,
        sub: true,
        meta: false,
        height: TRACK_ROW_H,
    };
}

impl AppState {
    /// Something on screen is a skeleton (the pulse needs ticks).
    pub(crate) fn skeleton_showing(&self) -> bool {
        if self.page_reloading()
            || self.mix_loading()
            || (self.link_loading() && self.suggest_open())
            || self.theme_grid_pending()
        {
            return true;
        }
        match &self.route {
            Route::Search => self.search_skeleton_showing(),
            Route::Artist(id) => {
                self.artist_list_pending(id)
                    || (self.artist_page(id).is_none() && self.artist_page_pending(id))
            }
            Route::ArtistSongs(id) => {
                self.artist_songs_fetching(id) || self.artist_list_pending(id)
            }
            Route::Album(id) => self.album_list_pending(id),
            Route::RemotePlaylist(id) => self.remote_playlist_pending(id),
            Route::History => self.history_server_pending(),
            Route::Library => self.library_pending(),
            Route::Home => self.home_feed.loading && !self.home_feed_showing(),
            Route::Explore(target) => self.explore_pending(target),
            _ => false,
        }
    }

    /// Search page with a query in flight and nothing to show yet
    /// (or a reload replacing what shows).
    pub(crate) fn search_skeleton_showing(&self) -> bool {
        self.search_query.trim().len() >= 2
            && self.searching
            && ((results_empty(&self.results) && all_empty(&self.all_results))
                || self.page_reloading())
    }

    /// Remote playlist page waiting on its first songs.
    pub(crate) fn remote_playlist_pending(&self, id: &str) -> bool {
        self.remote_playlist_tracks(id).is_empty()
            && self.remote_playlist_loading.as_deref() == Some(id)
    }

    /// Pulse alpha for placeholder `i` (rows ripple top to bottom).
    fn skel_alpha(&self, i: usize) -> f32 {
        let phase = self.spin_frame as f32 * SKEL_SPEED - i as f32 * SKEL_RIPPLE;
        0.55 + 0.25 * phase.sin()
    }

    /// One placeholder block: `w` wide, `h` tall, pulsing as row `i`.
    pub(crate) fn skel_block(
        &self,
        w: iced::Length,
        h: f32,
        i: usize,
    ) -> iced::Element<'static, Message> {
        self.skel_block_r(w, h, i, tk().shape.art.min(h / 2.0))
    }

    /// [`Self::skel_block`] with its own corners.
    pub(crate) fn skel_block_r(
        &self,
        w: iced::Length,
        h: f32,
        i: usize,
        radius: f32,
    ) -> iced::Element<'static, Message> {
        use iced::widget::{container, Space};
        let a = self.skel_alpha(i);
        let base = tk().surface_hover;
        container(Space::new().width(w).height(iced::Length::Fixed(h)))
            .style(move |_: &iced::Theme| iced::widget::container::Style {
                background: Some(iced::Background::Color(iced::Color { a, ..base })),
                border: iced::Border {
                    radius: radius.into(),
                    ..Default::default()
                },
                ..Default::default()
            })
            .into()
    }

    /// A text-line placeholder taking `tenths` of the available width.
    pub(crate) fn skel_line(
        &self,
        tenths: u16,
        h: f32,
        i: usize,
    ) -> iced::Element<'static, Message> {
        use iced::widget::{row, Space};
        row![
            self.skel_block(iced::Length::FillPortion(tenths), h, i),
            Space::new().width(iced::Length::FillPortion(10 - tenths.min(10))),
        ]
        .into()
    }

    /// `n` placeholder song rows shaped like `kind`.
    pub(crate) fn skeleton_rows(
        &self,
        n: usize,
        kind: SkelRow,
    ) -> Vec<iced::Element<'static, Message>> {
        use iced::widget::{column, container, Space};
        use iced::Fill;
        (0..n)
            .map(|i| {
                let w = SKEL_WIDTHS[i % SKEL_WIDTHS.len()];
                let mut cells: Vec<iced::Element<'static, Message>> = Vec::new();
                if kind.number {
                    cells.push(
                        container(self.skel_block(iced::Length::Fixed(10.0), 10.0, i))
                            .width(iced::Length::Fixed(ALBUM_NUM_W))
                            .into(),
                    );
                }
                if kind.art {
                    cells.push(self.skel_block(iced::Length::Fixed(ROW_ART), ROW_ART, i));
                }
                let mut lines = column![self.skel_line(w, 11.0, i)].spacing(8).width(Fill);
                if kind.sub {
                    lines = lines.push(self.skel_line((w / 2).max(2), 9.0, i));
                }
                cells.push(lines.into());
                if kind.meta {
                    cells.push(self.skel_block(iced::Length::Fixed(30.0), 10.0, i));
                    cells.push(
                        Space::new()
                            .width(iced::Length::Fixed(ROW_ACTION_W * 2.0))
                            .into(),
                    );
                }
                container(
                    iced::widget::Row::with_children(cells)
                        .spacing(if kind.number { 8 } else { 9 })
                        .align_y(iced::alignment::Vertical::Center)
                        .padding(if kind.art { [8, 8] } else { [4, 8] }),
                )
                .width(Fill)
                .height(iced::Length::Fixed(kind.height))
                .align_y(iced::alignment::Vertical::Center)
                .into()
            })
            .collect()
    }

    /// Search popup row placeholder (a pasted link still loading):
    /// same frame as the popup's compact rows (32px art, two lines).
    pub(crate) fn suggest_skeleton_row(&self, i: usize) -> iced::Element<'static, Message> {
        use iced::widget::{column, container, row};
        use iced::Fill;
        let w = SKEL_WIDTHS[i % SKEL_WIDTHS.len()];
        container(
            row![
                self.skel_block(iced::Length::Fixed(32.0), 32.0, i),
                column![
                    self.skel_line(w, 10.0, i),
                    self.skel_line((w / 2).max(2), 8.0, i)
                ]
                .spacing(6)
                .width(Fill),
            ]
            .spacing(8)
            .align_y(iced::alignment::Vertical::Center)
            .padding(4),
        )
        .width(Fill)
        .height(iced::Length::Fixed(SUGGEST_ROW_H))
        .align_y(iced::alignment::Vertical::Center)
        .into()
    }

    /// A placeholder card (home and artist shelf geometry).
    fn skeleton_card(&self, i: usize) -> iced::Element<'static, Message> {
        use iced::widget::{column, container};
        let w = SKEL_WIDTHS[i % SKEL_WIDTHS.len()];
        container(
            column![
                self.skel_block(iced::Length::Fixed(HOME_PICK_ART), HOME_PICK_ART, i),
                column![
                    self.skel_line(w + 2, 11.0, i),
                    self.skel_line(w - 1, 9.0, i)
                ]
                .spacing(8),
            ]
            .spacing(10)
            .padding(8),
        )
        .width(iced::Length::Fixed(HOME_CARD_W))
        .height(iced::Length::Fixed(HOME_CARD_H))
        .into()
    }

    /// Placeholder card grid (Library page).
    pub(crate) fn skeleton_grid(&self, cards: usize) -> iced::Element<'static, Message> {
        iced::widget::Row::with_children((0..cards).map(|i| self.skeleton_card(i)))
            .spacing(10)
            .width(iced::Fill)
            .wrap()
            .vertical_spacing(10)
            .into()
    }

    /// Placeholder shelves (title + card strip), artist page style.
    pub(crate) fn skeleton_shelves(
        &self,
        shelves: usize,
        cards: usize,
    ) -> iced::Element<'static, Message> {
        use iced::widget::column;
        let sections: Vec<iced::Element<'static, Message>> = (0..shelves)
            .map(|s| {
                let strip: Vec<iced::Element<'static, Message>> =
                    (0..cards).map(|c| self.skeleton_card(s + c)).collect();
                column![
                    self.skel_block(iced::Length::Fixed(150.0), 16.0, s),
                    Self::card_strip(strip),
                ]
                .spacing(12)
                .into()
            })
            .collect();
        column(sections).spacing(24).into()
    }

    /// Page header meta line (counts, length), or a placeholder bar of
    /// the same height while the list behind the counts still loads
    /// ("0 songs · 0:00" would read as an empty page).
    pub(crate) fn meta_line(&self, pending: bool, meta: String) -> iced::Element<'static, Message> {
        self.meta_line_linked(pending, meta, None)
    }

    /// [`Self::meta_line`] whose `artist`, when the line holds it,
    /// opens the artist page (album header: "Queen · 1975 · 12 songs").
    pub(crate) fn meta_line_linked(
        &self,
        pending: bool,
        meta: String,
        artist: Option<&str>,
    ) -> iced::Element<'static, Message> {
        use iced::widget::{container, text};
        if let (false, Some(artist)) = (pending, artist) {
            return artist_line(&meta, artist, usize::MAX).size(12).into();
        }
        if pending {
            container(self.skel_block(iced::Length::Fixed(160.0), 10.0, 0))
                .height(iced::Length::Fixed(16.0))
                .align_y(iced::alignment::Vertical::Center)
                .into()
        } else {
            text(meta).size(12).color(tk().text_muted).into()
        }
    }

    /// Search page placeholder: the top-result card, then song rows.
    pub(crate) fn search_skeleton(&self) -> iced::Element<'static, Message> {
        use iced::widget::{column, container, row};
        use iced::Fill;
        let hero = container(
            row![
                self.skel_block(iced::Length::Fixed(120.0), 120.0, 0),
                column![
                    self.skel_line(2, 9.0, 0),
                    self.skel_line(6, 20.0, 0),
                    self.skel_line(4, 11.0, 0),
                ]
                .spacing(12)
                .width(Fill),
            ]
            .spacing(16)
            .align_y(iced::alignment::Vertical::Center),
        )
        .style(card_bg)
        .padding(16)
        .width(Fill);
        column![
            hero,
            column(self.skeleton_rows(6, SkelRow::SONG)).spacing(2),
        ]
        .spacing(16)
        .width(Fill)
        .into()
    }
}
