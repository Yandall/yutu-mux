//! "Add to playlist" dialog: the song, album and playlist menus open one modal
//! with a search field over every playlist (Favorites first); each row
//! toggles with a round check on its right (`ctl save-to`).
//!
//! Rules:
//! - The dialog only dispatches the existing playlist messages
//!   (`AddToPlaylist`, `RemoveFromPlaylist`, `RemovePlaylistEntry`,
//!   `AddAlbumToPlaylist`), so every library and sync contract holds
//!   unchanged; it stays open for several adds and removes.
//! - A song menu opened from a row of an own playlist removes just
//!   that row's copy when the list holds the song more than once (the
//!   entry is captured when the dialog opens, the menu then closes).
//! - Albums and playlists only add (songs already there are skipped);
//!   a playlist holding every song of the source shows checked and is
//!   inert. A public playlist's songs fetch when the dialog opens.
//! - The filter is a case-insensitive title match, kept per open.
//! - "New playlist" opens a name field in place (prefilled with the
//!   filter); Create makes the list already holding the song (or the
//!   album's songs) through `create_playlist`, like the library's own
//!   create, and the dialog stays open with the new row checked
//!   (`ctl save-to new <title>`). Esc closes that field first.

#[allow(unused_imports)]
use super::*;
use crate::row_button::row_button;

/// Dialog card width (clamped to the window).
const SAVE_W: f32 = 440.0;
/// Header art size.
const SAVE_ART: f32 = 56.0;
/// The close button's widget id (tests click it).
pub(crate) const SAVE_CLOSE_ID: &str = "save-close";
/// Playlist row cover size.
const SAVE_COVER: f32 = 44.0;
/// Scroll key of the playlist list (scrollbar fade).
const SAVE_SCROLL: &str = "save-to-playlist";
/// Search field id (focused when the dialog opens).
pub(crate) const SAVE_SEARCH_ID: &str = "save-to-playlist-search";
/// New playlist name field id (focused when it opens).
pub(crate) const SAVE_NEW_ID: &str = "save-to-playlist-new";
/// Playlist list scrollable id (scrolled to a new playlist's row).
const SAVE_LIST_ID: &str = "save-to-playlist-list";

/// What the dialog adds: a song id, an album route or a playlist id
/// (own or public; the ids their menus use).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveTarget {
    Song(String),
    Album(String),
    Playlist(String),
}

#[derive(Debug, Clone)]
pub enum SaveMsg {
    Open(SaveTarget),
    Close,
    Filter(String),
    /// "New playlist": open the name field.
    NewStart,
    NewTitle(String),
    /// Close the name field (Cancel, Esc).
    NewCancel,
    /// Create the field's playlist holding the dialog's target.
    NewSubmit,
    /// Create a playlist with this title holding the target
    /// (`ctl save-to new`).
    Create(String),
}

#[derive(Default)]
pub(crate) struct SaveUi {
    pub(crate) open: Option<SaveTarget>,
    pub(crate) filter: String,
    /// The playlist row the song menu was opened from (see the rules).
    pub(crate) entry: Option<PlaylistEntry>,
    /// The New playlist name field, while it shows.
    pub(crate) creating: Option<String>,
}

/// One playlist as the dialog lists it.
pub(crate) struct SaveRow {
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) len: usize,
    /// The song (or every song of the album) is already in it.
    pub(crate) has: bool,
}

/// Check mark edge.
const SAVE_CHECK: f32 = 22.0;

/// The row's round check: a hollow ring when off, a filled accent disc
/// with a check mark when on (hollow inactive, filled active).
fn save_check(on: bool) -> iced::Element<'static, Message> {
    use iced::widget::{container, Space};
    let inner: iced::Element<'static, Message> = if on {
        btn_icon("check", 14.0, tk().on_accent)
    } else {
        Space::new().into()
    };
    container(inner)
        .center_x(iced::Length::Fixed(SAVE_CHECK))
        .center_y(iced::Length::Fixed(SAVE_CHECK))
        .style(move |_| iced::widget::container::Style {
            background: on.then_some(iced::Background::Color(tk().accent)),
            border: iced::Border {
                color: if on { tk().accent } else { tk().text_muted },
                width: 2.0,
                radius: (SAVE_CHECK / 2.0).into(),
            },
            ..Default::default()
        })
        .into()
}

/// Case-insensitive title filter (blank keeps everything).
pub(crate) fn filter_matches(title: &str, filter: &str) -> bool {
    let f = filter.trim();
    f.is_empty() || title.to_lowercase().contains(&f.to_lowercase())
}

impl AppState {
    pub(crate) fn update_save(&mut self, msg: SaveMsg) -> iced::Task<Message> {
        match msg {
            SaveMsg::Open(target) => {
                if self.modal_target() == 0.0 {
                    self.modal_anim = 0.0;
                }
                let entry = match &target {
                    SaveTarget::Song(id) => self
                        .context_entry
                        .clone()
                        .filter(|e| &e.track_id == id)
                        .filter(|e| self.user_playlists.iter().any(|p| p.id == e.playlist_id)),
                    SaveTarget::Album(_) | SaveTarget::Playlist(_) => None,
                };
                self.close_menu();
                self.show_suggest = false;
                self.clear_hovers();
                self.scroll_offsets.remove(SAVE_SCROLL);
                self.save.filter.clear();
                self.save.creating = None;
                self.save.entry = entry;
                self.save.open = Some(target.clone());
                // Every playlist cover can show at once.
                let covers = self.sidebar_cover_tracks();
                let mut tasks = self.artwork_tasks(&covers);
                match &target {
                    SaveTarget::Song(id) => {
                        if let Some(t) = self.find_track(id) {
                            tasks.extend(self.large_art_task(&t));
                        }
                    }
                    SaveTarget::Album(route) => {
                        // The tracklist decides Added (and the add).
                        if self.album_display_tracks(route).is_empty() {
                            tasks.extend(self.album_fetch_tasks(route));
                        }
                        if let Some(url) = self.album_menu_cover(route) {
                            tasks.extend(self.artwork_tasks_for_urls(&[url]));
                        }
                    }
                    SaveTarget::Playlist(id) => {
                        // The songs decide Added (and the add).
                        #[cfg(feature = "innertube")]
                        if self.playlist_source_tracks(id).is_empty()
                            && self.find_playlist(id).is_none()
                        {
                            tasks.push(self.remote_playlist_fetch(id));
                        }
                        if let Some(url) = self.remote_playlist_cover(id) {
                            tasks.extend(self.artwork_tasks_for_urls(&[url]));
                        }
                    }
                }
                tasks.push(iced::widget::operation::focus(SAVE_SEARCH_ID));
                self.publish_mpris();
                return iced::Task::batch(tasks);
            }
            SaveMsg::Close => {
                self.close_save_dialog();
            }
            SaveMsg::Filter(text) => {
                self.save.filter = text;
                self.scroll_offsets.remove(SAVE_SCROLL);
            }
            SaveMsg::NewStart => {
                if self.save.open.is_some() {
                    self.save.creating = Some(self.save.filter.trim().to_string());
                    return iced::widget::operation::focus(SAVE_NEW_ID);
                }
            }
            SaveMsg::NewTitle(text) => {
                if let Some(c) = self.save.creating.as_mut() {
                    *c = text;
                }
            }
            SaveMsg::NewCancel => {
                self.save.creating = None;
                return iced::widget::operation::focus(SAVE_SEARCH_ID);
            }
            SaveMsg::NewSubmit => {
                let Some(title) = self.save.creating.clone() else {
                    return iced::Task::none();
                };
                if title.trim().is_empty() {
                    return iced::Task::none();
                }
                return self.update_save(SaveMsg::Create(title));
            }
            SaveMsg::Create(title) => return self.save_create(title),
        }
        iced::Task::none()
    }

    /// Close the dialog and drop its filter and captured entry.
    pub(crate) fn close_save_dialog(&mut self) {
        self.save.open = None;
        self.save.filter.clear();
        self.save.entry = None;
        self.save.creating = None;
    }

    /// Create a playlist titled `title` already holding the open
    /// target (the song, or the album's or playlist's songs), keep the dialog open
    /// and bring the new row into view.
    fn save_create(&mut self, title: String) -> iced::Task<Message> {
        let Some(target) = self.save.open.clone() else {
            return iced::Task::none();
        };
        if title.trim().is_empty() {
            self.status = self.language.playlist_name_empty();
            self.publish_mpris();
            return iced::Task::none();
        }
        let seed: Vec<yutu_core::Track> = match &target {
            SaveTarget::Song(id) => self.find_track(id).into_iter().collect(),
            SaveTarget::Album(route) => self
                .album_display_tracks(route)
                .iter()
                .map(|t| self.resolve_for_play_mem(t))
                .collect(),
            SaveTarget::Playlist(pid) => self
                .playlist_source_tracks(pid)
                .iter()
                .map(|t| self.resolve_for_play_mem(t))
                .collect(),
        };
        let wait_album = matches!(target, SaveTarget::Album(_)) && seed.is_empty();
        let wait_playlist = matches!(target, SaveTarget::Playlist(_)) && seed.is_empty();
        let (id, sync) = self.create_playlist(NewPlaylistSpec::titled(title), seed);
        let Some(id) = id else {
            return sync;
        };
        let mut tasks = vec![sync];
        if let SaveTarget::Album(route) = &target {
            if wait_album {
                // Tracklist still on its way: the add waits for it.
                tasks.push(self.add_album_to_playlist(&id, route));
            }
        }
        if let SaveTarget::Playlist(source) = &target {
            if wait_playlist {
                // Songs still on their way: the add waits for them.
                tasks.push(self.playlist_menu_action(
                    source.clone(),
                    PlaylistMenuAction::AddToPlaylist(id.clone()),
                    true,
                ));
            }
        }
        self.save.creating = None;
        self.save.filter.clear();
        // New playlists list last.
        self.scroll_offsets.remove(SAVE_SCROLL);
        tasks.push(iced::widget::operation::snap_to(
            SAVE_LIST_ID,
            iced::widget::scrollable::RelativeOffset::END,
        ));
        tasks.push(iced::widget::operation::focus(SAVE_SEARCH_ID));
        iced::Task::batch(tasks)
    }

    /// Every playlist (Favorites first) passing the filter, with its
    /// membership for the open target.
    pub(crate) fn save_rows(&self) -> Vec<SaveRow> {
        let Some(target) = &self.save.open else {
            return Vec::new();
        };
        let source_tracks = self.save_source_tracks(target);
        self.playlist_heads()
            .iter()
            // Filled by downloads, never by adds.
            .filter(|pl| pl.id != Self::DOWNLOADED_ID)
            .filter(|pl| filter_matches(pl.title, &self.save.filter))
            .map(|pl| SaveRow {
                id: pl.id.to_string(),
                title: pl.title.to_string(),
                len: pl.len,
                has: match target {
                    SaveTarget::Song(id) => self.playlist_has(pl.id, id),
                    SaveTarget::Album(_) | SaveTarget::Playlist(_) => {
                        self.album_in_playlist(pl.id, &source_tracks)
                    }
                },
            })
            .collect()
    }

    /// The message a row's button sends (`None`: nothing left to add).
    fn save_row_message(&self, target: &SaveTarget, row: &SaveRow) -> Option<Message> {
        match target {
            SaveTarget::Song(track_id) if row.has => {
                // The menu's own row removes just its copy when the
                // list holds the song twice.
                let own = self.save.entry.as_ref().filter(|e| {
                    yutu_core::canonical_playlist_id(&row.id) == e.playlist_id
                        && self.playlist_copies(&e.playlist_id, &e.track_id) > 1
                });
                Some(match own {
                    Some(e) => Message::RemovePlaylistEntry {
                        playlist_id: e.playlist_id.clone(),
                        track_id: e.track_id.clone(),
                        occurrence: e.occurrence,
                    },
                    None => Message::RemoveFromPlaylist {
                        playlist_id: row.id.clone(),
                        track_id: track_id.clone(),
                    },
                })
            }
            SaveTarget::Song(track_id) => Some(Message::AddToPlaylist {
                playlist_id: row.id.clone(),
                track_id: track_id.clone(),
            }),
            SaveTarget::Album(_) | SaveTarget::Playlist(_) if row.has => None,
            SaveTarget::Album(album_id) => Some(Message::AddAlbumToPlaylist {
                playlist_id: row.id.clone(),
                album_id: album_id.clone(),
            }),
            SaveTarget::Playlist(id) => Some(Message::PlaylistMenu {
                id: id.clone(),
                action: PlaylistMenuAction::AddToPlaylist(row.id.clone()),
            }),
        }
    }

    /// Songs of an album or playlist target (empty for a song).
    fn save_source_tracks(&self, target: &SaveTarget) -> Vec<yutu_core::Track> {
        match target {
            SaveTarget::Album(route) => self.album_display_tracks(route),
            SaveTarget::Playlist(id) => self.playlist_source_tracks(id),
            SaveTarget::Song(_) => Vec::new(),
        }
    }

    /// Header art, title and subtitle for the open target.
    fn save_header(&self, target: &SaveTarget) -> (iced::Element<'_, Message>, String, String) {
        match target {
            SaveTarget::Song(id) => match self.find_track(id) {
                Some(t) => (self.thumb_hero(&t, SAVE_ART), t.title, t.artist),
                None => (self.art_thumb(None, SAVE_ART), String::new(), String::new()),
            },
            SaveTarget::Album(route) => {
                let (title, artist, _) = self.album_menu_info(route);
                (
                    self.art_thumb(self.album_menu_cover(route).as_deref(), SAVE_ART),
                    title,
                    artist,
                )
            }
            SaveTarget::Playlist(id) => {
                let art = match self.find_playlist(id) {
                    Some(p) => self.playlist_cover(&p, SAVE_ART),
                    None => self.art_thumb(self.remote_playlist_cover(id).as_deref(), SAVE_ART),
                };
                let sub = self
                    .remote_playlist_hit(id)
                    .map(|p| p.author)
                    .unwrap_or_default();
                (art, self.playlist_source_title(id), sub)
            }
        }
    }

    /// One playlist row: cover, title, song count and a round check on
    /// the right (hollow when the song is not in the list, filled
    /// accent with a check mark when it is). The whole row toggles.
    fn save_row_view(&self, target: &SaveTarget, row: SaveRow) -> iced::Element<'_, Message> {
        use iced::widget::{column, row as hrow, text, Space};
        use iced::Fill;
        let cover: iced::Element<'_, Message> = if row.id == Self::FAVORITES_ID {
            self.favorites_art(SAVE_COVER)
        } else {
            let tracks = self
                .user_playlists
                .iter()
                .find(|p| p.id == row.id)
                .map(|p| p.tracks.as_slice())
                .unwrap_or(&[]);
            self.mosaic_cover(tracks, SAVE_COVER)
        };
        let msg = self.save_row_message(target, &row);
        let title_chars = ((self.save_card_width() - 200.0) / 8.0).max(10.0) as usize;
        row_button(
            hrow![
                cover,
                column![
                    text(truncate_title(&row.title, title_chars)).size(14),
                    text(self.language.song_count(row.len))
                        .size(12)
                        .color(tk().text_muted),
                ]
                .spacing(2)
                .width(Fill),
                save_check(row.has),
                Space::new().width(iced::Length::Fixed(4.0)),
            ]
            .spacing(12)
            .align_y(iced::alignment::Vertical::Center),
        )
        .style(hover_row)
        .on_press_maybe(msg)
        .padding([6, 6])
        .width(Fill)
        .into()
    }

    fn save_card_width(&self) -> f32 {
        SAVE_W.min((self.center_width() - 32.0).max(280.0))
    }

    /// The open "Add to playlist" dialog (scrim/Esc/the top-right X dismiss it).
    pub(crate) fn save_dialog(&self) -> Option<iced::Element<'_, Message>> {
        use iced::widget::{button, column, container, row, scrollable, text, text_input, Space};
        use iced::Fill;
        let target = self.save.open.as_ref()?;
        let (art, title, sub) = self.save_header(target);
        let header = row![
            art,
            column![
                text(self.language.add_to_playlist())
                    .size(12)
                    .color(tk().text_muted),
                text(title).size(18).font(bold_font()),
                text(sub).size(12).color(tk().text_muted),
            ]
            .spacing(2)
            .width(Fill),
            // Pinned to the card's top-right corner, above the title.
            container(
                container(
                    button(btn_icon("x", 16.0, tk().text_muted))
                        .style(icon_hover)
                        .on_press(Message::Save(SaveMsg::Close))
                        .padding(6),
                )
                .id(iced::widget::Id::new(SAVE_CLOSE_ID)),
            )
            .height(iced::Length::Fixed(SAVE_ART))
            .align_y(iced::alignment::Vertical::Top),
        ]
        .spacing(12)
        .align_y(iced::alignment::Vertical::Center);
        let search = self.edit_menu(
            text_input(&self.language.save_search(), &self.save.filter)
                .id(iced::widget::Id::new(SAVE_SEARCH_ID))
                .style(rounded_input)
                .on_input(|s| Message::Save(SaveMsg::Filter(s)))
                .width(Fill)
                .padding(10),
            &self.save.filter,
            Some(|s| Message::Save(SaveMsg::Filter(s))),
            false,
        );
        let rows = self.save_rows();
        let all_empty = self.playlist_heads().is_empty();
        let list: Vec<iced::Element<'_, Message>> = if rows.is_empty() {
            let note = if all_empty || self.save.filter.trim().is_empty() {
                self.language.no_playlists_menu()
            } else {
                self.language.save_no_match(self.save.filter.trim())
            };
            vec![container(text(note).size(13).color(tk().text_muted))
                .padding([12, 4])
                .into()]
        } else {
            rows.into_iter()
                .map(|r| self.save_row_view(target, r))
                .collect()
        };
        let window_h = self.window.map(|s| s.height).unwrap_or(800.0);
        let list_max = (window_h - 280.0).clamp(140.0, 460.0);
        let body = container(
            scrollable(column(list).spacing(2).width(Fill).padding(iced::Padding {
                right: 10.0,
                ..Default::default()
            }))
            .direction(iced::widget::scrollable::Direction::Vertical(slim_bar()))
            .style(move |t, s| slim_scroll_alpha(t, s, self.scroll_opacity(SAVE_SCROLL)))
            .on_scroll(|v| Message::Scrolled(SAVE_SCROLL, v.absolute_offset().y))
            .id(SAVE_LIST_ID)
            .height(iced::Length::Shrink)
            .width(Fill),
        )
        .max_height(list_max);
        let footer: iced::Element<'_, Message> = match &self.save.creating {
            // The name field on its own line, its buttons below it (a
            // narrow card still gives the name its full width).
            Some(name) => {
                let submit = (!name.trim().is_empty()).then_some(Message::Save(SaveMsg::NewSubmit));
                let field = self.edit_menu(
                    text_input(&self.language.new_playlist_title_placeholder(), name)
                        .id(iced::widget::Id::new(SAVE_NEW_ID))
                        .style(rounded_input)
                        .on_input(|s| Message::Save(SaveMsg::NewTitle(s)))
                        .on_submit_maybe(submit.clone())
                        .width(Fill)
                        .padding(10),
                    name,
                    Some(|s| Message::Save(SaveMsg::NewTitle(s))),
                    false,
                );
                column![
                    field,
                    row![
                        Space::new().width(Fill),
                        button(pill_label(self.language.new_playlist_cancel()))
                            .style(ghost_button)
                            .on_press(Message::Save(SaveMsg::NewCancel))
                            .padding([12, 16])
                            .height(iced::Length::Fixed(PILL_H)),
                        button(pill_label(self.language.new_playlist_create()))
                            .style(accent_button)
                            .on_press_maybe(submit)
                            .padding([12, 18])
                            .height(iced::Length::Fixed(PILL_H)),
                    ]
                    .spacing(8)
                    .align_y(iced::alignment::Vertical::Center),
                ]
                .spacing(10)
                .into()
            }
            None => row![icon_pill_button(
                "plus",
                self.language.new_playlist(),
                Message::Save(SaveMsg::NewStart),
            ),]
            .spacing(8)
            .align_y(iced::alignment::Vertical::Center)
            .into(),
        };
        let card: iced::Element<'_, Message> = container(
            column![header, search, body, footer]
                .spacing(16)
                .width(Fill),
        )
        .style(card_bg)
        .padding(16)
        .width(iced::Length::Fixed(self.save_card_width()))
        .into();
        Some(self.modal_frame(card, Message::Save(SaveMsg::Close)))
    }

    /// `ctl save-to show`: the open dialog's target, filter and rows.
    pub(crate) fn control_save(&self) -> serde_json::Value {
        let target = match &self.save.open {
            None => serde_json::Value::Null,
            Some(SaveTarget::Song(id)) => serde_json::json!({ "song": id }),
            Some(SaveTarget::Album(id)) => serde_json::json!({ "album": id }),
            Some(SaveTarget::Playlist(id)) => serde_json::json!({ "playlist": id }),
        };
        let rows: Vec<serde_json::Value> = self
            .save_rows()
            .into_iter()
            .map(|r| serde_json::json!({ "id": r.id, "title": r.title, "tracks": r.len, "saved": r.has }))
            .collect();
        serde_json::json!({
            "open": target,
            "filter": self.save.filter,
            "new_playlist": self.save.creating,
            "playlists": rows,
        })
    }

    /// `ctl save-to add|remove <playlist>`: press that row's button.
    pub(crate) fn control_save_press(
        &self,
        playlist_id: &str,
        add: bool,
    ) -> Result<Message, String> {
        let target = self
            .save
            .open
            .as_ref()
            .ok_or_else(|| "the Add to playlist dialog is not open".to_string())?;
        let rows = self.playlist_heads();
        let head = rows
            .iter()
            .filter(|p| p.id != Self::DOWNLOADED_ID)
            .find(|p| p.id == playlist_id || p.title.eq_ignore_ascii_case(playlist_id))
            .ok_or_else(|| format!("no playlist `{playlist_id}`"))?;
        let row = SaveRow {
            id: head.id.to_string(),
            title: head.title.to_string(),
            len: head.len,
            has: match target {
                SaveTarget::Song(id) => self.playlist_has(head.id, id),
                SaveTarget::Album(_) | SaveTarget::Playlist(_) => {
                    self.album_in_playlist(head.id, &self.save_source_tracks(target))
                }
            },
        };
        if row.has == add {
            return Err(if add {
                "already in that playlist".into()
            } else {
                "not in that playlist".into()
            });
        }
        self.save_row_message(target, &row)
            .ok_or_else(|| "nothing to do".into())
    }
}
