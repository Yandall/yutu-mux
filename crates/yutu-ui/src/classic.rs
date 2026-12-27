//! Classic Winamp mini player: when the active theme carries a `.wsz`
//! skin (`yutu_core::winamp`), the mini player draws the skin's
//! windows stacked like Winamp 2: the 275x116 main window, then the
//! equalizer and the playlist (each toggled by the main window's EQ
//! and PL buttons). One canvas program paints every sprite and turns
//! clicks into the app's own messages (no side doors: seeking previews
//! with `SeekPreview` and commits on `SeekRelease` like the player
//! bar; EQ bands use `SetEqBand`, the playlist `QueueJump`).
//!
//! Rules:
//! - Sprites are cropped once per skin file (`ClassicAssets`, cached by
//!   path + modification time), never per frame.
//! - Missing sheets just leave their parts undrawn (the base skin is
//!   Nullsoft's and cannot ship as a fallback); a skin without
//!   `eqmain.bmp` / `pledit.bmp` shows no equalizer / playlist.
//! - The skin's `region.txt` shape cuts the main window on platforms
//!   with a transparent mini window; Windows keeps the rectangle.
//! - Size: the skin's pixels times `skin_scale` (1x, 1.5x, 2x, 3x).

use super::*;
use crate::mini_player::{mini_window_size, MiniPlatform};
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Program};
use iced::widget::image::{FilterMethod, Handle};
use iced::{mouse, Point, Rectangle};
use std::collections::HashMap;
use std::sync::Arc;
use yutu_core::winamp::{self, layout as L, sprites as S, ClassicSkin, Sprite};
use yutu_core::Track;

/// Pref: classic window scale (1 to 4, quarter steps).
pub(crate) const SKIN_SCALE_PREF: &str = "skin_scale";
/// Prefs: equalizer / playlist windows shown.
pub(crate) const SKIN_EQ_PREF: &str = "skin_eq";
pub(crate) const SKIN_PL_PREF: &str = "skin_pl";
/// Prefs: windows shaded (collapsed to their title strip).
pub(crate) const SKIN_MAIN_SHADE_PREF: &str = "skin_main_shade";
pub(crate) const SKIN_EQ_SHADE_PREF: &str = "skin_eq_shade";
pub(crate) const SKIN_PL_SHADE_PREF: &str = "skin_pl_shade";
/// Pref: the time display counts down.
pub(crate) const SKIN_REMAINING_PREF: &str = "skin_remaining";
/// Scale range (drag the bottom-right corner, `ctl theme size`). 2x
/// by default: 1x is the 1998 pixel size, tiny on today's screens.
pub(crate) const SKIN_SCALE_MIN: f32 = 1.0;
pub(crate) const SKIN_SCALE_MAX: f32 = 4.0;
pub(crate) const SKIN_SCALE_DEFAULT: f32 = 2.0;
/// Scales settle on quarter steps when a resize ends (nearest-neighbor
/// pixels stay even-looking).
const SKIN_SCALE_STEP: f32 = 0.25;
/// How often the song title marquee steps one character.
pub(crate) const MARQUEE_STEP_MS: u64 = 200;
/// Spectrum analyzer refresh while it moves (about 25 frames a second).
pub(crate) const VIS_TICK_MS: u64 = 40;
/// Analyzer bars (Winamp's 19; the player measures the same count).
pub(crate) const VIS_BANDS: usize = 19;
/// Band level range shown, in dB: the floor is an empty bar, the top
/// a full one (a loud master's half-octave bands sit near -25 dB).
const VIS_FLOOR_DB: f32 = -66.0;
const VIS_TOP_DB: f32 = -12.0;
/// Lift per band, low to high (music carries less energy up top than
/// the pink noise the range was set with; Winamp's bars stay lively).
const VIS_TILT_DB: f32 = 0.35;
/// Bar fall per tick (bars jump up, sink back smoothly).
const VIS_FALL: f32 = 0.06;
/// Peak dot fall per tick (slower than the bars, so they float).
const VIS_PEAK_FALL: f32 = 0.015;

/// One band's level in dB as a 0..1 bar height.
pub(crate) fn vis_frac(db: f32, band: usize) -> f32 {
    if db.is_finite() {
        let lifted = db + VIS_TILT_DB * band as f32;
        ((lifted - VIS_FLOOR_DB) / (VIS_TOP_DB - VIS_FLOOR_DB)).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// The spectrum analyzer's bars and peak dots (0..1 each).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct ClassicVis {
    pub bars: [f32; VIS_BANDS],
    pub peaks: [f32; VIS_BANDS],
}

impl ClassicVis {
    /// Nothing left to draw (every bar and peak down).
    pub(crate) fn at_rest(&self) -> bool {
        self.bars.iter().chain(&self.peaks).all(|v| *v <= 0.0)
    }

    /// One step toward the measured heights (`None`: silence): bars
    /// rise at once and fall gently, peaks ride the bars and float down
    /// slower.
    pub(crate) fn step(&mut self, target: Option<&[f32]>) {
        for i in 0..VIS_BANDS {
            let t = target.and_then(|t| t.get(i)).copied().unwrap_or(0.0);
            let bar = &mut self.bars[i];
            *bar = if t >= *bar {
                t
            } else {
                (*bar - VIS_FALL).max(t)
            };
            self.peaks[i] = (self.peaks[i] - VIS_PEAK_FALL).max(*bar).max(0.0);
        }
    }
}

/// Two clicks on a playlist row within this play it (Winamp).
const DOUBLE_CLICK_MS: u128 = 400;
/// Resize grip: this many skin pixels square at the bottom-right.
const RESIZE_GRIP: f32 = 10.0;
/// Compositor-driven resizes (Hyprland) settle once no size change
/// arrived for this long.
pub(crate) const RESIZE_SETTLE_MS: u128 = 400;

/// A scale inside the range (garbage: the default), unsnapped.
pub(crate) fn clamp_skin_scale(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(SKIN_SCALE_MIN, SKIN_SCALE_MAX)
    } else {
        SKIN_SCALE_DEFAULT
    }
}

/// A scale inside the range, on a quarter step (saved values).
pub(crate) fn snap_skin_scale(v: f32) -> f32 {
    let v = clamp_skin_scale(v);
    (v / SKIN_SCALE_STEP).round() * SKIN_SCALE_STEP
}

/// A skin's sprites as image handles, plus the colors its equalizer
/// graph and playlist use.
#[derive(Debug)]
pub(crate) struct ClassicAssets {
    sprites: HashMap<Sprite, Handle>,
    /// `nums_ex.bmp` present (preferred for the time digits).
    nums_ex: bool,
    /// The skin has an equalizer / playlist window.
    pub(crate) has_eq: bool,
    pub(crate) has_pl: bool,
    /// The graph's line colors as 1x1 images (canvas fills draw
    /// beneath images, so the curve over the graph background must be
    /// images too).
    eq_dots: Vec<Handle>,
    /// Analyzer bars by height, as column images (bar `h` pixels tall
    /// is `vis_bars[h - 1]`): the main window's 16-row box and the
    /// shaded strip's 5-row one. Colors by row, Winamp style: the
    /// skin's `viscolor.txt` spectrum rows (loud on top), or a green to
    /// red ramp when the skin has none.
    vis_bars: Vec<Handle>,
    vis_bars_shade: Vec<Handle>,
    /// Peak dot color (`viscolor.txt` row 23) as a 1x1 image.
    vis_peak: Handle,
    pl_normal: iced::Color,
    pl_current: iced::Color,
    pl_bg: iced::Color,
    pl_selected: iced::Color,
}

/// Every sprite the windows draw (static ones plus every slider frame,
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
        S::EQ_BUTTON_SELECTED,
        S::PLAYLIST_BUTTON,
        S::PLAYLIST_BUTTON_SELECTED,
        S::STEREO,
        S::STEREO_SELECTED,
        S::MONO,
        winamp::balance_frame(0),
        S::EQ_WINDOW,
        S::EQ_TITLE_BAR_SELECTED,
        S::EQ_SLIDER_THUMB,
        S::EQ_SLIDER_THUMB_SELECTED,
        S::EQ_CLOSE_ACTIVE,
        S::EQ_ON,
        S::EQ_ON_DEPRESSED,
        S::EQ_ON_SELECTED,
        S::EQ_ON_SELECTED_DEPRESSED,
        S::EQ_AUTO,
        S::EQ_GRAPH_BACKGROUND,
        S::EQ_PRESETS,
        S::EQ_PRESETS_SELECTED,
        S::EQ_PREAMP_LINE,
        S::PL_TOP_TILE,
        S::PL_TOP_LEFT,
        S::PL_TITLE,
        S::PL_TOP_RIGHT,
        S::PL_LEFT_TILE,
        S::PL_RIGHT_TILE,
        S::PL_BOTTOM_LEFT,
        S::PL_BOTTOM_RIGHT,
        S::PL_SCROLL_HANDLE,
        S::PL_SCROLL_HANDLE_SELECTED,
        S::PL_CLOSE_SELECTED,
        S::PL_COLLAPSE_SELECTED,
        S::PL_EXPAND_SELECTED,
        S::PL_SHADE,
        S::PL_SHADE_LEFT,
        S::PL_SHADE_RIGHT_SELECTED,
        S::OPTIONS_DEPRESSED,
        S::SHADE_DEPRESSED,
        S::MAIN_SHADE,
        S::MAIN_SHADE_BUTTON_DEPRESSED,
        S::MAIN_SHADE_POSITION,
        S::MAIN_SHADE_THUMB,
        S::CLUTTER_O,
        S::CLUTTER_A,
        S::CLUTTER_I,
        S::CLUTTER_D,
        S::MINUS,
        S::MINUS_EX,
        S::EQ_SHADE,
        S::EQ_SHADE_MAXIMIZE_ACTIVE,
        S::EQ_MINIMIZE_ACTIVE,
        S::EQ_SHADE_CLOSE_ACTIVE,
    ];
    v.extend((0..winamp::SLIDER_FRAMES).map(winamp::volume_frame));
    v.extend((0..winamp::SLIDER_FRAMES).map(winamp::eq_slider_frame));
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
        let p = skin.pledit;
        // viscolor.txt rows 2..=17 run loud (top) to quiet (bottom).
        let rgba = |c: yutu_core::theme::Rgba| [c.r, c.g, c.b, 0xFF];
        let grad: Vec<[u8; 4]> = if skin.viscolor.len() >= 18 {
            skin.viscolor[2..18].iter().map(|c| rgba(*c)).collect()
        } else {
            (0..16)
                .map(|i| {
                    let t = 1.0 - i as f32 / 15.0;
                    let green = yutu_core::theme::Rgba::rgb(0x20, 0xD0, 0x20);
                    let yellow = yutu_core::theme::Rgba::rgb(0xE8, 0xD0, 0x20);
                    let red = yutu_core::theme::Rgba::rgb(0xE8, 0x30, 0x20);
                    rgba(if t < 0.6 {
                        green.mix(yellow, t / 0.6)
                    } else {
                        yellow.mix(red, (t - 0.6) / 0.4)
                    })
                })
                .collect()
        };
        // A bar `h` tall shows the bottom `h` rows of the box.
        let columns = |rows: &[[u8; 4]]| -> Vec<Handle> {
            (1..=rows.len())
                .map(|h| {
                    let px = rows[rows.len() - h..].concat();
                    Handle::from_rgba(1, h as u32, px)
                })
                .collect()
        };
        let shade_rows: Vec<[u8; 4]> = (0..5).map(|y| grad[(y * 16 + 8) / 5]).collect();
        let peak = skin
            .viscolor
            .get(23)
            .copied()
            .unwrap_or(yutu_core::theme::Rgba::rgb(0x96, 0x96, 0x96));
        Self {
            vis_bars: columns(&grad),
            vis_bars_shade: columns(&shade_rows),
            vis_peak: Handle::from_rgba(1, 1, rgba(peak).to_vec()),
            sprites,
            nums_ex,
            has_eq: skin.has(winamp::Sheet::Eqmain),
            has_pl: skin.has(winamp::Sheet::Pledit),
            eq_dots: skin
                .eq_line_colors()
                .into_iter()
                .map(|c| Handle::from_rgba(1, 1, vec![c.r, c.g, c.b, 0xFF]))
                .collect(),
            pl_normal: to_color(p.normal),
            pl_current: to_color(p.current),
            pl_bg: to_color(p.normal_bg),
            pl_selected: to_color(p.selected_bg),
        }
    }

    fn get(&self, s: Sprite) -> Option<&Handle> {
        self.sprites.get(&s)
    }
}

/// Which windows the stack shows, where they start (skin px), and
/// which are shaded (collapsed to a 14px strip, Winamp's windowshade).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Stack {
    pub main_shade: bool,
    pub eq_y: Option<f32>,
    pub eq_shade: bool,
    pub pl_y: Option<f32>,
    pub pl_shade: bool,
}

impl Stack {
    #[cfg(test)]
    pub(crate) fn new(eq: bool, pl: bool) -> Self {
        Self::shaded(eq, pl, false, false, false)
    }

    pub(crate) fn shaded(
        eq: bool,
        pl: bool,
        main_shade: bool,
        eq_shade: bool,
        pl_shade: bool,
    ) -> Self {
        let main_h = if main_shade {
            L::SHADE_H
        } else {
            winamp::MAIN_H as f32
        };
        let eq_h = if eq_shade { L::SHADE_H } else { L::EQ_H };
        Self {
            main_shade,
            eq_y: eq.then_some(main_h),
            eq_shade,
            pl_y: pl.then_some(main_h + if eq { eq_h } else { 0.0 }),
            pl_shade,
        }
    }

    fn main_h(self) -> f32 {
        if self.main_shade {
            L::SHADE_H
        } else {
            winamp::MAIN_H as f32
        }
    }

    fn eq_h(self) -> f32 {
        if self.eq_shade {
            L::SHADE_H
        } else {
            L::EQ_H
        }
    }

    fn pl_h(self) -> f32 {
        if self.pl_shade {
            L::SHADE_H
        } else {
            L::PL_H
        }
    }

    /// Total height (skin px).
    pub(crate) fn height(self) -> f32 {
        self.main_h()
            + if self.eq_y.is_some() {
                self.eq_h()
            } else {
                0.0
            }
            + if self.pl_y.is_some() {
                self.pl_h()
            } else {
                0.0
            }
    }
}

/// Clickable parts of the classic windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClassicButton {
    /// Title bar options (Winamp's main menu): opens the app.
    Options,
    /// Windowshade toggles (main, equalizer, playlist).
    Shade,
    EqShade,
    PlShade,
    /// Clutter bar: O (options) and I (file info) open the app, D
    /// toggles double size.
    ClutterO,
    ClutterI,
    ClutterD,
    /// The time display: elapsed / remaining.
    Time,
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
    /// Main window EQ / PL buttons: show or hide those windows.
    ToggleEq,
    TogglePl,
    /// Equalizer window.
    EqClose,
    EqOn,
    EqPresets,
    /// Playlist window.
    PlClose,
    PlAdd,
    PlRemove,
    /// Playlist Sel: selects the current song.
    PlSelect,
    /// Playlist List: opens the app (its queue).
    PlList,
}

/// Shade button spot on every title bar.
const SHADE_BTN: L::Rect = (254.0, 3.0, 9.0, 9.0);

fn shift(r: L::Rect, dy: f32) -> L::Rect {
    (r.0, r.1 + dy, r.2, r.3)
}

fn hit(r: L::Rect, p: Point) -> bool {
    p.x >= r.0 && p.x < r.0 + r.2 && p.y >= r.1 && p.y < r.1 + r.3
}

/// The playlist's bottom bar parts, at the window's bottom edge `by`.
fn pl_bottom_buttons(by: f32) -> Vec<(ClassicButton, L::Rect)> {
    let (rx, ry) = (125.0 + L::PL_MINI_BUTTONS.0, by + L::PL_MINI_BUTTONS.1);
    let mini = [
        ClassicButton::Previous,
        ClassicButton::Play,
        ClassicButton::Pause,
        ClassicButton::Stop,
        ClassicButton::Next,
        ClassicButton::Eject,
    ];
    let mut v: Vec<(ClassicButton, L::Rect)> = mini
        .into_iter()
        .enumerate()
        .map(|(i, b)| (b, (rx + i as f32 * 10.0, ry, 10.0, 10.0)))
        .collect();
    v.push((ClassicButton::PlAdd, shift(L::PL_ADD, by + L::PL_BOTTOM_H)));
    v.push((
        ClassicButton::PlRemove,
        shift(L::PL_REMOVE, by + L::PL_BOTTOM_H),
    ));
    v.push((
        ClassicButton::PlSelect,
        shift(L::PL_SELECT, by + L::PL_BOTTOM_H),
    ));
    let list = L::PL_LIST_RIGHT;
    v.push((
        ClassicButton::PlList,
        (275.0 + list.0, by + L::PL_BOTTOM_H + list.1, list.2, list.3),
    ));
    v
}

/// Every button with its rectangle for a stack.
fn buttons(stack: Stack) -> Vec<(ClassicButton, L::Rect)> {
    let mut v = vec![
        (ClassicButton::Options, L::OPTIONS),
        (ClassicButton::Minimize, L::MINIMIZE),
        (ClassicButton::Shade, SHADE_BTN),
        (ClassicButton::Close, L::CLOSE),
    ];
    if stack.main_shade {
        let transport = [
            ClassicButton::Previous,
            ClassicButton::Play,
            ClassicButton::Pause,
            ClassicButton::Stop,
            ClassicButton::Next,
            ClassicButton::Eject,
        ];
        v.extend(transport.into_iter().zip(L::SHADE_TRANSPORT));
    } else {
        v.extend([
            (ClassicButton::Previous, L::PREVIOUS),
            (ClassicButton::Play, L::PLAY),
            (ClassicButton::Pause, L::PAUSE),
            (ClassicButton::Stop, L::STOP),
            (ClassicButton::Next, L::NEXT),
            (ClassicButton::Eject, L::EJECT),
            (ClassicButton::Shuffle, L::SHUFFLE),
            (ClassicButton::Repeat, L::REPEAT),
            (ClassicButton::ToggleEq, L::EQ_BUTTON),
            (ClassicButton::TogglePl, L::PLAYLIST_BUTTON),
            (ClassicButton::ClutterO, L::CLUTTER_O),
            (ClassicButton::ClutterI, L::CLUTTER_I),
            (ClassicButton::ClutterD, L::CLUTTER_D),
            (ClassicButton::Time, L::TIME),
        ]);
    }
    if let Some(y) = stack.eq_y {
        v.push((ClassicButton::EqClose, shift(L::EQ_CLOSE, y)));
        v.push((ClassicButton::EqShade, shift(L::EQ_SHADE, y)));
        if !stack.eq_shade {
            v.push((ClassicButton::EqOn, shift(L::EQ_ON, y)));
            v.push((ClassicButton::EqPresets, shift(L::EQ_PRESETS, y)));
        }
    }
    if let Some(y) = stack.pl_y {
        v.push((ClassicButton::PlClose, shift(L::PL_CLOSE, y)));
        v.push((ClassicButton::PlShade, shift(L::PL_SHADE, y)));
        if !stack.pl_shade {
            v.extend(pl_bottom_buttons(y + L::PL_H - L::PL_BOTTOM_H));
        }
    }
    v
}

/// What a press at `p` (1x skin coordinates) lands on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum ClassicHit {
    /// A button (and its rectangle, so a release can check it).
    Button(ClassicButton, L::Rect),
    Seek,
    /// The shaded main window's small position bar.
    ShadeSeek,
    Volume,
    /// Equalizer band slider `i`.
    EqBand(usize),
    /// Equalizer preamp slider.
    Preamp,
    /// Balance (no balance in the app: shows its status only).
    Balance,
    /// Playlist row (index into the visible rows).
    PlRow(usize),
    PlScroll,
    /// A title bar outside its buttons: moves the window.
    Drag,
    /// The bottom-right corner: resizes (keeps the skin's aspect).
    Resize,
    None,
}

pub(crate) fn classic_hit(p: Point, stack: Stack) -> ClassicHit {
    let h = stack.height();
    if hit(
        (
            275.0 - RESIZE_GRIP,
            h - RESIZE_GRIP,
            RESIZE_GRIP,
            RESIZE_GRIP,
        ),
        p,
    ) {
        return ClassicHit::Resize;
    }
    if let Some((b, r)) = buttons(stack).into_iter().find(|(_, r)| hit(*r, p)) {
        return ClassicHit::Button(b, r);
    }
    if stack.main_shade {
        if hit(L::SHADE_POSITION, p) {
            return ClassicHit::ShadeSeek;
        }
    } else if hit(L::POSITION, p) {
        return ClassicHit::Seek;
    } else if hit(L::VOLUME, p) {
        return ClassicHit::Volume;
    } else if hit(L::BALANCE, p) {
        return ClassicHit::Balance;
    }
    if hit(L::TITLE_BAR, p) {
        return ClassicHit::Drag;
    }
    if let Some(y) = stack.eq_y {
        if hit(shift(L::EQ_TITLE_BAR, y), p) {
            return ClassicHit::Drag;
        }
        if !stack.eq_shade {
            if hit(shift(L::EQ_PREAMP, y), p) {
                return ClassicHit::Preamp;
            }
            for (i, x) in L::EQ_BANDS_X.iter().enumerate() {
                if hit((*x, y + L::EQ_BAND_Y, L::EQ_BAND_W, L::EQ_BAND_H), p) {
                    return ClassicHit::EqBand(i);
                }
            }
        }
    }
    if let Some(y) = stack.pl_y {
        let top = if stack.pl_shade {
            L::SHADE_H
        } else {
            L::PL_TOP_H
        };
        if hit((0.0, y, 275.0, top), p) {
            return ClassicHit::Drag;
        }
        if !stack.pl_shade {
            let list = shift(L::PL_LIST, y);
            if hit(list, p) {
                let row = ((p.y - list.1 - L::PL_LIST_PAD) / L::PL_ROW_H).floor();
                return if row >= 0.0 && (row as usize) < pl_visible_rows() {
                    ClassicHit::PlRow(row as usize)
                } else {
                    ClassicHit::None
                };
            }
            if hit((L::PL_SCROLL_X, list.1, 8.0, list.3), p) {
                return ClassicHit::PlScroll;
            }
        }
    }
    ClassicHit::None
}

/// Playlist rows that fit the list box.
pub(crate) fn pl_visible_rows() -> usize {
    ((L::PL_LIST.3 - 2.0 * L::PL_LIST_PAD) / L::PL_ROW_H) as usize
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

/// EQ gain for a pointer y on a band (top = +12 dB), window top `wy`.
pub(crate) fn eq_gain_at(y: f32, wy: f32) -> f32 {
    let travel = L::EQ_BAND_H - L::EQ_THUMB;
    let frac = ((y - wy - L::EQ_BAND_Y - L::EQ_THUMB / 2.0) / travel).clamp(0.0, 1.0);
    yutu_player::MAX_GAIN_DB - frac * (yutu_player::MAX_GAIN_DB - yutu_player::MIN_GAIN_DB)
}

/// 0..1 position of a gain in the EQ range.
fn gain_frac(g: f32) -> f32 {
    ((g - yutu_player::MIN_GAIN_DB) / (yutu_player::MAX_GAIN_DB - yutu_player::MIN_GAIN_DB))
        .clamp(0.0, 1.0)
}

/// An EQ gain the way it lands (half-dB steps), signed.
fn db_text(g: f32) -> String {
    format!("{:+.1} DB", (g * 2.0).round() / 2.0)
}

/// Band frequency label: `62HZ`, `1KHZ`, `16KHZ`.
fn freq_text(i: usize) -> String {
    let f = yutu_player::EQ_FREQUENCIES[i.min(yutu_player::BAND_COUNT - 1)];
    if f >= 1000.0 {
        format!("{}KHZ", (f / 1000.0).round())
    } else {
        format!("{}HZ", f.round())
    }
}

/// Status text for a held control (shown in the title marquee).
pub(crate) fn status_for(hit: ClassicHit, value: f32, duration: f32) -> Option<String> {
    Some(match hit {
        ClassicHit::Seek | ClassicHit::ShadeSeek => {
            let pct = if duration > 0.0 {
                (value / duration * 100.0).round() as u32
            } else {
                0
            };
            format!(
                "SEEK TO: {}/{} ({pct}%)",
                clock(value.max(0.0) as u64),
                clock(duration.max(0.0) as u64)
            )
        }
        ClassicHit::Volume => format!("VOLUME: {}%", (value * 100.0).round() as u32),
        ClassicHit::Balance => "BALANCE: CENTER".to_string(),
        ClassicHit::EqBand(i) => format!("EQ: {} {}", freq_text(i), db_text(value)),
        ClassicHit::Preamp => format!("PREAMP: {}", db_text(value)),
        _ => return None,
    })
}

/// `m:ss` (or `h:mm:ss` past an hour).
fn clock(secs: u64) -> String {
    if secs >= 3600 {
        format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
    } else {
        format!("{}:{:02}", secs / 60, secs % 60)
    }
}

/// Marquee text, Winamp style: `3. Artist - Title (3:48)`.
pub(crate) fn marquee_text(index: Option<usize>, t: Option<&Track>, secs: f64) -> String {
    match t {
        None => String::new(),
        Some(t) => {
            let n = index.map(|i| format!("{}. ", i + 1)).unwrap_or_default();
            format!(
                "{n}{} - {} ({})",
                t.artist,
                t.title,
                clock(secs.max(0.0).round() as u64)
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
pub(crate) struct ClassicWindow<'a> {
    pub assets: Arc<ClassicAssets>,
    pub scale: f32,
    pub stack: Stack,
    pub play: ClassicPlay,
    pub position: f32,
    pub duration: f32,
    pub volume: f32,
    pub shuffle: bool,
    pub repeat: bool,
    pub marquee: String,
    pub marquee_step: u32,
    pub eq_on: bool,
    pub eq_gains: [f32; yutu_player::BAND_COUNT],
    pub eq_preamp: f32,
    pub tracks: &'a [Track],
    pub current: Option<usize>,
    /// The time display counts down (remaining time).
    pub remaining: bool,
    /// Spectrum analyzer (main window box and shaded strip).
    pub vis: ClassicVis,
    /// Resize through the compositor (Hyprland keeps a resized
    /// window's center, so a client-side drag would chase itself).
    pub native_resize: bool,
}

/// Pointer state between events.
#[derive(Debug, Default)]
pub(crate) struct ClassicPress {
    button: Option<(ClassicButton, L::Rect)>,
    over: bool,
    drag: Option<ClassicHit>,
    /// Playlist: selected row (queue index), first row shown while
    /// the user scrolls by hand (`None`: follow the current song),
    /// the song that was current when they did, and the last click
    /// (for double clicks).
    selected: Option<usize>,
    scroll: Option<usize>,
    scrolled_at: Option<usize>,
    last_click: Option<(usize, std::time::Instant)>,
    /// Corner drag in progress: where it started (window px) and the
    /// scale then.
    resize: Option<(Point, f32)>,
    /// What a held control is setting, shown in the title marquee
    /// (Winamp: "VOLUME: 48%", "EQ: 250HZ +3.0 DB").
    status: Option<String>,
}

impl ClassicWindow<'_> {
    fn to_skin(&self, p: Point) -> Point {
        Point::new(p.x / self.scale, p.y / self.scale)
    }

    fn seek_value(&self, x: f32) -> f32 {
        (slider_frac(L::POSITION, L::POSITION_THUMB_W, x) * self.duration).round()
    }

    /// A held slider at `p`: its message, with the marquee status set.
    fn slide(&self, state: &mut ClassicPress, hit: ClassicHit, p: Point) -> Action<Message> {
        let eq_y = self.stack.eq_y.unwrap_or(0.0);
        let (msg, value) = match hit {
            ClassicHit::Seek => {
                let v = self.seek_value(p.x);
                (Message::SeekPreview(v), v)
            }
            ClassicHit::ShadeSeek => {
                let v = self.shade_seek_value(p.x);
                (Message::SeekPreview(v), v)
            }
            ClassicHit::Volume => {
                let v = slider_frac(L::VOLUME, L::VOLUME_THUMB_W, p.x);
                (Message::SetVolume(v), v)
            }
            ClassicHit::EqBand(i) => {
                let g = eq_gain_at(p.y, eq_y);
                (Message::SetEqBand(i, g), g)
            }
            ClassicHit::Preamp => {
                let g = eq_gain_at(p.y, eq_y);
                (Message::SetEqPreamp(g), g)
            }
            _ => return Action::capture(),
        };
        state.status = status_for(hit, value, self.duration);
        Action::publish(msg).and_capture()
    }

    fn shade_seek_value(&self, x: f32) -> f32 {
        (slider_frac(L::SHADE_POSITION, 3.0, x) * self.duration).round()
    }

    /// Seconds the time display shows, and whether it counts down.
    fn shown_time(&self) -> (u32, bool) {
        let pos = self.position.max(0.0);
        if self.remaining && self.duration > 0.0 {
            ((self.duration - pos).max(0.0) as u32, true)
        } else {
            (pos as u32, false)
        }
    }

    /// First playlist row shown: the user's scroll while the same song
    /// plays, else the current song kept in view.
    fn pl_first(&self, state: &ClassicPress) -> usize {
        let rows = pl_visible_rows();
        let max_first = self.tracks.len().saturating_sub(rows);
        let first = match (state.scroll, state.scrolled_at == self.current) {
            (Some(s), true) => s,
            _ => self.current.map_or(0, |c| c.saturating_sub(rows / 2)),
        };
        first.min(max_first)
    }

    fn scroll_by(&self, state: &mut ClassicPress, rows: i64) {
        let first = self.pl_first(state) as i64 + rows;
        let max_first = self.tracks.len().saturating_sub(pl_visible_rows()) as i64;
        state.scroll = Some(first.clamp(0, max_first.max(0)) as usize);
        state.scrolled_at = self.current;
    }

    fn scroll_to_y(&self, state: &mut ClassicPress, y: f32) {
        let list = shift(L::PL_LIST, self.stack.pl_y.unwrap_or(0.0));
        let frac = ((y - list.1 - 9.0) / (list.3 - 18.0)).clamp(0.0, 1.0);
        let max_first = self.tracks.len().saturating_sub(pl_visible_rows());
        state.scroll = Some((frac * max_first as f32).round() as usize);
        state.scrolled_at = self.current;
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

    fn fill(&self, frame: &mut Frame, r: L::Rect, color: iced::Color) {
        let k = self.scale;
        frame.fill_rectangle(
            Point::new(r.0 * k, r.1 * k),
            iced::Size::new(r.2 * k, r.3 * k),
            color,
        );
    }

    /// Skin bitmap-font text at (x, y).
    fn draw_glyphs(&self, frame: &mut Frame, text: &str, x: f32, y: f32) {
        for (i, c) in text.chars().enumerate() {
            self.draw_sprite(
                frame,
                winamp::glyph(c),
                x + i as f32 * winamp::CHAR_W as f32,
                y,
            );
        }
    }

    /// Track label for a playlist row, sized to its box.
    fn row_text(&self, i: usize, t: &Track) -> (String, String) {
        let label = format!("{}. {} - {}", i + 1, t.artist, t.title);
        (
            truncate_title(&label, 44),
            clock(u64::from(t.duration_secs)),
        )
    }

    /// The shaded main window: title strip with mini time, position
    /// and transport (the strip's art carries the button faces).
    /// The analyzer's bars and peak dots in a box (`(x, y, height)` at
    /// 1x), each bar `width` wide every `stride` pixels. Column images
    /// stretched sideways, never fills: fills draw beneath images.
    fn draw_vis(&self, frame: &mut Frame, at: (f32, f32, f32), bar: (f32, f32), shade: bool) {
        let (x0, y0, h) = at;
        let (stride, width) = bar;
        let columns = if shade {
            &self.assets.vis_bars_shade
        } else {
            &self.assets.vis_bars
        };
        let k = self.scale;
        let img = |h: &Handle| canvas::Image::new(h.clone()).filter_method(FilterMethod::Nearest);
        for i in 0..VIS_BANDS {
            let x = (x0 + i as f32 * stride) * k;
            let rows = (self.vis.bars[i] * h).round() as usize;
            if let Some(col) = rows.checked_sub(1).and_then(|r| columns.get(r)) {
                let top = y0 + h - rows as f32;
                frame.draw_image(
                    Rectangle::new(
                        Point::new(x, top * k),
                        iced::Size::new(width * k, rows as f32 * k),
                    ),
                    img(col),
                );
            }
            let peak = (self.vis.peaks[i] * h).round();
            if peak >= 1.0 {
                frame.draw_image(
                    Rectangle::new(
                        Point::new(x, (y0 + h - peak) * k),
                        iced::Size::new(width * k, k),
                    ),
                    img(&self.assets.vis_peak),
                );
            }
        }
    }

    fn draw_main_shade(&self, frame: &mut Frame, state: &ClassicPress) {
        let pressed = |b: ClassicButton| state.button.is_some_and(|(p, _)| p == b) && state.over;
        self.draw_sprite(frame, S::MAIN_SHADE, 0.0, 0.0);
        if pressed(ClassicButton::Options) {
            self.draw_sprite(frame, S::OPTIONS_DEPRESSED, L::OPTIONS.0, L::OPTIONS.1);
        }
        if pressed(ClassicButton::Minimize) {
            self.draw_sprite(frame, S::MINIMIZE_DEPRESSED, L::MINIMIZE.0, L::MINIMIZE.1);
        }
        if pressed(ClassicButton::Shade) {
            self.draw_sprite(
                frame,
                S::MAIN_SHADE_BUTTON_DEPRESSED,
                SHADE_BTN.0,
                SHADE_BTN.1,
            );
        }
        if pressed(ClassicButton::Close) {
            self.draw_sprite(frame, S::CLOSE_DEPRESSED, L::CLOSE.0, L::CLOSE.1);
        }
        if self.play != ClassicPlay::Stopped {
            let (secs, minus) = self.shown_time();
            let text = format!(
                "{}{:>2}:{:02}",
                if minus { "-" } else { " " },
                (secs / 60).min(99),
                secs % 60
            );
            self.draw_glyphs(frame, &text, L::SHADE_TIME.0, L::SHADE_TIME.1);
        }
        // The analyzer in the strip's visualizer box (Winamp's
        // windowshade look: 1px bars, 2px apart).
        let (vx, vy, vw, vh) = L::SHADE_VIS;
        self.draw_vis(frame, (vx, vy, vh), (vw / VIS_BANDS as f32, 1.0), true);
        self.draw_sprite(
            frame,
            S::MAIN_SHADE_POSITION,
            L::SHADE_POSITION.0,
            L::SHADE_POSITION.1,
        );
        if self.duration > 0.0 && self.play != ClassicPlay::Stopped {
            let frac = (self.position / self.duration).clamp(0.0, 1.0);
            let x = L::SHADE_POSITION.0 + frac * (L::SHADE_POSITION.2 - 3.0);
            self.draw_sprite(frame, S::MAIN_SHADE_THUMB, x.round(), L::SHADE_POSITION.1);
        }
    }

    fn draw_main(&self, frame: &mut Frame, state: &ClassicPress) {
        if self.stack.main_shade {
            return self.draw_main_shade(frame, state);
        }
        let pressed = |b: ClassicButton| state.button.is_some_and(|(p, _)| p == b) && state.over;
        self.draw_sprite(frame, S::MAIN_WINDOW, 0.0, 0.0);
        self.draw_sprite(frame, S::TITLE_BAR_SELECTED, 0.0, 0.0);
        // Spectrum analyzer: 19 bars, 3px wide and 1px apart.
        let (vx, vy, vw, vh) = L::VIS;
        self.draw_vis(frame, (vx, vy, vh), (vw / VIS_BANDS as f32, 3.0), false);
        if pressed(ClassicButton::Options) {
            self.draw_sprite(frame, S::OPTIONS_DEPRESSED, L::OPTIONS.0, L::OPTIONS.1);
        }
        if pressed(ClassicButton::Shade) {
            self.draw_sprite(frame, S::SHADE_DEPRESSED, SHADE_BTN.0, SHADE_BTN.1);
        }
        if pressed(ClassicButton::Minimize) {
            self.draw_sprite(frame, S::MINIMIZE_DEPRESSED, L::MINIMIZE.0, L::MINIMIZE.1);
        }
        if pressed(ClassicButton::Close) {
            self.draw_sprite(frame, S::CLOSE_DEPRESSED, L::CLOSE.0, L::CLOSE.1);
        }
        self.draw_sprite(frame, S::CLUTTER_BAR, L::CLUTTER_BAR.0, L::CLUTTER_BAR.1);
        // Lit letters: A (always on top, as the mini player is), D at
        // 2x and up, O / I / D while held.
        self.draw_sprite(frame, S::CLUTTER_A, L::CLUTTER_A.0, L::CLUTTER_A.1);
        if self.scale >= 2.0 || pressed(ClassicButton::ClutterD) {
            self.draw_sprite(frame, S::CLUTTER_D, L::CLUTTER_D.0, L::CLUTTER_D.1);
        }
        if pressed(ClassicButton::ClutterO) {
            self.draw_sprite(frame, S::CLUTTER_O, L::CLUTTER_O.0, L::CLUTTER_O.1);
        }
        if pressed(ClassicButton::ClutterI) {
            self.draw_sprite(frame, S::CLUTTER_I, L::CLUTTER_I.0, L::CLUTTER_I.1);
        }
        let indicator = match self.play {
            ClassicPlay::Playing => S::PLAYING,
            ClassicPlay::Paused => S::PAUSED,
            ClassicPlay::Stopped => S::STOPPED,
        };
        self.draw_sprite(frame, indicator, L::PLAY_PAUSE.0, L::PLAY_PAUSE.1);
        // Elapsed time (blank when stopped, like Winamp).
        if self.play != ClassicPlay::Stopped {
            let (secs, minus) = self.shown_time();
            if minus {
                if self.assets.nums_ex {
                    self.draw_sprite(frame, S::MINUS_EX, L::MINUS_X, L::TIME_Y);
                } else {
                    self.draw_sprite(frame, S::MINUS, L::MINUS_X, L::TIME_Y + 6.0);
                }
            }
            let (m, s) = ((secs / 60).min(99), secs % 60);
            let digits = [m / 10, m % 10, s / 10, s % 10];
            for (d, x) in digits.iter().zip(L::TIME_DIGITS_X) {
                self.draw_sprite(
                    frame,
                    winamp::digit(*d as u8, self.assets.nums_ex),
                    x,
                    L::TIME_Y,
                );
            }
        }
        // Song title marquee: whole-character steps, so the glyphs that
        // fit the box are drawn in place (images in a clipped canvas
        // frame do not render).
        // A held control's status replaces the title (still, clipped).
        if let Some(status) = &state.status {
            let fit = (L::MARQUEE.2 / winamp::CHAR_W as f32) as usize;
            let text: String = status.chars().take(fit).collect();
            self.draw_glyphs(frame, &text, L::MARQUEE.0, L::MARQUEE.1);
        }
        let chars: Vec<char> = if state.status.is_some() {
            Vec::new()
        } else {
            self.marquee.chars().collect()
        };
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
            let fit = (L::MARQUEE.2 / cw) as usize;
            let count = if fits { looped.len() } else { fit };
            for i in 0..count {
                let c = looped[(start + i) % looped.len()];
                self.draw_sprite(
                    frame,
                    winamp::glyph(c),
                    L::MARQUEE.0 + i as f32 * cw,
                    L::MARQUEE.1,
                );
            }
        }
        self.draw_sprite(frame, S::MONO, L::MONO.0, L::MONO.1);
        let stereo = if self.play == ClassicPlay::Playing {
            S::STEREO_SELECTED
        } else {
            S::STEREO
        };
        self.draw_sprite(frame, stereo, L::STEREO.0, L::STEREO.1);
        // Volume: background frame by level, thumb on top.
        let v = self.volume.clamp(0.0, 1.0);
        let frame_i = (v * (winamp::SLIDER_FRAMES - 1) as f32).round() as u32;
        self.draw_sprite(
            frame,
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
        self.draw_sprite(frame, thumb, vx.round(), L::VOLUME.1 + 1.0);
        // Balance (not adjustable here): centered.
        self.draw_sprite(frame, winamp::balance_frame(0), L::BALANCE.0, L::BALANCE.1);
        let bx = L::BALANCE.0 + (L::BALANCE.2 - L::VOLUME_THUMB_W) / 2.0;
        self.draw_sprite(frame, S::BALANCE_THUMB, bx.round(), L::BALANCE.1 + 1.0);
        let eq_btn = if self.stack.eq_y.is_some() {
            S::EQ_BUTTON_SELECTED
        } else {
            S::EQ_BUTTON
        };
        self.draw_sprite(frame, eq_btn, L::EQ_BUTTON.0, L::EQ_BUTTON.1);
        let pl_btn = if self.stack.pl_y.is_some() {
            S::PLAYLIST_BUTTON_SELECTED
        } else {
            S::PLAYLIST_BUTTON
        };
        self.draw_sprite(frame, pl_btn, L::PLAYLIST_BUTTON.0, L::PLAYLIST_BUTTON.1);
        // Position bar: thumb only while something plays.
        self.draw_sprite(frame, S::POSITION_BACKGROUND, L::POSITION.0, L::POSITION.1);
        if self.duration > 0.0 && self.play != ClassicPlay::Stopped {
            let frac = (self.position / self.duration).clamp(0.0, 1.0);
            let px = L::POSITION.0 + frac * (L::POSITION.2 - L::POSITION_THUMB_W);
            let thumb = if state.drag == Some(ClassicHit::Seek) {
                S::POSITION_THUMB_SELECTED
            } else {
                S::POSITION_THUMB
            };
            self.draw_sprite(frame, thumb, px.round(), L::POSITION.1);
        }
        let transport = [
            (
                ClassicButton::Previous,
                S::PREVIOUS,
                S::PREVIOUS_ACTIVE,
                L::PREVIOUS,
            ),
            (ClassicButton::Play, S::PLAY, S::PLAY_ACTIVE, L::PLAY),
            (ClassicButton::Pause, S::PAUSE, S::PAUSE_ACTIVE, L::PAUSE),
            (ClassicButton::Stop, S::STOP, S::STOP_ACTIVE, L::STOP),
            (ClassicButton::Next, S::NEXT, S::NEXT_ACTIVE, L::NEXT),
            (ClassicButton::Eject, S::EJECT, S::EJECT_ACTIVE, L::EJECT),
        ];
        for (b, idle, active, r) in transport {
            // Pressed only when the main window's button is held (the
            // playlist's mini transport shares the action, not the look).
            let held = state.button == Some((b, r)) && state.over;
            self.draw_sprite(frame, if held { active } else { idle }, r.0, r.1);
        }
        let shuffle = match (self.shuffle, pressed(ClassicButton::Shuffle)) {
            (false, false) => S::SHUFFLE,
            (false, true) => S::SHUFFLE_DEPRESSED,
            (true, false) => S::SHUFFLE_SELECTED,
            (true, true) => S::SHUFFLE_SELECTED_DEPRESSED,
        };
        self.draw_sprite(frame, shuffle, L::SHUFFLE.0, L::SHUFFLE.1);
        let repeat = match (self.repeat, pressed(ClassicButton::Repeat)) {
            (false, false) => S::REPEAT,
            (false, true) => S::REPEAT_DEPRESSED,
            (true, false) => S::REPEAT_SELECTED,
            (true, true) => S::REPEAT_SELECTED_DEPRESSED,
        };
        self.draw_sprite(frame, repeat, L::REPEAT.0, L::REPEAT.1);
    }

    fn draw_eq(&self, frame: &mut Frame, state: &ClassicPress, y: f32) {
        let pressed = |b: ClassicButton| state.button.is_some_and(|(p, _)| p == b) && state.over;
        if self.stack.eq_shade {
            // Skins without eq_ex.bmp: the full title bar stands in.
            let strip = if self.assets.get(S::EQ_SHADE).is_some() {
                S::EQ_SHADE
            } else {
                S::EQ_TITLE_BAR_SELECTED
            };
            self.draw_sprite(frame, strip, 0.0, y);
            if pressed(ClassicButton::EqShade) {
                self.draw_sprite(
                    frame,
                    S::EQ_SHADE_MAXIMIZE_ACTIVE,
                    SHADE_BTN.0,
                    y + SHADE_BTN.1,
                );
            }
            if pressed(ClassicButton::EqClose) {
                self.draw_sprite(
                    frame,
                    S::EQ_SHADE_CLOSE_ACTIVE,
                    L::EQ_CLOSE.0,
                    y + L::EQ_CLOSE.1,
                );
            }
            return;
        }
        self.draw_sprite(frame, S::EQ_WINDOW, 0.0, y);
        self.draw_sprite(frame, S::EQ_TITLE_BAR_SELECTED, 0.0, y);
        if pressed(ClassicButton::EqShade) {
            self.draw_sprite(frame, S::EQ_MINIMIZE_ACTIVE, SHADE_BTN.0, y + SHADE_BTN.1);
        }
        if pressed(ClassicButton::EqClose) {
            self.draw_sprite(frame, S::EQ_CLOSE_ACTIVE, L::EQ_CLOSE.0, y + L::EQ_CLOSE.1);
        }
        let on = match (self.eq_on, pressed(ClassicButton::EqOn)) {
            (false, false) => S::EQ_ON,
            (false, true) => S::EQ_ON_DEPRESSED,
            (true, false) => S::EQ_ON_SELECTED,
            (true, true) => S::EQ_ON_SELECTED_DEPRESSED,
        };
        self.draw_sprite(frame, on, L::EQ_ON.0, y + L::EQ_ON.1);
        self.draw_sprite(frame, S::EQ_AUTO, L::EQ_AUTO.0, y + L::EQ_AUTO.1);
        let presets = if pressed(ClassicButton::EqPresets) {
            S::EQ_PRESETS_SELECTED
        } else {
            S::EQ_PRESETS
        };
        self.draw_sprite(frame, presets, L::EQ_PRESETS.0, y + L::EQ_PRESETS.1);
        // Response graph: the skin's background, a centered preamp
        // line (no preamp here), then the band curve in the skin's
        // line colors (one color per row, top to bottom).
        let g = L::EQ_GRAPH;
        self.draw_sprite(frame, S::EQ_GRAPH_BACKGROUND, g.0, y + g.1);
        let pre_row = ((1.0 - gain_frac(self.eq_preamp)) * (g.3 - 1.0)).round();
        self.draw_sprite(frame, S::EQ_PREAMP_LINE, g.0, y + g.1 + pre_row);
        if !self.assets.eq_dots.is_empty() {
            let n = self.eq_gains.len() - 1;
            let span = g.2 - 1.0;
            for x in 0..g.2 as usize {
                let at = x as f32 / span * n as f32;
                let (i, t) = (at.floor() as usize, at.fract());
                let gain = if i >= n {
                    self.eq_gains[n]
                } else {
                    self.eq_gains[i] + (self.eq_gains[i + 1] - self.eq_gains[i]) * t
                };
                let row = ((1.0 - gain_frac(gain)) * (g.3 - 1.0)).round();
                let dot = &self.assets.eq_dots[(row as usize).min(self.assets.eq_dots.len() - 1)];
                let k = self.scale;
                frame.draw_image(
                    Rectangle::new(
                        Point::new((g.0 + x as f32) * k, (y + g.1 + row) * k),
                        iced::Size::new(k, k),
                    ),
                    canvas::Image::new(dot.clone()).filter_method(FilterMethod::Nearest),
                );
            }
        }
        // Preamp: same slider look as the bands.
        let travel = L::EQ_BAND_H - L::EQ_THUMB;
        let pf = gain_frac(self.eq_preamp);
        let pre_i = (pf * (winamp::SLIDER_FRAMES - 1) as f32).round() as u32;
        self.draw_sprite(
            frame,
            winamp::eq_slider_frame(pre_i),
            L::EQ_PREAMP.0,
            y + L::EQ_PREAMP.1,
        );
        let thumb = if state.drag == Some(ClassicHit::Preamp) {
            S::EQ_SLIDER_THUMB_SELECTED
        } else {
            S::EQ_SLIDER_THUMB
        };
        self.draw_sprite(
            frame,
            thumb,
            L::EQ_PREAMP.0 + 1.0,
            y + L::EQ_BAND_Y + ((1.0 - pf) * travel).round(),
        );
        for (i, x) in L::EQ_BANDS_X.iter().enumerate() {
            let f = gain_frac(self.eq_gains[i]);
            let frame_i = (f * (winamp::SLIDER_FRAMES - 1) as f32).round() as u32;
            self.draw_sprite(
                frame,
                winamp::eq_slider_frame(frame_i),
                *x,
                y + L::EQ_BAND_Y,
            );
            let thumb = if state.drag == Some(ClassicHit::EqBand(i)) {
                S::EQ_SLIDER_THUMB_SELECTED
            } else {
                S::EQ_SLIDER_THUMB
            };
            let ty = y + L::EQ_BAND_Y + ((1.0 - f) * travel).round();
            self.draw_sprite(frame, thumb, x + 1.0, ty);
        }
    }

    /// The shaded playlist: a strip with the current song and its time
    /// in the skin's bitmap font.
    fn draw_pl_shade(&self, frame: &mut Frame, state: &ClassicPress, y: f32) {
        let pressed = |b: ClassicButton| state.button.is_some_and(|(p, _)| p == b) && state.over;
        for i in 0..11 {
            self.draw_sprite(frame, S::PL_SHADE, i as f32 * 25.0, y);
        }
        self.draw_sprite(frame, S::PL_SHADE_LEFT, 0.0, y);
        self.draw_sprite(frame, S::PL_SHADE_RIGHT_SELECTED, 225.0, y);
        if pressed(ClassicButton::PlShade) {
            self.draw_sprite(frame, S::PL_EXPAND_SELECTED, SHADE_BTN.0, y + SHADE_BTN.1);
        }
        if pressed(ClassicButton::PlClose) {
            self.draw_sprite(
                frame,
                S::PL_CLOSE_SELECTED,
                L::PL_CLOSE.0,
                y + L::PL_CLOSE.1,
            );
        }
        if let Some(t) = self.current.and_then(|i| self.tracks.get(i)) {
            let time = clock(u64::from(t.duration_secs));
            let cw = winamp::CHAR_W as f32;
            let tx = L::PL_SHADE_TIME_RIGHT - time.chars().count() as f32 * cw;
            let room = ((tx - L::PL_SHADE_TEXT.0) / cw) as usize;
            let label = format!(
                "{}. {} - {}",
                self.current.unwrap_or(0) + 1,
                t.artist,
                t.title
            );
            let label: String = label.chars().take(room.saturating_sub(1)).collect();
            self.draw_glyphs(frame, &label, L::PL_SHADE_TEXT.0, y + L::PL_SHADE_TEXT.1);
            self.draw_glyphs(frame, &time, tx, y + L::PL_SHADE_TEXT.1);
        }
    }

    fn draw_pl(&self, frame: &mut Frame, state: &ClassicPress, y: f32) {
        if self.stack.pl_shade {
            return self.draw_pl_shade(frame, state, y);
        }
        let pressed = |b: ClassicButton| state.button.is_some_and(|(p, _)| p == b) && state.over;
        // Frame: top tiles with the title centered, edge tiles, bottom
        // corners (275 wide: the two corners meet, no bottom tile).
        for i in 0..11 {
            self.draw_sprite(frame, S::PL_TOP_TILE, i as f32 * 25.0, y);
        }
        self.draw_sprite(frame, S::PL_TOP_LEFT, 0.0, y);
        self.draw_sprite(frame, S::PL_TITLE, 87.0, y);
        self.draw_sprite(frame, S::PL_TOP_RIGHT, 250.0, y);
        if pressed(ClassicButton::PlClose) {
            self.draw_sprite(
                frame,
                S::PL_CLOSE_SELECTED,
                L::PL_CLOSE.0,
                y + L::PL_CLOSE.1,
            );
        }
        if pressed(ClassicButton::PlShade) {
            self.draw_sprite(frame, S::PL_COLLAPSE_SELECTED, SHADE_BTN.0, y + SHADE_BTN.1);
        }
        for i in 0..L::PL_TILES {
            let ty = y + L::PL_TOP_H + i as f32 * L::PL_TILE_H;
            self.draw_sprite(frame, S::PL_LEFT_TILE, 0.0, ty);
            self.draw_sprite(frame, S::PL_RIGHT_TILE, 255.0, ty);
        }
        let by = y + L::PL_H - L::PL_BOTTOM_H;
        self.draw_sprite(frame, S::PL_BOTTOM_LEFT, 0.0, by);
        self.draw_sprite(frame, S::PL_BOTTOM_RIGHT, 125.0, by);
        // Track list in the playlist colors (pledit.txt).
        let list = shift(L::PL_LIST, y);
        self.fill(frame, list, self.assets.pl_bg);
        let first = self.pl_first(state);
        let k = self.scale;
        for (r, i) in (first..self.tracks.len())
            .take(pl_visible_rows())
            .enumerate()
        {
            let t = &self.tracks[i];
            let ry = list.1 + L::PL_LIST_PAD + r as f32 * L::PL_ROW_H;
            if state.selected == Some(i) {
                self.fill(
                    frame,
                    (list.0, ry, list.2, L::PL_ROW_H),
                    self.assets.pl_selected,
                );
            }
            let color = if self.current == Some(i) {
                self.assets.pl_current
            } else {
                self.assets.pl_normal
            };
            let (label, time) = self.row_text(i, t);
            let text =
                |content: String, x: f32, align: iced::advanced::text::Alignment| canvas::Text {
                    content,
                    position: Point::new(x * k, (ry + L::PL_ROW_H / 2.0) * k),
                    color,
                    size: iced::Pixels(9.0 * k),
                    font: body_font(),
                    align_x: align,
                    align_y: iced::alignment::Vertical::Center,
                    ..canvas::Text::default()
                };
            frame.fill_text(text(
                label,
                list.0 + 2.0,
                iced::advanced::text::Alignment::Left,
            ));
            frame.fill_text(text(
                time,
                list.0 + list.2 - 2.0,
                iced::advanced::text::Alignment::Right,
            ));
        }
        // Scroll handle: where the shown rows sit in the queue.
        let max_first = self.tracks.len().saturating_sub(pl_visible_rows());
        let frac = if max_first == 0 {
            0.0
        } else {
            first as f32 / max_first as f32
        };
        let handle = if state.drag == Some(ClassicHit::PlScroll) {
            S::PL_SCROLL_HANDLE_SELECTED
        } else {
            S::PL_SCROLL_HANDLE
        };
        self.draw_sprite(
            frame,
            handle,
            L::PL_SCROLL_X,
            (list.1 + frac * (list.3 - 18.0)).round(),
        );
        // Running time (position / whole queue) and the mini time, in
        // the skin's bitmap font.
        let total: u64 = self.tracks.iter().map(|t| u64::from(t.duration_secs)).sum();
        let pos = self.position.max(0.0) as u64;
        let running = format!("{}/{}", clock(pos), clock(total));
        self.draw_glyphs(
            frame,
            &running,
            125.0 + L::PL_RUNNING_TIME.0,
            by + L::PL_RUNNING_TIME.1,
        );
        if self.play != ClassicPlay::Stopped {
            self.draw_glyphs(
                frame,
                &clock(pos),
                125.0 + L::PL_MINI_TIME.0,
                by + L::PL_MINI_TIME.1,
            );
        }
    }
}

impl Program<Message> for ClassicWindow<'_> {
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
                match classic_hit(p, self.stack) {
                    ClassicHit::Button(b, r) => {
                        state.button = Some((b, r));
                        state.over = true;
                        Some(Action::request_redraw().and_capture())
                    }
                    ClassicHit::Seek | ClassicHit::ShadeSeek if self.duration <= 0.0 => None,
                    h @ (ClassicHit::Seek
                    | ClassicHit::ShadeSeek
                    | ClassicHit::Volume
                    | ClassicHit::EqBand(_)
                    | ClassicHit::Preamp) => {
                        state.drag = Some(h);
                        Some(self.slide(state, h, p))
                    }
                    ClassicHit::Balance => {
                        // Nothing to set: Winamp's readout only.
                        state.drag = Some(ClassicHit::Balance);
                        state.status = status_for(ClassicHit::Balance, 0.0, self.duration);
                        Some(Action::request_redraw().and_capture())
                    }
                    ClassicHit::PlRow(r) => {
                        let i = self.pl_first(state) + r;
                        if i >= self.tracks.len() {
                            state.selected = None;
                            return Some(Action::request_redraw().and_capture());
                        }
                        let now = std::time::Instant::now();
                        let double = state.last_click.is_some_and(|(j, t)| {
                            j == i && t.elapsed().as_millis() < DOUBLE_CLICK_MS
                        });
                        state.selected = Some(i);
                        state.last_click = Some((i, now));
                        Some(if double {
                            state.last_click = None;
                            Action::publish(Message::QueueJump(i)).and_capture()
                        } else {
                            Action::request_redraw().and_capture()
                        })
                    }
                    ClassicHit::PlScroll => {
                        state.drag = Some(ClassicHit::PlScroll);
                        self.scroll_to_y(state, p.y);
                        Some(Action::request_redraw().and_capture())
                    }
                    ClassicHit::Drag => Some(Action::publish(Message::MiniDrag).and_capture()),
                    ClassicHit::Resize if self.native_resize => {
                        Some(Action::publish(Message::ClassicResizeNative).and_capture())
                    }
                    ClassicHit::Resize => {
                        // Window coordinates: the top-left stays put
                        // while the window grows, so they stay valid.
                        state.resize = Some((cursor.position()?, self.scale));
                        Some(Action::request_redraw().and_capture())
                    }
                    _ => None,
                }
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                let p = at?;
                let pl = self.stack.pl_y?;
                if p.y < pl {
                    return None;
                }
                let rows = match delta {
                    mouse::ScrollDelta::Lines { y, .. } => (-y * 3.0).round() as i64,
                    mouse::ScrollDelta::Pixels { y, .. } => {
                        (-y / (L::PL_ROW_H * self.scale)).round() as i64
                    }
                };
                if rows == 0 {
                    return Some(Action::capture());
                }
                self.scroll_by(state, rows);
                Some(Action::request_redraw().and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) if state.resize.is_some() => {
                let (start, scale) = state.resize?;
                let stack_h = self.stack.height();
                let w = 275.0 * scale + (position.x - start.x);
                let h = stack_h * scale + (position.y - start.y);
                // Uniform scale (pixel art): whichever edge leads.
                let next = clamp_skin_scale((w / 275.0).max(h / stack_h));
                if (next - self.scale).abs() < 0.02 {
                    return Some(Action::capture());
                }
                Some(Action::publish(Message::ClassicResizeTo(next)).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                // Off-window moves still drive a held slider.
                let p = cursor
                    .position()
                    .map(|p| self.to_skin(Point::new(p.x - bounds.x, p.y - bounds.y)))?;
                if let Some((_, r)) = state.button {
                    let over = hit(r, p);
                    if over != state.over {
                        state.over = over;
                        return Some(Action::request_redraw());
                    }
                    return None;
                }
                match state.drag {
                    Some(
                        h @ (ClassicHit::Seek
                        | ClassicHit::ShadeSeek
                        | ClassicHit::Volume
                        | ClassicHit::EqBand(_)
                        | ClassicHit::Preamp),
                    ) => Some(self.slide(state, h, p)),
                    Some(ClassicHit::PlScroll) => {
                        self.scroll_to_y(state, p.y);
                        Some(Action::request_redraw().and_capture())
                    }
                    _ => None,
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if state.resize.take().is_some() {
                    return Some(Action::publish(Message::ClassicResizeEnd).and_capture());
                }
                let drag = state.drag.take();
                state.status = None;
                if let Some((b, _)) = state.button.take() {
                    // Winamp semantics: a button fires on release, and
                    // only when the pointer is still on it.
                    if !state.over {
                        return Some(Action::request_redraw());
                    }
                    // Sel picks the current song (and brings it into view).
                    if b == ClassicButton::PlSelect {
                        state.selected = self.current;
                        state.scroll = None;
                        return Some(Action::request_redraw().and_capture());
                    }
                    // Remove acts on the selected row (none: nothing).
                    if b == ClassicButton::PlRemove {
                        let row = state.selected.filter(|&i| i < self.tracks.len());
                        state.selected = None;
                        return Some(match row {
                            Some(i) => Action::publish(Message::RemoveQueueAt(i)).and_capture(),
                            None => Action::request_redraw(),
                        });
                    }
                    return Some(Action::publish(Message::ClassicButton(b)).and_capture());
                }
                match drag {
                    Some(ClassicHit::Seek | ClassicHit::ShadeSeek) => {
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
        self.draw_main(&mut frame, state);
        if let Some(y) = self.stack.eq_y {
            self.draw_eq(&mut frame, state, y);
        }
        if let Some(y) = self.stack.pl_y {
            self.draw_pl(&mut frame, state, y);
        }
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        state: &ClassicPress,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if state.resize.is_some() {
            return mouse::Interaction::ResizingDiagonallyDown;
        }
        if state.drag.is_some() || state.button.is_some() {
            return mouse::Interaction::Pointer;
        }
        match cursor
            .position_in(bounds)
            .map(|p| classic_hit(self.to_skin(p), self.stack))
        {
            Some(ClassicHit::Resize) => mouse::Interaction::ResizingDiagonallyDown,
            Some(
                ClassicHit::Button(..)
                | ClassicHit::Seek
                | ClassicHit::ShadeSeek
                | ClassicHit::Volume
                | ClassicHit::EqBand(_)
                | ClassicHit::Preamp
                | ClassicHit::PlRow(_)
                | ClassicHit::PlScroll,
            ) => mouse::Interaction::Pointer,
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

    /// Mini window size for its style: the skin's windows, or the pill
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

    /// After a theme or layout change: switch an open mini player
    /// between the pill and the classic windows when the active theme
    /// gained or lost its skin, and resize it when the classic stack
    /// or scale changed.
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
        // Windows: the pill is clipped to its capsule, the classic
        // windows are not.
        crate::mini_player::mini_resize(mini.platform, mini.id, size).chain(
            crate::mini_player::mini_clip(mini.platform, mini.id, !want, mini.lyrics),
        )
    }

    /// The classic windows draw instead of the pill.
    pub(crate) fn classic_active(&self) -> bool {
        self.classic.is_some()
    }

    /// Which windows show (the skin must have them).
    pub(crate) fn classic_stack(&self) -> Stack {
        let (eq, pl) = self
            .classic
            .as_ref()
            .map_or((false, false), |(_, a)| (a.has_eq, a.has_pl));
        Stack::shaded(
            eq && self.skin_eq,
            pl && self.skin_pl,
            self.skin_main_shade,
            self.skin_eq_shade,
            self.skin_pl_shade,
        )
    }

    /// Classic window size (logical px).
    pub(crate) fn classic_size(&self) -> iced::Size {
        let k = self.skin_scale;
        iced::Size::new(
            (winamp::MAIN_W as f32 * k).ceil(),
            (self.classic_stack().height() * k).ceil(),
        )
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

    /// The classic windows for the mini player.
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
            scale: self.skin_scale,
            stack: self.classic_stack(),
            play: self.classic_play(),
            position: position as f32,
            duration: duration as f32,
            volume: if self.muted { 0.0 } else { self.volume },
            shuffle: self.queue.shuffle,
            repeat: self.queue.repeat != yutu_player::RepeatMode::Off,
            marquee: marquee_text(self.queue.position(), self.queue.current(), duration),
            marquee_step: self.classic_marquee,
            eq_on: self.eq_enabled,
            eq_gains: self.eq_gains,
            eq_preamp: self.eq_preamp,
            tracks: self.queue.items(),
            current: self.queue.position(),
            remaining: self.classic_remaining,
            vis: self.classic_vis,
            native_resize: self.mini.is_some_and(|m| m.platform.hyprland()),
        })
        .width(iced::Length::Fixed(size.width))
        .height(iced::Length::Fixed(size.height))
        .into()
    }

    /// Show or hide the equalizer / playlist window (saved), resizing
    /// the mini window to the new stack.
    pub(crate) fn set_classic_window(
        &mut self,
        eq: Option<bool>,
        pl: Option<bool>,
    ) -> iced::Task<Message> {
        if let Some(on) = eq {
            self.skin_eq = on;
            self.save_theme_pref(SKIN_EQ_PREF, if on { "1" } else { "0" });
        }
        if let Some(on) = pl {
            self.skin_pl = on;
            self.save_theme_pref(SKIN_PL_PREF, if on { "1" } else { "0" });
        }
        self.sync_mini_style(true)
    }

    /// A classic button released over itself: the app's own actions.
    /// Corner drag (client side): live scale, window follows.
    pub(crate) fn classic_resize_to(&mut self, scale: f32) -> iced::Task<Message> {
        self.skin_scale = clamp_skin_scale(scale);
        self.sync_mini_style(true)
    }

    /// End of a resize: settle on a quarter step, save it, and fit the
    /// window exactly (also re-pins Wayland's size hints).
    pub(crate) fn classic_resize_end(&mut self) -> iced::Task<Message> {
        self.classic_native_resize = None;
        self.skin_scale = snap_skin_scale(self.skin_scale);
        self.save_theme_pref(SKIN_SCALE_PREF, &self.skin_scale.to_string());
        let fit = self.sync_mini_style(true);
        match self.mini {
            Some(m) if m.platform.hyprland() => iced::window::set_resizable(m.id, false).chain(fit),
            _ => fit,
        }
    }

    /// Hyprland: hand the corner drag to the compositor (the window
    /// becomes resizable between 1x and 4x for the drag; sizes come
    /// back as `MiniResized`, and Tick settles it once they stop).
    pub(crate) fn classic_resize_native(&mut self) -> iced::Task<Message> {
        let Some(m) = self.mini else {
            return iced::Task::none();
        };
        self.classic_native_resize = Some(std::time::Instant::now());
        let h = self.classic_stack().height();
        let size = |k: f32| iced::Size::new(275.0 * k, h * k);
        iced::window::set_resizable(m.id, true)
            .chain(iced::window::set_max_size(m.id, Some(size(SKIN_SCALE_MAX))))
            .chain(iced::window::set_min_size(m.id, Some(size(SKIN_SCALE_MIN))))
            .chain(iced::window::drag_resize(
                m.id,
                iced::window::Direction::SouthEast,
            ))
    }

    /// A mini window size the compositor applied during a native
    /// resize: the scale that fits it.
    pub(crate) fn mini_resized(&mut self, size: iced::Size) -> iced::Task<Message> {
        let Some(mini) = self.mini else {
            return iced::Task::none();
        };
        // Windows: a new size (another monitor's DPI) needs the
        // capsule clip again, in the new pixels.
        if !mini.classic {
            return crate::mini_player::mini_clip(mini.platform, mini.id, true, mini.lyrics);
        }
        if self.classic_native_resize.is_none() {
            return iced::Task::none();
        }
        let h = self.classic_stack().height();
        self.skin_scale = clamp_skin_scale((size.width / 275.0).min(size.height / h));
        self.classic_native_resize = Some(std::time::Instant::now());
        iced::Task::none()
    }

    /// Tick: a native resize with no size change for a while is done.
    pub(crate) fn classic_resize_settle(&mut self) -> iced::Task<Message> {
        match self.classic_native_resize {
            Some(at) if at.elapsed().as_millis() >= RESIZE_SETTLE_MS => self.classic_resize_end(),
            _ => iced::Task::none(),
        }
    }

    /// Flip a saved classic flag and resize the mini window to fit.
    fn toggle_classic_flag(
        &mut self,
        pref: &str,
        flag: fn(&mut AppState) -> &mut bool,
    ) -> iced::Task<Message> {
        let slot = flag(self);
        *slot = !*slot;
        let on = *slot;
        self.save_theme_pref(pref, if on { "1" } else { "0" });
        self.sync_mini_style(true)
    }

    pub(crate) fn classic_button(&mut self, b: ClassicButton) -> iced::Task<Message> {
        match b {
            ClassicButton::Close => self.update(Message::MiniClose),
            ClassicButton::Options
            | ClassicButton::ClutterO
            | ClassicButton::ClutterI
            | ClassicButton::PlList => self.update(Message::MiniRestore),
            ClassicButton::Shade => {
                self.toggle_classic_flag(SKIN_MAIN_SHADE_PREF, |s| &mut s.skin_main_shade)
            }
            ClassicButton::EqShade => {
                self.toggle_classic_flag(SKIN_EQ_SHADE_PREF, |s| &mut s.skin_eq_shade)
            }
            ClassicButton::PlShade => {
                self.toggle_classic_flag(SKIN_PL_SHADE_PREF, |s| &mut s.skin_pl_shade)
            }
            ClassicButton::ClutterD => {
                let next = if self.skin_scale >= 2.0 { 1.0 } else { 2.0 };
                self.update(Message::SkinScaleSelected(next))
            }
            ClassicButton::Time => {
                self.classic_remaining = !self.classic_remaining;
                let v = if self.classic_remaining { "1" } else { "0" };
                self.save_theme_pref(SKIN_REMAINING_PREF, v);
                iced::Task::none()
            }
            // No minimize on purpose (a minimized mini window cannot be
            // restored on Wayland): back to the full app instead, like
            // eject and the playlist's Add (Winamp's "open file").
            ClassicButton::Minimize | ClassicButton::Eject | ClassicButton::PlAdd => {
                self.update(Message::MiniRestore)
            }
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
            ClassicButton::ToggleEq => self.set_classic_window(Some(!self.skin_eq), None),
            ClassicButton::TogglePl => self.set_classic_window(None, Some(!self.skin_pl)),
            ClassicButton::EqClose => self.set_classic_window(Some(false), None),
            ClassicButton::PlClose => self.set_classic_window(None, Some(false)),
            ClassicButton::EqOn => self.update(Message::EqToggled(!self.eq_enabled)),
            // Presets: step through the built-in curves.
            ClassicButton::EqPresets => {
                let names: Vec<String> = yutu_player::EqPreset::builtin_presets()
                    .into_iter()
                    .map(|p| p.name)
                    .collect();
                let next = names
                    .iter()
                    .position(|n| *n == self.eq_preset)
                    .map_or(0, |i| (i + 1) % names.len().max(1));
                match names.get(next) {
                    Some(name) => self.update(Message::SelectEqPreset(name.clone())),
                    None => iced::Task::none(),
                }
            }
            // Handled in the canvas (it knows the selected row).
            ClassicButton::PlRemove | ClassicButton::PlSelect => iced::Task::none(),
        }
    }

    /// The spectrum analyzer moves: classic mini player open and
    /// something playing (or bars still falling).
    pub(crate) fn classic_vis_running(&self) -> bool {
        self.mini.is_some_and(|m| m.classic)
            && self.classic.is_some()
            && (self.classic_play() == ClassicPlay::Playing || !self.classic_vis.at_rest())
    }

    /// One analyzer step: read the band levels (silence when paused or
    /// stopped) and move the bars toward them.
    pub(crate) fn classic_vis_tick(&mut self) {
        let target: Option<Vec<f32>> = match (&self.audio, self.classic_play()) {
            (Some(audio), ClassicPlay::Playing) => audio.spectrum_db().map(|bands| {
                bands
                    .iter()
                    .enumerate()
                    .map(|(i, db)| vis_frac(*db, i))
                    .collect()
            }),
            _ => None,
        };
        self.classic_vis.step(target.as_deref());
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

    const MAIN_ONLY: Stack = Stack {
        main_shade: false,
        eq_y: None,
        eq_shade: false,
        pl_y: None,
        pl_shade: false,
    };

    #[test]
    fn hits_follow_the_winamp_layout() {
        let h = |x, y| classic_hit(Point::new(x, y), MAIN_ONLY);
        assert!(matches!(
            h(20.0, 95.0),
            ClassicHit::Button(ClassicButton::Previous, _)
        ));
        assert!(matches!(
            h(50.0, 95.0),
            ClassicHit::Button(ClassicButton::Play, _)
        ));
        assert!(matches!(
            h(268.0, 7.0),
            ClassicHit::Button(ClassicButton::Close, _)
        ));
        assert!(matches!(
            h(225.0, 62.0),
            ClassicHit::Button(ClassicButton::ToggleEq, _)
        ));
        assert!(matches!(
            h(250.0, 62.0),
            ClassicHit::Button(ClassicButton::TogglePl, _)
        ));
        assert_eq!(h(100.0, 7.0), ClassicHit::Drag);
        assert_eq!(h(100.0, 76.0), ClassicHit::Seek);
        assert_eq!(h(140.0, 62.0), ClassicHit::Volume);
        assert!(matches!(
            h(190.0, 95.0),
            ClassicHit::Button(ClassicButton::Shuffle, _)
        ));
        assert!(matches!(
            h(220.0, 95.0),
            ClassicHit::Button(ClassicButton::Repeat, _)
        ));
        assert_eq!(h(60.0, 50.0), ClassicHit::None);
    }

    #[test]
    fn stacked_windows_hit_below_the_main_window() {
        let stack = Stack::new(true, true);
        assert_eq!(stack.eq_y, Some(116.0));
        assert_eq!(stack.pl_y, Some(232.0));
        assert_eq!(stack.height(), 116.0 + 116.0 + L::PL_H);
        let h = |x, y| classic_hit(Point::new(x, y), stack);
        assert!(matches!(
            h(20.0, 116.0 + 24.0),
            ClassicHit::Button(ClassicButton::EqOn, _)
        ));
        assert!(matches!(
            h(230.0, 116.0 + 24.0),
            ClassicHit::Button(ClassicButton::EqPresets, _)
        ));
        assert_eq!(h(80.0, 116.0 + 60.0), ClassicHit::EqBand(0));
        assert_eq!(h(245.0, 116.0 + 60.0), ClassicHit::EqBand(9));
        assert_eq!(h(100.0, 116.0 + 5.0), ClassicHit::Drag);
        assert_eq!(h(100.0, 232.0 + 5.0), ClassicHit::Drag);
        assert_eq!(
            h(100.0, 232.0 + 20.0 + 3.0 + 13.0 * 2.0 + 1.0),
            ClassicHit::PlRow(2)
        );
        assert_eq!(h(262.0, 232.0 + 60.0), ClassicHit::PlScroll);
        let by = 232.0 + L::PL_H - L::PL_BOTTOM_H;
        assert!(matches!(
            h(125.0 + 4.0, by + 23.0),
            ClassicHit::Button(ClassicButton::Previous, _)
        ));
        assert!(matches!(
            h(125.0 + 54.0, by + 23.0),
            ClassicHit::Button(ClassicButton::Eject, _)
        ));
        assert!(matches!(
            h(20.0, by + 12.0),
            ClassicHit::Button(ClassicButton::PlAdd, _)
        ));
        assert!(matches!(
            h(50.0, by + 12.0),
            ClassicHit::Button(ClassicButton::PlRemove, _)
        ));
        // Only the playlist: it sits right under the main window.
        assert_eq!(Stack::new(false, true).pl_y, Some(116.0));
    }

    /// Every `S::` sprite this module draws is cropped at load (a
    /// missing one silently draws nothing).
    #[test]
    fn every_drawn_sprite_is_loaded() {
        let src = include_str!("classic.rs");
        let body = &src[..src.find("#[cfg(test)]").unwrap()];
        let wanted = wanted_sprites(true);
        let mut names: Vec<&str> = body
            .split("S::")
            .skip(1)
            .map(|rest| {
                let end = rest
                    .find(|c: char| !(c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_'))
                    .unwrap_or(rest.len());
                &rest[..end]
            })
            .filter(|n| !n.is_empty())
            .collect();
        names.sort();
        names.dedup();
        let list = &body
            [body.find("fn wanted_sprites").unwrap()..body.find("impl ClassicAssets").unwrap()];
        for n in names {
            assert!(
                list.contains(&format!("S::{n},")),
                "S::{n} is drawn but never loaded"
            );
        }
        assert!(wanted.len() > 100);
    }

    #[test]
    fn eq_band_gain_runs_top_to_bottom() {
        let wy = 116.0;
        assert_eq!(eq_gain_at(wy + L::EQ_BAND_Y, wy), yutu_player::MAX_GAIN_DB);
        assert_eq!(
            eq_gain_at(wy + L::EQ_BAND_Y + L::EQ_BAND_H, wy),
            yutu_player::MIN_GAIN_DB
        );
        let mid = wy + L::EQ_BAND_Y + L::EQ_BAND_H / 2.0;
        assert!(eq_gain_at(mid, wy).abs() < 0.5);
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
    fn marquee_and_clock_read_like_winamp() {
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
        assert_eq!(clock(2620), "43:40");
        assert_eq!(clock(3725), "1:02:05");
    }

    #[test]
    fn skin_scale_clamps_and_settles_on_quarters() {
        assert_eq!(snap_skin_scale(2.0), 2.0);
        assert_eq!(snap_skin_scale(1.4), 1.5);
        assert_eq!(snap_skin_scale(2.6), 2.5);
        assert_eq!(snap_skin_scale(9.0), SKIN_SCALE_MAX);
        assert_eq!(snap_skin_scale(0.2), SKIN_SCALE_MIN);
        assert_eq!(snap_skin_scale(f32::NAN), SKIN_SCALE_DEFAULT);
        assert_eq!(clamp_skin_scale(2.37), 2.37);
    }

    #[test]
    fn vis_maps_decibels_and_falls_gently() {
        assert_eq!(vis_frac(VIS_TOP_DB, 0), 1.0);
        assert_eq!(vis_frac(-90.0, 0), 0.0);
        assert_eq!(vis_frac(f32::NEG_INFINITY, 3), 0.0);
        // A loud master's band sits in the upper half, higher bands
        // lifted a little.
        assert!((0.6..0.9).contains(&vis_frac(-25.0, 0)));
        assert!(vis_frac(-25.0, 18) > vis_frac(-25.0, 0));
        let mut v = ClassicVis::default();
        assert!(v.at_rest());
        let mut t = [0.0; VIS_BANDS];
        t[4] = 0.9;
        v.step(Some(&t));
        assert_eq!((v.bars[4], v.peaks[4]), (0.9, 0.9), "bars jump up");
        v.step(None);
        assert!((v.bars[4] - (0.9 - VIS_FALL)).abs() < 1e-6);
        assert!((v.peaks[4] - (0.9 - VIS_PEAK_FALL)).abs() < 1e-6);
        assert!(v.peaks[4] > v.bars[4], "peaks float above the bars");
        for _ in 0..200 {
            v.step(None);
        }
        assert!(v.at_rest());
    }

    #[test]
    fn the_bottom_right_corner_resizes() {
        let stack = Stack::new(true, true);
        let h = stack.height();
        assert_eq!(
            classic_hit(Point::new(270.0, h - 3.0), stack),
            ClassicHit::Resize
        );
        assert_eq!(
            classic_hit(Point::new(270.0, 113.0), MAIN_ONLY),
            ClassicHit::Resize
        );
        assert_ne!(
            classic_hit(Point::new(250.0, h - 3.0), stack),
            ClassicHit::Resize
        );
    }
}
