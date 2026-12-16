//! Now Playing's Song / Video switch: a song with a music video version
//! (`yutu_core::video_version`) can show the video in place of its
//! cover, full screen, or in a picture-in-picture window.
//!
//! The song's audio never changes: the video is a muted picture
//! (`yutu_player::MpvVideo`, `mpv` feature) that follows the song clock
//! through the version's segment map, so switching is instant and the
//! sound never cuts or clicks. Searched videos (no server segment map)
//! are lined up with the song by ear first (`yutu_player::align`).
//!
//! Lifecycle: while Now Playing (or a video window) is showing, the
//! current song's video version is looked up once, then its stream is
//! resolved and buffered paused, kept on the song's frame, so the
//! switch only has to press play. A new song drops the old video.

#[allow(unused_imports)]
use super::*;
use std::collections::{HashMap, HashSet};
use yutu_core::video_version::VideoVersion;
use yutu_core::Track;

/// Video box aspect (the stream letterboxes inside it).
pub(crate) const VIDEO_ASPECT: f32 = 16.0 / 9.0;
/// Picture follow cadence while the video shows (ms).
pub(crate) const VIDEO_SYNC_MS: u64 = 40;
/// Picture-in-picture window size at open, and its floor.
pub(crate) const PIP_SIZE: iced::Size = iced::Size::new(480.0, 270.0);
pub(crate) const PIP_MIN: iced::Size = iced::Size::new(256.0, 144.0);
/// App id of the picture-in-picture window (compositor rules).
pub(crate) const PIP_APP_ID: &str = "yutu-mux-video";
/// Now Playing cover size (the two-column video box matches it).
const NP_HERO_ART: f32 = 300.0;
/// Overlay buttons' corner inset.
const OVERLAY_PAD: f32 = 10.0;

/// Which face of the song Now Playing shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum NpFace {
    #[default]
    Song,
    Video,
}

/// The video buffered for the current song.
pub(crate) struct LoadedVideo {
    pub(crate) song_id: String,
    pub(crate) version: VideoVersion,
    /// Clocks lined up (server map, or alignment done).
    pub(crate) aligned: bool,
}

/// Song / Video state (in-memory only: the face is a session choice).
#[derive(Default)]
pub(crate) struct VideoUi {
    pub(crate) face: NpFace,
    /// Lookups by song id (`None`: the song has no video).
    pub(crate) versions: HashMap<String, Option<VideoVersion>>,
    /// Lookups started (in flight or failed: never retried this run).
    pub(crate) looked_up: HashSet<String>,
    /// Song the state follows (a change drops the buffered video).
    pub(crate) track: Option<String>,
    /// Song whose stream is being resolved.
    pub(crate) resolving: Option<String>,
    pub(crate) loaded: Option<LoadedVideo>,
    /// The video engine failed to start (no video this run).
    pub(crate) engine_failed: bool,
    #[cfg(feature = "mpv")]
    pub(crate) player: Option<yutu_player::MpvVideo>,
    /// Pointer over the Now Playing / full screen video.
    pub(crate) hovered: bool,
    pub(crate) fullscreen: bool,
    pub(crate) pip: Option<iced::window::Id>,
    pub(crate) pip_hovered: bool,
}

#[derive(Debug, Clone)]
pub enum VideoMsg {
    /// Song / Video buttons.
    Show(bool),
    Found(String, Option<VideoVersion>),
    Resolved(String, Result<(String, String), String>),
    /// Alignment result for a song: offset (s), `None` when unsure.
    Aligned(String, Option<f64>),
    /// Follow tick while the video shows.
    Sync,
    Hover(bool),
    Fullscreen(bool),
    Pip(bool),
    PipHover(bool),
    /// Press on the PiP picture: move the window.
    PipDrag,
    /// Press on the PiP corner grip: resize the window.
    PipResize,
    /// Back to the app: close the PiP window and show Now Playing.
    PipBack,
}

impl VideoUi {
    /// Video version of a song, when looked up and found.
    pub(crate) fn version_of(&self, song_id: &str) -> Option<&VideoVersion> {
        self.versions.get(song_id).and_then(Option::as_ref)
    }

    /// The buffered video can be shown (lined up and open).
    pub(crate) fn ready(&self) -> bool {
        self.loaded.as_ref().is_some_and(|l| l.aligned) && self.engine_open()
    }

    #[cfg(feature = "mpv")]
    fn engine_open(&self) -> bool {
        self.player.as_ref().is_some_and(|p| p.is_loaded())
    }
    #[cfg(not(feature = "mpv"))]
    fn engine_open(&self) -> bool {
        false
    }

    /// Drop the buffered video (new song, or no song).
    fn drop_loaded(&mut self) {
        self.loaded = None;
        self.resolving = None;
        #[cfg(feature = "mpv")]
        if let Some(p) = &self.player {
            p.stop();
        }
    }

    /// Frames of the video engine (for the video surface).
    #[cfg(feature = "mpv")]
    pub(crate) fn frames(&self) -> Option<std::sync::Arc<yutu_player::FrameSlot>> {
        self.player.as_ref().map(yutu_player::MpvVideo::frames)
    }
}

impl AppState {
    /// The video engine exists in this build (mpv) and did not fail.
    pub(crate) fn video_engine(&self) -> bool {
        cfg!(feature = "mpv") && !self.video.engine_failed
    }

    /// The current song's video version, when it has one.
    pub(crate) fn current_video(&self) -> Option<&VideoVersion> {
        let t = self.queue.current().filter(|t| !t.is_video)?;
        self.video_engine()
            .then(|| self.video.version_of(&t.id))
            .flatten()
    }

    /// Video face picked and the song has a video.
    pub(crate) fn showing_video_face(&self) -> bool {
        self.video.face == NpFace::Video && self.current_video().is_some()
    }

    /// Somewhere a video could be seen right now.
    fn video_wanted(&self) -> bool {
        self.drawer_open || self.video.pip.is_some() || self.video.fullscreen
    }

    /// The picture is on screen and must follow the song.
    pub(crate) fn video_showing(&self) -> bool {
        self.showing_video_face() && self.video_wanted() && self.video.ready()
    }

    /// Loader glyph turning on the video box.
    pub(crate) fn video_spinning(&self) -> bool {
        self.showing_video_face() && self.video_wanted() && !self.video.ready()
    }

    /// After every update: follow the current song (drop a stale
    /// video), then look up / buffer its video while it could be seen.
    pub(crate) fn video_after_update(&mut self) -> iced::Task<Message> {
        if !self.video_engine() {
            return iced::Task::none();
        }
        let current = self.queue.current().filter(|t| !t.is_video).cloned();
        let id = current.as_ref().map(|t| t.id.clone());
        if self.video.track != id {
            self.video.track = id;
            self.video.drop_loaded();
        }
        let Some(song) = current else {
            return iced::Task::none();
        };
        if !self.video_wanted() {
            return iced::Task::none();
        }
        if !self.video.versions.contains_key(&song.id) {
            return self.video_lookup(song);
        }
        let Some(version) = self.video.version_of(&song.id).cloned() else {
            return iced::Task::none();
        };
        let buffered = self
            .video
            .loaded
            .as_ref()
            .is_some_and(|l| l.song_id == song.id);
        if buffered || self.video.resolving.as_deref() == Some(song.id.as_str()) {
            return iced::Task::none();
        }
        self.video.resolving = Some(song.id.clone());
        video_resolve_task(version)
    }

    #[cfg(feature = "innertube")]
    fn video_lookup(&mut self, song: Track) -> iced::Task<Message> {
        if !self.video.looked_up.insert(song.id.clone()) {
            return iced::Task::none();
        }
        let auth = Self::session_search_auth();
        iced::Task::perform(
            async move {
                let found = yutu_core::video_version::find_video_version(&song, &auth).await;
                if let Err(e) = &found {
                    yutu_core::app_log::warn("video", format_args!("lookup: {e}"));
                }
                (song.id, found.ok().flatten())
            },
            |(id, v)| Message::Video(VideoMsg::Found(id, v)),
        )
    }
    #[cfg(not(feature = "innertube"))]
    fn video_lookup(&mut self, song: Track) -> iced::Task<Message> {
        // Offline build: no lookups, so no song has a video.
        self.video.looked_up.insert(song.id.clone());
        self.video.versions.insert(song.id, None);
        iced::Task::none()
    }

    pub(crate) fn update_video(&mut self, msg: VideoMsg) -> iced::Task<Message> {
        match msg {
            VideoMsg::Show(on) => {
                self.video.face = if on { NpFace::Video } else { NpFace::Song };
                if !on {
                    self.video_hold();
                }
                return self.video_sync();
            }
            VideoMsg::Found(id, version) => {
                self.video.versions.insert(id, version);
            }
            VideoMsg::Resolved(id, result) => return self.video_resolved(id, result),
            VideoMsg::Aligned(id, offset) => {
                if let Some(off) = offset {
                    yutu_core::app_log::info("video", format_args!("aligned by {off:.2}s"));
                }
                let off = offset.unwrap_or(0.0);
                if let Some(Some(v)) = self.video.versions.get_mut(&id) {
                    v.set_offset(off);
                }
                if let Some(l) = self.video.loaded.as_mut().filter(|l| l.song_id == id) {
                    l.version.set_offset(off);
                    l.aligned = true;
                }
                return self.video_sync();
            }
            VideoMsg::Sync => return self.video_sync(),
            VideoMsg::Hover(over) => self.video.hovered = over,
            VideoMsg::Fullscreen(on) => return self.set_video_fullscreen(on),
            VideoMsg::Pip(on) => return self.set_video_pip(on),
            VideoMsg::PipHover(over) => self.video.pip_hovered = over,
            VideoMsg::PipDrag => {
                if let Some(id) = self.video.pip {
                    return iced::window::drag(id);
                }
            }
            VideoMsg::PipResize => {
                if let Some(id) = self.video.pip {
                    return iced::window::drag_resize(id, iced::window::Direction::SouthEast);
                }
            }
            VideoMsg::PipBack => {
                self.drawer_open = true;
                let close = self.set_video_pip(false);
                return match self.main_window {
                    Some(main) => close.chain(iced::window::gain_focus(main)),
                    None => close,
                };
            }
        }
        iced::Task::none()
    }

    #[cfg(feature = "mpv")]
    fn video_resolved(
        &mut self,
        id: String,
        result: Result<(String, String), String>,
    ) -> iced::Task<Message> {
        if self.video.resolving.as_deref() != Some(id.as_str()) {
            return iced::Task::none();
        }
        self.video.resolving = None;
        let (video_url, audio_url) = match result {
            Ok(urls) => urls,
            Err(e) => {
                yutu_core::app_log::warn("video", format_args!("resolve: {e}"));
                // Never retried this run: the switch hides.
                self.video.versions.insert(id, None);
                return iced::Task::none();
            }
        };
        if self.video.player.is_none() {
            match yutu_player::MpvVideo::new() {
                Ok(p) => self.video.player = Some(p),
                Err(e) => {
                    yutu_core::app_log::warn("video", format_args!("engine: {e}"));
                    self.video.engine_failed = true;
                    return iced::Task::none();
                }
            }
        }
        let Some(version) = self.video.version_of(&id).cloned() else {
            return iced::Task::none();
        };
        if let Some(p) = &self.video.player {
            if let Err(e) = p.load_url(&video_url) {
                yutu_core::app_log::warn("video", format_args!("load: {e}"));
                self.video.versions.insert(id, None);
                return iced::Task::none();
            }
        }
        let aligned = !version.needs_alignment();
        self.video.loaded = Some(LoadedVideo {
            song_id: id.clone(),
            version,
            aligned,
        });
        if aligned {
            return iced::Task::none();
        }
        let song_url = self
            .url_cache
            .get(&id)
            .filter(|(_, exp)| *exp as i64 > now_unix() + 60)
            .map(|(u, _)| u.clone());
        video_align_task(id, song_url, audio_url)
    }
    #[cfg(not(feature = "mpv"))]
    fn video_resolved(
        &mut self,
        _id: String,
        _result: Result<(String, String), String>,
    ) -> iced::Task<Message> {
        iced::Task::none()
    }

    /// Follow the song: on screen, the picture plays along; off screen
    /// (Song face with Now Playing open) it waits paused on the song's
    /// frame, so the switch shows the right picture at once.
    pub(crate) fn video_sync(&mut self) -> iced::Task<Message> {
        #[cfg(feature = "mpv")]
        {
            let Some(loaded) = &self.video.loaded else {
                return iced::Task::none();
            };
            if !loaded.aligned || self.queue.current().map(|t| &t.id) != Some(&loaded.song_id) {
                return iced::Task::none();
            }
            let Some(player) = &self.video.player else {
                return iced::Task::none();
            };
            let pos = self
                .seek_drag
                .map(f64::from)
                .unwrap_or_else(|| self.audio_position());
            let target = loaded.version.video_time(pos);
            let playing = self.video_showing()
                && !self.paused
                && self.loading_track.is_none()
                && self.seek_drag.is_none();
            player.follow(target, playing);
        }
        iced::Task::none()
    }

    fn video_hold(&self) {
        #[cfg(feature = "mpv")]
        if let Some(p) = &self.video.player {
            p.hold();
        }
    }

    pub(crate) fn set_video_fullscreen(&mut self, on: bool) -> iced::Task<Message> {
        if on == self.video.fullscreen {
            return iced::Task::none();
        }
        self.video.fullscreen = on;
        self.video.hovered = false;
        if on {
            self.video.face = NpFace::Video;
            self.close_menu();
        }
        let Some(main) = self.main_window else {
            return iced::Task::none();
        };
        let mode = if on {
            iced::window::Mode::Fullscreen
        } else {
            iced::window::Mode::Windowed
        };
        iced::window::set_mode(main, mode)
    }

    pub(crate) fn set_video_pip(&mut self, on: bool) -> iced::Task<Message> {
        match (on, self.video.pip) {
            (true, Some(id)) => iced::window::gain_focus(id),
            (true, None) => {
                self.video.face = NpFace::Video;
                let (id, open) = iced::window::open(pip_window_settings());
                self.video.pip = Some(id);
                self.video.pip_hovered = false;
                open.discard()
            }
            (false, Some(id)) => {
                self.video.pip = None;
                self.video.pip_hovered = false;
                iced::window::close(id)
            }
            (false, None) => iced::Task::none(),
        }
    }

    /// The PiP window went away (closed from outside).
    pub(crate) fn video_window_closed(&mut self, id: iced::window::Id) {
        if self.video.pip == Some(id) {
            self.video.pip = None;
            self.video.pip_hovered = false;
        }
    }

    /// Song / Video buttons above the Now Playing art (only for songs
    /// with a video version).
    pub(crate) fn np_face_switch(&self) -> Option<iced::Element<'_, Message>> {
        use iced::widget::{button, container, row, text};
        self.current_video()?;
        let video = self.video.face == NpFace::Video;
        let seg = |label: String, active: bool, show: bool| {
            button(text(label).size(13))
                .style(move |_: &iced::Theme, status| face_segment(active, status))
                .padding([5, 16])
                .on_press(Message::Video(VideoMsg::Show(show)))
        };
        Some(
            container(
                row![
                    seg(self.language.np_song(), !video, false),
                    seg(self.language.np_video(), video, true),
                ]
                .spacing(2),
            )
            .padding(3)
            .style(|_: &iced::Theme| iced::widget::container::Style {
                background: Some(iced::Background::Color(tk().surface)),
                border: iced::Border::default().rounded(button_r()),
                ..Default::default()
            })
            .into(),
        )
    }

    /// Video box width for the Now Playing hero.
    pub(crate) fn np_video_width(&self) -> f32 {
        if self.np_two_col() {
            // Same width as the cover it replaces.
            NP_HERO_ART
        } else {
            (self.content_width() - 16.0).clamp(240.0, 640.0)
        }
    }

    /// The Now Playing video box (in place of the cover): the picture,
    /// a loader until it is ready, and on hover the full screen and
    /// picture-in-picture buttons in its bottom-right corner.
    pub(crate) fn np_video_box(&self) -> iced::Element<'_, Message> {
        use iced::widget::{container, mouse_area, stack};
        let w = self.np_video_width();
        let h = (w / VIDEO_ASPECT).round();
        let picture = self.video_picture(iced::Length::Fixed(w), iced::Length::Fixed(h));
        let mut layers = stack![picture];
        if self.video.hovered && self.video.ready() {
            layers = layers.push(self.video_overlay_buttons(false));
        }
        let boxed = container(layers)
            .width(iced::Length::Fixed(w))
            .height(iced::Length::Fixed(h))
            .clip(true);
        mouse_area(boxed)
            .on_enter(Message::Video(VideoMsg::Hover(true)))
            .on_exit(Message::Video(VideoMsg::Hover(false)))
            .into()
    }

    /// Full screen and picture-in-picture buttons, bottom-right.
    fn video_overlay_buttons(&self, fullscreen: bool) -> iced::Element<'_, Message> {
        use iced::widget::{container, row};
        let fs = if fullscreen {
            overlay_button(
                "minimize",
                self.language.video_exit_fullscreen(),
                false,
                Message::Video(VideoMsg::Fullscreen(false)),
            )
        } else {
            overlay_button(
                "maximize",
                self.language.video_fullscreen(),
                false,
                Message::Video(VideoMsg::Fullscreen(true)),
            )
        };
        let pip_open = self.video.pip.is_some();
        let pip = overlay_button(
            "picture-in-picture",
            self.language.video_pip(),
            pip_open,
            Message::Video(VideoMsg::Pip(!pip_open)),
        );
        container(row![pip, fs].spacing(6))
            .width(iced::Length::Fill)
            .height(iced::Length::Fill)
            .padding(OVERLAY_PAD)
            .align_x(iced::alignment::Horizontal::Right)
            .align_y(iced::alignment::Vertical::Bottom)
            .into()
    }

    /// The picture at a size: frames once ready, black with the loader
    /// while it buffers.
    fn video_picture(&self, w: iced::Length, h: iced::Length) -> iced::Element<'_, Message> {
        use iced::widget::container;
        let radius = if self.video.fullscreen {
            0.0
        } else {
            tk().shape.art
        };
        #[cfg(feature = "mpv")]
        if self.video.ready() {
            if let Some(frames) = self.video.frames() {
                return crate::video_surface::VideoSurface::new(frames, w, h, radius).into();
            }
        }
        let loader: iced::Element<'_, Message> = if self.video_spinning() {
            Self::spinner_frame(self.spin_frame, 28.0, ART_FG)
        } else {
            iced::widget::Space::new().into()
        };
        container(loader)
            .width(w)
            .height(h)
            .align_x(iced::alignment::Horizontal::Center)
            .align_y(iced::alignment::Vertical::Center)
            .style(move |_: &iced::Theme| iced::widget::container::Style {
                background: Some(iced::Background::Color(VIDEO_BG)),
                border: iced::Border::default().rounded(radius),
                ..Default::default()
            })
            .into()
    }

    /// The main window while the video is full screen: the picture on
    /// black, the two buttons on hover.
    pub(crate) fn video_fullscreen_view(&self) -> iced::Element<'_, Message> {
        use iced::widget::{container, mouse_area, stack};
        use iced::Fill;
        let picture: iced::Element<'_, Message> = if self.current_video().is_some() {
            self.video_picture(Fill, Fill)
        } else {
            // A song without a video: its cover, centered.
            let art = self.queue.current().and_then(|t| self.hero_art_for(t));
            container(self.art_thumb(art.as_deref(), 480.0))
                .center(Fill)
                .into()
        };
        let mut layers = stack![picture];
        if self.video.hovered {
            layers = layers.push(self.video_overlay_buttons(true));
        }
        mouse_area(
            container(layers)
                .width(Fill)
                .height(Fill)
                .style(|_: &iced::Theme| iced::widget::container::Style {
                    background: Some(iced::Background::Color(VIDEO_BG)),
                    ..Default::default()
                }),
        )
        .on_enter(Message::Video(VideoMsg::Hover(true)))
        .on_move(|_| Message::Video(VideoMsg::Hover(true)))
        .on_exit(Message::Video(VideoMsg::Hover(false)))
        .into()
    }

    /// The picture-in-picture window: the picture filling it (press to
    /// move), on hover a close button, a back-to-the-app button and a
    /// resize grip in the corner.
    pub(crate) fn video_pip_view(&self) -> iced::Element<'_, Message> {
        use iced::widget::{container, mouse_area, row, stack, Space};
        use iced::Fill;
        let picture =
            mouse_area(self.video_picture(Fill, Fill)).on_press(Message::Video(VideoMsg::PipDrag));
        let mut layers = stack![picture];
        if self.video.pip_hovered {
            let top = container(
                row![
                    overlay_button(
                        "maximize-2",
                        self.language.video_pip_back(),
                        false,
                        Message::Video(VideoMsg::PipBack),
                    ),
                    overlay_button(
                        "x",
                        self.language.mini_close(),
                        false,
                        Message::Video(VideoMsg::Pip(false)),
                    ),
                ]
                .spacing(6),
            )
            .width(Fill)
            .padding(8)
            .align_x(iced::alignment::Horizontal::Right);
            let grip = container(
                mouse_area(Space::new().width(18).height(18))
                    .interaction(iced::mouse::Interaction::ResizingDiagonallyDown)
                    .on_press(Message::Video(VideoMsg::PipResize)),
            )
            .width(Fill)
            .height(Fill)
            .align_x(iced::alignment::Horizontal::Right)
            .align_y(iced::alignment::Vertical::Bottom);
            layers = layers.push(top).push(grip);
        }
        mouse_area(
            container(layers)
                .width(Fill)
                .height(Fill)
                .style(|_: &iced::Theme| iced::widget::container::Style {
                    background: Some(iced::Background::Color(VIDEO_BG)),
                    ..Default::default()
                }),
        )
        .on_enter(Message::Video(VideoMsg::PipHover(true)))
        .on_move(|_| Message::Video(VideoMsg::PipHover(true)))
        .on_exit(Message::Video(VideoMsg::PipHover(false)))
        .into()
    }
}

/// One Song / Video segment: the accent pill when active.
fn face_segment(active: bool, status: iced::widget::button::Status) -> iced::widget::button::Style {
    let hovered = matches!(
        status,
        iced::widget::button::Status::Hovered | iced::widget::button::Status::Pressed
    );
    iced::widget::button::Style {
        background: if active {
            Some(iced::Background::Color(tk().accent))
        } else if hovered {
            Some(iced::Background::Color(tk().surface_hover))
        } else {
            None
        },
        text_color: if active {
            tk().on_accent
        } else if hovered {
            tk().text
        } else {
            tk().text_muted
        },
        border: iced::Border::default().rounded(button_r()),
        ..Default::default()
    }
}

/// Round icon button over the picture: light glyph on a dark disc
/// (accent disc while its window is open), tooltip above.
fn overlay_button(
    name: &'static str,
    label: String,
    active: bool,
    msg: Message,
) -> iced::Element<'static, Message> {
    use iced::widget::{button, text, tooltip};
    let fg = if active { tk().on_accent } else { ART_FG };
    let btn = button(ctrl_box(btn_icon(name, 16.0, fg)))
        .style(move |_: &iced::Theme, status| {
            let hovered = matches!(
                status,
                iced::widget::button::Status::Hovered | iced::widget::button::Status::Pressed
            );
            let bg = if active {
                tk().accent
            } else if hovered {
                VIDEO_CHIP_HOVER
            } else {
                VIDEO_CHIP
            };
            iced::widget::button::Style {
                background: Some(iced::Background::Color(bg)),
                text_color: fg,
                border: iced::Border::default().rounded(999),
                ..Default::default()
            }
        })
        .on_press(msg)
        .padding(8);
    tooltip(btn, text(label).size(12), tooltip::Position::Top)
        .gap(6)
        .style(|_: &iced::Theme| iced::widget::container::Style {
            background: Some(iced::Background::Color(tk().surface)),
            text_color: Some(tk().text),
            border: iced::Border::default().rounded(card_r(6.0)),
            ..Default::default()
        })
        .padding(6)
        .into()
}

/// The picture-in-picture window: frameless, on top, 16:9.
fn pip_window_settings() -> iced::window::Settings {
    iced::window::Settings {
        size: PIP_SIZE,
        min_size: Some(PIP_MIN),
        decorations: false,
        resizable: true,
        level: iced::window::Level::AlwaysOnTop,
        #[cfg(target_os = "linux")]
        platform_specific: iced::window::settings::PlatformSpecific {
            application_id: PIP_APP_ID.into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

/// Resolve the video's streams off the UI thread.
fn video_resolve_task(version: VideoVersion) -> iced::Task<Message> {
    let song = version.song_id.clone();
    iced::Task::perform(
        async move {
            let Some(bin) = yutu_core::find_yt_dlp() else {
                return Err("yt-dlp not found".to_string());
            };
            let id = version.video_id.clone();
            tokio::task::spawn_blocking(move || {
                yutu_core::ytdlp::resolve_video_urls(&bin, &id).map_err(|e| e.to_string())
            })
            .await
            .map_err(|e| e.to_string())?
        },
        move |r| Message::Video(VideoMsg::Resolved(song.clone(), r)),
    )
}

/// Line a searched video up with its song by ear: the openings of
/// both soundtracks, compared off the UI thread. Any failure lines
/// them up at 0 (the clocks run together).
#[cfg(feature = "mpv")]
fn video_align_task(
    song_id: String,
    song_url: Option<String>,
    video_audio_url: String,
) -> iced::Task<Message> {
    use yutu_player::align;
    let id = song_id.clone();
    iced::Task::perform(
        async move {
            let song_url = match song_url {
                Some(u) => u,
                None => {
                    let bin = yutu_core::find_yt_dlp()?;
                    let sid = song_id.clone();
                    tokio::task::spawn_blocking(move || {
                        yutu_core::ytdlp::resolve_audio_url(&bin, &sid).ok()
                    })
                    .await
                    .ok()??
                }
            };
            let song = fetch_prefix_retry(&song_url, align::song_prefix_bytes()).await?;
            let video = fetch_prefix_retry(&video_audio_url, align::video_prefix_bytes()).await?;
            tokio::task::spawn_blocking(move || {
                let a = align::onset_envelope(song, align::SONG_SPAN_SECS)?;
                let b = align::onset_envelope(video, align::VIDEO_SPAN_SECS)?;
                align::best_offset(&a, &b)
            })
            .await
            .ok()?
        },
        move |off| Message::Video(VideoMsg::Aligned(id.clone(), off)),
    )
}

/// A fresh googlevideo URL can refuse for a few seconds: warm it, then
/// fetch, retrying twice.
#[cfg(feature = "mpv")]
async fn fetch_prefix_retry(url: &str, bytes: u64) -> Option<Vec<u8>> {
    let _ = yutu_player::warm_stream_url(url, std::time::Duration::from_secs(4)).await;
    for attempt in 0..3u64 {
        match yutu_player::fetch_prefix(url, bytes).await {
            Ok(b) => return Some(b),
            Err(e) => {
                yutu_core::app_log::warn("video", format_args!("align fetch: {e}"));
                tokio::time::sleep(std::time::Duration::from_millis(800 * (attempt + 1))).await;
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use yutu_core::video_version::VersionSource;

    static SEQ: AtomicU64 = AtomicU64::new(0);

    fn song(id: &str) -> Track {
        Track {
            id: id.into(),
            title: "Song".into(),
            artist: "Artist".into(),
            album: Some("Album".into()),
            duration_secs: 200,
            thumbnail_url: None,
            thumbnail_large_url: None,
            plays: None,
            is_video: false,
        }
    }

    fn state() -> AppState {
        let n = SEQ.fetch_add(1, Ordering::SeqCst);
        let path =
            std::env::temp_dir().join(format!("yutu-video-test-{}-{n}.db", std::process::id()));
        let (mut s, _) = AppState::with_library_path(path.to_string_lossy().into_owned());
        s.language = Language::English;
        s.update_checking = false;
        s.audio = None;
        s.queue.push(song("song1"));
        s
    }

    fn version(song_id: &str) -> VideoVersion {
        VideoVersion {
            song_id: song_id.into(),
            video_id: "dQw4w9WgXcQ".into(),
            segments: Vec::new(),
            source: VersionSource::Search,
        }
    }

    fn found(s: &mut AppState, id: &str) {
        let _ = s.update(Message::Video(VideoMsg::Found(
            id.into(),
            Some(version(id)),
        )));
    }

    #[test]
    fn offline_builds_never_look_up() {
        let mut s = state();
        s.drawer_open = true;
        let _ = s.update(Message::NoOp);
        assert_eq!(!s.video.looked_up.is_empty(), cfg!(feature = "mpv"));
    }

    #[test]
    fn songs_without_a_video_show_no_switch() {
        let mut s = state();
        s.drawer_open = true;
        let _ = s.update(Message::Video(VideoMsg::Found("song1".into(), None)));
        assert!(s.current_video().is_none());
        assert!(s.np_face_switch().is_none());
    }

    #[cfg(feature = "mpv")]
    #[test]
    fn lookups_wait_for_now_playing_and_run_once() {
        let mut s = state();
        let _ = s.update(Message::NoOp);
        assert!(!s.video.looked_up.contains("song1"));
        assert!(!s.video.versions.contains_key("song1"));
        s.drawer_open = true;
        let _ = s.update(Message::NoOp);
        assert!(s.video.looked_up.contains("song1"));
        // Answered: never asked again.
        found(&mut s, "song1");
        let _ = s.update(Message::NoOp);
        assert_eq!(
            s.video.looked_up.len(),
            usize::from(cfg!(feature = "innertube"))
        );
    }

    #[cfg(feature = "mpv")]
    #[test]
    fn switching_faces_is_visual_only() {
        let mut s = state();
        s.drawer_open = true;
        found(&mut s, "song1");
        assert!(s.np_face_switch().is_some());
        s.position_secs = 42.0;
        let _ = s.update(Message::Video(VideoMsg::Show(true)));
        assert!(s.showing_video_face());
        // Same song, same clock: nothing reloads.
        assert_eq!(s.queue.current().map(|t| t.id.as_str()), Some("song1"));
        assert!(s.loading_track.is_none());
        assert_eq!(s.position_secs, 42.0);
        let _ = s.update(Message::Video(VideoMsg::Show(false)));
        assert!(!s.showing_video_face());
    }

    #[cfg(feature = "mpv")]
    #[test]
    fn video_button_switches_to_the_video() {
        let mut s = state();
        s.drawer_open = true;
        s.drawer_anim = 1.0;
        found(&mut s, "song1");
        let size = iced::Size::new(1280.0, 800.0);
        let _ = s.update(Message::WindowResized(size));
        let mut sim = iced_test::Simulator::with_size(iced::Settings::default(), size, s.view());
        assert!(sim.find("Song").is_ok(), "switch missing");
        let _ = sim.click("Video");
        let msgs: Vec<Message> = sim.into_messages().collect();
        assert!(
            msgs.iter()
                .any(|m| matches!(m, Message::Video(VideoMsg::Show(true)))),
            "{msgs:?}"
        );
    }

    #[cfg(feature = "mpv")]
    #[test]
    fn a_new_song_drops_the_buffered_video() {
        let mut s = state();
        s.drawer_open = true;
        found(&mut s, "song1");
        s.video.loaded = Some(LoadedVideo {
            song_id: "song1".into(),
            version: version("song1"),
            aligned: true,
        });
        let _ = s.update(Message::NoOp);
        assert!(s.video.loaded.is_some());
        s.queue.push(song("song2"));
        s.queue.jump_to(1);
        let _ = s.update(Message::NoOp);
        assert!(s.video.loaded.is_none());
        assert_eq!(s.video.track.as_deref(), Some("song2"));
    }

    #[cfg(feature = "mpv")]
    #[test]
    fn stale_resolves_are_dropped() {
        let mut s = state();
        s.drawer_open = true;
        found(&mut s, "song1");
        let _ = s.update(Message::NoOp);
        assert_eq!(s.video.resolving.as_deref(), Some("song1"));
        let _ = s.update(Message::Video(VideoMsg::Resolved(
            "other".into(),
            Ok((
                "https://r1.googlevideo.com/v".into(),
                "https://r1.googlevideo.com/a".into(),
            )),
        )));
        assert!(s.video.loaded.is_none());
        // A failed resolve hides the switch for that song.
        let _ = s.update(Message::Video(VideoMsg::Resolved(
            "song1".into(),
            Err("gone".into()),
        )));
        assert!(s.current_video().is_none());
    }

    #[test]
    fn alignment_lines_the_clocks_up() {
        let mut s = state();
        found(&mut s, "song1");
        s.video.loaded = Some(LoadedVideo {
            song_id: "song1".into(),
            version: version("song1"),
            aligned: false,
        });
        let _ = s.update(Message::Video(VideoMsg::Aligned("song1".into(), Some(9.0))));
        let l = s.video.loaded.as_ref().unwrap();
        assert!(l.aligned);
        assert_eq!(l.version.video_time(10.0), Some(19.0));
        // Unsure: the clocks run together.
        let _ = s.update(Message::Video(VideoMsg::Aligned("song1".into(), None)));
        assert_eq!(
            s.video.loaded.as_ref().unwrap().version.video_time(10.0),
            Some(10.0)
        );
    }

    #[test]
    fn escape_leaves_full_screen_first() {
        let mut s = state();
        let _ = s.update(Message::Video(VideoMsg::Fullscreen(true)));
        assert!(s.video.fullscreen);
        assert_eq!(s.video.face, NpFace::Video);
        let _ = s.update(Message::CloseContext);
        assert!(!s.video.fullscreen);
    }

    #[test]
    fn closing_the_pip_window_forgets_it() {
        let mut s = state();
        let _ = s.update(Message::Video(VideoMsg::Pip(true)));
        let id = s.video.pip.expect("pip open");
        assert_eq!(s.video.face, NpFace::Video);
        let _ = s.update(Message::WindowClosed(id));
        assert!(s.video.pip.is_none());
        // Back to the app opens Now Playing.
        let _ = s.update(Message::Video(VideoMsg::Pip(true)));
        let _ = s.update(Message::Video(VideoMsg::PipBack));
        assert!(s.video.pip.is_none());
        assert!(s.drawer_open);
    }
}
