//! Theme style beyond colors: shapes, font, images, layout and the
//! player bar's controls (`[shape]`, `[font]`, `[images]`, `[layout]`,
//! `[player_bar]` in a theme file).
//!
//! Rules:
//! - Every section and key is optional; [`ThemeStyle::default`] is
//!   the app's own look, so a theme without them is unchanged.
//! - Values are clamped and bad ones are skipped with a warning (the
//!   theme still loads), like colors.
//! - Files (background image, font, icon folder) are bare names in the
//!   themes folder, never paths: a theme file must not point the app
//!   anywhere else.
//! - The player bar only places controls the app already has
//!   ([`BarItem`]); a theme cannot add new behavior.

use std::collections::BTreeMap;

use serde_json::Value;

/// One section as read from the file (any value type, checked here).
pub(crate) type Section = BTreeMap<String, Value>;

/// Corner radii and outlines, in pixels at 1x.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shape {
    /// Round buttons (20 turns a 40px button into a circle).
    pub button: f32,
    /// Cards, art placeholders, the player bar.
    pub card: f32,
    /// Side panels and floating panels.
    pub panel: f32,
    /// Text fields, the search pill, dropdowns.
    pub field: f32,
    /// Album art and song thumbnails.
    pub art: f32,
    /// Context menus and popups.
    pub menu: f32,
    /// Outline width around panels, cards and the player bar (0: none).
    pub border: f32,
    /// Drop shadows under floating panels and menus.
    pub shadows: bool,
}

impl Shape {
    pub const DEFAULT: Shape = Shape {
        button: 20.0,
        card: 8.0,
        panel: 12.0,
        field: 20.0,
        art: 0.0,
        menu: 8.0,
        border: 0.0,
        shadows: true,
    };
    /// Largest radius accepted (beyond it shapes just turn round).
    pub const MAX_RADIUS: f32 = 32.0;
    pub const MAX_BORDER: f32 = 4.0;
}

impl Default for Shape {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// The theme's font: an installed family or a font file in the
/// themes folder (applies at the next launch, like the Font setting).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum FontChoice {
    /// The user's own Font setting.
    #[default]
    App,
    /// An installed family by name.
    Family(String),
    /// A `.ttf` / `.otf` file name in the themes folder.
    File(String),
}

/// Pictures from the themes folder.
#[derive(Debug, Clone, PartialEq)]
pub struct Images {
    /// Window background (`.png`, `.jpg`, `.webp`), cropped to fill.
    pub background: Option<String>,
    /// How much of the window color covers the picture (0 to 1), so
    /// text stays readable over it.
    pub background_dim: f32,
    /// A folder of `.svg` icons named like the app's (`play.svg`, ...)
    /// replacing those it holds.
    pub icons: Option<String>,
}

impl Default for Images {
    fn default() -> Self {
        Images {
            background: None,
            // Enough veil for text to read over a busy picture.
            background_dim: 0.4,
            icons: None,
        }
    }
}

/// Where the player bar sits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlayerPos {
    #[default]
    Bottom,
    Top,
}

/// Which side the library panel takes (the queue takes the other).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LibrarySide {
    #[default]
    Left,
    Right,
}

/// Spacing around the window's main parts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Density {
    /// No gaps or window padding: panels meet edge to edge.
    Flush,
    Compact,
    #[default]
    Normal,
    Roomy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Layout {
    pub player: PlayerPos,
    pub library: LibrarySide,
    pub density: Density,
}

/// A control the player bar can hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BarItem {
    /// The song's cover.
    Art,
    /// Title and artist.
    Title,
    Like,
    Shuffle,
    Prev,
    Play,
    Next,
    Repeat,
    /// Stop playback.
    Stop,
    /// Mute button and volume slider.
    Volume,
    /// Cast to a network speaker (speaker picker).
    Cast,
    /// Open the mini player.
    MiniPlayer,
    /// Now Playing (lyrics) drawer.
    Lyrics,
    /// Show or hide the queue panel.
    Queue,
    /// Song radio from the playing song.
    Radio,
}

impl BarItem {
    pub const ALL: [BarItem; 15] = [
        BarItem::Art,
        BarItem::Title,
        BarItem::Like,
        BarItem::Shuffle,
        BarItem::Prev,
        BarItem::Play,
        BarItem::Next,
        BarItem::Repeat,
        BarItem::Stop,
        BarItem::Volume,
        BarItem::Cast,
        BarItem::MiniPlayer,
        BarItem::Lyrics,
        BarItem::Queue,
        BarItem::Radio,
    ];

    /// The name a theme file uses.
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            BarItem::Art => "art",
            BarItem::Title => "title",
            BarItem::Like => "like",
            BarItem::Shuffle => "shuffle",
            BarItem::Prev => "prev",
            BarItem::Play => "play",
            BarItem::Next => "next",
            BarItem::Repeat => "repeat",
            BarItem::Stop => "stop",
            BarItem::Volume => "volume",
            BarItem::Cast => "cast",
            BarItem::MiniPlayer => "mini_player",
            BarItem::Lyrics => "lyrics",
            BarItem::Queue => "queue",
            BarItem::Radio => "radio",
        }
    }

    #[must_use]
    pub fn from_key(key: &str) -> Option<BarItem> {
        let key = key.trim().to_ascii_lowercase().replace('-', "_");
        let key = match key.as_str() {
            "previous" => "prev",
            "play_pause" | "pause" => "play",
            "mini" | "miniplayer" => "mini_player",
            "now_playing" => "lyrics",
            "heart" => "like",
            other => other,
        };
        Self::ALL.into_iter().find(|i| i.key() == key)
    }
}

/// Where the player bar's seek bar sits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SeekPos {
    /// Under the center group (times on both sides).
    #[default]
    Center,
    /// Across the bar's whole width, above the groups.
    Top,
}

/// The player bar's three groups, left to right, and its seek bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerBar {
    pub left: Vec<BarItem>,
    pub center: Vec<BarItem>,
    pub right: Vec<BarItem>,
    pub seek: SeekPos,
}

impl Default for PlayerBar {
    fn default() -> Self {
        use BarItem::*;
        PlayerBar {
            left: vec![Art, Title, Like],
            center: vec![Shuffle, Prev, Play, Next, Repeat],
            right: vec![Volume, Cast, MiniPlayer, Lyrics],
            seek: SeekPos::Center,
        }
    }
}

impl PlayerBar {
    /// Every item, left to right.
    pub fn items(&self) -> impl Iterator<Item = BarItem> + '_ {
        self.left
            .iter()
            .chain(&self.center)
            .chain(&self.right)
            .copied()
    }

    #[must_use]
    pub fn has(&self, item: BarItem) -> bool {
        self.items().any(|i| i == item)
    }
}

/// Everything a theme sets besides colors.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ThemeStyle {
    pub shape: Shape,
    pub font: FontChoice,
    pub images: Images,
    pub layout: Layout,
    pub player_bar: PlayerBar,
}

/// Image types a background may be.
pub const IMAGE_EXTENSIONS: [&str; 4] = ["png", "jpg", "jpeg", "webp"];
/// Font types a font file may be.
pub const FONT_EXTENSIONS: [&str; 2] = ["ttf", "otf"];
/// Largest background picture read.
pub const MAX_IMAGE_BYTES: u64 = 16 * 1024 * 1024;
/// Largest font file read.
pub const MAX_FONT_BYTES: u64 = 8 * 1024 * 1024;
/// Largest icon file read, and most icons read from one folder.
pub const MAX_ICON_BYTES: u64 = 256 * 1024;
pub const MAX_ICON_FILES: usize = 256;

/// A bare file or folder name (no separators, no `..`, not hidden),
/// optionally with one of `exts` (case-insensitive).
#[must_use]
pub fn is_bare_name(s: &str, exts: &[&str]) -> bool {
    let ok_name = !s.is_empty()
        && !s.starts_with('.')
        && !s.contains(['/', '\\', ':', '\0'])
        && s.len() <= 255;
    if !ok_name {
        return false;
    }
    if exts.is_empty() {
        return true;
    }
    s.rsplit_once('.').is_some_and(|(stem, ext)| {
        !stem.is_empty() && exts.iter().any(|e| e.eq_ignore_ascii_case(ext))
    })
}

fn number(v: &Value) -> Option<f32> {
    v.as_f64().map(|n| n as f32).filter(|n| n.is_finite())
}

fn text(v: &Value) -> Option<&str> {
    v.as_str().map(str::trim)
}

/// Read the optional sections into a style, warning about anything
/// skipped. `None` sections keep the defaults.
pub(crate) fn parse_style(
    shape: Option<&Section>,
    font: Option<&Section>,
    images: Option<&Section>,
    layout: Option<&Section>,
    player_bar: Option<&Section>,
    warnings: &mut Vec<String>,
) -> ThemeStyle {
    let mut style = ThemeStyle::default();
    for (key, v) in shape.into_iter().flatten() {
        let slot = match key.as_str() {
            "button" => &mut style.shape.button,
            "card" => &mut style.shape.card,
            "panel" => &mut style.shape.panel,
            "field" => &mut style.shape.field,
            "art" => &mut style.shape.art,
            "menu" => &mut style.shape.menu,
            "border" => &mut style.shape.border,
            "shadows" => {
                match v.as_bool() {
                    Some(b) => style.shape.shadows = b,
                    None => warnings.push("shape.shadows must be true or false".into()),
                }
                continue;
            }
            "radius" => {
                // One radius for everything (buttons keep their circle
                // until it is smaller).
                match number(v) {
                    Some(r) => {
                        let r = r.clamp(0.0, Shape::MAX_RADIUS);
                        let s = &mut style.shape;
                        (s.card, s.panel, s.art, s.menu) = (r, r, r, r);
                        s.field = r.min(Shape::DEFAULT.field);
                        s.button = r.min(Shape::DEFAULT.button);
                    }
                    None => warnings.push("shape.radius must be a number".into()),
                }
                continue;
            }
            other => {
                warnings.push(format!("unknown shape key \"{other}\" ignored"));
                continue;
            }
        };
        match number(v) {
            Some(n) => {
                let max = if key == "border" {
                    Shape::MAX_BORDER
                } else {
                    Shape::MAX_RADIUS
                };
                *slot = n.clamp(0.0, max);
            }
            None => warnings.push(format!("shape.{key} must be a number")),
        }
    }
    for (key, v) in font.into_iter().flatten() {
        match (key.as_str(), text(v)) {
            ("family", Some(name)) if !name.is_empty() && name.len() <= 256 => {
                if style.font == FontChoice::App {
                    style.font = FontChoice::Family(name.to_string());
                }
            }
            ("file", Some(name)) if is_bare_name(name, &FONT_EXTENSIONS) => {
                // A file wins over a family (the family is the fallback
                // name when the file is missing).
                style.font = FontChoice::File(name.to_string());
            }
            ("family" | "file", _) => warnings.push(format!(
                "font.{key} ignored (a family name, or a .ttf/.otf file name in the themes folder)"
            )),
            (other, _) => warnings.push(format!("unknown font key \"{other}\" ignored")),
        }
    }
    for (key, v) in images.into_iter().flatten() {
        match (key.as_str(), text(v)) {
            ("background", Some(name)) if is_bare_name(name, &IMAGE_EXTENSIONS) => {
                style.images.background = Some(name.to_string());
            }
            ("icons", Some(name)) if is_bare_name(name, &[]) && !name.contains('.') => {
                style.images.icons = Some(name.to_string());
            }
            ("background_dim", _) => match number(v) {
                Some(n) => style.images.background_dim = n.clamp(0.0, 1.0),
                None => warnings.push("images.background_dim must be a number from 0 to 1".into()),
            },
            ("background", _) => warnings.push(
                "images.background ignored (a .png/.jpg/.webp file name in the themes folder)"
                    .into(),
            ),
            ("icons", _) => {
                warnings.push("images.icons ignored (a folder name in the themes folder)".into())
            }
            (other, _) => warnings.push(format!("unknown images key \"{other}\" ignored")),
        }
    }
    for (key, v) in layout.into_iter().flatten() {
        let word = text(v).map(str::to_ascii_lowercase);
        match (key.as_str(), word.as_deref()) {
            ("player", Some("bottom")) => style.layout.player = PlayerPos::Bottom,
            ("player", Some("top")) => style.layout.player = PlayerPos::Top,
            ("library", Some("left")) => style.layout.library = LibrarySide::Left,
            ("library", Some("right")) => style.layout.library = LibrarySide::Right,
            ("density", Some("flush")) => style.layout.density = Density::Flush,
            ("density", Some("compact")) => style.layout.density = Density::Compact,
            ("density", Some("normal")) => style.layout.density = Density::Normal,
            ("density", Some("roomy")) => style.layout.density = Density::Roomy,
            ("player", _) => warnings.push("layout.player must be \"bottom\" or \"top\"".into()),
            ("library", _) => warnings.push("layout.library must be \"left\" or \"right\"".into()),
            ("density", _) => warnings.push(
                "layout.density must be \"flush\", \"compact\", \"normal\" or \"roomy\"".into(),
            ),
            (other, _) => warnings.push(format!("unknown layout key \"{other}\" ignored")),
        }
    }
    if let Some(bar) = player_bar {
        let mut seen = Vec::new();
        let mut group = |key: &str, warnings: &mut Vec<String>| -> Option<Vec<BarItem>> {
            let v = bar.get(key)?;
            let Some(list) = v.as_array() else {
                warnings.push(format!("player_bar.{key} must be a list of controls"));
                return None;
            };
            let mut out = Vec::new();
            for entry in list {
                match text(entry).and_then(BarItem::from_key) {
                    Some(item) if seen.contains(&item) => {
                        warnings.push(format!("player_bar: \"{}\" listed twice", item.key()));
                    }
                    Some(item) => {
                        seen.push(item);
                        out.push(item);
                    }
                    None => warnings.push(format!(
                        "player_bar: unknown control {entry} ignored (see docs/THEMES.md)"
                    )),
                }
            }
            Some(out)
        };
        let left = group("left", warnings);
        let center = group("center", warnings);
        let right = group("right", warnings);
        let seek = match bar
            .get("seek")
            .map(|v| text(v).map(str::to_ascii_lowercase))
        {
            None => SeekPos::Center,
            Some(Some(w)) if w == "center" => SeekPos::Center,
            Some(Some(w)) if w == "top" => SeekPos::Top,
            Some(_) => {
                warnings.push("player_bar.seek must be \"center\" or \"top\"".into());
                SeekPos::Center
            }
        };
        for key in bar.keys() {
            if !["left", "center", "right", "seek"].contains(&key.as_str()) {
                warnings.push(format!("unknown player_bar key \"{key}\" ignored"));
            }
        }
        let default = PlayerBar::default();
        // Groups left out keep their default controls, minus any the
        // theme moved elsewhere.
        let rest = |own: Option<Vec<BarItem>>, def: Vec<BarItem>| {
            own.unwrap_or_else(|| def.into_iter().filter(|i| !seen.contains(i)).collect())
        };
        style.player_bar = PlayerBar {
            left: rest(left, default.left),
            center: rest(center, default.center),
            right: rest(right, default.right),
            seek,
        };
        // Play/pause always stays reachable on the bar.
        if !style.player_bar.has(BarItem::Play) {
            warnings.push("player_bar: \"play\" is required, added to the center".into());
            let c = &mut style.player_bar.center;
            c.insert(c.len() / 2, BarItem::Play);
        }
    }
    style
}

#[cfg(test)]
mod tests {
    use super::*;

    fn section(json: &str) -> Section {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn nothing_set_is_the_app_look() {
        let mut w = Vec::new();
        let s = parse_style(None, None, None, None, None, &mut w);
        assert_eq!(s, ThemeStyle::default());
        assert!(w.is_empty());
        assert_eq!(s.shape, Shape::DEFAULT);
    }

    #[test]
    fn shape_clamps_and_warns() {
        let mut w = Vec::new();
        let sh = section(
            r#"{"card": 99, "art": 6, "border": -2, "panel": "x", "shadows": false, "wobble": 1}"#,
        );
        let s = parse_style(Some(&sh), None, None, None, None, &mut w);
        assert_eq!(s.shape.card, Shape::MAX_RADIUS);
        assert_eq!(s.shape.art, 6.0);
        assert_eq!(s.shape.border, 0.0);
        assert_eq!(s.shape.panel, Shape::DEFAULT.panel);
        assert!(!s.shape.shadows);
        assert_eq!(w.len(), 2, "{w:?}");
        // One radius for all: square theme, buttons and fields too.
        let s = parse_style(
            Some(&section(r#"{"radius": 0}"#)),
            None,
            None,
            None,
            None,
            &mut w,
        );
        assert_eq!(
            (s.shape.button, s.shape.card, s.shape.field),
            (0.0, 0.0, 0.0)
        );
        let s = parse_style(
            Some(&section(r#"{"radius": 30}"#)),
            None,
            None,
            None,
            None,
            &mut w,
        );
        assert_eq!((s.shape.button, s.shape.card), (20.0, 30.0));
    }

    #[test]
    fn files_must_be_bare_names() {
        let mut w = Vec::new();
        let ok = section(r#"{"background": "bg.JPG", "icons": "pixel", "background_dim": 3}"#);
        let s = parse_style(None, None, Some(&ok), None, None, &mut w);
        assert_eq!(s.images.background.as_deref(), Some("bg.JPG"));
        assert_eq!(s.images.icons.as_deref(), Some("pixel"));
        assert_eq!(s.images.background_dim, 1.0);
        assert!(w.is_empty(), "{w:?}");
        for bad in [
            "../bg.png",
            "/etc/bg.png",
            "C:\\bg.png",
            ".bg.png",
            "bg.gif",
            "bg",
        ] {
            let sec = section(&format!(r#"{{"background": {}}}"#, serde_json::json!(bad)));
            let s = parse_style(None, None, Some(&sec), None, None, &mut w);
            assert_eq!(s.images.background, None, "{bad}");
        }
        for bad in ["../x", "a/b", ".hidden"] {
            let sec = section(&format!(r#"{{"icons": {}}}"#, serde_json::json!(bad)));
            assert_eq!(
                parse_style(None, None, Some(&sec), None, None, &mut w)
                    .images
                    .icons,
                None
            );
        }
        let f = section(r#"{"family": "Fira Sans", "file": "Fira.otf"}"#);
        let s = parse_style(None, Some(&f), None, None, None, &mut w);
        assert_eq!(s.font, FontChoice::File("Fira.otf".into()));
        let f = section(r#"{"file": "../Fira.otf"}"#);
        let before = w.len();
        assert_eq!(
            parse_style(None, Some(&f), None, None, None, &mut w).font,
            FontChoice::App
        );
        assert_eq!(w.len(), before + 1);
    }

    #[test]
    fn layout_words() {
        let mut w = Vec::new();
        let l = section(r#"{"player": "Top", "library": "right", "density": "compact"}"#);
        let s = parse_style(None, None, None, Some(&l), None, &mut w);
        assert_eq!(
            s.layout,
            Layout {
                player: PlayerPos::Top,
                library: LibrarySide::Right,
                density: Density::Compact
            }
        );
        let l = section(r#"{"density": "flush"}"#);
        assert_eq!(
            parse_style(None, None, None, Some(&l), None, &mut w)
                .layout
                .density,
            Density::Flush
        );
        let l = section(r#"{"player": "left"}"#);
        assert_eq!(
            parse_style(None, None, None, Some(&l), None, &mut w).layout,
            Layout::default()
        );
        assert_eq!(w.len(), 1);
    }

    #[test]
    fn player_bar_places_known_controls_once() {
        let mut w = Vec::new();
        let b = section(
            r#"{"left": ["art", "title"], "right": ["like", "queue", "Mini-Player", "warp", "art"]}"#,
        );
        let s = parse_style(None, None, None, None, Some(&b), &mut w);
        use BarItem::*;
        assert_eq!(s.player_bar.left, vec![Art, Title]);
        // Center untouched: the default transport.
        assert_eq!(s.player_bar.center, vec![Shuffle, Prev, Play, Next, Repeat]);
        assert_eq!(s.player_bar.right, vec![Like, Queue, MiniPlayer]);
        assert_eq!(w.len(), 2, "unknown + twice: {w:?}");
        // A group left out drops controls moved elsewhere.
        let b = section(r#"{"left": ["volume"]}"#);
        let s = parse_style(None, None, None, None, Some(&b), &mut w);
        assert_eq!(s.player_bar.right, vec![Cast, MiniPlayer, Lyrics]);
        let b = section(r#"{"seek": "top"}"#);
        let s = parse_style(None, None, None, None, Some(&b), &mut w);
        assert_eq!(s.player_bar.seek, SeekPos::Top);
        assert_eq!(s.player_bar.center, PlayerBar::default().center);
        // Play cannot be dropped.
        let b = section(r#"{"center": ["prev", "next"]}"#);
        let s = parse_style(None, None, None, None, Some(&b), &mut w);
        assert_eq!(s.player_bar.center, vec![Prev, Play, Next]);
        for item in BarItem::ALL {
            assert_eq!(BarItem::from_key(item.key()), Some(item));
        }
    }
}
