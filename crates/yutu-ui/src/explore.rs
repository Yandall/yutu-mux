//! yutu-ui explore: YouTube Music's Explore (sidebar button) and the
//! pages its buttons open: New releases, Charts, Moods & genres and one
//! mood or genre. All of them are server sections in server order, so
//! one view draws every page (`yutu_core::raw_explore`).
//!
//! Rules:
//! - Pages are cached per target (`EXPLORE_KEEP`) and refetched when
//!   older than `HOME_FEED_TTL`, or after a sign in, sign out or
//!   language change; the old page stays up until the new one lands.
//! - Fetches run on navigation and from Tick while an Explore page
//!   shows (that covers back/forward). Failures retry after
//!   `HOME_FEED_RETRY`.
//! - Offline builds have no Explore button.

#[allow(unused_imports)]
use super::*;
use crate::home_feed::{HOME_FEED_RETRY, HOME_FEED_TTL};
use crate::strips::{Strip, STRIP_HEAD_H};
use std::collections::HashMap;
use std::time::Instant;
use yutu_core::{
    Artist, ChartTrend, ExploreItems, ExploreLink, ExploreMore, ExplorePage, ExploreSection,
    ExploreTarget, Ranked, ShelfItem, Track,
};

/// Pages kept in memory (oldest fetch dropped first).
const EXPLORE_KEEP: usize = 24;
/// Scroll key of the horizontal strips (fade only).
const STRIP_KEY: &str = "explore-strip";
/// Gap between sections, and between a section title and its items.
const SECTION_GAP: f32 = 18.0;
const TITLE_GAP: f32 = 10.0;
/// The page title's text size.
const PAGE_TITLE: f32 = 28.0;
/// Big page buttons (New releases, Charts, Moods & genres).
const TILE_H: f32 = 92.0;
/// Below this content width the page buttons stack as plain rows.
const TILES_MIN_W: f32 = 480.0;
const TILE_ROW_H: f32 = 48.0;
/// Mood and genre buttons: strip width (also the smallest in a grid).
const LINK_W: f32 = 190.0;
const LINK_MIN_W: f32 = 140.0;
const LINK_H: f32 = 44.0;
const LINK_GAP: f32 = 8.0;
/// Chart position cell (trend + number) before a list row, and the row
/// column's width.
const RANK_W: f32 = 48.0;
/// Dot of a chart entry that kept its place.
const TREND_DOT: f32 = 6.0;
const ROW_COL_W: f32 = 380.0;

#[derive(Debug)]
struct Cached {
    page: ExplorePage,
    at: Instant,
    session: u64,
    language: Language,
}

/// Explore state: the cached pages plus the fetch bookkeeping.
#[derive(Debug, Default)]
pub(crate) struct Explore {
    pages: HashMap<ExploreTarget, Cached>,
    /// Page being fetched and its request generation: answers of older
    /// requests are dropped.
    loading: Option<ExploreTarget>,
    pub(crate) gen: u64,
    failed: Option<(ExploreTarget, Instant)>,
    /// Session and language of the request in flight.
    asked: (u64, Language),
}

impl Explore {
    pub(crate) fn page(&self, target: &ExploreTarget) -> Option<&ExplorePage> {
        self.pages.get(target).map(|c| &c.page)
    }

    pub(crate) fn is_loading(&self, target: &ExploreTarget) -> bool {
        self.loading.as_ref() == Some(target)
    }

    /// A fetch of `target` is due: not in flight, not cooling down
    /// after a failure, and missing, aged out, or fetched for another
    /// session or language.
    pub(crate) fn due(
        &self,
        target: &ExploreTarget,
        now: Instant,
        session: u64,
        language: Language,
    ) -> bool {
        if self.is_loading(target) {
            return false;
        }
        if self.failed.as_ref().is_some_and(|(t, at)| {
            t == target && now.saturating_duration_since(*at) < HOME_FEED_RETRY
        }) {
            return false;
        }
        self.pages.get(target).is_none_or(|c| {
            c.session != session
                || c.language != language
                || now.saturating_duration_since(c.at) >= HOME_FEED_TTL
        })
    }

    /// Drop the wait after a failure.
    pub(crate) fn retry_now(&mut self) {
        self.failed = None;
    }

    /// Forget every page and orphan the request in flight.
    #[cfg(feature = "innertube")]
    pub(crate) fn clear(&mut self) {
        self.pages.clear();
        self.gen += 1;
        self.loading = None;
        self.failed = None;
    }

    fn store(&mut self, target: ExploreTarget, page: ExplorePage) {
        let (session, language) = self.asked;
        self.pages.insert(
            target,
            Cached {
                page,
                at: Instant::now(),
                session,
                language,
            },
        );
        if self.pages.len() > EXPLORE_KEEP {
            let oldest = self
                .pages
                .iter()
                .min_by_key(|(_, c)| c.at)
                .map(|(t, _)| t.clone());
            if let Some(t) = oldest {
                self.pages.remove(&t);
            }
        }
    }
}

impl AppState {
    /// Navigation and Tick hook: fetch the Explore page on screen when
    /// it is due (nothing on any other route).
    pub(crate) fn explore_tick(&mut self, now: Instant) -> iced::Task<Message> {
        let Route::Explore(target) = &self.route else {
            return iced::Task::none();
        };
        if self.connection.offline
            || !self
                .explore
                .due(target, now, self.home_session(), self.language)
        {
            return iced::Task::none();
        }
        let target = target.clone();
        self.explore_fetch(target)
    }

    /// Fetch one page now, dropping whatever is still in flight.
    pub(crate) fn explore_fetch(&mut self, target: ExploreTarget) -> iced::Task<Message> {
        #[cfg(feature = "innertube")]
        {
            self.explore.gen += 1;
            self.explore.failed = None;
            self.explore.loading = Some(target.clone());
            self.explore.asked = (self.home_session(), self.language);
            Self::explore_task(self.explore.gen, target, self.language.hl())
        }
        #[cfg(not(feature = "innertube"))]
        {
            let _ = target;
            iced::Task::none()
        }
    }

    /// An Explore page landed. A page with no sections is a hiccup: it
    /// counts as a failure, like an empty home feed.
    pub(crate) fn on_explore_loaded(
        &mut self,
        gen: u64,
        target: ExploreTarget,
        result: Result<ExplorePage, String>,
    ) -> iced::Task<Message> {
        if gen != self.explore.gen {
            return iced::Task::none();
        }
        self.explore.loading = None;
        let error = match result {
            Ok(page) if !page.sections.is_empty() => {
                self.absorb_explore(&page);
                self.explore.store(target, page);
                return if matches!(self.route, Route::Explore(_)) {
                    self.ensure_visible_tasks()
                } else {
                    iced::Task::none()
                };
            }
            Ok(_) => "empty page".to_string(),
            Err(e) => e,
        };
        yutu_core::app_log::warn(
            "live-detail",
            format_args!("explore page {} failed: {error}", target.browse_id),
        );
        self.explore.failed = Some((target, Instant::now()));
        iced::Task::none()
    }

    /// Songs into the catalog, cards into the entity maps (play, pages
    /// and menus resolve ids there), chart playlists with their title.
    fn absorb_explore(&mut self, page: &ExplorePage) {
        for section in &page.sections {
            match &section.items {
                ExploreItems::Songs(songs) => {
                    self.merge_live_tracks(songs.iter().map(|s| s.item.clone()).collect());
                }
                ExploreItems::Cards(cards) => self.register_shelf_items(cards, ""),
                ExploreItems::Artists(artists) => {
                    let items: Vec<ShelfItem> = artists.iter().map(|a| a.item.clone()).collect();
                    self.register_shelf_items(&items, "");
                }
                ExploreItems::Links(_) => {}
            }
            self.register_more(section.more.as_ref(), &section.title);
        }
    }

    /// A playlist behind a shelf's "More" opens under the shelf's title.
    pub(crate) fn register_more(&mut self, more: Option<&ExploreMore>, title: &str) {
        if let Some(ExploreMore::Playlist(id)) = more {
            self.remote_playlist_meta
                .entry(id.clone())
                .or_insert_with(|| yutu_core::PlaylistHit {
                    id: id.clone(),
                    title: title.to_string(),
                    author: String::new(),
                    detail: String::new(),
                    thumbnail_url: None,
                });
        }
    }

    pub(crate) fn explore_strip_id(target: &ExploreTarget, index: usize) -> String {
        let params = target.params.as_deref().unwrap_or("");
        format!("{}-{params}-{index}", target.browse_id)
    }

    /// Title of a page the server left unnamed: the home shelf that
    /// leads there, else Explore itself.
    fn explore_fallback_title(&self, target: &ExploreTarget) -> String {
        self.home_feed
            .page
            .shelves
            .iter()
            .find(|s| matches!(&s.more, Some(ExploreMore::Page(t)) if t == target))
            .map_or_else(|| self.language.nav_explore(), |s| s.title.clone())
    }

    /// Songs of the page in screen order (ctl `state`).
    pub(crate) fn explore_tracks(&self, target: &ExploreTarget) -> Vec<Track> {
        self.explore
            .page(target)
            .into_iter()
            .flat_map(|p| &p.sections)
            .filter_map(|s| match &s.items {
                ExploreItems::Songs(songs) => Some(songs.iter().map(|r| r.item.clone())),
                _ => None,
            })
            .flatten()
            .collect()
    }

    /// The page has nothing to show yet but is on its way.
    pub(crate) fn explore_pending(&self, target: &ExploreTarget) -> bool {
        self.explore.page(target).is_none()
            && !self.connection.offline
            && !self
                .explore
                .failed
                .as_ref()
                .is_some_and(|(t, _)| t == target)
    }

    pub(crate) fn explore_more_message(more: &ExploreMore) -> Message {
        match more {
            ExploreMore::Page(t) => Message::Navigate(Route::Explore(t.clone())),
            ExploreMore::Playlist(id) => Message::OpenSearchPlaylist(id.clone()),
        }
    }

    /// The Explore page on screen: its title, then every section.
    pub(crate) fn explore_view(&self, target: &ExploreTarget) -> iced::Element<'_, Message> {
        use iced::widget::{column, text};
        if self.page_reloading() || self.explore_pending(target) {
            return self.skeleton_shelves(3, 5);
        }
        let Some(page) = self.explore.page(target) else {
            return text(self.language.explore_failed())
                .size(13)
                .color(tk().text_muted)
                .into();
        };
        let title = if page.title.is_empty() {
            self.explore_fallback_title(target)
        } else {
            page.title.clone()
        };
        let mut sections: Vec<iced::Element<'_, Message>> =
            vec![text(title).size(PAGE_TITLE).font(bold_font()).into()];
        for (i, section) in page.sections.iter().enumerate() {
            let (strip, body) = self.explore_section(section, Self::explore_strip_id(target, i), i);
            sections.push(if section.title.is_empty() {
                body
            } else {
                let more = section.more.as_ref().map(Self::explore_more_message);
                column![
                    self.shelf_header(&section.title, more, strip.as_ref()),
                    body
                ]
                .spacing(TITLE_GAP)
                .into()
            });
        }
        column(sections).spacing(SECTION_GAP).into()
    }

    /// A section's items, and the strip they make unless they wrap.
    fn explore_section<'a>(
        &'a self,
        section: &'a ExploreSection,
        id: String,
        index: usize,
    ) -> (Option<Strip>, iced::Element<'a, Message>) {
        let rows = usize::from(section.rows.max(1));
        match &section.items {
            ExploreItems::Links(links) if Self::links_are_tiles(links) => {
                (None, self.explore_tiles(links))
            }
            ExploreItems::Links(links) if section.grid => {
                let (_, w) = self.explore_link_grid();
                let grid = iced::widget::Row::with_children(
                    links.iter().map(|l| Self::explore_link(l, w)),
                )
                .spacing(LINK_GAP)
                .width(iced::Fill)
                .wrap()
                .vertical_spacing(LINK_GAP);
                (None, grid.into())
            }
            ExploreItems::Links(links) => self.explore_columns(
                id,
                links
                    .iter()
                    .map(|l| Self::explore_link(l, LINK_W))
                    .collect(),
                rows,
                LINK_W,
                LINK_GAP,
                LINK_H,
            ),
            ExploreItems::Cards(cards) => {
                let cards: Vec<_> = cards.iter().map(|c| self.shelf_card(c, "")).collect();
                if section.grid {
                    (None, Self::card_strip(cards))
                } else {
                    self.explore_columns(id, cards, 1, HOME_CARD_W, HOME_CARD_GAP, HOME_CARD_H)
                }
            }
            ExploreItems::Songs(songs) => {
                let scope = format!("explore-{index}");
                self.explore_ranked(
                    id,
                    songs
                        .iter()
                        .filter(|s| !self.hides_track(&s.item))
                        .map(|s| Self::with_rank(s, self.home_song_row(&scope, &s.item)))
                        .collect(),
                    rows,
                )
            }
            ExploreItems::Artists(artists) => self.explore_ranked(
                id,
                artists
                    .iter()
                    .map(|a| Self::with_rank(a, self.explore_artist_row(&a.item)))
                    .collect(),
                rows,
            ),
        }
    }

    /// The three page buttons carry an icon; moods and genres a color.
    fn links_are_tiles(links: &[ExploreLink]) -> bool {
        links.iter().any(|l| l.icon.is_some())
    }

    /// Width of a column of songs or artists (never wider than the
    /// page).
    fn explore_row_col_w(&self) -> f32 {
        ROW_COL_W.min(self.content_width().max(200.0))
    }

    fn explore_ranked<'a>(
        &'a self,
        id: String,
        items: Vec<iced::Element<'a, Message>>,
        rows: usize,
    ) -> (Option<Strip>, iced::Element<'a, Message>) {
        self.explore_columns(id, items, rows, self.explore_row_col_w(), 2.0, TRACK_ROW_H)
    }

    /// Items in columns of `rows`, scrolling sideways.
    fn explore_columns<'a>(
        &'a self,
        id: String,
        items: Vec<iced::Element<'a, Message>>,
        rows: usize,
        col_w: f32,
        gap: f32,
        item_h: f32,
    ) -> (Option<Strip>, iced::Element<'a, Message>) {
        use iced::widget::column;
        let height = Self::strip_h(items.len(), rows, gap, item_h);
        let mut cols = Vec::new();
        let mut items = items.into_iter().peekable();
        while items.peek().is_some() {
            cols.push(
                column(items.by_ref().take(rows))
                    .spacing(gap)
                    .width(iced::Length::Fixed(col_w))
                    .into(),
            );
        }
        let strip = Strip {
            id,
            fade: STRIP_KEY,
            count: cols.len(),
            item_w: col_w,
            gap: gap.max(LINK_GAP),
            height,
            view_w: self.content_width(),
        };
        let view = self.strip_view(&strip, cols);
        (Some(strip), view)
    }

    fn strip_h(items: usize, rows: usize, gap: f32, item_h: f32) -> f32 {
        let rows = rows.min(items).max(1) as f32;
        rows * (item_h + gap) - gap + HOME_STRIP_GAP
    }

    /// Columns and button width of a mood grid: whole columns that fill
    /// the page.
    fn explore_link_grid(&self) -> (usize, f32) {
        let avail = self.content_width();
        // Two columns must fit the narrowest window.
        let min = if avail < TILES_MIN_W {
            LINK_MIN_W
        } else {
            LINK_W
        };
        let cols = (((avail + LINK_GAP) / (min + LINK_GAP)) as usize).max(1);
        let w = ((avail - LINK_GAP * (cols - 1) as f32) / cols as f32).floor();
        (cols, w)
    }

    /// A mood or genre button: its color as a bar, then the name.
    fn explore_link(link: &ExploreLink, width: f32) -> iced::Element<'static, Message> {
        use iced::widget::{button, container, row, text::Wrapping, Space};
        const PAD: f32 = 12.0;
        const BAR_W: f32 = 4.0;
        const BAR_GAP: f32 = 10.0;
        let color = link.color.map_or(tk().accent, argb_color);
        let bar = container(Space::new())
            .style(move |_: &iced::Theme| iced::widget::container::Style {
                background: Some(color.into()),
                border: iced::Border::default().rounded(BAR_W / 2.0),
                ..Default::default()
            })
            .width(iced::Length::Fixed(BAR_W))
            .height(iced::Length::Fixed(20.0));
        let room = width - 2.0 * PAD - BAR_W - BAR_GAP;
        button(
            row![
                bar,
                btn_text(fit_button_label(&link.title, room, 13.0), 13).wrapping(Wrapping::None),
            ]
            .spacing(BAR_GAP)
            .height(iced::Fill)
            .align_y(iced::alignment::Vertical::Center),
        )
        .style(card_button)
        .on_press(Message::Navigate(Route::Explore(link.target.clone())))
        .padding([0.0, PAD])
        .width(iced::Length::Fixed(width))
        .height(iced::Length::Fixed(LINK_H))
        .into()
    }

    /// The page buttons: side by side with the icon over the name, or
    /// one plain row each on narrow windows.
    fn explore_tiles(&self, links: &[ExploreLink]) -> iced::Element<'static, Message> {
        use iced::widget::{button, column, row};
        use iced::Fill;
        let stacked = self.content_width() < TILES_MIN_W;
        let tiles = links.iter().map(|l| {
            let glyph = match l.icon.as_deref() {
                Some("MUSIC_NEW_RELEASE") => "disc",
                Some("TRENDING_UP") => "trending-up",
                Some("STICKER_EMOTICON") => "smile",
                _ => "compass",
            };
            let label = btn_text(l.title.clone(), 15);
            let (face, height): (iced::Element<'static, Message>, f32) = if stacked {
                (
                    row![btn_icon(glyph, 18.0, tk().text), label]
                        .spacing(12)
                        .height(Fill)
                        .align_y(iced::alignment::Vertical::Center)
                        .into(),
                    TILE_ROW_H,
                )
            } else {
                (
                    column![
                        btn_icon(glyph, 22.0, tk().text),
                        iced::widget::Space::new().height(Fill),
                        label,
                    ]
                    .height(Fill)
                    .into(),
                    TILE_H,
                )
            };
            button(face)
                .style(card_button)
                .on_press(Message::Navigate(Route::Explore(l.target.clone())))
                .padding(if stacked { [0, 16] } else { [16, 16] })
                .width(Fill)
                .height(iced::Length::Fixed(height))
                .into()
        });
        if stacked {
            column(tiles).spacing(LINK_GAP).into()
        } else {
            row(tiles).spacing(LINK_GAP).into()
        }
    }

    /// A list row behind its chart position, when it has one.
    fn with_rank<'a, T>(
        entry: &Ranked<T>,
        row_el: iced::Element<'a, Message>,
    ) -> iced::Element<'a, Message> {
        use iced::widget::{container, row, text, Space};
        let Some(rank) = entry.rank else {
            return row_el;
        };
        let trend: iced::Element<'a, Message> = match entry.trend {
            Some(ChartTrend::Up) => icon("arrow-up", 14.0, TREND_UP),
            Some(ChartTrend::Down) => icon("arrow-down", 14.0, TREND_DOWN),
            Some(ChartTrend::Same) => container(Space::new())
                .style(|_: &iced::Theme| iced::widget::container::Style {
                    background: Some(tk().text_muted.into()),
                    border: iced::Border::default().rounded(TREND_DOT / 2.0),
                    ..Default::default()
                })
                .width(iced::Length::Fixed(TREND_DOT))
                .height(iced::Length::Fixed(TREND_DOT))
                .into(),
            None => Space::new().into(),
        };
        row![
            row![
                container(trend).center_x(iced::Length::Fixed(14.0)),
                text(rank.to_string()).size(13).color(tk().text),
            ]
            .spacing(6)
            .align_y(iced::alignment::Vertical::Center)
            .width(iced::Length::Fixed(RANK_W)),
            row_el,
        ]
        .align_y(iced::alignment::Vertical::Center)
        .into()
    }

    fn explore_artist_row(&self, item: &ShelfItem) -> iced::Element<'_, Message> {
        let artist = Artist {
            id: item.id.clone(),
            name: item.title.clone(),
            thumbnail_url: item.thumbnail_url.clone(),
        };
        self.artist_row(&artist, item.subtitle.clone())
    }

    /// Art slots of the page for artwork warming, from the body top
    /// `y0` (same layout as [`Self::explore_view`]).
    pub(crate) fn explore_art_slots(&self, target: &ExploreTarget, y0: f32) -> Vec<(String, f32)> {
        let Some(page) = self.explore.page(target) else {
            return Vec::new();
        };
        let mut y = y0 + Self::text_h(PAGE_TITLE) + SECTION_GAP;
        let mut slots = Vec::new();
        for section in &page.sections {
            if !section.title.is_empty() {
                y += STRIP_HEAD_H + TITLE_GAP;
            }
            let rows = usize::from(section.rows.max(1));
            let mut rows_h = |urls: Vec<Option<String>>| {
                let n = urls.len();
                slots.extend(
                    urls.into_iter()
                        .enumerate()
                        .filter_map(|(k, u)| Some((u?, y + (k % rows) as f32 * ROW_PITCH))),
                );
                Self::strip_h(n, rows, 2.0, TRACK_ROW_H)
            };
            y += match &section.items {
                ExploreItems::Songs(songs) => rows_h(
                    songs
                        .iter()
                        .filter(|s| !self.hides_track(&s.item))
                        .map(|s| s.item.thumbnail_url.as_deref().map(Self::row_art_url))
                        .collect(),
                ),
                ExploreItems::Artists(artists) => rows_h(
                    artists
                        .iter()
                        .map(|a| a.item.thumbnail_url.as_deref().map(Self::row_art_url))
                        .collect(),
                ),
                ExploreItems::Cards(cards) => {
                    let urls = cards
                        .iter()
                        .filter_map(|c| c.thumbnail_url.as_deref())
                        .map(|u| yutu_core::hires_thumb_url(u, 544));
                    if section.grid {
                        slots.extend(self.grid_art_slots(y, urls.collect()));
                        cards.len().div_ceil(self.grid_cols()) as f32 * GRID_PITCH - 10.0
                    } else {
                        slots.extend(urls.map(|u| (u, y)));
                        HOME_CARD_H + HOME_STRIP_GAP
                    }
                }
                ExploreItems::Links(links) if Self::links_are_tiles(links) => {
                    if self.content_width() < TILES_MIN_W {
                        links.len() as f32 * (TILE_ROW_H + LINK_GAP) - LINK_GAP
                    } else {
                        TILE_H
                    }
                }
                ExploreItems::Links(links) if section.grid => {
                    let (cols, _) = self.explore_link_grid();
                    links.len().div_ceil(cols) as f32 * (LINK_H + LINK_GAP) - LINK_GAP
                }
                ExploreItems::Links(links) => Self::strip_h(links.len(), rows, LINK_GAP, LINK_H),
            };
            y += SECTION_GAP;
        }
        slots
    }
}

/// `label` cut with "…" to `room` px of button text at `size`.
fn fit_button_label(label: &str, room: f32, size: f32) -> String {
    if button_text_width(label, size) <= room {
        return label.to_string();
    }
    let mut n = label.chars().count();
    while n > 1 {
        n -= 1;
        let cut: String = label.chars().take(n).collect();
        let cut = format!("{}…", cut.trim_end());
        if button_text_width(&cut, size) <= room {
            return cut;
        }
    }
    "…".to_string()
}
