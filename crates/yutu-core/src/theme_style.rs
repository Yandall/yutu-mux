//! Theme style beyond colors: shapes, font, images, layout, the
//! player bar's controls, Now Playing, the lyrics look, the blurred
//! cover and how buttons and rows react (`[shape]`, `[font]`,
//! `[images]`, `[layout]`, `[player_bar]`, `[now_playing]`, `[lyrics]`,
//! `[backdrop]`, `[controls]` in a theme file).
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

use crate::theme::Rgba;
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
    /// `.ttf` / `.otf` file names in the themes folder: one family,
    /// one file per weight (the first names the family).
    Files(Vec<String>),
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

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layout {
    pub player: PlayerPos,
    pub library: LibrarySide,
    pub density: Density,
    /// Strength of the colors glowing behind pages (0: none, 1: the
    /// app's own).
    pub glow: f32,
    /// Strength of the playing song's cover, blurred behind the whole
    /// window (0: none).
    pub cover_backdrop: f32,
    /// How solid the sidebars and the player bar are (1: nothing shows
    /// through).
    pub panel_opacity: f32,
    /// How much what shows through the sidebars is blurred, in pixels.
    pub panel_blur: f32,
    /// How solid popup menus are, and the blur of what shows through.
    pub menu_opacity: f32,
    pub menu_blur: f32,
}

/// Most a see-through part may blur what is behind it, in pixels.
pub const MAX_GLASS_BLUR: f32 = 64.0;

/// How the colors glowing behind pages run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GlowStyle {
    /// Along a line.
    #[default]
    Linear,
    /// Rings around a point.
    Radial,
    /// Around a point, like a color wheel.
    Conic,
}

/// Part of the window the glow fills.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GlowPlace {
    /// A band at the top, fading out downward.
    #[default]
    Top,
    /// A band at the bottom, fading out upward.
    Bottom,
    /// The whole window, no fade.
    Full,
}

/// Where the theme's own glow colors show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GlowPages {
    /// Home only: pages with a cover glow from it.
    #[default]
    Home,
    /// Every page.
    All,
}

/// The gradient behind pages (`[glow]`; its strength is `layout.glow`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glow {
    /// The theme's colors, in order (none: the app's own picks).
    pub colors: [Option<Rgba>; Self::MAX_COLORS],
    pub style: GlowStyle,
    /// Direction in degrees (0: left to right, 90: top to bottom;
    /// `None`: the app's own).
    pub angle: Option<f32>,
    /// Middle of a radial or conic glow, as shares of the glow's box.
    pub center: (f32, f32),
    pub place: GlowPlace,
    /// Height of a top or bottom glow, in pixels (`None`: the app's own).
    pub height: Option<f32>,
    pub pages: GlowPages,
    /// Now Playing shows these colors too, in place of the cover's.
    pub now_playing: bool,
    /// Stays while the page scrolls.
    pub fixed: bool,
}

impl Glow {
    pub const MAX_COLORS: usize = 5;
    pub const DEFAULT: Glow = Glow {
        colors: [None; Self::MAX_COLORS],
        style: GlowStyle::Linear,
        angle: None,
        center: (0.5, 0.0),
        place: GlowPlace::Top,
        height: None,
        pages: GlowPages::Home,
        now_playing: false,
        fixed: false,
    };

    /// The theme names its own colors.
    #[must_use]
    pub fn own_colors(&self) -> bool {
        self.colors[0].is_some()
    }
}

impl Default for Glow {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Read the `[glow]` section (same rules as [`parse_style`]).
pub(crate) fn parse_glow(section: Option<&Section>, warnings: &mut Vec<String>) -> Glow {
    let mut g = Glow::DEFAULT;
    for (key, v) in section.into_iter().flatten() {
        let word = text(v).map(str::to_ascii_lowercase);
        let bad = match (key.as_str(), word.as_deref()) {
            ("colors", _) => {
                let one = std::slice::from_ref(v);
                let list = v.as_array().map_or(one, Vec::as_slice);
                let colors: Vec<Rgba> = list
                    .iter()
                    .filter_map(|c| text(c).and_then(Rgba::parse))
                    .take(Glow::MAX_COLORS)
                    .collect();
                for (slot, c) in g.colors.iter_mut().zip(&colors) {
                    *slot = Some(*c);
                }
                (colors.len() < list.len() || colors.is_empty()).then_some("1 to 5 hex colors")
            }
            ("style", Some("linear")) => {
                g.style = GlowStyle::Linear;
                None
            }
            ("style", Some("radial")) => {
                g.style = GlowStyle::Radial;
                None
            }
            ("style", Some("conic")) => {
                g.style = GlowStyle::Conic;
                None
            }
            ("style", _) => Some("\"linear\", \"radial\" or \"conic\""),
            ("position", Some("top")) => {
                g.place = GlowPlace::Top;
                None
            }
            ("position", Some("bottom")) => {
                g.place = GlowPlace::Bottom;
                None
            }
            ("position", Some("full")) => {
                g.place = GlowPlace::Full;
                None
            }
            ("position", _) => Some("\"top\", \"bottom\" or \"full\""),
            ("pages", Some("home")) => {
                g.pages = GlowPages::Home;
                None
            }
            ("pages", Some("all")) => {
                g.pages = GlowPages::All;
                None
            }
            ("pages", _) => Some("\"home\" or \"all\""),
            ("angle", _) => match number(v) {
                Some(n) => {
                    g.angle = Some(n.rem_euclid(360.0));
                    None
                }
                None => Some("a number of degrees"),
            },
            ("height", _) => match number(v) {
                Some(n) => {
                    g.height = Some(n.clamp(80.0, 2000.0));
                    None
                }
                None => Some("a number of pixels"),
            },
            ("center", _) => {
                let at: Option<Vec<f32>> =
                    v.as_array().map(|a| a.iter().filter_map(number).collect());
                match at.as_deref() {
                    Some([x, y]) => {
                        g.center = (x.clamp(-0.5, 1.5), y.clamp(-0.5, 1.5));
                        None
                    }
                    None | Some(_) => Some("two numbers, like [0.5, 0.0]"),
                }
            }
            ("now_playing" | "fixed", _) => match v.as_bool() {
                Some(on) if key == "fixed" => {
                    g.fixed = on;
                    None
                }
                Some(on) => {
                    g.now_playing = on;
                    None
                }
                None => Some("true or false"),
            },
            (other, _) => {
                warnings.push(format!("unknown glow key \"{other}\" ignored"));
                None
            }
        };
        if let Some(want) = bad {
            warnings.push(format!("glow.{key} must be {want}"));
        }
    }
    g
}

impl Default for Layout {
    fn default() -> Self {
        Layout {
            player: PlayerPos::default(),
            library: LibrarySide::default(),
            density: Density::default(),
            glow: 1.0,
            cover_backdrop: 0.0,
            panel_opacity: 1.0,
            panel_blur: 0.0,
            menu_opacity: 1.0,
            menu_blur: 0.0,
        }
    }
}

/// Page and section titles.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Headings {
    /// Size over the app's own.
    pub scale: f32,
    /// Font weight (`None`: the app's own).
    pub weight: Option<u16>,
}

impl Default for Headings {
    fn default() -> Self {
        Headings {
            scale: 1.0,
            weight: None,
        }
    }
}

/// Where Now Playing's tabs sit in its two-column layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TabsPos {
    /// In the sheet's header.
    #[default]
    Top,
    /// A strip of icons under the lyrics column.
    Bottom,
}

/// The Now Playing page.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NowPlaying {
    /// Largest cover in the two-column layout, in pixels (`None`: as
    /// large as fits).
    pub cover: Option<f32>,
    /// Title, artist and album under the cover.
    pub info: bool,
    pub tabs: TabsPos,
    /// How strongly the cover's colors show behind the page.
    pub backdrop: f32,
    /// The cover sits right of the lyrics.
    pub cover_right: bool,
    /// Corner radius of the big cover (`None`: like other covers).
    pub cover_radius: Option<f32>,
}

impl NowPlaying {
    pub const DEFAULT: NowPlaying = NowPlaying {
        cover: None,
        info: true,
        tabs: TabsPos::Top,
        backdrop: 0.7,
        cover_right: false,
        cover_radius: None,
    };
    /// Beyond half of any cover: a circle.
    pub const MAX_COVER_RADIUS: f32 = 600.0;
}

impl Default for NowPlaying {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// The blurred cover behind the window, Now Playing and pages. The
/// default is the app's own soft wash of the cover's colors.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Backdrop {
    /// Blur, in pixels of a full window (`None`: the app's own wash).
    pub blur: Option<f32>,
    /// Color strength and brightness, 1 being the cover's.
    pub saturation: f32,
    pub brightness: f32,
    /// How much of the window color covers it (`None`: the app's own
    /// shade). Text keeps its contrast either way.
    pub veil: Option<f32>,
    /// Soft lights drift over it.
    pub moving: bool,
}

impl Backdrop {
    pub const DEFAULT: Backdrop = Backdrop {
        blur: None,
        saturation: 1.0,
        brightness: 1.0,
        veil: None,
        moving: true,
    };
    pub const MIN_BLUR: f32 = 20.0;
    pub const MAX_BLUR: f32 = 200.0;

    /// Whether covers go through [`Backdrop::grade`].
    #[must_use]
    pub fn grades(&self) -> bool {
        self.saturation != 1.0 || self.brightness != 1.0
    }

    /// The same picture treatment (what was drawn with one can be kept
    /// for the other).
    #[must_use]
    pub fn same_picture(&self, other: &Backdrop) -> bool {
        (self.blur, self.saturation, self.brightness)
            == (other.blur, other.saturation, other.brightness)
    }

    /// Apply saturation and brightness to RGBA pixels.
    pub fn grade(&self, rgba: &mut [u8]) {
        if !self.grades() {
            return;
        }
        for px in rgba.as_chunks_mut::<4>().0 {
            let c = [f32::from(px[0]), f32::from(px[1]), f32::from(px[2])];
            let grey = 0.213 * c[0] + 0.715 * c[1] + 0.072 * c[2];
            for (out, v) in px.iter_mut().zip(c) {
                let v = (grey + (v - grey) * self.saturation) * self.brightness;
                *out = v.round().clamp(0.0, 255.0) as u8;
            }
        }
    }
}

impl Default for Backdrop {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Fills of buttons, rows and cards, at rest, under the pointer and
/// picked. `None` is the app's own; a fully clear color is no fill.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Controls {
    /// Icon buttons and row actions under the pointer.
    pub button_hover: Option<Rgba>,
    /// The player bar's filled play button under the pointer.
    pub play_hover: Option<Rgba>,
    pub row_hover: Option<Rgba>,
    pub card: Option<Rgba>,
    pub card_hover: Option<Rgba>,
    pub nav_hover: Option<Rgba>,
    pub nav_selected: Option<Rgba>,
    pub chip: Option<Rgba>,
    pub chip_hover: Option<Rgba>,
    pub chip_selected: Option<Rgba>,
}

impl Controls {
    pub const DEFAULT: Controls = Controls {
        button_hover: None,
        play_hover: None,
        row_hover: None,
        card: None,
        card_hover: None,
        nav_hover: None,
        nav_selected: None,
        chip: None,
        chip_hover: None,
        chip_selected: None,
    };
    /// Keys whose label takes whichever color reads on the fill.
    const OWN_LABEL: [&'static str; 3] = ["nav_selected", "chip_selected", "play_hover"];

    /// The fill a theme set for a file key.
    #[must_use]
    pub fn get(mut self, key: &str) -> Option<Rgba> {
        *self.slot(key)?
    }

    fn slot(&mut self, key: &str) -> Option<&mut Option<Rgba>> {
        Some(match key {
            "button_hover" => &mut self.button_hover,
            "play_hover" => &mut self.play_hover,
            "row_hover" => &mut self.row_hover,
            "card" => &mut self.card,
            "card_hover" => &mut self.card_hover,
            "nav_hover" => &mut self.nav_hover,
            "nav_selected" => &mut self.nav_selected,
            "chip" => &mut self.chip,
            "chip_hover" => &mut self.chip_hover,
            "chip_selected" => &mut self.chip_selected,
            _ => return None,
        })
    }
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
    /// Position and length ("1:07 / 6:31").
    Time,
}

impl BarItem {
    pub const ALL: [BarItem; 16] = [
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
        BarItem::Time,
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
            BarItem::Time => "time",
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
    /// A thin line along the bar's top edge, without times.
    Edge,
    /// Short, over the center group, under the time.
    Above,
}

/// The player bar's three groups, left to right, and its seek bar.
#[derive(Debug, Clone, PartialEq)]
pub struct PlayerBar {
    pub left: Vec<BarItem>,
    pub center: Vec<BarItem>,
    pub right: Vec<BarItem>,
    pub seek: SeekPos,
    /// Play is a bare glyph like the others, not a filled circle.
    pub plain_play: bool,
    /// The song (cover, title, like) sits on a tinted card.
    pub song_card: bool,
    /// The bar floats over the page, which scrolls under it.
    pub floating: bool,
    /// How solid the bar is (`None`: like see-through side panels, else
    /// [`Self::DEFAULT_OPACITY`]).
    pub opacity: Option<f32>,
    /// How much what shows through the bar is blurred, in pixels.
    pub blur: f32,
    /// Color of the played part of the seek line (`None`: the accent).
    pub seek_color: Option<Rgba>,
    /// Thickness of the seek line, in pixels (`None`: the app's own).
    pub seek_height: Option<f32>,
    /// A round knob on the seek line (`None`: where the app has one).
    pub seek_knob: Option<bool>,
}

impl PlayerBar {
    /// Faintest a bar may get: its text sits over the page.
    pub const MIN_OPACITY: f32 = 0.2;
    pub const DEFAULT_OPACITY: f32 = 0.6;
    pub const DEFAULT_BLUR: f32 = 24.0;
    pub const MAX_SEEK_HEIGHT: f32 = 12.0;
}

impl Default for PlayerBar {
    fn default() -> Self {
        use BarItem::*;
        PlayerBar {
            left: vec![Art, Title, Like],
            center: vec![Shuffle, Prev, Play, Next, Repeat],
            right: vec![Time, Volume, Cast, MiniPlayer, Lyrics],
            seek: SeekPos::Edge,
            plain_play: false,
            song_card: false,
            floating: true,
            opacity: None,
            blur: Self::DEFAULT_BLUR,
            seek_color: None,
            seek_height: None,
            seek_knob: None,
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

/// Which side lyric lines sit on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LyricsAlign {
    Left,
    Center,
    Right,
}

impl LyricsAlign {
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            LyricsAlign::Left => "left",
            LyricsAlign::Center => "center",
            LyricsAlign::Right => "right",
        }
    }
}

/// How the Now Playing lyrics and the Lyrics page look. The current
/// line is the "active" one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LyricsLook {
    /// Size of every line, 1 being the app's own.
    pub size: f32,
    /// Current line size over the other lines' size.
    pub active_scale: f32,
    /// Font weights (100 to 900).
    pub weight: u16,
    pub active_weight: u16,
    /// Color of the other lines, and of words not sung yet (`None`:
    /// the current line's).
    pub color: Option<Rgba>,
    /// Color of the current line (`None`: the text color).
    pub active_color: Option<Rgba>,
    /// Opacity of the lines beside the current one, and of the rest.
    pub opacity: f32,
    pub far_opacity: f32,
    /// Opacity of lines already sung (`None`: same as upcoming ones).
    pub sung_opacity: Option<f32>,
    /// Opacity of the current line's words that are not sung yet.
    pub rest_opacity: f32,
    /// Space between lines, in pixels.
    pub spacing: f32,
    /// `None`: left beside the cover, centered elsewhere.
    pub align: Option<LyricsAlign>,
    /// How long a line change glides.
    pub glide_ms: f32,
    /// Blur of the line beside the current one, in pixels; further
    /// lines blur more. None while scrolled by hand.
    pub blur: f32,
}

impl LyricsLook {
    pub const DEFAULT: LyricsLook = LyricsLook {
        size: 1.0,
        active_scale: 16.5 / 14.0,
        weight: 500,
        active_weight: 700,
        color: None,
        active_color: None,
        opacity: 0.72,
        far_opacity: 0.5,
        sung_opacity: None,
        rest_opacity: 0.45,
        spacing: 40.0,
        align: None,
        glide_ms: 450.0,
        blur: 0.0,
    };
    /// Faintest a line may get: lyrics stay there to read and click.
    pub const MIN_OPACITY: f32 = 0.15;
    pub const MAX_BLUR: f32 = 6.0;
    pub const MAX_SIZE: f32 = 2.4;
}

impl Default for LyricsLook {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Read the `[lyrics]` section (same rules as [`parse_style`]).
pub(crate) fn parse_lyrics(
    section: Option<&Section>,
    warnings: &mut Vec<String>,
) -> (LyricsLook, FontChoice) {
    let mut look = LyricsLook::DEFAULT;
    let mut font = FontChoice::App;
    for (key, v) in section.into_iter().flatten() {
        if let Some(part) = key.strip_prefix("font_") {
            read_font(part, v, "lyrics.font_", &mut font, warnings);
            continue;
        }
        let mut num = |lo: f32, hi: f32| match number(v) {
            Some(n) => Some(n.clamp(lo, hi)),
            None => {
                warnings.push(format!("lyrics.{key} must be a number"));
                None
            }
        };
        let min = LyricsLook::MIN_OPACITY;
        match key.as_str() {
            "size" => look.size = num(0.5, LyricsLook::MAX_SIZE).unwrap_or(look.size),
            "active_scale" => look.active_scale = num(1.0, 1.6).unwrap_or(look.active_scale),
            "weight" => look.weight = num(100.0, 900.0).map_or(look.weight, |n| n as u16),
            "active_weight" => {
                look.active_weight = num(100.0, 900.0).map_or(look.active_weight, |n| n as u16);
            }
            "opacity" => look.opacity = num(min, 1.0).unwrap_or(look.opacity),
            "far_opacity" => look.far_opacity = num(min, 1.0).unwrap_or(look.far_opacity),
            // Sung lines may go: they come back when scrolled by hand.
            "sung_opacity" => look.sung_opacity = num(0.0, 1.0),
            "blur" => look.blur = num(0.0, LyricsLook::MAX_BLUR).unwrap_or(look.blur),
            "rest_opacity" => look.rest_opacity = num(min, 1.0).unwrap_or(look.rest_opacity),
            "spacing" => look.spacing = num(4.0, 96.0).unwrap_or(look.spacing),
            "glide_ms" => look.glide_ms = num(100.0, 2000.0).unwrap_or(look.glide_ms),
            "color" | "active_color" => match text(v).and_then(Rgba::parse) {
                // Fading is what the opacity keys are for.
                Some(c) => {
                    let c = Some(Rgba { a: 0xFF, ..c });
                    if key == "color" {
                        look.color = c;
                    } else {
                        look.active_color = c;
                    }
                }
                None => warnings.push(format!("lyrics.{key} is not a hex color")),
            },
            "align" => match text(v).map(str::to_ascii_lowercase).as_deref() {
                Some("left") => look.align = Some(LyricsAlign::Left),
                Some("center") => look.align = Some(LyricsAlign::Center),
                Some("right") => look.align = Some(LyricsAlign::Right),
                _ => warnings.push("lyrics.align must be \"left\", \"center\" or \"right\"".into()),
            },
            other => warnings.push(format!("unknown lyrics key \"{other}\" ignored")),
        }
    }
    (look, font)
}

/// Read the `[now_playing]` section (same rules as [`parse_style`]).
pub(crate) fn parse_now_playing(
    section: Option<&Section>,
    warnings: &mut Vec<String>,
) -> NowPlaying {
    let mut np = NowPlaying::DEFAULT;
    for (key, v) in section.into_iter().flatten() {
        match key.as_str() {
            "cover" => match number(v) {
                Some(n) => np.cover = Some(n.clamp(160.0, 1200.0)),
                None => warnings.push("now_playing.cover must be a number".into()),
            },
            "backdrop" => match number(v) {
                Some(n) => np.backdrop = n.clamp(0.0, 1.0),
                None => warnings.push("now_playing.backdrop must be a number from 0 to 1".into()),
            },
            "cover_radius" => match number(v) {
                Some(n) => np.cover_radius = Some(n.clamp(0.0, NowPlaying::MAX_COVER_RADIUS)),
                None => warnings.push("now_playing.cover_radius must be a number".into()),
            },
            "cover_side" => match text(v).map(str::to_ascii_lowercase).as_deref() {
                Some("left") => np.cover_right = false,
                Some("right") => np.cover_right = true,
                _ => warnings.push("now_playing.cover_side must be \"left\" or \"right\"".into()),
            },
            "info" => match v.as_bool() {
                Some(b) => np.info = b,
                None => warnings.push("now_playing.info must be true or false".into()),
            },
            "tabs" => match text(v).map(str::to_ascii_lowercase).as_deref() {
                Some("top") => np.tabs = TabsPos::Top,
                Some("bottom") => np.tabs = TabsPos::Bottom,
                _ => warnings.push("now_playing.tabs must be \"top\" or \"bottom\"".into()),
            },
            other => warnings.push(format!("unknown now_playing key \"{other}\" ignored")),
        }
    }
    np
}

/// Read the `[backdrop]` section (same rules as [`parse_style`]).
pub(crate) fn parse_backdrop(section: Option<&Section>, warnings: &mut Vec<String>) -> Backdrop {
    let mut b = Backdrop::DEFAULT;
    for (key, v) in section.into_iter().flatten() {
        if key == "moving" {
            match v.as_bool() {
                Some(on) => b.moving = on,
                None => warnings.push("backdrop.moving must be true or false".into()),
            }
            continue;
        }
        if !["blur", "saturation", "brightness", "veil"].contains(&key.as_str()) {
            warnings.push(format!("unknown backdrop key \"{key}\" ignored"));
            continue;
        }
        let Some(n) = number(v) else {
            warnings.push(format!("backdrop.{key} must be a number"));
            continue;
        };
        match key.as_str() {
            "blur" => b.blur = Some(n.clamp(Backdrop::MIN_BLUR, Backdrop::MAX_BLUR)),
            "saturation" => b.saturation = n.clamp(0.0, 3.0),
            "brightness" => b.brightness = n.clamp(0.1, 2.0),
            _ => b.veil = Some(n.clamp(0.0, 1.0)),
        }
    }
    b
}

/// Read the `[controls]` section: colors, or `"none"` for no fill. A
/// fill `text` cannot be read on, over `window`, is skipped.
pub(crate) fn parse_controls(
    section: Option<&Section>,
    text_color: Rgba,
    window: Rgba,
    warnings: &mut Vec<String>,
) -> Controls {
    let mut c = Controls::default();
    for (key, v) in section.into_iter().flatten() {
        let Some(slot) = c.slot(key) else {
            warnings.push(format!("unknown controls key \"{key}\" ignored"));
            continue;
        };
        let color = match text(v) {
            Some(w) if w.eq_ignore_ascii_case("none") => Some(Rgba { a: 0, ..window }),
            w => w.and_then(Rgba::parse),
        };
        let Some(color) = color else {
            warnings.push(format!("controls.{key} is not a hex color or \"none\""));
            continue;
        };
        let seen = window.mix(Rgba { a: 255, ..color }, f32::from(color.a) / 255.0);
        if !Controls::OWN_LABEL.contains(&key.as_str()) && text_color.contrast(seen) < 3.0 {
            warnings.push(format!(
                "controls.{key} {} ignored: text is hard to read on it",
                color.to_hex()
            ));
            continue;
        }
        *slot = Some(color);
    }
    c
}

/// One font key (`family`, or `file`: a name or a list of them) into
/// `font`. A file wins over a family.
fn read_font(key: &str, v: &Value, at: &str, font: &mut FontChoice, warnings: &mut Vec<String>) {
    let bad = || {
        format!(
            "{at}{key} ignored (a family name, or up to {MAX_FONT_FILES} .ttf/.otf file names in the themes folder)"
        )
    };
    match key {
        "family" => match text(v) {
            Some(name) if !name.is_empty() && name.len() <= 256 => {
                if *font == FontChoice::App {
                    *font = FontChoice::Family(name.to_string());
                }
            }
            _ => warnings.push(bad()),
        },
        "file" => {
            // One file, or one per weight.
            let list = v.as_array().map_or(std::slice::from_ref(v), Vec::as_slice);
            let names: Vec<String> = list
                .iter()
                .filter_map(text)
                .filter(|n| is_bare_name(n, &FONT_EXTENSIONS))
                .take(MAX_FONT_FILES)
                .map(str::to_string)
                .collect();
            if names.len() < list.len() || names.is_empty() {
                warnings.push(bad());
            }
            if !names.is_empty() {
                *font = FontChoice::Files(names);
            }
        }
        other => warnings.push(format!("unknown key \"{at}{other}\" ignored")),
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
    pub headings: Headings,
    pub now_playing: NowPlaying,
    pub lyrics: LyricsLook,
    /// Font of the lyrics only (`App`: the app's font).
    pub lyrics_font: FontChoice,
    pub backdrop: Backdrop,
    pub controls: Controls,
    pub glow: Glow,
    /// The theme sets the play button's color itself: it stays, even
    /// where it equals the accent and the accent follows the cover.
    pub own_play_button: bool,
}

/// Image types a background may be.
pub const IMAGE_EXTENSIONS: [&str; 4] = ["png", "jpg", "jpeg", "webp"];
/// Font types a font file may be.
pub const FONT_EXTENSIONS: [&str; 2] = ["ttf", "otf"];
/// Most font files (weights) one theme loads.
pub const MAX_FONT_FILES: usize = 4;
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
        match key.as_str() {
            "heading_size" => match number(v) {
                Some(n) => style.headings.scale = n.clamp(0.8, 1.8),
                None => warnings.push("font.heading_size must be a number".into()),
            },
            "heading_weight" => match number(v) {
                Some(n) => style.headings.weight = Some(n.clamp(100.0, 900.0) as u16),
                None => warnings.push("font.heading_weight must be a number".into()),
            },
            _ => read_font(key, v, "font.", &mut style.font, warnings),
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
        let strength = match key.as_str() {
            "glow" => Some((&mut style.layout.glow, 0.0, 1.5)),
            "cover_backdrop" => Some((&mut style.layout.cover_backdrop, 0.0, 1.0)),
            "panel_opacity" => Some((&mut style.layout.panel_opacity, 0.0, 1.0)),
            "panel_blur" => Some((&mut style.layout.panel_blur, 0.0, MAX_GLASS_BLUR)),
            // Menus sit over other text.
            "menu_opacity" => Some((&mut style.layout.menu_opacity, 0.4, 1.0)),
            "menu_blur" => Some((&mut style.layout.menu_blur, 0.0, MAX_GLASS_BLUR)),
            _ => None,
        };
        if let Some((slot, lo, hi)) = strength {
            match number(v) {
                Some(n) => *slot = n.clamp(lo, hi),
                None => warnings.push(format!("layout.{key} must be a number from {lo} to {hi}")),
            }
            continue;
        }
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
            None => SeekPos::Edge,
            Some(Some(w)) if w == "center" => SeekPos::Center,
            Some(Some(w)) if w == "top" => SeekPos::Top,
            Some(Some(w)) if w == "edge" => SeekPos::Edge,
            Some(Some(w)) if w == "above" => SeekPos::Above,
            Some(_) => {
                warnings.push(
                    "player_bar.seek must be \"center\", \"top\", \"edge\" or \"above\"".into(),
                );
                SeekPos::Edge
            }
        };
        let mut word = |key: &str, on: &str, off: &str| match bar.get(key).map(text) {
            None => false,
            Some(Some(w)) if w.eq_ignore_ascii_case(on) => true,
            Some(Some(w)) if w.eq_ignore_ascii_case(off) => false,
            Some(_) => {
                warnings.push(format!("player_bar.{key} must be \"{off}\" or \"{on}\""));
                false
            }
        };
        let plain_play = word("play", "plain", "filled");
        let song_card = word("song", "card", "plain");
        let mut flag = |key: &str| {
            let on = bar.get(key)?.as_bool();
            if on.is_none() {
                warnings.push(format!("player_bar.{key} must be true or false"));
            }
            on
        };
        let floating = flag("floating").unwrap_or(true);
        let seek_knob = flag("seek_knob");
        let mut amount = |key: &str, lo: f32, hi: f32| {
            let n = number(bar.get(key)?);
            if n.is_none() {
                warnings.push(format!("player_bar.{key} must be a number"));
            }
            n.map(|n| n.clamp(lo, hi))
        };
        let opacity = amount("opacity", PlayerBar::MIN_OPACITY, 1.0);
        let seek_height = amount("seek_height", 1.0, PlayerBar::MAX_SEEK_HEIGHT);
        let blur = amount("blur", 0.0, MAX_GLASS_BLUR).unwrap_or(PlayerBar::DEFAULT_BLUR);
        let seek_color = bar.get("seek_color").and_then(|v| {
            let c = text(v).and_then(Rgba::parse);
            if c.is_none() {
                warnings.push("player_bar.seek_color is not a hex color".into());
            }
            c
        });
        const KEYS: [&str; 12] = [
            "left",
            "center",
            "right",
            "seek",
            "play",
            "song",
            "floating",
            "opacity",
            "blur",
            "seek_height",
            "seek_knob",
            "seek_color",
        ];
        for key in bar.keys() {
            if !KEYS.contains(&key.as_str()) {
                warnings.push(format!("unknown player_bar key \"{key}\" ignored"));
            }
        }
        let default = PlayerBar::default();
        // Groups left out keep their default controls, minus any the
        // theme moved elsewhere.
        let rest = |own: Option<Vec<BarItem>>, def: Vec<BarItem>| {
            own.unwrap_or_else(|| {
                def.into_iter()
                    .filter(|i| !seen.contains(i))
                    // Every other seek line shows the time itself.
                    .filter(|i| *i != BarItem::Time || seek == SeekPos::Edge)
                    .collect()
            })
        };
        style.player_bar = PlayerBar {
            left: rest(left, default.left),
            center: rest(center, default.center),
            right: rest(right, default.right),
            seek,
            plain_play,
            song_card,
            floating,
            opacity,
            blur,
            seek_color,
            seek_height,
            seek_knob,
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
        assert_eq!(s.font, FontChoice::Files(vec!["Fira.otf".into()]));
        let f = section(r#"{"file": ["A.ttf", "../B.ttf", "C.otf"]}"#);
        let mut fw = Vec::new();
        let s = parse_style(None, Some(&f), None, None, None, &mut fw);
        assert_eq!(
            s.font,
            FontChoice::Files(vec!["A.ttf".into(), "C.otf".into()])
        );
        assert_eq!(fw.len(), 1);
        let f = section(r#"{"file": "../Fira.otf"}"#);
        let before = w.len();
        assert_eq!(
            parse_style(None, Some(&f), None, None, None, &mut w).font,
            FontChoice::App
        );
        assert_eq!(w.len(), before + 1);
    }

    #[test]
    fn lyrics_clamp_and_warn() {
        let mut w = Vec::new();
        assert_eq!(
            parse_lyrics(None, &mut w),
            (LyricsLook::DEFAULT, FontChoice::App)
        );
        let l = section(
            r##"{"size": 9, "sung_opacity": 0, "align": "Right", "color": "#FFFFFF33",
                "font_file": "L.otf", "weight": 600, "spacing": "x", "wobble": 1, "blur": 40, "active_color": "red"}"##,
        );
        let (look, font) = parse_lyrics(Some(&l), &mut w);
        assert_eq!(font, FontChoice::Files(vec!["L.otf".into()]));
        assert_eq!((look.size, look.weight), (LyricsLook::MAX_SIZE, 600));
        assert_eq!(look.sung_opacity, Some(0.0));
        assert_eq!(look.blur, LyricsLook::MAX_BLUR);
        assert_eq!(look.align, Some(LyricsAlign::Right));
        assert_eq!(look.color, Some(Rgba::WHITE));
        assert_eq!(look.active_color, None);
        assert_eq!(look.spacing, LyricsLook::DEFAULT.spacing);
        assert_eq!(w.len(), 3, "{w:?}");
    }

    #[test]
    fn headings_glow_and_now_playing() {
        let mut w = Vec::new();
        let f = section(r#"{"heading_size": 9, "heading_weight": 700}"#);
        let l = section(r#"{"glow": 0.2, "cover_backdrop": 0.6, "panel_opacity": 7}"#);
        let s = parse_style(None, Some(&f), None, Some(&l), None, &mut w);
        assert_eq!((s.headings.scale, s.headings.weight), (1.8, Some(700)));
        assert_eq!((s.layout.glow, s.font), (0.2, FontChoice::App));
        assert_eq!(
            (s.layout.cover_backdrop, s.layout.panel_opacity),
            (0.6, 1.0)
        );
        let n = section(r#"{"cover": 10, "info": false, "tabs": "Bottom", "backdrop": 0.3}"#);
        let np = parse_now_playing(Some(&n), &mut w);
        assert_eq!((np.cover, np.backdrop, np.info), (Some(160.0), 0.3, false));
        assert_eq!(np.tabs, TabsPos::Bottom);
        assert!(w.is_empty(), "{w:?}");
        let n = section(r#"{"cover": "x", "info": 1, "tabs": "left", "wobble": 1}"#);
        assert_eq!(parse_now_playing(Some(&n), &mut w), NowPlaying::DEFAULT);
        assert_eq!(w.len(), 4, "{w:?}");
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
                density: Density::Compact,
                glow: 1.0,
                cover_backdrop: 0.0,
                panel_opacity: 1.0,
                ..Layout::default()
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
        assert_eq!(s.player_bar.right, vec![Time, Cast, MiniPlayer, Lyrics]);
        // The other seek lines show the time beside them.
        let b = section(r#"{"seek": "top"}"#);
        let s = parse_style(None, None, None, None, Some(&b), &mut w);
        assert!(!s.player_bar.has(Time));
        assert_eq!(s.player_bar.seek, SeekPos::Top);
        assert_eq!(s.player_bar.center, PlayerBar::default().center);
        let b = section(r#"{"seek": "edge", "play": "Plain", "song": "card", "left": ["time"]}"#);
        let s = parse_style(None, None, None, None, Some(&b), &mut w);
        assert_eq!(s.player_bar.seek, SeekPos::Edge);
        assert!(s.player_bar.plain_play && s.player_bar.song_card);
        assert_eq!(s.player_bar.left, vec![Time]);
        let b = section(r#"{"play": "loud"}"#);
        let before = w.len();
        let s = parse_style(None, None, None, None, Some(&b), &mut w);
        assert!(!s.player_bar.plain_play);
        assert_eq!(w.len(), before + 1);
        // Play cannot be dropped.
        let b = section(r#"{"center": ["prev", "next"]}"#);
        let s = parse_style(None, None, None, None, Some(&b), &mut w);
        assert_eq!(s.player_bar.center, vec![Prev, Play, Next]);
        for item in BarItem::ALL {
            assert_eq!(BarItem::from_key(item.key()), Some(item));
        }
    }

    #[test]
    fn backdrop_and_controls() {
        let mut w = Vec::new();
        let b = parse_backdrop(
            Some(&section(
                r#"{"blur": 5, "saturation": 2, "brightness": 0.5, "veil": 0, "moving": false}"#,
            )),
            &mut w,
        );
        assert_eq!(b.blur, Some(Backdrop::MIN_BLUR));
        assert_eq!((b.veil, b.moving), (Some(0.0), false));
        assert!(!b.same_picture(&Backdrop::DEFAULT));
        // Grey stays grey and halves; a color moves away from grey.
        let mut px = [100, 100, 100, 255, 120, 100, 100, 255];
        b.grade(&mut px);
        assert_eq!(px[..4], [50, 50, 50, 255]);
        assert!(px[4] > 60 && px[5] < 50 && px[7] == 255);

        let (text, window) = (Rgba::WHITE, Rgba::BLACK);
        let c = parse_controls(
            Some(&section(
                r##"{"button_hover": "none", "row_hover": "#FFFFFF1A", "card_hover": "#FFFFFF",
                    "nav_selected": "#FFFFFF"}"##,
            )),
            text,
            window,
            &mut w,
        );
        assert_eq!(c.button_hover.map(|c| c.a), Some(0));
        assert_eq!(c.row_hover, Rgba::parse("#FFFFFF1A"));
        assert_eq!(c.nav_selected, Some(Rgba::WHITE), "its label turns dark");
        // White text on a white card: left out, with a word about it.
        assert_eq!(c.card_hover, None);
        assert_eq!(w.len(), 1, "{w:?}");
        assert!(w[0].contains("card_hover"));
    }

    #[test]
    fn floating_bar_and_seek_line() {
        let mut w = Vec::new();
        let bar = section(
            r#"{"floating": true, "opacity": 0.0, "seek": "above", "seek_height": 40, "seek_knob": false}"#,
        );
        let b = parse_style(None, None, None, None, Some(&bar), &mut w).player_bar;
        assert!(w.is_empty(), "{w:?}");
        assert!(b.floating);
        assert_eq!(b.opacity, Some(PlayerBar::MIN_OPACITY));
        assert_eq!(b.seek, SeekPos::Above);
        assert_eq!(b.seek_height, Some(PlayerBar::MAX_SEEK_HEIGHT));
        assert_eq!(b.seek_knob, Some(false));
        assert_eq!(b.blur, PlayerBar::DEFAULT_BLUR);
        let bar = section(r##"{"floating": false, "blur": 900, "seek_color": "#FFFFFF"}"##);
        let b = parse_style(None, None, None, None, Some(&bar), &mut w).player_bar;
        assert!(!b.floating);
        assert_eq!(b.blur, MAX_GLASS_BLUR);
        assert_eq!(b.seek_color, Some(Rgba::WHITE));
        let bar = section(r#"{"seek_color": "loud"}"#);
        let b = parse_style(None, None, None, None, Some(&bar), &mut w).player_bar;
        assert_eq!((b.seek_color, w.len()), (None, 1));
    }

    #[test]
    fn glow_colors_shape_and_place() {
        let mut w = Vec::new();
        assert_eq!(parse_glow(None, &mut w), Glow::DEFAULT);
        let g = section(
            r##"{"colors": ["#FF0000", "#00FF00"], "style": "Radial", "center": [0.2, 9],
                "angle": -90, "position": "bottom", "height": 9000, "pages": "all",
                "now_playing": true, "fixed": true}"##,
        );
        let g = parse_glow(Some(&g), &mut w);
        assert!(w.is_empty(), "{w:?}");
        assert!(g.own_colors());
        assert_eq!(g.colors[1], Some(Rgba::rgb(0, 255, 0)));
        assert_eq!((g.style, g.place), (GlowStyle::Radial, GlowPlace::Bottom));
        assert_eq!((g.center, g.angle), ((0.2, 1.5), Some(270.0)));
        assert_eq!((g.height, g.pages), (Some(2000.0), GlowPages::All));
        assert!(g.now_playing && g.fixed);
        let g = section(
            r##"{"colors": "red", "style": "wavy", "center": 1, "fixed": "yes", "wobble": 1}"##,
        );
        assert_eq!(parse_glow(Some(&g), &mut w), Glow::DEFAULT);
        assert_eq!(w.len(), 5, "{w:?}");
    }
}
