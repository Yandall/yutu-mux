//! Info dialogs: "Song info" (facts + credits), "Album info" (release,
//! length, notes) and "Artist info" (audience, views, biography), opened
//! from the song, album and artist context menus (`ctl info`), plus the
//! credits footnote under the lyrics.
//!
//! The data comes from `yutu_core::raw_info`: credits are fetched once
//! per song (with its lyrics, or when the dialog opens), album notes
//! once per album browse id, and the artist's About block rides the
//! artist page fetch the app already makes. Offline builds show what
//! the library knows (title, artist, album, length) and fetch nothing.

#[allow(unused_imports)]
use super::*;
use crate::row_button::row_button;
use std::collections::{HashMap, HashSet};
use yutu_core::{AboutText, AlbumAbout, SongCredits, Track};

/// Songs whose credits stay in memory (the oldest go first).
const CREDITS_CAP: usize = 256;
/// Album notes kept in memory.
const ALBUMS_CAP: usize = 64;
/// Dialog card width (clamped to the window).
const INFO_W: f32 = 460.0;
/// Header art size.
const INFO_ART: f32 = 88.0;
/// The close button's widget id (tests click it).
pub(crate) const INFO_CLOSE_ID: &str = "info-close";
/// Fact label column width.
const FACT_LABEL_W: f32 = 104.0;
/// Scroll key of the dialog body (scrollbar fade).
const INFO_SCROLL: &str = "info-body";

/// What an info dialog shows: a song id, or an album/artist route (the
/// same ids their menus and pages use).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InfoTarget {
    Song(String),
    Album(String),
    Artist(String),
}

#[derive(Debug, Clone)]
pub enum InfoMsg {
    Open(InfoTarget),
    Close,
    /// Album / artist names in the song dialog: close it, then open the
    /// song's album or artist (same as the menu's Go to entries).
    GoAlbum(String),
    GoArtist(String),
    CreditsLoaded {
        id: String,
        result: Result<SongCredits, String>,
    },
    AlbumLoaded {
        browse_id: String,
        result: Result<AlbumAbout, String>,
    },
}

/// One remote read: in flight, landed, or failed (a failure is shown,
/// and only a new dialog open retries it).
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(not(feature = "innertube"), allow(dead_code))]
pub(crate) enum Fetch<T> {
    Loading,
    Ready(T),
    Failed,
}

#[derive(Default)]
pub(crate) struct InfoUi {
    pub(crate) open: Option<InfoTarget>,
    pub(crate) credits: HashMap<String, Fetch<SongCredits>>,
    credits_order: Vec<String>,
    pub(crate) albums: HashMap<String, Fetch<AlbumAbout>>,
    albums_order: Vec<String>,
    /// Artist channels this dialog asked a page for: a page that never
    /// lands reads as failed instead of being asked for again in a loop.
    pub(crate) artist_asked: HashSet<String>,
    /// Format each song played this run streamed as (codec, bitrate,
    /// sample rate), read from the stream URL or the fetched bytes.
    pub(crate) stream_formats: HashMap<String, yutu_core::AudioFormat>,
    formats_order: Vec<String>,
}

impl InfoUi {
    fn put_credits(&mut self, id: String, state: Fetch<SongCredits>) {
        if !self.credits.contains_key(&id) {
            self.credits_order.push(id.clone());
        }
        self.credits.insert(id, state);
        while self.credits_order.len() > CREDITS_CAP {
            let old = self.credits_order.remove(0);
            self.credits.remove(&old);
        }
    }

    /// Remembers what a song played as (newest wins, oldest go first).
    pub(crate) fn put_stream_format(&mut self, id: &str, format: yutu_core::AudioFormat) {
        if self.stream_formats.insert(id.to_string(), format).is_none() {
            self.formats_order.push(id.to_string());
        }
        while self.formats_order.len() > CREDITS_CAP {
            let old = self.formats_order.remove(0);
            self.stream_formats.remove(&old);
        }
    }

    fn put_album(&mut self, id: String, state: Fetch<AlbumAbout>) {
        if !self.albums.contains_key(&id) {
            self.albums_order.push(id.clone());
        }
        self.albums.insert(id, state);
        while self.albums_order.len() > ALBUMS_CAP {
            let old = self.albums_order.remove(0);
            self.albums.remove(&old);
        }
    }
}

/// An artist's About as the dialog reads it.
enum ArtistState<'a> {
    Loading,
    Ready(&'a yutu_core::ArtistPage),
    Failed,
    /// Offline builds, or a name no channel was found for.
    Unknown,
}

impl AppState {
    pub(crate) fn update_info(&mut self, msg: InfoMsg) -> iced::Task<Message> {
        match msg {
            InfoMsg::Open(target) => {
                if self.modal_target() == 0.0 {
                    self.modal_anim = 0.0;
                }
                self.close_menu();
                self.show_suggest = false;
                self.clear_hovers();
                self.scroll_offsets.remove(INFO_SCROLL);
                self.info.open = Some(target.clone());
                let mut tasks: Vec<iced::Task<Message>> = Vec::new();
                match &target {
                    InfoTarget::Song(id) => {
                        // A failure retries on a new open.
                        if matches!(self.info.credits.get(id), Some(Fetch::Failed)) {
                            self.info.credits.remove(id);
                        }
                        tasks.extend(self.credits_fetch(id));
                        if let Some(t) = self.find_track(id) {
                            tasks.extend(self.large_art_task(&t));
                        }
                    }
                    InfoTarget::Album(route) => {
                        if let Some(browse) = self.album_browse_id(route) {
                            if matches!(self.info.albums.get(&browse), Some(Fetch::Failed)) {
                                self.info.albums.remove(&browse);
                            }
                        } else {
                            // Resolves the browse id (and warms the
                            // tracklist, as the menu does).
                            tasks.extend(self.album_fetch_tasks(route));
                        }
                        if let Some(url) = self.album_menu_cover(route) {
                            tasks.extend(self.artwork_tasks_for_urls(&[url]));
                        }
                    }
                    InfoTarget::Artist(route) => {
                        tasks.extend(self.artist_info_resolve(route));
                        if let Some(url) = self.artist_name_photo(route).1 {
                            tasks.extend(self.artwork_tasks_for_urls(&[url]));
                        }
                    }
                }
                tasks.extend(self.info_sync());
                self.publish_mpris();
                return iced::Task::batch(tasks);
            }
            InfoMsg::Close => {
                self.info.open = None;
            }
            InfoMsg::GoAlbum(track_id) => {
                self.info.open = None;
                return self.update(Message::OpenTrackAlbum(track_id));
            }
            InfoMsg::GoArtist(track_id) => {
                self.info.open = None;
                return self.update(Message::OpenTrackArtist(track_id));
            }
            InfoMsg::CreditsLoaded { id, result } => {
                let state = match result {
                    Ok(credits) => Fetch::Ready(credits),
                    Err(e) => {
                        yutu_core::app_log::warn("info", format!("credits {id}: {e}"));
                        Fetch::Failed
                    }
                };
                self.info.put_credits(id, state);
            }
            InfoMsg::AlbumLoaded { browse_id, result } => {
                let state = match result {
                    Ok(about) => Fetch::Ready(about),
                    Err(e) => {
                        yutu_core::app_log::warn("info", format!("album {browse_id}: {e}"));
                        Fetch::Failed
                    }
                };
                self.info.put_album(browse_id, state);
            }
        }
        iced::Task::none()
    }

    /// Credits fetch for a song, once (cached, in flight or failed
    /// skip; only real video ids ask). Offline builds fetch nothing.
    pub(crate) fn credits_fetch(&mut self, id: &str) -> Option<iced::Task<Message>> {
        if self.connection.offline
            || !yutu_core::is_video_id(id)
            || self.info.credits.contains_key(id)
        {
            return None;
        }
        #[cfg(feature = "innertube")]
        {
            self.info.put_credits(id.to_string(), Fetch::Loading);
            let id = id.to_string();
            let hl = self.language.hl();
            Some(iced::Task::perform(
                async move {
                    let result = yutu_core::raw_info::raw_song_credits(&id, hl).await;
                    (id, result)
                },
                |(id, result)| Message::Info(InfoMsg::CreditsLoaded { id, result }),
            ))
        }
        #[cfg(not(feature = "innertube"))]
        None
    }

    /// Name-only artist routes resolve their channel first (same
    /// search the artist page uses); known channels need nothing.
    fn artist_info_resolve(&mut self, route: &str) -> Option<iced::Task<Message>> {
        #[cfg(feature = "innertube")]
        if self.artist_channel_id(route).is_none()
            && self.artist_resolving.as_deref() != Some(route)
        {
            let name = self.resolve_artist_name(route);
            if !name.is_empty() {
                self.artist_resolving = Some(route.to_string());
                return Some(Self::artist_resolve_task(route.to_string(), name));
            }
        }
        let _ = route;
        None
    }

    /// Runs after every update while a dialog is open: starts the read
    /// it still needs once its id is known (an album's browse id or an
    /// artist's channel may land after the dialog opened).
    pub(crate) fn info_sync(&mut self) -> Option<iced::Task<Message>> {
        let target = self.info.open.clone()?;
        #[cfg(feature = "innertube")]
        match target {
            InfoTarget::Song(_) => {}
            InfoTarget::Album(route) => {
                let browse = self.album_browse_id(&route)?;
                if self.info.albums.contains_key(&browse) {
                    return None;
                }
                self.info.put_album(browse.clone(), Fetch::Loading);
                let hl = self.language.hl();
                return Some(iced::Task::perform(
                    async move {
                        let result = yutu_core::raw_info::raw_album_about(&browse, hl).await;
                        (browse, result)
                    },
                    |(browse_id, result)| Message::Info(InfoMsg::AlbumLoaded { browse_id, result }),
                ));
            }
            InfoTarget::Artist(route) => {
                let channel = self.artist_channel_id(&route)?;
                if self.artist_pages.contains_key(&channel)
                    || !self.info.artist_asked.insert(channel.clone())
                {
                    return None;
                }
                return self.artist_page_fetch(&channel);
            }
        }
        let _ = target;
        None
    }

    /// Landed, non-empty credits of a song.
    pub(crate) fn song_credits(&self, id: &str) -> Option<&SongCredits> {
        match self.info.credits.get(id) {
            Some(Fetch::Ready(c)) if !c.is_empty() => Some(c),
            _ => None,
        }
    }

    /// Artist name and photo (544 key) for any artist route: the
    /// search/shelf hit, else the page's own header.
    pub(crate) fn artist_name_photo(&self, id: &str) -> (String, Option<String>) {
        match self.artist_hit(id) {
            Some(a) => (
                a.name.clone(),
                a.thumbnail_url
                    .as_deref()
                    .map(|u| yutu_core::hires_thumb_url(u, 544)),
            ),
            None => (self.resolve_artist_name(id), self.artist_header_photo(id)),
        }
    }

    fn artist_state(&self, route: &str) -> ArtistState<'_> {
        if let Some(page) = self.artist_page(route) {
            return ArtistState::Ready(page);
        }
        if !cfg!(feature = "innertube") {
            return ArtistState::Unknown;
        }
        match self.artist_channel_id(route) {
            Some(channel) if self.artist_page_loading.as_deref() == Some(channel.as_str()) => {
                ArtistState::Loading
            }
            Some(channel) if self.info.artist_asked.contains(&channel) => ArtistState::Failed,
            Some(_) => ArtistState::Loading,
            None if self.artist_resolving.as_deref() == Some(route) => ArtistState::Loading,
            None => ArtistState::Unknown,
        }
    }

    /// Album notes for a route: `None` while nothing remote is known
    /// (still resolving, or offline).
    fn album_state(&self, route: &str) -> Option<&Fetch<AlbumAbout>> {
        let browse = self.album_browse_id(route)?;
        self.info.albums.get(&browse)
    }

    fn album_resolving_info(&self, route: &str) -> bool {
        cfg!(feature = "innertube")
            && self.album_browse_id(route).is_none()
            && self.album_resolving.as_deref() == Some(route)
    }

    /// The open info dialog (scrim/Esc/the top-right X dismiss it).
    pub(crate) fn info_dialog(&self) -> Option<iced::Element<'_, Message>> {
        use iced::widget::{button, column, container, row, scrollable, text};
        use iced::Fill;
        let target = self.info.open.as_ref()?;
        let (art, kind, title, sub, body) = match target {
            InfoTarget::Song(id) => self.song_info_parts(id),
            InfoTarget::Album(route) => self.album_info_parts(route),
            InfoTarget::Artist(route) => self.artist_info_parts(route),
        };
        let header = row![
            art,
            column![
                text(kind).size(12).color(tk().text_muted),
                text(title).size(18).font(bold_font()),
                text(sub).size(13).color(tk().text_muted),
            ]
            .spacing(2)
            .width(Fill),
            // Pinned to the card's top-right corner, above the title.
            container(
                container(
                    button(btn_icon("x", 16.0, tk().text_muted))
                        .style(icon_hover)
                        .on_press(Message::Info(InfoMsg::Close))
                        .padding(6),
                )
                .id(iced::widget::Id::new(INFO_CLOSE_ID)),
            )
            .height(iced::Length::Fixed(INFO_ART))
            .align_y(iced::alignment::Vertical::Top),
        ]
        .spacing(14)
        .align_y(iced::alignment::Vertical::Center);
        let window_h = self.window.map(|s| s.height).unwrap_or(800.0);
        let body_max = (window_h - 240.0).clamp(120.0, 520.0);
        let body = container(
            scrollable(column(body).spacing(14).width(Fill).padding(iced::Padding {
                right: 12.0,
                ..Default::default()
            }))
            .direction(iced::widget::scrollable::Direction::Vertical(slim_bar()))
            .style(move |t, s| slim_scroll_alpha(t, s, self.scroll_opacity(INFO_SCROLL)))
            .on_scroll(|v| Message::Scrolled(INFO_SCROLL, v.absolute_offset().y))
            .height(iced::Length::Shrink)
            .width(Fill),
        )
        .max_height(body_max);
        let card: iced::Element<'_, Message> =
            container(column![header, body].spacing(14).width(Fill))
                .style(card_bg)
                .padding(18)
                .width(iced::Length::Fixed(
                    INFO_W.min((self.center_width() - 32.0).max(280.0)),
                ))
                .into();
        Some(self.modal_frame(card, Message::Info(InfoMsg::Close)))
    }

    /// Song dialog: header, facts (album and artist open their pages),
    /// then the credits.
    fn song_info_parts(&self, id: &str) -> InfoParts<'_> {
        let track = self.find_track(id);
        let art = match &track {
            Some(t) => self.thumb_hero(t, INFO_ART),
            None => self.art_thumb(None, INFO_ART),
        };
        let mut body: Vec<iced::Element<'_, Message>> = Vec::new();
        if let Some(t) = &track {
            body.push(self.song_facts(t));
        }
        let mut section: Vec<iced::Element<'_, Message>> =
            vec![section_title(self.language.info_credits())];
        match self.info.credits.get(id) {
            Some(Fetch::Ready(c)) if !c.is_empty() => {
                section.extend(
                    c.groups
                        .iter()
                        .map(|g| fact_row(g.role.clone(), g.names.join("\n"))),
                );
            }
            Some(Fetch::Ready(_)) => section.push(note(self.language.info_no_credits())),
            Some(Fetch::Failed) => section.push(note(self.language.info_failed())),
            Some(Fetch::Loading) => section.push(note(self.language.info_loading())),
            // Not asked: offline builds, local uploads.
            None => section.push(note(self.language.info_no_credits())),
        }
        body.push(iced::widget::column(section).spacing(8).into());
        let (title, sub) = match &track {
            Some(t) => (t.title.clone(), t.artist.clone()),
            None => (id.to_string(), String::new()),
        };
        (art, self.language.song_info(), title, sub, body)
    }

    fn song_facts(&self, t: &Track) -> iced::Element<'_, Message> {
        let mut rows: Vec<iced::Element<'_, Message>> = Vec::new();
        if !t.artist.is_empty() {
            rows.push(fact_link(
                self.language.info_artist(),
                t.artist.clone(),
                Message::Info(InfoMsg::GoArtist(t.id.clone())),
            ));
        }
        if let Some(album) = t.album.as_deref().filter(|a| !a.is_empty()) {
            rows.push(fact_link(
                self.language.info_album(),
                album.to_string(),
                Message::Info(InfoMsg::GoAlbum(t.id.clone())),
            ));
        }
        if t.duration_secs > 0 {
            rows.push(fact_row(
                self.language.info_length(),
                fmt_time(t.duration_secs as f64),
            ));
        }
        let kind = if t.is_video {
            self.language.info_type_video()
        } else {
            self.language.info_type_song()
        };
        let kind = if t.explicit {
            format!("{kind} · {}", self.language.info_explicit())
        } else {
            kind
        };
        rows.push(fact_row(self.language.info_type(), kind));
        if let Some(plays) = t.plays.as_deref().filter(|p| !p.is_empty()) {
            rows.push(fact_row(self.language.info_plays(), plays.to_string()));
        }
        // Only songs played this run: the stream picked tells the quality.
        if let Some(format) = self.info.stream_formats.get(&t.id) {
            rows.push(fact_row(self.language.info_audio(), format.label()));
        }
        iced::widget::column(rows).spacing(8).into()
    }

    /// Album dialog: release type and year, length, then the notes.
    fn album_info_parts(&self, route: &str) -> InfoParts<'_> {
        let (local_title, local_artist, year) = self.album_menu_info(route);
        let art = self.art_thumb(self.album_menu_cover(route).as_deref(), INFO_ART);
        let remote = match self.album_state(route) {
            Some(Fetch::Ready(a)) => Some(a),
            _ => None,
        };
        let title = remote
            .map(|a| a.title.clone())
            .filter(|t| !t.is_empty())
            .unwrap_or(local_title);
        let artist = remote
            .map(|a| a.artist.clone())
            .filter(|t| !t.is_empty())
            .unwrap_or(local_artist);
        let mut facts: Vec<iced::Element<'_, Message>> = Vec::new();
        match remote.and_then(|a| a.kind.clone()) {
            Some(kind) => facts.push(fact_row(self.language.info_release(), kind)),
            None => {
                if let Some(y) = year {
                    facts.push(fact_row(self.language.info_release(), y.to_string()));
                }
            }
        }
        let stats = remote.and_then(|a| a.stats.clone()).or_else(|| {
            let n = self.album_display_tracks(route).len();
            (n > 0).then(|| n.to_string())
        });
        if let Some(stats) = stats {
            facts.push(fact_row(self.language.info_tracks(), stats));
        }
        let mut body: Vec<iced::Element<'_, Message>> = Vec::new();
        if !facts.is_empty() {
            body.push(iced::widget::column(facts).spacing(8).into());
        }
        match self.album_state(route) {
            Some(Fetch::Ready(a)) => match &a.description {
                Some(d) => body.push(self.about_section(d)),
                None if body.is_empty() => body.push(note(self.language.info_no_details())),
                None => {}
            },
            Some(Fetch::Failed) => body.push(note(self.language.info_failed())),
            Some(Fetch::Loading) => body.push(note(self.language.info_loading())),
            None if self.album_resolving_info(route) => {
                body.push(note(self.language.info_loading()))
            }
            None if body.is_empty() => body.push(note(self.language.info_no_details())),
            None => {}
        }
        (art, self.language.album_info(), title, artist, body)
    }

    /// Artist dialog: audience, views, subscribers, then the biography.
    fn artist_info_parts(&self, route: &str) -> InfoParts<'_> {
        let (name, photo) = self.artist_name_photo(route);
        let art = self.artist_art(photo.as_deref(), INFO_ART);
        let mut body: Vec<iced::Element<'_, Message>> = Vec::new();
        match self.artist_state(route) {
            ArtistState::Ready(page) => {
                let about = &page.about;
                let mut facts: Vec<iced::Element<'_, Message>> = Vec::new();
                if let Some(a) = &about.audience {
                    facts.push(fact_row(self.language.info_audience(), a.clone()));
                }
                if let Some(v) = &about.views {
                    facts.push(fact_row(self.language.info_views(), v.clone()));
                }
                if let Some(s) = &page.actions.subscribers {
                    facts.push(fact_row(self.language.info_subscribers(), s.clone()));
                }
                if !facts.is_empty() {
                    body.push(iced::widget::column(facts).spacing(8).into());
                }
                if let Some(d) = &about.description {
                    body.push(self.about_section(d));
                }
                if body.is_empty() {
                    body.push(note(self.language.info_no_details()));
                }
            }
            ArtistState::Loading => body.push(note(self.language.info_loading())),
            ArtistState::Failed => body.push(note(self.language.info_failed())),
            ArtistState::Unknown => body.push(note(self.language.info_no_details())),
        }
        let name = if name.is_empty() {
            route.to_string()
        } else {
            name
        };
        (
            art,
            self.language.artist_info(),
            name,
            self.language.artist_label(),
            body,
        )
    }

    /// "About" heading, the prose, then its source line as a link.
    fn about_section(&self, about: &AboutText) -> iced::Element<'_, Message> {
        use iced::widget::{column, text};
        let mut items: Vec<iced::Element<'_, Message>> = vec![
            section_title(self.language.info_about()),
            text(about.body.clone())
                .size(13)
                .color(tk().text.scale_alpha(0.86))
                .width(iced::Fill)
                .into(),
        ];
        match (&about.attribution, &about.source_url) {
            (Some(line), Some(url)) => items.push(link_row(line.clone(), 11.0, url.clone())),
            (Some(line), None) => {
                items.push(text(line.clone()).size(11).color(tk().text_muted).into())
            }
            _ => {}
        }
        column(items).spacing(8).into()
    }

    /// Credits under the lyrics (page and Now Playing): one quiet
    /// "role / names" block per credit, aligned like the lines above.
    /// `None` until the song's credits landed (or when it has none).
    pub(crate) fn lyrics_credits_footnote(
        &self,
        id: &str,
        align: iced::alignment::Horizontal,
    ) -> Option<iced::Element<'_, Message>> {
        use iced::widget::{column, text, Space};
        use iced::Fill;
        let credits = self.song_credits(id)?;
        let mut items: Vec<iced::Element<'_, Message>> = vec![
            Space::new().height(iced::Length::Fixed(28.0)).into(),
            text(self.language.info_credits())
                .size(12)
                .font(bold_font())
                .color(tk().text_muted)
                .align_x(align)
                .width(Fill)
                .into(),
        ];
        for g in &credits.groups {
            items.push(
                column![
                    text(g.role.clone())
                        .size(11)
                        .color(tk().text_muted)
                        .align_x(align)
                        .width(Fill),
                    text(g.names.join(", "))
                        .size(13)
                        .font(medium_font())
                        .color(tk().text.scale_alpha(0.8))
                        .align_x(align)
                        .width(Fill),
                ]
                .spacing(1)
                .into(),
            );
        }
        Some(column(items).spacing(10).width(Fill).into())
    }

    /// `ctl info show`: what the dialog shows and what it loaded.
    pub(crate) fn control_info(&self) -> serde_json::Value {
        use serde_json::json;
        let credits_json = |id: &str| match self.info.credits.get(id) {
            Some(Fetch::Ready(c)) => json!(c
                .groups
                .iter()
                .map(|g| json!({ "role": g.role, "names": g.names }))
                .collect::<Vec<_>>()),
            Some(Fetch::Loading) => json!("loading"),
            Some(Fetch::Failed) => json!("failed"),
            None => serde_json::Value::Null,
        };
        match &self.info.open {
            None => json!({ "open": false }),
            Some(InfoTarget::Song(id)) => json!({
                "open": true,
                "kind": "song",
                "id": id,
                "title": self.find_track(id).map(|t| t.title.clone()),
                "audio": self.info.stream_formats.get(id).map(|f| f.label()),
                "credits": credits_json(id),
            }),
            Some(InfoTarget::Album(route)) => {
                let about = match self.album_state(route) {
                    Some(Fetch::Ready(a)) => json!({
                        "title": a.title,
                        "artist": a.artist,
                        "kind": a.kind,
                        "stats": a.stats,
                        "description": a.description.as_ref().map(|d| d.body.len()),
                    }),
                    Some(Fetch::Loading) => json!("loading"),
                    Some(Fetch::Failed) => json!("failed"),
                    None => serde_json::Value::Null,
                };
                json!({
                    "open": true,
                    "kind": "album",
                    "id": route,
                    "browse_id": self.album_browse_id(route),
                    "about": about,
                })
            }
            Some(InfoTarget::Artist(route)) => {
                let about = match self.artist_state(route) {
                    ArtistState::Ready(p) => json!({
                        "audience": p.about.audience,
                        "views": p.about.views,
                        "subscribers": p.actions.subscribers,
                        "description": p.about.description.as_ref().map(|d| d.body.len()),
                    }),
                    ArtistState::Loading => json!("loading"),
                    ArtistState::Failed => json!("failed"),
                    ArtistState::Unknown => serde_json::Value::Null,
                };
                json!({
                    "open": true,
                    "kind": "artist",
                    "id": route,
                    "channel": self.artist_channel_id(route),
                    "about": about,
                })
            }
        }
    }
}

/// Header art, kind label, title, subtitle, body sections.
type InfoParts<'a> = (
    iced::Element<'a, Message>,
    String,
    String,
    String,
    Vec<iced::Element<'a, Message>>,
);

fn section_title(label: String) -> iced::Element<'static, Message> {
    iced::widget::text(label).size(13).font(bold_font()).into()
}

fn note(s: String) -> iced::Element<'static, Message> {
    iced::widget::text(s)
        .size(12)
        .color(tk().text_muted)
        .width(iced::Fill)
        .into()
}

/// "Label    value" row (value wraps; multi-line values stack).
fn fact_row(label: String, value: String) -> iced::Element<'static, Message> {
    use iced::widget::{row, text};
    row![
        text(label)
            .size(12)
            .color(tk().text_muted)
            .width(iced::Length::Fixed(FACT_LABEL_W)),
        text(value).size(13).width(iced::Fill),
    ]
    .spacing(10)
    .into()
}

/// Fact row whose value opens something (album, artist).
fn fact_link(label: String, value: String, msg: Message) -> iced::Element<'static, Message> {
    use iced::widget::{row, text};
    let plain =
        |_: &iced::Theme, status: iced::widget::button::Status| iced::widget::button::Style {
            background: None,
            text_color: if matches!(status, iced::widget::button::Status::Hovered) {
                tk().accent
            } else {
                tk().text
            },
            ..Default::default()
        };
    row![
        text(label)
            .size(12)
            .color(tk().text_muted)
            .width(iced::Length::Fixed(FACT_LABEL_W)),
        row_button(text(value).size(13))
            .style(plain)
            .on_press(msg)
            .padding(0),
    ]
    .spacing(10)
    .into()
}
