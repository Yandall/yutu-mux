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
                    self.thumb(t),
                    button(btn_icon("play", 13.0, tk().on_accent))
                        .style(accent_button)
                        .on_press(Message::PlayNow(t.id.clone()))
                        .padding(6),
                    Self::track_text_single(
                        &t.title,
                        &t.artist,
                        14,
                        tk().text,
                        self.is_explicit(t)
                    ),
                    song_meta_text(self.row_plays(t), self.track_secs(t)),
                    self.row_heart(t),
                    button(btn_icon("ellipsis", 15.0, tk().text_muted))
                        .style(icon_hover)
                        .on_press(Message::OpenContext(t.id.clone()))
                        .padding(6),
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
        use iced::widget::{button, container, mouse_area, row, text};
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
                    row_button(self.thumb(t))
                        .style(row_click)
                        .on_press(play_here)
                        .padding(2),
                    row_button(Self::btn_track_text_single(
                        &t.title,
                        &t.artist,
                        14,
                        tk().text,
                        self.is_explicit(t)
                    ))
                    .style(row_click)
                    .on_press(play_here_text)
                    .padding(3)
                    .width(Fill),
                    text(fmt_len(self.track_secs(t)))
                        .size(12)
                        .color(tk().text_muted),
                    self.row_heart(t),
                    button(btn_icon("ellipsis", 15.0, tk().text_muted))
                        .style(icon_hover)
                        .on_press(open_menu.clone())
                        .padding(6),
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
        use iced::widget::{button, container, mouse_area, row, text};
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
        let more_btn: iced::Element<'_, Message> =
            button(btn_icon("ellipsis", 15.0, tk().text_muted))
                .style(icon_hover)
                .on_press(open_menu.clone())
                .padding(6)
                .into();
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
                    container(self.thumb(t)).padding(2),
                    container(Self::btn_track_text_single(
                        &t.title,
                        &t.artist,
                        14,
                        tk().text,
                        self.is_explicit(t)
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
                            btn_text(truncate_title(&t.artist, 28), 11)
                                .color(tk().text_muted)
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

    /// Filter chip row for the search page (All/Songs/Albums/Artists).
    /// Chips filter the unified list in place; the selection survives
    /// new queries until the user picks another chip.
    pub(crate) fn search_filter_chips(&self) -> iced::Element<'_, Message> {
        use iced::widget::button;
        use iced::Fill;
        fn chip(
            label: String,
            f: SearchFilter,
            active: SearchFilter,
        ) -> iced::Element<'static, Message> {
            button(btn_text(label, 13))
                .style(nav_style(active == f))
                .on_press(Message::SetSearchFilter(f))
                .padding(8)
                .into()
        }
        let active = self.search_filter;
        iced::widget::Row::with_children(vec![
            chip(self.language.filter_all(), SearchFilter::All, active),
            chip(self.language.filter_songs(), SearchFilter::Songs, active),
            chip(self.language.filter_albums(), SearchFilter::Albums, active),
            chip(
                self.language.filter_artists(),
                SearchFilter::Artists,
                active,
            ),
            chip(
                self.language.filter_playlists(),
                SearchFilter::Playlists,
                active,
            ),
        ])
        .spacing(8)
        .width(Fill)
        .wrap()
        .into()
    }

    /// Top-result hero for the unified search list: the head hit in a
    /// nice card with its type in the subtitle. Songs keep play/like
    /// controls; albums and artists open their detail page.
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

    pub(crate) fn search_hero(&self, hit: &SearchHit) -> iced::Element<'_, Message> {
        match hit {
            SearchHit::Song(t) => self.search_track_hero(t),
            SearchHit::Album(a) => self.search_album_hero(a),
            SearchHit::Artist(a) => self.search_artist_hero(a),
            SearchHit::Playlist(p) => self.search_playlist_hero(p),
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

    /// "Song" vs "Video" label for unified search rows.
    /// Card view/play count for a hero track id (the card is the only
    /// source when the recording has no shelf row): `Some` only when
    /// the card id matches, so unrelated heroes never borrow it.
    pub(crate) fn top_hit_plays(&self, id: &str) -> Option<&str> {
        self.all_results
            .top
            .as_ref()
            .and_then(|top| (top.id == id).then_some(top.plays.as_deref()).flatten())
    }

    /// Track hero: the previous top-result card, now with the result
    /// type in the subtitle (the mixed list has no sections). The
    /// view/play count joins the subtitle here (the card is the only
    /// source when the recording has no shelf row); rows show it on
    /// the right instead.
    pub(crate) fn search_track_hero(&self, t: &Track) -> iced::Element<'_, Message> {
        use iced::widget::{button, column, container, mouse_area, row, text};
        use iced::Fill;
        let heart_color = if self.liked.contains(&t.id) {
            tk().accent
        } else {
            tk().text_muted
        };
        mouse_area(
            container(
                self.search_card(
                    self.thumb_sized(t, 96.0),
                    column![
                        text(self.language.top_result())
                            .size(12)
                            .color(tk().text_muted),
                        with_explicit_badge(text(t.title.clone()).size(20), self.is_explicit(t)),
                        text(Self::hero_song_subtitle(
                            t.is_video,
                            &t.artist,
                            t.album.as_deref(),
                            t.plays.as_deref().or_else(|| self.top_hit_plays(&t.id))
                        ))
                        .size(13)
                        .color(tk().text_muted),
                        row![
                            self.play_pill(Message::PlayNow(t.id.clone())),
                            button(heart_icon(self.liked.contains(&t.id), 15.0, heart_color))
                                .style(icon_hover)
                                .on_press(Message::Like(t.id.clone()))
                                .padding(8),
                            button(btn_icon("ellipsis", 15.0, tk().text_muted))
                                .style(icon_hover)
                                .on_press(Message::OpenContext(t.id.clone()))
                                .padding(8),
                        ]
                        .spacing(4)
                        .align_y(iced::alignment::Vertical::Center)
                        .wrap()
                        .vertical_spacing(8),
                    ]
                    .spacing(4)
                    .width(Fill),
                ),
            )
            .style(card_bg)
            .padding(14),
        )
        .on_right_press(Message::OpenContext(t.id.clone()))
        .into()
    }

    /// Album hero: clickable cover/title open the album; Shuffle and
    /// Start mix play the album's list (live tracklist when fetched,
    /// hidden while none is known). The `…` button and right-click
    /// open the album menu, which fetches the tracklist when needed.
    pub(crate) fn search_album_hero(&self, a: &Album) -> iced::Element<'_, Message> {
        use iced::widget::{column, container, mouse_area, row, text};
        use iced::Fill;
        let cover = self.album_cover(a);
        let sub = match a.year {
            Some(y) => self.language.album_sub_year(&a.artist, y),
            None => self.language.album_sub(&a.artist),
        };
        let tracks = self.album_display_tracks(&a.id);
        let more: iced::Element<'_, Message> =
            iced::widget::button(ctrl_box(btn_icon("ellipsis", 18.0, tk().text)))
                .style(icon_hover)
                .on_press(Message::OpenAlbumMenu(a.id.clone()))
                .padding(11)
                .into();
        let mut pills: Vec<iced::Element<'_, Message>> = Vec::new();
        if let Some(seed) = tracks.first().map(|t| t.id.clone()) {
            pills.push(self.shuffle_pill(
                self.language.shuffle_label(),
                Message::PlayAlbumShuffled(a.id.clone()),
            ));
            pills.push(self.mix_pill(self.language.mix_pill_label(), Message::StartRadio(seed)));
        }
        pills.push(more);
        let actions: iced::Element<'_, Message> = row(pills)
            .spacing(8)
            .align_y(iced::alignment::Vertical::Center)
            .wrap()
            .vertical_spacing(8)
            .into();
        let hero = container(
            self.search_card(
                row_button(self.art_thumb(cover.as_deref(), 96.0))
                    .style(row_click)
                    .on_press(Message::OpenAlbum(a.id.clone()))
                    .padding(0),
                column![
                    text(self.language.top_result())
                        .size(12)
                        .color(tk().text_muted),
                    row_button(btn_text(a.title.clone(), 20))
                        .style(row_click)
                        .on_press(Message::OpenAlbum(a.id.clone()))
                        .padding(0)
                        .width(Fill),
                    text(sub).size(13).color(tk().text_muted),
                    actions,
                ]
                .spacing(4)
                .width(Fill),
            ),
        )
        .style(card_bg)
        .padding(14);
        mouse_area(hero)
            .on_right_press(Message::OpenAlbumMenu(a.id.clone()))
            .into()
    }

    /// Artist hero: clickable photo/name open the artist; Shuffle and
    /// Radio play the known catalog tracks (hidden when none are known).
    pub(crate) fn search_artist_hero(&self, a: &Artist) -> iced::Element<'_, Message> {
        use iced::widget::{column, container, row, text};
        use iced::Fill;
        let photo = a
            .thumbnail_url
            .as_deref()
            .map(|u| yutu_core::hires_thumb_url(u, 544));
        let tracks = self.artist_tracks(&a.name);
        let actions: iced::Element<'_, Message> = if tracks.is_empty() {
            text("").size(1).into()
        } else {
            let seed = tracks.first().map(|t| t.id.clone()).unwrap_or_default();
            row![
                self.shuffle_pill(
                    self.language.shuffle_label(),
                    Message::PlayArtistShuffled(a.name.clone())
                ),
                self.mix_pill(self.language.mix_pill_label(), Message::StartRadio(seed)),
            ]
            .spacing(8)
            .align_y(iced::alignment::Vertical::Center)
            .wrap()
            .vertical_spacing(8)
            .into()
        };
        container(
            self.search_card(
                row_button(self.artist_art(photo.as_deref(), 96.0))
                    .style(row_click)
                    .on_press(Message::OpenArtist(a.id.clone()))
                    .padding(0),
                column![
                    text(self.language.top_result())
                        .size(12)
                        .color(tk().text_muted),
                    row_button(btn_text(a.name.clone(), 20))
                        .style(row_click)
                        .on_press(Message::OpenArtist(a.id.clone()))
                        .padding(0)
                        .width(Fill),
                    text(self.language.artist_label())
                        .size(13)
                        .color(tk().text_muted),
                    actions,
                ]
                .spacing(4)
                .width(Fill),
            ),
        )
        .style(card_bg)
        .padding(14)
        .into()
    }

    /// One row of the unified search list, dispatched by result type.
    pub(crate) fn search_hit_row(&self, hit: &SearchHit) -> iced::Element<'_, Message> {
        match hit {
            SearchHit::Song(t) => self.search_song_row(t),
            SearchHit::Album(a) => self.search_album_row(a),
            SearchHit::Artist(a) => self.search_artist_row(a),
            SearchHit::Playlist(p) => self.search_playlist_row(p),
        }
    }

    /// Track row for the unified search list: art with a hover play
    /// overlay (dim backdrop + white icon on top, whole art plays),
    /// type-led subtitle ("Song" or "Video" plus artist), and actions
    /// (like, more) that only appear on hover. Hidden actions keep
    /// same-size spacers so rows never jump. The liked heart stays
    /// visible: it is state, not just an action. Raw All results carry
    /// no durations, so a zero one renders blank.
    pub(crate) fn search_song_row(&self, t: &Track) -> iced::Element<'_, Message> {
        use iced::widget::{container, mouse_area, row};
        use iced::Fill;
        let hover_id = track_hover_key("hits", &t.id);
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
                        self.is_explicit(t)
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

    /// Playlist hero: art, type-led subtitle, Play + Shuffle pills.
    /// Clicking the art or title opens the playlist page.
    pub(crate) fn search_playlist_hero(&self, p: &PlaylistHit) -> iced::Element<'_, Message> {
        use iced::widget::{column, container, row, text};
        use iced::Fill;
        let sub = self.language.playlist_sub_full(&p.author, &p.detail);
        container(
            self.search_card(
                row_button(self.playlist_art(p, 96.0))
                    .style(row_click)
                    .on_press(Message::OpenSearchPlaylist(p.id.clone()))
                    .padding(0),
                column![
                    text(self.language.top_result())
                        .size(12)
                        .color(tk().text_muted),
                    row_button(btn_text(p.title.clone(), 20))
                        .style(row_click)
                        .on_press(Message::OpenSearchPlaylist(p.id.clone()))
                        .padding(0)
                        .width(Fill),
                    text(sub).size(13).color(tk().text_muted),
                    row![
                        self.play_pill(Message::PlaySearchPlaylist(p.id.clone())),
                        self.shuffle_pill(
                            self.language.shuffle_label(),
                            Message::PlaySearchPlaylistShuffled(p.id.clone())
                        ),
                    ]
                    .spacing(8)
                    .align_y(iced::alignment::Vertical::Center)
                    .wrap()
                    .vertical_spacing(8),
                ]
                .spacing(4)
                .width(Fill),
            ),
        )
        .style(card_bg)
        .padding(14)
        .into()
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
