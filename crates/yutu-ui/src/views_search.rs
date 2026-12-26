//! yutu-ui views_search: theme, search rows and heroes (split from lib.rs, no behavior change).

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
    forgotten_favorites, history_section, history_section_local, should_scrobble, weekly_mix,
    Album, Artist, HistoryEntry, HistorySection, LibraryStore, LyricsProvider, LyricsResult,
    Playlist, PlaylistHit, QueueSnapshot, SearchAll, SearchResults, TopKind, Track,
};
#[cfg(feature = "mpv")]
#[allow(unused_imports)]
use yutu_player::MpvBackend;
#[allow(unused_imports)]
use yutu_player::{EqPreset, Queue, RodioBackend, BAND_COUNT, MAX_GAIN_DB, MIN_GAIN_DB};

impl AppState {
    /// Main window theme: the live tokens as an iced theme, so stock
    /// widgets and un-colored text follow the picked theme.
    pub fn theme(&self) -> iced::Theme {
        tk().iced_theme()
    }

    /// Window title: the live song as "title · artist" (house
    /// separator, same as the Playing status), plain app name when the
    /// queue is empty. Iced queries it live, so no message or task is
    /// needed. Paused and stopped keep naming the song (the queue is
    /// still the session); only an empty queue falls back.
    pub fn window_title(&self) -> String {
        match self.queue.current() {
            Some(t) => {
                let title = t.title.trim();
                let artist = t.artist.trim();
                if title.is_empty() {
                    "yutu-mux".to_string()
                } else if artist.is_empty() {
                    title.to_string()
                } else {
                    format!("{title} · {artist}")
                }
            }
            None => "yutu-mux".to_string(),
        }
    }

    pub(crate) fn is_nav(&self, route: &Route) -> bool {
        std::mem::discriminant(&self.route) == std::mem::discriminant(route)
    }

    /// One compact track row: green play, title/artist, heart. All other
    /// actions live on detail screens: this killed the button-soup.
    /// Song row heart: hidden on narrow content (the title needs the
    /// room; Add to favorites stays in the right-click menu).
    pub(crate) fn row_heart(&self, t: &Track) -> iced::Element<'_, Message> {
        use iced::widget::button;
        if !self.rows_show_heart() {
            return iced::widget::Space::new().into();
        }
        let liked = self.liked.contains(&t.id);
        button(heart_icon(
            liked,
            15.0,
            if liked { tk().accent } else { tk().text_muted },
        ))
        .style(icon_hover)
        .on_press(Message::Like(t.id.clone()))
        .padding(6)
        .into()
    }

    pub(crate) fn track_row(&self, scope: &str, t: &Track) -> iced::Element<'_, Message> {
        use iced::widget::{button, container, mouse_area, row};
        use iced::Fill;
        let hover_id = track_hover_key(scope, &t.id);
        let hovered = self.hovered_track.as_deref() == Some(hover_id.as_str());
        mouse_area(
            container(
                row![
                    self.live_art(self.thumb(t), &t.id, ROW_ART),
                    button(btn_icon("play", 13.0, tk().on_accent))
                        .style(accent_button)
                        .on_press(Message::PlayNow(t.id.clone()))
                        .padding(6),
                    Self::track_text_single(
                        &t.title,
                        &t.artist,
                        14,
                        tk().text,
                        self.is_explicit(t),
                        Some(&t.artist)
                    ),
                    song_meta_text(self.row_plays(t), self.track_secs(t)),
                    self.row_heart(t),
                    Self::coll_more(hovered, Message::OpenContext(t.id.clone())),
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

    /// Playlist row: same controls as track_row, but art, text and play
    /// all start the playlist from this song on (the rest of the list
    /// queues behind it).
    pub(crate) fn playlist_track_row(
        &self,
        playlist_id: &str,
        t: &Track,
        index: usize,
    ) -> iced::Element<'_, Message> {
        use iced::widget::{container, mouse_area, row, text};
        use iced::Fill;
        // Row-indexed: a song the list holds twice lights only this row.
        let hover_id = playlist_row_hover_key(&t.id, index);
        let hovered = self.hovered_track.as_deref() == Some(hover_id.as_str())
            || self.pl_hover == Some(index);
        let open_menu = Message::OpenPlaylistEntryMenu {
            playlist_id: playlist_id.to_string(),
            index,
            track_id: t.id.clone(),
        };
        let play_here = Message::PlayPlaylistAt {
            playlist_id: playlist_id.to_string(),
            index,
            track_id: t.id.clone(),
        };
        let play_here_text = Message::PlayPlaylistAt {
            playlist_id: playlist_id.to_string(),
            index,
            track_id: t.id.clone(),
        };
        mouse_area(
            container(
                row![
                    row_button(self.live_art(self.thumb(t), &t.id, ROW_ART))
                        .style(row_click)
                        .on_press(play_here)
                        .padding(2),
                    row_button(Self::btn_track_text_single(
                        &t.title,
                        &t.artist,
                        14,
                        tk().text,
                        self.is_explicit(t),
                        Some(&t.artist)
                    ))
                    .style(row_click)
                    .on_press(play_here_text)
                    .padding(3)
                    .width(Fill),
                    text(fmt_len(self.track_secs(t)))
                        .size(12)
                        .color(tk().text_muted),
                    self.row_heart(t),
                    Self::coll_more(hovered, open_menu.clone()),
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
        .on_right_press(open_menu)
        .on_enter(Message::TrackHover(Some(hover_id.clone())))
        .on_exit(Message::TrackExit(hover_id))
        .into()
    }

    /// Manual-sort playlist row: byte-for-byte the same visuals as
    /// [`Self::playlist_track_row`] at rest (same art, text, duration,
    /// heart, ellipsis, spacing), so switching sorts never restyles
    /// the list. One press path for the whole row (art, text, gaps,
    /// duration): plain visuals let the press reach the row area from
    /// anywhere, so a drag can start anywhere in the row; only the
    /// heart and ellipsis buttons own their press (hover-guarded, never
    /// arming). Arming is invisible and only goes live after the cursor
    /// moves past click slop: a plain click with no move just plays via
    /// the DragEnd snapshot instead of reordering. While live-dragging
    /// the origin is held by the floating ghost and the list shows a gap
    /// instead, so this always renders the plain row.
    pub(crate) fn playlist_manual_row(
        &self,
        playlist_id: &str,
        t: &Track,
        index: usize,
    ) -> iced::Element<'_, Message> {
        use iced::widget::{container, mouse_area, row, text};
        use iced::Fill;
        let pid = playlist_id.to_string();
        // No live-origin branch: while live-dragging the origin is held by
        // the floating ghost and the list shows a gap instead, so this
        // always renders the plain row.
        // Row-indexed: a song the list holds twice lights only this row.
        let hover_id = playlist_row_hover_key(&t.id, index);
        let hovered = self.hovered_track.as_deref() == Some(hover_id.as_str())
            || self.pl_hover == Some(index);
        let open_menu = Message::OpenPlaylistEntryMenu {
            playlist_id: playlist_id.to_string(),
            index,
            track_id: t.id.clone(),
        };
        // No inner play buttons: plain visuals let the press reach the
        // outer row area from art, text, gaps, or duration (only the
        // heart and ellipsis buttons own their press, guarded below). A
        // clean press/release plays via the DragEnd snapshot; a move to
        // a slot reorders instead. Same one-press-path contract as the
        // queue row.
        let heart_btn: iced::Element<'_, Message> = self.row_heart(t);
        let more_btn = Self::coll_more(hovered, open_menu.clone());
        let heart_cell: iced::Element<'_, Message> = mouse_area(heart_btn)
            .on_enter(Message::PlActionHover(Some(index)))
            .on_exit(Message::PlActionExit(index))
            .into();
        let more_cell: iced::Element<'_, Message> = mouse_area(more_btn)
            .on_enter(Message::PlActionHover(Some(index)))
            .on_exit(Message::PlActionExit(index))
            .into();
        mouse_area(
            container(
                row![
                    container(self.live_art(self.thumb(t), &t.id, ROW_ART)).padding(2),
                    container(Self::btn_track_text_single(
                        &t.title,
                        &t.artist,
                        14,
                        tk().text,
                        self.is_explicit(t),
                        None
                    ))
                    .padding(3)
                    .width(Fill),
                    text(fmt_len(self.track_secs(t)))
                        .size(12)
                        .color(tk().text_muted),
                    heart_cell,
                    more_cell,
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
        .interaction(iced::mouse::Interaction::Pointer)
        .on_press(Message::PlDragStart {
            playlist_id: pid,
            index,
        })
        .on_right_press(open_menu)
        .on_enter(Message::TrackHover(Some(hover_id.clone())))
        .on_exit(Message::TrackExit(hover_id))
        .into()
    }

    /// Edge insertion lane for manual playlist drags (slot 0 / slot len):
    /// transparent hover strips only, never a visible bar. The armed lane
    /// collapses to zero (the full-row gap marks the target instead).
    pub(crate) fn pl_drop_slot(&self, len: usize, k: usize) -> iced::Element<'_, Message> {
        use iced::widget::{container, mouse_area};
        use iced::Fill;
        let armed = self.pl_effective_slot(len) == Some(k);
        let h = if armed { 0.0 } else { 10.0 };
        mouse_area(container(
            iced::widget::Space::new()
                .height(iced::Length::Fixed(h))
                .width(Fill),
        ))
        .on_enter(Message::PlDragSlot(k))
        .into()
    }

    /// Middle insertion lane for manual playlist drags: transparent 4px
    /// hover strip, collapsing to zero once armed like the queue lanes.
    pub(crate) fn pl_drop_divider(&self, len: usize, k: usize) -> iced::Element<'_, Message> {
        use iced::widget::{container, mouse_area};
        use iced::Fill;
        let armed = self.pl_effective_slot(len) == Some(k);
        let h = if armed { 0.0 } else { 4.0 };
        mouse_area(container(
            iced::widget::Space::new()
                .height(iced::Length::Fixed(h))
                .width(Fill),
        ))
        .on_enter(Message::PlDragSlot(k))
        .into()
    }

    /// Compact search-popup row: smaller cover, single-line title/artist,
    /// play count + duration, no inline buttons. The whole row clicks to
    /// play; right-click opens the context menu. Fixed height plus a
    /// clipped text column so long names cut instead of painting over
    /// the play count.
    ///
    /// `scope` keys the hover (the link row can show the same song as
    /// a top-result row below it).
    pub(crate) fn suggest_track_row_in(
        &self,
        scope: &str,
        t: &Track,
        selected: bool,
    ) -> iced::Element<'_, Message> {
        use iced::widget::text::Wrapping;
        use iced::widget::{column, container, mouse_area, row};
        use iced::Fill;
        let hover_id = track_hover_key(scope, &t.id);
        let hovered = self.hovered_track.as_deref() == Some(hover_id.as_str());
        let play_id = t.id.clone();
        let menu_id = t.id.clone();
        let plays = t.plays.as_deref().map(str::trim).filter(|s| !s.is_empty());
        let meta = song_meta(plays, self.track_secs(t));
        let explicit = self.is_explicit(t);
        let title = btn_text(
            truncate_title(
                &t.title,
                if explicit {
                    30 - EXPLICIT_TITLE_CHARS
                } else {
                    30
                },
            ),
            13,
        )
        .color(tk().text)
        .wrapping(Wrapping::None);
        let title = if explicit { title } else { title.width(Fill) };
        mouse_area(
            container(
                row_button(
                    row![
                        self.thumb_sized(t, 32.0),
                        column![
                            with_explicit_badge(title, explicit),
                            artist_line(&t.artist, &t.artist, 28)
                                .size(11)
                                .font(medium_font())
                                .width(Fill)
                                .wrapping(Wrapping::None),
                        ]
                        .spacing(2)
                        .width(Fill)
                        .clip(true),
                        btn_text(meta, 11)
                            .color(tk().text_muted)
                            .wrapping(Wrapping::None),
                    ]
                    .spacing(8)
                    .align_y(iced::alignment::Vertical::Center)
                    .padding(4),
                )
                .style(row_click)
                .on_press(Message::PlayNow(play_id))
                .padding(0)
                .width(Fill),
            )
            .style(row_bg(hovered || selected))
            .width(Fill)
            .height(iced::Length::Fixed(SUGGEST_ROW_H))
            .clip(true)
            .align_y(iced::alignment::Vertical::Center),
        )
        .on_right_press(Message::OpenContext(menu_id))
        .on_enter(Message::TrackHover(Some(hover_id.clone())))
        .on_exit(Message::TrackExit(hover_id))
        .into()
    }

    /// Playlist subtitle: pasted-link playlists come with no author.
    pub(crate) fn playlist_sub_for(&self, p: &PlaylistHit) -> String {
        if p.author.is_empty() {
            self.language.playlist_sub_detail(&p.detail)
        } else {
            self.language.playlist_sub_full(&p.author, &p.detail)
        }
    }

    /// Row-size art key for a popup result (songs warm their own).
    pub(crate) fn popup_hit_art(&self, hit: &SearchHit) -> Option<String> {
        match hit {
            SearchHit::Song(_) => None,
            SearchHit::Album(a) => self.album_row_cover(a),
            SearchHit::Artist(a) => a.thumbnail_url.as_deref().map(Self::row_art_url),
            SearchHit::Playlist(p) => Self::playlist_row_art(p),
        }
    }

    /// One compact search-popup row for any result: songs play, albums,
    /// artists and playlists open their page; right-click opens the
    /// matching menu (row-click rule: no inline buttons).
    pub(crate) fn suggest_hit_row(
        &self,
        scope: &str,
        hit: &SearchHit,
        selected: bool,
    ) -> iced::Element<'_, Message> {
        let (id, title, sub, menu) = match hit {
            SearchHit::Song(t) => return self.suggest_track_row_in(scope, t, selected),
            SearchHit::Album(a) => (
                a.id.clone(),
                a.title.clone(),
                match a.year {
                    Some(y) => self.language.album_sub_year(&a.artist, y),
                    None => self.language.album_sub(&a.artist),
                },
                Message::OpenAlbumMenu(a.id.clone()),
            ),
            SearchHit::Artist(a) => (
                a.id.clone(),
                a.name.clone(),
                self.language.artist_label(),
                Message::OpenArtistMenu(a.id.clone()),
            ),
            SearchHit::Playlist(p) => (
                p.id.clone(),
                p.title.clone(),
                self.playlist_sub_for(p),
                Message::OpenSearchPlaylistMenu(p.id.clone()),
            ),
        };
        let art = self.popup_hit_art(hit);
        self.suggest_entity_row(
            &track_hover_key(scope, &id),
            art,
            matches!(hit, SearchHit::Artist(_)),
            &title,
            &sub,
            selected,
            hit_message(hit),
            menu,
        )
    }

    /// Compact popup row for an album / artist / playlist: same frame
    /// as [`Self::suggest_track_row_in`] (32px art, two lines, fixed
    /// height).
    #[allow(clippy::too_many_arguments)]
    fn suggest_entity_row(
        &self,
        hover_id: &str,
        art: Option<String>,
        round: bool,
        title: &str,
        sub: &str,
        selected: bool,
        press: Message,
        menu: Message,
    ) -> iced::Element<'_, Message> {
        use iced::widget::text::Wrapping;
        use iced::widget::{column, container, mouse_area, row};
        use iced::Fill;
        let hovered = self.hovered_track.as_deref() == Some(hover_id);
        mouse_area(
            container(
                row_button(
                    row![
                        self.art_or_artist(art.as_deref(), 32.0, round),
                        column![
                            btn_text(truncate_title(title, 30), 13)
                                .color(tk().text)
                                .width(Fill)
                                .wrapping(Wrapping::None),
                            btn_text(truncate_title(sub, 34), 11)
                                .color(tk().text_muted)
                                .width(Fill)
                                .wrapping(Wrapping::None),
                        ]
                        .spacing(2)
                        .width(Fill)
                        .clip(true),
                    ]
                    .spacing(8)
                    .align_y(iced::alignment::Vertical::Center)
                    .padding(4),
                )
                .style(row_click)
                .on_press(press)
                .padding(0)
                .width(Fill),
            )
            .style(row_bg(hovered || selected))
            .width(Fill)
            .height(iced::Length::Fixed(SUGGEST_ROW_H))
            .clip(true)
            .align_y(iced::alignment::Vertical::Center),
        )
        .on_right_press(menu)
        .on_enter(Message::TrackHover(Some(hover_id.to_string())))
        .on_exit(Message::TrackExit(hover_id.to_string()))
        .into()
    }

    pub(crate) fn section<'a>(
        lang: Language,
        title: String,
        rows: Vec<iced::Element<'a, Message>>,
    ) -> iced::Element<'a, Message> {
        use iced::widget::{column, text};
        let list: iced::Element<'_, Message> = if rows.is_empty() {
            text(lang.section_empty())
                .size(12)
                .color(tk().text_muted)
                .into()
        } else {
            column(rows).spacing(2).into()
        };
        column![text(title).size(19), list,].spacing(6).into()
    }

    /// Wrapping card strip: fixed-size cards flow onto the next line when
    /// the window is narrow instead of squashing, so every card keeps its
    /// standard size and height alignment.
    pub(crate) fn card_strip(cards: Vec<iced::Element<'_, Message>>) -> iced::Element<'_, Message> {
        use iced::Fill;
        iced::widget::Row::with_children(cards)
            .spacing(10)
            .width(Fill)
            .wrap()
            .vertical_spacing(10)
            .into()
    }

    /// Filter chip row: "All", then YouTube Music's own chips for the
    /// query in its order (`search_chip_row`), filled pills like the
    /// web's. Chips filter in place; the pick survives new queries
    /// until the user picks another chip.
    pub(crate) fn search_filter_chips(&self) -> iced::Element<'_, Message> {
        use iced::widget::button;
        use iced::Fill;
        let active = self.search_filter;
        let server = !self.all_results.chips.is_empty();
        let chips: Vec<iced::Element<'_, Message>> = std::iter::once(SearchFilter::All)
            .chain(search_chip_row(&self.all_results, active))
            .map(|f| {
                button(btn_text(self.search_filter_label(f, server), 13))
                    .style(search_chip(f == active))
                    .on_press(Message::SetSearchFilter(f))
                    .padding([7, 14])
                    .into()
            })
            .collect();
        iced::widget::Row::with_children(chips)
            .spacing(8)
            .width(Fill)
            .wrap()
            .vertical_spacing(8)
            .into()
    }

    /// Chip / section label for a filter. Server chips name community
    /// playlists as such (featured ones have their own chip); the
    /// fixed fallback row keeps the plain "Playlists".
    pub(crate) fn search_filter_label(&self, f: SearchFilter, server: bool) -> String {
        let l = self.language;
        match f {
            SearchFilter::All => l.filter_all(),
            SearchFilter::Songs => l.filter_songs(),
            SearchFilter::Videos => l.filter_videos(),
            SearchFilter::Albums => l.filter_albums(),
            SearchFilter::Artists => l.filter_artists(),
            SearchFilter::Playlists if server => l.filter_community_playlists(),
            SearchFilter::Playlists => l.filter_playlists(),
            SearchFilter::FeaturedPlaylists => l.filter_featured_playlists(),
        }
    }

    /// Top-result card body: art beside the text block, or stacked
    /// (art on top) when the content is too narrow for both, so the
    /// title and buttons never get crushed.
    pub(crate) fn search_card<'a>(
        &'a self,
        art: impl Into<iced::Element<'a, Message>>,
        info: impl Into<iced::Element<'a, Message>>,
    ) -> iced::Element<'a, Message> {
        use iced::widget::{column, row};
        if self.hero_stacked() {
            column![art.into(), info.into()].spacing(12).into()
        } else {
            row![art.into(), info.into()]
                .spacing(14)
                .align_y(iced::alignment::Vertical::Center)
                .into()
        }
    }

    /// Hero track subtitle ("Song · artist · album · plays" or
    /// "Video · artist · plays"): empty parts drop out, so album-less
    /// hits never dangle a trailing separator. Videos carry no album;
    /// the view/play count survives here because the hero is the top
    /// result (rows show it on the right instead).
    pub(crate) fn hero_song_subtitle(
        is_video: bool,
        artist: &str,
        album: Option<&str>,
        plays: Option<&str>,
    ) -> String {
        let kind = if is_video { "Video" } else { "Song" };
        [kind, artist.trim()]
            .into_iter()
            .chain(album.map(str::trim))
            .chain(plays.map(str::trim))
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
    }

    /// Card view/play count for a hero track id (the card is the only
    /// source when the recording has no shelf row): `Some` only when
    /// the card id matches, so unrelated heroes never borrow it.
    pub(crate) fn top_hit_plays(&self, id: &str) -> Option<&str> {
        self.all_results
            .top
            .as_ref()
            .and_then(|top| (top.id == id).then_some(top.plays.as_deref()).flatten())
    }

    /// The pieces of a top result card, shared by the compact card
    /// (narrow content) and the tall one beside its songs. Songs play
    /// from the title and the round play button; albums, artists and
    /// playlists open from the art and title and end in the header
    /// `⋮`. Shuffle / Start mix show only once tracks are known.
    /// `title_chars` caps the title (the tall card keeps one line).
    pub(crate) fn hero_parts(
        &self,
        hit: &SearchHit,
        art: f32,
        title_size: f32,
        title_chars: usize,
    ) -> HeroParts<'_> {
        use iced::widget::row;
        use iced::Fill;
        let title_button = |title: &str, msg: Message| -> iced::Element<'_, Message> {
            row_button(
                btn_text(truncate_title(title, title_chars), title_size)
                    .wrapping(iced::widget::text::Wrapping::None),
            )
            .style(row_click)
            .on_press(msg)
            .padding(0)
            .width(Fill)
            .into()
        };
        let pills = |items: Vec<iced::Element<'static, Message>>| -> iced::Element<'_, Message> {
            row(items)
                .spacing(8)
                .align_y(iced::alignment::Vertical::Center)
                .into()
        };
        match hit {
            SearchHit::Song(t) => {
                let heart_color = if self.liked.contains(&t.id) {
                    tk().accent
                } else {
                    tk().text_muted
                };
                HeroParts {
                    art: self.live_art(self.thumb_sized(t, art), &t.id, art),
                    title: with_explicit_badge(
                        title_button(&t.title, Message::PlayNow(t.id.clone())),
                        self.is_explicit(t),
                    ),
                    sub: Self::hero_song_subtitle(
                        t.is_video,
                        &t.artist,
                        t.album.as_deref(),
                        t.plays.as_deref().or_else(|| self.top_hit_plays(&t.id)),
                    ),
                    sub_artist: t.artist.clone(),
                    actions: row![
                        self.play_pill(Message::PlayNow(t.id.clone())),
                        iced::widget::button(heart_icon(
                            self.liked.contains(&t.id),
                            15.0,
                            heart_color
                        ))
                        .style(icon_hover)
                        .on_press(Message::Like(t.id.clone()))
                        .padding(8),
                        iced::widget::button(btn_icon("ellipsis-vertical", 15.0, tk().text_muted))
                            .style(icon_hover)
                            .on_press(Message::OpenContext(t.id.clone()))
                            .padding(8),
                    ]
                    .spacing(4)
                    .align_y(iced::alignment::Vertical::Center)
                    .into(),
                    menu: Message::OpenContext(t.id.clone()),
                }
            }
            SearchHit::Album(a) => {
                let cover = self.album_cover(a);
                let mut items: Vec<iced::Element<'static, Message>> = Vec::new();
                if let Some(seed) = self.album_display_tracks(&a.id).first() {
                    items.push(self.shuffle_pill(
                        self.language.shuffle_label(),
                        Message::PlayAlbumShuffled(a.id.clone()),
                    ));
                    items.push(self.mix_pill(
                        self.language.mix_pill_label(),
                        Message::StartRadio(seed.id.clone()),
                    ));
                }
                items.push(header_menu_button(Message::OpenAlbumMenu(a.id.clone())));
                HeroParts {
                    art: row_button(self.art_thumb(cover.as_deref(), art))
                        .style(row_click)
                        .on_press(Message::OpenAlbum(a.id.clone()))
                        .padding(0)
                        .into(),
                    title: title_button(&a.title, Message::OpenAlbum(a.id.clone())),
                    sub: match a.year {
                        Some(y) => self.language.album_sub_year(&a.artist, y),
                        None => self.language.album_sub(&a.artist),
                    },
                    sub_artist: a.artist.clone(),
                    actions: pills(items),
                    menu: Message::OpenAlbumMenu(a.id.clone()),
                }
            }
            SearchHit::Artist(a) => {
                let photo = a
                    .thumbnail_url
                    .as_deref()
                    .map(|u| yutu_core::hires_thumb_url(u, 544));
                let mut items: Vec<iced::Element<'static, Message>> = Vec::new();
                if let Some(seed) = self.artist_tracks(&a.name).first() {
                    items.push(self.shuffle_pill(
                        self.language.shuffle_label(),
                        Message::PlayArtistShuffled(a.name.clone()),
                    ));
                    items.push(self.mix_pill(
                        self.language.mix_pill_label(),
                        Message::StartRadio(seed.id.clone()),
                    ));
                }
                items.push(header_menu_button(Message::OpenArtistMenu(a.id.clone())));
                HeroParts {
                    art: row_button(self.artist_art(photo.as_deref(), art))
                        .style(row_click)
                        .on_press(Message::OpenArtist(a.id.clone()))
                        .padding(0)
                        .into(),
                    title: title_button(&a.name, Message::OpenArtist(a.id.clone())),
                    sub: self.language.artist_label(),
                    sub_artist: String::new(),
                    actions: pills(items),
                    menu: Message::OpenArtistMenu(a.id.clone()),
                }
            }
            SearchHit::Playlist(p) => HeroParts {
                art: row_button(self.playlist_art(p, art))
                    .style(row_click)
                    .on_press(Message::OpenSearchPlaylist(p.id.clone()))
                    .padding(0)
                    .into(),
                title: title_button(&p.title, Message::OpenSearchPlaylist(p.id.clone())),
                sub: self.language.playlist_sub_full(&p.author, &p.detail),
                sub_artist: String::new(),
                actions: pills(vec![
                    self.play_pill(Message::PlaySearchPlaylist(p.id.clone())),
                    self.shuffle_pill(
                        self.language.shuffle_label(),
                        Message::PlaySearchPlaylistShuffled(p.id.clone()),
                    ),
                    header_menu_button(Message::OpenSearchPlaylistMenu(p.id.clone())),
                ]),
                menu: Message::OpenSearchPlaylistMenu(p.id.clone()),
            },
        }
    }

    /// Compact top result card (narrow content, or nothing to list
    /// beside it): art beside the text, "Top result" over the title.
    pub(crate) fn search_hero(&self, hit: &SearchHit) -> iced::Element<'_, Message> {
        use iced::widget::{column, container, mouse_area, text};
        use iced::Fill;
        let p = self.hero_parts(hit, 96.0, 20.0, 80);
        mouse_area(
            container(
                self.search_card(
                    p.art,
                    column![
                        text(self.language.top_result())
                            .size(12)
                            .color(tk().text_muted),
                        p.title,
                        artist_line(&p.sub, &p.sub_artist, usize::MAX).size(13),
                        p.actions,
                    ]
                    .spacing(4)
                    .width(Fill),
                ),
            )
            .style(card_bg)
            .padding(14),
        )
        .on_right_press(p.menu)
        .into()
    }

    /// Tall top result card beside its songs (wide content): big art
    /// with a drop shadow, a large one-line title, the subtitle, and
    /// the actions pinned to the bottom. Exactly as tall as the side
    /// list ([`SEARCH_TOP_H`]), so both columns end together.
    pub(crate) fn search_hero_tall(&self, hit: &SearchHit, w: f32) -> iced::Element<'_, Message> {
        use iced::widget::text::Wrapping;
        use iced::widget::{column, container, mouse_area, Space};
        use iced::{Fill, Length};
        let inner = (w - 40.0).max(0.0);
        let title_chars = ((inner / (26.0 * 0.56)) as usize).max(8);
        let sub_chars = ((inner / (13.0 * 0.56)) as usize).max(8);
        let p = self.hero_parts(hit, SEARCH_TOP_ART, 26.0, title_chars);
        mouse_area(
            container(
                column![
                    // Artists round, everything else the theme's art radius.
                    container(p.art).style(hero_art_shadow_round(
                        if matches!(hit, SearchHit::Artist(_)) {
                            SEARCH_TOP_ART
                        } else {
                            2.0 * tk().shape.art
                        }
                    )),
                    Space::new().height(Length::Fixed(14.0)),
                    p.title,
                    artist_line(&p.sub, &p.sub_artist, sub_chars)
                        .size(13)
                        .wrapping(Wrapping::None),
                    Space::new().height(Fill),
                    p.actions,
                ]
                .spacing(2)
                .width(Fill)
                .height(Fill),
            )
            .style(card_bg)
            .padding(20)
            .width(Length::Fixed(w))
            .height(Length::Fixed(SEARCH_TOP_H))
            .clip(true),
        )
        .on_right_press(p.menu)
        .into()
    }

    /// The All tab sits the top result beside its songs.
    pub(crate) fn search_split(&self) -> bool {
        self.content_width() >= SEARCH_SPLIT_MIN
    }

    /// Tall top result card width at the current content width.
    pub(crate) fn search_top_w(&self) -> f32 {
        (self.content_width() * 0.4).clamp(SEARCH_TOP_MIN_W, SEARCH_TOP_MAX_W)
    }

    /// Section heading row: the title with its "Show all" (opens the
    /// section's filter chip) right beside it. Fixed height
    /// ([`SEARCH_HEAD_H`]).
    pub(crate) fn search_section_head(
        &self,
        title: String,
        show_all: Option<SearchFilter>,
    ) -> iced::Element<'_, Message> {
        use iced::widget::{button, container, row, text};
        use iced::Fill;
        let mut head = row![text(title).size(19)]
            .spacing(14)
            .align_y(iced::alignment::Vertical::Center);
        if let Some(f) = show_all {
            head = head.push(
                button(btn_text(self.language.show_all(), 12))
                    .style(ghost_button)
                    .on_press(Message::SetSearchFilter(f))
                    .padding([6, 14]),
            );
        }
        container(head)
            .width(Fill)
            .height(iced::Length::Fixed(SEARCH_HEAD_H))
            .align_y(iced::alignment::Vertical::Center)
            .into()
    }

    /// The All tab: the top result (tall beside its songs on wide
    /// content, compact above them otherwise), then one section per
    /// kind (see [`all_plan`]): songs and videos as rows (two columns
    /// when wide), albums, artists and playlists as one line of cards.
    pub(crate) fn search_all_view(&self) -> iced::Element<'_, Message> {
        use iced::widget::{column, row};
        use iced::{Fill, Length};
        let plan = all_plan(&self.all_results, |t| self.hides_track(t));
        let wide = self.search_split();
        let mut blocks: Vec<iced::Element<'_, Message>> = Vec::new();
        if let Some(hero) = &plan.hero {
            let (side_title, side_filter) = if plan.side_videos() {
                (self.language.filter_videos(), SearchFilter::Videos)
            } else {
                (self.language.filter_songs(), SearchFilter::Songs)
            };
            if wide && !plan.side.is_empty() {
                let w = self.search_top_w();
                let side_w = self.content_width() - w - 16.0 - SEARCH_BUDGET_SLACK;
                let rows = with_row_title_budget(side_w, || {
                    plan.side
                        .iter()
                        .map(|t| self.search_song_row_in("top", t))
                        .collect::<Vec<_>>()
                });
                blocks.push(
                    row![
                        column![
                            self.search_section_head(self.language.top_result(), None),
                            self.search_hero_tall(hero, w),
                        ]
                        .spacing(SEARCH_HEAD_GAP)
                        .width(Length::Fixed(w)),
                        column![
                            self.search_section_head(side_title, Some(side_filter)),
                            column(rows).spacing(2),
                        ]
                        .spacing(SEARCH_HEAD_GAP)
                        .width(Fill),
                    ]
                    .spacing(16)
                    .into(),
                );
            } else {
                blocks.push(self.search_hero(hero));
                if !plan.side.is_empty() {
                    let rows: Vec<iced::Element<'_, Message>> = plan
                        .side
                        .iter()
                        .map(|t| self.search_song_row_in("top", t))
                        .collect();
                    blocks.push(
                        column![
                            self.search_section_head(side_title, Some(side_filter)),
                            column(rows).spacing(2),
                        ]
                        .spacing(SEARCH_HEAD_GAP)
                        .into(),
                    );
                }
            }
        }
        for section in &plan.sections {
            blocks.push(self.search_all_section(section, wide));
        }
        column(blocks).spacing(SEARCH_SECTION_GAP).into()
    }

    /// One All tab section (heading + body). Narrow content lists
    /// albums, artists and playlists as compact rows; wider content
    /// shows one line of cards.
    pub(crate) fn search_all_section(
        &self,
        section: &AllSection,
        wide: bool,
    ) -> iced::Element<'_, Message> {
        use iced::widget::column;
        let cards = self.grid_cols();
        let (title, body) = match section {
            AllSection::Songs(v) => (self.language.filter_songs(), self.search_row_grid(v, wide)),
            AllSection::Videos(v) => (self.language.filter_videos(), self.search_row_grid(v, wide)),
            AllSection::Albums(v) if !wide => (
                self.language.filter_albums(),
                column(v.iter().map(|a| self.search_album_row(a)))
                    .spacing(2)
                    .into(),
            ),
            AllSection::Albums(v) => (
                self.language.filter_albums(),
                Self::card_line(v.iter().take(cards).map(|a| self.album_card(a)).collect()),
            ),
            AllSection::Artists(v) if !wide => (
                self.language.filter_artists(),
                column(v.iter().map(|a| self.search_artist_row(a)))
                    .spacing(2)
                    .into(),
            ),
            AllSection::Artists(v) => (
                self.language.filter_artists(),
                Self::card_line(
                    v.iter()
                        .take(cards)
                        .map(|a| {
                            iced::widget::mouse_area(self.artist_card(a))
                                .on_right_press(Message::OpenArtistMenu(a.id.clone()))
                                .into()
                        })
                        .collect(),
                ),
            ),
            AllSection::Playlists(v) if !wide => (
                self.language.filter_playlists(),
                column(v.iter().map(|p| self.search_playlist_row(p)))
                    .spacing(2)
                    .into(),
            ),
            AllSection::Playlists(v) => (
                self.language.filter_playlists(),
                Self::card_line(
                    v.iter()
                        .take(cards)
                        .map(|p| self.search_playlist_card(p))
                        .collect(),
                ),
            ),
        };
        column![
            self.search_section_head(title, Some(section.filter())),
            body
        ]
        .spacing(SEARCH_HEAD_GAP)
        .into()
    }

    /// Song/video rows of an All section: two columns (row-major) on
    /// wide content, each with the half-width title budget.
    pub(crate) fn search_row_grid(
        &self,
        tracks: &[&Track],
        wide: bool,
    ) -> iced::Element<'_, Message> {
        use iced::widget::{column, container, row, Space};
        use iced::{Fill, Length};
        if !wide {
            let rows: Vec<iced::Element<'_, Message>> = tracks
                .iter()
                .map(|t| self.search_song_row_in("hits", t))
                .collect();
            return column(rows).spacing(2).into();
        }
        let half = (self.content_width() - SEARCH_GRID_GAP) / 2.0 - SEARCH_BUDGET_SLACK;
        with_row_title_budget(half, || {
            let lines: Vec<iced::Element<'_, Message>> = tracks
                .chunks(2)
                .map(|pair| {
                    let left = self.search_song_row_in("hits", pair[0]);
                    let right: iced::Element<'_, Message> = match pair.get(1) {
                        Some(t) => self.search_song_row_in("hits", t),
                        // Same footprint as a row (a zero-size child
                        // would be dropped).
                        None => container(Space::new())
                            .width(Fill)
                            .height(Length::Fixed(TRACK_ROW_H))
                            .into(),
                    };
                    row![left, right].spacing(SEARCH_GRID_GAP).into()
                })
                .collect();
            column(lines).spacing(2).into()
        })
    }

    /// One line of fixed-size cards (the caller takes as many as fit,
    /// `grid_cols`): never wraps, "Show all" holds the rest.
    pub(crate) fn card_line(cards: Vec<iced::Element<'_, Message>>) -> iced::Element<'_, Message> {
        iced::widget::Row::with_children(cards).spacing(10).into()
    }

    /// Playlist card (All tab): opens the playlist, right-click menu.
    pub(crate) fn search_playlist_card(&self, p: &PlaylistHit) -> iced::Element<'_, Message> {
        self.home_card(
            self.playlist_art(p, HOME_PICK_ART),
            p.title.clone(),
            self.playlist_sub_for(p),
            None,
            Message::OpenSearchPlaylist(p.id.clone()),
            Message::OpenSearchPlaylistMenu(p.id.clone()),
        )
    }

    /// Track row for the unified search list: art with a hover play
    /// overlay (dim backdrop + white icon on top, whole art plays),
    /// type-led subtitle ("Song" or "Video" plus artist), and actions
    /// (like, more) that only appear on hover. Hidden actions keep
    /// same-size spacers so rows never jump. The liked heart stays
    /// visible: it is state, not just an action. Raw All results carry
    /// no durations, so a zero one renders blank.
    /// Scoped by `scope` (hover key): the same song beside the top
    /// result and in a section below highlights only under the cursor.
    pub(crate) fn search_song_row_in(&self, scope: &str, t: &Track) -> iced::Element<'_, Message> {
        use iced::widget::{container, mouse_area, row};
        use iced::Fill;
        let hover_id = track_hover_key(scope, &t.id);
        let hovered = self.hovered_track.as_deref() == Some(hover_id.as_str());
        let (heart, more) = self.song_actions(t, hovered);
        mouse_area(
            container(
                row![
                    self.art_play_button(t, hovered, Message::PlayNow(t.id.clone())),
                    Self::track_text_single(
                        &t.title,
                        &format!("{} · {}", self.language.track_kind(t.is_video), t.artist),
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

    /// Album row for the unified search list: cover, type-led subtitle,
    /// one fixed row height, hover highlight + menu. Art and text open
    /// the album; the hover `…` (or right-click) opens its menu.
    pub(crate) fn search_album_row(&self, a: &Album) -> iced::Element<'_, Message> {
        use iced::widget::text::Wrapping;
        use iced::widget::{column, container, mouse_area, row};
        use iced::Fill;
        let cover = self.album_row_cover(a);
        let sub = match a.year {
            Some(y) => self.language.album_sub_year(&a.artist, y),
            None => self.language.album_sub(&a.artist),
        };
        let hovered = self.hovered_album.as_deref() == Some(a.id.as_str());
        mouse_area(
            container(
                row![
                    row_button(self.art_thumb(cover.as_deref(), 40.0))
                        .style(row_click)
                        .on_press(Message::OpenAlbum(a.id.clone()))
                        .padding(0),
                    row_button(
                        column![
                            btn_text(truncate_title(&a.title, 45), 14)
                                .color(tk().text)
                                .width(Fill)
                                .wrapping(Wrapping::None),
                            artist_line(&sub, &a.artist, 40)
                                .size(11)
                                .font(medium_font())
                                .width(Fill)
                                .wrapping(Wrapping::None),
                        ]
                        .spacing(2)
                        .width(Fill)
                        .clip(true),
                    )
                    .style(row_click)
                    .on_press(Message::OpenAlbum(a.id.clone()))
                    .padding(3)
                    .width(Fill),
                    Self::coll_more(hovered, Message::OpenAlbumMenu(a.id.clone())),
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
        .on_right_press(Message::OpenAlbumMenu(a.id.clone()))
        .on_enter(Message::AlbumHover(Some(a.id.clone())))
        .on_exit(Message::AlbumExit(a.id.clone()))
        .into()
    }

    /// Artist row for the unified search list: photo, type-led subtitle,
    /// one fixed row height, hover highlight + menu. Photo and name open
    /// the artist; the hover `…` (or right-click) opens its menu.
    pub(crate) fn search_artist_row(&self, a: &Artist) -> iced::Element<'_, Message> {
        use iced::widget::text::Wrapping;
        use iced::widget::{column, container, mouse_area, row};
        use iced::Fill;
        // Per-hit key (not the name-merged photo): duplicate artist
        // names must never alias each other's art.
        let photo = a.thumbnail_url.as_deref().map(Self::row_art_url);
        let hovered = self.hovered_artist.as_deref() == Some(a.id.as_str());
        mouse_area(
            container(
                row![
                    row_button(self.artist_art(photo.as_deref(), 40.0))
                        .style(row_click)
                        .on_press(Message::OpenArtist(a.id.clone()))
                        .padding(0),
                    row_button(
                        column![
                            btn_text(truncate_title(&a.name, 45), 14)
                                .color(tk().text)
                                .width(Fill)
                                .wrapping(Wrapping::None),
                            btn_text(self.language.artist_label(), 11)
                                .color(tk().text_muted)
                                .width(Fill),
                        ]
                        .spacing(2)
                        .width(Fill)
                        .clip(true),
                    )
                    .style(row_click)
                    .on_press(Message::OpenArtist(a.id.clone()))
                    .padding(3)
                    .width(Fill),
                    Self::coll_more(hovered, Message::OpenArtistMenu(a.id.clone())),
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
        .on_right_press(Message::OpenArtistMenu(a.id.clone()))
        .on_enter(Message::ArtistHover(Some(a.id.clone())))
        .on_exit(Message::ArtistExit(a.id.clone()))
        .into()
    }

    /// Playlist art at hero/row sizes (same 544px key the warmer stages).
    pub(crate) fn playlist_art(&self, p: &PlaylistHit, size: f32) -> iced::Element<'_, Message> {
        let url = p
            .thumbnail_url
            .as_deref()
            .map(|u| yutu_core::hires_thumb_url(u, 544));
        self.art_thumb(url.as_deref(), size)
    }

    /// Row-size playlist art (list rows render at 40px): small raster
    /// (row slots warm this key; hero and menu keep the 544px key).
    pub(crate) fn playlist_row_art(p: &PlaylistHit) -> Option<String> {
        p.thumbnail_url.as_deref().map(Self::row_art_url)
    }

    /// Playlist row for the unified search list: art, type-led subtitle,
    /// one fixed row height, hover highlight + menu. Art and text open
    /// the playlist page; the hover `…` (or right-click) opens its menu.
    pub(crate) fn search_playlist_row(&self, p: &PlaylistHit) -> iced::Element<'_, Message> {
        use iced::widget::text::Wrapping;
        use iced::widget::{column, container, mouse_area, row};
        use iced::Fill;
        let sub = self.playlist_sub_for(p);
        let hovered = self.hovered_search_playlist.as_deref() == Some(p.id.as_str());
        mouse_area(
            container(
                row![
                    row_button(self.art_thumb(Self::playlist_row_art(p).as_deref(), 40.0))
                        .style(row_click)
                        .on_press(Message::OpenSearchPlaylist(p.id.clone()))
                        .padding(0),
                    row_button(
                        column![
                            btn_text(truncate_title(&p.title, 45), 14)
                                .color(tk().text)
                                .width(Fill)
                                .wrapping(Wrapping::None),
                            btn_text(truncate_title(&sub, 40), 11)
                                .color(tk().text_muted)
                                .width(Fill)
                                .wrapping(Wrapping::None),
                        ]
                        .spacing(2)
                        .width(Fill)
                        .clip(true),
                    )
                    .style(row_click)
                    .on_press(Message::OpenSearchPlaylist(p.id.clone()))
                    .padding(3)
                    .width(Fill),
                    Self::coll_more(hovered, Message::OpenSearchPlaylistMenu(p.id.clone())),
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
        .on_right_press(Message::OpenSearchPlaylistMenu(p.id.clone()))
        .on_enter(Message::SearchPlaylistHover(Some(p.id.clone())))
        .on_exit(Message::SearchPlaylistExit(p.id.clone()))
        .into()
    }

    /// YTM-style sidebar: Home + Search nav, playlist search, inline
    /// new-playlist creation, and an expand/collapse rail.
    /// Queue/Recent live in the right panel; Settings lives in the header.
    /// The History page's rows before filtering, newest first, as
    /// (header, track id). Signed in with a fetched copy of the
    /// account's YouTube Music history, that copy is the source (plays
    /// from every device, one row per song like YouTube's own page),
    /// topped by this app's plays since the fetch, which YouTube has
    /// not listed yet (a song played again moves up, never repeats).
    /// Otherwise the local play log, bucketed by date.
    pub(crate) fn history_rows(&self, now: i64) -> Vec<(HistoryHeader, &str)> {
        // Waiting on the first fetch: nothing (the page shows a
        // skeleton), never the local log swapped out a moment later.
        if self.history_server_pending() {
            return Vec::new();
        }
        let offset = history_utc_offset();
        #[cfg(feature = "innertube")]
        if let Some(snap) = self
            .server_history
            .as_ref()
            .filter(|s| s.gen == self.session_gen && (self.logged_in || self.cookie_logged_in))
        {
            let mut seen: HashSet<&str> = HashSet::new();
            let mut out = Vec::with_capacity(snap.rows.len());
            for e in self
                .history_full
                .iter()
                .take_while(|e| e.played_at_unix > snap.fetched_at)
            {
                if seen.insert(e.track_id.as_str()) {
                    out.push((
                        HistoryHeader::Bucket(history_section_local(e.played_at_unix, now, offset)),
                        e.track_id.as_str(),
                    ));
                }
            }
            for (period, id) in &snap.rows {
                if seen.insert(id.as_str()) {
                    out.push((HistoryHeader::from_server(period), id.as_str()));
                }
            }
            return out;
        }
        self.history_full
            .iter()
            .map(|e| {
                (
                    HistoryHeader::Bucket(history_section_local(e.played_at_unix, now, offset)),
                    e.track_id.as_str(),
                )
            })
            .collect()
    }

    /// Signed in, but this session's YouTube Music history has not
    /// arrived yet (and its first fetch has not failed): the History
    /// page shows a skeleton until it lands.
    pub(crate) fn history_server_pending(&self) -> bool {
        #[cfg(feature = "innertube")]
        {
            (self.logged_in || self.cookie_logged_in)
                && !self.history_is_synced()
                && self.server_history_failed != Some(self.session_gen)
        }
        #[cfg(not(feature = "innertube"))]
        {
            false
        }
    }

    /// The History page reads the account's YouTube Music history (see
    /// [`Self::history_rows`]): its rows are songs, not plays.
    pub(crate) fn history_is_synced(&self) -> bool {
        #[cfg(feature = "innertube")]
        {
            self.server_history.as_ref().is_some_and(|s| {
                s.gen == self.session_gen && (self.logged_in || self.cookie_logged_in)
            })
        }
        #[cfg(not(feature = "innertube"))]
        {
            false
        }
    }

    /// Grouped history for the page: (section header, rows) plus the
    /// total match count, newest first (rows from
    /// [`Self::history_rows`]). Only the `limit` newest matches resolve
    /// (clone) tracks; counting the rest is borrow-only, so scanning a
    /// multi-thousand log stays cheap. Rows stay newest-first, so equal
    /// sections run together; empty groups never materialize.
    pub(crate) fn history_groups(
        &self,
        now: i64,
        limit: usize,
    ) -> (Vec<(String, Vec<Track>)>, usize) {
        let q = self.history_filter.to_lowercase();
        let mut groups: Vec<(HistoryHeader, Vec<Track>)> = Vec::new();
        let mut shown = 0usize;
        let mut total = 0usize;
        for (header, id) in self.history_rows(now) {
            let Some(t) = self.catalog.get(id) else {
                continue;
            };
            if !q.is_empty()
                && !t.title.to_lowercase().contains(&q)
                && !t.artist.to_lowercase().contains(&q)
            {
                continue;
            }
            total += 1;
            if shown >= limit {
                continue;
            }
            shown += 1;
            match groups.last_mut() {
                Some((h, rows)) if *h == header => rows.push(t.clone()),
                _ => groups.push((header, vec![t.clone()])),
            }
        }
        let groups = groups
            .into_iter()
            .map(|(h, rows)| (self.language.history_header(&h), rows))
            .collect();
        (groups, total)
    }
}

/// The local UTC offset (secs, east positive) the History page buckets
/// plays by, so its days match the wall clock and YouTube Music's page.
/// One offset per build (a play across a DST change can sit an hour
/// off). Tests pin UTC so their buckets never depend on the machine.
pub(crate) fn history_utc_offset() -> i64 {
    if cfg!(test) {
        return 0;
    }
    i64::from(chrono::Local::now().offset().local_minus_utc())
}

/// A History page section header: a date bucket (local plays, and the
/// server periods that mean the same), "Last week", or a server period
/// shown as YouTube wrote it (month names).
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(feature = "innertube"), allow(dead_code))]
pub(crate) enum HistoryHeader {
    Bucket(HistorySection),
    LastWeek,
    Named(String),
}

impl HistoryHeader {
    #[cfg(feature = "innertube")]
    pub(crate) fn from_server(period: &yutu_core::ServerPeriod) -> Self {
        match period {
            yutu_core::ServerPeriod::Known(s) => Self::Bucket(*s),
            yutu_core::ServerPeriod::LastWeek => Self::LastWeek,
            yutu_core::ServerPeriod::Other(name) => Self::Named(name.clone()),
        }
    }
}

/// The pieces of a top result card (see [`AppState::hero_parts`]).
pub(crate) struct HeroParts<'a> {
    pub(crate) art: iced::Element<'a, Message>,
    pub(crate) title: iced::Element<'a, Message>,
    pub(crate) sub: String,
    /// The artist inside `sub` that opens its page (empty: plain).
    pub(crate) sub_artist: String,
    pub(crate) actions: iced::Element<'a, Message>,
    pub(crate) menu: Message,
}

/// Build rows under a narrower title budget (half-width grids, the
/// side list): the per-frame budget is for full-width rows. Restored
/// after, and never raised.
pub(crate) fn with_row_title_budget<T>(width: f32, build: impl FnOnce() -> T) -> T {
    let full = row_title_chars();
    set_row_title_chars(row_title_budget(width).min(full));
    let out = build();
    set_row_title_chars(full);
    out
}
