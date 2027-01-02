//! Better Lyrics themes (github.com/better-lyrics/themes) as yutu-mux
//! themes.
//!
//! Their themes are stylesheets for the YouTube Music web page, so an
//! import is a conversion, like a Winamp skin's: the parts with a
//! counterpart here (page colors, corner radii, font, background
//! picture, player bar, Now Playing, and the lyrics' size, weight,
//! colors, opacity, blur, side and glide) become an editable theme
//! file. Shaders, glow and per-letter animations have none and are left
//! out. What a stylesheet leaves alone is YouTube Music's own look, so
//! the file starts from that: its player bar arrangement, its big bold
//! section titles, no song text under the Now Playing cover.
//!
//! Rules:
//! - [`convert`] only reads text. Requests happen in the `http` half:
//!   the store list, one stylesheet, and the font and picture files it
//!   names, from [`ASSET_HOSTS`] only, size capped, no redirects.
//! - Values the app cannot show as they are get pulled into range here,
//!   so the written file loads without warnings.

use crate::theme::{self, Base, Format, Palette, Rgba};
use crate::theme_css::{self as css, Rule, Sheet};
use crate::theme_style::{
    is_bare_name, Backdrop, FontChoice, Glow, LyricsLook, NowPlaying, PlayerBar, Shape,
    IMAGE_EXTENSIONS, MAX_GLASS_BLUR,
};
use std::collections::BTreeMap;

/// Largest stylesheet accepted.
pub const MAX_STYLE_BYTES: usize = css::MAX_CSS_BYTES;

/// Hosts fonts and pictures may come from.
#[cfg_attr(not(feature = "http"), allow(dead_code))]
const ASSET_HOSTS: [&str; 6] = [
    "fonts.googleapis.com",
    "fonts.gstatic.com",
    "cdn.jsdelivr.net",
    "raw.githubusercontent.com",
    "api.fontshare.com",
    "cdn.fontshare.com",
];

/// The lyric size their stylesheets start from (`3rem`).
const THEIR_LYRIC_PX: f32 = 48.0;
/// The app's lyric size for it: their text takes about twice the share
/// of a window the app's own does.
const LYRIC_SIZE: f32 = 1.4;
/// The font their lyrics use when a theme names none.
const THEIR_LYRIC_FONT: &str = "Satoshi";
/// The weight of every lyric line there.
const THEIR_LYRIC_WEIGHT: f32 = 700.0;
/// The line gap their stylesheets start from (em).
const THEIR_LINE_GAP_EM: f32 = 0.35;
/// Their lyrics are about this much bigger than the app's: a blur
/// shrinks along.
const BLUR_SCALE: f32 = 0.6;

/// YouTube Music's own covers.
const THEIR_ART_RADIUS: f32 = 4.0;
/// The page color behind see-through surfaces when a theme sets none.
const PAGE: Rgba = Rgba::rgb(0x03, 0x03, 0x03);

/// Whether a path is a Better Lyrics stylesheet (`.css`, `.rics`).
#[must_use]
pub fn is_style_path(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("css") || e.eq_ignore_ascii_case("rics"))
}

/// Why a stylesheet could not become a theme (shown to users).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConvertError {
    #[error("the theme file is too large")]
    TooLarge,
    #[error("nothing in this theme applies to this app")]
    Nothing,
}

/// One `@font-face`: family, weight, file address.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Face {
    family: String,
    weight: u16,
    url: String,
}

/// A converted theme, before its files are fetched.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Draft {
    light: bool,
    accent_from_art: bool,
    colors: BTreeMap<&'static str, Rgba>,
    shape: BTreeMap<&'static str, f32>,
    /// `[lyrics]` keys with their TOML values.
    lyrics: BTreeMap<&'static str, String>,
    /// Weights of the lyrics, theirs when the theme sets none.
    lyric_weights: BTreeMap<&'static str, u16>,
    /// `[now_playing]` keys with their TOML values.
    now_playing: BTreeMap<&'static str, String>,
    player_on_top: bool,
    /// Strength of the song's cover behind the whole page, and how
    /// solid the panels over it are.
    backdrop: Option<(f32, f32)>,
    /// `[backdrop]` and `[controls]` keys with their TOML values.
    picture: BTreeMap<&'static str, String>,
    controls: BTreeMap<&'static str, String>,
    /// The theme takes the page's own glow away.
    no_glow: bool,
    /// The bar runs song, playback buttons, the rest.
    centered_bar: bool,
    /// Shuffle and repeat flank the playback buttons.
    modes_inside: bool,
    /// The seek bar sits over the playback buttons.
    seek_above: bool,
    /// Further `[player_bar]` and `[layout]` lines.
    bar: Vec<String>,
    layout: Vec<String>,
    /// A gradient painted over the whole page.
    gradient: Option<css::Gradient>,
    /// The seek bar sits with the playback buttons.
    seek_inside: bool,
    /// The play button has a fill of its own.
    filled_play: bool,
    /// The song sits on a card in the player bar.
    song_card: bool,
    /// Player bar glyphs the theme draws itself: icon name, SVG.
    icons: Vec<(&'static str, String)>,
    /// Font families of the page and of its lyrics, in order of
    /// preference, no generic names.
    page_families: Vec<String>,
    lyric_families: Vec<String>,
    /// The theme says which font its lyrics use.
    own_lyric_font: bool,
    faces: Vec<Face>,
    /// Font stylesheets the theme imports.
    font_sheets: Vec<String>,
    background: Option<String>,
}

/// A sheet plus the lookups the conversion needs.
struct Reader {
    sheet: Sheet,
}

impl Reader {
    /// Rules styling an element with one of these names, in its normal
    /// state, in file order.
    fn rules<'a>(&'a self, names: &'a [&'a str]) -> impl Iterator<Item = &'a Rule> + 'a {
        self.sheet.rules.iter().filter(move |r| {
            r.selectors.iter().any(|s| {
                !css::is_state(s)
                    && css::subject(s)
                        .first()
                        .is_some_and(|n| names.contains(&n.as_str()))
            })
        })
    }

    /// The last usable value of any of `props` on these elements.
    fn last<T>(
        &self,
        names: &[&str],
        props: &[&str],
        read: impl Fn(&str) -> Option<T>,
    ) -> Option<T> {
        let mut found = None;
        for rule in self.rules(names) {
            for (k, v) in &rule.decls {
                if props.contains(&k.as_str()) {
                    if let Some(v) = self.sheet.resolve(v).and_then(|v| read(&v)) {
                        found = Some(v);
                    }
                }
            }
        }
        found
    }

    /// The first of these variables with a usable value.
    fn var<T>(&self, names: &[&str], read: impl Fn(&str) -> Option<T>) -> Option<T> {
        names
            .iter()
            .find_map(|n| self.sheet.var(n).and_then(|v| read(&v)))
    }

    /// A surface color: a variable, else the element's background. A
    /// fully clear answer only counts when nothing paints it.
    fn surface(&self, vars: &[&str], names: &[&str]) -> Option<Rgba> {
        let painted = |c: &Rgba| c.a > 0;
        let var = self.var(vars, css::background_color);
        let rule = self.last(
            names,
            &["background", "background-color"],
            css::background_color,
        );
        var.filter(painted)
            .or(rule.filter(painted))
            .or(var)
            .or(rule)
    }

    /// Declarations of every rule whose whole selector passes `keep`
    /// (lowercase), values resolved, in file order.
    fn decls_where<'a>(
        &'a self,
        keep: impl Fn(&str) -> bool + 'a,
    ) -> impl Iterator<Item = (&'a str, String)> + 'a {
        self.sheet
            .rules
            .iter()
            .filter(move |r| r.selectors.iter().any(|s| keep(&s.to_ascii_lowercase())))
            .flat_map(|r| &r.decls)
            .filter_map(|(k, v)| Some((k.as_str(), self.sheet.resolve(v)?)))
    }

    /// Opacity of lines already sung: the ones with a current line
    /// somewhere after them.
    fn sung_line_opacity(&self) -> Option<f32> {
        self.decls_where(|s| {
            s.contains(".blyrics--line") && s.contains(":has(~") && s.contains("blyrics--active")
        })
        .filter(|(k, _)| *k == "opacity")
        .filter_map(|(_, v)| v.trim().parse::<f32>().ok())
        .last()
    }

    /// Blur of the line next to the current one: the smallest a theme
    /// gives its lines (further ones blur more).
    fn line_blur(&self) -> Option<f32> {
        let native = self
            .lyric("line focus after", "blur")
            .or_else(|| self.lyric("line focus", "blur"))
            .and_then(|v| {
                v.split_whitespace()
                    .filter_map(css::length)
                    .find(|px| *px > 0.0)
            });
        let least = |px: Option<f32>, new: f32| Some(px.map_or(new, |p| p.min(new)));
        native.or_else(|| {
            self.rules(&[".blyrics--line"])
                .flat_map(|r| &r.decls)
                .filter(|(k, _)| k == "filter")
                .filter_map(|(_, v)| {
                    let v = self.sheet.resolve(v)?;
                    let inner = v.split("blur(").nth(1)?.split(')').next()?.to_string();
                    css::length(&inner).filter(|px| *px > 0.0)
                })
                .fold(None, least)
        })
    }

    /// The last background of the elements whose selector (lowercase,
    /// `:not()` parts gone) passes `keep`; `none` is a clear color.
    fn fill(&self, keep: impl Fn(&str) -> bool) -> Option<Rgba> {
        self.decls_where(|s| keep(&css::without_not(s)))
            .filter(|(k, _)| matches!(*k, "background" | "background-color"))
            .filter_map(|(_, v)| {
                if v.trim() == "none" {
                    return Some(Rgba { a: 0, ..PAGE });
                }
                css::background_color(&v)
            })
            .last()
    }

    /// [`Reader::fill`] of elements under the pointer.
    fn hover_fill(&self, keep: impl Fn(&str, &[String]) -> bool) -> Option<Rgba> {
        self.fill(|s| {
            let Some(rest) = s.strip_suffix(":hover") else {
                return false;
            };
            !css::is_state(rest) && keep(rest, &css::subject(rest))
        })
    }

    /// Blur (px), saturation and brightness of the cover behind the
    /// player page, where the theme sets its own.
    fn cover_filter(&self) -> Option<[Option<f32>; 3]> {
        let filter = self
            .decls_where(is_player_page_box)
            .filter(|(k, v)| *k == "filter" && v.contains('('))
            .last()?
            .1;
        let arg = |name: &str| {
            let rest = filter.split(&format!("{name}(")).nth(1)?;
            let mut depth = 1usize;
            let end = rest.find(|c| {
                match c {
                    '(' => depth += 1,
                    ')' => depth -= 1,
                    _ => {}
                }
                depth == 0
            })?;
            Some(rest[..end].trim().to_string())
        };
        let amount = |name: &str| {
            let v = arg(name)?;
            match v.strip_suffix('%') {
                Some(p) => p.trim().parse::<f32>().ok().map(|p| p / 100.0),
                None => v.parse().ok(),
            }
        };
        Some([
            arg("blur").and_then(|v| css::length(&v)),
            amount("saturate"),
            amount("brightness"),
        ])
    }

    /// Width and color of a painted line around these elements.
    fn line(&self, names: &[&str]) -> Option<(f32, Rgba)> {
        self.last(names, &["border", "outline"], |v| {
            let parts = css::split_top(v, char::is_whitespace);
            let width = parts.iter().find_map(|p| css::length(p));
            let color = parts.iter().find_map(|p| css::color(p));
            // A line taken away again counts as seen: it wins.
            Some(width.zip(color))
        })
        .flatten()
        .filter(|(w, c)| *w > 0.0 && c.a > 0)
    }

    /// Row of a named area in the player bar's grid.
    fn bar_row(&self, area: &str) -> Option<usize> {
        self.last(&["ytmusic-player-bar"], &["grid-template-areas"], |v| {
            v.split(['"', '\''])
                .filter(|row| !row.trim().is_empty())
                .position(|row| row.split_whitespace().any(|w| w == area))
        })
    }

    /// What fills the page behind everything on Home and the other
    /// pages (a generated box there): the song's cover, or a color.
    fn page_fill(&self) -> Option<PageFill> {
        const PAGES: [&str; 5] = [
            "#browse-page",
            "#layout",
            "ytmusic-app-layout",
            "ytmusic-app",
            "body",
        ];
        let page_box = |s: &String| {
            let s = s.to_ascii_lowercase();
            let Some(of) = s.strip_suffix(":before").or(s.strip_suffix(":after")) else {
                return false;
            };
            let of = of.trim_end_matches(':');
            // The app's own switch for a cover behind every page.
            let plain = of.replace("[blyrics-browse-background]", "");
            !css::is_state(&plain)
                && css::subject(of)
                    .first()
                    .is_some_and(|n| PAGES.contains(&n.as_str()))
        };
        let mut fill = None;
        for (k, v) in self
            .sheet
            .rules
            .iter()
            .filter(|r| r.selectors.iter().any(page_box))
            .flat_map(|r| &r.decls)
        {
            if !matches!(
                k.as_str(),
                "background" | "background-color" | "background-image"
            ) {
                continue;
            }
            if v.contains(COVER_VAR) {
                fill = Some(PageFill::Cover);
            } else if let Some(c) = self
                .sheet
                .resolve(v)
                .and_then(|v| css::background_color(&v))
                .filter(|c| c.a > 200)
            {
                fill = Some(PageFill::Color(c));
            }
        }
        fill
    }

    /// How much these elements blur what is behind them, in pixels.
    fn glass(&self, names: &[&str]) -> Option<f32> {
        self.last(
            names,
            &["backdrop-filter", "-webkit-backdrop-filter"],
            |v| {
                let (_, rest) = v.split_once("blur(")?;
                css::length(rest.split(')').next()?)
            },
        )
        .filter(|px| *px > 0.0)
        .map(|px| px.min(MAX_GLASS_BLUR))
    }

    /// Place of the first of these elements in a flex row (`order`).
    fn order(&self, names: &[&str]) -> Option<f32> {
        self.last(names, &["order"], |v| v.trim().parse().ok())
    }

    /// Opacity of the cover blurred over the whole player page.
    fn backdrop_opacity(&self) -> Option<f32> {
        self.decls_where(is_player_page_box)
            .filter(|(k, _)| *k == "opacity")
            .filter_map(|(_, v)| v.trim().parse::<f32>().ok())
            .filter(|v| *v > 0.0)
            .last()
    }

    /// The SVG a theme draws in place of a player bar button's icon.
    fn bar_icon(&self, class: &str) -> Option<String> {
        // How the drawing is turned, around its middle.
        let (mut svg, mut turn) = (None, None);
        for (k, v) in self.decls_where(|s| {
            s.contains("ytmusic-player-bar") && s.contains(class) && !s.contains(":hover")
        }) {
            match k {
                "background" | "background-image" | "content" | "mask" | "mask-image"
                | "-webkit-mask-image" => {
                    svg = css::urls(&v).iter().find_map(|u| data_svg(u)).or(svg);
                }
                "transform" | "rotate" | "scale" => {
                    let v: String = v.chars().filter(|c| !c.is_whitespace()).collect();
                    turn = if v.contains("180deg") && !v.contains("rotateY") {
                        Some("rotate(180)")
                    } else if v.contains("scaleX(-1)")
                        || v.contains("scale(-1,1)")
                        || v.contains("rotateY(180deg)")
                        || (k == "scale" && v == "-11")
                    {
                        Some("scale(-1 1)")
                    } else {
                        None
                    };
                }
                _ => {}
            }
        }
        let svg = svg?;
        let Some(turn) = turn else {
            return Some(svg);
        };
        let (w, h) = svg_size(&svg)?;
        let (x, y) = (w / 2.0, h / 2.0);
        Some(format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w} {h}\"><g transform=\"translate({x} {y}) {turn} translate(-{x} -{y})\">{svg}</g></svg>"
        ))
    }

    /// The last value of a native `@lyrics` property.
    fn lyric(&self, section: &str, prop: &str) -> Option<String> {
        self.sheet
            .lyrics
            .iter()
            .rev()
            .filter(|(s, k, _)| s == section && k == prop)
            .find_map(|(_, _, v)| self.sheet.resolve(v))
    }
}

/// A generated box over the whole player page (the blurred cover).
fn is_player_page_box(s: &str) -> bool {
    let box_ = s
        .trim_end_matches(":before")
        .trim_end_matches(":after")
        .trim_end_matches(':');
    box_ != s
        && css::subject(box_).first().map(String::as_str) == Some("ytmusic-player-page")
        && !css::is_state(box_)
}

/// A number for the file, two decimals at most.
fn num(v: f32) -> String {
    format!("{:?}", (v * 100.0).round() / 100.0)
}

/// The cover of the playing song, in their stylesheets.
const COVER_VAR: &str = "--blyrics-background-img";

/// What a theme fills its pages with.
#[derive(Debug, Clone, Copy, PartialEq)]
enum PageFill {
    Cover,
    Color(Rgba),
}

/// How far a color is from grey (0 to 255).
fn vivid(c: Rgba) -> u8 {
    c.r.max(c.g).max(c.b) - c.r.min(c.g).min(c.b)
}

/// The picture of a `data:image/svg+xml` address, when it is a plain
/// drawing (no scripts, no pictures from elsewhere).
fn data_svg(url: &str) -> Option<String> {
    let body = url.strip_prefix("data:image/svg+xml")?;
    let (kind, data) = body.split_once(',')?;
    let text = if kind.to_ascii_lowercase().contains("base64") {
        decode_base64(data.trim())?
    } else {
        let bytes = data.as_bytes();
        let mut out = Vec::with_capacity(bytes.len());
        let mut i = 0;
        while i < bytes.len() {
            let hex = (bytes[i] == b'%')
                .then(|| data.get(i + 1..i + 3))
                .flatten()
                .and_then(|h| u8::from_str_radix(h, 16).ok());
            out.push(hex.unwrap_or(bytes[i]));
            i += if hex.is_some() { 3 } else { 1 };
        }
        String::from_utf8(out).ok()?
    };
    let text = text.trim();
    let low = text.to_ascii_lowercase();
    let plain = low.starts_with("<svg")
        && text.len() as u64 <= crate::theme_style::MAX_ICON_BYTES / 2
        && [
            "<script",
            "<image",
            "<foreignobject",
            "<!",
            "<?",
            "<use",
            "<style",
        ]
        .iter()
        .all(|t| !low.contains(t));
    plain.then(|| text.to_string())
}

#[cfg(feature = "http")]
fn decode_base64(data: &str) -> Option<String> {
    use base64::Engine as _;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .ok()?;
    String::from_utf8(bytes).ok()
}

/// Imports need the `http` half, which brings the decoder.
#[cfg(not(feature = "http"))]
fn decode_base64(_: &str) -> Option<String> {
    None
}

/// Width and height of an SVG: its `viewBox`.
fn svg_size(svg: &str) -> Option<(f32, f32)> {
    let quoted = svg.split("viewBox=").nth(1)?;
    let mark = quoted.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    let nums: Vec<f32> = quoted[1..]
        .split(mark)
        .next()?
        .split([' ', ','])
        .filter_map(|n| n.parse().ok())
        .collect();
    match nums[..] {
        [_, _, w, h] if w > 0.0 && h > 0.0 => Some((w, h)),
        _ => None,
    }
}

/// `top` painted over an opaque `under`.
fn over(top: Rgba, under: Rgba) -> Rgba {
    under.mix(top, f32::from(top.a) / 255.0)
}

/// A font weight (`450`, `bold`, `200 900` ranges take their start).
fn weight(v: &str) -> Option<f32> {
    match v.trim() {
        "normal" => Some(400.0),
        "bold" => Some(700.0),
        other => other
            .split_whitespace()
            .next()?
            .parse::<f32>()
            .ok()
            .filter(|w| (1.0..=1000.0).contains(w)),
    }
}

/// The numbers of a focus list (`1 0.8 0.5`).
fn stops(v: &str) -> Option<Vec<f32>> {
    let all: Option<Vec<f32>> = v.split_whitespace().map(|n| n.parse().ok()).collect();
    all.filter(|l| !l.is_empty() && l.iter().all(|n: &f32| n.is_finite()))
}

/// Family names of a `font-family` value, generic ones left out.
fn families(v: &str) -> Vec<String> {
    const GENERIC: [&str; 16] = [
        "serif",
        "sans-serif",
        "monospace",
        "cursive",
        "fantasy",
        "system-ui",
        "ui-sans-serif",
        "ui-rounded",
        "ui-monospace",
        "-apple-system",
        "blinkmacsystemfont",
        "inherit",
        "initial",
        "unset",
        "emoji",
        "math",
    ];
    css::split_top(v, |c| c == ',')
        .into_iter()
        .map(|f| f.trim_matches(['"', '\'']).trim().to_string())
        .filter(|f| {
            !f.is_empty()
                && f.len() <= 100
                && !f.contains(['(', '$', '"', '\\'])
                && !f.chars().any(char::is_control)
                && !GENERIC.contains(&f.to_ascii_lowercase().as_str())
        })
        .take(12)
        .collect()
}

/// The upright `@font-face` files of a sheet the app can load.
fn faces(sheet: &Sheet) -> Vec<Face> {
    let mut out = Vec::new();
    for face in &sheet.font_faces {
        let get = |key: &str| {
            face.iter()
                .rev()
                .find(|(k, _)| k == key)
                .and_then(|(_, v)| sheet.resolve(v))
        };
        // Upright and of normal width only.
        if get("font-style").is_some_and(|s| s != "normal")
            || get("font-stretch").is_some_and(|s| !matches!(s.trim(), "normal" | "100%"))
        {
            continue;
        }
        let Some(family) = get("font-family").and_then(|f| families(&f).into_iter().next()) else {
            continue;
        };
        let url = get("src").and_then(|src| {
            css::urls(&src).into_iter().find(|u| {
                let path = u.split(['?', '#']).next().unwrap_or_default();
                is_bare_name(
                    path.rsplit('/').next().unwrap_or_default(),
                    &crate::theme_style::FONT_EXTENSIONS,
                )
            })
        });
        if let Some(url) = url {
            out.push(Face {
                family,
                weight: get("font-weight")
                    .and_then(|w| weight(&w))
                    .map_or(400, |w| w as u16),
                url: match url.strip_prefix("//") {
                    Some(rest) => format!("https://{rest}"),
                    None => url,
                },
            });
        }
    }
    out
}

/// Read a Better Lyrics stylesheet into a theme draft.
pub fn convert(style: &str) -> Result<Draft, ConvertError> {
    let mut sheet = css::parse(style).ok_or(ConvertError::TooLarge)?;
    // Set by the extension: a fallback for other scripts.
    sheet
        .props
        .entry("--noto-sans-universal".into())
        .or_insert_with(|| "sans-serif".into());
    let r = Reader { sheet };
    let mut d = Draft::default();
    convert_colors(&r, &mut d);
    convert_shape(&r, &mut d);
    convert_lyrics(&r, &mut d);
    convert_now_playing(&r, &mut d);
    convert_player_bar(&r, &mut d);
    convert_backdrop(&r, &mut d);
    convert_controls(&r, &mut d);
    convert_glass(&r, &mut d);

    const FONT: [&str; 1] = ["font-family"];
    let family = |v: &str| Some(families(v)).filter(|f| !f.is_empty());
    // A font on `*` reaches every element, whatever else is set.
    let everywhere = r
        .sheet
        .rules
        .iter()
        .filter(|r| r.selectors.iter().any(|s| s.trim() == "*"))
        .flat_map(|r| &r.decls)
        .filter(|(k, _)| k == "font-family")
        .filter_map(|(_, v)| r.sheet.resolve(v).and_then(|v| family(&v)))
        .next_back();
    let one_font = everywhere.is_some();
    d.page_families = everywhere
        .or_else(|| r.var(&["--ytmusic-standard-text-font-family"], family))
        .or_else(|| r.last(&["body", "html", "ytmusic-app", ":root"], &FONT, family))
        .unwrap_or_default();
    d.lyric_families = r
        .lyric("line", "font-family")
        .and_then(|v| family(&v))
        .or_else(|| r.var(&["--blyrics-font-family"], family))
        .or_else(|| r.last(&[".blyrics-container", ".blyrics--line"], &FONT, family))
        .unwrap_or_default();
    d.own_lyric_font = !d.lyric_families.is_empty() || one_font;
    d.faces = faces(&r.sheet);
    d.font_sheets = r.sheet.imports.clone();

    d.background = r.last(
        &["body", "html", "ytmusic-app", "ytmusic-app-layout"],
        &["background", "background-image"],
        |v| {
            css::urls(v).into_iter().find(|u| {
                u.starts_with("https://")
                    && IMAGE_EXTENSIONS
                        .iter()
                        .any(|e| u.to_ascii_lowercase().ends_with(&format!(".{e}")))
            })
        },
    );
    // Pinned to the top edge and let go of the bottom one.
    const BAR: [&str; 1] = ["ytmusic-player-bar"];
    d.player_on_top = r.last(&BAR, &["top"], css::length) == Some(0.0)
        && r.last(&BAR, &["bottom"], |v| {
            Some(matches!(v, "auto" | "unset" | "initial"))
        }) == Some(true);

    if d.colors.is_empty()
        && d.shape.is_empty()
        && d.lyrics.is_empty()
        && d.now_playing.is_empty()
        && !d.song_card
        && d.icons.is_empty()
        && d.page_families.is_empty()
        && d.lyric_families.is_empty()
        && d.background.is_none()
        && !d.player_on_top
        && !d.centered_bar
        && d.backdrop.is_none()
        && d.picture.is_empty()
        && d.controls.is_empty()
        && d.bar.is_empty()
        && d.layout.is_empty()
        && d.gradient.is_none()
        && !d.accent_from_art
    {
        return Err(ConvertError::Nothing);
    }
    Ok(d)
}

fn convert_colors(r: &Reader, d: &mut Draft) {
    let window = r
        .surface(
            &[
                "--yt-spec-base-background",
                "--yt-spec-general-background-a",
                "--ytmusic-general-background-c",
                "--ytmusic-background",
            ],
            &[
                "body",
                "html",
                "ytmusic-app",
                "ytmusic-app-layout",
                "#layout",
            ],
        )
        .filter(|c| c.a > 0)
        .map(|c| over(c, PAGE));
    let fill = r.page_fill();
    const BAR: (&[&str], &[&str]) = (
        &["--ytmusic-player-bar-background"],
        &["ytmusic-player-bar", "#player-bar-background"],
    );
    let bar = r.surface(BAR.0, BAR.1);
    let window = match fill {
        Some(PageFill::Color(c)) => Some(over(c, PAGE)),
        // A colored bar on a page nothing paints: the page is a picture
        // the app cannot show, in the bar's color.
        _ => window.or(bar
            .filter(|c| c.a > 200 && vivid(*c) >= 24)
            .map(|c| over(c, PAGE))),
    };
    // The song's cover behind every page, or showing through the bar.
    let clear_bar = bar.is_some_and(|c| c.a < 128);
    if fill == Some(PageFill::Cover) || (fill.is_none() && clear_bar) {
        let strength = r.backdrop_opacity().unwrap_or(0.7).clamp(0.4, 1.0);
        let solid = bar.map_or(0.5, |c| f32::from(c.a) / 255.0);
        d.backdrop = Some((strength, solid.clamp(0.25, 0.6)));
    }
    d.light = window.is_some_and(|w| w.luminance() > 0.4);
    let base = if d.light {
        Palette::LIGHT
    } else {
        Palette::DARK
    };
    let under = window.unwrap_or(base.window);
    if let Some(w) = window {
        d.colors.insert("window", w);
    }
    for (key, vars, names) in [
        (
            "panel",
            &["--yt-spec-brand-background-primary"][..],
            &["#guide-wrapper", "ytmusic-guide-renderer", "#side-panel"][..],
        ),
        ("player_bar", BAR.0, BAR.1),
        (
            "surface",
            &[
                "--yt-spec-general-background-b",
                "--yt-spec-raised-background",
                "--ytmusic-player-page-background",
            ],
            &["ytmusic-player-page"],
        ),
        (
            "menu",
            &[
                "--yt-spec-menu-background",
                "--ytmusic-menu-popup-background",
            ],
            &["ytmusic-menu-popup-renderer"],
        ),
        (
            "field",
            &["--ytmusic-search-background"],
            &["ytmusic-search-box"],
        ),
    ] {
        let Some(c) = r.surface(vars, names) else {
            continue;
        };
        // See-through parts show the page under them. With no page
        // color to show, the app's own surface says more.
        if c.a == 0 && window.is_none() {
            continue;
        }
        let c = over(c, under);
        // A stray light part on a dark page (or the reverse) is one
        // special case of the page, never a whole panel here.
        if (c.luminance() > 0.4) == d.light {
            d.colors.insert(key, c);
        }
    }
    let opaque = |v: &str| css::color(v).filter(|c| c.a > 0);
    for (key, vars) in [
        (
            "text",
            &[
                "--ytmusic-text-primary",
                "--yt-spec-text-primary",
                "--ytmusic-primary-text",
            ][..],
        ),
        (
            "text_muted",
            &[
                "--ytmusic-text-secondary",
                "--yt-spec-text-secondary",
                "--ytmusic-secondary-text",
            ],
        ),
    ] {
        if let Some(c) = r.var(vars, opaque).map(|c| over(c, under)) {
            // Text on the wrong side of the page would only come back
            // as plain white or black from the contrast rules.
            if c.contrast(under) >= 2.0 {
                d.colors.insert(key, c);
            }
        }
    }
    let accent = r
        .var(
            &[
                "--yt-spec-call-to-action",
                "--ytmusic-playback-progress-color",
                "--paper-slider-active-color",
            ],
            opaque,
        )
        .or_else(|| {
            r.last(
                &["#primaryprogress", "#progresscontainer"],
                &["background", "background-color"],
                css::background_color,
            )
            .filter(|c| c.a > 0)
        })
        .or_else(|| {
            r.var(
                &[
                    "--accent",
                    "--accent-color",
                    "--md-primary",
                    "--m3c-primary",
                    "--m3v-source",
                    "--seed",
                ],
                opaque,
            )
        })
        // A faint accent is a shade of its color, not of the page.
        .map(|c| Rgba { a: 255, ..c });
    // A grey seek bar says little when the theme names its accent.
    let accent = match accent {
        Some(c) if vivid(c) < 24 => r
            .sheet
            .props
            .keys()
            .filter(|k| k.ends_with("-accent") || k.ends_with("-accent-color"))
            .filter_map(|k| Some((k, r.var(&[k], opaque)?)))
            .filter(|(_, c)| vivid(*c) >= 48)
            .min_by_key(|(k, _)| *k)
            .map(|(_, c)| Rgba { a: 255, ..c })
            .or(accent),
        _ => accent,
    };
    // A white seek line is just that: what plays, likes and links keep
    // the app's own accent, or nothing would tell them from plain text.
    match accent {
        Some(c) if vivid(c) < 24 => {
            d.bar.push(format!("seek_color = {}", quoted(&c.to_hex())));
        }
        Some(c) => {
            d.colors.insert("accent", c);
        }
        None => {}
    }
    for (key, name) in [
        ("play_button", "--ytmusic-play-button-background-color"),
        ("on_play_button", "--ytmusic-play-button-icon-color"),
    ] {
        if let Some(c) = r.var(&[name], opaque) {
            d.colors.insert(key, over(c, under));
        }
    }
    // A glyph color means nothing without its button.
    if !d.colors.contains_key("play_button") {
        d.colors.remove("on_play_button");
    }
    // Lyrics or accents colored from the cover.
    d.accent_from_art = accent.is_none()
        && r.sheet
            .lyrics
            .iter()
            .map(|(_, _, v)| v)
            .chain(r.sheet.rules.iter().flat_map(|r| &r.decls).map(|(_, v)| v))
            .any(|v| v.contains("album.") || v.contains("--blyrics-album-"));
}

fn convert_shape(r: &Reader, d: &mut Draft) {
    for (key, names, max) in [
        (
            "card",
            &[
                "ytmusic-two-row-item-renderer",
                "ytmusic-responsive-list-item-renderer",
                "ytmusic-player-queue-item",
            ][..],
            24.0,
        ),
        // Covers of every size share it, the small ones too.
        (
            "art",
            &["#player", "ytmusic-player", "#song-image", "#thumbnail"],
            16.0,
        ),
        (
            "panel",
            &["ytmusic-player-bar", "#side-panel", "#guide-wrapper"],
            Shape::MAX_RADIUS,
        ),
        (
            "field",
            &["ytmusic-search-box", ".search-box"],
            Shape::DEFAULT.field,
        ),
        (
            "menu",
            &["ytmusic-menu-popup-renderer", "tp-yt-paper-listbox"],
            24.0,
        ),
        (
            "button",
            &[
                "ytmusic-chip-cloud-chip-renderer",
                ".ytmusic-chip-cloud-chip-renderer",
            ],
            Shape::DEFAULT.button,
        ),
        // The player bar's buttons win over the chips, a play button's
        // own shape over both.
        ("button", &["yt-icon-button"], Shape::DEFAULT.button),
        (
            "button",
            &["ytmusic-play-button-renderer", "#play-pause-button"],
            Shape::DEFAULT.button,
        ),
    ] {
        if let Some(px) = r.last(names, &["border-radius"], css::length) {
            d.shape.insert(key, px.clamp(0.0, max).round());
        }
    }
}

fn convert_now_playing(r: &Reader, d: &mut Draft) {
    // A cover held to a fixed size.
    let cover = r.last(&["#player"], &["max-width", "max-height", "width"], |v| {
        css::length(v).filter(|px| (200.0..=1200.0).contains(px))
    });
    if let Some(px) = cover {
        d.now_playing.insert("cover", num(px));
    }
    if let Some(v) = r.backdrop_opacity() {
        d.now_playing.insert("backdrop", num(v.clamp(0.0, 1.0)));
    }
    let reversed = r.last(
        &[".content", "ytmusic-player-page"],
        &["flex-direction"],
        |v| Some(v.trim() == "row-reverse"),
    );
    if reversed == Some(true) || r.order(&["#side-panel"]).is_some_and(|o| o < 0.0) {
        d.now_playing.insert("cover_side", quoted("right"));
    }
    let round = r
        .decls_where(|s| {
            !s.contains("player-bar")
                && !css::is_state(s)
                && css::subject(s)
                    .first()
                    .is_some_and(|n| ["#player", "#song-image", "#thumbnail"].contains(&n.as_str()))
        })
        .filter(|(k, _)| *k == "border-radius")
        .last()
        .is_some_and(|(_, v)| v.trim() == "50%");
    if round {
        d.now_playing
            .insert("cover_radius", num(NowPlaying::MAX_COVER_RADIUS));
    }
    let bottom = |names: &[&str]| {
        r.last(names, &["bottom"], css::length).is_some()
            && r.last(names, &["position"], |v| {
                Some(matches!(v.trim(), "absolute" | "fixed"))
            }) == Some(true)
    };
    if bottom(&["tp-yt-paper-tabs", ".tabs-content", ".tab-header-container"]) {
        d.now_playing.insert("tabs", quoted("bottom"));
    }
}

fn convert_player_bar(r: &Reader, d: &mut Draft) {
    let painted = |names: &[&str]| {
        r.last(
            names,
            &["background", "background-color"],
            css::background_color,
        )
        .is_some_and(|c| c.a > 0)
    };
    d.filled_play = painted(&["#play-pause-button"]);
    if d.filled_play && !d.colors.contains_key("play_button") {
        let under = d.colors.get("player_bar").copied().unwrap_or(PAGE);
        let read = |props: &[&str]| {
            r.last(&["#play-pause-button"], props, css::background_color)
                .filter(|c| c.a > 0)
                .map(|c| over(c, under))
        };
        if let Some(c) = read(&["background", "background-color"]) {
            d.colors.insert("play_button", c);
            if let Some(c) = read(&["color"]) {
                d.colors.insert("on_play_button", c);
            }
        }
    }
    // Where the song and the playback buttons go: by flex order or by
    // the areas of a grid.
    const SONG: [&str; 3] = [
        ".middle-controls",
        ".thumbnail-image-wrapper",
        ".content-info-wrapper",
    ];
    const BUTTONS: [&str; 3] = ["#left-controls", ".left-controls", ".left-controls-buttons"];
    let area = |names: &[&str], words: &[&str]| {
        r.last(names, &["grid-area", "grid-column"], |v| {
            Some(words.iter().any(|w| v.contains(w)))
        }) == Some(true)
    };
    let middle = ["middle", "center", "controls"];
    let pinned = r.last(&BUTTONS, &["left"], |v| Some(v.trim() == "50%")) == Some(true);
    d.centered_bar = area(&SONG[..1], &["start", "left", "info", "song"])
        && area(&BUTTONS, &middle)
        || r.order(&SONG)
            .is_some_and(|song| pinned || r.order(&BUTTONS).is_some_and(|b| song < b));
    d.seek_inside = d.centered_bar && area(&["#progress-bar"], &middle);
    let named = |names: &[&str]| r.last(names, &["grid-area"], |v| Some(v.trim().to_string()));
    let row = |names: &[&str]| r.bar_row(&named(names)?);
    d.seek_above = d.seek_inside
        && row(&["#progress-bar"])
            .zip(row(&BUTTONS))
            .is_some_and(|(seek, buttons)| seek < buttons);
    d.modes_inside = d.centered_bar
        && r.last(
            &[".shuffle", ".repeat"],
            &["grid-area", "grid-column", "order", "position"],
            |_| Some(()),
        )
        .is_some();
    const BAR: [&str; 1] = ["ytmusic-player-bar"];
    let solid = r
        .surface(&["--ytmusic-player-bar-background"], &BAR)
        .map(|c| f32::from(c.a) / 255.0);
    let glass = r.glass(&BAR);
    let lifted = r
        .last(&BAR, &["bottom"], css::length)
        .is_some_and(|px| px > 0.0);
    match solid {
        // Solid there, so solid here.
        Some(a) if a >= 0.95 => d.bar.push("opacity = 1.0".into()),
        Some(a) if glass.is_some() || lifted => {
            // Unblurred text would run into the bar's.
            let least = if glass.is_some() { 0.3 } else { 0.75 };
            d.bar.push(format!("opacity = {}", num(a.max(least))));
            d.bar.push(format!("blur = {}", num(glass.unwrap_or(0.0))));
        }
        _ => {}
    }
    let thick = r.last(
        &[
            "#progress-bar",
            "#progresscontainer",
            "#sliderbar",
            "#primaryprogress",
        ],
        &[
            "height",
            "--paper-slider-height",
            "--calculated-paper-slider-height",
        ],
        |v| css::length(v).filter(|px| (1.0..=PlayerBar::MAX_SEEK_HEIGHT).contains(px)),
    );
    if let Some(px) = thick {
        d.bar.push(format!("seek_height = {}", num(px)));
    }
    d.song_card = painted(&[".middle-controls"]);
    for (class, icon) in [
        (".previous-button", "skip-back"),
        (".next-button", "skip-forward"),
    ] {
        if let Some(svg) = r.bar_icon(class) {
            d.icons.push((icon, svg));
        }
    }
}

fn convert_backdrop(r: &Reader, d: &mut Draft) {
    // Pages whose own glow the theme takes away.
    d.no_glow = r
        .decls_where(|s| {
            s.ends_with(".background-gradient")
                || s.contains(".background-gradient.")
                    && css::subject(s).iter().any(|n| n == ".background-gradient")
        })
        .any(|(k, v)| {
            let v = v.trim();
            match k {
                "display" => v == "none",
                "opacity" => v == "0",
                "background" | "background-image" => matches!(v, "none" | "transparent"),
                _ => false,
            }
        });
    let [blur, saturation, brightness] = r.cover_filter().unwrap_or_default();
    if let Some(px) = blur.filter(|px| *px > 0.0) {
        let px = px.clamp(Backdrop::MIN_BLUR, Backdrop::MAX_BLUR);
        d.picture.insert("blur", num(px));
    }
    if let Some(v) = saturation {
        d.picture.insert("saturation", num(v.clamp(0.0, 3.0)));
    }
    let opacity = r.backdrop_opacity();
    if let Some(v) = brightness {
        d.picture.insert("brightness", num(v.clamp(0.1, 2.0)));
        // Already darkened: the cover itself shows in full.
        if opacity.is_none() {
            d.now_playing.insert("backdrop", num(1.0));
            if let Some((strength, _)) = &mut d.backdrop {
                *strength = 1.0;
            }
        }
    }
    if brightness.is_some() || opacity.is_some() {
        d.picture.insert("veil", num(0.0));
    }
}

/// See-through panels and menus that blur what is behind them, and a
/// gradient over the page.
fn convert_glass(r: &Reader, d: &mut Draft) {
    const PANELS: [&str; 3] = ["#side-panel", "#guide-wrapper", "ytmusic-guide-renderer"];
    const MENUS: [&str; 2] = ["ytmusic-menu-popup-renderer", "tp-yt-paper-listbox"];
    if let Some(px) = r.glass(&PANELS) {
        d.layout.push(format!("panel_blur = {}", num(px)));
        let solid = r.surface(&[], &PANELS).filter(|c| c.a < 250);
        if let (Some(c), None) = (solid, &d.backdrop) {
            let a = (f32::from(c.a) / 255.0).max(0.3);
            d.layout.push(format!("panel_opacity = {}", num(a)));
        }
    }
    if let Some(px) = r.glass(&MENUS) {
        let a = r
            .surface(&["--yt-spec-menu-background"], &MENUS)
            .map_or(0.7, |c| f32::from(c.a) / 255.0);
        d.layout
            .push(format!("menu_opacity = {}", num(a.clamp(0.5, 1.0))));
        d.layout.push(format!("menu_blur = {}", num(px)));
    }
    if d.backdrop.is_none() {
        d.gradient = r.last(
            &[
                "body",
                "html",
                "ytmusic-app",
                "ytmusic-app-layout",
                "#layout",
            ],
            &["background", "background-image"],
            css::gradient,
        );
    }
}

fn convert_controls(r: &Reader, d: &mut Draft) {
    let is = |names: &[String], any: &[&str]| names.iter().any(|n| any.contains(&n.as_str()));
    let fill = |c: Rgba| {
        if c.a == 0 {
            quoted("none")
        } else {
            quoted(&c.to_hex())
        }
    };
    let icon_button = |names: &[String]| {
        is(
            names,
            &[
                "yt-icon-button",
                ".yt-spec-button-shape-next",
                ".ytspecbuttonshapenexthost",
            ],
        )
    };
    let nav = |s: &str| s.contains("guide-entry");
    let picked = |s: &str| {
        [
            "[active]",
            "[is-selected]",
            "aria-selected",
            "aria-current",
            ".iron-selected",
        ]
        .iter()
        .any(|w| s.contains(w))
    };
    let chip = |s: &str| s.contains("chip-cloud-chip") && !s.contains("queue-header");
    let found = [
        (
            "button_hover",
            r.hover_fill(|s, n| s.contains("player-bar") && icon_button(n))
                .or_else(|| r.hover_fill(|s, n| !chip(s) && icon_button(n))),
        ),
        (
            "play_hover",
            r.hover_fill(|_, n| is(n, &["#play-pause-button"])),
        ),
        (
            "row_hover",
            r.hover_fill(|s, n| {
                !s.contains("search-box")
                    && is(
                        n,
                        &[
                            "ytmusic-responsive-list-item-renderer",
                            "ytmusic-player-queue-item",
                        ],
                    )
            }),
        ),
        (
            "card_hover",
            r.hover_fill(|_, n| is(n, &["ytmusic-two-row-item-renderer"])),
        ),
        ("nav_hover", r.hover_fill(|s, _| nav(s) && !picked(s))),
        (
            "nav_selected",
            r.fill(|s| nav(s) && picked(s) && !css::is_state(s)),
        ),
        (
            "chip",
            r.fill(|s| chip(s) && !picked(s) && !css::is_state(s)),
        ),
        ("chip_hover", r.hover_fill(|s, _| chip(s) && !picked(s))),
        (
            "chip_selected",
            r.fill(|s| chip(s) && picked(s) && !css::is_state(s)),
        ),
    ];
    for (key, c) in found {
        // A picked item with no fill of its own shows by other means
        // there (its label's color): the app's fill says it here.
        let picked = matches!(key, "nav_selected" | "chip_selected" | "play_hover");
        if let Some(c) = c.filter(|c| !picked || c.a > 0) {
            d.controls.insert(key, fill(c));
        }
    }
    // A line around the bar or the panels.
    let line = r
        .line(&["ytmusic-player-bar"])
        .or_else(|| r.line(&["#side-panel", "#guide-wrapper"]));
    if let Some((w, c)) = line {
        let under = d.colors.get("window").copied().unwrap_or(PAGE);
        d.shape.insert("border", w.clamp(1.0, 2.0).round());
        d.colors.insert("outline_strong", over(c, under));
    }
}

fn convert_lyrics(r: &Reader, d: &mut Draft) {
    const LINE: [&str; 3] = [".blyrics-container", ".blyrics--line", ".blyrics--word"];
    let lyrics = &mut d.lyrics;

    let size = r
        .lyric("line", "font-size")
        .and_then(|v| css::length(&v))
        .or_else(|| r.var(&["--blyrics-font-size"], css::length));
    if let Some(px) = size.filter(|px| *px > 0.0) {
        lyrics.insert("size", num(lyric_size(px)));
    }

    let plain = |v: &str| v.trim().parse::<f32>().ok().filter(|n| *n > 0.0);
    let rest = r
        .lyric("line", "scale")
        .and_then(|v| plain(&v))
        .or_else(|| r.var(&["--blyrics-scale"], plain));
    let active = r
        .lyric("line:active", "scale")
        .and_then(|v| plain(&v))
        .or_else(|| r.var(&["--blyrics-active-scale"], plain));
    if rest.is_some() || active.is_some() {
        let scale = active.unwrap_or(1.0) / rest.unwrap_or(1.0);
        lyrics.insert("active_scale", num(scale.clamp(1.0, 1.4)));
    }

    // One weight for every line unless the current one has its own.
    let w = r
        .lyric("line", "font-weight")
        .and_then(|v| weight(&v))
        .or_else(|| r.var(&["--blyrics-font-weight"], weight));
    let active_w = r
        .lyric("line:active", "font-weight")
        .and_then(|v| weight(&v))
        .or(w);
    for (key, w) in [("weight", w), ("active_weight", active_w)] {
        let w = w.unwrap_or(THEIR_LYRIC_WEIGHT).clamp(100.0, 900.0);
        d.lyric_weights.insert(key, w as u16);
    }

    // Their unsung color is the sung one faded, or another color.
    let visible = |v: &str| css::color(v).filter(|c| c.a > 0);
    let sung = r
        .lyric("line:active", "color")
        .or_else(|| r.lyric("word", "active-color"))
        .or_else(|| r.lyric("word", "fill"))
        .and_then(|v| visible(&v))
        .or_else(|| r.var(&["--blyrics-lyric-active-color"], visible));
    let unsung = r
        .lyric("line", "color")
        .and_then(|v| visible(&v))
        .or_else(|| r.var(&["--blyrics-lyric-inactive-color"], visible));
    let rgb = |c: Rgba| (c.r, c.g, c.b);
    // White lyrics on a dark page are the app's own text color.
    let own = |c: Rgba| !d.light && rgb(c) == (255, 255, 255);
    if let Some(c) = sung.filter(|c| !own(*c)) {
        lyrics.insert("active_color", quoted(&Rgba { a: 255, ..c }.to_hex()));
    }
    if let Some(c) = unsung {
        if sung.map_or(!own(c), |s| rgb(s) != rgb(c)) {
            lyrics.insert("color", quoted(&Rgba { a: 255, ..c }.to_hex()));
        }
    }
    let fade = unsung.map(|c| f32::from(c.a) / 255.0);

    // Opacity by distance, sung and upcoming lines apart.
    let list = |side: &str| {
        r.lyric(side, "opacity")
            .or_else(|| r.lyric("line focus", "opacity"))
            .and_then(|v| stops(&v))
    };
    let upcoming = list("line focus after").or_else(|| {
        let v = r.var(&["--next-lyrics-visibility"], plain)?;
        Some(vec![1.0, v])
    });
    let past = list("line focus before").or_else(|| {
        let v = r.var(&["--previous-lyrics-visibility"], plain)?;
        Some(vec![1.0, v])
    });
    let f = fade.unwrap_or(1.0);
    if fade.is_some_and(|f| f < 1.0) || upcoming.is_some() {
        let stop = |i: usize| {
            upcoming
                .as_ref()
                .and_then(|l| l.get(i).or(l.last()))
                .copied()
                .unwrap_or(1.0)
        };
        let far = upcoming.as_ref().map_or(1.0, |l| stop(l.len() - 1));
        // Theirs are big letters over a dark page: keep a floor.
        lyrics.insert("opacity", num((stop(1) * f).clamp(0.35, 1.0)));
        lyrics.insert("far_opacity", num((far * f).clamp(0.25, 1.0)));
    }
    if let Some(v) = past.as_ref().and_then(|l| l.last()) {
        lyrics.insert("sung_opacity", num((v * f).clamp(0.0, 1.0)));
    } else if let Some(v) = r.sung_line_opacity() {
        lyrics.insert("sung_opacity", num((v * f).clamp(0.0, 1.0)));
    }
    if let Some(px) = r.line_blur() {
        lyrics.insert(
            "blur",
            num((px * BLUR_SCALE).clamp(0.3, LyricsLook::MAX_BLUR)),
        );
    }
    if let Some(f) = fade.filter(|f| *f < 1.0) {
        lyrics.insert("rest_opacity", num(f.clamp(0.25, 1.0)));
    }

    let gap = r.lyric("line", "gap").and_then(|v| css::length(&v));
    if let Some(px) = gap {
        let spacing = LyricsLook::DEFAULT.spacing * px / (THEIR_LINE_GAP_EM * 16.0);
        lyrics.insert("spacing", num(spacing.clamp(12.0, 80.0).round()));
    }
    let side = |v: &str| match v.trim() {
        "left" | "start" => Some("left"),
        "center" => Some("center"),
        "right" | "end" => Some("right"),
        _ => None,
    };
    if let Some(a) = r
        .lyric("line", "align")
        .and_then(|v| side(&v))
        .or_else(|| r.last(&LINE, &["text-align"], side))
    {
        lyrics.insert("align", quoted(a));
    }
    let glide = r
        .lyric("scroll active", "duration")
        .or_else(|| r.lyric("scroll", "duration"))
        .and_then(|v| css::time_ms(&v))
        .or_else(|| r.var(&["--blyrics-lyric-scroll-duration"], css::time_ms));
    if let Some(ms) = glide.filter(|ms| *ms > 0.0) {
        lyrics.insert("glide_ms", num(ms.clamp(150.0, 1200.0).round()));
    }
}

/// The app's lyric size for one of theirs: bigger ones grow slower, so
/// a few words still fit on a line.
fn lyric_size(px: f32) -> f32 {
    (LYRIC_SIZE * (px / THEIR_LYRIC_PX).powf(0.65)).clamp(0.9, 2.2)
}

/// A TOML string (names come from strangers: no quotes, no escapes, no
/// line breaks).
fn quoted(s: &str) -> String {
    let clean: String = s
        .chars()
        .filter(|c| !c.is_control())
        .map(|c| match c {
            '"' => '\'',
            '\\' => '/',
            c => c,
        })
        .take(200)
        .collect();
    format!("\"{}\"", clean.trim())
}

impl Draft {
    /// The theme file: `source` names the original in a comment,
    /// `found` is what could be had for it.
    #[must_use]
    pub fn to_toml(&self, name: &str, source: &str, found: &Found) -> String {
        let write = |colors: &BTreeMap<&'static str, Rgba>,
                     controls: &BTreeMap<&'static str, String>,
                     lyrics: &BTreeMap<_, String>| {
            let source = quoted(source);
            let mut out = format!(
                "# Converted from the Better Lyrics theme {}: edit freely.\nname = {}\nbase = \"{}\"\n",
                source.trim_matches('"'),
                quoted(name),
                if self.light { Base::Light } else { Base::Dark }.key(),
            );
            if self.accent_from_art {
                out.push_str("accent_from_art = true\n");
            }

            let mut section = |name: &str, lines: Vec<String>| {
                if !lines.is_empty() {
                    out.push_str(&format!("\n[{name}]\n{}\n", lines.join("\n")));
                }
            };
            section(
                "colors",
                colors
                    .iter()
                    .map(|(k, v)| format!("{k} = \"{}\"", v.to_hex()))
                    .collect(),
            );
            let mut shape = self.shape.clone();
            shape.entry("art").or_insert(THEIR_ART_RADIUS);
            section(
                "shape",
                shape.iter().map(|(k, v)| format!("{k} = {v}")).collect(),
            );
            let mut font = font_lines(&found.font, "");
            font.push("heading_size = 1.6".into());
            font.push("heading_weight = 700".into());
            section("font", font);
            let image = |key: &str, name: &Option<String>| {
                name.as_ref().map(|n| format!("{key} = {}", quoted(n)))
            };
            section(
                "images",
                image("background", &found.background)
                    .into_iter()
                    .chain(image("icons", &found.icons))
                    .collect(),
            );
            let mut layout = Vec::new();
            if self.no_glow {
                layout.push("glow = 0.0".to_string());
            }
            if let Some((strength, panels)) = self.backdrop {
                layout.push(format!("cover_backdrop = {strength:.2}"));
                layout.push(format!("panel_opacity = {panels:.2}"));
            }
            if self.player_on_top {
                layout.push("player = \"top\"".into());
            }
            layout.extend(self.layout.iter().cloned());
            section("layout", layout);
            if let Some(g) = &self.gradient {
                let colors: Vec<String> = g
                    .colors
                    .iter()
                    .take(Glow::MAX_COLORS)
                    .map(|c| quoted(&c.to_hex()))
                    .collect();
                let mut glow = vec![
                    format!("colors = [{}]", colors.join(", ")),
                    "position = \"full\"".into(),
                    "pages = \"all\"".into(),
                ];
                if g.radial {
                    glow.push("style = \"radial\"".into());
                    glow.push("center = [0.5, 0.5]".into());
                } else {
                    glow.push(format!("angle = {}", num(g.angle)));
                }
                section("glow", glow);
            }
            let song = r#"["art", "title", "like"]"#;
            // The mini player and casting have no button on their page;
            // they keep theirs here.
            let (left, center, right) = match (self.centered_bar, self.modes_inside) {
                (true, true) => (
                    song,
                    r#"["shuffle", "prev", "play", "next", "repeat"]"#,
                    r#"["volume", "cast", "mini_player", "lyrics"]"#,
                ),
                (true, false) => (
                    song,
                    r#"["prev", "play", "next"]"#,
                    r#"["volume", "repeat", "shuffle", "cast", "mini_player", "lyrics"]"#,
                ),
                _ => (
                    r#"["prev", "play", "next", "time"]"#,
                    song,
                    r#"["volume", "repeat", "shuffle", "cast", "mini_player", "lyrics"]"#,
                ),
            };
            let right = if self.centered_bar && !self.seek_inside {
                right.replacen('[', "[\"time\", ", 1)
            } else {
                right.to_string()
            };
            let seek = match (self.seek_inside, self.seek_above) {
                (true, true) => "above",
                (true, false) => "center",
                _ => "edge",
            };
            let mut bar = vec![
                format!("left = {left}"),
                format!("center = {center}"),
                format!("right = {right}"),
                format!("seek = \"{seek}\""),
            ];
            if self.seek_inside {
                // Theirs only shows under the pointer.
                bar.push("seek_knob = false".into());
            }
            bar.extend(self.bar.iter().cloned());
            if !self.filled_play {
                bar.push("play = \"plain\"".into());
            }
            if self.song_card {
                bar.push("song = \"card\"".into());
            }
            section("player_bar", bar);
            // Covers hold still there, and cards have no box.
            let mut picture = self.picture.clone();
            picture.insert("moving", "false".into());
            section(
                "backdrop",
                picture.iter().map(|(k, v)| format!("{k} = {v}")).collect(),
            );
            section(
                "controls",
                controls.iter().map(|(k, v)| format!("{k} = {v}")).collect(),
            );
            let mut np = self.now_playing.clone();
            np.insert("info", "false".into());
            section(
                "now_playing",
                np.iter().map(|(k, v)| format!("{k} = {v}")).collect(),
            );
            section(
                "lyrics",
                lyrics
                    .iter()
                    .map(|(k, v)| format!("{k} = {v}"))
                    .chain(self.lyric_weights.iter().map(|(k, v)| format!("{k} = {v}")))
                    .chain(font_lines(&found.lyrics_font, "font_"))
                    .collect(),
            );
            out
        };
        // Resolve once, then write the values the readability rules
        // settled on, so the file loads without warnings.
        let mut lyrics = self.lyrics.clone();
        // What a theme leaves alone is the extension's own look.
        for (key, v) in [("size", LYRIC_SIZE), ("active_scale", 1.05)] {
            lyrics.entry(key).or_insert_with(|| format!("{v:?}"));
        }
        let mut controls = self.controls.clone();
        controls.insert("card", quoted("none"));
        controls
            .entry("chip")
            .or_insert_with(|| quoted(if self.light { "#0000000D" } else { "#FFFFFF1A" }));
        let first = write(&self.colors, &controls, &lyrics);
        let Ok(t) = theme::parse("draft", &first, Format::Toml) else {
            return first;
        };
        let colors = self
            .colors
            .iter()
            .map(|(k, v)| (*k, t.palette.get(k).unwrap_or(*v)))
            .collect();
        for (key, c) in [
            ("color", t.style.lyrics.color),
            ("active_color", t.style.lyrics.active_color),
        ] {
            if let (Some(slot), Some(c)) = (lyrics.get_mut(key), c) {
                *slot = quoted(&c.to_hex());
            }
        }
        // Fills the theme's own text cannot be read on stay the app's.
        controls.retain(|k, _| t.style.controls.get(k).is_some());
        write(&colors, &controls, &lyrics)
    }
}

/// File name of an imported theme's card picture.
#[must_use]
pub fn preview_name(id: &str) -> String {
    format!("{id}-preview.jpg")
}

/// A theme file with a top-level line added (before the first section,
/// where such keys go): its `preview` or `author`.
#[must_use]
pub fn with_line(toml: &str, key: &str, value: &str) -> String {
    let line = format!("{key} = {}\n", quoted(value));
    match toml.find("\n[") {
        Some(at) => format!("{}{line}{}", &toml[..at], &toml[at..]),
        None => format!("{toml}{line}"),
    }
}

/// What could be had of the files a theme asks for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Found {
    pub font: FontChoice,
    pub lyrics_font: FontChoice,
    pub background: Option<String>,
    /// Folder of the theme's own icons.
    pub icons: Option<String>,
}

/// The `family` / `file` line of a font, its key prefixed.
fn font_lines(font: &FontChoice, prefix: &str) -> Vec<String> {
    match font {
        FontChoice::App => Vec::new(),
        FontChoice::Family(f) => vec![format!("{prefix}family = {}", quoted(f))],
        FontChoice::Files(files) => {
            let names: Vec<String> = files.iter().map(|f| quoted(f)).collect();
            vec![format!("{prefix}file = [{}]", names.join(", "))]
        }
    }
}

/// A file to place beside the theme.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetFile {
    /// Folder it goes in (the theme's icons), else the themes folder.
    pub folder: Option<String>,
    pub name: String,
    pub bytes: Vec<u8>,
}

/// A theme ready to be written into the themes folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Imported {
    /// File stem of the theme.
    pub id: String,
    pub toml: String,
    pub files: Vec<AssetFile>,
}

/// One theme of the Better Lyrics store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreTheme {
    pub id: String,
    pub title: String,
    /// Author names, comma separated (may be empty).
    pub creators: String,
    /// File name of its first screenshot in the store.
    pub image: Option<String>,
}

impl StoreTheme {
    /// Theme id in the themes folder: never one of the app's own.
    #[must_use]
    pub fn local_id(&self) -> String {
        theme::sanitize_id(&format!("better-lyrics-{}", self.id))
    }

    /// Title and authors, for the picker and the file's comment.
    #[must_use]
    pub fn credit(&self) -> String {
        if self.creators.is_empty() {
            self.title.clone()
        } else {
            format!("{} by {}", self.title, self.creators)
        }
    }

    /// What a stylesheet on disk is called: from the `metadata.json`
    /// of its theme folder, else its file name (or the folder's, for a
    /// bare `style.css`).
    #[must_use]
    pub fn of_file(path: &std::path::Path) -> StoreTheme {
        let name =
            |p: Option<&std::ffi::OsStr>| p.and_then(|n| n.to_str()).unwrap_or("theme").to_string();
        let stem = name(path.file_stem());
        if !stem.eq_ignore_ascii_case("style") {
            return store_theme(&stem, None);
        }
        let folder = path.parent();
        let meta = folder
            .map(|d| d.join("metadata.json"))
            .filter(|m| std::fs::metadata(m).is_ok_and(|m| m.len() <= MAX_METADATA_BYTES as u64))
            .and_then(|m| std::fs::read_to_string(m).ok());
        store_theme(&name(folder.and_then(|d| d.file_name())), meta.as_deref())
    }
}

/// Largest `metadata.json` read.
const MAX_METADATA_BYTES: usize = 64 * 1024;

/// Ids are path parts of an address: letters, digits, `-` and `_`.
fn valid_store_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

/// Theme ids of the store's `index.lock.json`.
#[cfg_attr(not(feature = "http"), allow(dead_code))]
fn store_ids(index: &str) -> Option<Vec<String>> {
    let v: serde_json::Value = serde_json::from_str(index).ok()?;
    Some(
        v.get("themes")?
            .as_array()?
            .iter()
            .filter_map(|t| t.get("id")?.as_str())
            .filter(|id| valid_store_id(id))
            .take(500)
            .map(str::to_string)
            .collect(),
    )
}

/// A store entry from its `metadata.json` (its id as the title when
/// that is missing or unreadable).
#[cfg_attr(not(feature = "http"), allow(dead_code))]
fn store_theme(id: &str, metadata: Option<&str>) -> StoreTheme {
    let v: serde_json::Value = metadata
        .and_then(|m| serde_json::from_str(m).ok())
        .unwrap_or_default();
    let clean = |s: &str| {
        let s: String = s.chars().filter(|c| !c.is_control()).take(80).collect();
        s.trim().to_string()
    };
    StoreTheme {
        id: id.to_string(),
        title: v
            .get("title")
            .and_then(|t| t.as_str())
            .map(clean)
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| crate::winamp::skin_name(id)),
        creators: v
            .get("creators")
            .and_then(|c| c.as_array())
            .map(|c| {
                c.iter()
                    .filter_map(|n| n.as_str())
                    .take(3)
                    .map(clean)
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default(),
        image: v.get("images").and_then(|i| i.as_array()).and_then(|i| {
            i.iter()
                .filter_map(|n| n.as_str())
                .find(|n| {
                    is_bare_name(n, &PREVIEW_EXTENSIONS)
                        && n.chars()
                            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
                })
                .map(str::to_string)
        }),
    }
}

/// Screenshot types of the store the app can show.
#[cfg_attr(not(feature = "http"), allow(dead_code))]
const PREVIEW_EXTENSIONS: [&str; 4] = IMAGE_EXTENSIONS;

#[cfg(feature = "http")]
pub(crate) mod http {
    use super::*;
    use crate::theme_style::{FONT_EXTENSIONS, MAX_FONT_BYTES, MAX_IMAGE_BYTES};
    use std::time::Duration;

    const STORE: &str = "https://raw.githubusercontent.com/better-lyrics/themes/master";
    const TIMEOUT: Duration = Duration::from_secs(30);
    const MAX_INDEX_BYTES: usize = 4 * 1024 * 1024;
    const MAX_FONT_SHEET_BYTES: usize = 1024 * 1024;
    /// Font weights fetched: body, medium and bold text.
    const WEIGHTS: [u16; 3] = [400, 500, 700];

    pub(crate) fn client() -> Result<reqwest::Client, String> {
        crate::net::client_builder()
            .timeout(TIMEOUT)
            // An allowed host must not hand the request to another.
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| e.to_string())
    }

    /// A GET of at most `cap` bytes; `Ok(None)` when there is no such
    /// file.
    pub(crate) async fn get(
        client: &reqwest::Client,
        url: &str,
        cap: usize,
    ) -> Result<Option<Vec<u8>>, String> {
        crate::net::check()?;
        let mut res = client
            .get(url)
            .send()
            .await
            .map_err(|e| e.without_url().to_string())?;
        if res.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !res.status().is_success() {
            return Err(format!("the server answered {}", res.status()));
        }
        let mut out = Vec::new();
        while let Some(chunk) = res.chunk().await.map_err(|e| e.without_url().to_string())? {
            if out.len() + chunk.len() > cap {
                return Err("the file is too large".into());
            }
            out.extend_from_slice(&chunk);
        }
        Ok(Some(out))
    }

    fn utf8(bytes: Vec<u8>) -> String {
        String::from_utf8_lossy(&bytes).into_owned()
    }

    /// A file address on one of the [`ASSET_HOSTS`].
    pub(super) fn asset_allowed(url: &str) -> bool {
        reqwest::Url::parse(url).is_ok_and(|u| {
            u.scheme() == "https"
                && u.port().is_none()
                && u.username().is_empty()
                && u.host_str().is_some_and(|h| ASSET_HOSTS.contains(&h))
        })
    }

    async fn fetch_entry(client: &reqwest::Client, id: &str) -> StoreTheme {
        let url = format!("{STORE}/themes/{id}/metadata.json");
        let meta = get(client, &url, MAX_METADATA_BYTES).await.ok().flatten();
        store_theme(id, meta.map(utf8).as_deref())
    }

    /// Every theme of the store, by title.
    pub async fn fetch_store() -> Result<Vec<StoreTheme>, String> {
        let client = client()?;
        let index = get(
            &client,
            &format!("{STORE}/index.lock.json"),
            MAX_INDEX_BYTES,
        )
        .await?
        .ok_or("the theme list is missing")?;
        let ids = store_ids(&utf8(index)).ok_or("the theme list could not be read")?;
        let mut out = Vec::with_capacity(ids.len());
        for batch in ids.chunks(12) {
            let mut jobs = tokio::task::JoinSet::new();
            for id in batch {
                let (id, client) = (id.clone(), client.clone());
                jobs.spawn(async move { fetch_entry(&client, &id).await });
            }
            while let Some(done) = jobs.join_next().await {
                out.extend(done.ok());
            }
        }
        out.sort_by_key(|t| t.title.to_lowercase());
        Ok(out)
    }

    /// Download a store theme and convert it.
    pub async fn import_store(id: String, installed: Vec<String>) -> Result<Imported, String> {
        if !valid_store_id(&id) {
            return Err("unknown theme".into());
        }
        let client = client()?;
        let base = format!("{STORE}/themes/{id}");
        let mut style = None;
        for file in ["style.rics", "style.css"] {
            style = get(&client, &format!("{base}/{file}"), MAX_STYLE_BYTES).await?;
            if style.is_some() {
                break;
            }
        }
        let style = utf8(style.ok_or("there is no such theme")?);
        let theme = fetch_entry(&client, &id).await;
        let image = theme.image.clone();
        let (got, picture) = tokio::join!(import_style(style, theme, installed), async {
            store_preview(&id, image.as_deref()?).await.ok()
        });
        let mut got = got?;
        if let Some(bytes) = picture {
            let name = preview_name(&got.id);
            got.toml = with_line(&got.toml, "preview", &name);
            got.files.push(AssetFile {
                folder: None,
                name,
                bytes,
            });
        }
        Ok(got)
    }

    /// Largest store screenshot fetched.
    const MAX_PREVIEW_BYTES: usize = 25 * 1024 * 1024;

    /// A store theme's screenshot (`image` is its entry's file name).
    pub async fn store_preview(id: &str, image: &str) -> Result<Vec<u8>, String> {
        if !valid_store_id(id) || !is_bare_name(image, &PREVIEW_EXTENSIONS) {
            return Err("unknown picture".into());
        }
        let url = format!("{STORE}/themes/{id}/images/{image}");
        get(&client()?, &url, MAX_PREVIEW_BYTES)
            .await?
            .ok_or_else(|| "the picture is missing".into())
    }

    /// Convert a stylesheet and fetch the font and picture it names.
    /// One that cannot be had is left out, never a failed import.
    pub async fn import_style(
        style: String,
        theme: StoreTheme,
        installed: Vec<String>,
    ) -> Result<Imported, String> {
        let id = theme.local_id();
        // Parsing is quick but the file is a stranger's: off the UI.
        let draft = tokio::task::spawn_blocking(move || convert(&style))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
        let client = client()?;
        let mut files;
        let faces = fetch_faces(&client, &draft).await;
        let their_font = [THEIR_LYRIC_FONT.to_string()];
        let lyric_families: &[String] = if draft.own_lyric_font {
            &draft.lyric_families
        } else {
            &their_font
        };
        let mut found = Found::default();
        let page_family;
        (page_family, found.font, files) = fetch_font(
            &client,
            &faces,
            &draft.page_families,
            &WEIGHTS,
            &id,
            &installed,
        )
        .await;
        // Lyrics in the page's font need no font of their own.
        let same = |f: &String| {
            page_family
                .as_deref()
                .is_some_and(|p| p.eq_ignore_ascii_case(f))
        };
        if !lyric_families.first().is_some_and(same) && lyric_families != draft.page_families {
            let mut weights: Vec<u16> = draft.lyric_weights.values().copied().collect();
            weights.push(WEIGHTS[0]);
            let (_, font, more) = fetch_font(
                &client,
                &faces,
                lyric_families,
                &weights,
                &format!("{id}-lyrics"),
                &installed,
            )
            .await;
            found.lyrics_font = font;
            files.extend(more);
        }
        if let Some(url) = draft.background.as_deref().filter(|u| asset_allowed(u)) {
            let ext = url.rsplit('.').next().unwrap_or("png").to_ascii_lowercase();
            if let Ok(Some(bytes)) = get(&client, url, MAX_IMAGE_BYTES as usize).await {
                let name = format!("{id}.{ext}");
                found.background = Some(name.clone());
                files.push(AssetFile {
                    folder: None,
                    name,
                    bytes,
                });
            }
        }
        if !draft.icons.is_empty() {
            let folder = format!("{id}-icons");
            files.extend(draft.icons.iter().map(|(name, svg)| AssetFile {
                folder: Some(folder.clone()),
                name: format!("{name}.svg"),
                bytes: svg.clone().into_bytes(),
            }));
            found.icons = Some(folder);
        }
        let mut toml = draft.to_toml(&theme.title, &theme.credit(), &found);
        if !theme.creators.is_empty() {
            toml = with_line(&toml, "author", &theme.creators);
        }
        Ok(Imported { toml, id, files })
    }

    /// Every font file the theme names, in its own sheet or in the font
    /// stylesheets it imports.
    async fn fetch_faces(client: &reqwest::Client, draft: &Draft) -> Vec<Face> {
        let mut found = draft.faces.clone();
        if !(draft.page_families.is_empty() && draft.lyric_families.is_empty()) {
            let sheets = draft.font_sheets.iter().filter(|u| asset_allowed(u));
            for url in sheets.take(4) {
                if let Ok(Some(sheet)) = get(client, url, MAX_FONT_SHEET_BYTES).await {
                    found.extend(css::parse(&utf8(sheet)).iter().flat_map(faces));
                }
            }
        }
        found.retain(|f| asset_allowed(&f.url));
        found
    }

    /// The files of a font the theme only names, from the free font
    /// libraries: on its web page it is simply installed.
    async fn library_faces(client: &reqwest::Client, family: &str) -> Vec<Face> {
        let plain = |c: char| c.is_ascii_alphanumeric() || c == ' ';
        if family.is_empty() || family.len() > 60 || !family.chars().all(plain) {
            return Vec::new();
        }
        let google = family.replace(' ', "+");
        let share = family.to_ascii_lowercase().replace(' ', "-");
        for url in [
            format!("https://fonts.googleapis.com/css2?family={google}:wght@400;500;700"),
            format!("https://api.fontshare.com/v2/css?f[]={share}@400,500,700,900"),
        ] {
            let Ok(Some(sheet)) = get(client, &url, MAX_FONT_SHEET_BYTES).await else {
                continue;
            };
            let mut found: Vec<Face> = css::parse(&utf8(sheet)).iter().flat_map(faces).collect();
            found.retain(|f| f.family.eq_ignore_ascii_case(family) && asset_allowed(&f.url));
            if !found.is_empty() {
                return found;
            }
        }
        Vec::new()
    }

    /// Families of a list looked up by name: the ones after are only
    /// stand-ins for them.
    const LOOKED_UP: usize = 3;

    /// The first of `families` that can be had: its files (named after
    /// `stem`), or the installed font. Names the family first.
    async fn fetch_font(
        client: &reqwest::Client,
        faces: &[Face],
        families: &[String],
        weights: &[u16],
        stem: &str,
        installed: &[String],
    ) -> (Option<String>, FontChoice, Vec<AssetFile>) {
        for (i, family) in families.iter().enumerate() {
            if installed.iter().any(|i| i.eq_ignore_ascii_case(family)) {
                return (
                    Some(family.clone()),
                    FontChoice::Family(family.clone()),
                    Vec::new(),
                );
            }
            let mut files: Vec<AssetFile> = Vec::new();
            let mut picked: Vec<Face> = pick_faces(faces, family, weights);
            if picked.is_empty() && i < LOOKED_UP {
                let looked_up = library_faces(client, family).await;
                picked = pick_faces(&looked_up, family, weights);
            }
            for face in picked {
                let Ok(Some(bytes)) = get(client, &face.url, MAX_FONT_BYTES as usize).await else {
                    continue;
                };
                // TrueType or OpenType, whatever the name says.
                let ext = match bytes.get(..4) {
                    Some([0, 1, 0, 0] | b"true") => FONT_EXTENSIONS[0],
                    Some(b"OTTO") => FONT_EXTENSIONS[1],
                    _ => continue,
                };
                files.push(AssetFile {
                    folder: None,
                    name: format!("{stem}-{}.{ext}", face.weight),
                    bytes,
                });
            }
            if !files.is_empty() {
                let names = files.iter().map(|f| f.name.clone()).collect();
                return (Some(family.clone()), FontChoice::Files(names), files);
            }
        }
        (None, FontChoice::App, Vec::new())
    }

    /// The face nearest to each of `weights`, each once.
    fn pick_faces(faces: &[Face], family: &str, weights: &[u16]) -> Vec<Face> {
        let mut out: Vec<Face> = Vec::new();
        for want in weights {
            let best = faces
                .iter()
                .filter(|f| f.family.eq_ignore_ascii_case(family))
                .min_by_key(|f| f.weight.abs_diff(*want));
            if let Some(f) = best {
                if out.iter().all(|o| o.weight != f.weight) {
                    out.push(f.clone());
                }
            }
        }
        out
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn assets_come_from_known_hosts_only() {
            assert!(asset_allowed("https://fonts.gstatic.com/s/a.ttf"));
            for bad in [
                "http://fonts.gstatic.com/a.ttf",
                "https://evil.example/a.ttf",
                "https://fonts.gstatic.com.evil.example/a.ttf",
                "https://fonts.gstatic.com:8443/a.ttf",
                "https://user@fonts.gstatic.com/a.ttf",
                "file:///etc/passwd",
                "x",
            ] {
                assert!(!asset_allowed(bad), "{bad}");
            }
        }

        #[test]
        fn one_file_per_weight() {
            let face = |weight, family: &str| Face {
                family: family.into(),
                weight,
                url: String::new(),
            };
            let all = [face(300, "A"), face(600, "A"), face(400, "B")];
            let got: Vec<u16> = pick_faces(&all, "a", &WEIGHTS)
                .iter()
                .map(|f| f.weight)
                .collect();
            assert_eq!(got, [300, 600]);
        }

        /// Every theme of the real store converts and loads cleanly.
        #[tokio::test]
        #[ignore = "network"]
        async fn live_store_themes_convert() {
            let store = fetch_store().await.unwrap();
            assert!(store.len() > 20);
            for theme in store {
                match import_store(theme.id.clone(), Vec::new()).await {
                    Ok(got) => {
                        let t = theme::parse(&got.id, &got.toml, Format::Toml).unwrap();
                        assert!(t.warnings.is_empty(), "{}: {:?}", theme.id, t.warnings);
                        let files: Vec<_> = got.files.iter().map(|f| &f.name).collect();
                        println!("--- {files:?}\n{}", got.toml);
                        // `YUTU_THEMES_OUT`: keep them, to look at with
                        // `YUTU_SNAPSHOT_THEME_DIR`.
                        if let Ok(out) = std::env::var("YUTU_THEMES_OUT") {
                            let out = std::path::Path::new(&out);
                            std::fs::write(out.join(format!("{}.toml", got.id)), &got.toml)
                                .unwrap();
                            for f in &got.files {
                                let at = out.join(f.folder.as_deref().unwrap_or_default());
                                std::fs::create_dir_all(&at).unwrap();
                                std::fs::write(at.join(&f.name), &f.bytes).unwrap();
                            }
                        }
                    }
                    Err(e) => println!("--- {}: {e}", theme.id),
                }
            }
        }
    }
}

#[cfg(feature = "http")]
pub use http::{fetch_store, import_store, import_style, store_preview};

#[cfg(test)]
mod tests {
    use super::*;

    fn load(style: &str) -> theme::Theme {
        let toml = convert(style)
            .unwrap()
            .to_toml("T", "T by someone", &Found::default());
        let t = theme::parse("t", &toml, Format::Toml).unwrap();
        assert!(t.warnings.is_empty(), "{:?}\n{toml}", t.warnings);
        t
    }

    #[test]
    fn page_colors_and_shapes() {
        let t = load(
            ":root { --brand: #7c5cff; --ytmusic-background: #101020;
                --yt-spec-call-to-action: var(--brand);
                --ytmusic-text-primary: #eeeeff;
                --ytmusic-player-bar-background: rgba(255, 255, 255, 0.1); }
             ytmusic-search-box { border-radius: 4px; }
             ytmusic-search-box:hover { border-radius: 9px; }
             #player.ytmusic-player-page { border-radius: 4rem; }
             ytmusic-menu-popup-renderer { background: #ffffff; }",
        );
        let hex = |k: &str| t.palette.get(k).unwrap().to_hex();
        assert_eq!(t.base, Base::Dark);
        assert_eq!(hex("window"), "#101020");
        assert_eq!(hex("accent"), "#7C5CFF");
        assert_eq!(hex("text"), "#EEEEFF");
        // See-through: the page shows under it.
        assert_eq!(hex("player_bar"), "#282837");
        assert_ne!(hex("menu"), "#FFFFFF", "a light menu on a dark page");
        assert_eq!(t.style.shape.field, 4.0);
        assert_eq!(t.style.shape.art, 16.0);
    }

    #[test]
    fn lyrics_from_page_variables() {
        let t = load(
            ":root { --blyrics-font-size: calc(3rem * 1.1); --blyrics-font-weight: 600;
                --blyrics-lyric-active-color: #ffcc99;
                --blyrics-lyric-inactive-color: color(from var(--blyrics-lyric-active-color) display-p3 r g b / 0.3);
                --blyrics-lyric-scroll-duration: 0.4s; }
             .blyrics-container { text-align: center; }",
        );
        let l = t.style.lyrics;
        assert_eq!((l.size, l.weight, l.active_weight), (1.49, 600, 600));
        assert_eq!(l.active_color, Rgba::parse("#FFCC99"));
        assert_eq!(l.color, None, "the same color, only fainter");
        assert_eq!((l.opacity, l.rest_opacity), (0.35, 0.3));
        assert_eq!(l.glide_ms, 400.0);
        assert_eq!(l.align, Some(crate::theme_style::LyricsAlign::Center));
    }

    #[test]
    fn lyrics_from_the_native_block() {
        let t = load(
            "$accent: #ffb9a4;
             @lyrics {
               line { font-size: responsive(3rem, 1400px 4rem); font-weight: 500; color: #d6bec6;
                 align: start; scale: 0.96; gap: 0.35em;
                 focus { opacity: 1 0.8 0.55 0.35; before { opacity: 1 0.6 0.5; } } }
               line:active { color: $accent; scale: 1; }
               scroll { duration: 650ms; }
               when fullscreen { line { font-size: 9rem; } }
             }",
        );
        let l = t.style.lyrics;
        assert_eq!(l.size, 1.69);
        assert_eq!(l.active_color, Rgba::parse("#FFB9A4"));
        assert_eq!(l.color, Rgba::parse("#D6BEC6"));
        assert_eq!((l.opacity, l.far_opacity), (0.8, 0.35));
        assert_eq!(l.sung_opacity, Some(0.5));
        assert_eq!((l.spacing, l.glide_ms), (40.0, 650.0));
        assert!((l.active_scale - 1.04).abs() < 0.001);
    }

    #[test]
    fn unreadable_colors_are_settled_before_writing() {
        // `load` asserts that no warning is left.
        let t = load(
            ":root { --ytmusic-background: #200000; --yt-spec-call-to-action: #300000;
               --blyrics-lyric-active-color: #400000; }",
        );
        assert!(t.palette.accent.contrast(t.palette.window) >= 3.0);
        let c = t.style.lyrics.active_color.unwrap();
        assert!(c.contrast(t.palette.surface) >= theme::MIN_LYRIC_CONTRAST - 0.05);
    }

    #[test]
    fn fonts_by_preference() {
        let d = convert(
            r#"@import url("https://fonts.googleapis.com/css2?family=Inter");
               @font-face { font-family: "Mine"; font-weight: 700; src: url(https://raw.githubusercontent.com/a/b/c.woff2), url(https://raw.githubusercontent.com/a/b/c.otf); }
               @font-face { font-family: "Mine"; font-style: italic; src: url(https://raw.githubusercontent.com/a/b/i.otf); }
               :root { --blyrics-font-family: "Mine", Inter, system-ui, sans-serif; }"#,
        )
        .unwrap();
        assert!(d.page_families.is_empty());
        assert_eq!(d.lyric_families, ["Mine", "Inter"]);
        assert_eq!(d.faces.len(), 1);
        assert_eq!(d.faces[0].weight, 700);
        assert!(d.own_lyric_font);
        // The extension's own variable, and a wide cut left out.
        let wide = convert(
            r#"@font-face { font-family: "G"; font-stretch: expanded; src: url(//cdn.fontshare.com/g.ttf); }
               @font-face { font-family: "G"; font-stretch: normal; src: url(//cdn.fontshare.com/h.ttf); }
               * { font-family: "G", var(--noto-sans-universal), sans-serif; }"#,
        )
        .unwrap();
        assert_eq!(wide.page_families, ["G"]);
        let urls: Vec<&str> = wide.faces.iter().map(|f| f.url.as_str()).collect();
        assert_eq!(urls, ["https://cdn.fontshare.com/h.ttf"]);
        assert!(d.faces[0].url.ends_with("c.otf"));
        let found = Found {
            font: FontChoice::Family("Inter".into()),
            lyrics_font: FontChoice::Files(vec!["x-700.otf".into()]),
            background: Some("x.png".into()),
            icons: Some("x-icons".into()),
        };
        let t = theme::parse("x", &d.to_toml("X", "X", &found), Format::Toml).unwrap();
        assert!(t.warnings.is_empty(), "{:?}", t.warnings);
        assert_eq!(t.style.font, found.font);
        assert_eq!(t.style.lyrics_font, found.lyrics_font);
        assert_eq!(t.style.images.background, found.background);
    }

    #[test]
    fn untouched_parts_follow_the_page() {
        use crate::theme_style::{BarItem::*, FontChoice, SeekPos, TabsPos};
        let t = load(":root { --blyrics-font-size: 3rem; }");
        let s = &t.style;
        assert_eq!(s.player_bar.left, [Prev, Play, Next, Time]);
        assert_eq!(s.player_bar.center, [Art, Title, Like]);
        assert_eq!(s.player_bar.seek, SeekPos::Edge);
        // Buttons their page does not have stay.
        assert!(s.player_bar.has(Cast) && s.player_bar.has(MiniPlayer));
        assert!(s.player_bar.plain_play && !s.player_bar.song_card);
        assert_eq!(s.headings.weight, Some(700));
        assert!(!s.now_playing.info);
        assert_eq!((s.lyrics.size, s.lyrics.active_scale), (1.4, 1.05));
        assert_eq!(
            (s.layout.cover_backdrop, s.layout.panel_opacity),
            (0.0, 1.0)
        );
        assert_eq!(s.now_playing.tabs, TabsPos::Top);
        assert_eq!(s.font, FontChoice::App);
        // The page's file with a card picture still loads.
        let toml = with_line(
            &convert(":root { --blyrics-font-size: 3rem; }")
                .unwrap()
                .to_toml("T", "T", &Found::default()),
            "preview",
            &preview_name("t"),
        );
        let toml = with_line(&toml, "author", "Ann, \"B\"");
        let t = theme::parse("t", &toml, Format::Toml).unwrap();
        assert_eq!(t.preview.as_deref(), Some("t-preview.jpg"));
        assert_eq!(t.author.as_deref(), Some("Ann, 'B'"));
        assert!(t.warnings.is_empty());
    }

    #[test]
    fn player_page_and_bar() {
        let style = r#"* { font-family: "Mine", sans-serif !important; }
             ytmusic-player-page:before { opacity: 0.3; }
             ytmusic-player-page:not([video-mode]) #player.ytmusic-player-page { max-height: 400px; }
             .tabs-content.tp-yt-paper-tabs { position: absolute; bottom: 2rem; }
             .middle-controls.ytmusic-player-bar { background: rgba(255, 255, 255, 0.1); }
             #play-pause-button.ytmusic-player-bar { background: #fff; }
             .blyrics-container:not(.blyrics-user-scrolling)>.blyrics--line { filter: blur(9.5px); }
             .blyrics-container:not(.blyrics-user-scrolling)>.blyrics--active+.blyrics--line { filter: blur(2px); }
             .blyrics-container>.blyrics--line:has(~ .blyrics--active) { opacity: 0; }
             .next-button.ytmusic-player-bar div::before { background: url('data:image/svg+xml,%3Csvg viewBox="0 0 32 28"/%3E'); }
             .previous-button.ytmusic-player-bar div::before { transform: rotate(-180deg);
               background: url('data:image/svg+xml,%3Csvg viewBox="0 0 32 28"/%3E'); }"#;
        let d = convert(style).unwrap();
        assert_eq!(d.page_families, ["Mine"]);
        let icon = |n: &str| &d.icons.iter().find(|(k, _)| *k == n).unwrap().1;
        assert_eq!(icon("skip-forward"), r#"<svg viewBox="0 0 32 28"/>"#);
        assert!(icon("skip-back").contains("translate(16 14) rotate(180)"));
        let d = convert(&style.replace("rotate(-180deg)", "scaleX(-1)")).unwrap();
        let back = d.icons.iter().find(|(k, _)| *k == "skip-back").unwrap();
        assert!(back.1.contains("translate(16 14) scale(-1 1)"));
        let t = load(style);
        let s = &t.style;
        assert_eq!(s.now_playing.backdrop, 0.3);
        assert_eq!(s.now_playing.tabs, crate::theme_style::TabsPos::Bottom);
        assert_eq!(s.now_playing.cover, Some(400.0));
        assert!(s.player_bar.song_card && !s.player_bar.plain_play);
        assert_eq!(s.lyrics.sung_opacity, Some(0.0));
        assert_eq!(s.lyrics.blur, 1.2);
    }

    #[test]
    fn the_cover_behind_every_page() {
        let t = load(
            "#browse-page::before, ytmusic-player-page::before { background: var(--blyrics-background-img) !important; opacity: 0.6; }
             ytmusic-player-bar { background: rgba(0, 0, 0, 0.3); }",
        );
        assert_eq!(t.style.layout.cover_backdrop, 0.6);
        assert!((t.style.layout.panel_opacity - 0.3).abs() < 0.01);
        // A clear bar lets the player page's own cover through.
        let t = load(
            "ytmusic-player-bar { background: transparent; } #thumbnail { border-radius: 2px; }",
        );
        assert_eq!(t.style.layout.cover_backdrop, 0.7);
        // A color painted over it later wins.
        let t = load(
            "#browse-page::before { background: var(--blyrics-background-img); }
             #browse-page::before { background: #f7bfd8 !important; }",
        );
        assert_eq!(t.style.layout.cover_backdrop, 0.0);
        assert_eq!(t.palette.window.to_hex(), "#F7BFD8");
        assert_eq!(t.base, Base::Light);
        // One passing state is not the page.
        let t = load(
            "#layout[player-ui-state=\"MINIPLAYER\"]::before { background: var(--blyrics-background-img); }
             #thumbnail { border-radius: 2px; }",
        );
        assert_eq!(t.style.layout.cover_backdrop, 0.0);
    }

    #[test]
    fn playback_buttons_in_the_middle() {
        use crate::theme_style::{BarItem::*, SeekPos};
        let order = ".middle-controls.ytmusic-player-bar { order: 1; } #left-controls { order: 2; }
             #play-pause-button { background: #ffffff; color: #000; border-radius: 50%; }
             .ytmusic-chip-cloud-chip-renderer { border-radius: 2px; }";
        let t = load(order);
        let s = &t.style;
        assert_eq!(s.player_bar.left, [Art, Title, Like]);
        assert_eq!(s.player_bar.center, [Prev, Play, Next]);
        assert_eq!(s.player_bar.seek, SeekPos::Edge);
        assert!(!s.player_bar.plain_play);
        assert_eq!(s.shape.button, 20.0);
        assert_eq!(t.palette.play_button, Rgba::WHITE);
        assert_eq!(
            load(&order.replace("order: 2", "order: 0"))
                .style
                .player_bar
                .center,
            [Art, Title, Like]
        );
        let t = load(
            ".left-controls { grid-area: middlebutton !important; } .middle-controls { grid-area: start; }
             #progress-bar { grid-area: middle !important; }",
        );
        assert_eq!(t.style.player_bar.seek, SeekPos::Center);
        assert_eq!(
            t.style.player_bar.right,
            [Volume, Repeat, Shuffle, Cast, MiniPlayer, Lyrics]
        );
        // Shuffle and repeat moved over to the playback buttons.
        let t = load(&format!("{order} .shuffle {{ grid-area: shuffle; }}"));
        assert_eq!(
            t.style.player_bar.center,
            [Shuffle, Prev, Play, Next, Repeat]
        );
    }

    #[test]
    fn a_glass_bar_floating_over_the_page() {
        use crate::theme_style::SeekPos;
        // The bar by the slot it fills, its grid two rows high.
        let t = load(
            "ytmusic-app-layout > [slot=\"player-bar\"] { position: fixed; bottom: 8px;
               outline: 1px solid rgba(255, 255, 255, 0.1); background-color: rgba(5, 5, 5, 0.7);
               backdrop-filter: blur(16px); --calculated-paper-slider-height: 5px;
               grid-template-areas: \"start middle end\" \"start middlebutton end\" !important; }
             #layout[player-ui-state=\"PLAYER_PAGE_OPEN\"] > [slot=player-bar] { background: transparent; outline: none; }
             .left-controls { grid-area: middlebutton !important; } .middle-controls { grid-area: start; }
             #progress-bar.ytmusic-player-bar { grid-area: middle !important; --calculated-paper-slider-height: 5px; }",
        );
        let s = &t.style;
        assert!(s.player_bar.floating);
        assert_eq!(s.player_bar.opacity, Some(0.7));
        assert_eq!(s.player_bar.blur, 16.0);
        assert_eq!(s.player_bar.seek, SeekPos::Above);
        assert_eq!(s.player_bar.seek_height, Some(5.0));
        assert_eq!(s.player_bar.seek_knob, Some(false));
        assert_eq!(s.shape.border, 1.0);
        // The page's cover is not behind it: only the bar is clear.
        assert_eq!(s.layout.cover_backdrop, 0.0);
    }

    #[test]
    fn cover_picture_and_hover_fills() {
        let t = load(
            ":root { --b: blur(82px); }
             ytmusic-player-page::before { filter: brightness(70%) var(--b) saturate(1.25); }
             ytmusic-browse-response .background-gradient { display: none; }
             .content.ytmusic-player-page { flex-direction: row-reverse; }
             ytmusic-player-page #player { border-radius: 50%; }
             ytmusic-player-bar yt-icon-button:hover { background: transparent; }
             ytmusic-player-queue-item { &:hover { background-color: rgba(255,255,255,0.1); } }
             ytmusic-guide-entry-renderer[active] tp-yt-paper-item { background-color: white;
               &:hover { background-color: red; } }
             ytmusic-two-row-item-renderer:hover { background: white; }
             ytmusic-chip-cloud-chip-renderer:not([is-selected]) a { background: #ffffff20; }",
        );
        let s = &t.style;
        let b = &s.backdrop;
        assert_eq!(
            (b.blur, b.saturation, b.brightness),
            (Some(82.0), 1.25, 0.7)
        );
        assert!(!b.moving);
        assert_eq!(s.now_playing.backdrop, 1.0);
        assert_eq!(s.layout.glow, 0.0);
        assert!(s.now_playing.cover_right);
        assert!(s.now_playing.cover_radius.is_some_and(|r| r > 500.0));
        let c = &s.controls;
        assert_eq!(c.button_hover.map(|c| c.a), Some(0));
        assert_eq!(c.row_hover.map(Rgba::to_hex).as_deref(), Some("#FFFFFF1A"));
        assert_eq!(c.nav_selected, Some(Rgba::WHITE));
        assert_eq!(c.chip.map(Rgba::to_hex).as_deref(), Some("#FFFFFF20"));
        // Cards have no box there, and white text needs a dark one.
        assert_eq!((c.card.map(|c| c.a), c.card_hover), (Some(0), None));
    }

    #[test]
    fn a_grey_seek_bar_gives_way_to_a_named_accent() {
        let t = load(
            ":root { --x-accent: light-dark(#007aff, #5ac8f5); --paper-slider-active-color: #ffffffdd; }",
        );
        assert_eq!(t.palette.accent.to_hex(), "#5AC8F5");
        let t = load(":root { --paper-slider-active-color: #ffffff80; }");
        // White alone colors the line, not what plays.
        assert_eq!(t.palette.accent, Palette::DARK.accent);
        assert_eq!(t.style.player_bar.seek_color, Some(Rgba::WHITE));
    }

    #[test]
    fn glass_panels_menus_and_a_page_gradient() {
        use crate::theme_style::{GlowPages, GlowPlace};
        let t = load(
            "#side-panel { backdrop-filter: blur(20px); background: rgba(0, 0, 0, 0.4); }
             ytmusic-menu-popup-renderer { backdrop-filter: saturate(2) blur(900px); background: #11111180; }
             ytmusic-player-bar { background: #000; }
             body { background: linear-gradient(135deg, #102030 0%, rgb(64, 0, 64) 80%); }",
        );
        let l = &t.style.layout;
        assert_eq!((l.panel_blur, l.panel_opacity), (20.0, 0.4));
        assert_eq!((l.menu_blur, l.menu_opacity), (MAX_GLASS_BLUR, 0.5));
        assert_eq!(t.style.player_bar.opacity, Some(1.0));
        let g = &t.style.glow;
        assert_eq!(g.colors[0].map(Rgba::to_hex).as_deref(), Some("#102030"));
        assert_eq!(g.colors[1].map(Rgba::to_hex).as_deref(), Some("#400040"));
        assert_eq!(g.colors[2], None);
        assert_eq!(g.angle, Some(45.0));
        assert_eq!((g.place, g.pages), (GlowPlace::Full, GlowPages::All));
        assert_eq!(
            load("body { color: #fff; } #thumbnail { border-radius: 2px; }")
                .style
                .glow,
            Glow::DEFAULT
        );
    }

    #[test]
    fn only_plain_drawings_become_icons() {
        let ok = "data:image/svg+xml;utf8,<svg viewBox='0 0 1 1'></svg>";
        assert!(data_svg(ok).is_some());
        for bad in [
            "data:image/png;base64,AAAA",
            "data:image/svg+xml,<svg><script/></svg>",
            "data:image/svg+xml,<svg><image href='/etc/x.png'/></svg>",
            "data:image/svg+xml,<html></html>",
            "https://x/y.svg",
        ] {
            assert!(data_svg(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn names_cannot_break_out_of_the_file() {
        let d = convert(":root { --blyrics-font-size: 3rem; }").unwrap();
        let evil = "a\"\nskin = \"x.wsz\"\\";
        let toml = d.to_toml(evil, evil, &Found::default());
        let t = theme::parse("t", &toml, Format::Toml).unwrap();
        assert_eq!(t.skin, None);
        assert!(t.warnings.is_empty());
    }

    #[test]
    fn a_sheet_with_nothing_to_use_is_refused() {
        assert_eq!(
            convert(".foo { transform: none; }"),
            Err(ConvertError::Nothing)
        );
        assert_eq!(convert(""), Err(ConvertError::Nothing));
    }

    #[test]
    fn store_index_and_entries() {
        let ids = store_ids(r#"{"themes":[{"id":"ok-1"},{"id":"../x"},{"id":""},{}]}"#).unwrap();
        assert_eq!(ids, ["ok-1"]);
        assert!(store_ids("nope").is_none());
        let t = store_theme(
            "nord",
            Some(
                r#"{"title":"Nord\n","creators":["a","b"],"images":["../x.png","a.css","1.webp"]}"#,
            ),
        );
        assert_eq!((t.title.as_str(), t.creators.as_str()), ("Nord", "a, b"));
        assert_eq!(t.local_id(), "better-lyrics-nord");
        assert_eq!(t.image.as_deref(), Some("1.webp"));
        assert_eq!(store_theme("dark-hour", None).title, "Dark Hour");
        // A file on disk: its own name, or its theme folder's.
        let dir = std::env::temp_dir().join(format!("yutu-bl-{}", std::process::id()));
        let folder = dir.join("my-theme");
        std::fs::create_dir_all(&folder).unwrap();
        let named = StoreTheme::of_file(&dir.join("Neon_glow.rics"));
        assert_eq!(named.local_id(), "better-lyrics-neon-glow");
        let style = folder.join("style.css");
        assert_eq!(StoreTheme::of_file(&style).title, "My Theme");
        std::fs::write(
            folder.join("metadata.json"),
            r#"{"title":"Mine","creators":["me"]}"#,
        )
        .unwrap();
        assert_eq!(StoreTheme::of_file(&style).credit(), "Mine by me");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
