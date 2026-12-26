//! yutu-ui player_cards: player helpers, pills, row builders and cards (split from lib.rs, no behavior change).

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use pointing_slider::pointing_slider;
#[allow(unused_imports)]
use row_button::row_button;
#[allow(unused_imports)]
use std::collections::{HashMap, HashSet};
#[allow(unused_imports)]
use yutu_core::{
    forgotten_favorites, history_section, should_scrobble, weekly_mix, Album, Artist, HistoryEntry,
    HistorySection, LibraryStore, LyricsProvider, LyricsResult, Playlist, PlaylistHit,
    QueueSnapshot, SearchAll, SearchResults, TopKind, Track,
};
#[cfg(feature = "mpv")]
#[allow(unused_imports)]
use yutu_player::MpvBackend;
#[allow(unused_imports)]
use yutu_player::{EqPreset, Queue, RodioBackend, BAND_COUNT, MAX_GAIN_DB, MIN_GAIN_DB};

impl AppState {
    pub(crate) fn apply_volume(&self) {
        if let Some(a) = &self.audio {
            // Muted plays silence; the slider level is untouched so
            // unmuting restores it exactly.
            a.set_volume(if self.muted { 0.0 } else { self.volume }, self.log_volume);
        }
    }

    /// `Message::SetLogVolume`: switch the slider curve, persist it and
    /// re-apply the level (the slider stays where it is).
    pub(crate) fn set_log_volume(&mut self, on: bool) {
        self.log_volume = on;
        if let Ok(store) = LibraryStore::open(&self.library_path) {
            let _ = store.set_pref("log_volume", if on { "1" } else { "0" });
        }
        self.apply_volume();
    }

    /// Backend clock (drives the progress bar + MPRIS position).
    pub(crate) fn audio_position(&self) -> f64 {
        self.audio
            .as_ref()
            .map(|a| a.position_secs())
            .unwrap_or(0.0)
            .max(0.0)
    }

    /// Backend duration when it knows better, else the track's metadata.
    pub(crate) fn audio_duration(&self) -> f64 {
        let fallback = self
            .queue
            .current()
            .map(|t| self.track_secs(t) as f64)
            .unwrap_or(0.0);
        self.audio
            .as_ref()
            .map(|a| a.duration_secs(fallback))
            .unwrap_or(fallback)
            .max(0.0)
    }

    /// Build the scrobble-submit task for a just-queued full play, if
    /// scrobbling is enabled, the play is eligible, and at least one target
    /// has credentials. Without the `submit` feature this is always none.
    pub(crate) fn maybe_scrobble_task(&mut self, track: &Track) -> iced::Task<Message> {
        if !(self.scrobble_enabled && should_scrobble(track.duration_secs, track.duration_secs)) {
            return iced::Task::none();
        }
        #[cfg(not(feature = "submit"))]
        {
            let _ = track;
            self.status_hint_no_scrobble_creds();
            iced::Task::none()
        }
        #[cfg(feature = "submit")]
        {
            #[allow(unused_imports)]
            use yutu_core::{build_listen_payload, build_scrobble_params, Scrobble};
            let now = now_unix();
            let mut tasks = Vec::new();
            if !self.scrobble_lb_token.trim().is_empty() {
                let payload =
                    build_listen_payload(&track.artist, &track.title, track.album.as_deref(), now);
                let token = self.scrobble_lb_token.clone();
                tasks.push(iced::Task::perform(
                    async move { yutu_core::submit_listenbrainz_listen(&payload, &token).await },
                    |result| Message::ScrobbleSubmitted {
                        target: "ListenBrainz".into(),
                        result,
                    },
                ));
            }
            if !(self.scrobble_fm_key.trim().is_empty()
                || self.scrobble_fm_secret.trim().is_empty()
                || self.scrobble_fm_sk.trim().is_empty())
            {
                let scrobble =
                    Scrobble::new(&track.artist, &track.title, now, track.album.as_deref());
                let params = build_scrobble_params(
                    &scrobble,
                    &self.scrobble_fm_key,
                    &self.scrobble_fm_sk,
                    &self.scrobble_fm_secret,
                );
                tasks.push(iced::Task::perform(
                    async move { yutu_core::submit_lastfm_scrobble(&params).await },
                    |result| Message::ScrobbleSubmitted {
                        target: "Last.fm".into(),
                        result,
                    },
                ));
            }
            if tasks.is_empty() {
                self.status_hint_no_scrobble_creds();
                iced::Task::none()
            } else {
                iced::Task::batch(tasks)
            }
        }
    }

    #[cfg(feature = "submit")]
    pub(crate) fn status_hint_no_scrobble_creds(&mut self) {
        self.status
            .push_str(" | Scrobble-ready (add a ListenBrainz token or Last.fm keys in Settings)");
    }

    #[cfg(not(feature = "submit"))]
    pub(crate) fn status_hint_no_scrobble_creds(&mut self) {
        self.status
            .push_str(" | Scrobble-ready (rebuild with `--features submit`)");
    }

    /// Hero play control: the app-wide round red play button.
    /// Spins while the action it sends is pending.
    pub(crate) fn play_pill(&self, msg: Message) -> iced::Element<'static, Message> {
        let glyph = match self.pending_look_for(&msg) {
            Some(look) => self.pending_glyph(look, 18.0, tk().on_accent),
            None => btn_icon("play", 18.0, tk().on_accent),
        };
        round_button(glyph, accent_button, msg)
    }

    /// Hero shuffle control: grey pill with the shuffle glyph.
    pub(crate) fn shuffle_pill(
        &self,
        label: String,
        msg: Message,
    ) -> iced::Element<'static, Message> {
        self.busy_icon_pill("shuffle", label, msg)
    }

    /// Artist header Subscribe / Subscribed pill (YTM style): label
    /// plus the short subscriber count, accent outline until
    /// subscribed. The label inherits the button's text color.
    pub(crate) fn subscribe_pill(
        &self,
        channel: &str,
        subscribed: bool,
        count: Option<&str>,
    ) -> iced::Element<'static, Message> {
        use iced::widget::{button, container, row, text};
        let label = if subscribed {
            self.language.subscribed()
        } else {
            self.language.subscribe()
        };
        let mut content = row![text(label).size(ICON_PILL_TEXT).font(bold_font())]
            .spacing(ICON_PILL_GAP)
            .align_y(iced::alignment::Vertical::Center);
        if let Some(count) = count {
            content = content.push(text(count.to_string()).size(ICON_PILL_TEXT));
        }
        button(
            container(content)
                .height(iced::Fill)
                .align_y(iced::alignment::Vertical::Center),
        )
        .style(if subscribed {
            ghost_button
        } else {
            subscribe_button
        })
        .on_press(Message::ToggleArtistSubscribe(channel.to_string()))
        .padding([0.0, ICON_PILL_PAD_X])
        .height(iced::Length::Fixed(PILL_H))
        .into()
    }

    /// Hero start-mix control: grey pill with the radio glyph.
    pub(crate) fn mix_pill(&self, label: String, msg: Message) -> iced::Element<'static, Message> {
        self.busy_icon_pill("radio", label, msg)
    }

    /// Icon pill whose glyph turns into the pending spinner (or cross)
    /// while the action it sends is pending.
    fn busy_icon_pill(
        &self,
        icon: &str,
        label: String,
        msg: Message,
    ) -> iced::Element<'static, Message> {
        let glyph = match self.pending_look_for(&msg) {
            Some(look) => self.pending_glyph(look, ICON_PILL_ICON, tk().text),
            None => btn_icon(icon, ICON_PILL_ICON, tk().text),
        };
        icon_pill_button_with(glyph, label, msg)
    }

    /// Spotify-style numbered row: rank + art + play + title + time + actions.
    /// Row art wrapped in a click-to-play button: on hover the art
    /// dims behind a backdrop with a white play icon on top.
    pub(crate) fn art_play_button(
        &self,
        t: &Track,
        hovered: bool,
        play: Message,
    ) -> iced::Element<'_, Message> {
        use iced::widget::{container, stack};
        // A loading mix keeps its spinner on the art (`thumb`), so the
        // hover play overlay never stacks over it.
        let busy = self.pending_look(PendingKind::Mix, &t.id).is_some();
        let art: iced::Element<'_, Message> = if hovered && !busy {
            stack![
                self.thumb(t),
                container(
                    container(icon("play", 14.0, ART_FG))
                        .align_x(iced::alignment::Horizontal::Center)
                        .align_y(iced::alignment::Vertical::Center)
                        .width(iced::Length::Fixed(ROW_ART))
                        .height(iced::Length::Fixed(ROW_ART))
                )
                .style(art_dim)
                .width(iced::Length::Fixed(ROW_ART))
                .height(iced::Length::Fixed(ROW_ART))
            ]
            .into()
        } else if busy {
            self.thumb(t)
        } else {
            self.live_art(self.thumb(t), &t.id, ROW_ART)
        };
        row_button(art)
            .style(row_click)
            .on_press(play)
            .padding(0)
            .into()
    }

    /// Fixed box standing in for a hidden row action (rows never jump).
    pub(crate) fn action_spacer() -> iced::Element<'static, Message> {
        iced::widget::Space::new()
            .width(iced::Length::Fixed(ROW_ACTION_W))
            .height(iced::Length::Shrink)
            .into()
    }

    /// Like + more buttons for song rows: hidden until hover (spacers
    /// keep the width); the liked heart stays visible as state.
    pub(crate) fn song_actions(
        &self,
        t: &Track,
        hovered: bool,
    ) -> (iced::Element<'_, Message>, iced::Element<'_, Message>) {
        use iced::widget::button;
        let liked = self.liked.contains(&t.id);
        let heart_color = if liked { tk().accent } else { tk().text_muted };
        let heart: iced::Element<'_, Message> = if hovered || liked {
            button(heart_icon(liked, 15.0, heart_color))
                .style(icon_hover)
                .on_press(Message::Like(t.id.clone()))
                .padding(6)
                .into()
        } else {
            Self::action_spacer()
        };
        let more: iced::Element<'_, Message> = if hovered {
            button(btn_icon("ellipsis-vertical", 15.0, tk().text_muted))
                .style(icon_hover)
                .on_press(Message::OpenContext(t.id.clone()))
                .padding(6)
                .into()
        } else {
            Self::action_spacer()
        };
        (heart, more)
    }

    /// Hover `…` button for collection rows (opens the row's menu),
    /// or a spacer at rest.
    pub(crate) fn coll_more(hovered: bool, open: Message) -> iced::Element<'static, Message> {
        use iced::widget::button;
        if hovered {
            button(btn_icon("ellipsis-vertical", 15.0, tk().text_muted))
                .style(icon_hover)
                .on_press(open)
                .padding(6)
                .into()
        } else {
            Self::action_spacer()
        }
    }

    pub(crate) fn numbered_track_row(
        &self,
        scope: &str,
        t: &Track,
        n: usize,
        play: &RowPlay,
    ) -> iced::Element<'_, Message> {
        use iced::widget::{container, mouse_area, row, text};
        use iced::Fill;
        let hover_id = track_hover_key(scope, &t.id);
        let hovered = self.hovered_track.as_deref() == Some(hover_id.as_str());
        let (heart, more) = self.song_actions(t, hovered);
        let play_msg = play.message(&t.id, n);
        mouse_area(
            container(
                row![
                    text(format!("{n}"))
                        .size(13)
                        .color(tk().text_muted)
                        .width(28),
                    self.art_play_button(t, hovered, play_msg),
                    Self::track_text_single(
                        &t.title,
                        &t.artist,
                        14,
                        tk().text,
                        self.is_explicit(t),
                        Some(&t.artist)
                    ),
                    song_meta_text(self.row_plays(t), self.track_secs(t)),
                    heart,
                    more,
                ]
                .spacing(8)
                .align_y(iced::alignment::Vertical::Center)
                .padding(8),
            )
            .style(row_bg(hovered))
            .width(Fill)
            .height(iced::Length::Fixed(TRACK_ROW_H))
            .clip(true)
            .align_y(iced::alignment::Vertical::Center),
        )
        .on_right_press(Message::OpenContext(t.id.clone()))
        .on_enter(Message::TrackHover(Some(hover_id.clone())))
        .on_exit(Message::TrackExit(hover_id))
        .into()
    }

    /// Album page song row: the album header already shows the cover
    /// and artist, so rows carry neither (YouTube Music style). The
    /// track number turns into a play button on hover and stands in
    /// for the art press target; the title plays too. The live song
    /// shows the visualizer bars in place of its number and an accent
    /// title.
    pub(crate) fn album_track_row(
        &self,
        t: &Track,
        n: usize,
        play: &RowPlay,
    ) -> iced::Element<'_, Message> {
        use iced::widget::text::Wrapping;
        use iced::widget::{container, mouse_area, row, text};
        use iced::Fill;
        let hover_id = track_hover_key("album", &t.id);
        let hovered = self.hovered_track.as_deref() == Some(hover_id.as_str());
        let live = self.queue.current().is_some_and(|c| c.id == t.id);
        let (heart, more) = self.song_actions(t, hovered);
        let play_msg = play.message(&t.id, n);
        let num: iced::Element<'_, Message> = if hovered {
            icon("play", 14.0, tk().text)
        } else if live {
            self.live_row_bars(14.0)
        } else {
            text(format!("{n}")).size(13).color(tk().text_muted).into()
        };
        let num_cell = row_button(
            container(num)
                .align_x(iced::alignment::Horizontal::Center)
                .align_y(iced::alignment::Vertical::Center)
                .width(iced::Length::Fixed(ALBUM_NUM_W))
                .height(iced::Length::Fixed(ALBUM_NUM_W)),
        )
        .style(row_click)
        .on_press(play_msg.clone())
        .padding(0);
        let title_color = if live { tk().accent } else { tk().text };
        let explicit = self.is_explicit(t);
        let budget = if explicit {
            row_title_chars()
                .saturating_sub(EXPLICIT_TITLE_CHARS)
                .max(1)
        } else {
            row_title_chars()
        };
        let title = row_button(
            text(truncate_title(&t.title, budget))
                .size(14)
                .color(title_color)
                .wrapping(Wrapping::None),
        )
        .style(row_click)
        .on_press(play_msg)
        .padding(0);
        mouse_area(
            container(
                row![
                    num_cell,
                    container(with_explicit_badge(title, explicit))
                        .width(Fill)
                        .clip(true),
                    song_meta_text(self.row_plays(t), self.track_secs(t)),
                    heart,
                    more,
                ]
                .spacing(8)
                .align_y(iced::alignment::Vertical::Center)
                .padding([4, 8]),
            )
            .style(row_bg(hovered))
            .width(Fill)
            .height(iced::Length::Fixed(ALBUM_ROW_H))
            .clip(true)
            .align_y(iced::alignment::Vertical::Center),
        )
        .on_right_press(Message::OpenContext(t.id.clone()))
        .on_enter(Message::TrackHover(Some(hover_id.clone())))
        .on_exit(Message::TrackExit(hover_id))
        .into()
    }

    /// Album card with cover art (search grids, artist pages).
    /// Fixed standard size with single-line truncated labels: long titles
    /// crop instead of stretching the card, so every card aligns.
    pub(crate) fn album_card(&self, a: &Album) -> iced::Element<'_, Message> {
        use iced::widget::column;
        use iced::widget::text::Wrapping;
        use iced::Fill;
        let cover = self.album_cover(a);
        let sub = match a.year {
            Some(y) => format!("{} · {}", a.artist, y),
            None => a.artist.clone(),
        };
        let card = row_button(
            column![
                self.art_thumb(cover.as_deref(), HOME_PICK_ART),
                column![
                    btn_text(truncate_title(&a.title, CARD_TITLE_CHARS), 13)
                        .width(Fill)
                        .wrapping(Wrapping::None),
                    card_sub(&sub, Some(&a.artist)),
                ]
                .spacing(2)
                .width(Fill)
                .clip(true),
            ]
            .spacing(8)
            .padding(8)
            .width(Fill),
        )
        .style(card_button)
        .on_press(Message::OpenAlbum(a.id.clone()))
        .padding(0)
        .width(iced::Length::Fixed(HOME_CARD_W))
        .height(iced::Length::Fixed(HOME_CARD_H))
        .clip(true);
        // Right-click opens the album menu wherever the card sits
        // (search grid, artist page).
        iced::widget::mouse_area(card)
            .on_right_press(Message::OpenAlbumMenu(a.id.clone()))
            .into()
    }

    /// Artist card with photo (search grids).
    /// Same fixed standard size as album cards and home picks.
    pub(crate) fn artist_card(&self, a: &Artist) -> iced::Element<'_, Message> {
        use iced::widget::column;
        use iced::widget::text::Wrapping;
        use iced::Fill;
        // 544 card key (grid sweeps warm it; the stager only stages
        // small row rasters).
        let photo = a
            .thumbnail_url
            .as_deref()
            .map(|u| yutu_core::hires_thumb_url(u, 544));
        row_button(
            column![
                self.artist_art(photo.as_deref(), HOME_PICK_ART),
                column![
                    btn_text(truncate_title(&a.name, CARD_TITLE_CHARS), 13)
                        .width(Fill)
                        .wrapping(Wrapping::None),
                    btn_text(self.language.artist_label(), 11)
                        .color(tk().text_muted)
                        .width(Fill),
                ]
                .spacing(2)
                .width(Fill)
                .clip(true),
            ]
            .spacing(8)
            .padding(8)
            .width(Fill),
        )
        .style(card_button)
        .on_press(Message::OpenArtist(a.id.clone()))
        .padding(0)
        .width(iced::Length::Fixed(HOME_CARD_W))
        .height(iced::Length::Fixed(HOME_CARD_H))
        .clip(true)
        .into()
    }

    /// Cover source for an album: API art first, else a known track's
    /// from the same album and artist (songs before videos, see
    /// [`Self::album_art_from_tracks`]). Shared by the card-size and
    /// row-size keys below so the source never drifts.
    pub(crate) fn album_cover_source(&self, album: &Album) -> Option<String> {
        album.thumbnail_url.clone().or_else(|| {
            let mut tracks: Vec<&Track> = self
                .catalog
                .values()
                .filter(|t| t.album.as_deref() == Some(album.title.as_str()))
                .filter(|t| {
                    album.artist.is_empty() || Self::artist_matches_owner(&t.artist, &album.artist)
                })
                .collect();
            // Stable pick across frames (catalog order is a HashMap's).
            tracks.sort_by(|a, b| a.title.cmp(&b.title));
            Self::album_art_from_tracks(tracks)
        })
    }

    /// Album art from its songs: a song's thumbnail is the album
    /// cover, a music video's is a video frame, so songs win and a
    /// video only stands in when nothing else has art.
    pub(crate) fn album_art_from_tracks<'a>(
        tracks: impl IntoIterator<Item = &'a Track>,
    ) -> Option<String> {
        let mut video = None;
        for t in tracks {
            let Some(url) = t.thumbnail_url.as_ref() else {
                continue;
            };
            if !t.is_video {
                return Some(url.clone());
            }
            video.get_or_insert_with(|| url.clone());
        }
        video
    }

    /// Cover for an album: API art first, else the first known track's.
    pub(crate) fn album_cover(&self, album: &Album) -> Option<String> {
        // Hi-res for 140px+ cards and detail headers (hires passes
        // non-YTM hosts through unchanged, so tests stay green).
        self.album_cover_source(album)
            .map(|u| yutu_core::hires_thumb_url(&u, 544))
    }

    /// Row-size album cover (list rows render at 40px): same source,
    /// small raster (row slots warm this key, never the 544 one).
    pub(crate) fn album_row_cover(&self, album: &Album) -> Option<String> {
        self.album_cover_source(album)
            .map(|u| Self::row_art_url(&u))
    }

    /// Photo source for an artist: page entities first, else
    /// catalog. Shared by the card-size and row-size keys below.
    pub(crate) fn artist_photo_source(&self, name: &str) -> Option<String> {
        let same = |n: &str| Self::same_artist_name(n, name);
        self.page_artists
            .iter()
            .rev()
            .find(|a| a.name == name && a.thumbnail_url.is_some())
            .or_else(|| {
                self.page_artists
                    .iter()
                    .rev()
                    .find(|a| same(&a.name) && a.thumbnail_url.is_some())
            })
            .and_then(|a| a.thumbnail_url.clone())
            .or_else(|| {
                self.artist_meta
                    .values()
                    .find(|a| same(&a.name) && a.thumbnail_url.is_some())
                    .and_then(|a| a.thumbnail_url.clone())
            })
            .or_else(|| {
                self.catalog
                    .values()
                    .find(|t| same(&t.artist))
                    .and_then(|t| t.thumbnail_url.clone())
            })
    }

    /// Header photo of an artist page (and its songs page, backdrop
    /// and menu): the channel's own photo once known. While the
    /// channel or its page is still loading the slot stays a
    /// placeholder, never a library album cover that the real photo
    /// would replace a second later. Offline or after a failed fetch,
    /// the name-based fallback still fills it.
    pub(crate) fn artist_header_photo(&self, route_id: &str) -> Option<String> {
        let channel = self.artist_channel_id(route_id);
        let own = channel.as_deref().and_then(|c| {
            self.page_artists
                .iter()
                .rev()
                .find(|a| a.id == c && a.thumbnail_url.is_some())
                .or_else(|| {
                    self.artist_meta
                        .get(c)
                        .filter(|a| a.thumbnail_url.is_some())
                })
                .and_then(|a| a.thumbnail_url.as_deref())
                .map(|u| yutu_core::hires_thumb_url(u, 544))
        });
        if own.is_some() {
            return own;
        }
        if self.artist_header_loading(route_id) {
            return None;
        }
        self.artist_photo(&self.resolve_artist_name(route_id))
    }

    /// Banner of an artist page: the wide header image of the
    /// artist's YouTube Music page once it landed. While the page is
    /// still loading the slot stays a placeholder (never the square
    /// photo that the banner would replace a second later); a page
    /// without one, offline or failed, falls back to the header photo.
    pub(crate) fn artist_banner_url(&self, route_id: &str) -> Option<String> {
        if let Some(url) = self
            .artist_page(route_id)
            .and_then(|p| p.thumbnail_url.as_deref())
        {
            return Some(yutu_core::banner_thumb_url(url, ARTIST_BANNER_FETCH_W));
        }
        if self.artist_header_loading(route_id) {
            return None;
        }
        self.artist_header_photo(route_id)
    }

    /// The channel behind an artist route is still being looked up,
    /// or its page or top songs are in flight.
    pub(crate) fn artist_header_loading(&self, route_id: &str) -> bool {
        self.artist_resolving.as_deref() == Some(route_id)
            || self.artist_page_pending(route_id)
            || self.artist_list_pending(route_id)
    }

    /// Photo for an artist: page entities first, else catalog.
    /// Hi-res for 140px+ cards and the detail header.
    pub(crate) fn artist_photo(&self, name: &str) -> Option<String> {
        self.artist_photo_source(name)
            .map(|u| yutu_core::hires_thumb_url(&u, 544))
    }

    /// Bulk-append without spamming history (one entry-free push per track),
    /// then play the first new track for real.
    /// Drop one id from the autoplay tail (queue ops absorb matches so
    /// the two lists never show the same song twice).
    pub(crate) fn absorb_autoplay(&mut self, id: &str) {
        self.autoplay.retain(|t| t.id != id);
    }
}
