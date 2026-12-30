//! yutu-ui library_page: the Library page, laid out like YouTube
//! Music's: two tabs (the whole library, what is saved on this device),
//! type chips, a sort pick, and a wrapping grid of cards.
//!
//! Rules:
//! - Signed in, the account's own library page decides the order
//!   (recent activity) and adds what the app does not hold locally:
//!   saved albums, artists and public playlists. It is read when the
//!   page shows, once per session and again when it ages out or on
//!   reload, and saved so the next launch paints it at once.
//! - Signed out (or before the first read), albums and artists come
//!   from the liked songs.
//! - The built-in lists (Favorites, Downloaded) always lead, whatever
//!   the sort. No chip picked shows every kind of card; picking the
//!   active chip again clears it.
//! - Long lists page in with "Show more" (cards and rows are built
//!   every frame).

use std::collections::{HashMap, HashSet};
#[cfg(feature = "innertube")]
use std::time::{Duration, Instant};

use super::*;
use crate::dropdown::dropdown;
use yutu_core::{OfflineKind, ShelfItem, ShelfItemKind, Track};

/// Cards or rows shown before "Show more", and added by each press.
const PAGE: usize = 100;
/// The account's library is read again after this long.
#[cfg(feature = "innertube")]
const FEED_TTL: Duration = Duration::from_secs(10 * 60);
/// Wait after a failed read.
#[cfg(feature = "innertube")]
const FEED_RETRY: Duration = Duration::from_secs(60);
/// Pref holding the last read.
#[cfg(feature = "innertube")]
const FEED_PREF: &str = "library_feed";
/// Tabs line, chips line and the gaps under them (art sweep estimate).
const HEAD_H: f32 = PILL_H + 14.0 + 34.0 + 14.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LibraryTab {
    #[default]
    Library,
    Downloads,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibraryFilter {
    Playlists,
    Songs,
    Albums,
    Artists,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LibrarySort {
    #[default]
    Recent,
    Az,
    Za,
}

impl LibrarySort {
    const ALL: [Self; 3] = [Self::Recent, Self::Az, Self::Za];

    fn label(self, l: Language) -> String {
        match self {
            Self::Recent => l.sort_recent(),
            Self::Az => l.sort_az(),
            Self::Za => l.sort_za(),
        }
    }
}

#[derive(Debug, Clone)]
pub enum LibraryMsg {
    Tab(LibraryTab),
    /// Pick a type chip (the active one again: everything).
    Filter(LibraryFilter),
    Sort(LibrarySort),
    More,
    /// The account's library page landed (for this `session_gen`).
    #[cfg(feature = "innertube")]
    Loaded {
        gen: u64,
        result: Result<Box<yutu_core::ServerLibrary>, String>,
    },
}

#[derive(Default)]
pub(crate) struct LibraryPage {
    pub(crate) tab: LibraryTab,
    pub(crate) filter: Option<LibraryFilter>,
    pub(crate) sort: LibrarySort,
    /// Extra pages shown by "Show more".
    more: usize,
    pub(crate) loading: bool,
    #[cfg(feature = "innertube")]
    pub(crate) feed: yutu_core::ServerLibrary,
    /// The saved read was looked up this run.
    #[cfg(feature = "innertube")]
    restored: bool,
    /// `session_gen` and time of the last good read.
    #[cfg(feature = "innertube")]
    fetched: Option<(u64, Instant)>,
    #[cfg(feature = "innertube")]
    pub(crate) failed_at: Option<Instant>,
}

/// One grid card.
pub(crate) enum LibraryCard<'a> {
    /// A playlist the app holds (Favorites and Downloaded included),
    /// borrowed: the grid is built every frame.
    Own(PlaylistHead<'a>),
    Item(ShelfItem),
}

impl LibraryCard<'_> {
    pub(crate) fn title(&self) -> &str {
        match self {
            Self::Own(p) => p.title,
            Self::Item(i) => &i.title,
        }
    }

    fn kind(&self) -> ShelfItemKind {
        match self {
            Self::Own(_) => ShelfItemKind::Playlist,
            Self::Item(i) => i.kind,
        }
    }
}

impl AppState {
    pub(crate) fn update_library(&mut self, msg: LibraryMsg) -> iced::Task<Message> {
        let page = &mut self.library_page;
        match msg {
            LibraryMsg::Tab(tab) => {
                page.tab = tab;
                page.more = 0;
                // Artists are never downloads: the chip is not offered.
                if tab == LibraryTab::Downloads && page.filter == Some(LibraryFilter::Artists) {
                    page.filter = None;
                }
            }
            LibraryMsg::Filter(f) => {
                page.filter = (page.filter != Some(f)).then_some(f);
                page.more = 0;
            }
            LibraryMsg::Sort(sort) => {
                page.sort = sort;
                page.more = 0;
                self.close_menu();
            }
            LibraryMsg::More => page.more += 1,
            #[cfg(feature = "innertube")]
            LibraryMsg::Loaded { gen, result } => {
                page.loading = false;
                if gen != self.session_gen || !self.signed_in() {
                    return iced::Task::none();
                }
                match result {
                    Ok(read) => self.library_landed(*read),
                    Err(e) => {
                        yutu_core::app_log::warn("live-detail", format_args!("library: {e}"));
                        self.library_page.failed_at = Some(Instant::now());
                    }
                }
            }
        }
        self.publish_mpris();
        self.ensure_visible_tasks()
    }

    /// Keep what a failed section showed before.
    #[cfg(feature = "innertube")]
    fn library_landed(&mut self, read: yutu_core::ServerLibrary) {
        let feed = &mut self.library_page.feed;
        feed.recent = read.recent.or(feed.recent.take());
        feed.albums = read.albums.or(feed.albums.take());
        feed.artists = read.artists.or(feed.artists.take());
        feed.songs = read.songs.or(feed.songs.take());
        self.library_page.fetched = Some((self.session_gen, Instant::now()));
        self.library_page.failed_at = None;
        self.absorb_library_feed();
        if let (Ok(store), Ok(raw)) = (
            yutu_core::LibraryStore::open(&self.library_path),
            serde_json::to_string(&self.library_page.feed),
        ) {
            let _ = store.set_pref(FEED_PREF, &raw);
        }
    }

    /// Cards into the entity maps (their pages and menus open), songs
    /// the catalog does not know yet into it.
    #[cfg(feature = "innertube")]
    fn absorb_library_feed(&mut self) {
        let feed = std::mem::take(&mut self.library_page.feed);
        for cards in [&feed.recent, &feed.albums, &feed.artists]
            .into_iter()
            .flatten()
        {
            self.register_shelf_items(cards, "");
        }
        let new: Vec<Track> = feed
            .songs
            .iter()
            .flatten()
            .filter(|t| !self.catalog.contains_key(&t.id))
            .cloned()
            .collect();
        if !new.is_empty() {
            self.merge_live_tracks(new);
        }
        self.library_page.feed = feed;
    }

    /// Read the account's library while its page shows (Tick and page
    /// open); drop it once signed out.
    #[cfg(feature = "innertube")]
    pub(crate) fn library_tick(&mut self, now: Instant) -> iced::Task<Message> {
        if !self.signed_in() {
            let page = &mut self.library_page;
            if page.fetched.is_some() || page.restored {
                page.feed = Default::default();
                page.fetched = None;
                page.restored = false;
                if let Ok(store) = yutu_core::LibraryStore::open(&self.library_path) {
                    let _ = store.set_pref(FEED_PREF, "");
                }
            }
            return iced::Task::none();
        }
        if self.route != Route::Library {
            return iced::Task::none();
        }
        if !self.library_page.restored {
            self.library_page.restored = true;
            let saved = yutu_core::LibraryStore::open(&self.library_path)
                .ok()
                .and_then(|s| s.get_pref(FEED_PREF).ok()?)
                .and_then(|raw| serde_json::from_str(&raw).ok());
            if let Some(feed) = saved {
                self.library_page.feed = feed;
                self.absorb_library_feed();
            }
        }
        let page = &self.library_page;
        let fresh = page
            .fetched
            .is_some_and(|(gen, at)| gen == self.session_gen && now.duration_since(at) < FEED_TTL);
        let cooling = page
            .failed_at
            .is_some_and(|at| now.duration_since(at) < FEED_RETRY);
        if self.connection.offline
            || page.loading
            || fresh
            || cooling
            || !crate::storage::session_unlocked()
        {
            return iced::Task::none();
        }
        self.library_page.loading = true;
        let (gen, hl) = (self.session_gen, self.language.hl());
        iced::Task::perform(
            async move {
                let auth = Self::session_search_auth();
                yutu_core::fetch_server_library(&auth, hl)
                    .await
                    .map(Box::new)
            },
            move |result| Message::Library(LibraryMsg::Loaded { gen, result }),
        )
    }

    /// Header reload button on this page.
    pub(crate) fn library_reload(&mut self) -> iced::Task<Message> {
        #[cfg(feature = "innertube")]
        {
            self.library_page.fetched = None;
            self.library_page.failed_at = None;
            let read = self.library_tick(Instant::now());
            iced::Task::batch([read, self.ensure_visible_tasks()])
        }
        #[cfg(not(feature = "innertube"))]
        self.ensure_visible_tasks()
    }

    /// First read in flight with nothing saved to show, or a reload.
    pub(crate) fn library_pending(&self) -> bool {
        #[cfg(feature = "innertube")]
        {
            let page = &self.library_page;
            page.tab == LibraryTab::Library
                && page.loading
                && (page.feed.recent.is_none() || self.page_reloading())
        }
        #[cfg(not(feature = "innertube"))]
        false
    }

    /// One section of the account's library, `None` when not read.
    fn feed_cards(&self, kind: Option<LibraryFilter>) -> Option<&[ShelfItem]> {
        #[cfg(feature = "innertube")]
        {
            let feed = &self.library_page.feed;
            let cards = match kind {
                None | Some(LibraryFilter::Playlists) => &feed.recent,
                Some(LibraryFilter::Albums) => &feed.albums,
                Some(LibraryFilter::Artists) => &feed.artists,
                Some(LibraryFilter::Songs) => return None,
            };
            cards.as_deref()
        }
        #[cfg(not(feature = "innertube"))]
        {
            let _ = kind;
            None
        }
    }

    /// Cards of the open tab in display order.
    pub(crate) fn library_cards(&self) -> Vec<LibraryCard<'_>> {
        let page = &self.library_page;
        let filter = page.filter;
        if filter == Some(LibraryFilter::Songs) {
            return Vec::new();
        }
        let wants = |kind: ShelfItemKind| match filter {
            None => kind != ShelfItemKind::Video,
            Some(LibraryFilter::Playlists) => kind == ShelfItemKind::Playlist,
            Some(LibraryFilter::Albums) => kind == ShelfItemKind::Album,
            Some(LibraryFilter::Artists) => kind == ShelfItemKind::Artist,
            Some(LibraryFilter::Songs) => false,
        };
        let (mut pinned, own): (Vec<_>, Vec<_>) = self
            .playlist_heads()
            .into_iter()
            .partition(|p| Self::is_builtin_playlist(p.id));
        let mut cards = match page.tab {
            LibraryTab::Library => self.library_all_cards(filter, &own),
            LibraryTab::Downloads => self.library_saved_cards(&own),
        };
        pinned.retain(|p| {
            wants(ShelfItemKind::Playlist)
                && (page.tab == LibraryTab::Library || p.id == Self::DOWNLOADED_ID)
        });
        cards.retain(|c| wants(c.kind()));
        match page.sort {
            LibrarySort::Recent => {}
            LibrarySort::Az => cards.sort_by_cached_key(|c| c.title().to_lowercase()),
            LibrarySort::Za => {
                cards.sort_by_cached_key(|c| std::cmp::Reverse(c.title().to_lowercase()))
            }
        }
        pinned
            .into_iter()
            .map(LibraryCard::Own)
            .chain(cards)
            .collect()
    }

    /// The library, most recent activity first: device-only playlists,
    /// then the account's order, then whatever it did not list.
    fn library_all_cards<'a>(
        &'a self,
        filter: Option<LibraryFilter>,
        heads: &[PlaylistHead<'a>],
    ) -> Vec<LibraryCard<'a>> {
        let mut cards: Vec<LibraryCard<'_>> = heads
            .iter()
            .rev()
            .filter(|p| !Self::is_server_playlist(p.id))
            .map(|p| LibraryCard::Own(*p))
            .collect();
        let mut own: HashMap<&str, PlaylistHead<'_>> = heads
            .iter()
            .filter(|p| Self::is_server_playlist(p.id))
            .map(|p| (p.id, *p))
            .collect();
        for item in self.feed_cards(filter).unwrap_or_default() {
            if item.kind != ShelfItemKind::Playlist {
                cards.push(LibraryCard::Item(item.clone()));
                continue;
            }
            match self.library_playlist_id(&item.id) {
                // Favorites leads the page already.
                Some(id) if id == Self::FAVORITES_ID => {}
                Some(id) => {
                    cards.extend(own.remove(id.as_str()).map(LibraryCard::Own));
                }
                None => cards.push(LibraryCard::Item(item.clone())),
            }
        }
        cards.extend(
            heads
                .iter()
                .filter(|p| own.contains_key(p.id))
                .map(|p| LibraryCard::Own(*p)),
        );
        if self.feed_cards(filter).is_none() {
            cards.extend(self.liked_entities().into_iter().map(LibraryCard::Item));
        }
        cards
    }

    /// Albums, then artists, of the liked songs, latest like first.
    fn liked_entities(&self) -> Vec<ShelfItem> {
        let mut seen: HashSet<(&str, &str)> = HashSet::new();
        let (mut albums, mut artists) = (Vec::new(), Vec::new());
        let item =
            |kind, id: String, title: &str, subtitle: String, art: Option<&String>| ShelfItem {
                kind,
                id,
                title: title.to_string(),
                subtitle,
                year: None,
                thumbnail_url: art.cloned(),
                artist: None,
            };
        for t in self
            .liked_order
            .iter()
            .rev()
            .filter_map(|id| self.catalog.get(id))
        {
            let artist = t.artist.split(", ").next().unwrap_or_default().trim();
            if let Some(album) = t.album.as_deref().filter(|a| !a.trim().is_empty()) {
                if seen.insert((album, &t.artist)) {
                    albums.push(item(
                        ShelfItemKind::Album,
                        Self::album_route(album, &t.artist),
                        album,
                        self.language.album_sub(&t.artist),
                        t.thumbnail_url.as_ref(),
                    ));
                }
            }
            if !artist.is_empty() && seen.insert(("", artist)) {
                artists.push(item(
                    ShelfItemKind::Artist,
                    artist.to_string(),
                    artist,
                    self.language.artist_label(),
                    None,
                ));
            }
        }
        albums.extend(artists);
        albums
    }

    /// Saved playlists and albums, latest first.
    fn library_saved_cards<'a>(&'a self, own: &[PlaylistHead<'a>]) -> Vec<LibraryCard<'a>> {
        let favorites = self
            .playlist_heads()
            .into_iter()
            .find(|p| p.id == Self::FAVORITES_ID);
        self.downloads
            .collections
            .iter()
            .rev()
            .filter_map(|c| {
                if c.kind != OfflineKind::Album {
                    if c.id == Self::FAVORITES_ID {
                        return favorites.map(LibraryCard::Own);
                    }
                    if let Some(p) = own.iter().find(|p| p.id == c.id) {
                        return Some(LibraryCard::Own(*p));
                    }
                }
                let (kind, subtitle) = match c.kind {
                    OfflineKind::Album => {
                        (ShelfItemKind::Album, self.language.album_sub(&c.subtitle))
                    }
                    _ => (
                        ShelfItemKind::Playlist,
                        self.language.playlist_sub(c.track_ids.len()),
                    ),
                };
                Some(LibraryCard::Item(ShelfItem {
                    kind,
                    id: c.id.clone(),
                    title: c.title.clone(),
                    subtitle,
                    year: None,
                    thumbnail_url: c.art_url.clone(),
                    artist: None,
                }))
            })
            .collect()
    }

    /// Song rows of the open tab: the Songs chip, and Downloads' list
    /// under its cards while no chip is picked.
    pub(crate) fn library_page_tracks(&self) -> Vec<Track> {
        let page = &self.library_page;
        let shown = matches!(
            (page.tab, page.filter),
            (_, Some(LibraryFilter::Songs)) | (LibraryTab::Downloads, None)
        );
        if !shown {
            return Vec::new();
        }
        let mut songs = match page.tab {
            LibraryTab::Downloads => {
                let mut v = self.downloaded_tracks();
                v.reverse();
                v
            }
            LibraryTab::Library => self.library_songs(),
        };
        songs.retain(|t| !self.hides_track(t));
        match page.sort {
            LibrarySort::Recent => {}
            LibrarySort::Az => songs.sort_by_cached_key(|t| t.title.to_lowercase()),
            LibrarySort::Za => {
                songs.sort_by_cached_key(|t| std::cmp::Reverse(t.title.to_lowercase()))
            }
        }
        songs
    }

    fn library_songs(&self) -> Vec<Track> {
        #[cfg(feature = "innertube")]
        if let Some(songs) = &self.library_page.feed.songs {
            return songs
                .iter()
                .map(|t| self.find_track(&t.id).unwrap_or_else(|| t.clone()))
                .collect();
        }
        let mut v = self.favorite_tracks();
        v.reverse();
        v
    }

    fn library_limit(&self) -> usize {
        PAGE * (1 + self.library_page.more)
    }

    /// Rows of the page's sort menu.
    pub(crate) fn library_sort_rows(&self) -> Vec<(String, bool, Message)> {
        LibrarySort::ALL
            .into_iter()
            .map(|s| {
                (
                    s.label(self.language),
                    s == self.library_page.sort,
                    Message::Library(LibraryMsg::Sort(s)),
                )
            })
            .collect()
    }

    pub(crate) fn library_view(&self) -> iced::Element<'_, Message> {
        use iced::widget::{column, text};
        let head = self.library_head();
        if self.library_pending() {
            return column![head, self.skeleton_grid(12)].spacing(16).into();
        }
        let limit = self.library_limit();
        let cards = self.library_cards();
        let songs = self.library_page_tracks();
        let hidden = cards.len().saturating_sub(limit) + songs.len().saturating_sub(limit);
        let mut body = column![head].spacing(16);
        if cards.is_empty() && songs.is_empty() {
            let note = match self.library_page.tab {
                LibraryTab::Library => self.language.library_empty(),
                LibraryTab::Downloads => self.language.downloads_empty(),
            };
            body = body.push(text(note).size(13).color(tk().text_muted));
        }
        if !cards.is_empty() {
            body = body.push(Self::card_strip(
                cards
                    .iter()
                    .take(limit)
                    .map(|c| self.library_card(c))
                    .collect(),
            ));
        }
        if !songs.is_empty() {
            let rows: Vec<iced::Element<'_, Message>> = songs
                .iter()
                .take(limit)
                .map(|t| self.home_song_row("library", t))
                .collect();
            // Under the cards they get a heading, like Home's shelves.
            body = body.push((!cards.is_empty()).then(|| {
                text(self.language.filter_songs())
                    .size(SECTION_TITLE)
                    .width(iced::Fill)
            }));
            body = body.push(column(rows).spacing(2));
        }
        if hidden > 0 {
            body = body.push(
                iced::widget::button(pill_label(self.language.show_more_count(hidden)))
                    .style(ghost_button)
                    .on_press(Message::Library(LibraryMsg::More))
                    .padding([12, 16])
                    .height(iced::Length::Fixed(PILL_H)),
            );
        }
        body.into()
    }

    /// Tabs with the sort pick at the far end, then the type chips.
    fn library_head(&self) -> iced::Element<'_, Message> {
        use iced::widget::{button, column, container, row, Space};
        use iced::Fill;
        let l = self.language;
        let page = &self.library_page;
        let tab = |label: String, tab: LibraryTab| {
            let active = page.tab == tab;
            column![
                button(btn_text(label, 15))
                    .style(tab_button(active))
                    .on_press(Message::Library(LibraryMsg::Tab(tab)))
                    .padding([6, 2]),
                container(Space::new())
                    .style(tab_underline(active))
                    .width(Fill)
                    .height(iced::Length::Fixed(2.0)),
            ]
            .width(iced::Length::Shrink)
        };
        let tabs = row![
            tab(l.nav_library(), LibraryTab::Library),
            tab(l.downloads_tab(), LibraryTab::Downloads),
        ]
        .spacing(20);
        let mut chips: Vec<(LibraryFilter, String)> = vec![
            (LibraryFilter::Playlists, l.filter_playlists()),
            (LibraryFilter::Songs, l.filter_songs()),
            (LibraryFilter::Albums, l.filter_albums()),
        ];
        if page.tab == LibraryTab::Library {
            chips.push((LibraryFilter::Artists, l.filter_artists()));
        }
        let chips = chips.into_iter().map(|(f, label)| {
            button(btn_text(label, 13))
                .style(search_chip(page.filter == Some(f)))
                .on_press(Message::Library(LibraryMsg::Filter(f)))
                .padding([8, 14])
                .into()
        });
        let chips = iced::widget::Row::with_children(chips)
            .spacing(8)
            .width(Fill)
            .wrap()
            .vertical_spacing(8);
        // One line while both fit; a narrow window gives the sort its own.
        let tools = row![self.library_history_button(), self.library_sort_button()].spacing(8);
        if self.hero_stacked() {
            column![tabs, chips, tools]
        } else {
            column![
                row![tabs, Space::new().width(Fill), tools]
                    .align_y(iced::alignment::Vertical::Center),
                chips,
            ]
        }
        .spacing(16)
        .into()
    }

    /// Round button to the History page, as on YouTube Music.
    fn library_history_button(&self) -> iced::Element<'_, Message> {
        use iced::widget::{button, container, text, tooltip};
        let face = button(
            container(btn_icon("history", 16.0, tk().text))
                .center_x(iced::Fill)
                .center_y(iced::Fill),
        )
        .style(ghost_button)
        .on_press(Message::Navigate(Route::History))
        .padding(0)
        .width(iced::Length::Fixed(PILL_H))
        .height(iced::Length::Fixed(PILL_H));
        tooltip(
            face,
            container(text(self.language.nav_history()).size(12).color(tk().text))
                .style(floating_panel_bg)
                .padding([8, 10]),
            tooltip::Position::Bottom,
        )
        .gap(6)
        .into()
    }

    fn library_sort_button(&self) -> iced::Element<'_, Message> {
        use iced::widget::{button, row};
        use iced::Fill;
        // As wide as its longest pick, so it never moves.
        let w = LibrarySort::ALL
            .iter()
            .map(|s| icon_pill_width(&s.label(self.language)))
            .fold(0.0, f32::max);
        let face = button(
            row![
                btn_icon("arrow-up-down", 13.0, tk().text_muted),
                btn_text(self.library_page.sort.label(self.language), 13),
            ]
            .spacing(6)
            .align_y(iced::alignment::Vertical::Center)
            .width(Fill)
            .height(Fill),
        )
        .style(ghost_button)
        .on_press(Message::OpenSelectMenu(SelectMenu::Library))
        .padding([0, 16])
        .width(iced::Length::Fixed(w))
        .height(iced::Length::Fixed(PILL_H));
        let menu = (self.sort_menu == Some(SelectMenu::Library))
            .then(|| self.select_menu_card(&SelectMenu::Library, 220.0));
        dropdown(face, menu).into()
    }

    /// The same card as Home's strips: press opens, right click lists
    /// the actions.
    fn library_card<'a>(&'a self, card: &LibraryCard<'a>) -> iced::Element<'a, Message> {
        match card {
            LibraryCard::Own(p) => self.home_card(
                match p.id {
                    Self::FAVORITES_ID => self.favorites_art(HOME_PICK_ART),
                    Self::DOWNLOADED_ID => self.downloaded_art(HOME_PICK_ART),
                    _ => self.mosaic_cover(p.tracks, HOME_PICK_ART),
                },
                p.title.to_string(),
                self.language.playlist_sub(p.len),
                None,
                Message::OpenPlaylist(p.id.to_string()),
                Message::OpenPlaylistMenu(p.id.to_string()),
            ),
            LibraryCard::Item(item) => self.shelf_card(item, ""),
        }
    }

    /// Cover slots of the page (see `body_art_slots`).
    pub(crate) fn library_art_slots(&self, y0: f32) -> Vec<(String, f32)> {
        let limit = self.library_limit();
        let cols = self.grid_cols();
        let mut y = y0 + HEAD_H;
        let mut slots = Vec::new();
        let cards = self.library_cards();
        for (i, card) in cards.iter().take(limit).enumerate() {
            let at = y + (i / cols) as f32 * GRID_PITCH;
            match card {
                LibraryCard::Own(p) if Self::is_builtin_playlist(p.id) => {}
                LibraryCard::Own(p) => {
                    let tiles = self.mosaic_tracks(p.tracks);
                    for t in &tiles {
                        let url = if tiles.len() == 1 {
                            self.hero_art_for(t)
                        } else {
                            self.art_url_for(t, ROW_ART)
                        };
                        slots.extend(url.map(|u| (u, at)));
                    }
                }
                LibraryCard::Item(item) => slots.extend(
                    item.thumbnail_url
                        .as_deref()
                        .map(|u| (yutu_core::hires_thumb_url(u, 544), at)),
                ),
            }
        }
        if !cards.is_empty() {
            y += cards.len().min(limit).div_ceil(cols) as f32 * GRID_PITCH + 40.0;
        }
        let mut songs = self.library_page_tracks();
        songs.truncate(limit);
        slots.extend(Self::track_row_slots(&songs, y, ROW_PITCH));
        slots
    }
}

#[cfg(test)]
#[path = "library_page_tests.rs"]
mod tests;
