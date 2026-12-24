//! "Add to playlist" dialog: the song and album menus open one modal
//! with a search field over every playlist (Favorites first) and a
//! rounded Add / Remove button per row (`ctl save-to`).
//!
//! Rules:
//! - The dialog only dispatches the existing playlist messages
//!   (`AddToPlaylist`, `RemoveFromPlaylist`, `RemovePlaylistEntry`,
//!   `AddAlbumToPlaylist`), so every library and sync contract holds
//!   unchanged; it stays open for several adds and removes.
//! - A song menu opened from a row of an own playlist removes just
//!   that row's copy when the list holds the song more than once (the
//!   entry is captured when the dialog opens, the menu then closes).
//! - Albums only add (songs already there are skipped); a playlist
//!   holding every song of the album reads Added.
//! - The filter is a case-insensitive title match, kept per open.

#[allow(unused_imports)]
use super::*;

/// Dialog card width (clamped to the window).
const SAVE_W: f32 = 440.0;
/// Header art size.
const SAVE_ART: f32 = 56.0;
/// Playlist row cover size.
const SAVE_COVER: f32 = 44.0;
/// Scroll key of the playlist list (scrollbar fade).
const SAVE_SCROLL: &str = "save-to-playlist";
/// Search field id (focused when the dialog opens).
pub(crate) const SAVE_SEARCH_ID: &str = "save-to-playlist-search";

/// What the dialog adds: a song id, or an album route (the ids their
/// menus use).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveTarget {
    Song(String),
    Album(String),
}

#[derive(Debug, Clone)]
pub enum SaveMsg {
    Open(SaveTarget),
    Close,
    Filter(String),
}

#[derive(Default)]
pub(crate) struct SaveUi {
    pub(crate) open: Option<SaveTarget>,
    pub(crate) filter: String,
    /// The playlist row the song menu was opened from (see the rules).
    pub(crate) entry: Option<PlaylistEntry>,
}

/// One playlist as the dialog lists it.
pub(crate) struct SaveRow {
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) len: usize,
    /// The song (or every song of the album) is already in it.
    pub(crate) has: bool,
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
                    SaveTarget::Album(_) => None,
                };
                self.close_menu();
                self.show_suggest = false;
                self.clear_hovers();
                self.scroll_offsets.remove(SAVE_SCROLL);
                self.save.filter.clear();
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
        }
        iced::Task::none()
    }

    /// Close the dialog and drop its filter and captured entry.
    pub(crate) fn close_save_dialog(&mut self) {
        self.save.open = None;
        self.save.filter.clear();
        self.save.entry = None;
    }

    /// Every playlist (Favorites first) passing the filter, with its
    /// membership for the open target.
    pub(crate) fn save_rows(&self) -> Vec<SaveRow> {
        let Some(target) = &self.save.open else {
            return Vec::new();
        };
        let album_tracks = match target {
            SaveTarget::Album(route) => self.album_display_tracks(route),
            SaveTarget::Song(_) => Vec::new(),
        };
        self.playlist_heads()
            .iter()
            .filter(|pl| filter_matches(pl.title, &self.save.filter))
            .map(|pl| SaveRow {
                id: pl.id.to_string(),
                title: pl.title.to_string(),
                len: pl.len,
                has: match target {
                    SaveTarget::Song(id) => self.playlist_has(pl.id, id),
                    SaveTarget::Album(_) => self.album_in_playlist(pl.id, &album_tracks),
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
            SaveTarget::Album(_) if row.has => None,
            SaveTarget::Album(album_id) => Some(Message::AddAlbumToPlaylist {
                playlist_id: row.id.clone(),
                album_id: album_id.clone(),
            }),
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
        }
    }

    /// One playlist row: cover, title, track count (accent "In this
    /// playlist" when saved) and the pill button.
    fn save_row_view(&self, target: &SaveTarget, row: SaveRow) -> iced::Element<'_, Message> {
        use iced::widget::{button, column, container, row as hrow, text};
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
        let count = self.language.song_count(row.len);
        let sub = if row.has {
            match target {
                SaveTarget::Song(_) => self.language.save_in_playlist(&count),
                SaveTarget::Album(_) => self.language.save_album_in_playlist(&count),
            }
        } else {
            count
        };
        let msg = self.save_row_message(target, &row);
        type ButtonStyle =
            fn(&iced::Theme, iced::widget::button::Status) -> iced::widget::button::Style;
        let (icon, label, style): (&str, String, ButtonStyle) = match (target, row.has) {
            (SaveTarget::Song(_), true) => ("x", self.language.save_remove(), ghost_button),
            (SaveTarget::Album(_), true) => {
                ("list-music", self.language.save_added(), ghost_button)
            }
            _ => ("plus", self.language.save_add(), ghost_button),
        };
        // Quiet pills on every row: a column of accent buttons would
        // drown the list; saved rows say so in accent below the title.
        let glyph_color = tk().text;
        let pill = button(
            container(
                hrow![btn_icon(icon, 14.0, glyph_color), btn_text(label, 13)]
                    .spacing(6)
                    .align_y(iced::alignment::Vertical::Center),
            )
            .height(Fill)
            .align_y(iced::alignment::Vertical::Center),
        )
        .style(style)
        .on_press_maybe(msg)
        .padding([0, 14])
        .height(iced::Length::Fixed(34.0));
        let title_chars = ((self.save_card_width() - 220.0) / 8.0).max(10.0) as usize;
        container(
            hrow![
                cover,
                column![
                    text(truncate_title(&row.title, title_chars)).size(14),
                    text(sub).size(12).color(if row.has {
                        tk().accent
                    } else {
                        tk().text_muted
                    }),
                ]
                .spacing(2)
                .width(Fill),
                pill,
            ]
            .spacing(12)
            .align_y(iced::alignment::Vertical::Center),
        )
        .padding([6, 4])
        .width(Fill)
        .into()
    }

    fn save_card_width(&self) -> f32 {
        SAVE_W.min((self.center_width() - 32.0).max(280.0))
    }

    /// The open "Add to playlist" dialog (scrim/Esc/Done dismiss it).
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
                text(title).size(16).font(bold_font()),
                text(sub).size(12).color(tk().text_muted),
            ]
            .spacing(2)
            .width(Fill),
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
            .height(iced::Length::Shrink)
            .width(Fill),
        )
        .max_height(list_max);
        let footer = row![
            Space::new().width(Fill),
            button(btn_text(self.language.save_done(), 12))
                .style(ghost_button)
                .on_press(Message::Save(SaveMsg::Close))
                .padding([12, 16])
                .height(iced::Length::Fixed(PILL_H)),
        ];
        let card: iced::Element<'_, Message> = container(
            column![header, search, body, footer]
                .spacing(14)
                .width(Fill),
        )
        .style(card_bg)
        .padding(18)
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
        };
        let rows: Vec<serde_json::Value> = self
            .save_rows()
            .into_iter()
            .map(|r| serde_json::json!({ "id": r.id, "title": r.title, "tracks": r.len, "saved": r.has }))
            .collect();
        serde_json::json!({ "open": target, "filter": self.save.filter, "playlists": rows })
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
            .find(|p| p.id == playlist_id || p.title.eq_ignore_ascii_case(playlist_id))
            .ok_or_else(|| format!("no playlist `{playlist_id}`"))?;
        let row = SaveRow {
            id: head.id.to_string(),
            title: head.title.to_string(),
            len: head.len,
            has: match target {
                SaveTarget::Song(id) => self.playlist_has(head.id, id),
                SaveTarget::Album(route) => {
                    self.album_in_playlist(head.id, &self.album_display_tracks(route))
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
