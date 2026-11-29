//! Classic Winamp mini player: when the active theme carries a `.wsz`
//! skin (`yutu_core::winamp`), the mini player draws the skin's 275x116
//! main window instead of the pill. One canvas program paints every
//! sprite and turns clicks into the app's own messages (no side doors:
//! the seek bar previews with `SeekPreview` and commits on
//! `SeekRelease`, exactly like the player bar).
//!
//! Rules:
//! - Sprites are cropped once per skin file (`ClassicAssets`, cached by
//!   path + modification time), never per frame.
//! - Missing sheets just leave their parts undrawn (the base skin is
//!   Nullsoft's and cannot ship as a fallback).
//! - The skin's `region.txt` shape cuts the window on platforms with a
//!   transparent mini window; Windows keeps the rectangle (opaque).
//! - Size is the skin's own (1x) or double (`skin_double` pref).

use super::*;
use crate::mini_player::{mini_window_size, MiniPlatform};
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Program};
use iced::widget::image::{FilterMethod, Handle};
use iced::{mouse, Point, Rectangle};
use std::collections::HashMap;
use std::sync::Arc;
use yutu_core::winamp::{self, layout as L, sprites as S, ClassicSkin, Sprite};
use yutu_core::Track;

/// Pref: draw the classic window at double size.
pub(crate) const SKIN_DOUBLE_PREF: &str = "skin_double";
/// How often the song title marquee steps one character.
pub(crate) const MARQUEE_STEP_MS: u64 = 200;

/// A skin's sprites as image handles, ready to draw.
#[derive(Debug)]
pub(crate) struct ClassicAssets {
    sprites: HashMap<Sprite, Handle>,
    /// `nums_ex.bmp` present (preferred for the time digits).
    nums_ex: bool,
}

/// Every sprite the window draws (static ones plus every slider frame,
/// digit and font cell).
fn wanted_sprites(nums_ex: bool) -> Vec<Sprite> {
    let mut v = vec![
        S::MAIN_WINDOW,
        S::TITLE_BAR_SELECTED,
        S::CLUTTER_BAR,
        S::MINIMIZE_DEPRESSED,
        S::CLOSE_DEPRESSED,
        S::PREVIOUS,
        S::PREVIOUS_ACTIVE,
        S::PLAY,
        S::PLAY_ACTIVE,
        S::PAUSE,
        S::PAUSE_ACTIVE,
        S::STOP,
        S::STOP_ACTIVE,
        S::NEXT,
        S::NEXT_ACTIVE,
        S::EJECT,
        S::EJECT_ACTIVE,
        S::POSITION_BACKGROUND,
        S::POSITION_THUMB,
        S::POSITION_THUMB_SELECTED,
        S::VOLUME_THUMB,
        S::VOLUME_THUMB_SELECTED,
        S::BALANCE_THUMB,
        S::PLAYING,
        S::PAUSED,
        S::STOPPED,
        S::SHUFFLE,
        S::SHUFFLE_DEPRESSED,
        S::SHUFFLE_SELECTED,
        S::SHUFFLE_SELECTED_DEPRESSED,
        S::REPEAT,
        S::REPEAT_DEPRESSED,
        S::REPEAT_SELECTED,
        S::REPEAT_SELECTED_DEPRESSED,
        S::EQ_BUTTON,
        S::PLAYLIST_BUTTON,
        S::STEREO,
        S::STEREO_SELECTED,
        S::MONO,
        winamp::balance_frame(0),
    ];
    v.extend((0..winamp::SLIDER_FRAMES).map(winamp::volume_frame));
    v.extend((0..10).map(|d| winamp::digit(d, nums_ex)));
    for row in 0..3 {
        for col in 0..31 {
            v.push(Sprite {
                sheet: winamp::Sheet::Text,
                x: col * winamp::CHAR_W,
                y: row * winamp::CHAR_H,
                w: winamp::CHAR_W,
                h: winamp::CHAR_H,
            });
        }
    }
    v
}

impl ClassicAssets {
    /// Crop every sprite; `shaped` cuts the main window and title bar
    /// to the skin's `region.txt` (transparent windows only).
    pub(crate) fn build(skin: &ClassicSkin, shaped: bool) -> Self {
        let nums_ex = skin.has(winamp::Sheet::NumsEx);
        let mask = if shaped { skin.mask() } else { None };
        let mut sprites = HashMap::new();
        for s in wanted_sprites(nums_ex) {
            let Some(mut bmp) = skin.sprite(s) else {
                continue;
            };
            // Main window and title bar sit at (0, 0): mask pixels map
            // one to one.
            if let Some(mask) = &mask {
                if s == S::MAIN_WINDOW || s == S::TITLE_BAR_SELECTED {
                    for y in 0..bmp.height {
                        for x in 0..bmp.width {
                            if !mask[(y * winamp::MAIN_W + x) as usize] {
                                bmp.rgba[((y * bmp.width + x) * 4 + 3) as usize] = 0;
                            }
                        }
                    }
                }
            }
            sprites.insert(s, Handle::from_rgba(bmp.width, bmp.height, bmp.rgba));
        }
        Self { sprites, nums_ex }
    }

    fn get(&self, s: Sprite) -> Option<&Handle> {
        self.sprites.get(&s)
    }
}

/// Clickable parts of the classic window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClassicButton {
    Minimize,
    Close,
    Previous,
    Play,
    Pause,
    Stop,
    Next,
    Eject,
    Shuffle,
    Repeat,
}

impl ClassicButton {
    const ALL: [ClassicButton; 10] = [
        ClassicButton::Minimize,
        ClassicButton::Close,
        ClassicButton::Previous,
        ClassicButton::Play,
        ClassicButton::Pause,
        ClassicButton::Stop,
        ClassicButton::Next,
        ClassicButton::Eject,
        ClassicButton::Shuffle,
        ClassicButton::Repeat,
    ];

    fn rect(self) -> L::Rect {
        match self {
            ClassicButton::Minimize => L::MINIMIZE,
            ClassicButton::Close => L::CLOSE,
            ClassicButton::Previous => L::PREVIOUS,
            ClassicButton::Play => L::PLAY,
            ClassicButton::Pause => L::PAUSE,
            ClassicButton::Stop => L::STOP,
            ClassicButton::Next => L::NEXT,
            ClassicButton::Eject => L::EJECT,
            ClassicButton::Shuffle => L::SHUFFLE,
            ClassicButton::Repeat => L::REPEAT,
        }
    }
}

fn hit(r: L::Rect, p: Point) -> bool {
    p.x >= r.0 && p.x < r.0 + r.2 && p.y >= r.1 && p.y < r.1 + r.3
}

/// What a press at `p` (1x skin coordinates) lands on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ClassicHit {
    Button(ClassicButton),
    Seek,
    Volume,
    /// Title bar outside its buttons: moves the window.
    Drag,
    None,
}

pub(crate) fn classic_hit(p: Point) -> ClassicHit {
    if let Some(b) = ClassicButton::ALL.into_iter().find(|b| hit(b.rect(), p)) {
        return ClassicHit::Button(b);
    }
    if hit(L::POSITION, p) {
        ClassicHit::Seek
    } else if hit(L::VOLUME, p) {
        ClassicHit::Volume
    } else if hit(L::TITLE_BAR, p) {
        ClassicHit::Drag
    } else {
        ClassicHit::None
    }
}

/// Fraction 0..1 along a slider for x (thumb centered under the
/// pointer, like Winamp).
pub(crate) fn slider_frac(r: L::Rect, thumb_w: f32, x: f32) -> f32 {
    let travel = r.2 - thumb_w;
    if travel <= 0.0 {
        return 0.0;
    }
    ((x - r.0 - thumb_w / 2.0) / travel).clamp(0.0, 1.0)
}

/// Marquee text, Winamp style: `3. Artist - Title (3:48)`.
pub(crate) fn marquee_text(index: Option<usize>, t: Option<&Track>, secs: f64) -> String {
    match t {
        None => String::new(),
        Some(t) => {
            let total = secs.max(0.0).round() as u64;
            let n = index.map(|i| format!("{}. ", i + 1)).unwrap_or_default();
            format!(
                "{n}{} - {} ({}:{:02})",
                t.artist,
                t.title,
                total / 60,
                total % 60
            )
        }
    }
}

/// Play state shown by the indicator and the time digits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ClassicPlay {
    Playing,
    Paused,
    Stopped,
}

/// One frame's worth of player state for the canvas.
pub(crate) struct ClassicWindow {
    pub assets: Arc<ClassicAssets>,
    pub scale: f32,
    pub play: ClassicPlay,
    pub position: f32,
    pub duration: f32,
    pub volume: f32,
    pub shuffle: bool,
    pub repeat: bool,
    pub marquee: String,
    pub marquee_step: u32,
}

/// Pointer state between events.
#[derive(Debug, Default)]
pub(crate) struct ClassicPress {
    button: Option<ClassicButton>,
    over: bool,
    drag: Option<ClassicHit>,
}

impl ClassicWindow {
    fn to_skin(&self, p: Point) -> Point {
        Point::new(p.x / self.scale, p.y / self.scale)
    }

    fn seek_value(&self, x: f32) -> f32 {
        (slider_frac(L::POSITION, L::POSITION_THUMB_W, x) * self.duration).round()
    }

    fn draw_sprite(&self, frame: &mut Frame, s: Sprite, x: f32, y: f32) {
        if let Some(h) = self.assets.get(s) {
            let k = self.scale;
            frame.draw_image(
                Rectangle::new(
                    Point::new(x * k, y * k),
                    iced::Size::new(s.w as f32 * k, s.h as f32 * k),
                ),
                canvas::Image::new(h.clone()).filter_method(FilterMethod::Nearest),
            );
        }
    }
}

impl Program<Message> for ClassicWindow {
    type State = ClassicPress;

    fn update(
        &self,
        state: &mut ClassicPress,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<Action<Message>> {
        let at = cursor.position_in(bounds).map(|p| self.to_skin(p));
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let p = at?;
                match classic_hit(p) {
                    ClassicHit::Button(b) => {
                        state.button = Some(b);
                        state.over = true;
                        Some(Action::request_redraw().and_capture())
                    }
                    ClassicHit::Seek if self.duration > 0.0 => {
                        state.drag = Some(ClassicHit::Seek);
                        Some(
                            Action::publish(Message::SeekPreview(self.seek_value(p.x)))
                                .and_capture(),
                        )
                    }
                    ClassicHit::Volume => {
                        state.drag = Some(ClassicHit::Volume);
                        let v = slider_frac(L::VOLUME, L::VOLUME_THUMB_W, p.x);
                        Some(Action::publish(Message::SetVolume(v)).and_capture())
                    }
                    ClassicHit::Drag => Some(Action::publish(Message::MiniDrag).and_capture()),
                    _ => None,
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                // Off-window moves still drive a held slider.
                let p = cursor
                    .position()
                    .map(|p| self.to_skin(Point::new(p.x - bounds.x, p.y - bounds.y)))?;
                if let Some(b) = state.button {
                    let over = hit(b.rect(), p);
                    if over != state.over {
                        state.over = over;
                        return Some(Action::request_redraw());
                    }
                    return None;
                }
                match state.drag {
                    Some(ClassicHit::Seek) => Some(
                        Action::publish(Message::SeekPreview(self.seek_value(p.x))).and_capture(),
                    ),
                    Some(ClassicHit::Volume) => Some(
                        Action::publish(Message::SetVolume(slider_frac(
                            L::VOLUME,
                            L::VOLUME_THUMB_W,
                            p.x,
                        )))
                        .and_capture(),
                    ),
                    _ => None,
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                let drag = state.drag.take();
                if let Some(b) = state.button.take() {
                    // Winamp semantics: a button fires on release, and
                    // only when the pointer is still on it.
                    return Some(if state.over {
                        Action::publish(Message::ClassicButton(b)).and_capture()
                    } else {
                        Action::request_redraw()
                    });
                }
                match drag {
                    Some(ClassicHit::Seek) => {
                        Some(Action::publish(Message::SeekRelease).and_capture())
                    }
                    Some(_) => Some(Action::request_redraw()),
                    None => None,
                }
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        state: &ClassicPress,
        renderer: &iced::Renderer,
        _theme: &iced::Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let pressed = |b: ClassicButton| state.button == Some(b) && state.over;
        self.draw_sprite(&mut frame, S::MAIN_WINDOW, 0.0, 0.0);
        self.draw_sprite(&mut frame, S::TITLE_BAR_SELECTED, 0.0, 0.0);
        if pressed(ClassicButton::Minimize) {
            self.draw_sprite(
                &mut frame,
                S::MINIMIZE_DEPRESSED,
                L::MINIMIZE.0,
                L::MINIMIZE.1,
            );
        }
        if pressed(ClassicButton::Close) {
            self.draw_sprite(&mut frame, S::CLOSE_DEPRESSED, L::CLOSE.0, L::CLOSE.1);
        }
        self.draw_sprite(
            &mut frame,
            S::CLUTTER_BAR,
            L::CLUTTER_BAR.0,
            L::CLUTTER_BAR.1,
        );
        let indicator = match self.play {
            ClassicPlay::Playing => S::PLAYING,
            ClassicPlay::Paused => S::PAUSED,
            ClassicPlay::Stopped => S::STOPPED,
        };
        self.draw_sprite(&mut frame, indicator, L::PLAY_PAUSE.0, L::PLAY_PAUSE.1);
        // Elapsed time (blank when stopped, like Winamp).
        if self.play != ClassicPlay::Stopped {
            let secs = self.position.max(0.0) as u32;
            let (m, s) = ((secs / 60).min(99), secs % 60);
            let digits = [m / 10, m % 10, s / 10, s % 10];
            for (d, x) in digits.iter().zip(L::TIME_DIGITS_X) {
                self.draw_sprite(
                    &mut frame,
                    winamp::digit(*d as u8, self.assets.nums_ex),
                    x,
                    L::TIME_Y,
                );
            }
        }
        // Song title marquee: scrolls one character per step when it
        // does not fit, clipped to its box.
        let chars: Vec<char> = self.marquee.chars().collect();
        if !chars.is_empty() {
            let cw = winamp::CHAR_W as f32;
            let fits = chars.len() as f32 * cw <= L::MARQUEE.2;
            let looped: Vec<char> = if fits {
                chars
            } else {
                chars.iter().copied().chain("  ***  ".chars()).collect()
            };
            let start = if fits {
                0
            } else {
                self.marquee_step as usize % looped.len()
            };
            // Whole-character steps: the glyphs that fit the box are
            // drawn in place, so nothing needs clipping (images in a
            // clipped canvas frame do not render).
            let fit = (L::MARQUEE.2 / cw) as usize;
            let count = if fits { looped.len() } else { fit };
            for i in 0..count {
                let c = looped[(start + i) % looped.len()];
                self.draw_sprite(
                    &mut frame,
                    winamp::glyph(c),
                    L::MARQUEE.0 + i as f32 * cw,
                    L::MARQUEE.1,
                );
            }
        }
        self.draw_sprite(&mut frame, S::MONO, L::MONO.0, L::MONO.1);
        let stereo = if self.play == ClassicPlay::Playing {
            S::STEREO_SELECTED
        } else {
            S::STEREO
        };
        self.draw_sprite(&mut frame, stereo, L::STEREO.0, L::STEREO.1);
        // Volume: background frame by level, thumb on top.
        let v = self.volume.clamp(0.0, 1.0);
        let frame_i = (v * (winamp::SLIDER_FRAMES - 1) as f32).round() as u32;
        self.draw_sprite(
            &mut frame,
            winamp::volume_frame(frame_i),
            L::VOLUME.0,
            L::VOLUME.1,
        );
        let thumb = if state.drag == Some(ClassicHit::Volume) {
            S::VOLUME_THUMB_SELECTED
        } else {
            S::VOLUME_THUMB
        };
        let vx = L::VOLUME.0 + v * (L::VOLUME.2 - L::VOLUME_THUMB_W);
        self.draw_sprite(&mut frame, thumb, vx.round(), L::VOLUME.1 + 1.0);
        // Balance (not adjustable here): centered.
        self.draw_sprite(
            &mut frame,
            winamp::balance_frame(0),
            L::BALANCE.0,
            L::BALANCE.1,
        );
        let bx = L::BALANCE.0 + (L::BALANCE.2 - L::VOLUME_THUMB_W) / 2.0;
        self.draw_sprite(&mut frame, S::BALANCE_THUMB, bx.round(), L::BALANCE.1 + 1.0);
        self.draw_sprite(&mut frame, S::EQ_BUTTON, L::EQ_BUTTON.0, L::EQ_BUTTON.1);
        self.draw_sprite(
            &mut frame,
            S::PLAYLIST_BUTTON,
            L::PLAYLIST_BUTTON.0,
            L::PLAYLIST_BUTTON.1,
        );
        // Position bar: thumb only while something plays.
        self.draw_sprite(
            &mut frame,
            S::POSITION_BACKGROUND,
            L::POSITION.0,
            L::POSITION.1,
        );
        if self.duration > 0.0 && self.play != ClassicPlay::Stopped {
            let frac = (self.position / self.duration).clamp(0.0, 1.0);
            let px = L::POSITION.0 + frac * (L::POSITION.2 - L::POSITION_THUMB_W);
            let thumb = if state.drag == Some(ClassicHit::Seek) {
                S::POSITION_THUMB_SELECTED
            } else {
                S::POSITION_THUMB
            };
            self.draw_sprite(&mut frame, thumb, px.round(), L::POSITION.1);
        }
        let buttons = [
            (ClassicButton::Previous, S::PREVIOUS, S::PREVIOUS_ACTIVE),
            (ClassicButton::Play, S::PLAY, S::PLAY_ACTIVE),
            (ClassicButton::Pause, S::PAUSE, S::PAUSE_ACTIVE),
            (ClassicButton::Stop, S::STOP, S::STOP_ACTIVE),
            (ClassicButton::Next, S::NEXT, S::NEXT_ACTIVE),
            (ClassicButton::Eject, S::EJECT, S::EJECT_ACTIVE),
        ];
        for (b, idle, active) in buttons {
            let r = b.rect();
            self.draw_sprite(&mut frame, if pressed(b) { active } else { idle }, r.0, r.1);
        }
        let shuffle = match (self.shuffle, pressed(ClassicButton::Shuffle)) {
            (false, false) => S::SHUFFLE,
            (false, true) => S::SHUFFLE_DEPRESSED,
            (true, false) => S::SHUFFLE_SELECTED,
            (true, true) => S::SHUFFLE_SELECTED_DEPRESSED,
        };
        self.draw_sprite(&mut frame, shuffle, L::SHUFFLE.0, L::SHUFFLE.1);
        let repeat = match (self.repeat, pressed(ClassicButton::Repeat)) {
            (false, false) => S::REPEAT,
            (false, true) => S::REPEAT_DEPRESSED,
            (true, false) => S::REPEAT_SELECTED,
            (true, true) => S::REPEAT_SELECTED_DEPRESSED,
        };
        self.draw_sprite(&mut frame, repeat, L::REPEAT.0, L::REPEAT.1);
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        state: &ClassicPress,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if state.drag.is_some() || state.button.is_some() {
            return mouse::Interaction::Pointer;
        }
        match cursor
            .position_in(bounds)
            .map(|p| classic_hit(self.to_skin(p)))
        {
            Some(ClassicHit::Button(_) | ClassicHit::Seek | ClassicHit::Volume) => {
                mouse::Interaction::Pointer
            }
            _ => mouse::Interaction::default(),
        }
    }
}

impl AppState {
    /// The skin file of the active theme, when it has one on disk.
    pub(crate) fn active_skin_path(&self) -> Option<std::path::PathBuf> {
        let file = self.active_theme().skin.as_ref()?;
        let path = themes_dir(&self.library_path).join(file);
        path.is_file().then_some(path)
    }

    /// Keep the decoded skin in step with the active theme: decoded
    /// once per file (path + modification time), dropped when the
    /// theme has no skin. `apply_theme` (every glide frame too) only
    /// compares the theme's skin name; `recheck` (theme reloads) also
    /// stats the file, so an edited skin is decoded again.
    pub(crate) fn sync_classic_skin(&mut self, recheck: bool) {
        if !recheck {
            let wanted = self.active_theme().skin.as_ref();
            let loaded = self
                .classic
                .as_ref()
                .and_then(|((p, _), _)| p.file_name())
                .and_then(|n| n.to_str());
            if wanted.map(String::as_str) == loaded || (wanted.is_none() && loaded.is_none()) {
                return;
            }
        }
        let key = self.active_skin_path().map(|p| {
            let mtime = std::fs::metadata(&p)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_millis());
            (p, mtime)
        });
        let current = self.classic.as_ref().map(|(k, _)| k);
        if key.as_ref() == current {
            return;
        }
        self.classic = key.and_then(|(path, mtime)| match ClassicSkin::open(&path) {
            Ok(skin) => {
                // Shape the window wherever it can be transparent.
                let shaped = !MiniPlatform::detect().opaque_window();
                Some(((path, mtime), Arc::new(ClassicAssets::build(&skin, shaped))))
            }
            Err(e) => {
                yutu_core::app_log::warn("skin", format_args!("{}: {e}", path.display()));
                None
            }
        });
    }

    /// Mini window size for its style: the skin's window, or the pill
    /// (with or without lyrics).
    pub(crate) fn mini_size(
        &self,
        lyrics: bool,
        classic: bool,
        platform: MiniPlatform,
    ) -> iced::Size {
        if classic {
            self.classic_size()
        } else {
            mini_window_size(lyrics, self.mini_scale(), platform)
        }
    }

    /// After a theme change: switch an open mini player between the
    /// pill and the classic window (and resize it) when the active
    /// theme gained or lost its skin, or the classic size changed.
    pub(crate) fn sync_mini_style(&mut self, force_resize: bool) -> iced::Task<Message> {
        let want = self.classic_active();
        let Some(mini) = self.mini else {
            return iced::Task::none();
        };
        if mini.classic == want && !(force_resize && want) {
            return iced::Task::none();
        }
        let size = self.mini_size(mini.lyrics, want, mini.platform);
        if let Some(m) = self.mini.as_mut() {
            m.classic = want;
        }
        crate::mini_player::mini_resize(mini.platform, mini.id, size)
    }

    /// The classic window draws instead of the pill.
    pub(crate) fn classic_active(&self) -> bool {
        self.classic.is_some()
    }

    /// Classic window size (logical px).
    pub(crate) fn classic_size(&self) -> iced::Size {
        let k = if self.skin_double { 2.0 } else { 1.0 };
        iced::Size::new(winamp::MAIN_W as f32 * k, winamp::MAIN_H as f32 * k)
    }

    /// The play state the indicator shows (stopped: nothing loaded, or
    /// a stop with nothing heard since).
    pub(crate) fn classic_play(&self) -> ClassicPlay {
        if self.queue.current().is_none()
            || (!self.paused && !self.heard_audio && self.stream_opened_at.is_none())
        {
            ClassicPlay::Stopped
        } else if self.paused {
            ClassicPlay::Paused
        } else {
            ClassicPlay::Playing
        }
    }

    /// The classic window for the mini player.
    pub(crate) fn classic_view(&self) -> iced::Element<'_, Message> {
        let Some((_, assets)) = &self.classic else {
            return iced::widget::Space::new().into();
        };
        let size = self.classic_size();
        let duration = self.audio_duration();
        let position = self
            .seek_drag
            .map(f64::from)
            .unwrap_or(self.position_secs)
            .clamp(0.0, duration.max(0.0));
        iced::widget::canvas(ClassicWindow {
            assets: assets.clone(),
            scale: size.width / winamp::MAIN_W as f32,
            play: self.classic_play(),
            position: position as f32,
            duration: duration as f32,
            volume: if self.muted { 0.0 } else { self.volume },
            shuffle: self.queue.shuffle,
            repeat: self.queue.repeat != yutu_player::RepeatMode::Off,
            marquee: marquee_text(self.queue.position(), self.queue.current(), duration),
            marquee_step: self.classic_marquee,
        })
        .width(iced::Length::Fixed(size.width))
        .height(iced::Length::Fixed(size.height))
        .into()
    }

    /// A classic button released over itself: the app's own actions.
    pub(crate) fn classic_button(&mut self, b: ClassicButton) -> iced::Task<Message> {
        match b {
            ClassicButton::Close => self.update(Message::MiniClose),
            // No minimize on purpose (a minimized mini window cannot be
            // restored on Wayland): back to the full app instead, like
            // eject (Winamp's "open file") does.
            ClassicButton::Minimize | ClassicButton::Eject => self.update(Message::MiniRestore),
            ClassicButton::Previous => self.update(Message::Prev),
            ClassicButton::Next => self.update(Message::Next),
            ClassicButton::Stop => self.update(Message::Stop),
            ClassicButton::Pause => match self.classic_play() {
                ClassicPlay::Stopped => iced::Task::none(),
                _ => self.update(Message::TogglePause),
            },
            ClassicButton::Play => match self.classic_play() {
                ClassicPlay::Paused => self.update(Message::TogglePause),
                // Winamp's Play restarts the song that is playing.
                ClassicPlay::Playing => self.update(Message::SeekToMs(0)),
                ClassicPlay::Stopped => self.play_current_task(),
            },
            ClassicButton::Shuffle => self.update(Message::ToggleShuffle),
            ClassicButton::Repeat => self.update(Message::CycleRepeat),
        }
    }

    /// The title marquee needs stepping (classic window open with a
    /// title too long for its box).
    pub(crate) fn classic_marquee_running(&self) -> bool {
        self.mini.is_some_and(|m| m.classic)
            && self.classic.is_some()
            && marquee_text(
                self.queue.position(),
                self.queue.current(),
                self.audio_duration(),
            )
            .chars()
            .count() as f32
                * winamp::CHAR_W as f32
                > L::MARQUEE.2
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hits_follow_the_winamp_layout() {
        assert_eq!(
            classic_hit(Point::new(20.0, 95.0)),
            ClassicHit::Button(ClassicButton::Previous)
        );
        assert_eq!(
            classic_hit(Point::new(50.0, 95.0)),
            ClassicHit::Button(ClassicButton::Play)
        );
        assert_eq!(
            classic_hit(Point::new(268.0, 7.0)),
            ClassicHit::Button(ClassicButton::Close)
        );
        assert_eq!(classic_hit(Point::new(100.0, 7.0)), ClassicHit::Drag);
        assert_eq!(classic_hit(Point::new(100.0, 76.0)), ClassicHit::Seek);
        assert_eq!(classic_hit(Point::new(140.0, 62.0)), ClassicHit::Volume);
        assert_eq!(
            classic_hit(Point::new(190.0, 95.0)),
            ClassicHit::Button(ClassicButton::Shuffle)
        );
        assert_eq!(
            classic_hit(Point::new(220.0, 95.0)),
            ClassicHit::Button(ClassicButton::Repeat)
        );
        assert_eq!(classic_hit(Point::new(60.0, 50.0)), ClassicHit::None);
    }

    #[test]
    fn sliders_center_the_thumb_under_the_pointer() {
        let r = L::POSITION;
        assert_eq!(slider_frac(r, 29.0, r.0), 0.0);
        assert_eq!(slider_frac(r, 29.0, r.0 + r.2), 1.0);
        let mid = r.0 + 14.5 + (r.2 - 29.0) / 2.0;
        assert!((slider_frac(r, 29.0, mid) - 0.5).abs() < 1e-4);
    }

    #[test]
    fn marquee_reads_like_winamp() {
        let t = yutu_core::Track {
            title: "Song".into(),
            artist: "Band".into(),
            ..yutu_core::MockBackend::fixture_tracks()[0].clone()
        };
        assert_eq!(
            marquee_text(Some(2), Some(&t), 228.4),
            "3. Band - Song (3:48)"
        );
        assert_eq!(marquee_text(None, Some(&t), 5.0), "Band - Song (0:05)");
        assert_eq!(marquee_text(None, None, 5.0), "");
    }
}
