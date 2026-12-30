//! yutu-ui artist_shelves: the artist page's server shelves (Albums,
//! Singles & EPs, Videos, Featured on, Fans might also like, ...) as
//! Home-style card strips, and the full grid page behind a shelf's
//! "More" (the discography).

#[allow(unused_imports)]
use super::*;
use yutu_core::{ShelfItem, ShelfItemKind};

/// Scroll key of the horizontal strips (fade only: the body scroll
/// keeps its own key).
const STRIP_KEY: &str = "artist-strip";

/// Height of the artist Popular heading row (title + "Show all").
const POPULAR_HEAD_H: f32 = 32.0;

/// Where a banner looks when its image is taller than the box: 0 is
/// the top edge, 1 the bottom. Wide header images keep the top (faces
/// sit there, as on YouTube Music); square photos a little below it.
const BANNER_FOCUS_WIDE: f32 = 0.0;
const BANNER_FOCUS_SQUARE: f32 = 0.2;

/// The part of a `src` (w, h) image that fills a `dst` (w, h) banner:
/// the box's aspect, centered across, toward the focus (top) down.
/// `None` for empty sizes.
pub(crate) fn banner_crop(src: (u32, u32), dst: (f32, f32)) -> Option<iced::Rectangle<u32>> {
    let (sw, sh) = (src.0 as f32, src.1 as f32);
    if sw < 1.0 || sh < 1.0 || dst.0 < 1.0 || dst.1 < 1.0 {
        return None;
    }
    let box_aspect = dst.0 / dst.1;
    let (cw, ch) = if sw / sh > box_aspect {
        (sh * box_aspect, sh)
    } else {
        (sw, sw / box_aspect)
    };
    let focus = if sw / sh >= 1.5 {
        BANNER_FOCUS_WIDE
    } else {
        BANNER_FOCUS_SQUARE
    };
    Some(iced::Rectangle {
        x: ((sw - cw) / 2.0).round() as u32,
        y: ((sh - ch) * focus).round() as u32,
        width: cw.round().max(1.0) as u32,
        height: ch.round().max(1.0) as u32,
    })
}

impl AppState {
    /// Artist page header: the banner image across the content width
    /// (cropped to fit, fixed height so nothing jumps when it lands),
    /// a fade toward the bottom, and the name and meta line over it in
    /// `ART_FG`. A placeholder surface with a person glyph stands in
    /// until the image is on disk.
    pub(crate) fn artist_banner<'a>(
        &'a self,
        url: Option<&str>,
        name: String,
        pending: bool,
        meta: String,
    ) -> iced::Element<'a, Message> {
        use iced::widget::{column, container, image, text, Space, Stack};
        use iced::Fill;
        let h = self.artist_banner_h();
        let w = self.content_width();
        let art: iced::Element<'a, Message> = match url.and_then(|u| Some((u, self.art_handle(u)?)))
        {
            Some((u, handle)) => {
                let img = image(handle)
                    .content_fit(iced::ContentFit::Cover)
                    .border_radius(tk().shape.card)
                    .width(Fill)
                    .height(Fill);
                // Keep the people in frame: crop toward the top like
                // YouTube Music (source size read from the URL).
                match yutu_core::thumb_size(u).and_then(|src| banner_crop(src, (w, h))) {
                    Some(region) => img.crop(region).into(),
                    None => img.into(),
                }
            }
            None => container(icon("user-round", 48.0, tk().text_muted))
                .style(banner_bg)
                .center(Fill)
                .into(),
        };
        // Big like a poster, smaller for long names so they fit in two
        // lines (a bold glyph runs about 0.55 of the size wide).
        let pad = if w < HERO_STACK_BELOW { 16.0 } else { 28.0 };
        let chars = name.chars().count().max(1) as f32;
        let fit = 2.0 * (w - 2.0 * pad).max(0.0) / (0.55 * chars);
        let size = (w * 0.065).clamp(30.0, 68.0).min(fit.max(24.0));
        let meta: iced::Element<'a, Message> = if pending {
            self.meta_line(true, meta)
        } else {
            text(meta).size(13).color(ART_FG.scale_alpha(0.85)).into()
        };
        let info = container(
            column![
                text(name)
                    .size(size)
                    .font(bold_font())
                    .color(ART_FG)
                    .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
                meta,
            ]
            .spacing(4),
        )
        .padding(pad)
        .align_bottom(Fill)
        .width(Fill);
        Stack::with_children(vec![
            art,
            container(Space::new())
                .style(banner_scrim)
                .width(Fill)
                .height(Fill)
                .into(),
            info.into(),
        ])
        .width(Fill)
        .height(iced::Length::Fixed(h))
        .into()
    }

    /// One shelf card. Same press rules as every card: the whole card
    /// opens (album, artist, playlist) or plays (video, fresh queue);
    /// right click opens that kind's menu.
    pub(crate) fn shelf_card<'a>(
        &'a self,
        item: &ShelfItem,
        owner: &str,
    ) -> iced::Element<'a, Message> {
        self.shelf_card_styled(item, owner, card_button)
    }

    /// [`Self::shelf_card`] with its own button style.
    pub(crate) fn shelf_card_styled<'a>(
        &'a self,
        item: &ShelfItem,
        owner: &str,
        style: fn(&iced::Theme, iced::widget::button::Status) -> iced::widget::button::Style,
    ) -> iced::Element<'a, Message> {
        let art = item
            .thumbnail_url
            .as_deref()
            .map(|u| yutu_core::hires_thumb_url(u, 544));
        let (press, right) = match item.kind {
            ShelfItemKind::Album => (
                Message::OpenAlbum(item.id.clone()),
                Message::OpenAlbumMenu(item.id.clone()),
            ),
            ShelfItemKind::Artist => (
                Message::OpenArtist(item.id.clone()),
                Message::OpenArtistMenu(item.id.clone()),
            ),
            ShelfItemKind::Playlist => (
                Message::OpenSearchPlaylist(item.id.clone()),
                Message::OpenSearchPlaylistMenu(item.id.clone()),
            ),
            ShelfItemKind::Video => {
                let track = Self::shelf_video_track(item, owner);
                (
                    Message::ShelfVideo {
                        track: track.clone(),
                        menu: false,
                    },
                    Message::ShelfVideo { track, menu: true },
                )
            }
        };
        let busy = match item.kind {
            ShelfItemKind::Playlist => self.pending_playlist_look(&item.id),
            _ => None,
        };
        // Album and video cards link their artist, except on that
        // artist's own page (`owner`).
        let linked_artist = match item.kind {
            ShelfItemKind::Album | ShelfItemKind::Video => {
                item.artist.as_deref().filter(|a| *a != owner)
            }
            _ => None,
        };
        let art = self.art_or_artist(
            art.as_deref(),
            HOME_PICK_ART,
            item.kind == ShelfItemKind::Artist,
        );
        // Songs (video ids) show the live visualizer while they play.
        let art = if item.kind == ShelfItemKind::Video {
            self.live_art(art, &item.id, HOME_PICK_ART)
        } else {
            art
        };
        self.home_card_styled(
            self.pending_art(art, busy, HOME_PICK_ART, 24.0),
            item.title.clone(),
            item.subtitle.clone(),
            linked_artist,
            press,
            right,
            style,
        )
    }

    /// Shelf title row: the title, plus the "More" pill when the shelf
    /// has a full page the app can open.
    pub(crate) fn shelf_header<'a>(
        &self,
        title: &str,
        more: Option<Message>,
    ) -> iced::Element<'a, Message> {
        use iced::widget::{button, row, text};
        use iced::Fill;
        let title = text(title.to_string()).size(SECTION_TITLE).width(Fill);
        match more {
            Some(msg) => row![
                title,
                button(btn_text(self.language.shelf_more(), 12))
                    .style(ghost_button)
                    .on_press(msg)
                    .padding([6, 14]),
            ]
            .spacing(8)
            .align_y(iced::alignment::Vertical::Center)
            .into(),
            None => title.into(),
        }
    }

    /// Artist page Popular section: the heading row carries "Show all"
    /// at its far end (when the full list can hold more), and gets a
    /// little more air above and below than a plain section title. The
    /// row height is fixed, so the list never shifts when the button
    /// comes or goes.
    pub(crate) fn popular_section<'a>(
        &self,
        rows: Vec<iced::Element<'a, Message>>,
        show_all: Option<iced::Element<'a, Message>>,
    ) -> iced::Element<'a, Message> {
        use iced::widget::{column, row, text};
        use iced::Fill;
        let mut head = row![text(self.language.popular())
            .size(SECTION_TITLE)
            .width(Fill)]
        .align_y(iced::alignment::Vertical::Center)
        .height(iced::Length::Fixed(POPULAR_HEAD_H))
        .width(Fill);
        if let Some(button) = show_all {
            head = head.push(button);
        }
        let list: iced::Element<'a, Message> = if rows.is_empty() {
            text(self.language.section_empty())
                .size(12)
                .color(tk().text_muted)
                .into()
        } else {
            column(rows).spacing(2).into()
        };
        column![head, list]
            .spacing(10)
            .padding(iced::Padding::ZERO.top(6.0))
            .into()
    }

    /// Every server shelf of the artist page, in server order, each a
    /// horizontal card strip (like Home). `None` until the page lands,
    /// so the caller keeps its local fallback.
    pub(crate) fn artist_shelves_view(&self, route_id: &str) -> Option<iced::Element<'_, Message>> {
        use iced::widget::{column, row, scrollable};
        use iced::Fill;
        let channel = self.artist_channel_id(route_id)?;
        let page = self.artist_pages.get(&channel)?;
        let sections: Vec<iced::Element<'_, Message>> = page
            .shelves
            .iter()
            .enumerate()
            .map(|(i, shelf)| {
                let cards: Vec<iced::Element<'_, Message>> = shelf
                    .items
                    .iter()
                    .map(|item| self.shelf_card(item, &page.name))
                    .collect();
                let more = shelf.more.as_ref().map(|_| Message::OpenArtistShelfMore {
                    channel: channel.clone(),
                    shelf: i,
                });
                column![
                    self.shelf_header(&shelf.title, more),
                    scrollable(row(cards).spacing(10))
                        .direction(scrollable::Direction::Horizontal(slim_bar()))
                        .style(move |t, s| slim_scroll_alpha(t, s, self.scroll_opacity(STRIP_KEY)))
                        .on_scroll(|v| Message::Scrolled(STRIP_KEY, v.absolute_offset().x))
                        .width(Fill)
                        .height(iced::Length::Fixed(HOME_CARD_H + HOME_STRIP_GAP)),
                ]
                .spacing(10)
                .into()
            })
            .collect();
        Some(column(sections).spacing(16).into())
    }

    /// Full page behind a shelf's "More": the artist, the shelf title,
    /// then every card in a wrapping grid (the shelf's own cards stand
    /// in while the full grid loads).
    pub(crate) fn artist_shelf_view(
        &self,
        channel: &str,
        shelf: usize,
    ) -> iced::Element<'_, Message> {
        use iced::widget::{column, row, text};
        let Some(page) = self.artist_pages.get(channel) else {
            return text(self.language.section_empty())
                .size(12)
                .color(tk().text_muted)
                .into();
        };
        let title = page
            .shelves
            .get(shelf)
            .map(|s| s.title.clone())
            .unwrap_or_default();
        let cards: Vec<iced::Element<'_, Message>> = self
            .artist_shelf_cards(channel, shelf)
            .iter()
            .map(|item| self.shelf_card(item, &page.name))
            .collect();
        let loading = self.artist_grid_loading.is_some()
            && self.artist_shelf_grid_key() == self.artist_grid_loading;
        let heading: iced::Element<'_, Message> = if loading {
            row![
                text(title).size(PAGE_TITLE).font(bold_font()),
                Self::spinner_frame(self.spin_frame, 14.0, tk().text_muted),
            ]
            .spacing(10)
            .align_y(iced::alignment::Vertical::Center)
            .into()
        } else {
            text(title).size(PAGE_TITLE).font(bold_font()).into()
        };
        column![
            iced::widget::button(btn_text(page.name.clone(), 13).color(tk().text_muted))
                .style(row_click)
                .on_press(Message::OpenArtist(channel.to_string()))
                .padding(0),
            heading,
            Self::card_strip(cards),
        ]
        .spacing(10)
        .into()
    }

    /// Header numbers from the server once the full list has landed:
    /// the song count its header states (the rows when it gave none)
    /// and the list's total length. `None` before that, offline, or
    /// after a failed fetch (callers fall back to the local catalog).
    pub(crate) fn artist_server_meta(&self, route_id: &str) -> Option<(usize, u32)> {
        let channel = self.artist_channel_id(route_id)?;
        if !self.artist_full.contains(channel.as_str()) {
            return None;
        }
        let songs = self.artist_live_tracks(route_id)?;
        let total: u32 = songs.iter().map(|t| self.track_secs(t)).sum();
        let count = self
            .artist_full_count
            .get(channel.as_str())
            .map_or(songs.len(), |&n| n as usize);
        Some((count, total))
    }

    /// Full fetch of this artist's ranked shelf still in flight.
    pub(crate) fn artist_songs_fetching(&self, route_id: &str) -> bool {
        self.artist_channel_id(route_id).is_some_and(|c| {
            !self.artist_full.contains(c.as_str())
                && self.artist_full_loading.as_deref() == Some(c.as_str())
        })
    }

    /// Popular's "Show all" page: every ranked top song laid out like
    /// a playlist page (artist photo header, play/shuffle, numbered
    /// rows). The head paints at once; skeleton rows stand in below it
    /// while the full shelf loads.
    pub(crate) fn artist_songs_view(&self, route_id: &str) -> iced::Element<'_, Message> {
        use iced::widget::{column, row, text};
        use iced::Fill;
        let name = self.resolve_artist_name(route_id);
        let songs = self.artist_display_tracks(route_id);
        let fetching = self.artist_songs_fetching(route_id);
        let pending = songs.is_empty() && (fetching || self.artist_list_pending(route_id));
        let total: u32 = songs.iter().map(|t| self.track_secs(t)).sum();
        let mut rows: Vec<iced::Element<'_, Message>> = songs
            .iter()
            .filter(|t| !self.hides_track(t))
            .enumerate()
            .map(|(i, t)| self.artist_top_row(t, i + 1, route_id))
            .collect();
        if fetching || pending {
            rows.extend(self.skeleton_rows(5, SkelRow::SONG));
        }
        let (count, total) = self
            .artist_server_meta(route_id)
            .unwrap_or((songs.len(), total));
        let meta = self
            .language
            .playlist_meta(count, &fmt_total(u64::from(total)));
        let photo = self.artist_header_photo(route_id);
        column![
            self.hero_header(
                photo.as_deref(),
                160.0,
                true,
                column![
                    text(self.language.popular())
                        .size(12)
                        .color(tk().text_muted),
                    iced::widget::button(btn_text(name.clone(), 34).font(bold_font()))
                        .style(row_click)
                        .on_press(Message::OpenArtist(route_id.to_string()))
                        .padding(0),
                    self.meta_line(pending || fetching, meta),
                    row![
                        self.play_pill(Message::PlayAll),
                        self.shuffle_pill(self.language.shuffle_label(), Message::PlayAllShuffled),
                    ]
                    .spacing(8)
                    .align_y(iced::alignment::Vertical::Center)
                    .wrap()
                    .vertical_spacing(8),
                ]
                .spacing(6)
                .width(Fill)
                .into(),
            ),
            column(rows).spacing(2),
        ]
        .spacing(12)
        .into()
    }

    /// Card art slots for the shelf strips (artwork warming): every
    /// card of a strip sits on that strip's row.
    pub(crate) fn artist_shelf_art_slots(&self, route_id: &str, y0: f32) -> Vec<(String, f32)> {
        let Some(page) = self.artist_page(route_id) else {
            return Vec::new();
        };
        let mut y = y0;
        let mut slots = Vec::new();
        for shelf in &page.shelves {
            y += Self::text_h(SECTION_TITLE) + 10.0;
            slots.extend(shelf.items.iter().filter_map(|i| {
                i.thumbnail_url
                    .as_deref()
                    .map(|u| (yutu_core::hires_thumb_url(u, 544), y))
            }));
            y += HOME_CARD_H + HOME_STRIP_GAP + 16.0;
        }
        slots
    }
}
