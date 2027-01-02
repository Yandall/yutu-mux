//! yutu-ui fonts: split from lib.rs (no behavior change).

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

/// Display font (Settings Appearance, persisted pref `font_family`):
/// bundled Adwaita Sans by default so Linux and macOS render the same
/// outlines; System keeps the old platform-sans behavior; Custom is
/// any installed family picked from the system list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontFamily {
    Adwaita,
    System,
    /// An installed family by name (interned, see [`intern_font_name`]).
    Custom(&'static str),
}

impl FontFamily {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Adwaita => "Adwaita Sans (bundled)",
            Self::System => "System default",
            Self::Custom(name) => name,
        }
    }

    pub(crate) fn stored(self) -> String {
        match self {
            Self::Adwaita => "adwaita".to_string(),
            Self::System => "system".to_string(),
            Self::Custom(name) => format!("name:{name}"),
        }
    }

    pub(crate) fn parse(raw: &str) -> Self {
        let raw = raw.trim();
        if raw.eq_ignore_ascii_case("system") {
            Self::System
        } else if raw.len() >= 5 && raw[..5].eq_ignore_ascii_case("name:") {
            // The prefix is ASCII, so byte index 5 is a boundary.
            if raw[5..].trim().is_empty() {
                Self::Adwaita
            } else {
                Self::Custom(intern_font_name(&raw[5..]))
            }
        } else {
            // "adwaita", legacy "inter", and junk all default to Adwaita.
            Self::Adwaita
        }
    }

    /// Map a picker row back (the two heads are special; every other
    /// row is a raw installed family name).
    pub(crate) fn from_label(label: &str) -> Self {
        if label == Self::Adwaita.label() {
            Self::Adwaita
        } else if label == Self::System.label() {
            Self::System
        } else if label.trim().is_empty() {
            Self::Adwaita
        } else {
            Self::Custom(intern_font_name(label))
        }
    }

    pub(crate) fn to_iced_font(self) -> iced::Font {
        match self {
            Self::Adwaita => iced::Font::with_name("Adwaita Sans"),
            Self::System => iced::Font::default(),
            Self::Custom(name) => iced::Font::with_name(name),
        }
    }
}

/// Interned font names: `Family::Name` needs `&'static str`, so a
/// picked name leaks exactly once (a handful per session at most,
/// never per frame). Lock-poisoning falls back to the inner map,
/// same as the icon cache.
pub(crate) static INTERNED_FONTS: std::sync::LazyLock<
    std::sync::Mutex<HashMap<String, &'static str>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(HashMap::new()));

pub(crate) fn intern_font_name(raw: &str) -> &'static str {
    // Absurd lengths never name a real family: cap the leak (the
    // floor keeps the cut on a char boundary).
    let trimmed = raw.trim();
    let mut end = trimmed.len().min(256);
    while !trimmed.is_char_boundary(end) {
        end -= 1;
    }
    let short = &trimmed[..end];
    let mut cache = INTERNED_FONTS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(hit) = cache.get(short) {
        return hit;
    }
    let leaked: &'static str = Box::leak(short.to_owned().into_boxed_str());
    cache.insert(short.to_owned(), leaked);
    leaked
}

/// Family names from a font database: first family per face,
/// deduplicated and sorted (pure helper, unit-tested with a
/// memory-loaded database).
pub(crate) fn family_names_of(db: &fontdb::Database) -> Vec<String> {
    let mut names: Vec<String> = db
        .faces()
        .filter_map(|face| face.families.first().map(|(name, _)| name.clone()))
        .filter(|name| !name.trim().is_empty())
        .collect();
    names.sort();
    names.dedup();
    names
}

/// Installed system families, scanned once at startup on a
/// blocking thread (fontdb reads the OS font directories: the same
/// source iced resolves names through, so every row renders). The
/// window never waits for it: Settings shows the two pinned heads
/// until the list lands.
pub(crate) fn system_font_task() -> iced::Task<Message> {
    iced::Task::perform(
        async move {
            tokio::task::spawn_blocking(|| {
                let mut db = fontdb::Database::new();
                db.load_system_fonts();
                family_names_of(&db)
            })
            .await
            .unwrap_or_default()
        },
        Message::SystemFontsLoaded,
    )
}

/// Picker rows: the two pinned heads plus installed families (an
/// installed "Adwaita Sans", if any, is covered by the bundled head).
pub(crate) fn font_option_rows(system: &[String]) -> Vec<String> {
    let mut options = vec![
        FontFamily::Adwaita.label().to_string(),
        FontFamily::System.label().to_string(),
    ];
    options.extend(
        system
            .iter()
            .filter(|name| {
                name.as_str() != FontFamily::Adwaita.label()
                    && name.as_str() != FontFamily::System.label()
                    && name.as_str() != "Adwaita Sans"
            })
            .cloned(),
    );
    options
}

/// True when the picked custom family is gone from the installed
/// list (bundled Adwaita Sans always counts as present; an empty list means
/// the startup scan has not landed yet, not that fonts are missing).
pub(crate) fn is_font_missing(family: FontFamily, system: &[String]) -> bool {
    match family {
        FontFamily::Custom(name) => {
            name != "Adwaita Sans" && !system.is_empty() && !system.iter().any(|n| n == name)
        }
        FontFamily::Adwaita | FontFamily::System => false,
    }
}

/// The fonts text is drawn in right now: the active theme's, else the
/// picked ones. Changed by [`set_fonts`] while the app runs.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Fonts {
    pub(crate) app: FontFamily,
    /// The theme's own lyrics font (none: the app's).
    pub(crate) lyrics: Option<FontFamily>,
    /// Weights the theme's font files hold, app font and lyrics font
    /// (empty: not a theme file, every weight may be asked for).
    ///
    /// The text engine only takes a family's face when its weight is the
    /// one asked for and falls back to another font otherwise, so a theme
    /// with one Bold file would only show it in bold text.
    pub(crate) weights: [Vec<u16>; 2],
}

impl Fonts {
    const DEFAULT: Fonts = Fonts {
        app: FontFamily::Adwaita,
        lyrics: None,
        weights: [Vec::new(), Vec::new()],
    };
}

#[cfg(not(test))]
static FONTS: std::sync::RwLock<Fonts> = std::sync::RwLock::new(Fonts::DEFAULT);
// Per thread in tests: one picking a font never changes another's text.
#[cfg(test)]
std::thread_local! {
    static FONTS: std::cell::RefCell<Fonts> = const { std::cell::RefCell::new(Fonts::DEFAULT) };
}

fn with_fonts<T>(read: impl FnOnce(&Fonts) -> T) -> T {
    #[cfg(not(test))]
    return read(&FONTS.read().unwrap_or_else(|e| e.into_inner()));
    #[cfg(test)]
    FONTS.with(|f| read(&f.borrow()))
}

/// Draw text in these fonts from the next view on, in every window.
pub(crate) fn set_fonts(fonts: Fonts) {
    #[cfg(not(test))]
    {
        *FONTS.write().unwrap_or_else(|e| e.into_inner()) = fonts;
        // Text that names no font of its own.
        iced_wgpu::set_default_font(body_font());
    }
    #[cfg(test)]
    FONTS.with(|f| *f.borrow_mut() = fonts);
}

/// Register font files with the text engine (the same bytes only once).
pub(crate) fn register_fonts(files: &[&'static [u8]]) {
    if files.is_empty() {
        return;
    }
    let mut system = iced::advanced::graphics::text::font_system()
        .write()
        .unwrap_or_else(|e| e.into_inner());
    for file in files {
        system.load_font(std::borrow::Cow::Borrowed(file));
    }
}

/// Rendered width of one line of default-size (16px) text in the
/// effective font, measured by the same text system the renderer
/// draws with (so collapsed search fields fit their placeholder in
/// any font or language). Memoized per string: views call it on
/// every frame.
pub(crate) fn text_line_width(s: &str) -> f32 {
    measure_line(s, 16.0, false)
}

/// Rendered width of one line of button text (`btn_text`: Medium
/// weight) at `size`. Memoized like `text_line_width`.
pub(crate) fn button_text_width(s: &str, size: f32) -> f32 {
    measure_line(s, size, true)
}

/// Rendered width of one line of body text at `size`. Memoized like
/// `text_line_width`.
pub(crate) fn body_text_width(s: &str, size: f32) -> f32 {
    measure_line(s, size, false)
}

fn measure_line(s: &str, size: f32, medium: bool) -> f32 {
    use iced::advanced::text::Paragraph as _;
    type Memo = HashMap<(String, u32, iced::Font), f32>;
    static MEMO: std::sync::Mutex<Option<Memo>> = std::sync::Mutex::new(None);
    let mut memo = MEMO.lock().unwrap_or_else(|e| e.into_inner());
    let memo = memo.get_or_insert_with(HashMap::new);
    let font = if medium { medium_font() } else { body_font() };
    let key = (s.to_string(), size.to_bits(), font);
    if let Some(w) = memo.get(&key) {
        return *w;
    }
    ensure_bundled_fonts();
    let paragraph = <iced::Renderer as iced::advanced::text::Renderer>::Paragraph::with_text(
        iced::advanced::Text {
            content: s,
            bounds: iced::Size::INFINITE,
            size: iced::Pixels(size),
            line_height: iced::widget::text::LineHeight::default(),
            font,
            align_x: iced::advanced::text::Alignment::Default,
            align_y: iced::alignment::Vertical::Top,
            shaping: iced::widget::text::Shaping::Advanced,
            wrapping: iced::widget::text::Wrapping::None,
        },
    );
    let w = paragraph.min_width().ceil();
    memo.insert(key, w);
    w
}

#[cfg(test)]
pub(crate) fn effective_font() -> FontFamily {
    with_fonts(|f| f.app)
}

/// Startup-fixed "heavier text" switch for low-DPI macOS screens.
/// Rules:
///   - iced rasterizes glyphs itself (no Core Text font smoothing), so
///     at 1x small light-on-dark text renders thin and faint; one
///     weight step up stands in for that smoothing. Retina (2x) text
///     already looks right and keeps the normal weights.
///   - Decided once at launch from the main screen's scale (the
///     renderer's default font is fixed at launch, like the family);
///     moving to another screen applies on relaunch.
///   - `YUTU_TEXT_BOOST=1|0` forces it on or off on any platform.
pub(crate) static TEXT_BOOST: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

/// Below this screen scale a macOS screen counts as low-DPI.
pub(crate) const TEXT_BOOST_MAX_SCALE: f64 = 1.5;

/// Pure boost decision: an explicit override wins (`1`/`true`/`on`
/// vs `0`/`false`/`off`, anything else ignored); otherwise only a
/// macOS screen known to be below [`TEXT_BOOST_MAX_SCALE`] boosts.
pub(crate) fn text_boost_for(
    is_macos: bool,
    screen_scale: Option<f64>,
    env_override: Option<&str>,
) -> bool {
    match env_override
        .map(|v| v.trim().to_ascii_lowercase())
        .as_deref()
    {
        Some("1" | "true" | "on") => return true,
        Some("0" | "false" | "off") => return false,
        _ => {}
    }
    is_macos && screen_scale.is_some_and(|s| s < TEXT_BOOST_MAX_SCALE)
}

/// Read the platform + override and decide (call once at launch,
/// on the main thread: the macOS probe asks AppKit).
pub(crate) fn detect_text_boost() -> bool {
    #[cfg(target_os = "macos")]
    let scale = yutu_desktop::macos_window::main_screen_scale();
    #[cfg(not(target_os = "macos"))]
    let scale: Option<f64> = None;
    let env = std::env::var("YUTU_TEXT_BOOST").ok();
    text_boost_for(cfg!(target_os = "macos"), scale, env.as_deref())
}

pub(crate) fn text_boost() -> bool {
    *TEXT_BOOST.get_or_init(|| false)
}

/// One weight step up under the boost (Regular to Medium, Medium to
/// Semibold); Bold is already heavy enough and stays.
pub(crate) fn boosted_weight(weight: iced::font::Weight, boost: bool) -> iced::font::Weight {
    use iced::font::Weight;
    match (boost, weight) {
        (true, Weight::Normal) => Weight::Medium,
        (true, Weight::Medium) => Weight::Semibold,
        (_, w) => w,
    }
}

/// The bundled Adwaita Sans, registered once per weight the app uses.
///
/// The file is a variable font that declares Regular only, and the text
/// engine picks a face by its declared weight: Medium and Bold labels
/// would fall through to whatever system font has them. Each copy
/// declares its own weight instead; the engine then draws the matching
/// instance of the variable font.
pub(crate) fn bundled_fonts() -> Vec<std::borrow::Cow<'static, [u8]>> {
    const REGULAR: &[u8] = include_bytes!("../assets/fonts/AdwaitaSans-Regular.ttf");
    static HEAVIER: std::sync::OnceLock<Vec<Vec<u8>>> = std::sync::OnceLock::new();
    let heavier = HEAVIER.get_or_init(|| {
        [500, 600, 700]
            .into_iter()
            .filter_map(|w| with_declared_weight(REGULAR, w))
            .collect()
    });
    // Borrowed: iced loads the same bytes only once.
    std::iter::once(REGULAR)
        .chain(heavier.iter().map(Vec::as_slice))
        .map(Into::into)
        .collect()
}

/// Load the bundled faces before the first text is measured. iced loads
/// its fonts with the first window; a width measured (and memoized)
/// before that would be the fallback font's.
pub(crate) fn ensure_bundled_fonts() {
    static LOADED: std::sync::Once = std::sync::Once::new();
    LOADED.call_once(|| {
        let mut system = iced::advanced::graphics::text::font_system()
            .write()
            .unwrap_or_else(|e| e.into_inner());
        for face in bundled_fonts() {
            system.load_font(face);
        }
    });
}

/// A copy of a TrueType file that declares `weight` (`usWeightClass` in
/// its `OS/2` table). `None` when the file has no such table.
fn with_declared_weight(font: &[u8], weight: u16) -> Option<Vec<u8>> {
    let u16_at = |at: usize| Some(u16::from_be_bytes(font.get(at..at + 2)?.try_into().ok()?));
    let tables = usize::from(u16_at(4)?);
    let record = (0..tables)
        .map(|i| 12 + i * 16)
        .find(|at| font.get(*at..at + 4) == Some(b"OS/2".as_slice()))?;
    let table = u32::from_be_bytes(font.get(record + 8..record + 12)?.try_into().ok()?) as usize;
    let mut out = font.to_vec();
    out.get_mut(table + 4..table + 6)?
        .copy_from_slice(&weight.to_be_bytes());
    Some(out)
}

/// Body text font: the effective family at body weight (boosted on
/// low-DPI macOS). The renderer default and every measurement of
/// default-font text use it, so measured and drawn widths agree.
pub(crate) fn body_font() -> iced::Font {
    app_font(boosted_weight(iced::font::Weight::Normal, text_boost()))
}

/// The weight nearest to `weight` that `held` has.
pub(crate) fn held_weight(weight: iced::font::Weight, held: &[u16]) -> iced::font::Weight {
    let want = weight_number(weight);
    held.iter()
        .min_by_key(|w| w.abs_diff(want))
        .map_or(weight, |w| weight_of(*w))
}

fn weight_number(w: iced::font::Weight) -> u16 {
    use iced::font::Weight;
    match w {
        Weight::Thin => 100,
        Weight::ExtraLight => 200,
        Weight::Light => 300,
        Weight::Normal => 400,
        Weight::Medium => 500,
        Weight::Semibold => 600,
        Weight::Bold => 700,
        Weight::ExtraBold => 800,
        Weight::Black => 900,
    }
}

fn weight_of(n: u16) -> iced::font::Weight {
    use iced::font::Weight;
    match n {
        0..=149 => Weight::Thin,
        150..=249 => Weight::ExtraLight,
        250..=349 => Weight::Light,
        350..=449 => Weight::Normal,
        450..=549 => Weight::Medium,
        550..=649 => Weight::Semibold,
        650..=749 => Weight::Bold,
        750..=849 => Weight::ExtraBold,
        _ => Weight::Black,
    }
}

/// The app's family at `weight`.
fn app_font(weight: iced::font::Weight) -> iced::Font {
    with_fonts(|f| iced::Font {
        weight: held_weight(weight, &f.weights[0]),
        ..f.app.to_iced_font()
    })
}

/// A title's font: `own`, at the theme's heading weight when it sets
/// one.
pub(crate) fn heading_font(own: iced::Font) -> iced::Font {
    match tk().headings.weight {
        Some(w) => app_font(weight_of(w)),
        None => own,
    }
}

/// UI scale bounds (Settings Appearance slider): the application
/// scale factor, so text and controls grow together and rows never
/// overflow. Persisted pref `ui_scale`, applies instantly.
pub const UI_SCALE_MIN: f32 = 0.5;
pub const UI_SCALE_MAX: f32 = 1.5;
pub const UI_SCALE_DEFAULT: f32 = 1.0;

/// Clamp a stored scale into range (non-finite falls back to 1.0:
/// a NaN must never reach the renderer).
pub(crate) fn clamp_scale(raw: f32) -> f32 {
    if raw.is_finite() {
        raw.clamp(UI_SCALE_MIN, UI_SCALE_MAX)
    } else {
        UI_SCALE_DEFAULT
    }
}

/// Button-weight font (one step above body): shared by button
/// labels and button rows so the weight cannot drift per site.
/// Family follows [`Fonts`].
pub(crate) fn medium_font() -> iced::Font {
    app_font(boosted_weight(iced::font::Weight::Medium, text_boost()))
}

/// Bold-weight font: same family rule as [`medium_font`] (play and
/// shuffle pills plus the live lyric line used to pin SansSerif).
pub(crate) fn bold_font() -> iced::Font {
    app_font(iced::font::Weight::Bold)
}

/// Font of a lyric line: the current one (`active`) or any other, in
/// the theme's weights. The app's own look is [`bold_font`] and
/// [`medium_font`].
pub(crate) fn lyric_font(active: bool) -> iced::Font {
    let look = tk().lyrics;
    let weight = if active {
        weight_of(look.active_weight)
    } else {
        boosted_weight(weight_of(look.weight), text_boost())
    };
    with_fonts(|f| {
        f.lyrics.map(|family| iced::Font {
            weight: held_weight(weight, &f.weights[1]),
            ..family.to_iced_font()
        })
    })
    .unwrap_or_else(|| app_font(weight))
}

/// Font fallback for glyphs the UI font lacks (Linux/BSD only, where
/// cosmic-text's platform list knows no CJK or math family).
///
/// Rules:
/// - cosmic-text tries the script list, then the common list, then
///   walks every installed face in database order until one has the
///   glyph, and caches each face it opens for the whole session.
///   Common-script CJK punctuation (、。「」), fullwidth Latin and
///   math alphanumerics (styled titles like 𝑪𝒉𝒐) have no script
///   list, so one lyric or title opened hundreds of fonts (~40 MB
///   mapped plus parsed tables) to land on an obscure face.
/// - The extras below come after the platform's own common list, so
///   glyphs it covers resolve exactly as before; missing families
///   cost nothing (matched by name, never opened).
#[cfg(all(unix, not(target_os = "macos")))]
struct AppFallback {
    common: Vec<&'static str>,
}

#[cfg(all(unix, not(target_os = "macos")))]
impl AppFallback {
    fn new(locale: &str) -> Self {
        use iced::advanced::graphics::text::cosmic_text::Fallback;
        let platform = iced::advanced::graphics::text::cosmic_text::PlatformFallback;
        let mut common = platform.common_fallback().to_vec();
        common.extend_from_slice(cjk_fallback(locale));
        common.extend_from_slice(&[
            // Shared CJK fallbacks shipped by distros without Noto CJK.
            "Source Han Sans",
            "WenQuanYi Zen Hei",
            "Droid Sans Fallback",
            // Mathematical alphanumerics (styled song titles).
            "Noto Sans Math",
            "DejaVu Math TeX Gyre",
            "DejaVu Serif",
        ]);
        Self { common }
    }
}

/// Noto CJK face for the locale, Japanese first (lyrics romaji makes
/// it the common case), then the other regions as backups.
#[cfg(all(unix, not(target_os = "macos")))]
fn cjk_fallback(locale: &str) -> &'static [&'static str] {
    let lang = locale.split(['-', '_']).next().unwrap_or_default();
    match (lang, locale) {
        ("ko", _) => &["Noto Sans CJK KR", "Noto Sans CJK JP", "Noto Sans CJK SC"],
        ("zh", l) if l.contains("TW") || l.contains("HK") => {
            &["Noto Sans CJK TC", "Noto Sans CJK JP", "Noto Sans CJK SC"]
        }
        ("zh", _) => &["Noto Sans CJK SC", "Noto Sans CJK JP", "Noto Sans CJK TC"],
        _ => &["Noto Sans CJK JP", "Noto Sans CJK SC", "Noto Sans CJK KR"],
    }
}

/// Give these families a face in every weight, standing in the nearest
/// one they have. A fallback face only counts in the exact weight asked
/// for, and Noto Sans CJK has no SemiBold: 600 lyrics in Japanese landed
/// on the serif family, which does.
#[cfg(all(unix, not(target_os = "macos")))]
fn fill_weights(
    db: &mut iced::advanced::graphics::text::cosmic_text::fontdb::Database,
    families: &[&str],
) {
    use iced::advanced::graphics::text::cosmic_text::fontdb::{Style, Weight};
    for family in families {
        let own: Vec<_> = db
            .faces()
            .filter(|f| f.style == Style::Normal)
            .filter(|f| f.families.iter().any(|(name, _)| name == family))
            .cloned()
            .collect();
        for weight in (100..=900u16).step_by(100) {
            // Between two, the heavier one.
            let near = own
                .iter()
                .min_by_key(|f| (f.weight.0.abs_diff(weight), u16::MAX - f.weight.0));
            if let Some(face) = near.filter(|f| f.weight.0 != weight) {
                let mut face = face.clone();
                face.weight = Weight(weight);
                db.push_face_info(face);
            }
        }
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
impl iced::advanced::graphics::text::cosmic_text::Fallback for AppFallback {
    fn common_fallback(&self) -> &[&'static str] {
        &self.common
    }

    fn forbidden_fallback(&self) -> &[&'static str] {
        use iced::advanced::graphics::text::cosmic_text::PlatformFallback;
        PlatformFallback.forbidden_fallback()
    }

    fn script_fallback(&self, script: unicode_script::Script, locale: &str) -> &[&'static str] {
        use iced::advanced::graphics::text::cosmic_text::PlatformFallback;
        PlatformFallback.script_fallback(script, locale)
    }
}

/// Swap the renderer's font system for one using [`AppFallback`],
/// keeping its database (system fonts + iced's icon font). Must run
/// before any text is shaped (first thing in `run`). Other platforms
/// keep cosmic-text's own lists.
pub(crate) fn install_font_fallback() {
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        use iced::advanced::graphics::text::{cosmic_text, font_system};
        let Ok(mut system) = font_system().write() else {
            return;
        };
        let raw = system.raw();
        let empty = cosmic_text::FontSystem::new_with_locale_and_db(
            raw.locale().to_string(),
            cosmic_text::fontdb::Database::new(),
        );
        let (locale, mut db) = std::mem::replace(raw, empty).into_locale_and_db();
        fill_weights(&mut db, cjk_fallback(&locale));
        let fallback = AppFallback::new(&locale);
        *raw = cosmic_text::FontSystem::new_with_locale_and_db_and_fallback(locale, db, fallback);
    }
}

#[cfg(all(test, unix, not(target_os = "macos")))]
mod tests {
    use super::*;
    use iced::advanced::graphics::text::cosmic_text::fontdb::{Database, Weight};

    #[test]
    fn fallback_families_hold_every_weight() {
        let mut db = Database::new();
        db.load_font_data(include_bytes!("../assets/fonts/AdwaitaSans-Regular.ttf").to_vec());
        let family = db.faces().next().unwrap().families[0].0.clone();
        let have: Vec<u16> = db.faces().map(|f| f.weight.0).collect();
        fill_weights(&mut db, &[&family]);
        for w in (100..=900u16).step_by(100) {
            assert!(db.faces().any(|f| f.weight == Weight(w)), "{w}");
        }
        // The real ones are still there, and others are untouched.
        assert!(have.iter().all(|w| db.faces().any(|f| f.weight.0 == *w)));
        let before = db.len();
        fill_weights(&mut db, &["Not Installed"]);
        assert_eq!(db.len(), before);
    }
}
