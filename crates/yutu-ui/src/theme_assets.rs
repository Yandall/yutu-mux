//! Theme files beyond colors: the window background picture, an icon
//! folder and the font (`[images]`, `[font]` in a theme file).
//!
//! Rules:
//! - Every file is a bare name in the themes folder (checked when the
//!   theme parses) and read with a size cap; a missing or unreadable
//!   file just leaves the app's own look.
//! - Read once per file (path + modification time); `apply_theme`
//!   runs every glide frame, so it only compares names.
//! - Icons replace the bundled glyph of the same name (`play.svg`,
//!   `heart-filled.svg` for a liked song); the rest stay Lucide.
//! - The font applies at the next launch (iced fixes the renderer font
//!   at startup): the pick is saved as the `theme_font` pref, read by
//!   `run` before the window opens.

use super::*;
use std::collections::HashMap;
use yutu_core::theme_style::{
    is_bare_name, FontChoice, FONT_EXTENSIONS, MAX_FONT_BYTES, MAX_FONT_FILES, MAX_ICON_BYTES,
    MAX_ICON_FILES, MAX_IMAGE_BYTES,
};

/// Pref holding the active theme's font for the next launch:
/// empty (the user's Font setting), `name:<family>` or `file:<path>`,
/// one path per line (a file per weight).
pub(crate) const THEME_FONT_PREF: &str = "theme_font";
/// The same for the theme's lyrics font (empty: the app's font).
pub(crate) const THEME_LYRICS_FONT_PREF: &str = "theme_lyrics_font";

/// A file's cache key: its path and modification time (ms).
type FileKey = (std::path::PathBuf, u128);

fn file_key(path: &std::path::Path) -> Option<FileKey> {
    let meta = std::fs::metadata(path).ok()?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis());
    Some((path.to_path_buf(), mtime))
}

/// Read a regular file (no symlinks) of at most `cap` bytes.
fn read_capped(path: &std::path::Path, cap: u64) -> Option<Vec<u8>> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > cap {
        return None;
    }
    std::fs::read(path).ok()
}

/// Decoded theme files of the active theme.
#[derive(Debug, Default)]
pub(crate) struct ThemeAssets {
    /// Theme id the assets were synced for (cheap per-frame check).
    pub(crate) synced: Option<String>,
    pub(crate) background: Option<(FileKey, iced::widget::image::Handle)>,
    pub(crate) icons: Option<FileKey>,
    /// Last font prefs written, app and lyrics (writes only on
    /// change).
    pub(crate) fonts_saved: Option<[String; 2]>,
}

std::thread_local! {
    /// The active theme's icons by app name (UI thread, like tokens).
    static ICONS: std::cell::RefCell<HashMap<String, iced::widget::svg::Handle>> =
        std::cell::RefCell::new(HashMap::new());
}

/// The theme's replacement for an app icon, if it has one.
pub(crate) fn icon_override(name: &str) -> Option<iced::widget::svg::Handle> {
    ICONS.with(|m| m.borrow().get(name).cloned())
}

fn set_icon_overrides(map: HashMap<String, iced::widget::svg::Handle>) {
    ICONS.with(|m| *m.borrow_mut() = map);
}

/// `.svg` files of a folder (no symlinks, capped), keyed by stem.
pub(crate) fn read_icon_dir(dir: &std::path::Path) -> HashMap<String, iced::widget::svg::Handle> {
    let mut out = HashMap::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    for entry in entries.flatten().take(MAX_ICON_FILES * 4) {
        if out.len() >= MAX_ICON_FILES {
            break;
        }
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !is_bare_name(name, &["svg"]) {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if let Some(bytes) = read_capped(&path, MAX_ICON_BYTES) {
            out.insert(
                stem.to_ascii_lowercase(),
                iced::widget::svg::Handle::from_memory(bytes),
            );
        }
    }
    out
}

/// The `theme_font` pref value for a theme's font choice (files are
/// stored by full path so startup can read them before themes load).
pub(crate) fn font_pref(choice: &FontChoice, dir: &std::path::Path) -> String {
    match choice {
        FontChoice::App => String::new(),
        FontChoice::Family(name) => format!("name:{name}"),
        FontChoice::Files(files) => {
            let paths: Vec<String> = files
                .iter()
                .map(|f| dir.join(f).display().to_string())
                .collect();
            format!("file:{}", paths.join("\n"))
        }
    }
}

/// Startup: the theme font to register and use, from the saved pref.
/// Files yield their bytes (leaked once: iced keeps fonts for the
/// process) and the family name inside the first one that reads.
pub(crate) fn startup_theme_font(raw: &str) -> Option<(FontFamily, Vec<&'static [u8]>)> {
    let raw = raw.trim();
    if let Some(name) = raw.strip_prefix("name:") {
        let name = name.trim();
        return (!name.is_empty())
            .then(|| (FontFamily::Custom(intern_font_name(name)), Vec::new()));
    }
    let mut family = None;
    let mut files: Vec<&'static [u8]> = Vec::new();
    for path in raw.strip_prefix("file:")?.lines().take(MAX_FONT_FILES) {
        let path = std::path::Path::new(path.trim());
        let ext_ok = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| FONT_EXTENSIONS.iter().any(|f| f.eq_ignore_ascii_case(e)));
        let Some(bytes) = ext_ok.then(|| read_capped(path, MAX_FONT_BYTES)).flatten() else {
            continue;
        };
        let Some(name) = font_family_of(&bytes) else {
            continue;
        };
        family.get_or_insert(name);
        files.push(Box::leak(bytes.into_boxed_slice()));
    }
    Some((FontFamily::Custom(intern_font_name(&family?)), files))
}

/// Fix this run's theme fonts from the saved prefs (app, lyrics): the
/// app family to use, if the theme has one, and every file to register.
pub(crate) fn use_startup_fonts(prefs: [String; 2]) -> (Option<FontFamily>, Vec<&'static [u8]>) {
    let [app, lyrics] = [&prefs[0], &prefs[1]].map(|raw| startup_theme_font(raw));
    let held = [&app, &lyrics].map(|f| {
        f.as_ref()
            .map(|(_, files)| font_weights_of(files))
            .unwrap_or_default()
    });
    let _ = crate::fonts::THEME_FONT_WEIGHTS.set(held);
    if let Some((family, _)) = &lyrics {
        let _ = crate::fonts::LYRICS_FONT.set(*family);
    }
    let _ = STARTUP_THEME_FONTS.set(prefs);
    let files = [&app, &lyrics]
        .into_iter()
        .flatten()
        .flat_map(|(_, files)| files.clone())
        .collect();
    (app.map(|(family, _)| family), files)
}

/// The weights these font files declare.
pub(crate) fn font_weights_of(files: &[&'static [u8]]) -> Vec<u16> {
    let mut db = fontdb::Database::new();
    for file in files {
        db.load_font_source(fontdb::Source::Binary(std::sync::Arc::new(*file)));
    }
    let mut weights: Vec<u16> = db.faces().map(|f| f.weight.0).collect();
    weights.sort_unstable();
    weights.dedup();
    weights
}

/// The first family name a font file declares.
pub(crate) fn font_family_of(bytes: &[u8]) -> Option<String> {
    let mut db = fontdb::Database::new();
    db.load_font_data(bytes.to_vec());
    family_names_of(&db).into_iter().next()
}

/// The font prefs (app, lyrics) this run started with (Settings
/// compares them with the active theme's to say a restart is needed).
pub(crate) static STARTUP_THEME_FONTS: std::sync::OnceLock<[String; 2]> =
    std::sync::OnceLock::new();

/// Both font prefs of a theme: app, lyrics.
pub(crate) fn font_prefs(
    style: &yutu_core::theme_style::ThemeStyle,
    dir: &std::path::Path,
) -> [String; 2] {
    [&style.font, &style.lyrics_font].map(|f| font_pref(f, dir))
}

impl AppState {
    /// Keep the theme's files in step with the active theme. `recheck`
    /// (theme reloads) also stats the files, so edits load again.
    pub(crate) fn sync_theme_assets(&mut self, recheck: bool) {
        let theme = self.active_theme();
        if !recheck && self.theme_assets.synced.as_deref() == Some(theme.id.as_str()) {
            return;
        }
        let id = theme.id.clone();
        let style = theme.style.clone();
        let dir = themes_dir(&self.library_path);
        // Background picture.
        let bg_key = style
            .images
            .background
            .as_ref()
            .and_then(|f| file_key(&dir.join(f)));
        let current = self.theme_assets.background.as_ref().map(|(k, _)| k);
        if bg_key.as_ref() != current {
            self.theme_assets.background = bg_key.and_then(|key| {
                let bytes = read_capped(&key.0, MAX_IMAGE_BYTES)?;
                Some((key, iced::widget::image::Handle::from_bytes(bytes)))
            });
        }
        // Icon folder.
        let icons_key = style.images.icons.as_ref().and_then(|f| {
            let path = dir.join(f);
            std::fs::symlink_metadata(&path)
                .is_ok_and(|m| m.is_dir())
                .then(|| file_key(&path))
                .flatten()
        });
        if icons_key != self.theme_assets.icons || recheck {
            set_icon_overrides(
                icons_key
                    .as_ref()
                    .map(|(p, _)| read_icon_dir(p))
                    .unwrap_or_default(),
            );
            self.theme_assets.icons = icons_key;
        }
        // Fonts for the next launch.
        let prefs = font_prefs(&style, &dir);
        if self.theme_assets.fonts_saved.as_ref() != Some(&prefs) {
            self.save_theme_pref(THEME_FONT_PREF, &prefs[0]);
            self.save_theme_pref(THEME_LYRICS_FONT_PREF, &prefs[1]);
            self.theme_assets.fonts_saved = Some(prefs);
        }
        self.theme_assets.synced = Some(id);
    }

    /// The active theme's fonts differ from the ones this run started
    /// with (Settings says to restart).
    pub(crate) fn theme_font_needs_restart(&self) -> bool {
        let wanted = font_prefs(&self.active_theme().style, &themes_dir(&self.library_path));
        match STARTUP_THEME_FONTS.get() {
            Some(now) => *now != wanted,
            None => wanted.iter().any(|w| !w.is_empty()),
        }
    }

    /// The playing song's blurred cover, when the theme puts it behind
    /// the whole window (`layout.cover_backdrop`).
    pub(crate) fn window_cover(&self) -> Option<iced::widget::image::Handle> {
        if tk().cover_backdrop <= 0.0 || live_backdrop().is_some() {
            return None;
        }
        self.track_blur(self.queue.current()?)
    }

    /// The window background: the theme color, the playing song's cover
    /// where the theme asks for it, or the theme's picture (cropped to
    /// fill), under a veil of the window color. A live Windows backdrop
    /// replaces them all with a light veil (`app_bg`).
    pub(crate) fn window_background(&self) -> iced::Element<'_, Message> {
        use iced::widget::{container, image, Space, Stack};
        use iced::Fill;
        let plain = container(Space::new())
            .style(app_bg)
            .width(Fill)
            .height(Fill);
        if live_backdrop().is_some() {
            return plain.into();
        }
        let theme = self.active_theme();
        let (picture, dim) = if let Some(cover) = self.window_cover() {
            let strength = tk().cover_backdrop;
            let tones = self.queue.current().and_then(|t| self.track_blur_tone(t));
            let p = &theme.palette;
            (
                image(cover)
                    .filter_method(image::FilterMethod::Linear)
                    .opacity(strength),
                backdrop_veil_floor(tones, p.text, p.window, strength)
                    .max(tk().backdrop.veil.unwrap_or(0.4)),
            )
        } else if let Some((_, handle)) = &self.theme_assets.background {
            (image(handle.clone()), theme.style.images.background_dim)
        } else {
            return plain.into();
        };
        Stack::with_children(vec![
            plain.into(),
            picture
                .content_fit(iced::ContentFit::Cover)
                .width(Fill)
                .height(Fill)
                .into(),
            container(Space::new())
                .style(move |_: &iced::Theme| iced::widget::container::Style {
                    background: Some(iced::Background::Color(tk().window.scale_alpha(dim))),
                    ..Default::default()
                })
                .width(Fill)
                .height(Fill)
                .into(),
        ])
        .width(Fill)
        .height(Fill)
        .into()
    }
}
