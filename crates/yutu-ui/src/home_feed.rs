//! yutu-ui home_feed: the YouTube Music home (`FEmusic_home`), the
//! shelves the server builds for the session (Quick picks, Listen
//! again, Mixed for you, ...) in server order, with the mood chips on
//! top. Card shelves render like the artist page strips; song shelves
//! as horizontally scrolling columns of rows (the server's own row
//! count per column).
//!
//! Rules:
//! - The last plain feed is saved (`home_feed` pref) and paints at
//!   boot; the network refresh replaces it once it lands.
//! - Fetches run from Tick while Home shows: on first sight, after
//!   `HOME_FEED_TTL`, and after a sign in or out (`session_gen`).
//!   Failures retry after `HOME_FEED_RETRY`.
//! - Continuation pages follow the first one by themselves, up to
//!   `HOME_FEED_MAX_PAGES`; a newer request (`gen`) drops them.
//! - With no feed yet Home shows placeholder shelves; a first fetch
//!   that fails (or no connection) shows a short message instead.

#[allow(unused_imports)]
use super::*;
use crate::strips::{strip_title, Strip, STRIP_HEAD_H};
use std::time::{Duration, Instant};
use yutu_core::{HomePage, HomeShelf, LibraryStore, Track};

/// Age after which the feed refreshes while Home shows.
pub(crate) const HOME_FEED_TTL: Duration = Duration::from_secs(30 * 60);
/// Wait after a failed fetch before Tick tries again.
pub(crate) const HOME_FEED_RETRY: Duration = Duration::from_secs(60);
/// Continuation pages fetched after the first one.
pub(crate) const HOME_FEED_MAX_PAGES: u8 = 8;
/// Pref holding the last plain feed (JSON).
pub(crate) const HOME_FEED_PREF: &str = "home_feed";
/// Width of one song column in a song shelf.
const SONG_COL_W: f32 = 340.0;
/// Gap between shelves.
const SHELF_GAP: f32 = 18.0;
/// Header art (the artist of "Similar to") beside a shelf title.
const HEADER_ART: f32 = 40.0;

/// Home feed state: the shelves on screen plus the fetch bookkeeping.
#[derive(Debug, Default)]
pub(crate) struct HomeFeed {
    /// Every page so far: first page chips, then all shelves in
    /// server order; `continuation` is the next page to fetch.
    pub(crate) page: HomePage,
    /// Selected mood chip's params (`None` = the plain feed).
    pub(crate) chip: Option<String>,
    /// Request generation: answers of older requests are dropped.
    pub(crate) gen: u64,
    /// A page fetch is in flight.
    pub(crate) loading: bool,
    /// Continuation pages fetched for the current feed.
    pub(crate) pages: u8,
    /// When the first page of the current feed landed (`None` for a
    /// boot cache or nothing yet: due at once).
    pub(crate) fetched_at: Option<Instant>,
    pub(crate) failed_at: Option<Instant>,
    /// `session_gen` the feed on screen was fetched for.
    pub(crate) session: u64,
    /// `session_gen` of the request in flight (becomes `session` once
    /// its first page lands, so a failed refetch after a sign in still
    /// counts as due).
    pub(crate) asked_session: u64,
}

impl HomeFeed {
    /// A fetch is due: nothing in flight, not cooling down after a
    /// failure, and never fetched this run, aged out, or fetched for
    /// another session.
    pub(crate) fn due(&self, now: Instant, session: u64) -> bool {
        if self.loading {
            return false;
        }
        if self
            .failed_at
            .is_some_and(|at| now.saturating_duration_since(at) < HOME_FEED_RETRY)
        {
            return false;
        }
        match self.fetched_at {
            None => true,
            Some(at) => {
                self.session != session || now.saturating_duration_since(at) >= HOME_FEED_TTL
            }
        }
    }

    /// Fold one landed page in: a first page replaces the feed (the
    /// chips stay when a filtered answer brings none), a continuation
    /// appends its shelves.
    pub(crate) fn absorb(&mut self, page: HomePage, more: bool) {
        if more {
            self.page.shelves.extend(page.shelves);
            self.page.continuation = page.continuation;
            if page.visitor.is_some() {
                self.page.visitor = page.visitor;
            }
            self.pages = self.pages.saturating_add(1);
        } else {
            let chips = if page.chips.is_empty() {
                std::mem::take(&mut self.page.chips)
            } else {
                page.chips.clone()
            };
            self.page = HomePage { chips, ..page };
            self.pages = 0;
        }
    }

    /// Next continuation to fetch, while under the page cap.
    pub(crate) fn next_token(&self) -> Option<(String, Option<String>)> {
        (self.pages < HOME_FEED_MAX_PAGES)
            .then(|| self.page.continuation.clone())
            .flatten()
            .map(|t| (t, self.page.visitor.clone()))
    }
}

impl AppState {
    /// Session generation the feed belongs to (offline builds have no
    /// sessions).
    pub(crate) fn home_session(&self) -> u64 {
        #[cfg(feature = "innertube")]
        {
            self.session_gen
        }
        #[cfg(not(feature = "innertube"))]
        {
            0
        }
    }

    /// Tick hook while Home shows: start a fetch when one is due.
    pub(crate) fn home_feed_tick(&mut self, now: Instant) -> iced::Task<Message> {
        if self.connection.offline || !self.home_feed.due(now, self.home_session()) {
            return iced::Task::none();
        }
        self.home_feed_reload()
    }

    /// Fetch the first page of the feed (selected chip included),
    /// dropping whatever is still in flight. Offline builds
    /// have no feed.
    pub(crate) fn home_feed_reload(&mut self) -> iced::Task<Message> {
        #[cfg(feature = "innertube")]
        {
            let feed = &mut self.home_feed;
            feed.gen += 1;
            feed.loading = true;
            feed.asked_session = self.session_gen;
            yutu_core::app_log::info("live-detail", "home feed fetch");
            Self::home_feed_task(feed.gen, feed.chip.clone(), self.language.hl())
        }
        #[cfg(not(feature = "innertube"))]
        {
            iced::Task::none()
        }
    }

    /// One page of the feed landed (first page or continuation).
    pub(crate) fn on_home_feed_loaded(
        &mut self,
        gen: u64,
        more: bool,
        result: Result<HomePage, String>,
    ) -> iced::Task<Message> {
        if gen != self.home_feed.gen {
            return iced::Task::none();
        }
        match result {
            Ok(page) => {
                yutu_core::app_log::info(
                    "live-detail",
                    format_args!(
                        "home feed page arrived ({} shelves, more: {more})",
                        page.shelves.len()
                    ),
                );
                // A first page with no shelves is a hiccup: keep what
                // shows and retry later (same rule as artist shelves).
                if !more && page.shelves.is_empty() {
                    self.home_feed.loading = false;
                    self.home_feed.failed_at = Some(Instant::now());
                    return iced::Task::none();
                }
                self.absorb_home_shelves(&page.shelves);
                self.home_feed.absorb(page, more);
                if !more {
                    self.home_feed.fetched_at = Some(Instant::now());
                    self.home_feed.failed_at = None;
                    self.home_feed.session = self.home_feed.asked_session;
                }
                let mut tasks = Vec::new();
                match self.home_feed.next_token() {
                    #[cfg(feature = "innertube")]
                    Some((token, visitor)) => {
                        tasks.push(Self::home_feed_more_task(
                            gen,
                            token,
                            visitor,
                            self.language.hl(),
                        ));
                    }
                    _ => {
                        self.home_feed.loading = false;
                        self.persist_home_feed();
                    }
                }
                if self.route == Route::Home {
                    tasks.push(self.ensure_visible_tasks());
                }
                iced::Task::batch(tasks)
            }
            Err(e) => {
                yutu_core::app_log::warn("live-detail", format_args!("home feed failed: {e}"));
                self.home_feed.loading = false;
                if more {
                    // Keep the pages that landed; save them as is.
                    self.persist_home_feed();
                } else {
                    self.home_feed.failed_at = Some(Instant::now());
                }
                iced::Task::none()
            }
        }
    }

    /// Songs into the catalog (play and menus resolve ids there),
    /// cards into the entity maps (their pages and menus open).
    fn absorb_home_shelves(&mut self, shelves: &[HomeShelf]) {
        let songs: Vec<Track> = shelves.iter().flat_map(|s| s.songs.clone()).collect();
        if !songs.is_empty() {
            self.merge_live_tracks(songs);
        }
        for shelf in shelves {
            self.register_shelf_items(&shelf.cards, "");
            self.register_more(shelf.more.as_ref(), &shelf.title);
        }
    }

    pub(crate) fn home_strip_id(index: usize) -> String {
        format!("home-feed-{index}")
    }

    /// Pick a mood chip (picking the selected one goes back to the
    /// plain feed) and reload.
    pub(crate) fn pick_home_chip(&mut self, params: Option<String>) -> iced::Task<Message> {
        self.home_feed.chip = match params {
            Some(p) if self.home_feed.chip.as_deref() != Some(p.as_str()) => Some(p),
            _ => None,
        };
        self.home_feed_reload()
    }

    /// Play every song of a song shelf as a fresh queue.
    pub(crate) fn play_home_shelf(&mut self, index: usize) -> iced::Task<Message> {
        let Some(shelf) = self.home_feed.page.shelves.get(index) else {
            return iced::Task::none();
        };
        if shelf.songs.is_empty() {
            return iced::Task::none();
        }
        let (songs, title) = (shelf.songs.clone(), shelf.title.clone());
        let (songs, _) = self.drop_hidden(songs, 0);
        if songs.is_empty() {
            return iced::Task::none();
        }
        let task = self.queue_many(songs, title);
        self.publish_mpris();
        task
    }

    /// Save the plain feed so the next launch paints it at once
    /// (chip-filtered feeds are never saved).
    pub(crate) fn persist_home_feed(&self) {
        if self.home_feed.chip.is_some() || self.home_feed.page.shelves.is_empty() {
            return;
        }
        let page = HomePage {
            continuation: None,
            ..self.home_feed.page.clone()
        };
        let Ok(json) = serde_json::to_string(&page) else {
            return;
        };
        if let Ok(store) = LibraryStore::open(&self.library_path) {
            let _ = store.set_pref(HOME_FEED_PREF, &json);
        }
    }

    /// Boot: the saved feed (garbage or nothing leaves Home local until
    /// the first fetch lands). Due for a refresh at once.
    pub(crate) fn load_cached_home_feed(&mut self, store: &LibraryStore) {
        let Some(page) = store
            .get_pref(HOME_FEED_PREF)
            .unwrap_or(None)
            .and_then(|v| serde_json::from_str::<HomePage>(&v).ok())
        else {
            return;
        };
        self.absorb_home_shelves(&page.shelves);
        self.home_feed.page = page;
    }

    /// Songs of the feed in screen order (ctl `state` on Home).
    pub(crate) fn home_feed_tracks(&self) -> Vec<Track> {
        self.home_feed
            .page
            .shelves
            .iter()
            .flat_map(|s| s.songs.iter().cloned())
            .collect()
    }

    /// The feed is what Home shows.
    pub(crate) fn home_feed_showing(&self) -> bool {
        !self.home_feed.page.shelves.is_empty()
    }

    /// Mood chips: the selected one lit, a spinner beside them while a
    /// fetch runs.
    fn home_chips(&self) -> Option<iced::Element<'_, Message>> {
        use iced::widget::button;
        let chips = &self.home_feed.page.chips;
        if chips.is_empty() {
            return None;
        }
        let mut items: Vec<iced::Element<'_, Message>> = chips
            .iter()
            .map(|c| {
                let on = self.home_feed.chip.as_deref() == Some(c.params.as_str());
                button(btn_text(c.title.clone(), 13))
                    .style(search_chip(on))
                    .on_press(Message::HomeChip(Some(c.params.clone())))
                    .padding([8, 14])
                    .into()
            })
            .collect();
        if self.home_feed.loading && self.home_feed.pages == 0 {
            items.push(Self::spinner_frame(self.spin_frame, 14.0, tk().text_muted));
        }
        Some(
            iced::widget::Row::with_children(items)
                .spacing(8)
                .align_y(iced::alignment::Vertical::Center)
                .width(iced::Fill)
                .wrap()
                .vertical_spacing(8)
                .into(),
        )
    }

    /// Shelf header: optional art, the strapline over the title, a play
    /// pill for song shelves, "More" and the arrows.
    fn home_shelf_header<'a>(
        &'a self,
        shelf: &'a HomeShelf,
        index: usize,
        strip: &Strip,
    ) -> iced::Element<'a, Message> {
        use iced::widget::{column, row, text};
        use iced::Fill;
        let mut titles = column![].spacing(2).width(Fill);
        if let Some(strap) = &shelf.strapline {
            titles = titles.push(text(sentence_case(strap)).size(12).color(tk().text_muted));
        }
        titles = titles.push(
            text(shelf.title.clone())
                .size(section_title_size())
                .font(heading_font(body_font())),
        );
        let mut line = row![]
            .spacing(10)
            .align_y(iced::alignment::Vertical::Center);
        if let Some(url) = &shelf.thumbnail_url {
            line = line.push(self.artist_art(Some(url.as_str()), HEADER_ART));
        }
        line = line.push(strip_title(titles));
        if !shelf.songs.is_empty() {
            line = line.push(self.play_pill(Message::PlayHomeShelf(index)));
        }
        let more = shelf.more.as_ref().map(Self::explore_more_message);
        if let Some(controls) = self.strip_controls(Some(strip), more) {
            line = line.push(controls);
        }
        line.into()
    }

    /// Height of a shelf header (art slots follow the view's layout).
    fn home_header_h(shelf: &HomeShelf) -> f32 {
        let text_h = Self::text_h(section_title_size())
            + shelf
                .strapline
                .as_ref()
                .map_or(0.0, |_| Self::text_h(12.0) + 2.0);
        if shelf.songs.is_empty() {
            text_h.max(if shelf.thumbnail_url.is_some() {
                HEADER_ART
            } else {
                STRIP_HEAD_H
            })
        } else {
            text_h.max(PILL_H)
        }
    }

    /// Width of one song column: the fixed width, or the content
    /// width on narrow windows (a column never overflows the page).
    fn home_song_col_w(&self) -> f32 {
        SONG_COL_W.min(self.content_width().max(200.0))
    }

    /// One song shelf: columns of `rows` rows scrolling sideways, and
    /// the strip they make.
    fn home_song_grid<'a>(
        &'a self,
        shelf: &'a HomeShelf,
        index: usize,
    ) -> (Strip, iced::Element<'a, Message>) {
        use iced::widget::column;
        let rows = usize::from(shelf.rows.max(1));
        let scope = format!("home-feed-{index}");
        let col_w = self.home_song_col_w();
        // "Hide explicit songs" drops them from the grid too.
        let shown: Vec<&'a Track> = self
            .shown_tracks(&shelf.songs)
            .into_iter()
            .map(|(_, t)| t)
            .collect();
        let cols: Vec<iced::Element<'a, Message>> = shown
            .chunks(rows)
            .map(|chunk| {
                column(with_column_title_budget(col_w, || {
                    chunk
                        .iter()
                        .map(|t| self.home_song_row(&scope, t))
                        .collect::<Vec<_>>()
                }))
                .spacing(2)
                .width(iced::Length::Fixed(col_w))
                .into()
            })
            .collect();
        let strip = Strip {
            id: Self::home_strip_id(index),
            count: cols.len(),
            item_w: col_w,
            gap: 8.0,
            height: rows.min(shown.len()) as f32 * ROW_PITCH + HOME_STRIP_GAP,
            view_w: self.content_width(),
        };
        let view = self.strip_view(&strip, cols);
        (strip, view)
    }

    /// The YouTube Music home: chips, then every shelf in server order.
    /// Placeholder shelves until the first feed lands, a short message
    /// when it cannot.
    pub(crate) fn home_feed_view(&self) -> iced::Element<'_, Message> {
        use iced::widget::column;
        if !self.home_feed_showing() {
            let stuck = self.connection.offline
                || self.home_feed.failed_at.is_some()
                || cfg!(not(feature = "innertube"));
            if stuck && !self.home_feed.loading {
                return iced::widget::text(self.language.explore_failed())
                    .size(13)
                    .color(tk().text_muted)
                    .into();
            }
            return self.skeleton_shelves(3, 5);
        }
        let mut sections: Vec<iced::Element<'_, Message>> = Vec::new();
        sections.extend(self.home_chips());
        // Reload in flight: the chips stay, placeholder shelves stand
        // in for the old ones.
        if self.page_reloading() {
            sections.push(self.skeleton_shelves(3, 5));
            return column(sections).spacing(SHELF_GAP).into();
        }
        for (i, shelf) in self.home_feed.page.shelves.iter().enumerate() {
            let (strip, body) = if shelf.songs.is_empty() {
                let cards: Vec<iced::Element<'_, Message>> = shelf
                    .cards
                    .iter()
                    .map(|item| self.shelf_card(item, ""))
                    .collect();
                let strip = self.card_strip_of(Self::home_strip_id(i), cards.len());
                let view = self.strip_view(&strip, cards);
                (strip, view)
            } else {
                self.home_song_grid(shelf, i)
            };
            sections.push(
                column![self.home_shelf_header(shelf, i, &strip), body]
                    .spacing(10)
                    .into(),
            );
        }
        column(sections).spacing(SHELF_GAP).into()
    }

    /// Art slots of the feed for artwork warming, from the body top
    /// `y0`: every card of a strip and every song of a column sit on
    /// their row.
    pub(crate) fn home_feed_art_slots(&self, y0: f32) -> Vec<(String, f32)> {
        const CHIPS_H: f32 = 34.0;
        let mut y = y0;
        if !self.home_feed.page.chips.is_empty() {
            y += CHIPS_H + SHELF_GAP;
        }
        let mut slots = Vec::new();
        for shelf in &self.home_feed.page.shelves {
            if let Some(url) = &shelf.thumbnail_url {
                slots.push((url.clone(), y));
            }
            y += Self::home_header_h(shelf) + 10.0;
            if shelf.songs.is_empty() {
                slots.extend(shelf.cards.iter().filter_map(|i| {
                    i.thumbnail_url
                        .as_deref()
                        .map(|u| (yutu_core::hires_thumb_url(u, 544), y))
                }));
                y += HOME_CARD_H + HOME_STRIP_GAP;
            } else {
                let rows = usize::from(shelf.rows.max(1));
                for (k, t) in shelf.songs.iter().enumerate() {
                    if let Some(url) = t.thumbnail_url.as_deref().map(Self::row_art_url) {
                        slots.push((url, y + (k % rows) as f32 * ROW_PITCH));
                    }
                }
                y += rows.min(shelf.songs.len()) as f32 * ROW_PITCH + HOME_STRIP_GAP;
            }
            y += SHELF_GAP;
        }
        slots
    }
}
