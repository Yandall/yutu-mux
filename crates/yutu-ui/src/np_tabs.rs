//! Now Playing tabs, like YouTube Music's player page: Up next (the
//! queue from the current song on, then the autoplay tail), Lyrics
//! (the synced lyrics view), Comments (grayed out when the song has
//! none) and Related (YouTube Music's recommendations for the song).
//! They sit where the lyrics provider stepper used to be; the provider,
//! the romaji switch and the lyrics size moved into the options menu
//! behind the `⋮` button at the sheet's top right.
//!
//! Data comes from `yutu_core::raw_watch_next`: the song's player page
//! tabs are read once per song while Now Playing shows (that answer
//! says whether there are comments), comments and Related only when
//! their tab is open. Offline builds keep Comments grayed out and show
//! nothing related.

#[allow(unused_imports)]
use super::*;
use crate::dropdown::dropdown;
use crate::info::Fetch;
use crate::pointing_slider::pointing_slider;
use crate::row_button::row_button;
use crate::strips::Strip;
use yutu_core::{Comment, CommentsPage, HomeShelf, LibraryStore, Track, WatchTabs};

/// Scroll key and id of the non-lyrics tab bodies.
pub(crate) const NP_TAB_SCROLL: &str = "np-tab";
/// Scroll key of the Related tab's sideways strips.
/// Lyrics size steps (10% each) around the default size.
pub(crate) const LYRICS_SIZE_MIN: i8 = -3;
pub(crate) const LYRICS_SIZE_MAX: i8 = 6;
const LYRICS_SIZE_PREF: &str = "lyrics_size";
/// Options menu card width at least (wider when a label needs it, see
/// [`AppState::np_menu_width`]).
const NP_MENU_W: f32 = 300.0;
/// Widest control beside an options label: the provider stepper (two
/// 22px buttons, the label, 4px gaps), plus the 8px row gap.
const NP_MENU_CONTROL_W: f32 = 2.0 * 22.0 + LYRICS_PROVIDER_LABEL_W + 2.0 * 4.0 + 8.0;
/// Warning icon beside the translate switch (14px glyph, 4px padding,
/// 4px gap).
const NP_TRANSLATE_ICON_W: f32 = 26.0;
/// The translate row's fixed parts: the language button's chevron, gap
/// and padding (14 + 4 + 12), the switch (40) and the gaps around it
/// (4 + 8 row gap).
const NP_TRANSLATE_FIXED_W: f32 = 30.0 + 40.0 + 12.0;
/// Card padding, both sides.
const NP_MENU_PAD_X: f32 = 2.0 * 14.0;
/// The karaoke vocals percent beside its slider ("100%" at 12px).
const NP_KARAOKE_PCT_W: f32 = 36.0;
/// The karaoke row's fixed parts beside the label: the level button's
/// chevron, gap and padding (14 + 4 + 12), the switch (40) and the
/// gaps around it (4 + 8 row gap).
const NP_KARAOKE_FIXED_W: f32 = 30.0 + 40.0 + 12.0;
/// Comment avatar size.
const AVATAR: f32 = 32.0;
/// Estimated pitch of one comment (art sweeps only).
const COMMENT_PITCH: f32 = 96.0;
/// Room between the strip's edge and the picked tab.
const STRIP_PAD: f32 = 3.0;
/// Tab bar height (label row plus the selection line).
pub(crate) const NP_TAB_BAR_H: f32 = 36.0;
/// Height of the tab strip under the lyrics column.
pub(crate) const NP_TAB_STRIP_H: f32 = 30.0;
/// Up next list padding (top and bottom).
const NP_UP_NEXT_PAD: f32 = 8.0;
/// Room above the Autoplay switch heading the autoplay tail.
const NP_AUTOPLAY_HEAD_TOP: f32 = 14.0;
/// Widest column of a Related song shelf.
const RELATED_COL_W: f32 = 380.0;
/// Room right of a Related title row's buttons when the tab runs to the
/// sheet's edge (the items themselves slide all the way).
const RELATED_HEAD_EDGE: f32 = 16.0;
/// Room on each side of a tab label.
const NP_TAB_PAD_X: f32 = 18.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NpTab {
    UpNext,
    #[default]
    Lyrics,
    Comments,
    Related,
}

impl NpTab {
    pub const ALL: [NpTab; 4] = [
        NpTab::UpNext,
        NpTab::Lyrics,
        NpTab::Comments,
        NpTab::Related,
    ];

    /// Control socket name (`ctl np-tab <name>`, `state`).
    pub fn name(self) -> &'static str {
        match self {
            NpTab::UpNext => "up-next",
            NpTab::Lyrics => "lyrics",
            NpTab::Comments => "comments",
            NpTab::Related => "related",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|t| t.name().eq_ignore_ascii_case(name.trim()))
    }
}

#[derive(Debug, Clone)]
pub enum NpTabsMsg {
    /// Open a tab (also reopens a hidden panel).
    Select(NpTab),
    /// A tab bar click: the open tab closes the panel, any other opens.
    Click(NpTab),
    /// The cursor entered (`true`) or left the cover.
    NearFace(bool),
    /// Lyrics size step: `1` bigger, `-1` smaller, `0` default.
    LyricsSize(i8),
    MoreComments,
    TabsLoaded {
        id: String,
        result: Result<WatchTabs, String>,
    },
    CommentsLoaded {
        id: String,
        more: bool,
        result: Result<CommentsPage, String>,
    },
    RelatedLoaded {
        id: String,
        result: Result<Vec<HomeShelf>, String>,
    },
}

/// Tab state for the current song (everything but the tab and the
/// lyrics size resets when the song changes).
#[derive(Default)]
pub(crate) struct NpTabsUi {
    pub(crate) tab: NpTab,
    /// The tab panel is closed (its open tab clicked again): the cover
    /// takes the whole page until a tab is picked.
    pub(crate) hidden: bool,
    /// The cursor is over the cover: its play / pause glyph and heart
    /// show (and in fullscreen the Song / Video switch).
    pub(crate) near_face: bool,
    /// Lyrics size step (see [`LYRICS_SIZE_MIN`]), saved.
    pub(crate) lyrics_size: i8,
    /// Song the fetched data below belongs to.
    pub(crate) song: Option<String>,
    pub(crate) tabs: Option<Fetch<WatchTabs>>,
    pub(crate) comments: Option<Fetch<CommentsPage>>,
    pub(crate) comments_more: bool,
    pub(crate) related: Option<Fetch<Vec<HomeShelf>>>,
}

impl NpTabsUi {
    /// Lyrics text scale factor of the size step.
    pub(crate) fn lyrics_scale(&self) -> f32 {
        1.0 + 0.1 * f32::from(self.lyrics_size)
    }

    pub(crate) fn load_lyrics_size(&mut self, store: &LibraryStore) {
        self.lyrics_size = store
            .get_pref(LYRICS_SIZE_PREF)
            .unwrap_or(None)
            .and_then(|v| v.trim().parse::<i8>().ok())
            .unwrap_or(0)
            .clamp(LYRICS_SIZE_MIN, LYRICS_SIZE_MAX);
    }

    /// The song has comments to show (known once its tabs landed).
    pub(crate) fn comments_available(&self) -> bool {
        matches!(&self.tabs, Some(Fetch::Ready(t)) if t.comments.is_some())
    }

    fn reset_for(&mut self, song: Option<String>) {
        self.song = song;
        self.tabs = None;
        self.comments = None;
        self.comments_more = false;
        self.related = None;
    }
}

impl AppState {
    /// Lyrics tab open in Now Playing: the only time the lyrics follow
    /// scrolls (other tabs own the scroll area).
    pub(crate) fn np_lyrics_open(&self) -> bool {
        self.drawer_open && self.np_tabs.tab == NpTab::Lyrics && !self.np_tabs.hidden
    }

    pub(crate) fn update_np_tabs(&mut self, msg: NpTabsMsg) -> iced::Task<Message> {
        match msg {
            NpTabsMsg::Select(tab) => self.select_np_tab(tab),
            NpTabsMsg::Click(tab) if tab == self.np_tabs.tab && !self.np_tabs.hidden => {
                self.np_tabs.hidden = true;
                self.hovered_queue = None;
                iced::Task::none()
            }
            NpTabsMsg::Click(tab) => self.select_np_tab(tab),
            NpTabsMsg::NearFace(near) => {
                self.np_tabs.near_face = near;
                iced::Task::none()
            }
            NpTabsMsg::LyricsSize(step) => {
                let size = if step == 0 {
                    0
                } else {
                    self.np_tabs
                        .lyrics_size
                        .saturating_add(step.signum())
                        .clamp(LYRICS_SIZE_MIN, LYRICS_SIZE_MAX)
                };
                if size != self.np_tabs.lyrics_size {
                    self.np_tabs.lyrics_size = size;
                    if let Ok(store) = LibraryStore::open(&self.library_path) {
                        let _ = store.set_pref(LYRICS_SIZE_PREF, &size.to_string());
                    }
                    // Every row changed height: re-center the verse.
                    if self.lyrics_follow {
                        self.lyrics_follow_at = None;
                        return self.lyric_follow_task();
                    }
                }
                iced::Task::none()
            }
            NpTabsMsg::MoreComments => self.more_comments_task(),
            NpTabsMsg::TabsLoaded { id, result } => {
                if self.np_tabs.song.as_deref() != Some(id.as_str()) {
                    return iced::Task::none();
                }
                self.np_tabs.tabs = Some(match result {
                    Ok(tabs) => Fetch::Ready(tabs),
                    Err(e) => {
                        yutu_core::app_log::warn("np-tabs", format_args!("player tabs: {e}"));
                        Fetch::Failed
                    }
                });
                iced::Task::none()
            }
            NpTabsMsg::CommentsLoaded { id, more, result } => {
                if self.np_tabs.song.as_deref() != Some(id.as_str()) {
                    return iced::Task::none();
                }
                self.np_tabs.comments_more = false;
                match result {
                    Ok(page) => {
                        match (&mut self.np_tabs.comments, more) {
                            (Some(Fetch::Ready(old)), true) => {
                                old.comments.extend(page.comments);
                                old.more = page.more;
                            }
                            _ => self.np_tabs.comments = Some(Fetch::Ready(page)),
                        }
                        self.first_comments_page()
                    }
                    Err(e) => {
                        yutu_core::app_log::warn("np-tabs", format_args!("comments: {e}"));
                        // A failed next page keeps what landed.
                        if !more {
                            self.np_tabs.comments = Some(Fetch::Failed);
                        }
                        iced::Task::none()
                    }
                }
            }
            NpTabsMsg::RelatedLoaded { id, result } => {
                if self.np_tabs.song.as_deref() != Some(id.as_str()) {
                    return iced::Task::none();
                }
                match result {
                    Ok(shelves) => {
                        // Songs into the catalog (play and menus resolve
                        // ids there), cards into the entity maps.
                        let songs: Vec<Track> =
                            shelves.iter().flat_map(|s| s.songs.clone()).collect();
                        if !songs.is_empty() {
                            self.merge_live_tracks(songs);
                        }
                        for shelf in &shelves {
                            self.register_shelf_items(&shelf.cards, "");
                        }
                        self.np_tabs.related = Some(Fetch::Ready(shelves));
                        self.sweep_visible_art(NP_TAB_SCROLL, true)
                    }
                    Err(e) => {
                        yutu_core::app_log::warn("np-tabs", format_args!("related: {e}"));
                        self.np_tabs.related = Some(Fetch::Failed);
                        iced::Task::none()
                    }
                }
            }
        }
    }

    /// The first comments answer often holds only the header (count,
    /// sort menu) and a token for the comments themselves: follow it
    /// once so the tab never opens empty. Otherwise warm the avatars.
    fn first_comments_page(&mut self) -> iced::Task<Message> {
        if let Some(Fetch::Ready(page)) = &self.np_tabs.comments {
            if page.comments.is_empty() && page.more.is_some() {
                return self.more_comments_task();
            }
        }
        self.sweep_visible_art(NP_TAB_SCROLL, true)
    }

    fn select_np_tab(&mut self, tab: NpTab) -> iced::Task<Message> {
        if tab == NpTab::Comments && !self.np_tabs.comments_available()
            || tab == NpTab::UpNext && !self.np_fullscreen
        {
            return iced::Task::none();
        }
        self.hovered_queue = None;
        let was = self.np_tabs.tab;
        let reopened = std::mem::take(&mut self.np_tabs.hidden);
        if was == tab && !reopened {
            return iced::Task::none();
        }
        self.np_tabs.tab = tab;
        self.scroll_offsets.remove(NP_TAB_SCROLL);
        if tab == NpTab::Lyrics {
            // The lyrics scroll area comes back at the top: follow
            // picks the live verse up again from there.
            self.drawer_scroll = 0.0;
            self.drawer_content_h = None;
            self.lyrics_follow = true;
            self.lyrics_follow_at = None;
            return self.lyric_follow_task();
        }
        let sweep = self.sweep_visible_art(NP_TAB_SCROLL, true);
        if tab == NpTab::UpNext {
            // Played songs sit above: open on the current one.
            return iced::Task::batch([sweep, self.np_up_next_scroll()]);
        }
        sweep
    }

    /// After every update: drop the last song's tab data when the song
    /// changed, and while Now Playing shows start the read the open tab
    /// waits on (the player tabs first: they gray Comments out).
    pub(crate) fn np_tabs_sync(&mut self) -> Option<iced::Task<Message>> {
        let current = self.queue.current().map(|t| t.id.clone());
        if self.np_tabs.song != current {
            self.np_tabs.reset_for(current.clone());
        }
        // Up next lives in fullscreen only (the queue panel shows the
        // queue otherwise).
        if self.np_tabs.tab == NpTab::UpNext && !self.np_fullscreen {
            self.np_tabs.tab = NpTab::Lyrics;
            self.drawer_scroll = 0.0;
            self.drawer_content_h = None;
            self.lyrics_follow = true;
            self.lyrics_follow_at = None;
        }
        let id = current?;
        if !self.drawer_open {
            return None;
        }
        #[cfg(feature = "innertube")]
        {
            let hl = self.language.hl();
            if self.np_tabs.tabs.is_none() {
                if !yutu_core::security::is_valid_video_id(&id) {
                    self.np_tabs.tabs = Some(Fetch::Ready(WatchTabs::default()));
                    return None;
                }
                self.np_tabs.tabs = Some(Fetch::Loading);
                return Some(iced::Task::perform(
                    async move {
                        let result = yutu_core::raw_watch_next::raw_watch_tabs(&id, hl).await;
                        (id, result)
                    },
                    |(id, result)| Message::NpTabs(NpTabsMsg::TabsLoaded { id, result }),
                ));
            }
            let Some(Fetch::Ready(tabs)) = &self.np_tabs.tabs else {
                return None;
            };
            if self.np_tabs.hidden {
                return None;
            }
            match self.np_tabs.tab {
                NpTab::Related if self.np_tabs.related.is_none() => {
                    let Some(browse) = tabs.related.clone() else {
                        self.np_tabs.related = Some(Fetch::Ready(Vec::new()));
                        return None;
                    };
                    self.np_tabs.related = Some(Fetch::Loading);
                    return Some(iced::Task::perform(
                        async move {
                            let result = yutu_core::raw_watch_next::raw_related(&browse, hl).await;
                            (id, result)
                        },
                        |(id, result)| Message::NpTabs(NpTabsMsg::RelatedLoaded { id, result }),
                    ));
                }
                NpTab::Comments if self.np_tabs.comments.is_none() => {
                    let token = tabs.comments.clone()?;
                    self.np_tabs.comments = Some(Fetch::Loading);
                    return Some(Self::comments_task(id, token, false, hl));
                }
                _ => {}
            }
            None
        }
        #[cfg(not(feature = "innertube"))]
        {
            let _ = id;
            if self.np_tabs.tabs.is_none() {
                self.np_tabs.tabs = Some(Fetch::Ready(WatchTabs::default()));
                self.np_tabs.related = Some(Fetch::Ready(Vec::new()));
            }
            None
        }
    }

    #[cfg(feature = "innertube")]
    fn comments_task(
        id: String,
        token: String,
        more: bool,
        hl: &'static str,
    ) -> iced::Task<Message> {
        iced::Task::perform(
            async move {
                let result = yutu_core::raw_watch_next::raw_comments(&token, hl).await;
                (id, result)
            },
            move |(id, result)| Message::NpTabs(NpTabsMsg::CommentsLoaded { id, more, result }),
        )
    }

    /// Next comments page (the "Show more" button).
    fn more_comments_task(&mut self) -> iced::Task<Message> {
        if self.np_tabs.comments_more {
            return iced::Task::none();
        }
        let token = match &self.np_tabs.comments {
            Some(Fetch::Ready(page)) => page.more.clone(),
            _ => None,
        };
        let (Some(token), Some(id)) = (token, self.np_tabs.song.clone()) else {
            return iced::Task::none();
        };
        #[cfg(feature = "innertube")]
        {
            self.np_tabs.comments_more = true;
            Self::comments_task(id, token, true, self.language.hl())
        }
        #[cfg(not(feature = "innertube"))]
        {
            let _ = (token, id);
            iced::Task::none()
        }
    }

    // ---- views ----

    /// Tabs shown right now: Up next only in fullscreen Now Playing
    /// (the queue panel shows it otherwise).
    pub(crate) fn np_tabs_shown(&self) -> Vec<NpTab> {
        NpTab::ALL
            .into_iter()
            .filter(|t| *t != NpTab::UpNext || self.np_fullscreen)
            .collect()
    }

    /// The tab labels, centered, each as wide as its label; only the
    /// open one is underlined. Comments is grayed out (no press) when
    /// the song has none.
    pub(crate) fn np_tab_bar(&self) -> iced::Element<'_, Message> {
        use iced::widget::{button, column, container, row, text, Space};
        use iced::Fill;
        let alpha = self.np_tab_bar_alpha();
        let tabs: Vec<iced::Element<'_, Message>> = self
            .np_tabs_shown()
            .into_iter()
            .map(|tab| {
                let label = self.np_tab_label(tab);
                let selected = self.np_tabs.tab == tab && !self.np_tabs.hidden;
                let enabled = tab != NpTab::Comments || self.np_tabs.comments_available();
                let color = faded(
                    if !enabled {
                        tk().text_disabled
                    } else if selected {
                        tk().text
                    } else {
                        tk().text_muted
                    },
                    alpha,
                );
                // Label width at 13px (the helper measures 16px), plus
                // room on both sides; the underline spans all of it.
                let w = text_line_width(&label) * 13.0 / 16.0 + 2.0 * NP_TAB_PAD_X + 4.0;
                let line = container(Space::new())
                    .style(move |_: &iced::Theme| iced::widget::container::Style {
                        background: selected.then(|| faded(tk().text, alpha).into()),
                        ..Default::default()
                    })
                    .width(Fill)
                    .height(iced::Length::Fixed(2.0));
                let face = column![
                    container(
                        text(label)
                            .size(13)
                            .font(medium_font())
                            .color(color)
                            .wrapping(iced::widget::text::Wrapping::None),
                    )
                    .width(Fill)
                    .height(Fill)
                    .align_x(iced::alignment::Horizontal::Center)
                    .align_y(iced::alignment::Vertical::Center),
                    line,
                ];
                let b = button(face)
                    .style(|_, _| iced::widget::button::Style::default())
                    .padding(0)
                    .width(iced::Length::Fixed(w))
                    .height(Fill);
                let b = if enabled {
                    b.on_press(Message::NpTabs(NpTabsMsg::Click(tab)))
                } else {
                    b
                };
                b.into()
            })
            .collect();
        container(row(tabs).spacing(8).height(Fill))
            .height(iced::Length::Fixed(NP_TAB_BAR_H))
            .into()
    }

    /// The tabs as one strip of equal segments over the lyrics column's corner
    /// (`now_playing.tabs = "bottom"`).
    pub(crate) fn np_tab_strip(&self) -> iced::Element<'_, Message> {
        use iced::widget::{button, container, row, text};
        use iced::Fill;
        let radius = tk().shape.menu.min(8.0);
        let alpha = self.np_tab_bar_alpha();
        // As wide as the longest label needs, all the same.
        let tab_w = self
            .np_tabs_shown()
            .into_iter()
            .map(|tab| button_text_width(&self.np_tab_label(tab), 13.0))
            .fold(0.0, f32::max)
            + 2.0 * NP_TAB_PAD_X
            + 8.0;
        let tabs: Vec<iced::Element<'_, Message>> = self
            .np_tabs_shown()
            .into_iter()
            .map(|tab| {
                let selected = self.np_tabs.tab == tab && !self.np_tabs.hidden;
                let enabled = tab != NpTab::Comments || self.np_tabs.comments_available();
                let color = faded(
                    if !enabled {
                        tk().text_disabled
                    } else if selected {
                        tk().text
                    } else {
                        tk().text_muted
                    },
                    alpha,
                );
                button(
                    container(
                        text(self.np_tab_label(tab))
                            .size(13)
                            .font(medium_font())
                            .color(color)
                            .wrapping(iced::widget::text::Wrapping::None),
                    )
                    .center(Fill)
                    .clip(true),
                )
                .style(move |_, _| iced::widget::button::Style {
                    background: selected.then(|| tk().text.scale_alpha(0.2 * alpha).into()),
                    border: iced::Border::default().rounded((radius - STRIP_PAD).max(0.0)),
                    ..Default::default()
                })
                .padding(0)
                .width(iced::Length::Fixed(tab_w))
                .height(Fill)
                .on_press_maybe(enabled.then_some(Message::NpTabs(NpTabsMsg::Click(tab))))
                .into()
            })
            .collect();
        container(row(tabs).height(Fill))
            .style(move |_: &iced::Theme| iced::widget::container::Style {
                background: Some(
                    blend(tk().surface, tk().text, 0.1)
                        .scale_alpha(0.9 * alpha)
                        .into(),
                ),
                border: iced::Border::default().rounded(radius),
                ..Default::default()
            })
            // The strip shows all around the picked tab: whatever is
            // behind it, the two never run together.
            .padding(STRIP_PAD)
            .height(iced::Length::Fixed(NP_TAB_STRIP_H))
            .into()
    }

    fn np_tab_label(&self, tab: NpTab) -> String {
        match tab {
            NpTab::UpNext => self.language.np_tab_up_next(),
            NpTab::Lyrics => self.language.np_tab_lyrics(),
            NpTab::Comments => self.language.np_tab_comments(),
            NpTab::Related => self.language.np_tab_related(),
        }
    }

    /// Body of the open tab when it is not Lyrics, `col_w` wide.
    pub(crate) fn np_tab_body(&self, col_w: f32) -> iced::Element<'_, Message> {
        match self.np_tabs.tab {
            NpTab::UpNext => self.np_up_next(),
            NpTab::Comments => self.np_comments(),
            NpTab::Related => self.np_related(col_w),
            // Lyrics has its own scroll area (follow, resume pill).
            NpTab::Lyrics => iced::widget::Space::new().into(),
        }
    }

    /// The non-lyrics tab bodies' scroll area (slim scrollbar).
    pub(crate) fn np_tab_scroll<'a>(
        &'a self,
        content: iced::Element<'a, Message>,
    ) -> iced::Element<'a, Message> {
        use iced::widget::scrollable;
        // Wrapped in a container: the lyrics scrollable sits at the
        // same spot, and a fresh widget type there means a fresh
        // scroll offset whenever the tab changes.
        iced::widget::container(
            scrollable(content)
                .direction(scrollable::Direction::Vertical(slim_bar()))
                .style(move |t, s| slim_scroll_alpha(t, s, self.scroll_opacity(NP_TAB_SCROLL)))
                .id(iced::widget::Id::new(NP_TAB_SCROLL))
                .on_scroll(|v| Message::ScrolledView(NP_TAB_SCROLL, ScrollView::from_viewport(v)))
                .height(iced::Fill),
        )
        .height(iced::Fill)
        .into()
    }

    fn np_notice(&self, s: String) -> iced::Element<'_, Message> {
        iced::widget::container(iced::widget::text(s).size(13).color(tk().text_muted))
            .padding([24, 8])
            .width(iced::Fill)
            .align_x(iced::alignment::Horizontal::Center)
            .into()
    }

    /// One song row of the tabs: the app-wide row pattern (art and
    /// title play, heart and `⋮` on hover, right click for the menu).
    fn np_song_row(
        &self,
        scope: &str,
        t: &Track,
        current: bool,
        play: Message,
    ) -> iced::Element<'_, Message> {
        use iced::widget::{container, mouse_area, row, text};
        use iced::Fill;
        let hover_id = track_hover_key(scope, &t.id);
        let hovered = self.hovered_track.as_deref() == Some(hover_id.as_str());
        let (heart, more) = self.song_actions(t, hovered);
        mouse_area(
            container(
                row![
                    self.art_play_button(t, hovered, play.clone()),
                    row_button(Self::btn_track_text_single(
                        &t.title,
                        &t.artist,
                        14,
                        if current { tk().playing } else { tk().text },
                        self.is_explicit(t),
                        None
                    ))
                    .style(row_click)
                    .on_press(play)
                    .padding(4)
                    .width(Fill),
                    text(fmt_len(self.track_secs(t)))
                        .size(11)
                        .color(tk().text_muted),
                    heart,
                    more,
                ]
                .spacing(6)
                .align_y(iced::alignment::Vertical::Center)
                .padding(8),
            )
            .style(glass_row_bg(hovered))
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

    /// Up next: the current song and what follows it in the queue,
    /// then the autoplay tail under its own heading.
    /// Up next: the whole queue (songs already played above the
    /// current one; the tab opens scrolled to it, `np_up_next_scroll`),
    /// drag to reorder like the queue panel, then the autoplay switch
    /// heading the autoplay tail.
    pub(crate) fn np_up_next(&self) -> iced::Element<'_, Message> {
        use iced::widget::{column, container, row, toggler, Space};
        use iced::Fill;
        let n = self.queue.len();
        let pos = self.queue.position().unwrap_or(0);
        let mut rows: Vec<iced::Element<'_, Message>> = Vec::new();
        // Live drags: the held row rides the ghost and a gap opens where
        // it would land; row halves pick the spot (the queue panel's
        // own drag, so release and commit work the same).
        rows.extend(
            self.drag_list_rows(DragList::Queue, TRACK_ROW_H, TRACK_ROW_H, |k| {
                self.np_queue_row(k)
            }),
        );
        if n <= pos + 1 && self.autoplay.is_empty() && self.autoplay_enabled {
            rows.push(self.np_notice(self.language.up_next_empty()));
        }
        rows.push(
            container(
                row![
                    toggler(self.autoplay_enabled)
                        .label(self.language.autoplay())
                        .on_toggle(Message::SetAutoplay)
                        .text_size(13)
                        .style(red_toggle),
                    Space::new().width(Fill),
                ]
                .align_y(iced::alignment::Vertical::Center),
            )
            .padding(iced::Padding {
                top: NP_AUTOPLAY_HEAD_TOP,
                bottom: 4.0,
                left: 8.0,
                right: 8.0,
            })
            .into(),
        );
        rows.extend(
            self.drag_list_rows(DragList::Autoplay, TRACK_ROW_H, TRACK_ROW_H, |i| {
                self.np_auto_row(i)
            }),
        );
        column(rows)
            .spacing(2)
            .padding([NP_UP_NEXT_PAD, 0.0])
            .into()
    }

    /// Up next's scroll offset that puts the current song at the top
    /// (one column: the hero and tab bar sit above the list).
    pub(crate) fn np_up_next_top(&self) -> f32 {
        let y0 = if self.np_two_col() {
            0.0
        } else {
            LYRIC_HERO_H + NP_TAB_BAR_H + 32.0
        };
        let pos = self.queue.position().unwrap_or(0);
        y0 + NP_UP_NEXT_PAD + pos as f32 * ROW_PITCH
    }

    /// Scroll Up next to the current song (when the tab opens).
    pub(crate) fn np_up_next_scroll(&self) -> iced::Task<Message> {
        use iced::advanced::widget::operation::scrollable::{scroll_to, AbsoluteOffset};
        iced::advanced::widget::operate(scroll_to::<Message>(
            iced::widget::Id::new(NP_TAB_SCROLL),
            AbsoluteOffset {
                x: None,
                y: Some(self.np_up_next_top()),
            },
        ))
    }

    /// One queue row of Up next. The whole row is the press target of
    /// the queue drag (`GlobalPress` arms from the hovered row): a
    /// clean click plays it, a drag reorders. The art shows the play
    /// overlay on hover; heart and `⋮` keep their own presses (they
    /// count as the row's remove slot, so pressing them never arms).
    fn np_queue_row(&self, i: usize) -> iced::Element<'_, Message> {
        use iced::widget::{container, mouse_area, row, stack, text};
        use iced::Fill;
        let Some(t) = self.queue.items().get(i) else {
            return iced::widget::Space::new().into();
        };
        let current = self.queue.position() == Some(i);
        let hovered = self.hovered_queue == Some(i) && !self.dragging();
        let art: iced::Element<'_, Message> = if hovered {
            stack![
                self.thumb(t),
                container(icon("play", 14.0, ART_FG))
                    .style(art_dim)
                    .width(iced::Length::Fixed(ROW_ART))
                    .height(iced::Length::Fixed(ROW_ART))
                    .align_x(iced::alignment::Horizontal::Center)
                    .align_y(iced::alignment::Vertical::Center),
            ]
            .into()
        } else {
            self.thumb(t)
        };
        let (heart, more) = self.song_actions(t, hovered);
        let actions: iced::Element<'_, Message> = mouse_area(
            row![heart, more]
                .spacing(6)
                .align_y(iced::alignment::Vertical::Center),
        )
        .on_enter(Message::RemoveHover(Some(i)))
        .on_exit(Message::RemoveExit(i))
        .into();
        mouse_area(
            container(
                row![
                    art,
                    container(Self::track_text_single(
                        &t.title,
                        &t.artist,
                        14,
                        if current { tk().playing } else { tk().text },
                        self.is_explicit(t),
                        None
                    ))
                    .padding(4)
                    .width(Fill),
                    text(fmt_len(self.track_secs(t)))
                        .size(11)
                        .color(tk().text_muted),
                    actions,
                ]
                .spacing(6)
                .align_y(iced::alignment::Vertical::Center)
                .padding(8),
            )
            .style(glass_row_bg(hovered))
            .width(Fill)
            .height(iced::Length::Fixed(TRACK_ROW_H))
            .clip(true)
            .align_y(iced::alignment::Vertical::Center),
        )
        .interaction(iced::mouse::Interaction::Pointer)
        .on_right_press(Message::OpenContext(t.id.clone()))
        .on_enter(Message::PanelHover(i))
        .on_exit(Message::QueueExit(i))
        .into()
    }

    /// One autoplay row of Up next: like [`Self::np_queue_row`] (whole
    /// row arms the drag, a clean click plays it), its heart and `⋮`
    /// keep their own presses.
    fn np_auto_row(&self, i: usize) -> iced::Element<'_, Message> {
        use iced::widget::{container, mouse_area, row, stack, text};
        use iced::Fill;
        let Some(t) = self.autoplay.get(i) else {
            return iced::widget::Space::new().into();
        };
        let hovered = self.hovered_auto == Some(i) && !self.dragging();
        let art: iced::Element<'_, Message> = if hovered {
            stack![
                self.thumb(t),
                container(icon("play", 14.0, ART_FG))
                    .style(art_dim)
                    .width(iced::Length::Fixed(ROW_ART))
                    .height(iced::Length::Fixed(ROW_ART))
                    .align_x(iced::alignment::Horizontal::Center)
                    .align_y(iced::alignment::Vertical::Center),
            ]
            .into()
        } else {
            self.thumb(t)
        };
        let (heart, more) = self.song_actions(t, hovered);
        let actions: iced::Element<'_, Message> = mouse_area(
            row![heart, more]
                .spacing(6)
                .align_y(iced::alignment::Vertical::Center),
        )
        .on_enter(Message::AutoActionsHover(Some(i)))
        .on_exit(Message::AutoActionsHover(None))
        .into();
        mouse_area(
            container(
                row![
                    art,
                    container(Self::track_text_single(
                        &t.title,
                        &t.artist,
                        14,
                        tk().text,
                        self.is_explicit(t),
                        None
                    ))
                    .padding(4)
                    .width(Fill),
                    text(fmt_len(self.track_secs(t)))
                        .size(11)
                        .color(tk().text_muted),
                    actions,
                ]
                .spacing(6)
                .align_y(iced::alignment::Vertical::Center)
                .padding(8),
            )
            .style(glass_row_bg(hovered))
            .width(Fill)
            .height(iced::Length::Fixed(TRACK_ROW_H))
            .clip(true)
            .align_y(iced::alignment::Vertical::Center),
        )
        .interaction(iced::mouse::Interaction::Pointer)
        .on_right_press(Message::OpenContext(t.id.clone()))
        .on_enter(Message::AutoHover(Some(i)))
        .on_exit(Message::AutoExit(i))
        .into()
    }

    /// A queue drag that started in the Up next tab (the ghost and the
    /// edge auto-scroll follow that list instead of the queue panel).
    pub(crate) fn np_drag_list(&self) -> Option<ScrollView> {
        if !self.drawer_open || self.np_tabs.tab != NpTab::UpNext || self.drag.is_none() {
            return None;
        }
        let view = *self.scroll_views.get(NP_TAB_SCROLL)?;
        let p = self.press_snap.as_ref()?.pos?;
        view.bounds.contains(p).then_some(view)
    }

    fn np_comments(&self) -> iced::Element<'_, Message> {
        use iced::widget::{column, container, text};
        use iced::Fill;
        if !self.np_tabs.comments_available() {
            return self.np_notice(self.language.comments_none());
        }
        let page = match &self.np_tabs.comments {
            None | Some(Fetch::Loading) => {
                return self.np_notice(self.language.comments_loading());
            }
            Some(Fetch::Failed) => return self.np_notice(self.language.comments_error()),
            Some(Fetch::Ready(page)) => page,
        };
        if page.comments.is_empty() && page.more.is_none() {
            return self.np_notice(self.language.comments_none());
        }
        let mut rows: Vec<iced::Element<'_, Message>> = Vec::new();
        if let Some(count) = &page.count {
            rows.push(
                text(count.clone())
                    .size(15)
                    .font(medium_font())
                    .color(tk().text)
                    .into(),
            );
        }
        rows.extend(page.comments.iter().map(|c| self.comment_row(c)));
        if self.np_tabs.comments_more || (page.comments.is_empty() && page.more.is_some()) {
            rows.push(self.np_notice(self.language.comments_loading()));
        } else if page.more.is_some() {
            rows.push(
                container(
                    pill_button(self.language.comments_more(), ghost_button)
                        .on_press(Message::NpTabs(NpTabsMsg::MoreComments)),
                )
                .width(Fill)
                .align_x(iced::alignment::Horizontal::Center)
                .into(),
            );
        }
        column(rows).spacing(16).padding([16, 8]).width(Fill).into()
    }

    fn comment_row<'a>(&'a self, c: &'a Comment) -> iced::Element<'a, Message> {
        use iced::widget::{column, row, text};
        use iced::Fill;
        let mut body: Vec<iced::Element<'a, Message>> = Vec::new();
        if let Some(pinned) = &c.pinned {
            body.push(text(pinned.clone()).size(11).color(tk().text_muted).into());
        }
        let author = text(c.author.clone())
            .size(12)
            .font(medium_font())
            .color(if c.by_creator { tk().accent } else { tk().text });
        body.push(
            row![
                author,
                text(c.published.clone()).size(11).color(tk().text_muted),
            ]
            .spacing(8)
            .align_y(iced::alignment::Vertical::Center)
            .into(),
        );
        body.push(text(c.text.clone()).size(14).color(tk().text_body).into());
        let mut meta: Vec<iced::Element<'a, Message>> =
            vec![icon("thumbs-up", 12.0, tk().text_muted)];
        if let Some(likes) = &c.likes {
            meta.push(text(likes.clone()).size(11).color(tk().text_muted).into());
        }
        if let Some(replies) = &c.replies {
            meta.push(
                text(self.language.comment_replies(replies))
                    .size(11)
                    .color(tk().text_muted)
                    .into(),
            );
        }
        body.push(
            row(meta)
                .spacing(6)
                .align_y(iced::alignment::Vertical::Center)
                .into(),
        );
        row![
            self.artist_art(c.avatar_url.as_deref(), AVATAR),
            column(body).spacing(4).width(Fill),
        ]
        .spacing(12)
        .into()
    }

    pub(crate) fn related_strip_id(index: usize) -> String {
        format!("np-strip-{index}")
    }

    fn np_related(&self, col_w: f32) -> iced::Element<'_, Message> {
        use iced::widget::{column, row, text};
        use iced::Fill;
        let shelves = match &self.np_tabs.related {
            None | Some(Fetch::Loading) => return self.np_notice(self.language.related_loading()),
            Some(Fetch::Failed) => return self.np_notice(self.language.related_error()),
            Some(Fetch::Ready(s)) if s.is_empty() => {
                return self.np_notice(self.language.related_none())
            }
            Some(Fetch::Ready(s)) => s,
        };
        let mut sections: Vec<iced::Element<'_, Message>> = Vec::new();
        for (si, shelf) in shelves.iter().enumerate() {
            let mut title_col: Vec<iced::Element<'_, Message>> = Vec::new();
            if let Some(strap) = &shelf.strapline {
                title_col.push(
                    text(sentence_case(strap))
                        .size(12)
                        .color(tk().text_muted)
                        .into(),
                );
            }
            title_col.push(
                text(shelf.title.clone())
                    .size(section_title_size())
                    .font(heading_font(body_font()))
                    .into(),
            );
            let title: iced::Element<'_, Message> = match &shelf.thumbnail_url {
                Some(url) => row![
                    self.artist_art(Some(url.as_str()), 40.0),
                    column(title_col).spacing(2).width(Fill),
                ]
                .spacing(10)
                .align_y(iced::alignment::Vertical::Center)
                .into(),
                None => column(title_col).spacing(2).width(Fill).into(),
            };
            let id = Self::related_strip_id(si);
            let (strip, body) = if shelf.songs.is_empty() {
                let cards: Vec<iced::Element<'_, Message>> = shelf
                    .cards
                    .iter()
                    .map(|item| self.shelf_card_styled(item, "", glass_card_button))
                    .collect();
                let strip = Strip {
                    view_w: col_w,
                    ..self.card_strip_of(id, cards.len())
                };
                let view = self.strip_view(&strip, cards);
                (strip, view)
            } else {
                // Columns of the server's row count sliding sideways,
                // each a little narrower than the tab so the next one
                // peeks in.
                let per_col = usize::from(shelf.rows.clamp(1, 4));
                let shown: Vec<&Track> = self
                    .shown_tracks(&shelf.songs)
                    .into_iter()
                    .map(|(_, t)| t)
                    .collect();
                let width = (col_w - 32.0).clamp(220.0, RELATED_COL_W);
                let cols: Vec<iced::Element<'_, Message>> = shown
                    .chunks(per_col)
                    .enumerate()
                    .map(|(ci, chunk)| {
                        // The heart and menu slots take room too.
                        column(with_column_title_budget(width - 72.0, || {
                            chunk
                                .iter()
                                .enumerate()
                                .map(|(ri, t)| {
                                    self.np_song_row(
                                        &format!("np-r-{si}-{}", ci * per_col + ri),
                                        t,
                                        false,
                                        Message::PlayNow(t.id.clone()),
                                    )
                                })
                                .collect::<Vec<_>>()
                        }))
                        .spacing(2)
                        .width(iced::Length::Fixed(width))
                        .into()
                    })
                    .collect();
                let strip = Strip {
                    id,
                    count: cols.len(),
                    item_w: width,
                    gap: 8.0,
                    height: per_col.min(shown.len()) as f32 * ROW_PITCH + HOME_STRIP_GAP,
                    view_w: col_w,
                };
                let view = self.strip_view(&strip, cols);
                (strip, view)
            };
            let more = shelf.more.as_ref().map(Self::explore_more_message);
            let header = row![title]
                .push(self.strip_controls(Some(&strip), more))
                .spacing(10)
                .padding(iced::Padding::ZERO.right(if self.np_tab_wide() {
                    RELATED_HEAD_EDGE
                } else {
                    0.0
                }))
                .align_y(iced::alignment::Vertical::Center);
            sections.push(column![header, body].spacing(10).into());
        }
        column(sections)
            .spacing(24)
            .padding([16, 0])
            .width(Fill)
            .into()
    }

    /// Art of the open tab with an estimated y each (sweeps fetch the
    /// window around the scroll offset).
    pub(crate) fn np_tab_art_slots(&self) -> Vec<(String, f32)> {
        if !self.drawer_open {
            return Vec::new();
        }
        // One column: the hero sits above the tab body.
        let y0 = if self.np_two_col() {
            0.0
        } else {
            LYRIC_HERO_H + NP_TAB_BAR_H
        };
        match self.np_tabs.tab {
            NpTab::Lyrics => Vec::new(),
            NpTab::UpNext => {
                let items = self.queue.items();
                let mut slots = Self::track_row_slots(items, y0 + NP_UP_NEXT_PAD, ROW_PITCH);
                let auto_y = y0 + NP_UP_NEXT_PAD + items.len() as f32 * ROW_PITCH + 48.0;
                slots.extend(Self::track_row_slots(&self.autoplay, auto_y, ROW_PITCH));
                slots
            }
            NpTab::Comments => match &self.np_tabs.comments {
                Some(Fetch::Ready(page)) => page
                    .comments
                    .iter()
                    .enumerate()
                    .filter_map(|(i, c)| {
                        c.avatar_url
                            .clone()
                            .map(|u| (u, y0 + 40.0 + i as f32 * COMMENT_PITCH))
                    })
                    .collect(),
                _ => Vec::new(),
            },
            NpTab::Related => {
                let Some(Fetch::Ready(shelves)) = &self.np_tabs.related else {
                    return Vec::new();
                };
                let mut slots = Vec::new();
                let mut y = y0 + 16.0;
                for shelf in shelves {
                    y += 50.0;
                    if let Some(u) = &shelf.thumbnail_url {
                        slots.push((u.clone(), y - 40.0));
                    }
                    if shelf.songs.is_empty() {
                        slots.extend(shelf.cards.iter().filter_map(|c| {
                            c.thumbnail_url
                                .as_deref()
                                .map(|u| (yutu_core::hires_thumb_url(u, 544), y))
                        }));
                        y += HOME_CARD_H + HOME_STRIP_GAP;
                    } else {
                        let per_col = usize::from(shelf.rows.clamp(1, 4));
                        for (i, t) in shelf.songs.iter().enumerate() {
                            if let Some(u) = &t.thumbnail_url {
                                let row = (i % per_col) as f32;
                                slots.push((Self::row_art_url(u), y + row * ROW_PITCH));
                            }
                        }
                        y += per_col.min(shelf.songs.len()) as f32 * ROW_PITCH + HOME_STRIP_GAP;
                    }
                    y += 28.0;
                }
                slots
            }
        }
    }

    /// The `⋮` options button at the sheet's top right, with its menu
    /// floating below it while open.
    pub(crate) fn np_menu_button(&self) -> iced::Element<'_, Message> {
        use iced::widget::button;
        let face: iced::Element<'_, Message> =
            button(ctrl_box(btn_icon("ellipsis-vertical", 14.0, tk().text)))
                .style(icon_hover)
                .on_press(Message::OpenSelectMenu(SelectMenu::NowPlaying))
                .padding(7)
                .into();
        let menu = (self.sort_menu == Some(SelectMenu::NowPlaying)).then(|| self.np_menu_card());
        dropdown(face, menu).into()
    }

    /// Options card width: [`NP_MENU_W`], or wider when a translated
    /// label would not fit beside its control (measured, never an
    /// English-sized guess).
    pub(crate) fn np_menu_width(&self) -> f32 {
        let l = self.language;
        let width = |s: &str| crate::fonts::button_text_width(s, 13.0);
        let widest = [
            l.np_lyrics_provider(),
            l.np_romaji(),
            l.np_lyrics_size(),
            l.np_karaoke_vocals(),
            l.np_karaoke_lead(),
        ]
        .iter()
        .map(|s| width(s) + NP_MENU_CONTROL_W)
        .fold(0.0_f32, f32::max);
        // The translate row: warning icon room, the language button
        // (its name at 12px, chevron, padding) and the switch.
        let lang = yutu_core::lyrics_translate::language_label(self.translate_lang());
        let translate = width(&l.np_translate())
            + NP_TRANSLATE_ICON_W
            + crate::fonts::button_text_width(lang, 12.0)
            + NP_TRANSLATE_FIXED_W;
        // The karaoke row: its label, the level button ("100%" at its
        // widest) and the switch.
        let karaoke = width(&l.np_karaoke())
            + crate::fonts::button_text_width("100%", 12.0)
            + NP_KARAOKE_FIXED_W;
        NP_MENU_W.max((widest.max(translate).max(karaoke) + NP_MENU_PAD_X + 2.0).ceil())
    }

    /// Options menu: lyrics provider stepper, romaji switch,
    /// translation switch and language (a page of its own), lyrics
    /// size, karaoke switch and its vocals level (a page of its own).
    /// Its controls leave the menu open (several changes in a row); the
    /// scrim or Esc closes it.
    pub(crate) fn np_menu_card(&self) -> iced::Element<'_, Message> {
        use iced::widget::{button, column, container, row, text};
        use iced::Fill;
        let line = |label: String, control: iced::Element<'static, Message>| {
            row![text(label).size(13).color(tk().text).width(Fill), control]
                .spacing(8)
                .align_y(iced::alignment::Vertical::Center)
                .height(iced::Length::Fixed(32.0))
        };
        let provider = match self.queue.current() {
            Some(t) => self.lyrics_shown_provider(&t.id),
            None => LYRICS_AUTO_ORDER[0],
        };
        let stepper: iced::Element<'static, Message> = row![
            button(btn_icon("chevron-left", 14.0, tk().text_muted))
                .style(icon_hover)
                .on_press(Message::CycleLyricsProvider(-1))
                .padding(4),
            text(provider.label().to_string())
                .size(12)
                .color(tk().text_muted)
                .width(iced::Length::Fixed(LYRICS_PROVIDER_LABEL_W))
                .align_x(iced::alignment::Horizontal::Center),
            button(btn_icon("chevron-right", 14.0, tk().text_muted))
                .style(icon_hover)
                .on_press(Message::CycleLyricsProvider(1))
                .padding(4),
        ]
        .spacing(4)
        .align_y(iced::alignment::Vertical::Center)
        .into();
        let size = self.np_tabs.lyrics_size;
        let step_button = |glyph: &'static str, step: i8, enabled: bool| {
            let b = button(ctrl_box(btn_icon(
                glyph,
                14.0,
                if enabled {
                    tk().text
                } else {
                    tk().text_disabled
                },
            )))
            .style(icon_hover)
            .padding(4);
            if enabled {
                b.on_press(Message::NpTabs(NpTabsMsg::LyricsSize(step)))
            } else {
                b
            }
        };
        let sizes: iced::Element<'static, Message> = row![
            step_button("minus", -1, size > LYRICS_SIZE_MIN),
            button(
                text(format!("{}%", 100 + i32::from(size) * 10))
                    .size(12)
                    .color(tk().text_muted)
                    .width(iced::Length::Fixed(44.0))
                    .align_x(iced::alignment::Horizontal::Center),
            )
            .style(|_, _| iced::widget::button::Style::default())
            .on_press(Message::NpTabs(NpTabsMsg::LyricsSize(0)))
            .padding(0),
            step_button("plus", 1, size < LYRICS_SIZE_MAX),
        ]
        .spacing(4)
        .align_y(iced::alignment::Vertical::Center)
        .into();
        #[allow(unused_mut)]
        let mut rows: Vec<iced::Element<'_, Message>> =
            vec![line(self.language.np_lyrics_provider(), stepper).into()];
        #[cfg(feature = "romaji")]
        rows.push(
            line(
                self.language.np_romaji(),
                iced::widget::toggler(self.lyrics_romaji)
                    .on_toggle(Message::SetLyricsRomaji)
                    .style(red_toggle)
                    .into(),
            )
            .into(),
        );
        #[cfg(feature = "lyrics")]
        {
            let song = self.queue.current().map(|t| t.id.as_str());
            rows.push(self.translate_menu_row(song, &|label, control| line(label, control).into()));
        }
        rows.push(line(self.language.np_lyrics_size(), sizes).into());
        rows.push(line(self.language.np_karaoke(), self.karaoke_menu_controls()).into());
        // Download progress, "preparing" or a failure, under the switch.
        if let Some((note, failed)) = self.karaoke_note() {
            rows.push(
                text(note)
                    .size(12)
                    .color(if failed {
                        tk().accent_hover
                    } else {
                        tk().text_muted
                    })
                    .width(Fill)
                    .into(),
            );
        }
        // The playing song's own actions below a divider (Lyrics left
        // out: this page already shows them).
        if let Some(t) = self.queue.current() {
            rows.push(menu_divider());
            rows.push(menu_groups(self.song_menu_groups(t, false)));
        }
        // The language list or the vocals page replaces the options
        // while it shows.
        let body: iced::Element<'_, Message> = if self.translate.menu_langs {
            self.translate_language_page()
        } else if self.karaoke_menu_vocals {
            self.karaoke_vocals_page()
        } else {
            column(rows).spacing(4).into()
        };
        click_shield(
            container(body)
                .style(card_bg)
                .padding([10, 14])
                .width(self.np_menu_width()),
        )
    }

    /// The karaoke row's controls: the level button (opens the Vocals
    /// page, like the translate row's language) and the switch.
    fn karaoke_menu_controls(&self) -> iced::Element<'static, Message> {
        use iced::widget::{button, row, text};
        let color = if self.karaoke {
            tk().text_muted
        } else {
            tk().text_disabled
        };
        row![
            button(
                row![
                    text(format!("{:.0}%", self.karaoke_vocals * 100.0))
                        .size(12)
                        .color(color),
                    btn_icon("chevron-right", 14.0, color),
                ]
                .spacing(4)
                .align_y(iced::alignment::Vertical::Center),
            )
            .style(icon_hover)
            .on_press(Message::KaraokeShowVocals(true))
            .padding([4, 6]),
            iced::widget::toggler(self.karaoke)
                .on_toggle(Message::KaraokeToggled)
                .style(red_toggle),
        ]
        .spacing(4)
        .align_y(iced::alignment::Vertical::Center)
        .into()
    }

    /// Now Playing menu page: back to the options, then the vocals
    /// level slider and its percent.
    fn karaoke_vocals_page(&self) -> iced::Element<'static, Message> {
        use iced::widget::{button, column, row, text};
        use iced::Fill;
        let header = row![
            button(btn_icon("chevron-left", 14.0, tk().text))
                .style(icon_hover)
                .on_press(Message::KaraokeShowVocals(false))
                .padding(4),
            text(self.language.np_karaoke_vocals())
                .size(13)
                .color(tk().text),
        ]
        .spacing(8)
        .align_y(iced::alignment::Vertical::Center)
        .height(iced::Length::Fixed(32.0));
        let slider = row![
            pointing_slider(0.0..=1.0, self.karaoke_vocals, Message::SetKaraokeVocals)
                .step(0.05_f32)
                .style(themed_slider)
                .width(Fill),
            text(format!("{:.0}%", self.karaoke_vocals * 100.0))
                .size(12)
                .color(tk().text_muted)
                .width(iced::Length::Fixed(NP_KARAOKE_PCT_W))
                .align_x(iced::alignment::Horizontal::Right),
        ]
        .spacing(8)
        .align_y(iced::alignment::Vertical::Center)
        .height(iced::Length::Fixed(32.0));
        // Lead vocal only: backing vocals and harmonies stay.
        let lead = row![
            text(self.language.np_karaoke_lead())
                .size(13)
                .color(tk().text)
                .width(Fill),
            iced::widget::toggler(self.karaoke_lead)
                .on_toggle(Message::KaraokeLeadToggled)
                .style(red_toggle),
        ]
        .spacing(8)
        .align_y(iced::alignment::Vertical::Center)
        .height(iced::Length::Fixed(32.0));
        column![header, slider, lead].spacing(4).into()
    }
}

/// `c` at `alpha` of its own opacity (the fullscreen top controls fade).
pub(crate) fn faded(c: iced::Color, alpha: f32) -> iced::Color {
    iced::Color {
        a: c.a * alpha,
        ..c
    }
}
