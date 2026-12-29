//! yutu-ui icons: split from lib.rs (no behavior change).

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

/// Lucide icon (ISC, pinned 0.469.0, `assets/icons/*.svg`), tinted to
/// `color`. Lucide strokes use `currentColor`, so single-color tinting
/// reproduces the design palette at any size.
/// Raw bytes for a Lucide icon (shared by `icon` and `btn_icon`).
pub(crate) fn icon_bytes(name: &str) -> &'static [u8] {
    match name {
        "play" => include_bytes!("../assets/icons/play.svg"),
        "pause" => include_bytes!("../assets/icons/pause.svg"),
        "skip-back" => include_bytes!("../assets/icons/skip-back.svg"),
        "skip-forward" => include_bytes!("../assets/icons/skip-forward.svg"),
        "shuffle" => include_bytes!("../assets/icons/shuffle.svg"),
        "repeat" => include_bytes!("../assets/icons/repeat.svg"),
        "repeat-1" => include_bytes!("../assets/icons/repeat-1.svg"),
        "heart" => include_bytes!("../assets/icons/heart.svg"),
        "search" => include_bytes!("../assets/icons/search.svg"),
        "house" => include_bytes!("../assets/icons/house.svg"),
        "compass" => include_bytes!("../assets/icons/compass.svg"),
        "smile" => include_bytes!("../assets/icons/smile.svg"),
        "trending-up" => include_bytes!("../assets/icons/trending-up.svg"),
        "library" => include_bytes!("../assets/icons/library.svg"),
        "plus" => include_bytes!("../assets/icons/plus.svg"),
        "x" => include_bytes!("../assets/icons/x.svg"),
        "check" => include_bytes!("../assets/icons/check.svg"),
        "menu" => include_bytes!("../assets/icons/menu.svg"),
        "volume" => include_bytes!("../assets/icons/volume-2.svg"),
        "volume-x" => include_bytes!("../assets/icons/volume-x.svg"),
        "mic" => include_bytes!("../assets/icons/mic.svg"),
        "audio-lines" => include_bytes!("../assets/icons/audio-lines.svg"),
        "languages" => include_bytes!("../assets/icons/languages.svg"),
        "arrow-big-up" => include_bytes!("../assets/icons/arrow-big-up.svg"),
        "option" => include_bytes!("../assets/icons/option.svg"),
        "command" => include_bytes!("../assets/icons/command.svg"),
        "keyboard" => include_bytes!("../assets/icons/keyboard.svg"),
        "rotate-ccw" => include_bytes!("../assets/icons/rotate-ccw.svg"),
        "mic-vocal" => include_bytes!("../assets/icons/mic-vocal.svg"),
        "picture-in-picture-2" => include_bytes!("../assets/icons/picture-in-picture-2.svg"),
        "maximize-2" => include_bytes!("../assets/icons/maximize-2.svg"),
        "maximize" => include_bytes!("../assets/icons/maximize.svg"),
        "minimize" => include_bytes!("../assets/icons/minimize.svg"),
        "picture-in-picture" => include_bytes!("../assets/icons/picture-in-picture.svg"),
        "minimize-2" => include_bytes!("../assets/icons/minimize-2.svg"),
        "user-round" => include_bytes!("../assets/icons/user-round.svg"),
        "radio" => include_bytes!("../assets/icons/radio.svg"),
        "settings" => include_bytes!("../assets/icons/settings.svg"),
        "log-in" => include_bytes!("../assets/icons/log-in.svg"),
        "log-out" => include_bytes!("../assets/icons/log-out.svg"),
        "palette" => include_bytes!("../assets/icons/palette.svg"),
        "queue" => include_bytes!("../assets/icons/list-music.svg"),
        "chevron-up" => include_bytes!("../assets/icons/chevron-up.svg"),
        "chevron-down" => include_bytes!("../assets/icons/chevron-down.svg"),
        "chevron-left" => include_bytes!("../assets/icons/chevron-left.svg"),
        "chevron-right" => include_bytes!("../assets/icons/chevron-right.svg"),
        "rotate-cw" => include_bytes!("../assets/icons/rotate-cw.svg"),
        "arrow-up" => include_bytes!("../assets/icons/arrow-up.svg"),
        "arrow-down" => include_bytes!("../assets/icons/arrow-down.svg"),
        "arrow-up-down" => include_bytes!("../assets/icons/arrow-up-down.svg"),
        "trash" => include_bytes!("../assets/icons/trash-2.svg"),
        "history" => include_bytes!("../assets/icons/history.svg"),
        "ellipsis" => include_bytes!("../assets/icons/ellipsis.svg"),
        "grip" => include_bytes!("../assets/icons/grip-vertical.svg"),
        "music" => include_bytes!("../assets/icons/music.svg"),
        "disc" => include_bytes!("../assets/icons/disc.svg"),
        "folder" => include_bytes!("../assets/icons/folder.svg"),
        "list-plus" => include_bytes!("../assets/icons/list-plus.svg"),
        "sparkles" => include_bytes!("../assets/icons/sparkles.svg"),
        "panel-left" => include_bytes!("../assets/icons/panel-left.svg"),
        "panel-right" => include_bytes!("../assets/icons/panel-right.svg"),
        "loader" => include_bytes!("../assets/icons/loader-circle.svg"),
        "thumbs-down" => include_bytes!("../assets/icons/thumbs-down.svg"),
        "thumbs-up" => include_bytes!("../assets/icons/thumbs-up.svg"),
        "minus" => include_bytes!("../assets/icons/minus.svg"),
        "pencil" => include_bytes!("../assets/icons/pencil.svg"),
        "info" => include_bytes!("../assets/icons/info.svg"),
        "triangle-alert" => include_bytes!("../assets/icons/triangle-alert.svg"),
        "file-up" => include_bytes!("../assets/icons/file-up.svg"),
        "file-down" => include_bytes!("../assets/icons/file-down.svg"),
        "cloud" => include_bytes!("../assets/icons/cloud.svg"),
        "cloud-off" => include_bytes!("../assets/icons/cloud-off.svg"),
        "cloud-upload" => include_bytes!("../assets/icons/cloud-upload.svg"),
        "square" => include_bytes!("../assets/icons/square.svg"),
        "cast" => include_bytes!("../assets/icons/cast.svg"),
        "speaker" => include_bytes!("../assets/icons/speaker.svg"),
        "laptop" => include_bytes!("../assets/icons/laptop.svg"),
        "link" => include_bytes!("../assets/icons/link.svg"),
        "ellipsis-vertical" => include_bytes!("../assets/icons/ellipsis-vertical.svg"),
        _ => include_bytes!("../assets/icons/music.svg"),
    }
}

pub(crate) fn icon(name: &str, size: f32, color: iced::Color) -> iced::Element<'static, Message> {
    use iced::widget::svg;
    let handle = icon_override(name).unwrap_or_else(|| svg::Handle::from_memory(icon_bytes(name)));
    svg(handle)
        .width(size)
        .height(size)
        .style(move |_: &iced::Theme, _| svg::Style { color: Some(color) })
        .into()
}

/// Blank 24x24 frame (no paths) backing the idle remove slot: paints
/// zero pixels in any renderer while holding the exact armed box, so
/// rows never shift on hover. A transparent-tinted x is NOT a blank:
/// iced's svg tint keeps the source alpha and replaces RGB, so
/// TRANSPARENT (rgb 0,0,0) paints a solid black x on both the wgpu and
/// tiny-skia backends.
pub(crate) const EMPTY_SLOT_SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\" fill=\"none\"></svg>";

/// App logo mark (rings + M): shown beside the sidebar wordmark. The
/// rings take the theme accent and the M the theme text color, so the
/// mark reads on light themes too (the bundled file is the Dark look:
/// red rings, white M). No style tint: that would flatten both colors
/// into one. The recolored handle is cached per color pair, so the
/// renderer rasterizes it once per theme, not per frame.
pub(crate) fn logo_mark(size: f32) -> iced::Element<'static, Message> {
    use iced::widget::svg;
    std::thread_local! {
        static LOGO: std::cell::RefCell<Option<((u32, u32), svg::Handle)>> =
            const { std::cell::RefCell::new(None) };
    }
    let t = tk();
    let key = (color_key(t.accent), color_key(t.text));
    let handle = LOGO.with(|cell| {
        let mut slot = cell.borrow_mut();
        match slot.as_ref() {
            Some((k, h)) if *k == key => h.clone(),
            _ => {
                let h = svg::Handle::from_memory(logo_svg(t.accent, t.text).into_bytes());
                *slot = Some((key, h.clone()));
                h
            }
        }
    });
    svg(handle)
        .width(size)
        .height(size)
        .style(|_: &iced::Theme, _| svg::Style { color: None })
        .into()
}

/// Packed RGBA8 (cache key).
fn color_key(c: iced::Color) -> u32 {
    u32::from_be_bytes(c.into_rgba8())
}

/// `#RRGGBB` of an iced color (alpha dropped: the logo is opaque).
fn hex6(c: iced::Color) -> String {
    let [r, g, b, _] = c.into_rgba8();
    format!("#{r:02X}{g:02X}{b:02X}")
}

/// The bundled logo with its ring red and M white swapped for the
/// given colors. Pure helper so a test pins the substitution.
pub(crate) fn logo_svg(rings: iced::Color, mark: iced::Color) -> String {
    include_str!("../assets/logo.svg")
        .replace("#FF0033", &hex6(rings))
        .replace("#FFFFFF", &hex6(mark))
}

/// Button-weight stroke (2 to 2.5) applied to verbatim Lucide bytes.
/// Pure helper so tests pin the surgery (see `button_helpers_build`).
pub(crate) fn thicken_svg(bytes: &[u8]) -> Vec<u8> {
    String::from_utf8_lossy(bytes)
        .replace("stroke-width=\"2\"", "stroke-width=\"2.5\"")
        .into_bytes()
}

/// Optical centering for the play triangle (runtime surgery, the asset
/// stays verbatim): Lucide's play spans 5-19 (geometric center 12,
/// like pause) but its centroid sits ~2.3px left (triangle mass is
/// left-heavy), so it reads as shifted left in the red circle. Shifting
/// the polygon +2 right puts the visual mass on center (centroid
/// ~11.7, within 0.3 of 12). Same fill-flip pattern as [`heart_icon`].
pub(crate) fn optical_play(bytes: Vec<u8>) -> Vec<u8> {
    String::from_utf8_lossy(&bytes)
        .replace(
            "points=\"5 3 19 12 5 21 5 3\"",
            "points=\"7 3 21 12 7 21 7 3\"",
        )
        .into_bytes()
}

/// Button icon: the verbatim Lucide glyph with a slightly heavier
/// stroke (2 to 2.5), matching the bolder button labels. Runtime
/// surgery like the heart fill-flip; thickened handles are cached
/// per name so views never reparse.
pub(crate) fn btn_icon(
    name: &str,
    size: f32,
    color: iced::Color,
) -> iced::Element<'static, Message> {
    btn_icon_alpha(name, size, color, 1.0)
}

/// The svg handle [`btn_icon`] draws: a theme's own icon, or the
/// thickened Lucide one (cached per name).
pub(crate) fn btn_icon_handle(name: &str) -> iced::widget::svg::Handle {
    use iced::widget::svg;
    static THICK_ICONS: std::sync::LazyLock<
        std::sync::Mutex<std::collections::HashMap<String, svg::Handle>>,
    > = std::sync::LazyLock::new(|| {
        std::sync::Mutex::new(std::collections::HashMap::<String, svg::Handle>::new())
    });
    // A theme's own icon is drawn as given (no stroke surgery).
    icon_override(name).unwrap_or_else(|| {
        THICK_ICONS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(name.to_owned())
            .or_insert_with_key(|key| {
                let thick = thicken_svg(icon_bytes(key));
                let bytes = if key == "play" {
                    optical_play(thick)
                } else {
                    thick
                };
                svg::Handle::from_memory(bytes)
            })
            .clone()
    })
}

/// [`btn_icon`] at `alpha` opacity. Fades go through this: the svg tint
/// keeps the source alpha (see [`EMPTY_SLOT_SVG`]), so a translucent
/// color alone never fades an icon.
pub(crate) fn btn_icon_alpha(
    name: &str,
    size: f32,
    color: iced::Color,
    alpha: f32,
) -> iced::Element<'static, Message> {
    use iced::widget::svg;
    svg(btn_icon_handle(name))
        .width(size)
        .height(size)
        .opacity(alpha.clamp(0.0, 1.0))
        .style(move |_: &iced::Theme, _| svg::Style { color: Some(color) })
        .into()
}
