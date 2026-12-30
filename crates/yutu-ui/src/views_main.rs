//! yutu-ui views_main: history, sidebar, player, drawer and center views (split from lib.rs, no behavior change).

#[allow(unused_imports)]
use super::*;
use crate::mini_player::ease_out_cubic;
use crate::reveal::{reveal, Axis, Keep};
#[allow(unused_imports)]
use dropdown::dropdown;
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
    /// Playlist header count line ("258 songs · 17 hr"), plus an info
    /// icon when YouTube Music counts songs it sent no playable row for
    /// (`playlist_unavailable`): its tooltip says how many and why.
    pub(crate) fn playlist_meta_line(
        &self,
        id: &str,
        n: usize,
        time: &str,
    ) -> iced::Element<'_, Message> {
        use iced::widget::{container, row, text};
        let meta = self.with_saved_badge(
            text(self.language.playlist_meta(n, time))
                .size(12)
                .color(tk().text_muted)
                .into(),
            &self.playlist_download_id(id),
        );
        let Some(&missing) = self.playlist_unavailable.get(id) else {
            return meta;
        };
        let info = iced::widget::tooltip(
            btn_icon("info", 13.0, tk().text_muted),
            container(
                text(self.language.playlist_unavailable(missing))
                    .size(12)
                    .color(tk().text),
            )
            .style(floating_panel_bg)
            .padding([8, 10])
            .max_width(280),
            iced::widget::tooltip::Position::Bottom,
        )
        .gap(6);
        row![meta, info]
            .spacing(6)
            .align_y(iced::alignment::Vertical::Center)
            .into()
    }

    /// Full listening history, grouped by recency with its own search.
    /// Rows render newest-first inside a render window ("Show more"
    /// pages in older plays); the header counts every match.
    pub(crate) fn history_view(&self) -> iced::Element<'_, Message> {
        use iced::widget::{button, column, text};
        let (groups, total) = self.history_groups(now_unix(), self.history_limit);
        let shown: usize = groups.iter().map(|(_, rows)| rows.len()).sum();
        // Signed in, first fetch in flight: placeholders only (showing
        // the local log, then swapping it out, reads as a glitch).
        let pending = self.history_server_pending();
        let head: iced::Element<'_, Message> = if pending || self.history_filter.trim().is_empty() {
            self.meta_line(
                pending,
                if self.history_is_synced() {
                    self.language.history_songs(total)
                } else {
                    self.language.history_plays(total)
                },
            )
        } else {
            text(self.language.history_matches(total))
                .size(12)
                .color(tk().text_muted)
                .into()
        };
        let mut body = column![
            text(self.language.nav_history())
                .size(PAGE_TITLE)
                .font(bold_font()),
            head,
            // Same rules as the playlist search: compact pill at rest,
            // grows while focused.
            self.page_search(
                &self.language.history_filter_placeholder(),
                &self.history_filter,
                Message::HistoryFilterChanged,
                self.history_search_width()
            ),
        ]
        .spacing(10);
        if pending {
            body = body.push(
                column![
                    self.skel_block(iced::Length::Fixed(90.0), 16.0, 0),
                    column(self.skeleton_rows(10, SkelRow::HISTORY)).spacing(2),
                ]
                .spacing(6),
            );
        } else if groups.is_empty() {
            let empty = if self.history_filter.trim().is_empty() {
                "No plays yet. Press play and they will show up here."
            } else {
                "No matches. Try a different spelling."
            };
            body = body.push(text(empty).size(12).color(tk().text_muted));
        }
        // Flat row index across sections (hover is per-row, like the
        // queue: repeat plays share a track id).
        let mut next_row = 0usize;
        for (header, rows) in groups {
            let mut items: Vec<iced::Element<'_, Message>> = Vec::new();
            for t in rows {
                let row = self.history_row(&t, next_row);
                next_row += 1;
                items.push(row);
            }
            body = body.push(
                column![text(header).size(SECTION_TITLE), column(items).spacing(2),].spacing(6),
            );
        }
        if total > shown {
            body = body.push(
                button(pill_label(self.language.show_more_older(total - shown)))
                    .style(ghost_button)
                    .on_press(Message::HistoryMore)
                    .padding([12, 16])
                    .height(iced::Length::Fixed(PILL_H)),
            );
        }
        body.into()
    }

    /// History row: same click-to-play row as Recent, with the track
    /// length in the duration slot. Hover is per-row index (like the
    /// queue): repeat plays share a track id, so id-keyed hover would
    /// light them all up at once.
    pub(crate) fn history_row(&self, t: &Track, index: usize) -> iced::Element<'_, Message> {
        use iced::widget::{container, mouse_area, row, text};
        use iced::Fill;
        let hovered = self.hovered_history == Some(index);
        let menu_id = t.id.clone();
        mouse_area(
            container(
                row![
                    self.live_art(self.thumb(t), &t.id, ROW_ART),
                    row_button(Self::btn_track_text_single(
                        &t.title,
                        &t.artist,
                        12,
                        tk().text,
                        self.is_explicit(t),
                        Some(&t.artist)
                    ))
                    .style(row_click)
                    .on_press(Message::PlayNow(t.id.clone()))
                    .padding(4)
                    .width(Fill),
                    text(fmt_len(self.track_secs(t)))
                        .size(11)
                        .color(tk().text_muted),
                ]
                .spacing(6)
                .align_y(iced::alignment::Vertical::Center)
                .padding(8),
            )
            .style(row_bg(hovered))
            .width(Fill)
            .height(iced::Length::Fixed(TRACK_ROW_H))
            .clip(true)
            .align_y(iced::alignment::Vertical::Center),
        )
        .on_right_press(Message::OpenContext(menu_id))
        .on_enter(Message::HistoryHover(Some(index)))
        .on_exit(Message::HistoryExit(index))
        .into()
    }

    /// Library panel drawn at width `w`: the icon rail below 150px,
    /// the full panel above. A Narrow drawer always draws the full
    /// panel at its final width and reveals it through a clip while
    /// it glides, so the content never reflows mid-animation.
    pub(crate) fn sidebar_view_at(&self, w: f32) -> iced::Element<'_, Message> {
        use iced::widget::{button, column, container};
        use iced::Fill;
        let mode = self.layout();
        let drawer = mode == LayoutMode::Narrow;
        // Pin only where it means something (push modes); the Narrow
        // drawer gets a close button instead.
        let pin_btn: iced::Element<'_, Message> = match mode {
            LayoutMode::Narrow => button(btn_icon("x", 16.0, tk().text_muted))
                .style(icon_hover)
                .on_press(Message::CloseDrawers)
                .padding(8)
                .into(),
            LayoutMode::Medium => iced::widget::Space::new().into(),
            _ => button(btn_icon(
                if self.library_right() {
                    "panel-right"
                } else {
                    "panel-left"
                },
                16.0,
                if self.sidebar_pinned {
                    tk().text
                } else {
                    tk().text_muted
                },
            ))
            .style(icon_hover)
            .on_press(Message::ToggleSidebarPin)
            .padding(8)
            .into(),
        };
        if drawer {
            return container(self.sidebar_full(self.sidebar_full_w(), pin_btn))
                .width(iced::Length::Fixed(w))
                .height(Fill)
                .clip(true)
                .into();
        }
        if w < 150.0 {
            // Logo header mirrors the full panel's: same 12px top inset,
            // same 34px row and 10px gap, so the logo and the nav stay
            // put when the rail expands.
            let header = container(logo_mark(34.0))
                .width(Fill)
                .height(iced::Length::Fixed(34.0))
                .align_x(iced::alignment::Horizontal::Center)
                .align_y(iced::alignment::Vertical::Center);
            return container(
                column![
                    header,
                    // 6 + 2 + 2 column spacing = the full panel's 10px gap.
                    iced::widget::Space::new().height(iced::Length::Fixed(6.0)),
                    button(btn_icon("house", 18.0, tk().text))
                        .style(nav_style(self.is_nav(&Route::Home)))
                        .on_press(Message::Navigate(Route::Home))
                        .padding(10),
                    cfg!(feature = "innertube").then(|| {
                        button(btn_icon("compass", 18.0, tk().text))
                            .style(nav_style(self.is_nav(&Route::Explore(Default::default()))))
                            .on_press(Message::Navigate(Route::Explore(Default::default())))
                            .padding(10)
                    }),
                    button(btn_icon("search", 18.0, tk().text))
                        .style(nav_style(self.is_nav(&Route::Search)))
                        .on_press(Message::Navigate(Route::Search))
                        .padding(10),
                    button(btn_icon("library", 18.0, tk().text))
                        .style(nav_style(self.is_nav(&Route::Library)))
                        .on_press(Message::Navigate(Route::Library))
                        .padding(10),
                ]
                .spacing(2),
            )
            .style(sidebar_bg)
            .padding(iced::Padding {
                top: 12.0,
                ..iced::Padding::new(8.0)
            })
            .width(iced::Length::Fixed(w))
            .height(Fill)
            .into();
        }
        self.sidebar_full(w, pin_btn)
    }

    /// Full library panel (logo, nav, "New playlist" button, playlist
    /// list) at width `w`.
    fn sidebar_full<'a>(
        &'a self,
        w: f32,
        pin_btn: iced::Element<'a, Message>,
    ) -> iced::Element<'a, Message> {
        use iced::widget::{button, column, container, mouse_area, row, text};
        use iced::Fill;
        let rows: Vec<iced::Element<'_, Message>> = self
            .playlist_heads()
            .into_iter()
            .map(|pl| {
                let art: iced::Element<'_, Message> = if pl.id == Self::FAVORITES_ID {
                    self.favorites_art(40.0)
                } else if pl.id == Self::DOWNLOADED_ID {
                    self.downloaded_art(40.0)
                } else {
                    pl.first
                        .map(|t| {
                            // A mix loading from the first song spins here.
                            let busy = self.pending_look(PendingKind::Mix, &t.id);
                            let cover = self.mosaic_cover(pl.tracks, ROW_ART);
                            self.pending_art(cover, busy, ROW_ART, 14.0)
                        })
                        .unwrap_or_else(|| {
                            container(icon("music", 16.0, tk().text_muted))
                                .style(card_bg)
                                .padding(0)
                                .width(iced::Length::Fixed(40.0))
                                .height(iced::Length::Fixed(40.0))
                                .align_x(iced::alignment::Horizontal::Center)
                                .align_y(iced::alignment::Vertical::Center)
                                .into()
                        })
                };
                // Hover reveals a trailing play button; right-click
                // opens the playlist menu.
                let show_play = self.hovered_playlist.as_deref() == Some(pl.id) && pl.len > 0;
                let trailing: iced::Element<'_, Message> = if show_play {
                    button(btn_icon("play", 14.0, tk().on_accent))
                        .style(accent_button)
                        .on_press(Message::PlayPlaylist(pl.id.to_string()))
                        .padding(8)
                        .into()
                } else {
                    iced::widget::Space::new()
                        .width(iced::Length::Fixed(30.0))
                        .into()
                };
                let pl_id = pl.id.to_string();
                let pl_hover = pl.id.to_string();
                mouse_area(
                    row_button(
                        row![
                            art,
                            column![
                                btn_text(pl.title.to_string(), 13),
                                btn_text(self.language.playlist_sub(pl.len), 11)
                                    .color(tk().text_muted),
                            ]
                            .spacing(1)
                            .width(Fill),
                            trailing,
                        ]
                        .spacing(8)
                        .align_y(iced::alignment::Vertical::Center),
                    )
                    .style(hover_row)
                    .on_press(Message::OpenPlaylist(pl_id.clone()))
                    .padding(8)
                    .width(Fill),
                )
                .on_right_press(Message::OpenPlaylistMenu(pl_id))
                .on_enter(Message::PlaylistHover(Some(pl_hover.clone())))
                .on_exit(Message::PlaylistExit(pl_hover))
                .into()
            })
            .collect();
        let list: iced::Element<'_, Message> = if rows.is_empty() {
            text(self.language.no_playlists_above())
                .size(12)
                .color(tk().text_muted)
                .into()
        } else if self.sidebar_short() {
            // Short window: the whole panel scrolls instead (below).
            column(rows).spacing(2).into()
        } else {
            // Scrolls on its own below the "New playlist" button, so
            // the button stays reachable on long libraries.
            iced::widget::scrollable(column(rows).spacing(2).padding(iced::Padding {
                right: 10.0,
                ..iced::Padding::ZERO
            }))
            .direction(iced::widget::scrollable::Direction::Vertical(slim_bar()))
            .style(move |t, s| slim_scroll_alpha(t, s, self.scroll_opacity("sidebar")))
            .on_scroll(|v| Message::Scrolled("sidebar", v.absolute_offset().y))
            .height(Fill)
            .into()
        };
        let panel = container(
            column![
                row![
                    logo_mark(34.0),
                    text("Yutu Mux").size(22).color(tk().text).width(Fill),
                    self.sync_spinner(),
                    pin_btn,
                ]
                .spacing(8)
                .align_y(iced::alignment::Vertical::Center),
                column![
                    button(
                        row![
                            btn_icon("house", 14.0, tk().text),
                            btn_text(self.language.nav_home(), 14),
                        ]
                        .spacing(8)
                        .align_y(iced::alignment::Vertical::Center),
                    )
                    .style(nav_style(self.is_nav(&Route::Home)))
                    .on_press(Message::Navigate(Route::Home))
                    .padding(8)
                    .width(Fill),
                    cfg!(feature = "innertube").then(|| {
                        button(
                            row![
                                btn_icon("compass", 14.0, tk().text),
                                btn_text(self.language.nav_explore(), 14),
                            ]
                            .spacing(8)
                            .align_y(iced::alignment::Vertical::Center),
                        )
                        .style(nav_style(self.is_nav(&Route::Explore(Default::default()))))
                        .on_press(Message::Navigate(Route::Explore(Default::default())))
                        .padding(8)
                        .width(Fill)
                    }),
                    button(
                        row![
                            btn_icon("search", 14.0, tk().text),
                            btn_text(self.language.nav_search(), 14),
                        ]
                        .spacing(8)
                        .align_y(iced::alignment::Vertical::Center),
                    )
                    .style(nav_style(self.is_nav(&Route::Search)))
                    .on_press(Message::Navigate(Route::Search))
                    .padding(8)
                    .width(Fill),
                    button(
                        row![
                            btn_icon("library", 14.0, tk().text),
                            btn_text(self.language.nav_library(), 14),
                        ]
                        .spacing(8)
                        .align_y(iced::alignment::Vertical::Center),
                    )
                    .style(nav_style(self.is_nav(&Route::Library)))
                    .on_press(Message::Navigate(Route::Library))
                    .padding(8)
                    .width(Fill),
                ]
                .push(
                    // The Narrow header has no room for the account
                    // button: its Settings and History live in the
                    // library drawer.
                    (self.layout() == LayoutMode::Narrow).then(|| {
                        button(
                            row![
                                btn_icon("settings", 14.0, tk().text),
                                btn_text(self.language.settings_title(), 14),
                            ]
                            .spacing(8)
                            .align_y(iced::alignment::Vertical::Center),
                        )
                        .style(nav_style(self.settings.open))
                        .on_press(Message::Settings(crate::settings::SettingsMsg::Open(None)))
                        .padding(8)
                        .width(Fill)
                    }),
                )
                .push((self.layout() == LayoutMode::Narrow).then(|| {
                    button(
                        row![
                            btn_icon("history", 14.0, tk().text),
                            btn_text(self.language.nav_history(), 14),
                        ]
                        .spacing(8)
                        .align_y(iced::alignment::Vertical::Center),
                    )
                    .style(nav_style(self.is_nav(&Route::History)))
                    .on_press(Message::Navigate(Route::History))
                    .padding(8)
                    .width(Fill)
                }))
                .spacing(2),
                column![
                    // Heads the playlist list, shaped like a playlist row
                    // (40px tile + label) so it reads as "add one here".
                    row_button(
                        row![
                            container(btn_icon("plus", 18.0, tk().text))
                                .style(card_bg)
                                .width(iced::Length::Fixed(40.0))
                                .height(iced::Length::Fixed(40.0))
                                .align_x(iced::alignment::Horizontal::Center)
                                .align_y(iced::alignment::Vertical::Center),
                            btn_text(self.language.new_playlist(), 13).width(Fill),
                        ]
                        .spacing(8)
                        .align_y(iced::alignment::Vertical::Center),
                    )
                    .style(hover_row)
                    .on_press(Message::OpenNewPlaylist)
                    .padding(8)
                    .width(Fill),
                    list,
                ]
                .spacing(2),
            ]
            .spacing(10),
        );
        // Too short for the header, nav and new-playlist button plus
        // a few playlists: the whole panel scrolls as one list so every
        // playlist stays reachable (a Fill list would get no height).
        let panel: iced::Element<'_, Message> = if self.sidebar_short() {
            container(
                iced::widget::scrollable(panel.padding(iced::Padding {
                    right: 10.0,
                    ..iced::Padding::ZERO
                }))
                .direction(iced::widget::scrollable::Direction::Vertical(slim_bar()))
                .style(move |t, s| slim_scroll_alpha(t, s, self.scroll_opacity("sidebar")))
                .on_scroll(|v| Message::Scrolled("sidebar", v.absolute_offset().y))
                .height(Fill),
            )
            .into()
        } else {
            panel.into()
        };
        container(panel)
            .style(sidebar_bg)
            .padding(12)
            .width(iced::Length::Fixed(w))
            .height(Fill)
            .into()
    }

    /// Right end of a queue panel row: the duration at rest, remove
    /// and `⋮` in its place on hover. One fixed width for both, so the
    /// title keeps its room and its line breaks. While the cursor is
    /// on it a press never arms the row's drag (the callers' hover
    /// messages).
    fn queue_row_end(
        &self,
        t: &Track,
        hovered: bool,
        remove: Message,
    ) -> iced::Element<'_, Message> {
        use iced::widget::{container, row, text};
        let content: iced::Element<'_, Message> = if hovered {
            row![
                Self::hover_remove_slot(remove),
                Self::coll_more(true, Message::OpenContext(t.id.clone())),
            ]
            .align_y(iced::alignment::Vertical::Center)
            .into()
        } else {
            text(fmt_len(self.track_secs(t)))
                .size(11)
                .color(tk().text_muted)
                .wrapping(iced::widget::text::Wrapping::None)
                .into()
        };
        container(content)
            .width(iced::Length::Fixed(QUEUE_ROW_END_W))
            .align_x(iced::alignment::Horizontal::Right)
            .into()
    }

    /// Queue row (plain visuals only): while live-dragging the origin is
    /// held by the floating ghost and the list shows a gap instead, so the
    /// row itself never renders a held state and siblings only shift for
    /// the gap. Armed-but-unmoved presses render the normal row, so a
    /// click never flickers the layout.
    pub(crate) fn queue_row(&self, i: usize) -> iced::Element<'_, Message> {
        use iced::widget::{container, mouse_area, row};
        use iced::Fill;
        let items = self.queue.items();
        let Some(t) = items.get(i) else {
            return iced::widget::Space::new().width(Fill).into();
        };
        let pos = self.queue.position();
        let is_current = Some(i) == pos;
        let menu_id = t.id.clone();
        let hovered = self.hovered_queue == Some(i);
        let actions: iced::Element<'_, Message> =
            mouse_area(self.queue_row_end(t, hovered, Message::RemoveQueueAt(i)))
                .on_enter(Message::RemoveHover(Some(i)))
                .on_exit(Message::RemoveExit(i))
                .into();
        let row_content = row![
            container(self.thumb(t)).padding(2),
            container(Self::track_text(
                &t.title,
                &t.artist,
                12,
                if is_current { tk().accent } else { tk().text },
                self.is_explicit(t)
            ))
            .padding(1)
            .width(Fill),
            actions,
        ]
        .spacing(6)
        .align_y(iced::alignment::Vertical::Center)
        .padding(6);
        // Fixed height: the title may wrap to two lines, anything more
        // clips instead of stretching the row. Padding budget matters:
        // a 2-line title + artist is 45.75px, so the row (6) + text
        // cell (1) padding must leave 48px inside the 60px row.
        let lifted: iced::Element<'_, Message> = container(row_content)
            .style(row_bg(hovered))
            .width(Fill)
            .height(iced::Length::Fixed(QUEUE_ROW_H))
            .clip(true)
            .align_y(iced::alignment::Vertical::Center)
            .into();
        // One press path for the whole row: plain visuals let the press
        // reach this area from text, art, or gaps (only the remove
        // and `⋮` buttons own theirs). A clean press/release plays the row
        // via the DragEnd snapshot; a move to a slot reorders instead.
        // The whole row is clickable, so it votes the pointing hand
        // (inner content votes None, the remove × votes Pointer itself).
        mouse_area(lifted)
            .interaction(iced::mouse::Interaction::Pointer)
            .on_press(Message::DragStart(i))
            .on_right_press(Message::OpenContext(menu_id))
            .on_enter(Message::PanelHover(i))
            .on_exit(Message::QueueExit(i))
            .into()
    }

    /// Main area with the floating side panels stacked above the slot
    /// row (Medium hover expand, Narrow drawers). The layers cover only
    /// the main area, so the player bar below stays usable. A floating
    /// panel swallows the pointer over its own bounds (never leaking
    /// hover or clicks to the rows underneath); a Narrow drawer also
    /// dims the content behind a scrim that closes it on click.
    pub(crate) fn with_panel_overlays<'a>(
        &'a self,
        row_layer: iced::Element<'a, Message>,
    ) -> iced::Element<'a, Message> {
        use iced::widget::{container, mouse_area, row, Space, Stack};
        use iced::Fill;
        let left = self.sidebar_overlay_w();
        let right = self.right_overlay_w();
        // Always a Stack with the row first, even with nothing floating:
        // switching Row <-> Stack here would rebuild the center and reset
        // its scroll whenever a rail expands.
        let mut layers: Vec<iced::Element<'a, Message>> = vec![row_layer];
        // Scrim only behind an open Narrow drawer: without one it would
        // dim the window and swallow every click.
        if self.layout() == LayoutMode::Narrow && (left.is_some() || right.is_some()) {
            layers.push(
                mouse_area(
                    container(Space::new())
                        .width(Fill)
                        .height(Fill)
                        .style(drawer_scrim),
                )
                .on_press(Message::CloseDrawers)
                .on_right_press(Message::CloseDrawers)
                .interaction(iced::mouse::Interaction::Idle)
                .into(),
            );
        }
        let float = |panel: iced::Element<'a, Message>| -> iced::Element<'a, Message> {
            mouse_area(container(panel).style(floating_panel_bg).height(Fill))
                .interaction(iced::mouse::Interaction::Idle)
                .into()
        };
        let swapped = self.library_right();
        let at_side = |panel: iced::Element<'a, Message>, on_right: bool| {
            let row: iced::Element<'a, Message> = if on_right {
                row![Space::new().width(Fill), float(panel)]
                    .height(Fill)
                    .into()
            } else {
                row![float(panel), Space::new().width(Fill)]
                    .height(Fill)
                    .into()
            };
            row
        };
        if let Some(w) = left {
            layers.push(at_side(self.sidebar_view_at(w), swapped));
        }
        if let Some(w) = right {
            layers.push(at_side(self.right_panel_view_at(w), !swapped));
        }
        Stack::with_children(layers).width(Fill).height(Fill).into()
    }

    /// Floating held row while live-dragging (YouTube-style): the dragged
    /// song as art + text on the elevated card, gliding per-pixel at the
    /// cursor (Space-offset idiom shared with the context menu, grab offset
    /// preserved from the press so it never jumps on grab). No handlers
    /// anywhere inside, so row-half hovers and release-anywhere still land on
    /// the list underneath. Sits right above the base (modal layers cover
    /// it) and hides whenever a menu or the suggest popup is open.
    pub(crate) fn drag_ghost_layer(&self) -> Option<iced::Element<'_, Message>> {
        use iced::widget::{column, container, row, text};
        use iced::Fill;
        if self.context_menu.is_some()
            || self.pl_menu.is_some()
            || self.coll_menu.is_some()
            || self.sort_menu.is_some()
            || self.show_suggest
        {
            return None;
        }
        // Only one drag is ever live; the queue panel survives navigation
        // while playlist drags are scoped to one list.
        let (ghost, gx, gy): (iced::Element<'_, Message>, f32, f32) =
            if let Some(drag) = self.drag.filter(|d| d.live) {
                let t = if drag.auto {
                    self.autoplay.get(drag.from)?.clone()
                } else {
                    self.queue.items().get(drag.from)?.clone()
                };
                let ww = self.window.map(|s| s.width).unwrap_or(1280.0);
                let press_x = self.press_snap.as_ref().and_then(|s| s.pos.map(|p| p.x));
                // A drag from Now Playing's Up next rides that list (its
                // rows are `np_tab_col_w` wide, centered in the scroll
                // area or at its left with two columns), else the queue
                // panel.
                let (gw, left) = match self.np_drag_list() {
                    Some(view) => {
                        let w = self.np_tab_col_w().min(view.bounds.width);
                        let spare = if self.np_tab_wide() {
                            0.0
                        } else {
                            (view.bounds.width - w) / 2.0
                        };
                        (w, view.bounds.x + spare)
                    }
                    None => (
                        (self.right_w - 20.0).clamp(160.0, 600.0),
                        ww - self.right_w + 10.0,
                    ),
                };
                let (gx, gy) =
                    drag_ghost_pos(self.cursor, self.window, gw, QUEUE_ROW_H, press_x, left)?;
                let ghost: iced::Element<'_, Message> = container(
                    row![
                        self.thumb(&t),
                        Self::track_text(&t.title, &t.artist, 12, tk().text, self.is_explicit(&t)),
                    ]
                    .spacing(6)
                    .align_y(iced::alignment::Vertical::Center)
                    .padding(6),
                )
                .style(card_bg)
                .width(iced::Length::Fixed(gw))
                .height(iced::Length::Fixed(QUEUE_ROW_H))
                .clip(true)
                .align_y(iced::alignment::Vertical::Center)
                .into();
                (ghost, gx, gy)
            } else {
                let drag = self.pl_drag.filter(|d| d.live)?;
                let pid = self.pl_drag_id.clone()?;
                let p = self.find_playlist(&pid)?;
                let ordered = self.playlist_ordered_tracks(&p);
                let t = ordered.get(drag.from)?.clone();
                let gw = (self.center_width() - 32.0).clamp(240.0, 760.0);
                let press_x = self.pl_press_snap.as_ref().and_then(|s| s.pos.map(|p| p.x));
                let slot = self.left_slot_w();
                let left = window_pad_x() / 2.0 + slot + if slot > 0.0 { panel_gap() } else { 0.0 };
                let (gx, gy) = drag_ghost_pos(
                    self.cursor,
                    self.window,
                    gw,
                    TRACK_ROW_H,
                    press_x,
                    left + 8.0,
                )?;
                let ghost: iced::Element<'_, Message> = container(
                    row![
                        container(self.thumb(&t)).padding(2),
                        container(Self::track_text_single(
                            &t.title,
                            &t.artist,
                            14,
                            tk().text,
                            self.is_explicit(&t),
                            None
                        ))
                        .padding(4)
                        .width(Fill),
                        text(fmt_len(self.track_secs(&t)))
                            .size(12)
                            .color(tk().text_muted),
                    ]
                    .spacing(8)
                    .align_y(iced::alignment::Vertical::Center)
                    .padding(8),
                )
                .style(card_bg)
                .width(iced::Length::Fixed(gw))
                .height(iced::Length::Fixed(TRACK_ROW_H))
                .clip(true)
                .align_y(iced::alignment::Vertical::Center)
                .into();
                (ghost, gx, gy)
            };
        Some(
            container(column![
                iced::widget::Space::new().height(iced::Length::Fixed(gy)),
                row![
                    iced::widget::Space::new().width(iced::Length::Fixed(gx)),
                    ghost,
                ],
            ])
            .width(Fill)
            .height(Fill)
            .into(),
        )
    }

    /// Queue panel drawn at width `w` (thumbnail rail below 140px).
    /// The Narrow drawer draws the full panel at its final width and
    /// reveals it through a clip, like the library drawer.
    pub(crate) fn right_panel_view_at(&self, w: f32) -> iced::Element<'_, Message> {
        let mode = self.layout();
        if mode == LayoutMode::Narrow {
            return iced::widget::container(self.right_panel_inner(self.right_full_w()))
                .width(iced::Length::Fixed(w))
                .height(iced::Fill)
                .clip(true)
                .into();
        }
        self.right_panel_inner(w)
    }

    fn right_panel_inner(&self, w: f32) -> iced::Element<'_, Message> {
        use iced::widget::{button, column, container, mouse_area, row, scrollable, text};
        use iced::Fill;
        let current = self.queue.current().cloned();
        let now: iced::Element<'_, Message> = match &current {
            Some(t) => column![
                text(self.language.now_playing())
                    .size(13)
                    .color(tk().text_muted),
                row![
                    self.thumb(t),
                    column![
                        text(t.title.clone()).size(15),
                        text(t.artist.clone()).size(12).color(tk().text_muted),
                    ]
                    .spacing(2)
                    .width(Fill),
                ]
                .spacing(8)
                .align_y(iced::alignment::Vertical::Center),
            ]
            .spacing(4)
            .into(),
            None => column![
                text(self.language.now_playing())
                    .size(13)
                    .color(tk().text_muted),
                text(self.language.nothing_queued())
                    .size(14)
                    .color(tk().text_muted),
            ]
            .spacing(4)
            .into(),
        };
        // Live-drag YouTube-style list: the origin row is held by the
        // floating ghost, so the list shows every other row plus one
        // full-row gap at the commit target (siblings shift to make room).
        // Armed-but-unmoved presses render the rest layout, so clicks never
        // shift rows. At rest rows render plain with dividers.
        // The gap a held autoplay song opens here gives back the
        // autoplay row it leaves (both lists draw a hairline per row),
        // so nothing below moves.
        let upcoming = self.drag_list_rows(DragList::Queue, QUEUE_ROW_H, TRACK_ROW_H, |k| {
            self.queue_row(k)
        });
        // Single panel (Recent moved to the History page): a plain
        // heading where the tab row used to be, same height.
        let queue_title = container(btn_text(self.language.queue_tab(), 12)).padding(8);
        // Autoplay rows: the whole row is the press target of the drag
        // (`GlobalPress` arms from the hovered row): a clean click plays
        // it, a drag reorders autoplay or drops it into the queue. The
        // remove button keeps its own press.
        let auto_row = |i: usize| -> iced::Element<'_, Message> {
            let Some(t) = self.autoplay.get(i) else {
                return iced::widget::Space::new().into();
            };
            let menu_id = t.id.clone();
            let hovered = self.hovered_auto == Some(i) && !self.dragging();
            let actions: iced::Element<'_, Message> =
                mouse_area(self.queue_row_end(t, hovered, Message::RemoveAutoplay(i)))
                    .on_enter(Message::AutoActionsHover(Some(i)))
                    .on_exit(Message::AutoActionsHover(None))
                    .into();
            {
                mouse_area(
                    container(
                        row![
                            self.thumb(t),
                            container(Self::track_text_single(
                                &t.title,
                                &t.artist,
                                12,
                                tk().text,
                                self.is_explicit(t),
                                None
                            ))
                            .padding(4)
                            .width(Fill),
                            actions,
                        ]
                        .spacing(6)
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
                .on_right_press(Message::OpenContext(menu_id))
                .on_enter(Message::AutoHover(Some(i)))
                .on_exit(Message::AutoExit(i))
                .into()
            }
        };
        // The gap a held queue song opens here gives back its queue
        // row, so nothing below moves.
        // Titles end in "…" within the panel: its 12px text fits a bit
        // more than the budget's 14px.
        let auto_room = (w - AUTO_ROW_CHROME).max(0.0) * 1.1;
        let auto_mini = with_row_title_budget(auto_room + ROW_TITLE_CHROME, || {
            self.drag_list_rows(DragList::Autoplay, TRACK_ROW_H, QUEUE_ROW_H, auto_row)
        });
        // A loading mix shows placeholder rows where its songs will land.
        let auto_mini = if self.mix_loading() {
            self.skeleton_rows(MIX_SKELETON_ROWS, SkelRow::PANEL)
        } else {
            auto_mini
        };
        let auto_block: iced::Element<'_, Message> = if auto_mini.is_empty() {
            text("").size(1).into()
        } else {
            column![
                text(self.language.autoplay())
                    .size(13)
                    .color(tk().text_muted),
                column(with_dividers(auto_mini)).spacing(0),
            ]
            .spacing(2)
            .into()
        };
        // "Playing from" context (mix, playlist, album, song radio...),
        // YouTube Music style:
        // small muted caption over the source name, above Up next.
        let playing_from: Option<iced::Element<'_, Message>> = self
            .playing_from
            .as_deref()
            .filter(|_| !self.queue.is_empty())
            .map(|ctx| {
                column![
                    text(self.language.playing_from())
                        .size(11)
                        .color(tk().text_muted),
                    // Up to two lines; a longer label ends in "…"
                    // (fitted to the real width at layout time).
                    iced::widget::responsive(move |size| {
                        text(fit_lines(ctx, size.width, 14.0, 2))
                            .size(14)
                            .color(tk().text)
                            .wrapping(iced::widget::text::Wrapping::WordOrGlyph)
                            .into()
                    })
                    .height(iced::Length::Shrink),
                ]
                .spacing(2)
                .width(Fill)
                .clip(true)
                .into()
            });
        let list: iced::Element<'_, Message> = {
            let mut parts: Vec<iced::Element<'_, Message>> = Vec::new();
            parts.extend(playing_from);
            parts.push(
                row![
                    text(self.language.up_next())
                        .size(13)
                        .color(tk().text_muted)
                        .width(Fill),
                    self.queue_saveable().then(|| self.save_queue_button()),
                    button(pill_label(
                        self.language.clear_queue(self.clearable_queue_len())
                    ))
                    .style(quiet_button)
                    .on_press(Message::QueueClear)
                    .padding([12, 16])
                    .height(iced::Length::Fixed(PILL_H)),
                ]
                .spacing(8)
                .align_y(iced::alignment::Vertical::Center)
                .into(),
            );
            parts.push(
                scrollable(
                    column![
                        // Dividers during drags too: the gap takes the
                        // held row's place, so the list keeps its height.
                        column(with_dividers(upcoming)).spacing(0),
                        auto_block,
                    ]
                    // Full width: the floating scrollbar hides at rest.
                    .spacing(2),
                )
                .direction(iced::widget::scrollable::Direction::Vertical(slim_bar()))
                .style(move |t, s| slim_scroll_alpha(t, s, self.scroll_opacity("queue")))
                .on_scroll(|v| Message::ScrolledView("queue", ScrollView::from_viewport(v)))
                .id(iced::widget::Id::new(QUEUE_SCROLL_ID))
                .height(Fill)
                .into(),
            );
            column(parts).spacing(4).into()
        };
        let pin_btn: iced::Element<'_, Message> = match self.layout() {
            LayoutMode::Narrow => button(btn_icon("x", 16.0, tk().text_muted))
                .style(icon_hover)
                .on_press(Message::CloseDrawers)
                .padding(6)
                .into(),
            LayoutMode::Medium => container(icon("list-music", 16.0, tk().text_muted))
                .padding(6)
                .into(),
            _ => button(btn_icon(
                if self.library_right() {
                    "panel-left"
                } else {
                    "panel-right"
                },
                16.0,
                if self.right_pinned {
                    tk().text
                } else {
                    tk().text_muted
                },
            ))
            .style(icon_hover)
            .on_press(Message::ToggleRightPin)
            .padding(6)
            .into(),
        };
        if w < QUEUE_RAIL_CUTOFF_W && self.layout() != LayoutMode::Narrow {
            // Collapsed rail fills the available height: a queue window
            // anchored on the live song plus autoplay with what is left.
            // Same jump targets as the expanded rows.
            let total = self.collapsed_rail_capacity();
            let n = self.queue.items().len();
            let m = self.autoplay.len();
            let pos = self.queue.position();
            let (q_start, q_end) = collapsed_rail_window(pos, n, total);
            let q_shown = q_end.saturating_sub(q_start);
            let auto_shown = m.min(total.saturating_sub(q_shown));
            let mut rail: Vec<iced::Element<'_, Message>> = Vec::new();
            for idx in q_start..q_end {
                let Some(t) = self.queue.items().get(idx) else {
                    continue;
                };
                let is_current = pos == Some(idx);
                let btn: iced::Element<'_, Message> =
                    row_button(self.thumb_sized(t, RAIL_THUMB_PX))
                        .style(hover_row)
                        .on_press(Message::QueueJump(idx))
                        .padding(2)
                        .into();
                rail.push(
                    container(btn)
                        .style(rail_thumb_bg(is_current))
                        .padding(1)
                        .into(),
                );
            }
            if q_shown > 0 && auto_shown > 0 {
                rail.push(
                    container(
                        iced::widget::Space::new()
                            .height(iced::Length::Fixed(1.0))
                            .width(Fill),
                    )
                    .style(card_bg)
                    .padding(0)
                    .into(),
                );
            }
            for (i, t) in self.autoplay.iter().enumerate().take(auto_shown) {
                let btn: iced::Element<'_, Message> =
                    row_button(self.thumb_sized(t, RAIL_THUMB_PX))
                        .style(hover_row)
                        .on_press(Message::PlayAutoplay(i))
                        .padding(2)
                        .into();
                rail.push(container(btn).style(rail_thumb_bg(false)).padding(1).into());
            }
            return container(
                column(rail)
                    .spacing(6)
                    .align_x(iced::alignment::Horizontal::Center),
            )
            .style(sidebar_bg)
            .padding(8)
            .width(iced::Length::Fixed(w))
            .height(Fill)
            .into();
        }
        let header = row![
            pin_btn,
            queue_title,
            iced::widget::Space::new().width(Fill),
            self.autoplay_toggle(),
        ]
        .spacing(4)
        .align_y(iced::alignment::Vertical::Center);
        container(column![header, now, list,].spacing(8))
            .style(sidebar_bg)
            .padding(12)
            .width(iced::Length::Fixed(w))
            .height(Fill)
            .into()
    }

    /// Mute toggle beside the volume slider: speaker glyph, crossed
    /// when muted. Level untouched, so unmuting restores exactly.
    pub(crate) fn mute_button(&self) -> iced::Element<'_, Message> {
        use iced::widget::button;
        button(ctrl_box(btn_icon(
            if self.muted { "volume-x" } else { "volume" },
            14.0,
            tk().text_muted,
        )))
        .style(icon_hover)
        .on_press(Message::ToggleMute)
        .padding(6)
        .into()
    }

    /// Player bar volume: one button (the level's icon) that floats a
    /// vertical slider card above the bar on hover or press, closing
    /// once the cursor leaves both (`volume_popup`). A click on the
    /// button mutes / unmutes; the card holds the level (0 while muted,
    /// the slider keeps the level) and the slider; the wheel over
    /// either steps the volume. One button wide at every window width, so the
    /// bar never squeezes a slider (or the title) to nothing.
    pub(crate) fn volume_button(&self, pad: u16) -> iced::Element<'_, Message> {
        use iced::widget::{button, column, container, text, vertical_slider};
        let level = if self.muted { 0.0 } else { self.volume };
        let face = button(ctrl_box(btn_icon(
            if self.muted || self.volume <= 0.0 {
                "volume-x"
            } else {
                "volume"
            },
            14.0,
            tk().text_muted,
        )))
        .style(icon_hover)
        .on_press(Message::ToggleMute)
        .padding(pad);
        let card = container(
            column![
                text(format!("{}", (level * 100.0).round() as i32))
                    .size(12)
                    .color(tk().text_muted),
                crate::pointing_slider::pointing(
                    vertical_slider(0.0..=1.0, self.volume, Message::SetVolume)
                        .step(0.01_f32)
                        .style(themed_slider)
                        .height(VOLUME_POPUP_SLIDER_H),
                ),
            ]
            .spacing(8)
            .align_x(iced::alignment::Horizontal::Center),
        )
        .style(raised_menu_bg)
        // One width for every level: sized for the widest reading
        // ("100" in the UI font), so 89 -> 100 never widens the card.
        .width(volume_card_width())
        .align_x(iced::alignment::Horizontal::Center)
        .padding(iced::Padding::from([10, 6]));
        let volume = self.volume;
        crate::volume_popup::volume_popup(face, card)
            .on_wheel(move |d| Message::SetVolume((volume + d).clamp(0.0, 1.0)))
            .on_toggle(Message::VolumePopupOpen)
            .start_open(crate::volume_popup::snapshot_open())
            .into()
    }

    /// Mute button + volume slider, right-aligned in whatever width the
    /// parent row leaves, the slider capped at `slider_w`. The cap lives
    /// on an inner container laid out with loose limits: iced hands a
    /// `Fill` row child min = max = the leftover space, and
    /// `Limits::max_width` never drops below that min, so a cap set
    /// directly on the row child is silently ignored.
    pub(crate) fn volume_group(
        &self,
        slider_w: f32,
        spacing: f32,
        tip: bool,
    ) -> iced::Element<'_, Message> {
        use iced::widget::{container, row, text, tooltip};
        use iced::Fill;
        let slider = pointing_slider(0.0..=1.0, self.volume, Message::SetVolume)
            .step(0.01_f32)
            .style(themed_slider)
            .width(Fill);
        let slider: iced::Element<'_, Message> = if tip {
            tooltip(
                slider,
                text(if self.muted {
                    self.language.volume_muted(self.volume * 100.0)
                } else {
                    self.language.volume(self.volume * 100.0)
                })
                .size(12),
                tooltip::Position::Top,
            )
            .gap(8)
            .into()
        } else {
            slider.into()
        };
        container(
            container(
                row![self.mute_button(), slider]
                    .spacing(spacing)
                    .align_y(iced::alignment::Vertical::Center),
            )
            .width(Fill)
            .max_width(MUTE_BUTTON_W + spacing + slider_w),
        )
        .width(Fill)
        .align_x(iced::alignment::Horizontal::Right)
        .into()
    }

    /// Cast button, or nothing in builds without casting.
    fn cast_slot(&self) -> iced::Element<'_, Message> {
        #[cfg(feature = "cast")]
        {
            self.cast_button()
        }
        #[cfg(not(feature = "cast"))]
        {
            iced::widget::Space::new().width(0).height(0).into()
        }
    }

    /// Play button glyph: the spinning loader while a song loads (the
    /// title keeps the song's name), else play or pause. Shared by the
    /// player bar and the mini player.
    pub(crate) fn play_glyph(
        &self,
        size: f32,
        color: iced::Color,
    ) -> iced::Element<'static, Message> {
        if self.loading_track.is_some() || self.pending_plays() {
            Self::spinner_frame(self.spin_frame, size, color)
        } else {
            btn_icon(if self.paused { "play" } else { "pause" }, size, color)
        }
    }

    /// The player bar. A press on its blank space (anything no control
    /// claims: background, gaps, title, art) toggles Now Playing, as on
    /// YouTube Music; buttons, sliders and the seek bar capture their
    /// own presses first, so they never reach it. The blank space keeps
    /// the normal arrow cursor on purpose (only real controls point).
    pub(crate) fn player_view(&self) -> iced::Element<'_, Message> {
        let bar = self.player_bar();
        if self.queue.current().is_none() {
            return bar;
        }
        iced::widget::mouse_area(bar)
            .on_press(Message::ToggleDrawer)
            .into()
    }

    fn player_bar(&self) -> iced::Element<'_, Message> {
        use iced::widget::{button, column, container, mouse_area, row, text, text::Wrapping};
        use iced::Fill;
        let ww = self.window.map(|s| s.width).unwrap_or(1280.0);
        let mode = player_layout_mode(ww);
        let current = self.queue.current().cloned();
        let title: String = current
            .as_ref()
            .map(|t| t.title.clone())
            .unwrap_or_default();
        let artist: String = current
            .as_ref()
            .map(|t| t.artist.clone())
            .unwrap_or_default();
        let duration = self.audio_duration();
        let slider_max = duration.max(1.0);
        let shown_pos = self
            .seek_drag
            .map(f64::from)
            .unwrap_or(self.position_secs)
            .clamp(0.0, slider_max);
        // Compact mode tightens everything but keeps every control.
        let tight = mode == PlayerLayout::Compact;
        let art_size = if tight { 32.0 } else { 40.0 };
        let title_size: f32 = if tight { 13.0 } else { 14.0 };
        // Tight bars give the title a bit more than the transport (whose
        // buttons still fit), and the right group only its buttons.
        let (left_part, center_part) = if tight { (5, 4) } else { (2, 3) };
        let transport_gap = if tight { 4.0 } else { 6.0 };
        let pad_side = if tight { 6 } else { 8 };
        let pad_play = if tight { 8 } else { 10 };
        let main_gap = if tight { 8.0 } else { 12.0 };
        let like_button: iced::Element<'_, Message> = match &current {
            Some(t) => {
                let heart_color = if self.liked.contains(&t.id) {
                    tk().accent
                } else {
                    tk().text_muted
                };
                let heart = button(ctrl_box(heart_icon(
                    self.liked.contains(&t.id),
                    15.0,
                    heart_color,
                )))
                .style(icon_hover)
                .on_press(Message::Like(t.id.clone()))
                .padding(6);
                with_bar_more(self.key_hint(heart, KeyAction::Like), &t.id)
            }
            None => text("").size(1).into(),
        };
        let shuffle_button: iced::Element<'_, Message> = if self.queue.shuffle {
            button(ctrl_box(btn_icon("shuffle", 14.0, tk().on_accent)))
                .style(accent_button)
                .on_press(Message::ToggleShuffle)
                .padding(pad_side)
                .into()
        } else {
            button(ctrl_box(btn_icon("shuffle", 14.0, tk().text_muted)))
                .style(icon_hover)
                .on_press(Message::ToggleShuffle)
                .padding(pad_side)
                .into()
        };
        let repeat_icon = match self.queue.repeat {
            yutu_player::RepeatMode::Off => "repeat",
            yutu_player::RepeatMode::All => "repeat",
            yutu_player::RepeatMode::One => "repeat-1",
        };
        let repeat_active = !matches!(self.queue.repeat, yutu_player::RepeatMode::Off);
        // Stacked minimal player: every control survives, reflowed into
        // rows so nothing clips below 500px.
        if mode == PlayerLayout::Minimal {
            let info_art: iced::Element<'_, Message> = match &current {
                Some(t) => self.thumb_sized(t, 32.0),
                None => container(icon("music", 20.0, tk().text_muted))
                    .style(card_bg)
                    .padding(10)
                    .into(),
            };
            let info_like: iced::Element<'_, Message> = match &current {
                Some(t) => {
                    let heart_color = if self.liked.contains(&t.id) {
                        tk().accent
                    } else {
                        tk().text_muted
                    };
                    let heart = button(ctrl_box(heart_icon(
                        self.liked.contains(&t.id),
                        15.0,
                        heart_color,
                    )))
                    .style(icon_hover)
                    .on_press(Message::Like(t.id.clone()))
                    .padding(6);
                    with_bar_more(self.key_hint(heart, KeyAction::Like), &t.id)
                }
                None => text("").size(1).into(),
            };
            let drawer_btn: iced::Element<'_, Message> = if self.drawer_open {
                button(ctrl_box(btn_icon("mic-vocal", 14.0, tk().on_accent)))
                    .style(accent_button)
                    .on_press(Message::ToggleDrawer)
                    .padding(7)
                    .into()
            } else {
                button(ctrl_box(btn_icon("mic-vocal", 14.0, tk().text_muted)))
                    .style(icon_hover)
                    .on_press(Message::ToggleDrawer)
                    .padding(7)
                    .into()
            };
            // One line each for title and artist (ellipsized to the
            // room beside the art and the two buttons) keeps the bar short.
            let budget = (((ww - MINI_INFO_CHROME) / 7.0) as usize).clamp(12, 80);
            // The theme's player bar picks which controls show here too
            // (this stacked bar keeps its own order).
            use yutu_core::theme_style::BarItem;
            let bar = &self.active_theme().style.player_bar;
            fn keep_if<'a>(on: bool, el: iced::Element<'a, Message>) -> iced::Element<'a, Message> {
                if on {
                    el
                } else {
                    iced::widget::Space::new().into()
                }
            }
            let keep = |i: BarItem, el| keep_if(bar.has(i), el);
            let info = row![
                info_art,
                column![
                    text(truncate_title(&title, budget))
                        .size(13)
                        .width(Fill)
                        .wrapping(Wrapping::None),
                    text(truncate_title(&artist, budget))
                        .size(12)
                        .color(tk().text_muted)
                        .wrapping(Wrapping::None),
                ]
                .spacing(1)
                .width(Fill),
                keep(BarItem::Like, info_like),
                keep(BarItem::Cast, self.cast_slot()),
                keep(
                    BarItem::MiniPlayer,
                    self.key_hint(self.mini_player_button(), KeyAction::MiniPlayer)
                ),
                keep(BarItem::Lyrics, drawer_btn),
            ]
            .spacing(8)
            .align_y(iced::alignment::Vertical::Center);
            let transport = row![
                {
                    let shuffle_btn: iced::Element<'_, Message> = if self.queue.shuffle {
                        button(ctrl_box(btn_icon("shuffle", 14.0, tk().on_accent)))
                            .style(accent_button)
                            .on_press(Message::ToggleShuffle)
                            .padding(6)
                            .into()
                    } else {
                        button(ctrl_box(btn_icon("shuffle", 14.0, tk().text_muted)))
                            .style(icon_hover)
                            .on_press(Message::ToggleShuffle)
                            .padding(6)
                            .into()
                    };
                    keep(
                        BarItem::Shuffle,
                        self.key_hint(shuffle_btn, KeyAction::Shuffle),
                    )
                },
                keep(
                    BarItem::Prev,
                    self.key_hint(
                        button(ctrl_box(btn_icon("skip-back", 18.0, tk().text)))
                            .style(icon_hover)
                            .on_press(Message::Prev)
                            .padding(6),
                        KeyAction::Prev,
                    )
                ),
                self.key_hint(
                    button(ctrl_box(self.play_glyph(18.0, tk().on_play_button)))
                        .style(play_button_style)
                        .on_press(Message::TogglePause)
                        .padding(8),
                    KeyAction::PlayPause,
                ),
                keep(
                    BarItem::Next,
                    self.key_hint(
                        button(ctrl_box(btn_icon("skip-forward", 18.0, tk().text)))
                            .style(icon_hover)
                            .on_press(Message::Next)
                            .padding(6),
                        KeyAction::Next,
                    )
                ),
                keep(
                    BarItem::Repeat,
                    self.key_hint(
                        repeat_button(repeat_icon, repeat_active, 6),
                        KeyAction::Repeat,
                    )
                ),
            ]
            .spacing(4)
            .align_y(iced::alignment::Vertical::Center);
            // Transport on the left, the volume button on the right.
            let volume: iced::Element<'_, Message> = if bar.has(BarItem::Volume) {
                self.key_hint(self.volume_button(6), KeyAction::Mute)
            } else {
                iced::widget::Space::new().into()
            };
            let controls = row![transport, iced::widget::Space::new().width(Fill), volume]
                .spacing(6)
                .align_y(iced::alignment::Vertical::Center);
            let mut bar_col = iced::widget::Column::new().spacing(6);
            if let Some(status) = self.status_row() {
                bar_col = bar_col.push(status);
            }
            return container(
                bar_col
                    .push(info)
                    // Fixed side slots keep the seek bar centered on the
                    // same column as the bar above it.
                    .push(
                        row![
                            container(text(fmt_time(shown_pos)).size(11).color(tk().text_muted))
                                .width(iced::Length::Fixed(MINI_SIDE_W))
                                .align_x(iced::alignment::Horizontal::Center),
                            seek_bar::seek_bar(shown_pos as f32, slider_max as f32),
                            container(text(fmt_time(duration)).size(11).color(tk().text_muted))
                                .width(iced::Length::Fixed(MINI_SIDE_W))
                                .align_x(iced::alignment::Horizontal::Center),
                        ]
                        .spacing(6)
                        .align_y(iced::alignment::Vertical::Center),
                    )
                    .push(controls),
            )
            .style(player_bg)
            .padding(10)
            .into();
        }
        let mut bar_col = iced::widget::Column::new().spacing(4);
        if let Some(status) = self.status_row() {
            bar_col = bar_col.push(status);
        }
        // The theme's three groups (`[player_bar]`; the default is the
        // classic art + title + like / transport / volume + mini +
        // lyrics). Every control is one the app already has.
        use yutu_core::theme_style::BarItem;
        let bar = &self.active_theme().style.player_bar;
        // A theme's groups fit their share of the bar: past it, the
        // last controls drop (never play, the art or the title), so a
        // busy bar never clips on a small window. The default bar keeps
        // its own tuned squeeze instead.
        let portions = (left_part + center_part + 2) as f32;
        let inner = (ww - window_pad_x() - 20.0 - 2.0 * main_gap).max(0.0);
        let button_w = 44.0;
        let est = |i: BarItem| match i {
            BarItem::Art => art_size + 8.0,
            BarItem::Title => 90.0,
            _ => button_w,
        };
        let themed = *bar != yutu_core::theme_style::PlayerBar::default();
        let fit = |items: &[BarItem], share: f32| -> Vec<BarItem> {
            let mut kept = items.to_vec();
            if !themed {
                return kept;
            }
            let budget = inner * share / portions;
            while kept.iter().map(|i| est(*i)).sum::<f32>() > budget {
                let Some(at) = kept
                    .iter()
                    .rposition(|i| !matches!(i, BarItem::Play | BarItem::Art | BarItem::Title))
                else {
                    break;
                };
                kept.remove(at);
            }
            kept
        };
        let kept_left = fit(&bar.left, left_part as f32);
        let kept_center = fit(&bar.center, center_part as f32);
        let kept_right = fit(&bar.right, 2.0);
        // The right group never shrinks below its buttons: past its share
        // it takes its natural width and the other two split the rest.
        let right_natural = kept_right
            .iter()
            .map(|i| bar_item_width(*i, art_size))
            .sum::<f32>()
            + 8.0 * kept_right.len().saturating_sub(1) as f32;
        let right_share = inner * 2.0 / portions;
        let right_fixed = tight || right_natural > right_share;
        let left_w = if right_fixed {
            (inner - right_natural).max(0.0) * left_part as f32 / (left_part + center_part) as f32
        } else {
            inner * left_part as f32 / portions
        };
        // The title and artist get one line each, cut with "…" to the
        // room the other left items leave (never wrapped into a tower).
        let left_others: Vec<BarItem> = kept_left
            .iter()
            .copied()
            .filter(|i| *i != BarItem::Title)
            .collect();
        let title_w = (left_w
            - left_others
                .iter()
                .map(|i| bar_item_width(*i, art_size))
                .sum::<f32>()
            - 8.0 * left_others.len() as f32
            - 4.0)
            .max(24.0);
        let mut like_slot = Some(like_button);
        let mut shuffle_slot = Some(shuffle_button);
        let mut item = |it: BarItem| -> Option<iced::Element<'_, Message>> {
            let el: iced::Element<'_, Message> = match it {
                BarItem::Art => match &current {
                    Some(t) => self.thumb_sized(t, art_size),
                    None => container(icon("music", 20.0, tk().text_muted))
                        .style(card_bg)
                        .padding(10)
                        .into(),
                },
                BarItem::Title => {
                    let artist_line =
                        fit_lines_font(&artist, title_w, 12.0, 1, crate::fonts::medium_font());
                    let artist_el: iced::Element<'_, Message> = match &current {
                        Some(t) => button(
                            btn_text(artist_line, 12)
                                .color(tk().text_muted)
                                .wrapping(Wrapping::None),
                        )
                        .style(row_click)
                        .on_press(Message::OpenTrackArtist(t.id.clone()))
                        .padding(0)
                        .into(),
                        None => text(artist_line)
                            .size(12)
                            .color(tk().text_muted)
                            .wrapping(Wrapping::None)
                            .into(),
                    };
                    column![
                        text(fit_lines(&title, title_w, title_size, 1))
                            .size(title_size)
                            .width(Fill)
                            .wrapping(Wrapping::None),
                        artist_el,
                    ]
                    .spacing(1)
                    .width(Fill)
                    .into()
                }
                BarItem::Like => like_slot.take()?,
                BarItem::Shuffle => shuffle_slot.take()?,
                BarItem::Prev => button(ctrl_box(btn_icon("skip-back", 18.0, tk().text)))
                    .style(icon_hover)
                    .on_press(Message::Prev)
                    .padding(pad_side)
                    .into(),
                BarItem::Play => button(ctrl_box(self.play_glyph(18.0, tk().on_play_button)))
                    .style(play_button_style)
                    .on_press(Message::TogglePause)
                    .padding(pad_play)
                    .into(),
                BarItem::Next => button(ctrl_box(btn_icon("skip-forward", 18.0, tk().text)))
                    .style(icon_hover)
                    .on_press(Message::Next)
                    .padding(pad_side)
                    .into(),
                BarItem::Repeat => repeat_button(repeat_icon, repeat_active, pad_side),
                BarItem::Stop => button(ctrl_box(btn_icon("square", 15.0, tk().text)))
                    .style(icon_hover)
                    .on_press(Message::Stop)
                    .padding(pad_side)
                    .into(),
                BarItem::Volume => self.volume_button(7),
                // Builds without casting have no button to show.
                #[cfg(feature = "cast")]
                BarItem::Cast => self.cast_button(),
                #[cfg(not(feature = "cast"))]
                BarItem::Cast => return None,
                BarItem::MiniPlayer => self.mini_player_button(),
                BarItem::Lyrics => {
                    let (color, style): (_, fn(&iced::Theme, button::Status) -> button::Style) =
                        if self.drawer_open {
                            (tk().on_accent, accent_button)
                        } else {
                            (tk().text_muted, icon_hover)
                        };
                    button(ctrl_box(btn_icon("mic-vocal", 14.0, color)))
                        .style(style)
                        .on_press(Message::ToggleDrawer)
                        .padding(7)
                        .into()
                }
                BarItem::Queue => {
                    // Overlay modes open the queue drawer; push modes pin
                    // the panel (a hover latch would close at once).
                    let open = if self.layout().panels_overlay() {
                        self.right_latched
                    } else {
                        self.right_pinned
                    };
                    let (color, style): (_, fn(&iced::Theme, button::Status) -> button::Style) =
                        if open {
                            (tk().on_accent, accent_button)
                        } else {
                            (tk().text_muted, icon_hover)
                        };
                    button(ctrl_box(btn_icon("queue", 14.0, color)))
                        .style(style)
                        .on_press(if self.layout().panels_overlay() {
                            Message::ToggleQueueDrawer
                        } else {
                            Message::ToggleRightPin
                        })
                        .padding(7)
                        .into()
                }
                BarItem::Radio => {
                    let msg = current.as_ref().map(|t| Message::StartRadio(t.id.clone()));
                    let glyph = match msg.as_ref().and_then(|m| self.pending_look_for(m)) {
                        Some(look) => self.pending_glyph(look, 14.0, tk().text_muted),
                        None => btn_icon("radio", 14.0, tk().text_muted),
                    };
                    let mut b = button(ctrl_box(glyph)).style(icon_hover).padding(7);
                    if let Some(msg) = msg {
                        b = b.on_press(msg);
                    }
                    b.into()
                }
            };
            // Alt held: the shortcut's keycap on its control.
            let action = match it {
                BarItem::Shuffle => Some(KeyAction::Shuffle),
                BarItem::Prev => Some(KeyAction::Prev),
                BarItem::Play => Some(KeyAction::PlayPause),
                BarItem::Next => Some(KeyAction::Next),
                BarItem::Repeat => Some(KeyAction::Repeat),
                BarItem::Volume => Some(KeyAction::Mute),
                BarItem::MiniPlayer => Some(KeyAction::MiniPlayer),
                _ => None,
            };
            Some(match action {
                Some(a) => self.key_hint(el, a),
                None => el,
            })
        };
        let mut group = |items: &[BarItem]| -> Vec<iced::Element<'_, Message>> {
            items.iter().filter_map(|i| item(*i)).collect()
        };
        let left_items = group(&kept_left);
        let center_items = group(&kept_center);
        let right_items = group(&kept_right);
        let seek_row = || {
            row![
                text(fmt_time(shown_pos)).size(11).color(tk().text_muted),
                seek_bar::seek_bar(shown_pos as f32, slider_max as f32),
                text(fmt_time(duration)).size(11).color(tk().text_muted),
            ]
            .spacing(6)
            .align_y(iced::alignment::Vertical::Center)
        };
        // `seek = "top"`: one bar across the whole player, above the
        // groups (the center group then holds only its controls).
        let seek_on_top = bar.seek == yutu_core::theme_style::SeekPos::Top;
        if seek_on_top {
            bar_col = bar_col.push(seek_row());
        }
        let mut center_col = column![iced::widget::Row::with_children(center_items)
            .spacing(transport_gap)
            .align_y(iced::alignment::Vertical::Center)]
        .spacing(2)
        .align_x(iced::alignment::Horizontal::Center)
        .width(iced::Length::FillPortion(center_part));
        if !seek_on_top {
            center_col = center_col.push(seek_row());
        }
        let left_row = iced::widget::Row::with_children(left_items)
            .spacing(8)
            .align_y(iced::alignment::Vertical::Center);
        // Right-click on the song side opens the song menu.
        let song_side = bar.left.contains(&BarItem::Title) || bar.left.contains(&BarItem::Art);
        let left_boxed: iced::Element<'_, Message> = match &current {
            Some(t) if song_side => mouse_area(left_row)
                .on_right_press(Message::OpenContext(t.id.clone()))
                .into(),
            _ => left_row.into(),
        };
        container(
            bar_col.push(
                row![
                    container(left_boxed).width(iced::Length::FillPortion(left_part)),
                    center_col,
                    // Right-aligned group: its share of the bar, or its
                    // buttons' own width once the share is too small.
                    container(
                        iced::widget::Row::with_children(right_items)
                            .spacing(8)
                            .align_y(iced::alignment::Vertical::Center)
                    )
                    .align_x(iced::alignment::Horizontal::Right)
                    .width(if right_fixed {
                        iced::Length::Fixed(right_natural)
                    } else {
                        iced::Length::FillPortion(2)
                    }),
                ]
                .spacing(main_gap)
                .align_y(iced::alignment::Vertical::Center),
            ),
        )
        .style(player_bg)
        .padding(10)
        .into()
    }

    /// Highlighted verse index into the VISIBLE (non-empty) synced
    /// lines for `id`, or None without synced lyrics / before the
    /// first timestamp. Same filter + `line_at` call as
    /// [`lyrics_content`]: the follow geometry must agree with the
    /// highlight, so both read through here. Only the live track has
    /// a cursor: another song's lyrics (opened from a context menu)
    /// must never follow the playing song's clock.
    pub(crate) fn lyric_cursor_at(&self, id: &str) -> Option<usize> {
        if !self.lyrics_is_live(id) {
            return None;
        }
        let (_, cached) = self.lyrics_display_entry(id)?;
        // Instrumentals render a static label (no verses to follow),
        // even when stray synced lines exist.
        if cached.synced.is_empty() || cached.instrumental {
            return None;
        }
        // +1ms truncation guard, mirroring the view.
        let pos_ms = (self.position_secs * 1000.0 + 1.0) as u64;
        let visible: Vec<yutu_core::LyricLine> = cached
            .synced
            .iter()
            .filter(|l| !l.text.trim().is_empty())
            .cloned()
            .collect();
        yutu_core::line_at(&visible, pos_ms)
    }

    /// True when `id` is the track currently loaded in the player.
    pub(crate) fn lyrics_is_live(&self, id: &str) -> bool {
        self.queue.current().is_some_and(|t| t.id == id)
    }

    /// Height of one lyric row: its pre-broken lines (see
    /// [`Self::lyric_verse_lines`], the same for every distance) times
    /// the sized line height, plus button padding.
    /// `distance` = lines away from the current one (sizes follow
    /// [`crate::mini_player::verse_style`], default 1.3 line height).
    /// `romaji` = the romaji line under the verse (2px gap plus its own
    /// pre-broken lines at the smaller size).
    pub(crate) fn lyric_row_h(
        &self,
        text: &str,
        romaji: Option<&str>,
        distance: usize,
        col_w: f32,
    ) -> f32 {
        self.lyric_row_h_at(text, romaji, distance as f32, col_w)
    }

    /// [`Self::lyric_row_h`] at a continuous distance (mid-glide sizes).
    pub(crate) fn lyric_row_h_at(
        &self,
        text: &str,
        romaji: Option<&str>,
        distance: f32,
        col_w: f32,
    ) -> f32 {
        let (size, _, _) = crate::mini_player::verse_style(distance);
        let size = size * self.lyric_text_scale();
        let line_h = |size: f32| {
            iced::widget::text::LineHeight::default()
                .to_absolute(iced::Pixels(size))
                .0
        };
        let rows = |s: String| s.lines().count().max(1) as f32;
        let verse = rows(self.lyric_verse_lines(text, col_w)) * line_h(size);
        let roma = romaji.map_or(0.0, |r| {
            2.0 + rows(self.lyric_romaji_lines(r, col_w)) * line_h(romaji_size(size))
        });
        verse + roma + LYRIC_BTN_PAD
    }

    /// Text width of a lyric row in a column `col_w` wide, less the
    /// break slack.
    fn lyric_text_w(col_w: f32) -> f32 {
        (col_w - LYRIC_ROW_CHROME - VERSE_BREAK_SLACK).max(120.0)
    }

    /// Size of the current (largest) synced verse in the lyrics views.
    fn lyric_top_size(&self) -> f32 {
        crate::mini_player::verse_style(0.0).0 * self.lyric_text_scale()
    }

    /// Lyric text scale over the mini player sizes: the base view
    /// scale, grown with the Now Playing scale (slower than the art,
    /// so big windows get bigger verses without shouting).
    pub(crate) fn lyric_text_scale(&self) -> f32 {
        LYRICS_VIEW_SCALE
            * (1.0 + (self.np_scale() - 1.0) * NP_TEXT_GROWTH)
            * self.np_tabs.lyrics_scale()
    }

    /// A synced verse broken once at the current line's style (bold,
    /// largest size): drawn this way at every distance, so its words
    /// never hop between lines while it grows or shrinks.
    pub(crate) fn lyric_verse_lines(&self, text: &str, col_w: f32) -> String {
        verse_breaks(
            text,
            Self::lyric_text_w(col_w),
            self.lyric_top_size(),
            bold_font(),
        )
    }

    /// Romaji (and translation) counterpart of
    /// [`Self::lyric_verse_lines`]: each part of the note broken alone.
    pub(crate) fn lyric_romaji_lines(&self, romaji: &str, col_w: f32) -> String {
        crate::lyrics_translate::note_breaks(
            romaji,
            Self::lyric_text_w(col_w),
            romaji_size(self.lyric_top_size()),
            body_font(),
        )
    }

    /// Absolute drawer-scroll y that centers verse `at` (index into
    /// the visible lines): hero estimate, exact pitch walk over the
    /// cached rows (stanza gaps included, current row at its larger
    /// size), viewport centering, floored at zero. Takes the cursor
    /// instead of recomputing it (one clone per tick, not two).
    pub(crate) fn lyric_follow_y(&self, id: &str, at: usize) -> Option<f32> {
        self.lyric_center_y(id, at).map(|t| t.max(0.0))
    }

    /// Height of the drawer lyrics viewport: the scrollable's measured
    /// height (it shrinks under the sticky header and in short
    /// windows); before the first report, window minus header/player
    /// chrome (approximate: only shifts the anchor, never loses the
    /// verse).
    pub(crate) fn lyric_viewport_h(&self) -> f32 {
        self.drawer_view_h.unwrap_or_else(|| {
            let wh = self.window.map(|s| s.height).unwrap_or(800.0);
            (wh - LYRIC_VIEWPORT_PAD).max(120.0)
        })
    }

    /// Empty room under the Now Playing lyrics: enough for the last
    /// verse to scroll up to the follow anchor instead of parking at
    /// the bottom edge.
    pub(crate) fn lyric_tail_pad(&self) -> f32 {
        (self.lyric_viewport_h() * (1.0 - LYRIC_ANCHOR_FRAC)).max(40.0)
    }

    /// Empty room above the two-column Now Playing lyrics: enough for
    /// the first verse to scroll down to the follow anchor, like the
    /// tail pad does for the last one, so the opening verses never sit
    /// dimmed at the top edge. Depends on the viewport only (never on
    /// the current verse), so the list does not shift between verses.
    /// Zero in the one-column layout (the hero sits above the lyrics).
    pub(crate) fn lyric_head_pad(&self) -> f32 {
        if !self.np_two_col() {
            return 0.0;
        }
        let line_h = iced::widget::text::LineHeight::default()
            .to_absolute(iced::Pixels(self.lyric_top_size()))
            .0;
        (self.lyric_viewport_h() * LYRIC_ANCHOR_FRAC - (line_h + LYRIC_BTN_PAD) / 2.0).max(0.0)
    }

    /// Scroll content y where the first Now Playing lyric row starts.
    pub(crate) fn lyric_list_top(&self) -> f32 {
        if self.np_two_col() {
            self.lyric_head_pad()
        } else {
            LYRIC_HERO_H + LYRIC_LIST_GAP
        }
    }

    /// [`Self::lyric_follow_y`] before the floor at zero: differences
    /// between two verses stay exact near the top.
    pub(crate) fn lyric_center_y(&self, id: &str, at: usize) -> Option<f32> {
        let (_, cached) = self.lyrics_display_entry(id)?;
        if cached.synced.is_empty() || cached.instrumental {
            return None;
        }
        // Same width formula as the drawer lyrics column.
        let col_w = self.lyrics_col_w();
        let viewport = self.lyric_viewport_h();
        // Two-column Now Playing: the provider stepper sits above the
        // scroll (it never scrolls), so the lyrics start under the head
        // pad; one column: under the hero.
        let mut y = self.lyric_list_top();
        let mut vi = 0usize;
        let mut target = None;
        for l in &cached.synced {
            if l.text.trim().is_empty() {
                y += LYRIC_GAP_H + LYRIC_ROW_SPACING;
                continue;
            }
            let current = vi == at;
            let note = self.lyric_note(&l.text);
            let h = self.lyric_row_h(&l.text, note.as_deref(), vi.abs_diff(at), col_w);
            if current {
                target = Some(y + h / 2.0 - viewport * LYRIC_ANCHOR_FRAC);
            }
            y += h + LYRIC_ROW_SPACING;
            vi += 1;
        }
        target
    }

    /// Lyrics follow step (drawer only): on verse or track change with
    /// follow engaged, record the verse target (the Animate ticker
    /// glides there, see [`lyrics_glide_task`]). Snaps fire once per
    /// change, never per tick. Manual scrolls disengage (proximity
    /// re-engages); closed drawer and unsynced lyrics are no-ops.
    /// With animations off, snaps instantly instead of gliding.
    pub(crate) fn lyric_follow_task(&mut self) -> iced::Task<Message> {
        let Some(t) = self.queue.current() else {
            return iced::Task::none();
        };
        if !self.np_lyrics_open() {
            return iced::Task::none();
        }
        let id = t.id.clone();
        let Some(at) = self.lyric_cursor_at(&id) else {
            return iced::Task::none();
        };
        let changed_track = self
            .lyrics_follow_at
            .as_ref()
            .is_none_or(|(fid, _)| fid != &id);
        if changed_track {
            self.lyrics_follow = true;
        }
        if !self.lyrics_follow {
            // Proximity resume: the user scrolled back near the verse,
            // so follow picks up silently (already centered: no snap).
            // Never while parked at the very top of the one-column
            // layout: the user scrolled up to see the cover and title,
            // and early verses sit close enough to the top that
            // resuming would drag them back down (two columns keep the
            // cover beside the lyrics, so the top holds nothing).
            if let Some(y) = self
                .lyric_follow_y(&id, at)
                .map(|y| self.clamp_follow(y))
                .filter(|_| self.np_two_col() || self.drawer_scroll > LYRIC_TOP_HOLD_PX)
            {
                if (self.drawer_scroll - y).abs() <= LYRIC_RESUME_PX {
                    self.lyrics_follow = true;
                }
            }
            self.lyrics_follow_at = Some((id, at));
            return iced::Task::none();
        }
        // Every tick while following, measure the live row: the
        // estimate below is only a first guess (wrapping in narrow
        // columns and short viewports drift it), the probe corrects it.
        let probe = Self::lyric_probe_task(id.clone(), at);
        if !changed_track && self.lyrics_follow_at == Some((id.clone(), at)) {
            return probe;
        }
        let prev = self.lyrics_follow_at.replace((id.clone(), at));
        // Next verse of a settled follow: the measured target plus the
        // modeled distance between the two verses at their final sizes.
        // Lines are still resizing, so a measurement now would land
        // short and then creep (a bounce); the model's wrap error
        // cancels in the difference. Both ends stay unclamped: near the
        // top the settled target sits above zero's floor, and stepping
        // from the floored value overshot, then crept back (a bounce).
        let stepped = match (&prev, &self.lyrics_target_for) {
            (Some(p), Some(t)) if !changed_track && p == t && p.1.abs_diff(at) <= 3 => self
                .lyric_center_y(&id, p.1)
                .zip(self.lyric_center_y(&id, at))
                .map(|(a, b)| self.lyrics_target + b - a),
            _ => None,
        };
        let jump = match stepped.or_else(|| self.lyric_center_y(&id, at)) {
            Some(y) => {
                self.lyrics_target = y;
                self.lyrics_target_for = Some((id.clone(), at));
                if self.animations_enabled {
                    // The ticker glides there (smooth follow).
                    iced::Task::none()
                } else {
                    let y = self.clamp_follow(y);
                    self.record_lyrics_cmd(y);
                    Self::lyrics_scroll_task(y)
                }
            }
            None => iced::Task::none(),
        };
        iced::Task::batch([jump, probe])
    }

    /// Measure visible lyric row `at` in the drawer scrollable; the
    /// result arrives as [`Message::LyricRowMeasured`] (nothing when
    /// the row or the scrollable is not on screen).
    pub(crate) fn lyric_probe_task(track: String, at: usize) -> iced::Task<Message> {
        iced::advanced::widget::operate(LyricRowProbe {
            track,
            at,
            row_id: lyric_row_id(at),
            scroll_id: iced::widget::Id::new(LYRICS_SCROLL_ID),
            scroll: None,
            row: None,
        })
        .map(Message::LyricRowMeasured)
    }

    /// Measurement of the followed verse on the first frame after the
    /// lines finish resizing (see [`Self::verse_gliding`]): confirms
    /// the stepped target on the settled layout right away instead of
    /// at the next tick. None when the drawer is not following.
    pub(crate) fn lyric_glide_probe(&mut self) -> Option<iced::Task<Message>> {
        let resizing = self.verse_gliding();
        let settle = std::mem::replace(&mut self.lyric_probe_settle, resizing);
        if resizing || !settle || !self.drawer_open || !self.lyrics_follow {
            return None;
        }
        let (track, at) = self.lyrics_follow_at.clone()?;
        Some(Self::lyric_probe_task(track, at))
    }

    /// Apply a measured row: retarget the follow to its exact center
    /// while it is still the followed verse (stale probes and manual
    /// takeovers are ignored). Snaps directly with animations off.
    /// Ignored while lines resize after a verse change: that layout is
    /// mid-way, the stepped target already points at the settled one
    /// and a probe right after the resize confirms it.
    pub(crate) fn apply_lyric_row(&mut self, g: LyricRowGeom) -> iced::Task<Message> {
        if !self.drawer_open
            || !self.lyrics_follow
            || self.lyrics_follow_at.as_ref() != Some(&(g.track.clone(), g.at))
        {
            return iced::Task::none();
        }
        self.drawer_view_h = Some(g.view_h);
        if self.verse_gliding() {
            return iced::Task::none();
        }
        self.lyrics_target_for = Some((g.track.clone(), g.at));
        let y = g.raw_center_y();
        if (y - self.lyrics_target).abs() <= 1.0 {
            return iced::Task::none();
        }
        self.lyrics_target = y;
        if self.animations_enabled {
            iced::Task::none()
        } else {
            let y = self.clamp_follow(y);
            self.record_lyrics_cmd(y);
            Self::lyrics_scroll_task(y)
        }
    }

    /// Furthest the drawer lyrics can scroll (content minus viewport),
    /// once both are measured.
    pub(crate) fn drawer_max_y(&self) -> Option<f32> {
        let content = self.drawer_content_h?;
        let view = self.drawer_view_h?;
        Some((content - view).max(0.0))
    }

    /// Follow target bounded to where the drawer can actually scroll: a
    /// target past the end would glide forever against the clamp.
    pub(crate) fn clamp_follow(&self, y: f32) -> f32 {
        match self.drawer_max_y() {
            Some(max) => y.clamp(0.0, max),
            None => y.max(0.0),
        }
    }

    /// Record a follow scroll command so its echo is never taken for a
    /// user scroll (newest first, capped).
    pub(crate) fn record_lyrics_cmd(&mut self, y: f32) {
        self.lyrics_cmds.push_front(y);
        self.lyrics_cmds.truncate(LYRICS_CMDS_CAP);
    }

    /// Newest follow scroll command (NaN when none is pending).
    #[cfg(test)]
    pub(crate) fn last_lyrics_cmd(&self) -> f32 {
        self.lyrics_cmds.front().copied().unwrap_or(f32::NAN)
    }

    /// True when offset `y` is the echo of a pending follow command:
    /// exactly, or as the scrollable clamped it to its end. Echoes
    /// arrive in command order, so a match retires every older
    /// command (the oldest matching one counts: a stall can repeat a
    /// value, and the later copies may still echo).
    pub(crate) fn take_lyrics_echo(&mut self, y: f32) -> bool {
        let max = self.drawer_max_y();
        let hit = self
            .lyrics_cmds
            .iter()
            .rposition(|&c| c == y || max.is_some_and(|m| c > m && (y - m).abs() <= 0.5));
        match hit {
            Some(i) => {
                self.lyrics_cmds.truncate(i + 1);
                true
            }
            None => false,
        }
    }

    /// Command the drawer lyrics scrollable to an absolute y (single
    /// jump; the glide chains these per tick).
    pub(crate) fn lyrics_scroll_task(y: f32) -> iced::Task<Message> {
        iced::advanced::widget::operate(iced::advanced::widget::operation::scrollable::scroll_to::<
            Message,
        >(
            iced::widget::Id::new(LYRICS_SCROLL_ID),
            iced::advanced::widget::operation::scrollable::AbsoluteOffset {
                x: None,
                y: Some(y),
            },
        ))
    }

    /// On the frame the expanded queue list reappears (hover expand,
    /// pin, drawer open), anchor its fresh scrollable like the collapsed
    /// rail (`collapsed_rail_window`): the live song sits second, first
    /// when it heads the queue, lower only when the list cannot scroll
    /// further (the scrollable clamps the offset at its end).
    pub(crate) fn queue_scroll_restore(&mut self) -> Option<iced::Task<Message>> {
        let shown = self.queue_list_visible();
        let appeared = shown && !self.queue_list_shown;
        self.queue_list_shown = shown;
        if !appeared {
            return None;
        }
        let y = self.queue_anchor_y();
        self.scroll_offsets.insert("queue", y);
        (y > 0.0).then(|| {
            iced::advanced::widget::operate(
                iced::advanced::widget::operation::scrollable::scroll_to::<Message>(
                    iced::widget::Id::new(QUEUE_SCROLL_ID),
                    iced::advanced::widget::operation::scrollable::AbsoluteOffset {
                        x: None,
                        y: Some(y),
                    },
                ),
            )
        })
    }

    /// Expanded queue offset that puts the row before the live song at
    /// the top (rows are a fixed pitch: row plus divider).
    pub(crate) fn queue_anchor_y(&self) -> f32 {
        match self.queue.position() {
            Some(p) if p > 0 => (p - 1) as f32 * (QUEUE_ROW_H + DIVIDER_PX),
            _ => 0.0,
        }
    }

    /// One follow-glide step: ease the drawer toward the verse target
    /// (ease-out: 25% of the remaining gap per tick, 2px floor) and
    /// command the scrollable there. During a verse change the scroll
    /// instead runs on the line resize's own clock (same easing, from
    /// where it started toward the live, re-measured target), so both
    /// finish together: catching up early and then backing off as the
    /// lines settle read as a bounce. `None` when settled, closed,
    /// disengaged, or unfollowed. The commanded offset is recorded so
    /// its echo never trips the manual-takeover check (snaps land
    /// exactly: only real user scrolls differ).
    pub(crate) fn lyrics_glide_task(&mut self) -> Option<iced::Task<Message>> {
        if !self.np_lyrics_open() || !self.lyrics_follow || self.lyrics_follow_at.is_none() {
            return None;
        }
        let target = self.clamp_follow(self.lyrics_target);
        // Keyed by the verse change (its start instant), so each change
        // starts from where the drawer was when it began, whichever of
        // the follow retarget and the verse change ran first.
        let running = self.verse_glide.filter(|g| g.running());
        if let Some(g) = running {
            if self.lyrics_glide_from.is_none_or(|(at, _)| at != g.started) {
                self.lyrics_glide_from = Some((g.started, self.drawer_scroll));
            }
        }
        let synced = running.zip(self.lyrics_glide_from.map(|(_, y)| y));
        let y = match synced {
            Some((g, from)) => {
                let y = from + (target - from) * g.progress();
                if (y - self.drawer_scroll).abs() <= 0.25 {
                    return None;
                }
                y
            }
            None => {
                self.lyrics_glide_from = None;
                let gap = target - self.drawer_scroll;
                if gap.abs() <= 1.0 {
                    return None;
                }
                let step = (gap.abs() * 0.25).max(2.0);
                ease_toward(self.drawer_scroll, target, step)
            }
        };
        self.record_lyrics_cmd(y);
        Some(Self::lyrics_scroll_task(y))
    }

    /// True while a follow glide is converging (runs the ticker; off
    /// with animations disabled, where snaps are instant instead).
    pub(crate) fn lyrics_gliding(&self) -> bool {
        self.animations_enabled
            && self.np_lyrics_open()
            && self.lyrics_follow
            && self.lyrics_follow_at.is_some()
            && (self.drawer_scroll - self.clamp_follow(self.lyrics_target)).abs() > 1.0
    }

    /// Shared synced-lyrics body (lyrics page + Now Playing drawer):
    /// loading / instrumental / empty / plain states included.
    ///
    /// Drawer follow geometry (see [`lyric_follow_y`]) mirrors the row
    /// construction below exactly (gaps, pitches, current-row size):
    /// keep the two in sync when this layout changes.
    /// `col_w` = the lyrics column width (synced verses break to it).
    pub(crate) fn lyrics_content(&self, id: &str, col_w: f32) -> iced::Element<'_, Message> {
        self.lyrics_content_in(id, col_w, None)
    }

    /// Opacity factor for a Now Playing verse whose center sits at
    /// `row_center` (scroll content y): full around the viewport's
    /// center (where follow keeps the live verse), easing down toward
    /// the edges so verses fade in as the lyrics scroll up. `anchor`
    /// overrides the center: while follow runs it is the live verse,
    /// which the top of the scroll can keep above the middle.
    pub(crate) fn lyric_edge_fade(&self, row_center: f32, anchor: Option<f32>) -> f32 {
        let viewport = self.lyric_viewport_h();
        let center = anchor.unwrap_or(self.drawer_scroll + viewport * LYRIC_ANCHOR_FRAC);
        // Distances scale by the room toward the edge on that side
        // (the anchor sits above the middle), so both edges reach the
        // floor.
        let room = if row_center < center {
            viewport * LYRIC_ANCHOR_FRAC
        } else {
            viewport * (1.0 - LYRIC_ANCHOR_FRAC)
        };
        let d = ((row_center - center).abs() / room.max(1.0)).min(1.0);
        let t = ((d - LYRIC_FADE_START) / (1.0 - LYRIC_FADE_START)).clamp(0.0, 1.0);
        let ease = t * t * (3.0 - 2.0 * t);
        1.0 - ease * (1.0 - LYRIC_FADE_FLOOR)
    }

    /// Lyric line alignment: left in the two-column Now Playing (each
    /// line starts a fixed gap from the cover), centered elsewhere (the
    /// stacked page and the Lyrics page pass no `fade_top`).
    pub(crate) fn lyrics_align(&self, fade_top: Option<f32>) -> iced::alignment::Horizontal {
        if fade_top.is_some() && self.np_two_col() {
            iced::alignment::Horizontal::Left
        } else {
            iced::alignment::Horizontal::Center
        }
    }

    /// [`Self::lyrics_content`] with an optional edge fade: `fade_top`
    /// = scroll content y where the first lyric row starts (Now
    /// Playing only; the Lyrics page passes `None`).
    pub(crate) fn lyrics_content_in(
        &self,
        id: &str,
        col_w: f32,
        fade_top: Option<f32>,
    ) -> iced::Element<'_, Message> {
        use iced::widget::{column, container, text};
        use iced::Fill;
        // Two-column Now Playing lines start at one edge, a fixed gap
        // from the cover; elsewhere they center.
        let align = self.lyrics_align(fade_top);
        // The mini player's look (centered lines, white text fading
        // with distance from the current line, which is bold and large),
        // as a full scrollable list with click-to-seek rows.
        let notice = |s: String| -> iced::Element<'_, Message> {
            text(s)
                .size(13)
                .color(tk().text_muted)
                .align_x(align)
                .width(Fill)
                .into()
        };
        let body = match self.lyrics_display_entry(id) {
            Some((_, cached)) if cached.instrumental => notice(self.language.instrumental()),
            // Not the playing song: static text in the unsynced style
            // (stanza gaps kept), no highlight and no click-to-seek
            // (that would seek the other song).
            Some((_, cached)) if !cached.synced.is_empty() && !self.lyrics_is_live(id) => {
                self.static_lyrics(cached.synced.iter().map(|l| l.text.as_str()), col_w, align)
            }
            Some((_, cached)) if !cached.synced.is_empty() => {
                // Highlight reads through the shared cursor so the
                // follow geometry can never disagree with it.
                let at = self.lyric_cursor_at(id);
                let focus = self.verse_focus(id, at);
                let mut rows: Vec<iced::Element<'_, Message>> = Vec::new();
                let mut vi = 0usize;
                // Modeled row top (same sums as `lyric_center_y`).
                let mut y = fade_top.unwrap_or(0.0);
                // Fade anchor: the live verse's modeled center while
                // follow runs (blended mid-glide), else the viewport's.
                let anchor = match fade_top {
                    Some(top) if self.lyrics_follow && focus >= 0.0 => {
                        let mut centers = Vec::new();
                        let mut cy = top;
                        let mut ci = 0usize;
                        for l in &cached.synced {
                            if l.text.trim().is_empty() {
                                cy += LYRIC_GAP_H + LYRIC_ROW_SPACING;
                                continue;
                            }
                            let h = self.lyric_row_h_at(
                                &l.text,
                                self.lyric_note(&l.text).as_deref(),
                                ci as f32 - focus,
                                col_w,
                            );
                            centers.push(cy + h / 2.0);
                            cy += h + LYRIC_ROW_SPACING;
                            ci += 1;
                        }
                        let lo = (focus.floor() as usize).min(centers.len().saturating_sub(1));
                        let hi = (lo + 1).min(centers.len().saturating_sub(1));
                        let t = focus - focus.floor();
                        centers
                            .get(lo)
                            .zip(centers.get(hi))
                            .map(|(a, b)| a + (b - a) * t)
                    }
                    _ => None,
                };
                for l in &cached.synced {
                    if l.text.trim().is_empty() {
                        y += LYRIC_GAP_H + LYRIC_ROW_SPACING;
                        rows.push(
                            iced::widget::Space::new()
                                .height(iced::Length::Fixed(10.0))
                                .width(Fill)
                                .into(),
                        );
                        continue;
                    }
                    let (size, alpha, bold) = crate::mini_player::verse_style(vi as f32 - focus);
                    let size = size * self.lyric_text_scale();
                    let row_h = self.lyric_row_h_at(
                        &l.text,
                        self.lyric_note(&l.text).as_deref(),
                        vi as f32 - focus,
                        col_w,
                    );
                    let alpha = match fade_top {
                        Some(_) => alpha * self.lyric_edge_fade(y + row_h / 2.0, anchor),
                        None => alpha,
                    };
                    y += row_h + LYRIC_ROW_SPACING;
                    let row_id = lyric_row_id(vi);
                    let is_current = at == Some(vi);
                    vi += 1;
                    let ms = l.start_ms;
                    // Broken once at the highlighted style: the line
                    // keeps its words per row while it grows or shrinks.
                    let broken = self.lyric_verse_lines(&l.text, col_w);
                    let color = tk().text.scale_alpha(alpha);
                    // Heavier than body text in this bigger view: the
                    // current line bold, the rest medium.
                    let font = if bold { bold_font() } else { medium_font() };
                    let levels = if is_current {
                        l.sung_levels(
                            self.karaoke_pos_ms(),
                            KARAOKE_EDGE_CHARS,
                            KARAOKE_MIN_FADE_MS,
                        )
                    } else {
                        None
                    };
                    // Its romaji sweeps along (own timing or following
                    // the verse).
                    let romaji_levels = if is_current {
                        self.note_sung_levels(l, levels.as_deref())
                    } else {
                        None
                    };
                    let line: iced::Element<'_, Message> = match levels {
                        // Word timing: the current verse sweeps.
                        Some(levels) => karaoke_text(
                            karaoke_runs(&broken, &l.text, &levels),
                            size,
                            Some(font),
                            color,
                            iced::widget::text::Wrapping::default(),
                            align,
                        ),
                        None => text(broken)
                            .size(size)
                            .color(color)
                            .align_x(align)
                            .width(Fill)
                            .font(font)
                            .into(),
                    };
                    let verse = self.verse_with_romaji_sweeping(
                        line,
                        &l.text,
                        size,
                        alpha,
                        col_w,
                        romaji_levels,
                        align,
                    );
                    // Id'd wrapper: the drawer follow measures the live
                    // row through it (exact wrap, no estimate).
                    let row_el: iced::Element<'_, Message> = container(
                        // No hover fill: the lines stay clean.
                        row_button(verse)
                            .style(|_, _| iced::widget::button::Style {
                                text_color: tk().text,
                                ..Default::default()
                            })
                            .on_press(Message::SeekToMs(ms))
                            .padding(4)
                            .width(Fill),
                    )
                    .id(row_id)
                    .width(Fill)
                    .into();
                    rows.push(row_el);
                }
                column(rows).spacing(LYRIC_ROW_SPACING).into()
            }
            // Unsynced: the synced look (sizes, spacing, stanza gaps)
            // with no line current: no highlight, no fade, no seek.
            Some((_, cached)) => self.static_lyrics(cached.plain.lines(), col_w, align),
            None if self.lyrics_fetch_pending(id) => notice(
                self.language
                    .loading_lyrics(self.lyrics_shown_provider(id).label()),
            ),
            None => notice(self.language.no_lyrics()),
        };
        // The song's credits close the lyrics like a footnote (after
        // every row, so the follow geometry above never moves).
        match self.lyrics_credits_footnote(id, align) {
            Some(credits) => column![body, credits].width(Fill).into(),
            None => body,
        }
    }

    /// Lyrics with no current line (unsynced text, or the synced
    /// lines of a song that is not playing) in the synced view's look:
    /// same size as a verse beside the current one, same row padding,
    /// spacing and stanza gaps, same line breaks, but one even opacity
    /// (no highlight, no edge fade) and no click-to-seek. Blank lines
    /// become stanza gaps (runs collapsed, none at either end).
    pub(crate) fn static_lyrics<'a>(
        &'a self,
        lines: impl Iterator<Item = &'a str>,
        col_w: f32,
        align: iced::alignment::Horizontal,
    ) -> iced::Element<'a, Message> {
        use iced::widget::{column, container, text};
        use iced::Fill;
        let (size, _, _) = crate::mini_player::verse_style(1.0);
        let size = size * self.lyric_text_scale();
        let alpha = STATIC_LYRIC_ALPHA;
        let mut rows: Vec<iced::Element<'a, Message>> = Vec::new();
        let mut gap = false;
        for raw in lines {
            let line = raw.trim();
            if line.is_empty() {
                gap = !rows.is_empty();
                continue;
            }
            if std::mem::take(&mut gap) {
                rows.push(
                    iced::widget::Space::new()
                        .height(iced::Length::Fixed(LYRIC_GAP_H))
                        .width(Fill)
                        .into(),
                );
            }
            let main = text(self.lyric_verse_lines(line, col_w))
                .size(size)
                .font(medium_font())
                .color(tk().text.scale_alpha(alpha))
                .align_x(align)
                .width(Fill);
            let verse =
                self.verse_with_romaji_sweeping(main, line, size, alpha, col_w, None, align);
            rows.push(container(verse).padding(4).width(Fill).into());
        }
        column(rows).spacing(LYRIC_ROW_SPACING).into()
    }

    /// Lyrics provider `< >` stepper (drawer + lyrics page): switches
    /// the default provider (instant when preloaded: every provider
    /// fetch up front at song start) and pins the viewed track to
    /// strict display (no automatic fallback afterwards). The label
    /// names the provider actually on screen (default while
    /// loading/empty, fallback source when only it has lyrics), so it
    /// never credits the wrong one.
    pub(crate) fn lyrics_provider_stepper(
        &self,
        track_id: &str,
        left: bool,
    ) -> iced::Element<'_, Message> {
        use iced::widget::{button, row, text};
        let label = self.lyrics_shown_provider(track_id).label();
        // Romanizable lyrics (Japanese, or a provider romanization) add
        // the romaji quick toggle on the right, mirrored by a spacer so
        // the provider label stays centered (`left`: the stepper starts
        // at the left-aligned lyrics' edge, nothing to mirror).
        let romaji = self.lyrics_shown_romanizable(track_id);
        let mut items: Vec<iced::Element<'_, Message>> = Vec::new();
        if romaji && !left {
            items.push(
                iced::widget::Space::new()
                    .width(iced::Length::Fixed(ROMAJI_TOGGLE_W))
                    .into(),
            );
        }
        items.extend::<[iced::Element<'_, Message>; 3]>([
            button(btn_icon("chevron-left", 14.0, tk().text_muted))
                .style(icon_hover)
                .on_press(Message::CycleLyricsProvider(-1))
                .padding(4)
                .into(),
            text(label.to_string())
                .size(12)
                .color(tk().text_muted)
                .width(iced::Length::Fixed(LYRICS_PROVIDER_LABEL_W))
                .align_x(iced::alignment::Horizontal::Center)
                .into(),
            button(btn_icon("chevron-right", 14.0, tk().text_muted))
                .style(icon_hover)
                .on_press(Message::CycleLyricsProvider(1))
                .padding(4)
                .into(),
        ]);
        if romaji {
            items.push(self.romaji_quick_toggle());
        }
        row(items)
            .spacing(4)
            .align_y(iced::alignment::Vertical::Center)
            .into()
    }

    /// Now Playing drawer content: big art,
    /// centered song info, then the synced lyrics home. No queue lists
    /// (the sidebar owns those), no Lyrics/Radio buttons, no timings.
    /// "Back to autoscroll" shows once a manual scroll took over from
    /// lyrics follow, and only for synced lyrics (nothing to follow
    /// otherwise). Proximity, seeks and track changes re-engage too.
    pub(crate) fn resume_follow_shown(&self, id: &str) -> bool {
        self.np_lyrics_open() && !self.lyrics_follow && self.lyric_cursor_at(id).is_some()
    }

    /// Floats the "Back to autoscroll" pill over the bottom of the
    /// lyrics scroller while follow is off. The arrow points toward
    /// the live verse. The overlay layer is empty outside the pill,
    /// so wheel and drag scrolling still reach the lyrics.
    /// The stack is always there, shown or not: iced keys widget
    /// state by tree position, so wrapping the scroller only while
    /// the pill shows reset its offset to the top on every toggle.
    /// Extra lift for the "Back to autoscroll" pill in fullscreen Now
    /// Playing: the lyrics reach the bottom window edge there, where
    /// the cursor reveals the hover player bar, so the pill sits above
    /// that band (reaching for it never slides the bar over it).
    pub(crate) fn resume_pill_lift(&self) -> f32 {
        (self.player_zone_h() + NP_FULLSCREEN_BAR_SLACK) * (1.0 - self.np_chrome())
    }

    /// Right inset of the "Back to autoscroll" pill's centering box:
    /// two-column lyrics start at the left edge, so the pill centers
    /// under where verses read (a third of the column in), not in the
    /// middle of the mostly empty column. Zero for centered lyrics.
    pub(crate) fn resume_pill_right_pad(&self) -> f32 {
        if self.np_two_col() {
            self.lyrics_col_w() * RESUME_PILL_RIGHT_FRAC
        } else {
            0.0
        }
    }

    fn with_resume_follow<'a>(
        &self,
        scroller: iced::Element<'a, Message>,
        id: &str,
    ) -> iced::Element<'a, Message> {
        use iced::widget::{button, container, row, stack, Space};
        if !self.resume_follow_shown(id) {
            return stack![scroller, Space::new()].into();
        }
        let above = self
            .lyric_cursor_at(id)
            .and_then(|at| self.lyric_follow_y(id, at))
            .is_some_and(|y| self.clamp_follow(y) < self.drawer_scroll);
        let arrow = if above { "arrow-up" } else { "arrow-down" };
        let pill = button(
            row![
                btn_icon(arrow, ICON_PILL_ICON, tk().on_accent),
                btn_text(self.language.lyrics_back_to_autoscroll(), ICON_PILL_TEXT),
            ]
            .spacing(ICON_PILL_GAP)
            .align_y(iced::alignment::Vertical::Center),
        )
        .style(accent_button)
        .padding([8.0, 14.0])
        .on_press(Message::LyricsResumeFollow);
        let overlay = container(pill)
            .width(iced::Fill)
            .height(iced::Fill)
            .align_x(iced::alignment::Horizontal::Center)
            .align_y(iced::alignment::Vertical::Bottom)
            .padding(iced::Padding {
                bottom: 16.0 + self.resume_pill_lift(),
                right: self.resume_pill_right_pad(),
                ..iced::Padding::ZERO
            });
        // The stack takes the scroller's size (first layer), so the
        // column layouts around it are unchanged.
        stack![scroller, overlay].into()
    }

    pub(crate) fn drawer_view(&self) -> iced::Element<'_, Message> {
        use iced::widget::{button, column, container, mouse_area, row, scrollable, text};
        use iced::Fill;
        let Some(t) = self.queue.current().cloned() else {
            return container(column![text(self.language.nothing_playing()).size(22),])
                .padding(24)
                .into();
        };
        let art_url = self.hero_art_for(&t);
        // Two-column Now Playing grows with the window (`np_scale`).
        let k = self.np_scale();
        // A song with a music video: Song / Video switch on top, and
        // the video in place of the cover on the Video face.
        let video_face = self.showing_video_face();
        let face: iced::Element<'_, Message> = if video_face {
            // Same top pad as the cover: the switch over it stays put.
            container(self.np_video_box())
                .padding(iced::Padding {
                    top: HERO_ART_SHADOW_PAD,
                    ..iced::Padding::ZERO
                })
                .into()
        } else {
            // Shadowed cover (lifted off the page); the top pad keeps the
            // shadow inside the scroll viewport in the one-column layout.
            container(
                container(self.art_thumb(art_url.as_deref(), self.np_art_size()))
                    .style(hero_art_shadow),
            )
            .padding(iced::Padding {
                top: HERO_ART_SHADOW_PAD,
                ..iced::Padding::ZERO
            })
            .into()
        };
        // Over the cover: a play / pause glyph fading in at the center
        // while hovered (a click anywhere on the cover toggles), the
        // heart near the bottom edge (shown on hover, a liked one
        // always), and the Song / Video switch on top. Stack layers, so
        // the hero never moves.
        let liked = self.liked.contains(&t.id);
        let mut layers: Vec<iced::Element<'_, Message>> = vec![face];
        if !video_face {
            let a = self.np_art_hover;
            let glyph_icon: iced::Element<'_, Message> = if a <= 0.0 {
                iced::widget::Space::new().into()
            } else if self.loading_track.is_some() || self.pending_plays() {
                self.play_glyph(28.0, ART_FG)
            } else {
                btn_icon_alpha(if self.paused { "play" } else { "pause" }, 28.0, ART_FG, a)
            };
            let glyph = container(glyph_icon)
                .center(iced::Length::Fixed(64.0))
                .style(art_glyph_disc(a));
            layers.push(
                container(glyph)
                    .center(Fill)
                    .padding(iced::Padding {
                        top: HERO_ART_SHADOW_PAD,
                        ..iced::Padding::ZERO
                    })
                    .into(),
            );
            let ha = self.np_fs_heart;
            let heart = button(heart_icon_alpha(
                liked,
                18.0 * k,
                if liked { tk().accent } else { ART_FG },
                ha,
            ))
            .style(icon_hover)
            .on_press(Message::Like(t.id.clone()))
            .padding(8);
            layers.push(
                container(heart)
                    .width(Fill)
                    .height(Fill)
                    .padding(iced::Padding {
                        bottom: 10.0,
                        ..iced::Padding::ZERO
                    })
                    .align_x(iced::alignment::Horizontal::Center)
                    .align_y(iced::alignment::Vertical::Bottom)
                    .into(),
            );
        }
        if video_face {
            // The video takes the same click; its glyph shows only while
            // paused, so it never covers a playing picture.
            layers.push(
                container(self.video_paused_glyph())
                    .center(Fill)
                    .padding(iced::Padding {
                        top: HERO_ART_SHADOW_PAD,
                        ..iced::Padding::ZERO
                    })
                    .into(),
            );
        }
        if let Some(switch) = self.np_face_switch() {
            layers.push(
                container(switch)
                    .width(Fill)
                    .padding(iced::Padding {
                        top: HERO_ART_SHADOW_PAD + 10.0,
                        ..iced::Padding::ZERO
                    })
                    .align_x(iced::alignment::Horizontal::Center)
                    .into(),
            );
        }
        let stacked = iced::widget::Stack::with_children(layers);
        let face_area = mouse_area(stacked)
            .on_enter(Message::NpTabs(crate::np_tabs::NpTabsMsg::NearFace(true)))
            .on_exit(Message::NpTabs(crate::np_tabs::NpTabsMsg::NearFace(false)));
        let face: iced::Element<'_, Message> = face_area
            .on_press(Message::TogglePause)
            .interaction(iced::mouse::Interaction::Pointer)
            .into();
        let titles = column![
            title_with_explicit_badge(
                &t.title,
                24.0 * k,
                self.is_explicit(&t),
                iced::alignment::Horizontal::Center,
            ),
            // Artist and album open their pages (navigation closes the
            // drawer); a song without an album keeps a plain label.
            linked_line(
                &t.artist,
                &t.artist,
                Message::OpenTrackArtist(t.id.clone()),
                usize::MAX,
            )
            .size(15.0 * k)
            .align_x(iced::alignment::Horizontal::Center),
            match t.album.as_deref() {
                Some(album) => iced::Element::from(
                    linked_line(
                        album,
                        album,
                        Message::OpenTrackAlbum(t.id.clone()),
                        usize::MAX,
                    )
                    .size(12.0 * k)
                    .align_x(iced::alignment::Horizontal::Center),
                ),
                None => text("Single").size(12.0 * k).color(tk().text_muted).into(),
            },
        ]
        .spacing(8)
        .align_x(iced::alignment::Horizontal::Center);
        let hero: iced::Element<'_, Message> = column![face, titles]
            .spacing(8)
            .align_x(iced::alignment::Horizontal::Center)
            .into();
        // Sticky compact header once the lyrics scroll past 200px.
        // Sticky reuses the already-fetched 300px hero key on purpose
        // (zero marginal fetch), even though other 40px rows use raw.
        let lyrics_tab = self.np_tabs.tab == crate::np_tabs::NpTab::Lyrics;
        let sticky: iced::Element<'_, Message> = if lyrics_tab && self.drawer_scroll > 200.0 {
            container(
                row![
                    self.art_thumb(art_url.as_deref(), 40.0),
                    column![
                        title_with_explicit_badge(
                            &t.title,
                            14.0,
                            self.is_explicit(&t),
                            iced::alignment::Horizontal::Left,
                        ),
                        text(t.artist.clone()).size(12).color(tk().text_muted),
                    ]
                    .spacing(1)
                    .width(Fill),
                ]
                .spacing(10)
                .align_y(iced::alignment::Vertical::Center),
            )
            .style(card_bg)
            .padding(8)
            .into()
        } else {
            text("").size(1).into()
        };
        // The tabs (Up next, Lyrics, Comments, Related): in the sheet
        // header with two columns (`drawer_sheet`), between the hero
        // and the body stacked; the lyrics provider lives in the
        // options menu.
        if self.np_tabs.hidden && !self.np_two_col() {
            // Tab panel closed (its open tab clicked again): the cover
            // alone, as large as the page allows, the tab bar under it
            // to bring the panel back.
            let tab_bar: iced::Element<'_, Message> = container(self.np_tab_bar())
                .width(iced::Length::Fixed(self.lyrics_col_w()))
                .align_x(iced::alignment::Horizontal::Center)
                .into();
            let body: iced::Element<'_, Message> = container(
                column![hero, tab_bar]
                    .spacing(8)
                    .align_x(iced::alignment::Horizontal::Center),
            )
            .width(Fill)
            .height(Fill)
            .align_x(iced::alignment::Horizontal::Center)
            .align_y(iced::alignment::Vertical::Center)
            .into();
            let track_id = t.id.clone();
            return mouse_area(body)
                .on_right_press(Message::OpenContext(track_id))
                .into();
        }
        // Wide content: art and titles stay put on the left while only
        // the lyrics column scrolls (no sticky header needed).
        if self.np_two_col() {
            // The tab bar stays put above the column: only the lyrics
            // (or the open tab) scroll.
            let lyrics_scroll = scrollable(
                container(self.lyrics_content_in(
                    &t.id,
                    self.lyrics_col_w(),
                    Some(self.lyric_list_top()),
                ))
                .width(iced::Length::Fixed(self.lyrics_col_w()))
                .padding(iced::Padding {
                    top: self.lyric_head_pad(),
                    bottom: self.lyric_tail_pad(),
                    ..iced::Padding::ZERO
                }),
            )
            .height(Fill)
            .direction(iced::widget::scrollable::Direction::Vertical(
                iced::widget::scrollable::Scrollbar::hidden(),
            ))
            .id(iced::widget::Id::new(LYRICS_SCROLL_ID))
            .on_scroll(|v| {
                Message::DrawerScrolled(
                    v.absolute_offset().y,
                    v.bounds().height,
                    v.content_bounds().height,
                )
            });
            // Back to autoscroll pill over the scroll only (the
            // tab bar above never scrolls).
            let tab_body: iced::Element<'_, Message> = if lyrics_tab {
                self.with_resume_follow(lyrics_scroll.into(), &t.id)
            } else {
                // Out to the sheet's edge: the scrollbar floats in the
                // small margin kept beside the content.
                self.np_tab_scroll(
                    container(self.np_tab_body(self.np_tab_col_w()))
                        .width(iced::Length::Fixed(self.np_tab_col_w() + NP_TAB_EDGE))
                        .padding(iced::Padding {
                            right: NP_TAB_EDGE,
                            ..iced::Padding::ZERO
                        })
                        .into(),
                )
            };
            let lyrics_col = container(tab_body)
                .width(iced::Length::Fixed(if lyrics_tab {
                    self.lyrics_col_w()
                } else {
                    self.np_tab_col_w() + NP_TAB_EDGE
                }))
                .height(Fill);
            // Cover column (fixed gaps around the cover), then the
            // lyrics column, the right edge gap left over.
            // Clicking the open tab closed glides the panel off to the
            // right (clipped at its full width, so nothing re-wraps)
            // while the cover column widens over the whole page.
            let (art_l, art_r) = self.np_art_margins();
            let cover_t = self.np_cover_t();
            let region_w = self.np_lyrics_region_w();
            let panel_w = self.np_panel_w();
            let body: iced::Element<'_, Message> = container(
                row![
                    // Art and titles centered on the body's height.
                    container(hero)
                        .width(iced::Length::Fixed(self.np_hero_w() + region_w * cover_t))
                        .height(Fill)
                        .padding(iced::Padding {
                            left: art_l,
                            right: art_r,
                            ..iced::Padding::ZERO
                        })
                        .align_x(iced::alignment::Horizontal::Center)
                        .align_y(iced::alignment::Vertical::Center),
                    crate::reveal::reveal(
                        container(lyrics_col)
                            .width(iced::Length::Fixed(panel_w))
                            .height(Fill)
                            .align_x(iced::alignment::Horizontal::Left),
                        1.0 - cover_t,
                        crate::reveal::Axis::Horizontal,
                        crate::reveal::Keep::Start,
                    ),
                ]
                .height(Fill),
            )
            .width(Fill)
            .height(Fill)
            .padding(iced::Padding {
                top: 24.0,
                ..iced::Padding::ZERO
            })
            .align_x(iced::alignment::Horizontal::Left)
            .into();
            let track_id = t.id.clone();
            return mouse_area(body)
                .on_right_press(Message::OpenContext(track_id))
                .into();
        }
        let tab_bar: iced::Element<'_, Message> = container(self.np_tab_bar())
            .width(iced::Length::Fixed(self.lyrics_col_w()))
            .align_x(iced::alignment::Horizontal::Center)
            .into();
        if !lyrics_tab {
            // The open tab scrolls under the hero like the lyrics do.
            let content = column![
                container(hero)
                    .width(Fill)
                    .align_x(iced::alignment::Horizontal::Center),
                tab_bar,
                container(self.np_tab_body(self.np_tab_col_w()))
                    .width(iced::Length::Fixed(self.np_tab_col_w())),
            ]
            .spacing(16)
            .width(Fill)
            .align_x(iced::alignment::Horizontal::Center)
            .padding(iced::Padding {
                bottom: 24.0,
                ..iced::Padding::ZERO
            });
            let body: iced::Element<'_, Message> = column![
                sticky,
                iced::widget::stack![
                    self.np_tab_scroll(content.into()),
                    iced::widget::Space::new()
                ],
            ]
            .spacing(8)
            .into();
            let track_id = t.id.clone();
            return mouse_area(body)
                .on_right_press(Message::OpenContext(track_id))
                .into();
        }
        let scroller: iced::Element<'_, Message> = scrollable(
            column![
                container(hero)
                    .width(Fill)
                    .align_x(iced::alignment::Horizontal::Center),
                tab_bar,
                // Narrow centered lyrics column that never overflows
                // the available center space (window minus sidebars).
                container(self.lyrics_content_in(
                    &t.id,
                    self.lyrics_col_w(),
                    Some(LYRIC_HERO_H + LYRIC_LIST_GAP),
                ))
                .width(iced::Length::Fixed(self.lyrics_col_w())),
            ]
            .spacing(16)
            .width(Fill)
            .align_x(iced::alignment::Horizontal::Center)
            .padding(iced::Padding {
                bottom: self.lyric_tail_pad(),
                ..iced::Padding::ZERO
            }),
        )
        .height(Fill)
        // No scrollbar: the lyrics follow on their own, and the
        // wheel still scrolls.
        .direction(iced::widget::scrollable::Direction::Vertical(
            iced::widget::scrollable::Scrollbar::hidden(),
        ))
        .id(iced::widget::Id::new(LYRICS_SCROLL_ID))
        .on_scroll(|v| {
            Message::DrawerScrolled(
                v.absolute_offset().y,
                v.bounds().height,
                v.content_bounds().height,
            )
        })
        .into();
        let body: iced::Element<'_, Message> =
            column![sticky, self.with_resume_follow(scroller, &t.id)]
                .spacing(8)
                .into();
        // Right-click anywhere opens this song's menu.
        let track_id = t.id.clone();
        mouse_area(body)
            .on_right_press(Message::OpenContext(track_id))
            .into()
    }

    /// Outer width of a nav arrow button (22px icon + 2x10 padding).
    pub(crate) const NAV_BTN_W: f32 = 42.0;
    /// Outer width of the account button (the avatar's hover box).
    pub(crate) const ACCOUNT_W: f32 = crate::account::ACCOUNT_BTN_W;

    /// Window-relative search pill width (capped, floored).
    pub(crate) fn search_width(&self) -> f32 {
        self.window
            .map(|s| {
                (s.width * 0.42)
                    .clamp(200.0, 640.0)
                    .min((s.width - 220.0).max(200.0))
            })
            .unwrap_or(560.0)
    }

    /// Back/forward arrows show only when the center has room for
    /// them next to a usable search field (mouse buttons and the
    /// keyboard still navigate without them).
    pub(crate) fn header_nav_arrows(&self) -> bool {
        self.center_width() >= HEADER_ARROWS_MIN_CENTER
    }

    /// Header items left of the search pill (each plus its 4px gap):
    /// the Narrow menu button, then the nav arrows and reload.
    pub(crate) fn header_lead_w(&self) -> f32 {
        let menu = if self.layout() == LayoutMode::Narrow {
            Self::NAV_BTN_W + 4.0
        } else {
            0.0
        };
        let arrows = if self.header_nav_arrows() {
            3.0 * (Self::NAV_BTN_W + 4.0)
        } else {
            0.0
        };
        menu + arrows
    }

    /// Header items right of the pill: the offline mark, then the
    /// Narrow queue button or the account button (each plus the gap
    /// before it).
    pub(crate) fn header_trail_w(&self) -> f32 {
        let offline = if self.connection.offline {
            Self::NAV_BTN_W + 4.0
        } else {
            0.0
        };
        let last = if self.layout() == LayoutMode::Narrow {
            Self::NAV_BTN_W
        } else {
            Self::ACCOUNT_W
        };
        offline + last + 4.0
    }

    /// Pill left edge in window coords (base pad + left slot + gap +
    /// leading header buttons).
    pub(crate) fn search_pill_left(&self) -> f32 {
        let slot = self.left_slot_w();
        let gap = if slot > 0.0 { panel_gap() } else { 0.0 };
        window_pad_x() / 2.0 + slot + gap + self.header_lead_w()
    }

    /// Pill geometry shared by the header pill, the suggest popup and
    /// the scrim hole (same left + width everywhere, so popup edges
    /// match the input exactly and only the input stays clickable).
    /// Expanded search width shared by both search fields: the header
    /// pill target, shrunk to the room the header center leaves.
    pub(crate) fn search_full_width(&self) -> f32 {
        let search_w = self.search_width();
        let ww = self.window_w();
        // Push modes size against the right panel's target, not its
        // animated width, so the pill never jitters while it glides.
        let right_glide = if self.layout().panels_overlay() {
            0.0
        } else if self.library_right() {
            self.sidebar_target() - self.sidebar_slot_w()
        } else {
            self.right_target() - self.right_slot_w()
        };
        let chrome = self.header_lead_w() + self.header_trail_w();
        let center_avail = self.center_width() - right_glide - chrome - 16.0;
        let full = if center_avail < search_w {
            center_avail.max(140.0)
        } else {
            search_w
        };
        full.min(ww).max(0.0)
    }

    /// History search width: the playlist search's rule (placeholder
    /// sized at rest, eased up to the header pill's width while
    /// focused) within the page's content width.
    pub(crate) fn history_search_width(&self) -> f32 {
        let full = self
            .search_full_width()
            .min(self.content_width())
            .max(160.0);
        let collapsed = (text_line_width(&self.language.history_filter_placeholder())
            + PL_SEARCH_CHROME)
            .min(full);
        collapsed + (full - collapsed) * ease_in_out(self.pl_search_expand)
    }

    /// Playlist search width: placeholder-sized at rest, eased up to
    /// the header pill's expanded width while focused (same max).
    /// Narrow windows (the smallest layout) give the playlist "…" menu
    /// its own line under play / Shuffle / search; wider ones keep the
    /// whole action row on one line.
    pub(crate) fn pl_menu_own_line(&self) -> bool {
        self.layout() == LayoutMode::Narrow
    }

    pub(crate) fn pl_search_width(&self) -> f32 {
        // Grows only into the room its action row has left (play,
        // Shuffle, menu and gaps beside it), so focusing it never
        // wraps the menu onto a second line. Narrow windows put the
        // menu on its own line instead (see the header), so the search
        // also gets the menu's slot there.
        let info_w = if self.hero_stacked() {
            self.content_width()
        } else {
            self.content_width() - PLAYLIST_COVER_PX - 20.0
        };
        let shuffle_w = icon_pill_width(&self.language.shuffle_label());
        // 4px spare for subpixel rounding: a row that fits exactly can
        // still wrap by a fraction of a pixel.
        let menu_w = if self.pl_menu_own_line() {
            0.0
        } else {
            PILL_H + 8.0
        };
        let room = info_w - PILL_H - shuffle_w - 2.0 * 8.0 - menu_w - 4.0;
        let full = self.search_full_width().min(room.max(0.0));
        let collapsed = (text_line_width(&self.language.playlist_filter_placeholder())
            + PL_SEARCH_CHROME)
            .min(full);
        collapsed + (full - collapsed) * ease_in_out(self.pl_search_expand)
    }

    pub(crate) fn search_pill_geom(&self) -> (f32, f32) {
        let ww = self.window.map(|s| s.width).unwrap_or(1280.0);
        let full = self.search_full_width();
        // Collapsed at rest (just wide enough for the whole
        // placeholder), grows to full while focused (eased).
        let collapsed =
            (text_line_width(&self.language.search_placeholder()) + SEARCH_PILL_CHROME).min(full);
        let w = collapsed + (full - collapsed) * ease_in_out(self.search_expand);
        let left = self.search_pill_left().clamp(0.0, ww.max(0.0));
        (left, w.min(ww).max(0.0))
    }

    /// Global header (nav + search + settings), shared by the center and
    /// the drawer-open state so the search bar never vanishes.
    pub(crate) fn header_view(&self) -> iced::Element<'_, Message> {
        use iced::widget::{button, container, row, text, text_input};
        use iced::Fill;
        let can_back = !self.nav_back.is_empty();
        let can_forward = !self.nav_forward.is_empty();
        let back_btn: iced::Element<'_, Message> = if can_back {
            button(btn_icon("chevron-left", 22.0, tk().text))
                .style(nav_arrow)
                .on_press(Message::NavBack)
                .padding(10)
                .into()
        } else {
            button(btn_icon("chevron-left", 22.0, tk().text_muted))
                .style(nav_arrow)
                .padding(10)
                .into()
        };
        let fwd_btn: iced::Element<'_, Message> = if can_forward {
            button(btn_icon("chevron-right", 22.0, tk().text))
                .style(nav_arrow)
                .on_press(Message::NavForward)
                .padding(10)
                .into()
        } else {
            button(btn_icon("chevron-right", 22.0, tk().text_muted))
                .style(nav_arrow)
                .padding(10)
                .into()
        };
        // Reload: fetch the page on screen again. Same 42px slot as
        // the arrows (18px glyph + 12px padding, like the menu button).
        // While the page loads, the spinner turns in its place.
        let reload_face = if self.page_fetching() {
            Self::spinner_frame(self.spin_frame, 18.0, tk().text)
        } else {
            btn_icon("rotate-cw", 18.0, tk().text)
        };
        let reload_btn: iced::Element<'_, Message> = button(reload_face)
            .style(nav_arrow)
            .on_press(Message::ReloadPage)
            .padding(12)
            .into();
        let clear_btn: iced::Element<'_, Message> = if self.search_query.is_empty() {
            text("").size(1).into()
        } else {
            button(btn_icon("x", 13.0, tk().text_muted))
                .style(icon_hover)
                .on_press(Message::HomeSearchChanged(String::new()))
                .padding(6)
                .into()
        };
        // Submit magnifier: same message as Enter in the input, so
        // clicking it and pressing Enter always do the same thing.
        let go_btn: iced::Element<'_, Message> = button(btn_icon("search", 14.0, tk().text))
            .style(icon_hover)
            .on_press(Message::SuggestPick)
            .padding(6)
            .into();
        // Recognize song: listen and name what plays.
        #[cfg(feature = "recognize")]
        let recognize_btn: iced::Element<'_, Message> = self.recognize_button();
        #[cfg(not(feature = "recognize"))]
        let recognize_btn: iced::Element<'_, Message> = iced::widget::Space::new().into();
        // Pill width comes from the shared geometry (same number the
        // popup and scrim use, so edges always match).
        let (_, pill_w) = self.search_pill_geom();
        let pill_w = iced::Length::Fixed(pill_w);
        let pill: iced::Element<'_, Message> = container(
            row![
                icon("search", 14.0, tk().text_muted),
                self.edit_menu(
                    text_input(&self.language.search_placeholder(), &self.search_query)
                        .style(search_inner_input)
                        .id(SEARCH_INPUT_ID)
                        .on_input(Message::HomeSearchChanged)
                        .on_submit(Message::SuggestPick)
                        .width(Fill)
                        .padding(10),
                    &self.search_query,
                    Some(Message::HomeSearchChanged),
                    false,
                ),
                clear_btn,
                recognize_btn,
                go_btn,
            ]
            .spacing(4)
            .align_y(iced::alignment::Vertical::Center),
        )
        .style(search_pill(self.search_focused))
        .padding(iced::Padding {
            left: 8.0,
            right: 4.0,
            ..iced::Padding::ZERO
        })
        .width(pill_w)
        .into();
        // Fixed pill always (shared geometry with the popup): Fill
        // space docks the account button to the header right edge.
        // Narrow swaps it for the queue drawer button (Settings moves
        // into the library drawer) and leads with the library menu
        // button. The items here must match `header_lead_w` /
        // `header_trail_w`.
        let narrow = self.layout() == LayoutMode::Narrow;
        // Narrow drawer buttons sit on their panel's side (a theme can
        // swap the library and queue; both buttons are the same width,
        // so the pill geometry holds).
        let menu_btn = || {
            button(btn_icon("menu", 18.0, tk().text))
                .style(icon_hover)
                .on_press(Message::ToggleLibraryDrawer)
                .padding(12)
        };
        let queue_btn = || {
            button(btn_icon(
                "list-music",
                18.0,
                if self.right_latched {
                    tk().accent
                } else {
                    tk().text
                },
            ))
            .style(icon_hover)
            .on_press(Message::ToggleQueueDrawer)
            .padding(12)
        };
        let swapped = self.library_right();
        let mut h = iced::widget::Row::new();
        if narrow {
            h = h.push(if swapped { queue_btn() } else { menu_btn() });
        }
        if self.header_nav_arrows() {
            h = h
                .push(self.key_hint(back_btn, KeyAction::Back))
                .push(self.key_hint(fwd_btn, KeyAction::Forward))
                .push(reload_btn);
        }
        // The search keycap covers the pill's magnifier (8px padding,
        // a 14px icon), clear of the typed text.
        h = h.push(self.key_hint_at(
            pill,
            KeyAction::Search,
            crate::key_hint::HintAt::Left(8.0 + 7.0),
        ));
        if self.connection.offline {
            h = h.push(self.offline_mark());
        }
        // macOS (no title bar): the header's empty middle moves the
        // window, as a title bar would.
        let spacer: iced::Element<'_, Message> = if MAC_TITLEBAR {
            window_drag_area(
                iced::widget::Space::new()
                    .width(Fill)
                    .height(iced::Length::Fixed(MAC_HEADER_DRAG_H)),
            )
        } else {
            iced::widget::Space::new().width(Fill).into()
        };
        h = h.push(spacer);
        if narrow {
            h = h.push(if swapped { menu_btn() } else { queue_btn() });
        } else {
            h = h.push(self.account_button());
        }
        h.spacing(4)
            .align_y(iced::alignment::Vertical::Center)
            .into()
    }

    /// Home shelf card: big square cover with single-line title and
    /// subtitle below (same fixed size as the Jump-back-in picks).
    /// Click behavior comes from the caller (open a playlist, play an
    /// album); no right-click menu (the id would be a guess, and menus
    /// live on the rows and detail pages instead).
    /// Home shelf card: art + title + subtitle open on left-click,
    /// right-click opens the card menu (playlist or album actions).
    /// Cards follow the app-wide pattern: no separate play button,
    /// extra actions live in the right-click menu only.
    pub(crate) fn home_card<'a>(
        &'a self,
        art: iced::Element<'a, Message>,
        title: String,
        sub: String,
        artist: Option<&str>,
        press: Message,
        right: Message,
    ) -> iced::Element<'a, Message> {
        self.home_card_styled(art, title, sub, artist, press, right, card_button)
    }

    /// [`Self::home_card`] with its own button style (see-through over
    /// the Now Playing backdrop).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn home_card_styled<'a>(
        &'a self,
        art: iced::Element<'a, Message>,
        title: String,
        sub: String,
        artist: Option<&str>,
        press: Message,
        right: Message,
        style: fn(&iced::Theme, iced::widget::button::Status) -> iced::widget::button::Style,
    ) -> iced::Element<'a, Message> {
        use iced::widget::text::Wrapping;
        use iced::widget::{column, mouse_area};
        use iced::Fill;
        mouse_area(
            row_button(
                column![
                    art,
                    column![
                        btn_text(truncate_title(&title, CARD_TITLE_CHARS), 13)
                            .width(Fill)
                            .wrapping(Wrapping::None),
                        card_sub(&sub, artist),
                    ]
                    .spacing(2)
                    .width(Fill)
                    .clip(true),
                ]
                .spacing(8)
                .padding(8)
                .width(Fill),
            )
            .style(style)
            .on_press(press)
            .padding(0)
            .width(iced::Length::Fixed(HOME_CARD_W))
            .height(iced::Length::Fixed(HOME_CARD_H))
            .clip(true),
        )
        .on_right_press(right)
        .into()
    }

    /// Home song row: the art (hover play overlay) and the
    /// title/artist both play the song, with no separate play button.
    /// This is the app-wide row pattern: rows play on art/title
    /// click, extra actions live in the right-click menu. The hover
    /// key is scoped per shelf (`scope`), so the same track in Quick
    /// picks and More-from highlights only under the cursor.
    pub(crate) fn home_song_row(&self, scope: &str, t: &Track) -> iced::Element<'_, Message> {
        use iced::widget::{container, mouse_area, row, text};
        use iced::Fill;
        let hover_id = track_hover_key(scope, &t.id);
        let hovered = self.hovered_track.as_deref() == Some(hover_id.as_str());
        let menu_id = t.id.clone();
        mouse_area(
            container(
                row![
                    self.art_play_button(t, hovered, Message::PlayNow(t.id.clone())),
                    row_button(Self::btn_track_text_single(
                        &t.title,
                        &t.artist,
                        14,
                        tk().text,
                        self.is_explicit(t),
                        Some(&t.artist)
                    ))
                    .style(row_click)
                    .on_press(Message::PlayNow(t.id.clone()))
                    .padding(4)
                    .width(Fill),
                    text(fmt_len(self.track_secs(t)))
                        .size(11)
                        .color(tk().text_muted),
                ]
                .spacing(6)
                .align_y(iced::alignment::Vertical::Center)
                .padding(8),
            )
            .style(row_bg(hovered))
            .width(Fill)
            .height(iced::Length::Fixed(TRACK_ROW_H))
            .clip(true)
            .align_y(iced::alignment::Vertical::Center),
        )
        .on_right_press(Message::OpenContext(menu_id))
        .on_enter(Message::TrackHover(Some(hover_id.clone())))
        .on_exit(Message::TrackExit(hover_id))
        .into()
    }

    /// Album/artist page header: art beside the title block, or
    /// stacked (smaller art on top) when the content is too narrow for
    /// both side by side.
    pub(crate) fn hero_header<'a>(
        &'a self,
        art_url: Option<&str>,
        size: f32,
        round: bool,
        info: iced::Element<'a, Message>,
    ) -> iced::Element<'a, Message> {
        use iced::widget::{column, row};
        if self.hero_stacked() {
            column![self.art_or_artist(art_url, HERO_STACKED_ART, round), info]
                .spacing(12)
                .into()
        } else {
            row![self.art_or_artist(art_url, size, round), info]
                .spacing(16)
                .align_y(iced::alignment::Vertical::Center)
                .into()
        }
    }

    /// Local "Made for you" row of the local Home: the Discovery link
    /// plus the Weekly mix and Forgotten favorites cards.
    pub(crate) fn made_for_you_section(&self) -> iced::Element<'_, Message> {
        use iced::widget::{button, column, container, row, text};
        use iced::Fill;
        let weekly_n = self.home_shelves.weekly.len();
        let forgotten_n = self.home_shelves.forgotten.len();
        column![
            row![
                text(self.language.made_for_you())
                    .size(SECTION_TITLE)
                    .width(Fill),
                button(
                    row![
                        btn_text(self.language.discovery_link(), 12),
                        container(btn_icon("chevron-right", 12.0, tk().text,)).padding(
                            iced::Padding {
                                bottom: 2.0,
                                ..Default::default()
                            }
                        ),
                    ]
                    .spacing(4)
                    .align_y(iced::alignment::Vertical::Center),
                )
                .style(ghost_button)
                .on_press(Message::Navigate(Route::Discovery))
                .padding([12, 16])
                .height(iced::Length::Fixed(PILL_H)),
            ]
            .align_y(iced::alignment::Vertical::Center),
            row![
                row_button(
                    column![
                        btn_text(self.language.weekly_mix(), 15),
                        btn_text(self.language.track_count(weekly_n), 12).color(tk().text_muted),
                    ]
                    .spacing(2)
                    .padding(12)
                    .width(Fill),
                )
                .style(card_button)
                .on_press(Message::PlayWeeklyMix)
                .padding(0),
                row_button(
                    column![
                        btn_text(self.language.forgotten(), 15),
                        btn_text(self.language.track_count(forgotten_n), 12).color(tk().text_muted),
                    ]
                    .spacing(2)
                    .padding(12)
                    .width(Fill),
                )
                .style(card_button)
                .on_press(Message::PlayForgotten)
                .padding(0),
            ]
            .spacing(8),
        ]
        .spacing(12)
        .into()
    }

    pub(crate) fn center_view(&self) -> iced::Element<'_, Message> {
        use iced::widget::text::Wrapping;
        use iced::widget::{button, column, container, mouse_area, row, scrollable, text};
        use iced::Fill;
        let body: iced::Element<'_, Message> = match &self.route {
            Route::Home if self.page_reloading() && !self.home_feed_showing() => {
                self.skeleton_shelves(3, 5)
            }
            Route::Home if self.home_feed_showing() => self
                .home_feed_view()
                .unwrap_or_else(|| text("").size(1).into()),
            Route::Home => {
                let picks: Vec<Track> = self.home_pick_tracks();
                let grid: iced::Element<'_, Message> = if picks.is_empty() {
                    column![
                        text(self.language.home_empty_hint()).color(tk().text_muted),
                        text(self.language.home_empty_hint2())
                            .size(12)
                            .color(tk().text_muted),
                    ]
                    .spacing(8)
                    .into()
                } else {
                    // Horizontal pick strip: big square cover on top with
                    // single-line title + artist below. Fixed card size so
                    // long names truncate instead of stretching.
                    let cards: Vec<iced::Element<'_, Message>> = picks
                        .iter()
                        .map(|t| {
                            let menu_id = t.id.clone();
                            mouse_area(
                                row_button(
                                    column![
                                        self.live_art(
                                            self.thumb_hero(t, HOME_PICK_ART),
                                            &t.id,
                                            HOME_PICK_ART,
                                        ),
                                        column![
                                            btn_text(
                                                truncate_title(&t.title, CARD_TITLE_CHARS),
                                                13
                                            )
                                            .width(Fill)
                                            .wrapping(Wrapping::None),
                                            card_sub(&t.artist, Some(&t.artist)),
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
                                .on_press(Message::PlayNow(t.id.clone()))
                                .padding(0)
                                .width(iced::Length::Fixed(HOME_CARD_W))
                                .height(iced::Length::Fixed(HOME_CARD_H))
                                .clip(true),
                            )
                            .on_right_press(Message::OpenContext(menu_id))
                            .into()
                        })
                        .collect();
                    scrollable(row(cards).spacing(10))
                        .direction(scrollable::Direction::Horizontal(slim_bar()))
                        .style(move |t, s| slim_scroll_alpha(t, s, self.scroll_opacity("home")))
                        .on_scroll(|v| Message::Scrolled("home", v.absolute_offset().y))
                        .width(Fill)
                        .height(iced::Length::Fixed(HOME_CARD_H + HOME_STRIP_GAP))
                        .into()
                };
                // Bottom breathing room: the floating scrollbar sits on
                // the strip's bottom edge, clear of the next section.
                let grid: iced::Element<'_, Message> = container(grid)
                    .width(Fill)
                    .padding(iced::Padding {
                        bottom: 10.0,
                        ..iced::Padding::ZERO
                    })
                    .into();
                // Home never shows search results: typing filters the
                // suggest popup, and results live on the Search page.
                // YouTube-style shelves, all local: heavy rotation, the
                // user's own playlists, catalog albums by plays, and the
                // top artist's other songs. Empty shelves hide (a fresh
                // install shows the hint plus Made-for-you instead).
                // Shelves read the Tick/nav-refreshed memo (ranking scans
                // the whole catalog, so views must not recompute it).
                let quick = &self.home_shelves.quick;
                let quick_section: iced::Element<'_, Message> = if quick.is_empty() {
                    text("").size(1).into()
                } else {
                    // Two interleaved columns, or one on narrow content.
                    let cols = self.quick_picks_cols();
                    let left: Vec<iced::Element<'_, Message>> = quick
                        .iter()
                        .step_by(cols)
                        .map(|t| self.home_song_row("quick", t))
                        .collect();
                    let right: Vec<iced::Element<'_, Message>> = if cols == 2 {
                        quick
                            .iter()
                            .skip(1)
                            .step_by(2)
                            .map(|t| self.home_song_row("quick", t))
                            .collect()
                    } else {
                        Vec::new()
                    };
                    column![
                        row![
                            text(self.language.quick_picks())
                                .size(SECTION_TITLE)
                                .width(Fill),
                            self.play_pill(Message::PlayQuickPicks),
                        ]
                        .align_y(iced::alignment::Vertical::Center),
                        if right.is_empty() {
                            row![column(left).spacing(2).width(Fill)]
                        } else {
                            row![
                                column(left).spacing(2).width(Fill),
                                column(right).spacing(2).width(Fill),
                            ]
                        }
                        .spacing(8),
                    ]
                    .spacing(10)
                    .into()
                };
                let lib_cards: Vec<iced::Element<'_, Message>> = self
                    .home_strip_playlists()
                    .into_iter()
                    .map(|p| {
                        let art = if p.id == Self::FAVORITES_ID {
                            self.favorites_art(HOME_PICK_ART)
                        } else {
                            self.mosaic_cover(&p.tracks, HOME_PICK_ART)
                        };
                        let sub = self.language.playlist_sub(p.tracks.len());
                        self.home_card(
                            art,
                            p.title.clone(),
                            sub,
                            None,
                            Message::OpenPlaylist(p.id.clone()),
                            Message::OpenPlaylistMenu(p.id.clone()),
                        )
                    })
                    .collect();
                let library_section: iced::Element<'_, Message> = if lib_cards.is_empty() {
                    text("").size(1).into()
                } else {
                    column![
                        text(self.language.from_library()).size(SECTION_TITLE),
                        scrollable(row(lib_cards).spacing(10))
                            .direction(scrollable::Direction::Horizontal(slim_bar()))
                            .style(move |t, s| slim_scroll_alpha(t, s, self.scroll_opacity("home")))
                            .on_scroll(|v| Message::Scrolled("home", v.absolute_offset().y))
                            .width(Fill)
                            .height(iced::Length::Fixed(HOME_CARD_H + HOME_STRIP_GAP)),
                    ]
                    .spacing(10)
                    .into()
                };
                // Memoized shelf (refresh_home_shelves): re-ranking the
                // catalog here ran on every frame.
                let album_cards: Vec<iced::Element<'_, Message>> = self
                    .home_shelves
                    .albums
                    .iter()
                    .map(|g| {
                        let route = Self::album_route(&g.title, &g.artist);
                        self.home_card(
                            self.pending_art(
                                self.thumb_hero(&g.tracks[0], HOME_PICK_ART),
                                self.pending_look(PendingKind::Album, &route),
                                HOME_PICK_ART,
                                24.0,
                            ),
                            g.title.clone(),
                            g.artist.clone(),
                            Some(&g.artist),
                            Message::OpenAlbum(route),
                            Message::OpenHomeAlbumMenu {
                                album: g.title.clone(),
                                artist: g.artist.clone(),
                            },
                        )
                    })
                    .collect();
                let albums_section: iced::Element<'_, Message> = if album_cards.is_empty() {
                    text("").size(1).into()
                } else {
                    column![
                        text(self.language.recommended_albums()).size(SECTION_TITLE),
                        scrollable(row(album_cards).spacing(10))
                            .direction(scrollable::Direction::Horizontal(slim_bar()))
                            .style(move |t, s| slim_scroll_alpha(t, s, self.scroll_opacity("home")))
                            .on_scroll(|v| Message::Scrolled("home", v.absolute_offset().y))
                            .width(Fill)
                            .height(iced::Length::Fixed(HOME_CARD_H + HOME_STRIP_GAP)),
                    ]
                    .spacing(10)
                    .into()
                };
                let more_section: iced::Element<'_, Message> =
                    match self.home_shelves.more_artist.clone() {
                        Some(artist) => {
                            let tracks = &self.home_shelves.more;
                            if tracks.is_empty() {
                                text("").size(1).into()
                            } else {
                                let rows: Vec<iced::Element<'_, Message>> = tracks
                                    .iter()
                                    .map(|t| self.home_song_row("more", t))
                                    .collect();
                                column![
                                    text(self.language.more_from(&artist)).size(SECTION_TITLE),
                                    column(rows).spacing(2),
                                ]
                                .spacing(10)
                                .into()
                            }
                        }
                        None => text("").size(1).into(),
                    };
                column![
                    text(self.language.nav_home())
                        .size(PAGE_TITLE)
                        .font(bold_font()),
                    quick_section,
                    library_section,
                    albums_section,
                    more_section,
                    text(self.language.jump_back_in()).size(SECTION_TITLE),
                    grid,
                    self.made_for_you_section(),
                ]
                .spacing(12)
                .into()
            }
            Route::Search => {
                let query = self.search_query.trim().to_string();
                // Empty query with nothing searched yet: a hint to use
                // the bar above (never a blank page). Clearing the box
                // keeps the last results (they stay until the next
                // search). Single characters fire no network.
                // Every branch below is page content only: the header
                // (search input) and scroll wrapper always render.
                let kept = !(results_empty(&self.results) && all_empty(&self.all_results));
                let content: iced::Element<'_, Message> = if query.len() < 2 && !kept {
                    column![text(self.language.search_hint_empty()).color(tk().text_muted),]
                        .spacing(10)
                        .into()
                } else if self.search_skeleton_showing() {
                    self.search_skeleton()
                } else if results_empty(&self.results) && all_empty(&self.all_results) {
                    column![text(self.language.no_results()).color(tk().text_muted),]
                        .spacing(10)
                        .into()
                } else {
                    let chips = self.search_filter_chips();
                    match self.search_filter {
                        SearchFilter::All => column![chips, self.search_all_view()]
                            .spacing(SEARCH_CHIPS_GAP)
                            .into(),
                        SearchFilter::Songs => {
                            let songs: Vec<iced::Element<'_, Message>> = self
                                .results
                                .tracks
                                .iter()
                                .filter(|t| !self.hides_track(t))
                                .enumerate()
                                .map(|(i, t)| {
                                    self.numbered_track_row("search", t, i + 1, &RowPlay::Now)
                                })
                                .collect();
                            let list: iced::Element<'_, Message> = if songs.is_empty() {
                                text(self.language.no_songs_for(&query))
                                    .color(tk().text_muted)
                                    .into()
                            } else {
                                column(songs).spacing(2).into()
                            };
                            column![chips, list,].spacing(SEARCH_CHIPS_GAP).into()
                        }
                        SearchFilter::Videos => {
                            let rows: Vec<iced::Element<'_, Message>> = self
                                .results
                                .videos
                                .iter()
                                .filter(|t| !self.hides_track(t))
                                .enumerate()
                                .map(|(i, t)| {
                                    self.numbered_track_row("videos", t, i + 1, &RowPlay::Now)
                                })
                                .collect();
                            let list: iced::Element<'_, Message> = if rows.is_empty() {
                                text(self.language.no_results())
                                    .color(tk().text_muted)
                                    .into()
                            } else {
                                column(rows).spacing(2).into()
                            };
                            column![chips, list,].spacing(SEARCH_CHIPS_GAP).into()
                        }
                        SearchFilter::FeaturedPlaylists => {
                            let rows: Vec<iced::Element<'_, Message>> = self
                                .results
                                .featured_playlists
                                .iter()
                                .map(|p| self.search_playlist_row(p))
                                .collect();
                            let list: iced::Element<'_, Message> = if rows.is_empty() {
                                text(self.language.no_playlists_for(&query))
                                    .color(tk().text_muted)
                                    .into()
                            } else {
                                column(rows).spacing(2).into()
                            };
                            column![chips, list,].spacing(SEARCH_CHIPS_GAP).into()
                        }
                        SearchFilter::Albums => {
                            let cards: Vec<iced::Element<'_, Message>> = self
                                .results
                                .albums
                                .iter()
                                .map(|a| self.album_card(a))
                                .collect();
                            let list: iced::Element<'_, Message> = if cards.is_empty() {
                                text(self.language.no_albums_for(&query))
                                    .color(tk().text_muted)
                                    .into()
                            } else {
                                Self::card_strip(cards)
                            };
                            column![chips, list,].spacing(SEARCH_CHIPS_GAP).into()
                        }
                        SearchFilter::Artists => {
                            let cards: Vec<iced::Element<'_, Message>> = self
                                .results
                                .artists
                                .iter()
                                .map(|a| {
                                    let id = a.id.clone();
                                    iced::widget::mouse_area(self.artist_card(a))
                                        .on_right_press(Message::OpenArtistMenu(id))
                                        .into()
                                })
                                .collect();
                            let list: iced::Element<'_, Message> = if cards.is_empty() {
                                text(self.language.no_artists_for(&query))
                                    .color(tk().text_muted)
                                    .into()
                            } else {
                                Self::card_strip(cards)
                            };
                            column![chips, list,].spacing(SEARCH_CHIPS_GAP).into()
                        }
                        SearchFilter::Playlists => {
                            let rows: Vec<iced::Element<'_, Message>> = self
                                .results
                                .playlists
                                .iter()
                                .map(|p| self.search_playlist_row(p))
                                .collect();
                            let list: iced::Element<'_, Message> = if rows.is_empty() {
                                text(self.language.no_playlists_for(&query))
                                    .color(tk().text_muted)
                                    .into()
                            } else {
                                column(rows).spacing(2).into()
                            };
                            column![chips, list,].spacing(SEARCH_CHIPS_GAP).into()
                        }
                    }
                };
                content
            }
            Route::History => self.history_view(),
            Route::Library => self.library_view(),
            Route::Explore(target) => self.explore_view(target),
            Route::Discovery => {
                let weekly: Vec<iced::Element<'_, Message>> = self
                    .home_shelves
                    .weekly
                    .iter()
                    .map(|t| self.track_row("weekly", t))
                    .collect();
                let forgotten: Vec<iced::Element<'_, Message>> = self
                    .home_shelves
                    .forgotten
                    .iter()
                    .map(|t| self.track_row("forgotten", t))
                    .collect();
                let weekly_section: iced::Element<'_, Message> = if weekly.is_empty() {
                    text(self.language.discovery_hint_play())
                        .color(tk().text_muted)
                        .into()
                } else {
                    column(weekly).spacing(2).into()
                };
                let forgotten_section: iced::Element<'_, Message> = if forgotten.is_empty() {
                    text(self.language.discovery_hint_like())
                        .color(tk().text_muted)
                        .into()
                } else {
                    column(forgotten).spacing(2).into()
                };
                column![
                    text(self.language.made_for_you())
                        .size(PAGE_TITLE)
                        .font(bold_font()),
                    row![
                        text(self.language.weekly_mix())
                            .size(SECTION_TITLE)
                            .width(Fill),
                        self.play_pill(Message::PlayWeeklyMix),
                    ]
                    .align_y(iced::alignment::Vertical::Center),
                    weekly_section,
                    row![
                        text(self.language.forgotten())
                            .size(SECTION_TITLE)
                            .width(Fill),
                        self.play_pill(Message::PlayForgotten),
                    ]
                    .align_y(iced::alignment::Vertical::Center),
                    forgotten_section,
                ]
                .spacing(10)
                .into()
            }
            Route::Artist(id) => {
                let name = self.resolve_artist_name(id);
                let tracks = self.artist_tracks(&name);
                let albums = self.artist_albums(&name);
                let total: u32 = tracks.iter().map(|t| self.track_secs(t)).sum();
                // Popular prefers the live server rank (true popularity
                // with counts); the catalog fallback is alphabetical.
                // A pending fetch with nothing cached yet shows the
                // loading row, so the page never flashes the stale
                // list before the live one lands. Live shows the head
                // plus a "Show all" button (right end of the Popular
                // heading row) that opens the full ranked shelf on its
                // own page (album column included, like YTM), so the
                // shelves below never move.
                let live = self.artist_live_tracks(id);
                let channel = self.artist_channel_id(id);
                let full = channel
                    .as_ref()
                    .is_some_and(|c| self.artist_full.contains(c.as_str()));
                let pending = self.artist_list_pending(id);
                let display: &[Track] = match &live {
                    Some(songs) => songs,
                    None => &tracks,
                };
                let (popular, show_all): (
                    Vec<iced::Element<'_, Message>>,
                    Option<iced::Element<'_, Message>>,
                ) = if pending {
                    (self.skeleton_rows(5, SkelRow::SONG), None)
                } else if let Some(songs) = &live {
                    // The head (YTM shows 5). The button shows whenever
                    // the full page could hold more: more than 5 known
                    // songs, or a full shelf not fetched yet.
                    let more = (songs.len() > 5 || !full).then(|| {
                        button(btn_text(self.language.show_all(), 12))
                            .style(ghost_button)
                            .on_press(Message::OpenArtistSongs(id.clone()))
                            .padding([6, 14])
                            .into()
                    });
                    let rows: Vec<iced::Element<'_, Message>> = songs
                        .iter()
                        .filter(|t| !self.hides_track(t))
                        .take(5)
                        .enumerate()
                        .map(|(i, t)| self.artist_top_row(t, i + 1, id))
                        .collect();
                    (rows, more)
                } else {
                    // Catalog fallback: same suffix rule, alphabetical.
                    let play = RowPlay::ArtistAt(id.to_string());
                    (
                        display
                            .iter()
                            .filter(|t| !self.hides_track(t))
                            .take(10)
                            .enumerate()
                            .map(|(i, t)| self.numbered_track_row("artist", t, i + 1, &play))
                            .collect(),
                        None,
                    )
                };
                // Server shelves (Albums, Singles & EPs, Videos, ...)
                // once they land; until then (or offline, or on a
                // failed fetch) the local albums section stands in,
                // hidden while the fetch is in flight so it never
                // flashes before the real shelves.
                let shelves = self.artist_shelves_view(id);
                let shelves_pending = shelves.is_none() && self.artist_page_pending(id);
                let cards: Vec<iced::Element<'_, Message>> =
                    albums.iter().take(5).map(|a| self.album_card(a)).collect();
                let below: iced::Element<'_, Message> = match shelves {
                    Some(view) => view,
                    None if shelves_pending => self.skeleton_shelves(2, 5),
                    None => Self::section(
                        self.language,
                        self.language.albums_section(),
                        if cards.is_empty() {
                            vec![]
                        } else {
                            vec![Self::card_strip(cards)]
                        },
                    ),
                };
                // Radio seeds from the displayed list (live top hit when
                // fetched).
                let radio_btn: iced::Element<'_, Message> = match display.first() {
                    None => text("").size(1).into(),
                    Some(seed) => self.mix_pill(
                        self.language.mix_pill_label(),
                        Message::StartRadio(seed.id.clone()),
                    ),
                };
                let banner = self.artist_banner_url(id);
                // Header numbers come from the server's full list (its
                // stated song count and length); the local catalog
                // counts only stand in offline or after a failed fetch.
                // The line stays a skeleton while the list loads, so it
                // never flashes the local numbers first.
                let meta = match self.artist_server_meta(id) {
                    Some((songs, secs)) => self
                        .language
                        .playlist_meta(songs, &fmt_total(u64::from(secs))),
                    None => self.language.artist_songs_albums(
                        tracks.len(),
                        albums.len(),
                        &fmt_total(u64::from(total)),
                    ),
                };
                // The menu keys on the channel once known (its actions
                // read the channel's page), else on the route itself.
                let menu_id = channel.clone().unwrap_or_else(|| id.clone());
                let mut actions: Vec<iced::Element<'_, Message>> = vec![
                    self.play_pill(Message::PlayAll),
                    self.shuffle_pill(self.language.shuffle_label(), Message::PlayAllShuffled),
                    radio_btn,
                ];
                // Subscribe (signed in, once the page says where the
                // account stands), then the vertical-dots menu button.
                if let (Some(c), Some(page)) = (
                    channel.as_deref(),
                    self.artist_page(id).filter(|_| self.signed_in()),
                ) {
                    if let Some(subscribed) = page.actions.subscribed {
                        actions.push(self.subscribe_pill(
                            c,
                            subscribed,
                            page.actions.subscribers.as_deref(),
                        ));
                    }
                }
                actions.push(header_menu_button(Message::OpenArtistMenu(menu_id.clone())));
                // Banner with the name over it, the actions below;
                // right-click anywhere on the header opens the menu.
                let header = mouse_area(
                    column![
                        self.artist_banner(
                            banner.as_deref(),
                            name.clone(),
                            pending || self.artist_songs_fetching(id),
                            meta,
                        ),
                        iced::widget::Row::with_children(actions)
                            .spacing(8)
                            .align_y(iced::alignment::Vertical::Center)
                            .wrap()
                            .vertical_spacing(8),
                    ]
                    .spacing(12)
                    .width(Fill),
                )
                .on_right_press(Message::OpenArtistMenu(menu_id));
                column![header, self.popular_section(popular, show_all), below,]
                    .spacing(12)
                    .into()
            }
            Route::ArtistShelf { channel, shelf } => self.artist_shelf_view(channel, *shelf),
            Route::ArtistSongs(id) => self.artist_songs_view(id),
            Route::Album(id) => {
                let title = self.resolve_album_title(id);
                // Live `track_no`-ordered tracklist when fetched, else
                // the catalog fallback (alphabetical). Pending fetch:
                // the loading row stands in for the catalog fallback
                // (same no-flash rule as artist Popular).
                let live = self.album_live_tracks(id);
                let pending = self.album_list_pending(id);
                let tracks: Vec<Track> = match live {
                    Some(songs) => songs,
                    None => self.album_tracks(id),
                };
                let total: u32 = tracks.iter().map(|t| self.track_secs(t)).sum();
                let artist = tracks.first().map(|t| t.artist.clone()).unwrap_or_default();
                let year = self
                    .album_search_hit(id)
                    .and_then(|a| a.year)
                    .map(|y| y.to_string())
                    .unwrap_or_default();
                // One policy (see `album_header_cover`): the header and
                // its warming share the key, so it never placeholders.
                let cover = self.album_header_cover(id);
                let play = RowPlay::AlbumAt(id.to_string());
                let rows: Vec<iced::Element<'_, Message>> = if pending {
                    self.skeleton_rows(8, SkelRow::ALBUM)
                } else {
                    // Hidden songs keep their place: numbers stay the
                    // album's own track numbers.
                    self.shown_tracks(&tracks)
                        .into_iter()
                        .map(|(i, t)| self.album_track_row(t, i + 1, &play))
                        .collect()
                };
                let meta = if year.is_empty() {
                    self.language.album_song_meta(
                        &artist,
                        tracks.len(),
                        &fmt_total(u64::from(total)),
                    )
                } else {
                    self.language.album_song_meta_year(
                        &artist,
                        &year,
                        tracks.len(),
                        &fmt_total(u64::from(total)),
                    )
                };
                column![
                    self.hero_header(
                        cover.as_deref(),
                        180.0,
                        false,
                        column![
                            text(self.language.album_label())
                                .size(12)
                                .color(tk().text_muted),
                            text(title.clone()).size(34).font(bold_font()),
                            self.with_saved_badge(
                                self.meta_line_linked(pending, meta, Some(&artist)),
                                &self.album_download_id(id),
                            ),
                            row![
                                self.play_pill(Message::PlayAll),
                                self.shuffle_pill(
                                    self.language.shuffle_label(),
                                    Message::PlayAllShuffled
                                ),
                                header_menu_button(Message::OpenAlbumMenu(id.clone())),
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
            Route::RemotePlaylist(id) => {
                let hit = self.remote_playlist_hit(id);
                let title = hit
                    .as_ref()
                    .map(|p| p.title.clone())
                    .unwrap_or_else(|| id.clone());
                let tracks = self.remote_playlist_tracks(id);
                let pending = self.remote_playlist_pending(id);
                let total: u32 = tracks.iter().map(|t| self.track_secs(t)).sum();
                let sub = hit
                    .as_ref()
                    .map(|p| self.language.playlist_sub_full(&p.author, &p.detail))
                    .unwrap_or_default();
                let meta = if tracks.is_empty() {
                    sub
                } else {
                    let counts = self
                        .language
                        .playlist_meta(tracks.len(), &fmt_total(u64::from(total)));
                    match hit.as_ref().map(|p| p.author.trim()) {
                        Some(author) if !author.is_empty() => format!("{author} · {counts}"),
                        _ => counts,
                    }
                };
                let cover = self.remote_playlist_cover(id);
                let play = RowPlay::RemotePlaylistAt(id.to_string());
                let rows: Vec<iced::Element<'_, Message>> = if pending {
                    self.skeleton_rows(8, SkelRow::SONG)
                } else {
                    tracks
                        .iter()
                        .filter(|t| !self.hides_track(t))
                        .enumerate()
                        .map(|(i, t)| self.numbered_track_row("remote-pl", t, i + 1, &play))
                        .collect()
                };
                column![
                    self.hero_header(
                        cover.as_deref(),
                        180.0,
                        false,
                        column![
                            text(self.language.playlist_label())
                                .size(12)
                                .color(tk().text_muted),
                            text(title).size(34).font(bold_font()),
                            self.with_saved_badge(
                                self.meta_line(pending, meta),
                                &self.playlist_download_id(id),
                            ),
                            row![
                                self.play_pill(Message::PlaySearchPlaylist(id.clone())),
                                self.shuffle_pill(
                                    self.language.shuffle_label(),
                                    Message::PlaySearchPlaylistShuffled(id.clone())
                                ),
                                header_menu_button(Message::OpenSearchPlaylistMenu(id.clone())),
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
            Route::PlaylistDetail(id) => match self.find_playlist(id) {
                None => column![text(self.language.playlist_not_found(id)).size(20)]
                    .spacing(8)
                    .into(),
                Some(p) => {
                    let pid = p.id.clone();
                    let sort = self.playlist_sort_cached(&pid);
                    let ordered = self.playlist_ordered_tracks(&p);
                    // Sort control (Favorites too, with its own picks):
                    // sort icon + current sort in the quiet button family.
                    // The open card floats from this button (dropdown
                    // overlay), never from the cursor. Fixed width
                    // (longest pick) so the `...` trigger never shifts
                    // when the pick changes.
                    let sort_button: iced::Element<'_, Message> = {
                        // Same pill as Shuffle and the search field.
                        let face: iced::Element<'_, Message> = button(
                            row![
                                btn_icon("arrow-up-down", 13.0, tk().text_muted),
                                btn_text(sort.label(), 13),
                            ]
                            .spacing(6)
                            .align_y(iced::alignment::Vertical::Center)
                            .width(Fill)
                            .height(Fill),
                        )
                        .style(ghost_button)
                        .on_press(Message::OpenSelectMenu(SelectMenu::Sort(pid.clone())))
                        .padding([0, 16])
                        .width(iced::Length::Fixed(SORT_BUTTON_W))
                        .height(iced::Length::Fixed(PILL_H))
                        .into();
                        let menu = (self.sort_menu == Some(SelectMenu::Sort(pid.clone())))
                            .then(|| self.select_menu_card(&SelectMenu::Sort(pid.clone()), 220.0));
                        dropdown(face, menu).into()
                    };
                    // Rows: Manual reuses the exact same row visuals as
                    // every other pick at rest (same spacing, no grip,
                    // no dividers); drag arming is invisible. A live drag
                    // holds the origin in the floating ghost and opens one
                    // full-row gap at the commit target (siblings shift to
                    // make room); the row halves pick the slot
                    // without changing any row height.
                    // Search: display-only filter on title/artist. Rows
                    // keep their full-list index, so a click queues the
                    // whole playlist from that song on exactly like the
                    // unfiltered view. Drag reorder pauses while filtered
                    // (a partial list has no honest drop slots).
                    // Hidden explicit songs filter the same way.
                    let q = self.playlist_filter.trim().to_lowercase();
                    let hiding = self.hide_explicit && ordered.iter().any(|t| self.hides_track(t));
                    let filtering = !q.is_empty() || hiding;
                    let list: iced::Element<'_, Message> = if self.page_reloading() {
                        column(self.skeleton_rows(8, SkelRow::SONG))
                            .spacing(2)
                            .into()
                    } else if filtering {
                        let rows: Vec<iced::Element<'_, Message>> = ordered
                            .iter()
                            .enumerate()
                            .filter(|(_, t)| {
                                !self.hides_track(t)
                                    && (t.title.to_lowercase().contains(&q)
                                        || t.artist.to_lowercase().contains(&q))
                            })
                            .map(|(i, t)| self.playlist_track_row(&pid, t, i))
                            .collect();
                        if rows.is_empty() && q.is_empty() {
                            text("").size(1).into()
                        } else if rows.is_empty() {
                            text(self.language.no_songs_for(self.playlist_filter.trim()))
                                .size(12)
                                .color(tk().text_muted)
                                .into()
                        } else {
                            column(rows).spacing(2).into()
                        }
                    } else if sort == PlaylistSort::Manual && ordered.len() >= 2 {
                        // Same drag rows as the queue (row halves, the
                        // held row's gap; nothing shifts).
                        let rows = self.drag_list_rows(
                            DragList::Playlist {
                                len: ordered.len(),
                                held_here: self.pl_drag_id.as_deref() == Some(pid.as_str()),
                            },
                            TRACK_ROW_H,
                            TRACK_ROW_H,
                            |k| self.playlist_manual_row(&pid, &ordered[k], k),
                        );
                        column(rows).spacing(2).into()
                    } else {
                        let rows: Vec<iced::Element<'_, Message>> = ordered
                            .iter()
                            .enumerate()
                            .map(|(i, t)| self.playlist_track_row(&pid, t, i))
                            .collect();
                        column(rows).spacing(2).into()
                    };
                    // Header (YouTube Music style): cover beside a small
                    // label, bold title, count + length, then a round play
                    // button, Shuffle and the playlist search as pills
                    // (the search grows while focused) and the menu. The
                    // sort picker (own lists only) sits right-aligned in
                    // a bar above the songs, so the action row fits.
                    let total: u64 = p.tracks.iter().map(|t| u64::from(self.track_secs(t))).sum();
                    // Every control is PILL_H tall: a true circle for play
                    // and the menu, matching pills for the rest.
                    let mut actions: Vec<iced::Element<'_, Message>> = vec![
                        round_button(
                            btn_icon("play", 18.0, tk().on_accent),
                            accent_button,
                            Message::PlayAll,
                        ),
                        icon_pill_button(
                            "shuffle",
                            self.language.shuffle_label(),
                            Message::PlayAllShuffled,
                        ),
                        self.page_search(
                            &self.language.playlist_filter_placeholder(),
                            &self.playlist_filter,
                            Message::PlaylistFilterChanged,
                            self.pl_search_width(),
                        ),
                    ];
                    let menu_btn: iced::Element<'_, Message> =
                        header_menu_button(Message::OpenPlaylistMenu(p.id.clone()));
                    // Narrow: the menu gets its own line below the row
                    // (the search keeps its width); wider windows keep
                    // it at the end of the one-line action row.
                    let menu_line = if self.pl_menu_own_line() {
                        Some(menu_btn)
                    } else {
                        actions.push(menu_btn);
                        None
                    };
                    // Favorites shows its generated heart cover.
                    let cover_art =
                        |size: f32| -> iced::Element<'_, Message> { self.playlist_cover(&p, size) };
                    // Sync state with YouTube Music (own lists only).
                    #[cfg(feature = "innertube")]
                    let sync_line = self.playlist_sync_line(&p.id);
                    #[cfg(not(feature = "innertube"))]
                    let sync_line: Option<iced::Element<'_, Message>> = None;
                    let info: iced::Element<'_, Message> = column![
                        text(self.language.playlist_label())
                            .size(12)
                            .color(tk().text_muted),
                        text(p.title.clone()).size(34).font(bold_font()),
                        self.playlist_meta_line(&p.id, p.tracks.len(), &fmt_total(total)),
                    ]
                    .push(sync_line)
                    .push(iced::widget::Space::new().height(iced::Length::Fixed(6.0)))
                    // Wraps onto a second line on narrow windows instead
                    // of pushing the menu button off-screen.
                    .push(
                        iced::widget::Row::with_children(actions)
                            .spacing(8)
                            .align_y(iced::alignment::Vertical::Center)
                            .wrap()
                            .vertical_spacing(8),
                    )
                    .push(menu_line.map(|m| {
                        // Same 8px as the row gaps, under the play button.
                        column![
                            iced::widget::Space::new().height(iced::Length::Fixed(4.0)),
                            m
                        ]
                    }))
                    .spacing(4)
                    .width(Fill)
                    .into();
                    let header: iced::Element<'_, Message> = if self.hero_stacked() {
                        column![cover_art(HERO_STACKED_ART), info]
                            .spacing(12)
                            .into()
                    } else {
                        // Title block sits on the cover's bottom edge.
                        row![cover_art(PLAYLIST_COVER_PX), info]
                            .spacing(20)
                            .align_y(iced::alignment::Vertical::Bottom)
                            .into()
                    };
                    let list_bar: iced::Element<'_, Message> =
                        row![iced::widget::Space::new().width(Fill), sort_button]
                            .align_y(iced::alignment::Vertical::Center)
                            .into();
                    column![header, list_bar, list,].spacing(10).into()
                }
            },
            Route::Lyrics(id) => {
                let title = self
                    .find_track(id)
                    .map(|t| format!("{} · {}", t.title, t.artist))
                    .unwrap_or_else(|| id.clone());
                let stepper = self.lyrics_provider_stepper(id, false);
                let content = self.lyrics_content(id, self.content_width());
                column![
                    text(title).size(PAGE_TITLE).font(bold_font()),
                    row![
                        self.play_pill(Message::PlayNow(id.clone())),
                        self.mix_pill(
                            self.language.mix_pill_label(),
                            Message::StartRadio(id.clone())
                        ),
                    ]
                    .spacing(8),
                    stepper,
                    content,
                ]
                .spacing(10)
                .into()
            }
        };
        // Single header source of truth (drawer-open state reuses it so
        // the search bar never vanishes).
        let header = self.header_view();
        // Quick-results popup, YouTube-style: suggestions + top tracks.
        // Enter jumps to the full Search page; picking a track plays now.
        // Rendered at window level (above the drawer), not here.
        // Very wide windows center a capped body so rows stop gluing
        // to the far edges; normal windows stay full bleed.
        let cap = self.content_cap();
        let scrolled: iced::Element<'_, Message> = if self.center_width() > cap {
            scrollable(
                container(container(body).padding(20).width(Fill).max_width(cap))
                    .width(Fill)
                    .align_x(iced::alignment::Horizontal::Center),
            )
            .direction(iced::widget::scrollable::Direction::Vertical(slim_bar()))
            .style(move |t, s| slim_scroll_alpha(t, s, self.scroll_opacity("body")))
            .on_scroll(|v| Message::ScrolledView("body", ScrollView::from_viewport(v)))
            .id(iced::widget::Id::new(BODY_SCROLL_ID))
            .height(Fill)
            .into()
        } else {
            scrollable(container(body).padding(20).width(Fill))
                .direction(iced::widget::scrollable::Direction::Vertical(slim_bar()))
                .style(move |t, s| slim_scroll_alpha(t, s, self.scroll_opacity("body")))
                .on_scroll(|v| Message::ScrolledView("body", ScrollView::from_viewport(v)))
                .id(iced::widget::Id::new(BODY_SCROLL_ID))
                .height(Fill)
                .into()
        };
        column![header, scrolled,].spacing(4).into()
    }

    /// Search popup content, if the gate holds (window-level layer above
    /// the drawer; dismissed by scrim, Esc, navigation, or any action).
    pub(crate) fn suggest_popup(&self) -> Option<iced::Element<'_, Message>> {
        use iced::widget::{button, column, container, row, text};
        use iced::Fill;
        if !self.suggest_open() {
            return None;
        }
        {
            // Pasted link / id / `@name`: what it names heads the popup
            // (row 0 highlighted by default since Enter plays or opens
            // it); skeleton rows hold its place while it loads.
            let lo = self.link_hits.len();
            let kind = yutu_core::parse_music_link(&self.search_query).map(|l| l.kind);
            let hint = match kind {
                Some(yutu_core::LinkKind::ArtistSearch) => self.language.artist_search_hint(),
                Some(yutu_core::LinkKind::Video) => self.language.link_hint(),
                _ => self.language.link_hint_open(),
            };
            let hint_line = |hint: String| -> iced::Element<'_, Message> {
                text(hint).size(11).color(tk().text_muted).into()
            };
            let link_rows: Vec<iced::Element<'_, Message>> = if !self.link_hits.is_empty() {
                let mut rows = vec![hint_line(hint)];
                for (i, hit) in self.link_hits.iter().enumerate() {
                    let picked = match self.suggest_idx {
                        None => i == 0,
                        Some(k) => k == i,
                    };
                    rows.push(self.suggest_hit_row("suggest-link", &hit.as_hit(), picked));
                }
                rows
            } else if self.link_loading() {
                let n = if kind == Some(yutu_core::LinkKind::ArtistSearch) {
                    3
                } else {
                    1
                };
                let mut rows = vec![hint_line(hint)];
                rows.extend((0..n).map(|i| self.suggest_skeleton_row(i)));
                rows
            } else if self.link_missing {
                vec![hint_line(self.language.link_not_found())]
            } else {
                Vec::new()
            };
            let sug_rows: Vec<iced::Element<'_, Message>> = self
                .suggest
                .iter()
                .enumerate()
                .map(|(i, sug)| {
                    // Account search history: clock icon plus a trash
                    // button that removes it from the account.
                    let history = self.history_tokens.contains_key(sug);
                    let pick = row_button(
                        row![
                            btn_icon(
                                if history { "history" } else { "search" },
                                13.0,
                                tk().text_muted
                            ),
                            btn_text(sug.clone(), 13).width(Fill),
                        ]
                        .spacing(8)
                        .align_y(iced::alignment::Vertical::Center),
                    )
                    .style(if self.suggest_idx == Some(lo + i) {
                        selected_row
                    } else {
                        hover_row
                    })
                    .on_press(Message::PickSuggestion(sug.clone()))
                    .padding(5)
                    .width(Fill);
                    if !history {
                        return pick.into();
                    }
                    row![
                        pick,
                        button(btn_icon("trash", 13.0, tk().text_muted))
                            .style(icon_hover)
                            .on_press(Message::RemoveSearchHistory(sug.clone()))
                            .padding(5),
                    ]
                    .spacing(4)
                    .align_y(iced::alignment::Vertical::Center)
                    .into()
                })
                .collect();
            let top: Vec<iced::Element<'_, Message>> = self
                .popup_hits()
                .iter()
                .enumerate()
                .map(|(i, hit)| {
                    let k = lo + self.suggest.len() + i;
                    self.suggest_hit_row("suggest", hit, self.suggest_idx == Some(k))
                })
                .collect();
            let has_query_rows = !sug_rows.is_empty() || !top.is_empty();
            let progress: Option<iced::Element<'_, Message>> = if self.searching {
                Some(
                    text(self.language.searching_short())
                        .size(11)
                        .color(tk().text_muted)
                        .into(),
                )
            } else if has_query_rows
                && self.link_hits.is_empty()
                && !self.search_query.trim().is_empty()
            {
                // With a link row on top, Enter acts on it: the "Enter
                // for all results" hint would lie.
                Some(
                    text(self.language.suggest_hint())
                        .size(11)
                        .color(tk().text_muted)
                        .into(),
                )
            } else {
                None
            };
            let mut parts: Vec<iced::Element<'_, Message>> = Vec::new();
            if !link_rows.is_empty() {
                parts.push(column(link_rows).spacing(6).into());
            }
            if !sug_rows.is_empty() {
                parts.push(column(sug_rows).spacing(0).into());
            }
            if let Some(p) = progress {
                parts.push(p);
            }
            if !top.is_empty() {
                parts.push(column(top).spacing(2).into());
            }
            Some(
                container(column(parts).spacing(6))
                    .style(card_bg)
                    .padding(10)
                    .into(),
            )
        }
    }

    pub fn view(&self) -> iced::Element<'_, Message> {
        #[cfg(feature = "debug-panel")]
        let t0 = std::time::Instant::now();
        // Visualizers drawn in this frame set it again (`live_vis.rs`).
        self.live_vis_drawn.set(false);
        let el = self.view_inner();
        #[cfg(feature = "debug-panel")]
        self.view_build_ms.set(t0.elapsed().as_secs_f32() * 1000.0);
        el
    }

    /// Windowed layout (panels, header, player bar), plus the search
    /// popup layers when they belong to the whole window.
    #[allow(clippy::type_complexity)]
    fn main_base(
        &self,
    ) -> (
        iced::Element<'_, Message>,
        Option<(iced::Element<'_, Message>, iced::Element<'_, Message>)>,
    ) {
        use iced::widget::{column, container, mouse_area, row, Row, Stack};
        use iced::Fill;
        // The drawer covers the center body only: header (search) stays
        // visible at all times. Fully open it replaces the body so
        // nothing behind scrolls or clicks.
        // Fullscreen Now Playing slides the panels, header and player
        // bar away (`chrome` 1 -> 0) inside this same tree, so nothing
        // rebuilds and the lyrics keep their scroll.
        let chrome = self.np_chrome();
        let center_body: iced::Element<'_, Message> = if self.drawer_anim > 0.98 {
            iced::widget::column![
                reveal(self.header_view(), chrome, Axis::Vertical, Keep::End),
                self.drawer_body_layer()
            ]
            .spacing(4.0 * chrome)
            .into()
        } else if self.drawer_anim > 0.02 {
            Stack::with_children(vec![self.center_view(), self.drawer_layer()]).into()
        } else {
            self.center_view()
        };
        let center: iced::Element<'_, Message> =
            container(center_body).width(Fill).height(Fill).into();
        // Panel slots: push modes reserve the animated panel (the
        // collapsed rail always keeps its strip, even when empty),
        // Medium reserves the rail and floats the expanded panel above,
        // Narrow reserves nothing (drawers only).
        let mut main_children: Vec<iced::Element<'_, Message>> = Vec::with_capacity(3);
        let swapped = self.library_right();
        let left_slot = self.sidebar_slot_w();
        let right_slot = self.right_slot_w();
        // The theme may swap the panels' sides (`layout.library`).
        // Each panel slides out past its own window edge.
        fn slot(
            panel: iced::Element<'_, Message>,
            chrome: f32,
            keep: Keep,
        ) -> iced::Element<'_, Message> {
            reveal(panel, chrome, Axis::Horizontal, keep).into()
        }
        if swapped && right_slot > 0.0 {
            main_children.push(slot(
                self.right_panel_view_at(right_slot),
                chrome,
                Keep::End,
            ));
        } else if !swapped && left_slot > 0.0 {
            main_children.push(slot(self.sidebar_view_at(left_slot), chrome, Keep::End));
        }
        main_children.push(center);
        if swapped && left_slot > 0.0 {
            main_children.push(slot(self.sidebar_view_at(left_slot), chrome, Keep::Start));
        } else if !swapped && right_slot > 0.0 {
            main_children.push(slot(
                self.right_panel_view_at(right_slot),
                chrome,
                Keep::Start,
            ));
        }
        let row_layer = Row::with_children(main_children)
            .spacing(panel_gap() * chrome)
            .height(Fill);
        let main = self.with_panel_overlays(row_layer.into());
        // Search popup above everything in the center (including the
        // drawer), below the context menu. The scrim wraps a hole the
        // exact size of the input pill (shared geometry, so only the
        // input stays clickable); anything else outside dismisses like
        // a context menu.
        let popup_layers = |hole_h: f32, shift: f32| {
            let popup = self.suggest_popup()?;
            // Shared pill edges: popup width always matches the input.
            let (pop_left, pop_w) = self.search_pill_geom();
            let pop_left = (pop_left - shift).max(0.0);
            // Header band height (from the layer's top): the pill sits
            // inside it, the popup starts right below it.
            let hole = hole_h;
            let dismiss = |w: iced::Length, h: iced::Length| {
                mouse_area(iced::widget::Space::new().width(w).height(h))
                    .on_press(Message::CloseSuggest)
                    .on_right_press(Message::CloseSuggest)
                    .on_enter(Message::ClearHovers)
                    .on_exit(Message::ClearHovers)
                    .interaction(iced::mouse::Interaction::Idle)
            };
            let suggest_scrim: iced::Element<'_, Message> = container(column![
                row![
                    dismiss(iced::Length::Fixed(pop_left), iced::Length::Fixed(hole)),
                    // Pill hole: passive space, clicks reach the input.
                    iced::widget::Space::new()
                        .width(iced::Length::Fixed(pop_w))
                        .height(iced::Length::Fixed(hole)),
                    dismiss(iced::Length::Fill, iced::Length::Fixed(hole)),
                ]
                .height(iced::Length::Fixed(hole)),
                dismiss(iced::Length::Fill, iced::Length::Fill),
            ])
            .width(Fill)
            .height(Fill)
            .into();
            let suggest_placed: iced::Element<'_, Message> = container(column![
                iced::widget::Space::new().height(iced::Length::Fixed(hole)),
                row![
                    iced::widget::Space::new().width(iced::Length::Fixed(pop_left)),
                    container(popup).width(iced::Length::Fixed(pop_w)),
                ],
            ])
            .width(Fill)
            .height(Fill)
            .into();
            Some((suggest_scrim, suggest_placed))
        };
        let (side, top, gap) = density_pads();
        // The header band is 50px tall under the window's top padding.
        const HEADER_BAND_H: f32 = 50.0;
        let on_top = self.player_on_top();
        let mut window_popup = None;
        // With the player bar on top the popup lives in the body (a
        // fixed Stack either way, so opening it never resets scrolls),
        // since the bar's height above it is not known here.
        let main: iced::Element<'_, Message> = if on_top {
            let (scrim, placed) = match popup_layers(HEADER_BAND_H, side) {
                Some((a, b)) => (a, b),
                None => (
                    iced::widget::Space::new().into(),
                    iced::widget::Space::new().into(),
                ),
            };
            Stack::with_children(vec![main, scrim, placed])
                .width(Fill)
                .height(Fill)
                .into()
        } else {
            window_popup = popup_layers(top + HEADER_BAND_H, 0.0);
            main
        };
        // Import banner first (in-flow, pushes content down): `None`
        // when idle, so the layout is untouched outside imports.
        #[cfg(feature = "innertube")]
        let banner = self.import_banner_view();
        #[cfg(not(feature = "innertube"))]
        let banner: Option<iced::Element<'_, Message>> = None;
        // The player bar slides off its window edge in fullscreen Now
        // Playing (hidden once gone: the hover bar takes over).
        let player: iced::Element<'_, Message> = if chrome > 0.0 {
            self.player_view()
        } else {
            iced::widget::Space::new().into()
        };
        let keep = if on_top { Keep::End } else { Keep::Start };
        let player: iced::Element<'_, Message> =
            reveal(player, chrome, Axis::Vertical, keep).into();
        let mut base_children: Vec<iced::Element<'_, Message>> = Vec::new();
        let mut player = Some(player);
        if on_top {
            base_children.extend(player.take());
        }
        if let Some(banner) = banner {
            base_children.push(banner);
        }
        base_children.push(main);
        base_children.extend(player.take());
        let base: iced::Element<'_, Message> = container(
            iced::widget::Column::with_children(base_children)
                .spacing(gap * chrome)
                .height(Fill),
        )
        // Roomier top padding so the header never hugs the window
        // edge (sides/bottom stay tight).
        .padding(iced::Padding {
            top: self.np_top_pad(top),
            left: self.np_edge_pad(),
            right: self.np_edge_pad(),
            bottom: self.np_edge_pad(),
        })
        .into();
        // macOS (no title bar): the blank strip along the window's top
        // edge moves the window. Always the same Stack, even once
        // fullscreen Now Playing shrinks the strip away.
        let base = if MAC_TITLEBAR {
            let strip_h = self.np_top_pad(top);
            Stack::with_children(vec![
                base,
                column![window_drag_area(
                    iced::widget::Space::new()
                        .width(Fill)
                        .height(iced::Length::Fixed(strip_h))
                )]
                .width(Fill)
                .into(),
            ])
            .width(Fill)
            .height(Fill)
            .into()
        } else {
            base
        };
        (base, window_popup)
    }

    /// Fullscreen Now Playing's player bar: slides up from the bottom
    /// window edge while the cursor is near it, back down after. Gone
    /// at once while a song is dragged: it would cover the bottom drop
    /// slots and swallow their hover halves.
    fn np_fs_bar_layer(&self) -> iced::Element<'_, Message> {
        use iced::widget::{column, container, Space};
        use iced::Fill;
        if self.np_fs_bar <= 0.0 || self.song_drag_held() {
            return Space::new().into();
        }
        let (side, _, _) = density_pads();
        let bar = container(self.player_view()).padding(iced::Padding {
            top: 0.0,
            left: side,
            right: side,
            bottom: side,
        });
        column![
            Space::new().height(Fill),
            reveal(
                bar,
                ease_out_cubic(self.np_fs_bar),
                Axis::Vertical,
                Keep::Start
            ),
        ]
        .width(Fill)
        .height(Fill)
        .into()
    }

    pub(crate) fn view_inner(&self) -> iced::Element<'_, Message> {
        use iced::widget::{column, container, mouse_area, row, text, Stack};
        use iced::Fill;
        set_row_title_chars(row_title_budget(self.content_width()));
        let (base, window_popup) = self.main_base();
        // Background first, then the collection page cover glow (behind
        // every panel: sidebars and the player draw over it), then the
        // app itself.
        let mut layers: Vec<iced::Element<'_, Message>> = vec![self.window_background()];
        // Always one slot (empty when there is no glow): a changing layer
        // count would shift `base` and reset every scroll position in it.
        layers.push(
            self.page_backdrop_layer()
                .unwrap_or_else(|| iced::widget::Space::new().into()),
        );
        layers.push(base);
        // Fullscreen Now Playing's hover player bar: always one slot, so
        // the bar sliding in or out never shifts the layers above.
        layers.push(self.np_fs_bar_layer());
        // Floating drag ghost right above the base (modal layers cover it):
        // `None` unless a drag is live with a known cursor.
        if let Some(ghost) = self.drag_ghost_layer() {
            layers.push(ghost);
        }
        // Search popup above everything in the center (including the
        // drawer), below the context menu (built above: inside the body
        // when the player bar sits on top).
        if let Some((scrim, placed)) = window_popup {
            layers.push(scrim);
            layers.push(placed);
        }
        // Every context menu below shares one width: 300px, or the
        // longest row label of this language on one line.
        let menu_w = menu_width(
            &self.language.context_menu_labels(),
            self.window.map(|s| s.width),
        );
        if let Some(menu_id) = self.context_menu.clone() {
            if let Some(t) = self.find_track(&menu_id) {
                let groups = self.song_menu_groups(&t, true);
                let menu = container(
                    column![
                        row![
                            self.thumb_hero(&t, 56.0),
                            column![
                                text(t.title.clone()).size(16),
                                text(t.artist.clone()).size(12).color(tk().text_muted),
                            ]
                            .spacing(2)
                            .width(Fill),
                        ]
                        .spacing(10)
                        .align_y(iced::alignment::Vertical::Center)
                        .width(Fill),
                        menu_groups(groups),
                    ]
                    .spacing(8),
                )
                .style(card_bg)
                .padding(16)
                .width(menu_w);
                // Dismiss layer: left-click outside closes. No right-press
                // handler, so right-clicks pass through: right-clicking
                // another song moves the menu in one step. The arrow
                // vote still shadows background buttons (cursor only,
                // clicks and right-clicks behave as before).
                let scrim: iced::Element<'_, Message> =
                    mouse_area(container(text("").size(1)).width(Fill).height(Fill))
                        .on_press(Message::CloseContext)
                        .on_enter(Message::ClearHovers)
                        .on_exit(Message::ClearHovers)
                        .interaction(iced::mouse::Interaction::Idle)
                        .into();
                // Cursor-anchored placement (clamped on screen), YTM-style.
                let placed = place_menu(click_shield(menu), self.menu_at);
                layers.push(scrim);
                layers.push(placed);
            }
        }
        // Playlist menu: same frozen-anchor scrim pattern.
        if let Some(pl_id) = self.pl_menu.clone() {
            if let Some(p) = self.find_playlist(&pl_id) {
                let pid3 = p.id.clone();
                // Groups: play, share, manage (dividers between).
                let play_group: Vec<iced::Element<'_, Message>> = vec![
                    menu_item(
                        "play",
                        self.language.play_label(),
                        Message::PlayPlaylist(pid3.clone()),
                    ),
                    menu_item(
                        "shuffle",
                        self.language.shuffle_play(),
                        Message::ShufflePlaylist(pid3.clone()),
                    ),
                    menu_item(
                        "list-plus",
                        self.language.play_next(),
                        Message::PlaylistMenu {
                            id: pid3.clone(),
                            action: PlaylistMenuAction::Next,
                        },
                    ),
                    menu_item(
                        "plus",
                        self.language.add_to_queue(),
                        Message::QueuePlaylist(pid3.clone()),
                    ),
                ];
                let mut share_group: Vec<iced::Element<'_, Message>> = vec![menu_item(
                    "list-plus",
                    self.language.add_to_playlist(),
                    Message::Save(SaveMsg::Open(SaveTarget::Playlist(pid3.clone()))),
                )];
                if pid3 != Self::DOWNLOADED_ID {
                    share_group.push(self.download_collection_item(
                        &self.playlist_download_id(&pid3),
                        Message::PlaylistMenu {
                            id: pid3.clone(),
                            action: PlaylistMenuAction::Download,
                        },
                    ));
                }
                // Only lists that live on YouTube Music have a link
                // (local shells and Favorites hide the entry).
                if let Some(url) = yutu_core::share::playlist_link(&pid3) {
                    share_group.push(menu_item(
                        "link",
                        self.language.copy_link(),
                        Message::CopyLink(url),
                    ));
                }
                // Export works for every list, Favorites included (the
                // save dialog ships with the online build only).
                #[cfg(feature = "innertube")]
                share_group.push(menu_item(
                    "file-down",
                    self.language.export_playlist_csv(),
                    Message::ExportPlaylist(pid3.clone()),
                ));
                let mut manage_group: Vec<iced::Element<'_, Message>> = Vec::new();
                // Sync with YouTube Music: upload a device-only list
                // (signed in only), or stop syncing a synced one.
                #[cfg(feature = "innertube")]
                match self.playlist_sync_state(&pid3) {
                    Some(PlaylistSyncState::Local) if self.signed_in() => {
                        manage_group.push(menu_item(
                            "cloud-upload",
                            self.language.upload_playlist(),
                            Message::UploadPlaylist(pid3.clone()),
                        ))
                    }
                    Some(PlaylistSyncState::Synced) => manage_group.push(menu_item(
                        "cloud-off",
                        self.language.stop_playlist_sync(),
                        Message::StopPlaylistSync(pid3.clone()),
                    )),
                    _ => {}
                }
                if !Self::is_builtin_playlist(&pid3) {
                    manage_group.push(menu_item(
                        "pencil",
                        self.language.rename_playlist(),
                        Message::RequestRenamePlaylist(pid3.clone()),
                    ));
                    manage_group.push(menu_item(
                        "trash",
                        self.language.delete_playlist(),
                        Message::RequestDeletePlaylist(pid3.clone()),
                    ));
                }
                let pl_groups = vec![play_group, share_group, manage_group];
                // Focal header: the playlist's own cover (mosaic).
                let pl_art: iced::Element<'_, Message> = self.playlist_cover(&p, 56.0);
                let pl_menu = container(
                    column![
                        row![
                            pl_art,
                            column![
                                text(p.title.clone()).size(16),
                                text(self.language.playlist_sub(p.tracks.len()))
                                    .size(12)
                                    .color(tk().text_muted),
                            ]
                            .spacing(2)
                            .width(Fill),
                        ]
                        .spacing(10)
                        .align_y(iced::alignment::Vertical::Center)
                        .width(Fill),
                        menu_groups(pl_groups),
                    ]
                    .spacing(8),
                )
                .style(card_bg)
                .padding(16)
                .width(menu_w);
                let pl_scrim: iced::Element<'_, Message> =
                    mouse_area(container(text("").size(1)).width(Fill).height(Fill))
                        .on_press(Message::CloseContext)
                        .on_enter(Message::ClearHovers)
                        .on_exit(Message::ClearHovers)
                        .interaction(iced::mouse::Interaction::Idle)
                        .into();
                let pl_placed = place_menu(click_shield(pl_menu), self.menu_at);
                layers.push(pl_scrim);
                layers.push(pl_placed);
            }
        }
        // Selector scrim while any dropdown menu is open (the open card
        // floats from its button via the dropdown overlay): press
        // dismisses, hovers stay frozen underneath like the other menus.
        if self.sort_menu.is_some() {
            let sort_scrim: iced::Element<'_, Message> =
                mouse_area(container(text("").size(1)).width(Fill).height(Fill))
                    .on_press(Message::CloseContext)
                    .on_enter(Message::ClearHovers)
                    .on_exit(Message::ClearHovers)
                    .interaction(iced::mouse::Interaction::Idle)
                    .into();
            layers.push(sort_scrim);
        }
        // Collection menu: same frozen-anchor scrim pattern. Search hits resolve live (results may have moved on
        // since the menu opened, and then nothing renders); home album
        // groups resolve against the catalog instead.
        if let Some(menu) = self.coll_menu.clone() {
            let hit: Option<(iced::Element<'_, Message>, String, String)> = match &menu {
                CollectionMenu::Album(id) => {
                    let (title, artist, year) = self.album_menu_info(id);
                    let sub = match year {
                        Some(y) => self.language.album_sub_year(&artist, y),
                        None => self.language.album_sub(&artist),
                    };
                    Some((
                        self.art_thumb(self.album_menu_cover(id).as_deref(), 56.0),
                        title,
                        sub,
                    ))
                }
                // Search/shelf hits carry their photo; the artist page's
                // own menu falls back to the page's name and photo.
                CollectionMenu::Artist(id) => {
                    let (name, photo) = self.artist_name_photo(id);
                    (!name.is_empty()).then(|| {
                        (
                            self.artist_art(photo.as_deref(), 56.0),
                            name,
                            self.language.artist_label(),
                        )
                    })
                }
                CollectionMenu::Playlist(id) => self.remote_playlist_hit(id).map(|p| {
                    (
                        self.playlist_art(&p, 56.0),
                        p.title.clone(),
                        self.language.playlist_sub_full(&p.author, &p.detail),
                    )
                }),
                CollectionMenu::HomeAlbum { album, artist } => self
                    .catalog
                    .values()
                    .find(|t| t.album.as_deref() == Some(album.as_str()) && &t.artist == artist)
                    .map(|t| {
                        // The full tracklist once fetched (menu open
                        // warms it), else the cached songs.
                        let n = self
                            .album_live_tracks(&Self::album_route(album, artist))
                            .map(|v| v.len())
                            .unwrap_or_else(|| {
                                self.catalog
                                    .values()
                                    .filter(|x| {
                                        x.album.as_deref() == Some(album.as_str())
                                            && &x.artist == artist
                                    })
                                    .count()
                            });
                        (
                            self.thumb_hero(t, 56.0),
                            album.clone(),
                            self.language.home_album_sub(artist, n),
                        )
                    }),
            };
            if let Some((art, title, sub)) = hit {
                // Groups: play, library/share, go to + info.
                let mut play: Vec<iced::Element<'_, Message>> = Vec::new();
                let mut library: Vec<iced::Element<'_, Message>> = Vec::new();
                let mut go: Vec<iced::Element<'_, Message>> = Vec::new();
                match menu.clone() {
                    CollectionMenu::Album(id) => {
                        // Every entry from the first frame: one pressed
                        // before the tracklist lands waits for it
                        // (`menu_actions.rs`), never pops in later.
                        let (_, artist, _) = self.album_menu_info(&id);
                        let entry = |action| Message::AlbumMenu {
                            album_id: id.clone(),
                            action,
                        };
                        play.push(menu_item(
                            "play",
                            self.language.play_label(),
                            entry(AlbumMenuAction::Play),
                        ));
                        play.push(menu_item(
                            "shuffle",
                            self.language.shuffle_play(),
                            entry(AlbumMenuAction::Shuffle),
                        ));
                        play.push(menu_item(
                            "plus",
                            self.language.add_to_queue(),
                            entry(AlbumMenuAction::Queue),
                        ));
                        play.push(menu_item(
                            "radio",
                            self.language.start_mix(),
                            entry(AlbumMenuAction::Radio),
                        ));
                        library.push(menu_item(
                            "list-plus",
                            self.language.add_to_playlist(),
                            Message::Save(SaveMsg::Open(SaveTarget::Album(id.clone()))),
                        ));
                        library.push(self.download_collection_item(
                            &self.album_download_id(&id),
                            entry(AlbumMenuAction::Download),
                        ));
                        if !artist.is_empty() {
                            go.push(menu_item(
                                "user-round",
                                self.language.go_to_artist(),
                                Message::OpenArtist(artist),
                            ));
                        }
                        go.push(menu_item(
                            "info",
                            self.language.album_info(),
                            Message::Info(InfoMsg::Open(InfoTarget::Album(id.clone()))),
                        ));
                    }
                    CollectionMenu::Artist(id) => {
                        // Songs may still be on their way: the press
                        // waits for them (never a late entry).
                        play.push(menu_item(
                            "shuffle",
                            self.language.shuffle_play(),
                            Message::ArtistMenu {
                                id: id.clone(),
                                action: ArtistMenuAction::Shuffle,
                            },
                        ));
                        play.push(menu_item(
                            "radio",
                            self.language.start_mix(),
                            Message::ArtistMenu {
                                id: id.clone(),
                                action: ArtistMenuAction::Radio,
                            },
                        ));
                        go.push(menu_item(
                            "info",
                            self.language.artist_info(),
                            Message::Info(InfoMsg::Open(InfoTarget::Artist(id.clone()))),
                        ));
                    }
                    CollectionMenu::Playlist(id) => {
                        play.push(menu_item(
                            "play",
                            self.language.play_label(),
                            Message::PlaySearchPlaylist(id.clone()),
                        ));
                        play.push(menu_item(
                            "shuffle",
                            self.language.shuffle_play(),
                            Message::PlaySearchPlaylistShuffled(id.clone()),
                        ));
                        // Songs not fetched yet: the press waits for
                        // them (never a late entry).
                        play.push(menu_item(
                            "list-plus",
                            self.language.play_next(),
                            Message::PlaylistMenu {
                                id: id.clone(),
                                action: PlaylistMenuAction::Next,
                            },
                        ));
                        play.push(menu_item(
                            "plus",
                            self.language.add_to_queue(),
                            Message::PlaylistMenu {
                                id: id.clone(),
                                action: PlaylistMenuAction::Queue,
                            },
                        ));
                        library.push(menu_item(
                            "list-plus",
                            self.language.add_to_playlist(),
                            Message::Save(SaveMsg::Open(SaveTarget::Playlist(id.clone()))),
                        ));
                        library.push(self.download_collection_item(
                            &self.playlist_download_id(&id),
                            Message::PlaylistMenu {
                                id: id.clone(),
                                action: PlaylistMenuAction::Download,
                            },
                        ));
                    }
                    CollectionMenu::HomeAlbum { album, artist } => {
                        play.push(menu_item(
                            "play",
                            self.language.play_label(),
                            Message::PlayHomeAlbum {
                                album: album.clone(),
                                artist: artist.clone(),
                            },
                        ));
                        play.push(menu_item(
                            "shuffle",
                            self.language.shuffle_play(),
                            Message::ShuffleHomeAlbum {
                                album: album.clone(),
                                artist: artist.clone(),
                            },
                        ));
                        play.push(menu_item(
                            "plus",
                            self.language.add_to_queue(),
                            Message::QueueHomeAlbum {
                                album: album.clone(),
                                artist: artist.clone(),
                            },
                        ));
                        if let Some(seed) = self
                            .catalog
                            .values()
                            .find(|t| {
                                t.album.as_deref() == Some(album.as_str()) && t.artist == *artist
                            })
                            .map(|t| t.id.clone())
                        {
                            play.push(menu_item(
                                "radio",
                                self.language.start_mix(),
                                Message::StartRadio(seed),
                            ));
                        }
                        let route = Self::album_route(&album, &artist);
                        library.push(self.download_collection_item(
                            &self.album_download_id(&route),
                            Message::AlbumMenu {
                                album_id: route,
                                action: AlbumMenuAction::Download,
                            },
                        ));
                        if !artist.is_empty() {
                            go.push(menu_item(
                                "user-round",
                                self.language.go_to_artist(),
                                Message::OpenArtist(artist.clone()),
                            ));
                        }
                        go.push(menu_item(
                            "info",
                            self.language.album_info(),
                            Message::Info(InfoMsg::Open(InfoTarget::Album(Self::album_route(
                                &album, &artist,
                            )))),
                        ));
                    }
                }
                // Albums always offer it: a route without a known
                // browse id resolves on press (`menu_actions.rs`).
                let link = match &menu {
                    CollectionMenu::Album(id) => (!id.is_empty()).then(String::new),
                    CollectionMenu::Artist(id) => self.artist_share_link(id),
                    CollectionMenu::Playlist(id) => yutu_core::share::playlist_link(id),
                    CollectionMenu::HomeAlbum { album, artist } => {
                        self.album_share_link(&Self::album_route(album, artist))
                    }
                };
                if let Some(url) = link {
                    let msg = match &menu {
                        CollectionMenu::Album(id) => Message::AlbumMenu {
                            album_id: id.clone(),
                            action: AlbumMenuAction::CopyLink,
                        },
                        _ => Message::CopyLink(url),
                    };
                    library.push(menu_item("link", self.language.copy_link(), msg));
                }
                // Signed in: the artist page's hide-recommendations
                // toggle, shown at once (a press before the page lands
                // waits for its token; thumbs-down filled while hidden).
                if let CollectionMenu::Artist(id) = &menu {
                    if self.signed_in() {
                        let hidden = self
                            .artist_page(id)
                            .and_then(|p| p.actions.recs.as_ref())
                            .is_some_and(|r| r.hidden);
                        let (color, label) = if hidden {
                            (tk().accent, self.language.recommend_again())
                        } else {
                            (tk().text, self.language.dont_recommend())
                        };
                        library.push(menu_row(
                            thumbs_down_icon(hidden, 14.0, color),
                            label,
                            Message::ArtistMenu {
                                id: id.clone(),
                                action: ArtistMenuAction::Recs,
                            },
                        ));
                    }
                }
                let coll_groups = vec![play, library, go];
                let coll_menu = container(
                    column![
                        row![
                            art,
                            column![
                                text(title).size(16),
                                text(sub).size(12).color(tk().text_muted),
                            ]
                            .spacing(2)
                            .width(Fill),
                        ]
                        .spacing(10)
                        .align_y(iced::alignment::Vertical::Center)
                        .width(Fill),
                        menu_groups(coll_groups),
                    ]
                    .spacing(8),
                )
                .style(card_bg)
                .padding(16)
                .width(menu_w);
                let coll_scrim: iced::Element<'_, Message> =
                    mouse_area(container(text("").size(1)).width(Fill).height(Fill))
                        .on_press(Message::CloseContext)
                        .on_enter(Message::ClearHovers)
                        .on_exit(Message::ClearHovers)
                        .interaction(iced::mouse::Interaction::Idle)
                        .into();
                let coll_placed = place_menu(click_shield(coll_menu), self.menu_at);
                layers.push(coll_scrim);
                layers.push(coll_placed);
            }
        }
        // Account menu: a press anywhere else closes it (the card
        // floats from its button via the dropdown overlay).
        if self.account.menu_open {
            layers.push(
                mouse_area(container(text("").size(1)).width(Fill).height(Fill))
                    .on_press(Message::Account(crate::account::AccountMsg::Menu(Some(
                        false,
                    ))))
                    .on_right_press(Message::Account(crate::account::AccountMsg::Menu(Some(
                        false,
                    ))))
                    .on_enter(Message::ClearHovers)
                    .on_exit(Message::ClearHovers)
                    .interaction(iced::mouse::Interaction::Idle)
                    .into(),
            );
        }
        // Settings dialog under every other dialog (the sign-out confirm
        // and the rest open from it). It keeps a fixed slot: the layers
        // under it (menus, tooltips, the status line) come and go, and
        // a dialog that moved in the list would be rebuilt (scroll back
        // to the top, search focus lost, an opening dropdown gone).
        let below = Stack::with_children(std::mem::take(&mut layers))
            .width(Fill)
            .height(Fill)
            .into();
        layers.push(below);
        layers.push(
            self.settings_dialog()
                .unwrap_or_else(|| iced::widget::Space::new().into()),
        );
        // Playlist-delete confirm above everything else: same dimmed
        // frame, scrim/Esc keeps the playlist (safe default).
        if let Some(dialog) = self.playlist_delete_dialog() {
            layers.push(dialog);
        }
        // Playlist-rename dialog above everything else: same dimmed
        // frame, scrim/Esc keeps the old name (safe default).
        if let Some(dialog) = self.playlist_rename_dialog() {
            layers.push(dialog);
        }
        // New-playlist dialog: same dimmed frame, scrim/Esc cancels.
        if let Some(dialog) = self.new_playlist_dialog() {
            layers.push(dialog);
        }
        // Self-update modal above everything else: same dimmed frame,
        // scrim/Esc dismisses for this session (safe default).
        if let Some(dialog) = self.update_dialog() {
            layers.push(dialog);
        }
        // Sign-out confirm above everything else: same dimmed frame,
        // scrim/Esc stays signed in (safe default).
        #[cfg(feature = "innertube")]
        if let Some(dialog) = self.signout_dialog() {
            layers.push(dialog);
        }
        // Add to playlist dialog: scrim/Esc/Done closes it.
        if let Some(dialog) = self.save_dialog() {
            layers.push(dialog);
        }
        // Info dialog (song, album, artist): scrim/Esc closes it.
        if let Some(dialog) = self.info_dialog() {
            layers.push(dialog);
        }
        // Recognize song: scrim/Esc closes it (a run stops).
        #[cfg(feature = "recognize")]
        if let Some(dialog) = self.recognize_dialog() {
            layers.push(dialog);
        }
        // Cast picker on top: scrim/Esc closes it, nothing changes.
        #[cfg(feature = "cast")]
        if let Some(dialog) = self.cast_dialog() {
            layers.push(dialog);
        }
        // Library choice above everything else (Esc closes it first):
        // scrim/Esc cancels the import, nothing is cleared.
        #[cfg(feature = "innertube")]
        if let Some(dialog) = self.import_choice_dialog() {
            layers.push(dialog);
        }
        // Always a Stack (even with one layer): flipping between bare
        // content and Stack would rebuild all widget state (search focus
        // and cursor included) every time a popup appears or vanishes.
        Stack::with_children(layers).into()
    }

    /// Collection page cover glow at window level: a band across the
    /// whole window top (sidebars and header draw over it) that scrolls
    /// away with the page body, fading into the app background. `None`
    /// off collection pages, before the backdrop is decoded, or once it
    /// has scrolled out of view.
    pub(crate) fn page_backdrop_layer(&self) -> Option<iced::Element<'_, Message>> {
        use iced::widget::{container, image, pin, Space, Stack};
        use iced::Fill;
        // A live Windows backdrop replaces the glow (its fade would end
        // in a see-through color and leave the band's edge showing).
        if live_backdrop().is_some() {
            return None;
        }
        let handle = self.page_backdrop_handle()?;
        let scroll = self.scroll_offsets.get("body").copied().unwrap_or(0.0);
        if scroll >= PAGE_BACKDROP_H {
            return None;
        }
        let mut layers: Vec<iced::Element<'_, Message>> = vec![image(handle)
            .content_fit(iced::ContentFit::Cover)
            .filter_method(image::FilterMethod::Linear)
            .opacity(PAGE_BACKDROP_OPACITY)
            .width(Fill)
            .height(Fill)
            .into()];
        // The lava lamp blobs drift over the glow (`lava.rs`).
        if let Some(lava) = self.page_lava() {
            layers.extend(lava.layers(
                self.lava_t,
                self.window_w(),
                PAGE_BACKDROP_H,
                PAGE_BACKDROP_OPACITY,
            ));
        }
        layers.push(
            container(Space::new())
                .style(page_backdrop_veil({
                    let p = &self.active_theme().palette;
                    backdrop_veil_floor(
                        self.page_backdrop_tone(),
                        p.text,
                        p.window,
                        PAGE_BACKDROP_OPACITY,
                    )
                }))
                .width(Fill)
                .height(Fill)
                .into(),
        );
        let band: iced::Element<'_, Message> = container(
            Stack::with_children(layers)
                .width(Fill)
                .height(iced::Length::Fixed(PAGE_BACKDROP_H)),
        )
        .clip(true)
        .width(Fill)
        .height(iced::Length::Fixed(PAGE_BACKDROP_H))
        .into();
        Some(pin(band).y(-scroll).width(Fill).height(Fill).into())
    }

    /// Now Playing sheet (shared by the sliding and fully open layers):
    /// the cover's colors stretched into soft blobs behind the content,
    /// darkened toward the bottom so lyrics stay readable. Falls back to
    /// the plain card surface until the backdrop is ready.
    pub(crate) fn drawer_sheet(&self) -> iced::Element<'_, Message> {
        use crate::np_tabs::faded;
        use iced::widget::{button, column, container, image, row, text, Space, Stack};
        use iced::Fill;
        // Fullscreen hides the header's tabs and fullscreen button
        // until the cursor nears the top (collapse and the options
        // menu always show).
        // Two columns: the tabs sit at the top right, before the
        // buttons (stacked, they stay between the hero and the body).
        let header_tabs: iced::Element<'_, Message> = if self.drawer_open && self.np_two_col() {
            container(self.np_tab_bar()).padding([0, 8]).into()
        } else {
            Space::new().into()
        };
        let right_pad = |right: f32| iced::Padding {
            right,
            ..iced::Padding::ZERO
        };
        let content = container(
            column![
                row![
                    button(ctrl_box(btn_icon("chevron-down", 14.0, tk().text)))
                        .style(icon_hover)
                        .on_press(Message::ToggleDrawer)
                        .padding(7),
                    text(self.language.now_playing())
                        .size(13)
                        .color(faded(tk().text_muted, self.np_fs_top))
                        .width(Fill),
                    header_tabs,
                    self.key_hint(
                        button(ctrl_box(btn_icon_alpha(
                            if self.np_fullscreen {
                                "minimize-2"
                            } else {
                                "maximize-2"
                            },
                            14.0,
                            tk().text,
                            self.np_fs_top,
                        )))
                        .style(icon_hover)
                        .on_press(Message::ToggleNpFullscreen)
                        .padding(7),
                        KeyAction::Fullscreen
                    ),
                    self.np_menu_button(),
                ]
                .padding(right_pad(NP_SHEET_PAD))
                .align_y(iced::alignment::Vertical::Center),
                // Wide tabs reach the sheet's edge (`np_panel_w`).
                container(self.drawer_view()).padding(right_pad(if self.np_tab_wide() {
                    0.0
                } else {
                    NP_SHEET_PAD
                })),
            ]
            .spacing(8),
        )
        .padding(iced::Padding {
            right: 0.0,
            ..iced::Padding::new(NP_SHEET_PAD)
        })
        .width(Fill)
        .height(Fill);
        let blur = self.queue.current().and_then(|t| self.track_blur(t));
        let has_glow = blur.is_some();
        // Fixed five slots (surface, glow, blobs, veil, content): a
        // changing layer count would rebuild the content and reset the
        // lyrics scroll on every song change.
        let (glow, veil): (iced::Element<'_, Message>, iced::Element<'_, Message>) = match blur {
            Some(handle) => (
                image(handle)
                    .content_fit(iced::ContentFit::Cover)
                    .filter_method(image::FilterMethod::Linear)
                    .opacity(NP_BACKDROP_OPACITY)
                    .border_radius(self.np_sheet_r())
                    .width(Fill)
                    .height(Fill)
                    .into(),
                container(Space::new())
                    .style(np_backdrop_veil(self.np_sheet_r(), {
                        let p = &self.active_theme().palette;
                        let tones = self.queue.current().and_then(|t| self.track_blur_tone(t));
                        backdrop_veil_floor(tones, p.text, p.surface, NP_BACKDROP_OPACITY)
                    }))
                    .width(Fill)
                    .height(Fill)
                    .into(),
            ),
            None => (Space::new().into(), Space::new().into()),
        };
        // Lava blobs over the glow, clipped to a box inset far enough
        // (0.3 of the corner radius) to stay inside the rounded sheet.
        let blobs: iced::Element<'_, Message> = match self.np_lava().filter(|_| has_glow) {
            Some(lava) => {
                let t = self.lava_t;
                let inset = 0.3 * tk().shape.card;
                container(iced::widget::responsive(move |size| {
                    Stack::with_children(lava.layers(
                        t,
                        size.width,
                        size.height,
                        NP_BACKDROP_OPACITY,
                    ))
                    .width(Fill)
                    .height(Fill)
                    .into()
                }))
                .padding(inset)
                .clip(true)
                .width(Fill)
                .height(Fill)
                .into()
            }
            None => Space::new().into(),
        };
        let layers: Vec<iced::Element<'_, Message>> = vec![
            container(Space::new())
                .style(np_sheet_bg(self.np_sheet_r(), self.np_chrome()))
                .width(Fill)
                .height(Fill)
                .into(),
            glow,
            blobs,
            veil,
            content.into(),
        ];
        Stack::with_children(layers).width(Fill).height(Fill).into()
    }

    /// Now Playing sheet corner radius: the card's, flattening to
    /// square as fullscreen takes the sheet to the window edges.
    pub(crate) fn np_sheet_r(&self) -> f32 {
        tk().shape.card * self.np_chrome()
    }

    /// Now Playing sheet that overlays the center column (drawer slide).
    /// Gated on `drawer_anim` by the caller.
    pub(crate) fn drawer_layer(&self) -> iced::Element<'_, Message> {
        use iced::widget::{column, container};
        use iced::Fill;
        let win_h = self.window.map(|s| s.height).unwrap_or(800.0);
        // The sheet lives in the center column below the header: a fixed
        // top reserve keeps the header (nav + search) always visible, and
        // the sheet runs to the bottom with no trailing gap. The open
        // animation shrinks the sheet upward instead of pushing past the
        // bottom edge, so the column height stays constant mid-glide.
        let center_h = (win_h - 148.0).max(300.0);
        let sheet_h = (center_h - DRAWER_TOP_RESERVE).max(0.0);
        let offset = (1.0 - self.drawer_anim).max(0.0) * sheet_h;
        let sheet = self.drawer_sheet();
        // Spacer plus Fill sheet: bottom leftover is always 0 at rest so
        // the drawer meets the player bar exactly like the sidebars.
        container(column![
            iced::widget::Space::new().height(iced::Length::Fixed(DRAWER_TOP_RESERVE + offset)),
            sheet,
        ])
        .width(Fill)
        .height(Fill)
        .into()
    }

    /// Drawer body without the header reserve (used under the persistent
    /// header when fully open, so no double gap appears).
    pub(crate) fn drawer_body_layer(&self) -> iced::Element<'_, Message> {
        use iced::widget::{column, container};
        use iced::Fill;
        let win_h = self.window.map(|s| s.height).unwrap_or(800.0);
        let center_h = (win_h - 148.0).max(300.0);
        let sheet_h = (center_h - DRAWER_TOP_RESERVE).max(0.0);
        let offset = (1.0 - self.drawer_anim).max(0.0) * sheet_h;
        let sheet = self.drawer_sheet();
        container(column![
            iced::widget::Space::new().height(iced::Length::Fixed(offset)),
            sheet,
        ])
        .width(Fill)
        .height(Fill)
        .into()
    }

    /// A song's menu actions, grouped like YouTube Music (play,
    /// library, go to, removals; `menu_groups` puts dividers between).
    /// Play now hides on the song already playing; the Now Playing
    /// options menu leaves Lyrics out (`with_lyrics`).
    pub(crate) fn song_menu_groups(
        &self,
        t: &Track,
        with_lyrics: bool,
    ) -> Vec<Vec<iced::Element<'_, Message>>> {
        let (heart_color, heart) = if self.liked.contains(&t.id) {
            (tk().accent, self.language.remove_from_favorites())
        } else {
            (tk().text_muted, self.language.add_to_favorites())
        };
        // Grouped like YouTube Music: play, library, go to,
        // then removals (dividers between, `menu_groups`).
        let mut play_group: Vec<iced::Element<'_, Message>> = Vec::new();
        // Play now is pointless on the song already playing.
        if self.queue.current().map(|c| c.id.as_str()) != Some(t.id.as_str()) {
            play_group.push(menu_item(
                "play",
                self.language.play_now(),
                Message::PlayNow(t.id.clone()),
            ));
        }
        play_group.extend([
            menu_item(
                "list-plus",
                self.language.play_next(),
                Message::PlayNext(t.id.clone()),
            ),
            menu_item(
                "plus",
                self.language.add_to_queue(),
                Message::QueueTrack(t.id.clone()),
            ),
            menu_item(
                "radio",
                self.language.start_mix(),
                Message::StartRadio(t.id.clone()),
            ),
        ]);
        let disliked = self.disliked.contains(&t.id);
        let (thumb_color, thumb_label) = if disliked {
            (tk().accent, self.language.recommend_again())
        } else {
            (tk().text_muted, self.language.dont_recommend())
        };
        let mut library_group: Vec<iced::Element<'_, Message>> = vec![
            menu_row(
                heart_icon(self.liked.contains(&t.id), 14.0, heart_color),
                heart,
                Message::Like(t.id.clone()),
            ),
            menu_row(
                thumbs_down_icon(disliked, 14.0, thumb_color),
                thumb_label,
                Message::Dislike(t.id.clone()),
            ),
        ];
        // Playlists open the Add to playlist dialog (search,
        // toggle membership there; the menu closes).
        library_group.push(menu_item(
            "list-plus",
            self.language.add_to_playlist(),
            Message::Save(SaveMsg::Open(SaveTarget::Song(t.id.clone()))),
        ));
        library_group.push(self.download_song_item(&t.id));
        if let Some(url) = yutu_core::share::song_link(&t.id) {
            library_group.push(menu_item(
                "link",
                self.language.copy_link(),
                Message::CopyLink(url),
            ));
        }
        let mut go_group: Vec<iced::Element<'_, Message>> = vec![
            menu_item(
                "disc",
                self.language.go_to_album(),
                Message::OpenTrackAlbum(t.id.clone()),
            ),
            menu_item(
                "user-round",
                self.language.go_to_artist(),
                Message::OpenTrackArtist(t.id.clone()),
            ),
        ];
        if with_lyrics {
            go_group.push(menu_item(
                "mic",
                self.language.lyrics_menu(),
                Message::OpenLyrics(t.id.clone()),
            ));
        }
        go_group.push(menu_item(
            "info",
            self.language.song_info(),
            Message::Info(InfoMsg::Open(InfoTarget::Song(t.id.clone()))),
        ));
        let mut remove_group: Vec<iced::Element<'_, Message>> = Vec::new();
        // Autoplay songs have no menu remove: the queue panel's
        // hover button removes them.
        if self.queue.items().iter().any(|q| q.id == t.id) {
            remove_group.push(menu_item(
                "trash",
                self.language.remove_from_queue(),
                Message::RemoveFromQueue(t.id.clone()),
            ));
        }
        // A queued song other than the one playing can move down to
        // autoplay (while the switch is on).
        let pos = self.queue.position();
        let movable = self.autoplay_enabled
            && cfg!(feature = "innertube")
            && self
                .queue
                .items()
                .iter()
                .enumerate()
                .any(|(i, q)| q.id == t.id && Some(i) != pos);
        if movable {
            remove_group.insert(
                0,
                menu_item(
                    "arrow-down",
                    self.language.move_to_autoplay(),
                    Message::MoveToAutoplay(t.id.clone()),
                ),
            );
        }
        vec![play_group, library_group, go_group, remove_group]
    }
}

/// The player bar's like control: the heart, then a vertical `⋮` that
/// opens the current song's context menu (same menu as right-clicking
/// a row), so both always travel together in the `Like` slot.
/// Volume card width: the widest level ("100" at 12px, measured in the
/// UI font) or the slider's handle, plus the card's side padding.
pub(crate) fn volume_card_width() -> f32 {
    let widest = crate::fonts::text_line_width("100") * 12.0 / 16.0;
    (widest.max(VOLUME_CARD_MIN_CONTENT_W) + 2.0 * 6.0).ceil()
}

/// Laid-out width of one player bar item beside the title (the title
/// fills the rest): art, the heart + menu pair, or one icon button.
fn bar_item_width(item: yutu_core::theme_style::BarItem, art_size: f32) -> f32 {
    use yutu_core::theme_style::BarItem;
    match item {
        BarItem::Art => art_size,
        // Heart and menu: two 30px buttons, 2px apart.
        BarItem::Like => 62.0,
        BarItem::Title => 0.0,
        BarItem::Play => 38.0,
        // `ctrl_box` (18px) plus 7px padding per side.
        _ => 32.0,
    }
}

fn with_bar_more<'a>(heart: iced::Element<'a, Message>, id: &str) -> iced::Element<'a, Message> {
    use iced::widget::{button, row};
    let more = button(ctrl_box(btn_icon(
        "ellipsis-vertical",
        15.0,
        tk().text_muted,
    )))
    .style(icon_hover)
    .on_press(Message::OpenContext(id.to_string()))
    .padding(6);
    row![heart, more]
        .spacing(2)
        .align_y(iced::alignment::Vertical::Center)
        .into()
}

/// macOS header: height of the draggable empty space between the
/// search pill and the account button (no taller than the header's
/// controls, so the band keeps its height).
const MAC_HEADER_DRAG_H: f32 = 40.0;

/// macOS (no title bar): a press moves the main window, a double-click
/// zooms it, like the title bar it replaces.
pub(crate) fn window_drag_area<'a>(
    content: impl Into<iced::Element<'a, Message>>,
) -> iced::Element<'a, Message> {
    iced::widget::mouse_area(content)
        .on_press(Message::DragMainWindow)
        .on_double_click(Message::ZoomMainWindow)
        .into()
}
