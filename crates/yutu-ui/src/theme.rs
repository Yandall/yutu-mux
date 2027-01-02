//! yutu-ui theme: split from lib.rs (no behavior change).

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

use crate::glass::{Glass, Pane};

/// Semantic theme colors: every view reads its colors from here (via
/// `tk()`), never from a literal, so a theme is just another `Tokens`
/// value. Field meanings live on `yutu_core::theme::Palette` (same
/// names); see `docs/THEMES.md`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Tokens {
    pub window: iced::Color,
    pub panel: iced::Color,
    pub surface: iced::Color,
    pub surface_hover: iced::Color,
    pub surface_active: iced::Color,
    pub inset: iced::Color,
    pub field: iced::Color,
    pub field_hover: iced::Color,
    pub menu: iced::Color,
    pub outline: iced::Color,
    pub outline_strong: iced::Color,
    pub text: iced::Color,
    pub text_body: iced::Color,
    pub text_muted: iced::Color,
    pub text_disabled: iced::Color,
    pub placeholder: iced::Color,
    pub accent: iced::Color,
    pub accent_hover: iced::Color,
    pub on_accent: iced::Color,
    pub handle: iced::Color,
    pub handle_edge: iced::Color,
    pub scrim: iced::Color,
    pub shadow: iced::Color,
    pub player_bar: iced::Color,
    pub play_button: iced::Color,
    pub on_play_button: iced::Color,
    /// Light base (stock widget palette, art veils).
    pub light: bool,
    /// Corner radii, outlines and shadows (`[shape]`).
    pub shape: yutu_core::theme_style::Shape,
    /// Spacing around the window's main parts (`layout.density`).
    pub density: yutu_core::theme_style::Density,
    /// Lyrics look (`[lyrics]`).
    pub lyrics: yutu_core::theme_style::LyricsLook,
    /// Page and section titles (`[font] heading_*`).
    pub headings: yutu_core::theme_style::Headings,
    /// Now Playing page (`[now_playing]`).
    pub now_playing: yutu_core::theme_style::NowPlaying,
    /// Strength of the glow behind pages (`layout.glow`).
    pub glow: f32,
    /// Strength of the song's cover behind the whole window
    /// (`layout.cover_backdrop`).
    pub cover_backdrop: f32,
    /// How solid docked panels are (`layout.panel_opacity`).
    pub panel_opacity: f32,
    /// The blurred cover (`[backdrop]`).
    pub backdrop: yutu_core::theme_style::Backdrop,
    /// Fills of buttons, rows and cards (`[controls]`).
    pub controls: yutu_core::theme_style::Controls,
    /// How solid the player bar is, when unlike the panels
    /// (`player_bar.opacity`).
    pub bar_opacity: Option<f32>,
    /// The seek line (`player_bar.seek_height`, `seek_knob`).
    pub seek_height: Option<f32>,
    pub seek_knob: Option<bool>,
    /// The played part of the seek line.
    pub seek: iced::Color,
    /// The playing song in lists. The accent, unless that is as good as
    /// the text color: then the app's own, so it always stands out.
    pub playing: iced::Color,
    /// Blur behind the see-through player bar, panels and menus, and how
    /// solid menus are.
    pub bar_blur: f32,
    pub panel_blur: f32,
    pub menu_opacity: f32,
    pub menu_blur: f32,
    /// The gradient behind pages (`[glow]`).
    pub glow_look: yutu_core::theme_style::Glow,
}

/// Theme color to iced color (const so the default tokens stay a const).
pub(crate) const fn to_color(c: yutu_core::theme::Rgba) -> iced::Color {
    iced::Color::from_rgba8(c.r, c.g, c.b, c.a as f32 / 255.0)
}

/// Chart trend arrows, YouTube Music's green and red: mid tones that
/// read on dark and light themes alike.
pub(crate) const TREND_UP: iced::Color = iced::Color::from_rgb(0.17, 0.65, 0.25);
pub(crate) const TREND_DOWN: iced::Color = iced::Color::from_rgb(0.90, 0.16, 0.22);

/// Color of a mood or genre button as YouTube Music sends it (ARGB).
pub(crate) const fn argb_color(argb: u32) -> iced::Color {
    let [a, r, g, b] = argb.to_be_bytes();
    to_color(yutu_core::theme::Rgba { r, g, b, a })
}

impl Tokens {
    /// The default look (dark surfaces, vivid red accent).
    pub(crate) const DARK: Tokens = Tokens::from_palette(&yutu_core::theme::Palette::DARK, false);

    pub(crate) const fn from_palette(p: &yutu_core::theme::Palette, light: bool) -> Tokens {
        Tokens {
            window: to_color(p.window),
            panel: to_color(p.panel),
            surface: to_color(p.surface),
            surface_hover: to_color(p.surface_hover),
            surface_active: to_color(p.surface_active),
            inset: to_color(p.inset),
            field: to_color(p.field),
            field_hover: to_color(p.field_hover),
            menu: to_color(p.menu),
            outline: to_color(p.outline),
            outline_strong: to_color(p.outline_strong),
            text: to_color(p.text),
            text_body: to_color(p.text_body),
            text_muted: to_color(p.text_muted),
            text_disabled: to_color(p.text_disabled),
            placeholder: to_color(p.placeholder),
            accent: to_color(p.accent),
            accent_hover: to_color(p.accent_hover),
            on_accent: to_color(p.on_accent),
            handle: to_color(p.handle),
            handle_edge: to_color(p.handle_edge),
            scrim: to_color(p.scrim),
            shadow: to_color(p.shadow),
            player_bar: to_color(p.player_bar),
            play_button: to_color(p.play_button),
            on_play_button: to_color(p.on_play_button),
            light,
            shape: yutu_core::theme_style::Shape::DEFAULT,
            density: yutu_core::theme_style::Density::Normal,
            lyrics: yutu_core::theme_style::LyricsLook::DEFAULT,
            headings: yutu_core::theme_style::Headings {
                scale: 1.0,
                weight: None,
            },
            now_playing: yutu_core::theme_style::NowPlaying::DEFAULT,
            glow: 1.0,
            cover_backdrop: 0.0,
            panel_opacity: 1.0,
            backdrop: yutu_core::theme_style::Backdrop::DEFAULT,
            controls: yutu_core::theme_style::Controls::DEFAULT,
            bar_opacity: None,
            seek_height: None,
            seek_knob: None,
            seek: to_color(p.accent),
            playing: to_color(p.accent),
            bar_blur: yutu_core::theme_style::PlayerBar::DEFAULT_BLUR,
            panel_blur: 0.0,
            menu_opacity: 1.0,
            menu_blur: 0.0,
            glow_look: yutu_core::theme_style::Glow::DEFAULT,
        }
    }

    /// Stock iced widgets (tooltips, un-colored text, defaults) follow
    /// the same colors through a custom iced theme.
    pub(crate) fn iced_theme(&self) -> iced::Theme {
        let base = if self.light {
            iced::theme::Palette::LIGHT
        } else {
            iced::theme::Palette::DARK
        };
        let palette = iced::theme::Palette {
            background: self.window,
            text: self.text_body,
            primary: self.accent,
            ..base
        };
        iced::Theme::custom("yutu-mux", palette)
    }
}

// The live theme. A `Copy` struct per UI thread (not inside
// `iced::Theme`, whose palette has too few slots): style fns read it
// with `tk()`, a theme switch swaps it with `set_tokens`. Thread-local
// because iced builds and draws views on the one UI thread, and so
// parallel tests never see each other's theme.
std::thread_local! {
    static TOKENS: std::cell::Cell<Tokens> = const { std::cell::Cell::new(Tokens::DARK) };
}

/// Current theme colors.
pub(crate) fn tk() -> Tokens {
    TOKENS.with(std::cell::Cell::get)
}

/// Swap the live theme (takes effect on the next frame).
pub(crate) fn set_tokens(tokens: Tokens) {
    TOKENS.with(|t| t.set(tokens));
}

/// A card-family radius: `default` scaled with the theme's card
/// radius (the app's own 8px card leaves every default as it is).
pub(crate) fn card_r(default: f32) -> f32 {
    let card = tk().shape.card;
    let base = yutu_core::theme_style::Shape::DEFAULT.card;
    if card == base {
        default
    } else {
        default * card / base
    }
}

/// The tinted card behind the song in the player bar.
pub(crate) fn song_card_bg(_: &iced::Theme) -> iced::widget::container::Style {
    let t = tk();
    iced::widget::container::Style {
        background: Some(iced::Background::Color(blend(t.player_bar, t.text, 0.1))),
        border: iced::Border::default().rounded(t.shape.card.min(4.0)),
        ..Default::default()
    }
}

/// Space between lyric lines.
pub(crate) fn lyric_row_spacing() -> f32 {
    tk().lyrics.spacing
}

/// Color of a lyric line `distance` lines from the current one, full
/// opacity (`verse_style` fades it): the theme's two lyric colors,
/// blended while a line change glides.
pub(crate) fn lyric_color(distance: f32) -> iced::Color {
    let t = tk();
    let active = t.lyrics.active_color.map_or(t.text, to_color);
    let Some(other) = t.lyrics.color.map(to_color) else {
        return active;
    };
    blend(active, other, distance.abs().min(1.0))
}

/// Color of the current line's words that are not sung yet, for a line
/// drawn in `color`.
pub(crate) fn lyric_rest_color(color: iced::Color) -> iced::Color {
    let look = tk().lyrics;
    look.color
        .map_or(color, |c| iced::Color {
            a: color.a,
            ..to_color(c)
        })
        .scale_alpha(look.rest_opacity)
}

/// `a` to `b` by `t` (0 to 1), opacity included.
pub(crate) fn blend(a: iced::Color, b: iced::Color, t: f32) -> iced::Color {
    let mix = |x: f32, y: f32| x + (y - x) * t;
    iced::Color {
        r: mix(a.r, b.r),
        g: mix(a.g, b.g),
        b: mix(a.b, b.b),
        a: mix(a.a, b.a),
    }
}

/// Round-button radius: the app's buttons are circles / pills, a theme
/// with a smaller `button` radius squares them off.
pub(crate) fn button_r() -> f32 {
    let r = tk().shape.button;
    if r >= yutu_core::theme_style::Shape::DEFAULT.button {
        999.0
    } else {
        r
    }
}

/// Radius for pill buttons that were exactly 20px (keeps 20 at default).
pub(crate) fn pill_r() -> f32 {
    tk().shape.button
}

/// The theme's outline around panels, cards and the player bar
/// (none by default) with the given radius.
pub(crate) fn outlined(radius: f32) -> iced::Border {
    let w = tk().shape.border;
    iced::Border {
        color: if w > 0.0 {
            tk().outline_strong
        } else {
            iced::Color::TRANSPARENT
        },
        width: w,
        radius: radius.into(),
    }
}

/// A drop shadow, or none when the theme turns shadows off.
pub(crate) fn soft_shadow(alpha: f32, blur: f32) -> iced::Shadow {
    if tk().shape.shadows {
        iced::Shadow {
            color: tk().shadow.scale_alpha(alpha),
            offset: iced::Vector::new(0.0, 0.0),
            blur_radius: blur,
        }
    } else {
        iced::Shadow::default()
    }
}

/// Drop shadow under a floating menu card. The menu primitives
/// (`menu_anchor` for cursor menus, `dropdown` for button menus) draw
/// it beneath every card themselves, so menu cards never set one.
fn menu_shadow() -> iced::Shadow {
    if tk().shape.shadows {
        iced::Shadow {
            color: tk().shadow.scale_alpha(0.5),
            offset: iced::Vector::new(0.0, 6.0),
            blur_radius: 20.0,
        }
    } else {
        iced::Shadow::default()
    }
}

/// Paints [`menu_shadow`] under a menu card at `bounds` (nothing when
/// the theme turns shadows off).
fn draw_menu_shadow<R: iced::advanced::Renderer>(renderer: &mut R, bounds: iced::Rectangle) {
    if !tk().shape.shadows {
        return;
    }
    renderer.fill_quad(
        iced::advanced::renderer::Quad {
            bounds,
            border: iced::Border::default().rounded(tk().shape.card),
            shadow: menu_shadow(),
            snap: true,
        },
        tk().surface,
    );
}

/// Content drawn over cover art or video (play overlays, the mini
/// player's art glow): always white, whatever the theme, because the
/// art underneath is not a theme surface.
pub(crate) const ART_FG: iced::Color = iced::Color::WHITE;
/// Music video letterbox and backdrop: video is never themed (black
/// bars like any player).
pub(crate) const VIDEO_BG: iced::Color = iced::Color::BLACK;
/// Buttons over the video: dark discs that read on any frame.
/// Dim under the live song visualizer (`live_vis.rs`): the white bars
/// read on any cover, the art still shows through.
pub(crate) const LIVE_VIS_VEIL: iced::Color = iced::Color::from_rgba(0.0, 0.0, 0.0, 0.4);
pub(crate) const VIDEO_CHIP: iced::Color = iced::Color::from_rgba(0.0, 0.0, 0.0, 0.55);
pub(crate) const VIDEO_CHIP_HOVER: iced::Color = iced::Color::from_rgba(0.0, 0.0, 0.0, 0.75);
/// Bottom of the artist banner's fade: dark enough that `ART_FG` text
/// reads over any photo.
pub(crate) const BANNER_SCRIM: iced::Color = iced::Color {
    r: 0.0,
    g: 0.0,
    b: 0.0,
    a: 0.72,
};
/// Veil over art that shows a pending spinner: thicker than the hover
/// dim, so the cover (or note placeholder) never competes with it.
pub(crate) const PENDING_VEIL: iced::Color = iced::Color {
    r: 0.0,
    g: 0.0,
    b: 0.0,
    a: 0.72,
};

// The Windows backdrop live behind the main window (`None`: opaque,
// every other platform and the default). Set from `update` on the UI
// thread, read by the window and panel fills below; thread-local like
// the tokens so parallel tests never see each other's.
std::thread_local! {
    static BACKDROP: std::cell::Cell<Option<yutu_core::backdrop::WindowBackdrop>> =
        const { std::cell::Cell::new(None) };
}

/// Record the backdrop Windows now draws behind the main window
/// (`None` once it is off or refused).
pub(crate) fn set_live_backdrop(backdrop: Option<yutu_core::backdrop::WindowBackdrop>) {
    BACKDROP.with(|b| b.set(backdrop.filter(|b| b.is_on())));
}

pub(crate) fn live_backdrop() -> Option<yutu_core::backdrop::WindowBackdrop> {
    BACKDROP.with(std::cell::Cell::get)
}

/// How much of the theme's window and panel colors stays over a live
/// backdrop. The window keeps none: the material already carries its
/// own tint, and it then matches the title bar Windows draws with the
/// bare material. Docked panels and the player bar keep enough to read
/// as layers; Acrylic shows what is behind the window, so a bit more.
pub(crate) fn backdrop_alphas(backdrop: yutu_core::backdrop::WindowBackdrop) -> (f32, f32) {
    use yutu_core::backdrop::WindowBackdrop as B;
    match backdrop {
        B::Off => (1.0, 1.0),
        B::Mica | B::MicaAlt => (0.0, 0.5),
        B::Acrylic => (0.0, 0.6),
    }
}

/// The window color, see-through over a live backdrop.
pub(crate) fn window_fill() -> iced::Color {
    live_backdrop().map_or(tk().window, |b| {
        tk().window.scale_alpha(backdrop_alphas(b).0)
    })
}

/// How much of the docked panels' color shows: the theme's share, or
/// what a live backdrop leaves.
fn panel_alpha() -> f32 {
    live_backdrop().map_or(tk().panel_opacity, |b| backdrop_alphas(b).1)
}

/// The docked panel color, see-through over a live backdrop or where
/// the theme says so (floating panels, menus, dialogs and cards stay
/// opaque).
pub(crate) fn panel_fill() -> iced::Color {
    tk().panel.scale_alpha(panel_alpha())
}

/// The player bar color: the theme's share of it, else see-through like
/// the docked panels, else the app's own glass.
pub(crate) fn player_bar_fill() -> iced::Color {
    use yutu_core::theme_style::PlayerBar;
    let alpha = match tk().bar_opacity {
        _ if live_backdrop().is_some() => panel_alpha(),
        Some(a) => a,
        None if panel_alpha() < 1.0 => panel_alpha(),
        None if tk().bar_blur > 0.0 => PlayerBar::DEFAULT_OPACITY,
        None => 1.0,
    };
    tk().player_bar.scale_alpha(alpha)
}

/// A see-through fill as blurred glass. `None` where nothing shows
/// through, the theme asks for no blur, or Windows draws its own
/// material behind the window.
fn glass_look(fill: iced::Color, blur: f32, border: iced::Border) -> Option<Glass> {
    (blur > 0.0 && fill.a < 1.0 && live_backdrop().is_none()).then_some(Glass {
        blur,
        tint: fill,
        border,
    })
}

/// The player bar's glass.
pub(crate) fn player_bar_glass() -> Option<Glass> {
    glass_look(player_bar_fill(), tk().bar_blur, outlined(tk().shape.card))
}

/// The side panels' glass, docked or floating.
pub(crate) fn panel_glass() -> Option<Glass> {
    glass_look(panel_fill(), tk().panel_blur, outlined(tk().shape.panel))
}

/// Popup menus' glass.
fn menu_glass() -> Option<Glass> {
    glass_look(
        tk().menu.scale_alpha(tk().menu_opacity),
        tk().menu_blur.max(1.0),
        iced::Border {
            color: tk().outline,
            width: 1.0,
            radius: tk().shape.card.into(),
        },
    )
}

std::thread_local! {
    /// A glass menu is about to draw its card: the first card surface
    /// asked for stays clear.
    static MENU_CARD_CLEAR: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Draw a popup menu's card at `bounds` with `card`, over the shared
/// shadow or, where the theme makes menus see-through, over glass.
pub(crate) fn draw_menu(
    renderer: &mut iced::Renderer,
    bounds: iced::Rectangle,
    viewport: &iced::Rectangle,
    card: impl FnOnce(&mut iced::Renderer),
) {
    let Some(look) = menu_glass() else {
        draw_menu_shadow(renderer, bounds);
        card(renderer);
        return;
    };
    use iced::advanced::Renderer as _;
    let pane = Pane::Menu(bounds.x as i32, bounds.y as i32);
    renderer.with_layer(bounds, |r| crate::glass::draw(r, bounds, pane, look));
    MENU_CARD_CLEAR.with(|c| c.set(true));
    renderer.with_layer(*viewport, card);
    MENU_CARD_CLEAR.with(|c| c.set(false));
}

/// The surface of a card, clear when it is a glass menu's own (see
/// [`draw_menu`]).
fn card_surface(color: iced::Color) -> Option<iced::Background> {
    (!MENU_CARD_CLEAR.with(|c| c.replace(false))).then_some(color.into())
}

pub(crate) fn app_bg(_: &iced::Theme) -> iced::widget::container::Style {
    iced::widget::container::Style {
        background: Some(iced::Background::Color(window_fill())),
        ..Default::default()
    }
}

pub(crate) fn sidebar_bg(_: &iced::Theme) -> iced::widget::container::Style {
    if panel_glass().is_some() {
        // The glass under it draws the box (`glass::glass`).
        return iced::widget::container::Style::default();
    }
    iced::widget::container::Style {
        background: Some(iced::Background::Color(panel_fill())),
        border: outlined(tk().shape.panel),
        ..Default::default()
    }
}

pub(crate) fn card_bg(_: &iced::Theme) -> iced::widget::container::Style {
    iced::widget::container::Style {
        background: card_surface(tk().surface),
        border: outlined(tk().shape.card),
        ..Default::default()
    }
}

/// Art box (cover images and their placeholder): the card surface
/// rounded to the theme's `shape.art` (placeholders keep the card
/// radius while art stays square, as by default).
pub(crate) fn art_bg(_: &iced::Theme) -> iced::widget::container::Style {
    let art = tk().shape.art;
    iced::widget::container::Style {
        background: Some(iced::Background::Color(tk().surface)),
        border: iced::Border::default().rounded(if art > 0.0 { art } else { tk().shape.card }),
        ..Default::default()
    }
}

/// Artist banner fade: clear at the top so the photo shows, darkening
/// toward the bottom where the name sits. Same corners as the banner.
pub(crate) fn banner_scrim(_: &iced::Theme) -> iced::widget::container::Style {
    let at = |a: f32| iced::Color { a, ..BANNER_SCRIM };
    iced::widget::container::Style {
        background: Some(iced::Background::Gradient(iced::Gradient::Linear(
            iced::gradient::Linear::new(iced::Radians(std::f32::consts::PI))
                .add_stop(0.0, at(0.0))
                .add_stop(0.45, at(0.12))
                .add_stop(1.0, BANNER_SCRIM),
        ))),
        border: iced::Border::default().rounded(tk().shape.card),
        ..Default::default()
    }
}

/// Artist banner placeholder: the art surface with the banner corners.
pub(crate) fn banner_bg(_: &iced::Theme) -> iced::widget::container::Style {
    iced::widget::container::Style {
        background: Some(iced::Background::Color(tk().surface)),
        border: iced::Border::default().rounded(tk().shape.card),
        ..Default::default()
    }
}

/// Round art placeholder (artist photos): the art surface as a circle
/// of `size`, whatever the theme's art radius.
pub(crate) fn art_bg_round(size: f32) -> impl Fn(&iced::Theme) -> iced::widget::container::Style {
    move |_| iced::widget::container::Style {
        background: Some(iced::Background::Color(tk().surface)),
        border: iced::Border::default().rounded(size / 2.0),
        ..Default::default()
    }
}

/// Modal backdrop: dims the app behind the dialog so it stands out.
/// Alpha-only (no layout), same overlay idiom as `art_dim`.
pub(crate) fn modal_dim(_: &iced::Theme) -> iced::widget::container::Style {
    iced::widget::container::Style {
        background: Some(iced::Background::Color(tk().scrim)),
        ..Default::default()
    }
}

/// Text contrast the backdrop veils keep over cover art (WCAG AAA).
pub(crate) const BACKDROP_TEXT_CONTRAST: f32 = 7.0;

/// Weakest veil that keeps the theme's text readable over art with the
/// given tones (light, dark) painted at `art_opacity` on `bg`. Light
/// text guards against the art's bright areas, dark text against its
/// dark ones. 0 (the design's own veil) when the tones are unknown.
pub(crate) fn backdrop_veil_floor(
    tones: Option<(yutu_core::theme::Rgba, yutu_core::theme::Rgba)>,
    text: yutu_core::theme::Rgba,
    bg: yutu_core::theme::Rgba,
    art_opacity: f32,
) -> f32 {
    let Some((light, dark)) = tones else {
        return 0.0;
    };
    let tone = if text.luminance() > bg.luminance() {
        light
    } else {
        dark
    };
    yutu_core::theme::veil_floor(text, bg, tone, art_opacity, BACKDROP_TEXT_CONTRAST)
}

/// Now Playing backdrop veil: the card surface fading in from light
/// at the top (cover colors show) to heavy at the bottom (lyrics read
/// on a near-plain surface). `floor` (from `backdrop_veil_floor`)
/// thickens it where the cover would wash out the text.
pub(crate) fn np_backdrop_veil(
    radius: f32,
    floor: f32,
) -> impl Fn(&iced::Theme) -> iced::widget::container::Style {
    move |_| {
        let top = iced::Color {
            a: floor.max(tk().backdrop.veil.unwrap_or(0.25)),
            ..tk().surface
        };
        let bottom = iced::Color {
            a: floor.max(tk().backdrop.veil.unwrap_or(0.85)),
            ..tk().surface
        };
        iced::widget::container::Style {
            background: Some(iced::Background::Gradient(iced::Gradient::Linear(
                iced::gradient::Linear::new(iced::Radians(std::f32::consts::PI))
                    .add_stop(0.0, top)
                    .add_stop(1.0, bottom),
            ))),
            border: iced::Border::default().rounded(radius),
            ..Default::default()
        }
    }
}

/// Now Playing sheet surface: [`card_bg`] with the sheet's radius and
/// its theme outline faded by `chrome` (none at the window edges in
/// fullscreen).
pub(crate) fn np_sheet_bg(
    radius: f32,
    chrome: f32,
) -> impl Fn(&iced::Theme) -> iced::widget::container::Style {
    move |t| {
        let mut style = card_bg(t);
        style.border = outlined(radius);
        style.border.width *= chrome;
        style
    }
}

/// Collection page backdrop veil: light at the top so the cover's
/// colors show, ending in exactly the app background so the band melts
/// into the page with no visible edge. `floor` as for Now Playing.
pub(crate) fn page_backdrop_veil(
    floor: f32,
) -> impl Fn(&iced::Theme) -> iced::widget::container::Style {
    use yutu_core::theme_style::GlowPlace;
    move |_| {
        let at = |a: f32| iced::Color {
            a: floor.max(a),
            ..tk().window
        };
        let down = match tk().glow_look.place {
            // The whole window: even, nothing to melt into.
            GlowPlace::Full => {
                return iced::widget::container::Style {
                    background: Some(at(0.30).into()),
                    ..Default::default()
                }
            }
            GlowPlace::Top => std::f32::consts::PI,
            GlowPlace::Bottom => 0.0,
        };
        iced::widget::container::Style {
            background: Some(iced::Background::Gradient(iced::Gradient::Linear(
                iced::gradient::Linear::new(iced::Radians(down))
                    .add_stop(0.0, at(0.30))
                    .add_stop(0.4, at(0.60))
                    .add_stop(0.7, at(0.90))
                    .add_stop(0.88, tk().window)
                    .add_stop(1.0, tk().window),
            ))),
            // Window-level band: square edges, the panels cover the sides.
            ..Default::default()
        }
    }
}

/// Popup menu over a card (a selector inside a dialog): the menu
/// surface, outlined. No shadow of its own: the menu primitives draw
/// it (see [`menu_shadow`]).
pub(crate) fn raised_menu_surface(_: &iced::Theme) -> iced::widget::container::Style {
    iced::widget::container::Style {
        background: card_surface(tk().menu),
        border: iced::Border {
            color: tk().outline,
            width: 1.0,
            radius: tk().shape.card.into(),
        },
        ..Default::default()
    }
}

/// [`raised_menu_surface`] plus a drop shadow, for popups that do not
/// go through a menu primitive (the volume card).
pub(crate) fn raised_menu_bg(t: &iced::Theme) -> iced::widget::container::Style {
    iced::widget::container::Style {
        shadow: soft_shadow(0.45, 14.0),
        ..raised_menu_surface(t)
    }
}

/// Floating side panel (Medium hover expand, Narrow drawer): the panel
/// surface plus a soft shadow so it reads as above the content.
pub(crate) fn floating_panel_bg(_: &iced::Theme) -> iced::widget::container::Style {
    iced::widget::container::Style {
        background: Some(iced::Background::Color(tk().panel)),
        border: outlined(tk().shape.panel),
        shadow: soft_shadow(0.6, 28.0),
        ..Default::default()
    }
}

/// Now Playing hero cover: a deep drop shadow (cast downward) so the
/// art lifts off the page. Rounded like the art; none when the theme
/// turns shadows off.
pub(crate) fn hero_art_shadow_r(
    radius: f32,
) -> impl Fn(&iced::Theme) -> iced::widget::container::Style {
    move |t: &iced::Theme| iced::widget::container::Style {
        border: iced::Border::default().rounded(radius),
        ..hero_art_shadow(t)
    }
}

/// Shadow under a page's big cover.
pub(crate) fn hero_art_shadow(_: &iced::Theme) -> iced::widget::container::Style {
    iced::widget::container::Style {
        border: iced::Border::default().rounded(tk().shape.art),
        shadow: if tk().shape.shadows {
            iced::Shadow {
                color: tk().shadow.scale_alpha(0.75),
                offset: iced::Vector::new(0.0, 14.0),
                blur_radius: 36.0,
            }
        } else {
            iced::Shadow::default()
        },
        ..Default::default()
    }
}

/// [`hero_art_shadow`] for a round picture (artist photos).
pub(crate) fn hero_art_shadow_round(
    size: f32,
) -> impl Fn(&iced::Theme) -> iced::widget::container::Style {
    move |t: &iced::Theme| iced::widget::container::Style {
        border: iced::Border::default().rounded(size / 2.0),
        ..hero_art_shadow(t)
    }
}

/// Search filter chip (YouTube Music's look): a filled surface pill,
/// the picked one inverted (text color fill, window color label, a
/// pair the contrast floors keep readable in every theme).
pub(crate) fn search_chip(
    active: bool,
) -> impl Fn(&iced::Theme, iced::widget::button::Status) -> iced::widget::button::Style {
    move |_: &iced::Theme, status: iced::widget::button::Status| {
        let hovered = matches!(
            status,
            iced::widget::button::Status::Hovered | iced::widget::button::Status::Pressed
        );
        let t = tk();
        let (background, text_color) = if active {
            match t.controls.chip_selected.map(to_color) {
                Some(c) => (c, label_on(c, t.window)),
                None => (t.text, t.window),
            }
        } else if hovered {
            (or_fill(t.controls.chip_hover, t.surface_hover), t.text)
        } else {
            (or_fill(t.controls.chip, t.surface), t.text)
        };
        iced::widget::button::Style {
            background: Some(iced::Background::Color(background)),
            text_color,
            border: iced::Border::default().rounded(card_r(8.0)),
            ..Default::default()
        }
    }
}

/// Narrow drawer scrim: the modal dim, rounded like the panels it
/// covers so its corners never stick out square.
pub(crate) fn drawer_scrim(_: &iced::Theme) -> iced::widget::container::Style {
    iced::widget::container::Style {
        background: Some(iced::Background::Color(tk().scrim)),
        border: iced::Border::default().rounded(tk().shape.panel),
        ..Default::default()
    }
}

/// Collapsed rail thumb wrapper: red border for the live song, transparent
/// same-size border otherwise so the pitch never shifts on highlight.
pub(crate) fn rail_thumb_bg(
    current: bool,
) -> impl Fn(&iced::Theme) -> iced::widget::container::Style {
    move |_| iced::widget::container::Style {
        background: Some(iced::Background::Color(tk().surface)),
        border: iced::Border {
            color: if current {
                tk().playing
            } else {
                iced::Color::TRANSPARENT
            },
            width: 2.0,
            radius: card_r(8.0).into(),
        },
        ..Default::default()
    }
}

/// Collapsed rail window: slice [start, end) of at most `capacity` items
/// keeping the live song pinned. Rules: first song sits 1st (no previous
/// to show), otherwise the live song stays 2nd while there is room to
/// scroll, and sinks to 3rd+ only when the tail cannot fill below it.
/// Pure helper so unit tests pin the anchoring without a window.
pub(crate) fn collapsed_rail_window(
    pos: Option<usize>,
    len: usize,
    capacity: usize,
) -> (usize, usize) {
    if len == 0 || capacity == 0 {
        return (0, 0);
    }
    let cap = capacity.min(len);
    if cap >= len {
        return (0, len);
    }
    let max_start = len - cap;
    let start = match pos {
        None => 0,
        Some(0) => 0,
        Some(p) => (p.saturating_sub(1)).min(max_start),
    };
    (start, start + cap)
}

/// Slim floating scrollbar shared by every scrollable (4px). Fully
/// transparent until the list is hovered, dragged, or recently
/// scrolled: Iced themes scrollbars by interaction status, and scroll
/// motion lights a per-list fade that the ticker eases out (see
/// `scroll_hint`), which is the available transition mechanism.
/// Floating scrollbars paint over content, so hiding never takes
/// layout space and revealing shifts nothing.
pub(crate) fn slim_bar() -> iced::widget::scrollable::Scrollbar {
    iced::widget::scrollable::Scrollbar::new()
        .width(4.0)
        .scroller_width(4.0)
        .margin(2.0)
}

/// Slim scrollbar style with a travelling scroll-fade opacity 0..1
/// from the ticking `scroll_hint` map: hover/drag always show, scroll
/// motion shows then eases back to invisible.
pub(crate) fn slim_scroll_alpha(
    theme: &iced::Theme,
    status: iced::widget::scrollable::Status,
    alpha: f32,
) -> iced::widget::scrollable::Style {
    use iced::widget::scrollable::Status;
    let mut base = iced::widget::scrollable::default(theme, status);
    let a = if matches!(status, Status::Active { .. }) {
        0.4 * alpha.clamp(0.0, 1.0)
    } else {
        0.4
    };
    let rail = iced::widget::scrollable::Rail {
        background: None,
        border: iced::Border::default(),
        scroller: iced::widget::scrollable::Scroller {
            background: iced::Background::Color(tk().text.scale_alpha(a)),
            border: iced::Border::default().rounded(2),
        },
    };
    base.vertical_rail = rail;
    base.horizontal_rail = rail;
    base
}

/// Shared field look (every text input, the top search pill, the file
/// picker and select faces): one fill, border, radius and placeholder,
/// with a lighter fill and border while hovered or focused. The
/// radius is the theme's `shape.field` (20px by default). Fill +
/// border for the active (hovered/focused) or resting state.
pub(crate) fn field_look(active: bool) -> (iced::Background, iced::Border) {
    (
        iced::Background::Color(if active {
            tk().surface_active
        } else {
            tk().field
        }),
        iced::Border {
            color: if active {
                tk().outline_strong
            } else {
                tk().outline
            },
            width: 1.0,
            radius: tk().shape.field.into(),
        },
    )
}

/// Top search pill: the shared field look on the container that wraps
/// the icon + borderless input (the icon sits visually inside the
/// field); active while the input is focused.
pub(crate) fn search_pill(active: bool) -> impl Fn(&iced::Theme) -> iced::widget::container::Style {
    move |_| {
        let (background, border) = field_look(active);
        iced::widget::container::Style {
            background: Some(background),
            border,
            ..Default::default()
        }
    }
}

/// Borderless input for inside the search pill (the pill owns the
/// background + border, so the field itself is transparent).
pub(crate) fn search_inner_input(
    _: &iced::Theme,
    _: iced::widget::text_input::Status,
) -> iced::widget::text_input::Style {
    iced::widget::text_input::Style {
        background: iced::Background::Color(iced::Color::TRANSPARENT),
        border: iced::Border::default(),
        icon: tk().text_muted,
        placeholder: tk().placeholder,
        value: tk().text,
        selection: tk().accent,
    }
}

pub(crate) fn player_bg(_: &iced::Theme) -> iced::widget::container::Style {
    if player_bar_glass().is_some() {
        // The glass under it draws the box (`glass::glass`).
        return iced::widget::container::Style::default();
    }
    iced::widget::container::Style {
        background: Some(iced::Background::Color(player_bar_fill())),
        border: outlined(tk().shape.card),
        ..Default::default()
    }
}

/// Removals that can't be undone, whatever the theme's accent.
pub(crate) const DANGER: iced::Color = iced::Color::from_rgb(0.86, 0.16, 0.20);

/// Error text and warning glyphs: amber, so they never read as the red
/// accent (which marks what is playing or picked). Kept readable on the
/// theme's own surfaces.
pub(crate) fn warn_color() -> iced::Color {
    use yutu_core::theme::Rgba;
    let base = if tk().light {
        Rgba::rgb(0xB4, 0x53, 0x09)
    } else {
        Rgba::rgb(0xF5, 0xA5, 0x24)
    };
    let bg = |c: iced::Color| {
        let [r, g, b, _] = c.into_rgba8();
        Rgba::rgb(r, g, b)
    };
    to_color(base.ensure_contrast(&[bg(tk().surface), bg(tk().window)], 4.5))
}

/// A removal button that is held down to act: outlined in the danger
/// color, which fills it from the left (`filled`, 0 to 1).
pub(crate) fn danger_hold(filled: f32, disabled: bool) -> iced::widget::container::Style {
    let alpha = if disabled { 0.4 } else { 1.0 };
    let faint = iced::Color { a: 0.12, ..DANGER };
    let background: iced::Background = if filled > 0.0 {
        let edge = filled.min(1.0);
        iced::gradient::Linear::new(iced::Radians(std::f32::consts::FRAC_PI_2))
            .add_stop(0.0, DANGER)
            .add_stop(edge, DANGER)
            .add_stop((edge + 0.001).min(1.0), faint)
            .add_stop(1.0, faint)
            .into()
    } else {
        faint.into()
    };
    // Toward the theme's text, so it reads on dark and light, and all
    // the way there while the fill passes under it.
    let toward = if filled > 0.0 { 1.0 } else { 0.35 };
    iced::widget::container::Style {
        background: Some(background),
        text_color: Some(iced::Color {
            a: alpha,
            ..mix_color(DANGER, tk().text, toward)
        }),
        border: iced::Border {
            color: iced::Color { a: alpha, ..DANGER },
            width: 1.0,
            radius: pill_r().into(),
        },
        ..Default::default()
    }
}

/// Videos in the downloads' storage bar, beside songs in the accent.
pub(crate) fn storage_video_color() -> iced::Color {
    mix_color(tk().accent, tk().text, 0.55)
}

/// Accent circular primary action (red CTA button).
pub(crate) fn accent_button(
    _: &iced::Theme,
    status: iced::widget::button::Status,
) -> iced::widget::button::Style {
    let bg = match status {
        iced::widget::button::Status::Hovered => tk().accent_hover,
        _ => tk().accent,
    };
    iced::widget::button::Style {
        background: Some(iced::Background::Color(bg)),
        text_color: tk().on_accent,
        border: iced::Border::default().rounded(pill_r()),
        ..Default::default()
    }
}

/// The player bar's play button: `play_button` (the accent unless the
/// theme sets it), a touch lighter or darker under the pointer.
pub(crate) fn play_button_style(
    _: &iced::Theme,
    status: iced::widget::button::Status,
) -> iced::widget::button::Style {
    let t = tk();
    let hovered = matches!(status, iced::widget::button::Status::Hovered);
    // The theme's own hover fill, unless its glyph would vanish there.
    let own = t.controls.play_hover.filter(|c| {
        let [r, g, b, _] = t.on_play_button.into_rgba8();
        hovered && c.contrast(yutu_core::theme::Rgba::rgb(r, g, b)) >= 3.0
    });
    let bg = if let Some(c) = own {
        to_color(c)
    } else if t.play_button == t.accent {
        match status {
            iced::widget::button::Status::Hovered => t.accent_hover,
            _ => t.accent,
        }
    } else {
        match status {
            // Hover eases toward the bar (a bright button dims a
            // touch), or toward the text when it already is the bar.
            iced::widget::button::Status::Hovered => {
                let toward = if t.play_button == t.player_bar {
                    t.text
                } else {
                    t.player_bar
                };
                mix_color(t.play_button, toward, 0.15)
            }
            _ => t.play_button,
        }
    };
    iced::widget::button::Style {
        background: Some(iced::Background::Color(bg)),
        text_color: t.on_play_button,
        border: iced::Border::default().rounded(pill_r()),
        ..Default::default()
    }
}

/// A theme's own fill (`[controls]`), or the app's.
pub(crate) fn or_fill(own: Option<yutu_core::theme::Rgba>, app: iced::Color) -> iced::Color {
    own.map_or(app, to_color)
}

/// Label color on a fill over `under`: the theme's text, or black or
/// white where that cannot be read.
pub(crate) fn label_on(fill: iced::Color, under: iced::Color) -> iced::Color {
    let rgb = |c: iced::Color| {
        let [r, g, b, _] = c.into_rgba8();
        yutu_core::theme::Rgba::rgb(r, g, b)
    };
    let seen = rgb(blend(under, iced::Color { a: 1.0, ..fill }, fill.a));
    if rgb(tk().text).contrast(seen) >= 3.0 {
        tk().text
    } else {
        to_color(seen.readable_glyph())
    }
}

/// Icon and label color of a navigation entry ([`nav_style`]).
pub(crate) fn nav_fg(active: bool) -> iced::Color {
    match tk().controls.nav_selected {
        Some(c) if active => label_on(to_color(c), tk().panel),
        _ => tk().text,
    }
}

fn mix_color(a: iced::Color, b: iced::Color, t: f32) -> iced::Color {
    iced::Color {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a,
    }
}

/// Sidebar nav: active gets a pill background, inactive is transparent.
pub(crate) fn nav_style(
    active: bool,
) -> impl Fn(&iced::Theme, iced::widget::button::Status) -> iced::widget::button::Style {
    move |_: &iced::Theme, status: iced::widget::button::Status| {
        let hovered = matches!(
            status,
            iced::widget::button::Status::Hovered | iced::widget::button::Status::Pressed
        );
        let own = tk().controls;
        let background = if active {
            Some(or_fill(own.nav_selected, tk().surface_active).into())
        } else if hovered {
            Some(or_fill(own.nav_hover, tk().surface_active).into())
        } else {
            None
        };
        let text_color = if active {
            nav_fg(true)
        } else if hovered {
            tk().text
        } else {
            tk().text_muted
        };
        iced::widget::button::Style {
            background,
            text_color,
            border: iced::Border::default().rounded(card_r(10.0)),
            ..Default::default()
        }
    }
}
