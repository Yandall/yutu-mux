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
    is_bare_name, FontChoice, FONT_EXTENSIONS, MAX_FONT_BYTES, MAX_ICON_BYTES, MAX_ICON_FILES,
    MAX_IMAGE_BYTES,
};

/// Pref holding the active theme's font for the next launch:
/// empty (the user's Font setting), `name:<family>` or `file:<path>`.
pub(crate) const THEME_FONT_PREF: &str = "theme_font";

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
    /// Last `theme_font` value written (writes only on change).
    pub(crate) font_saved: Option<String>,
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
        FontChoice::File(file) => format!("file:{}", dir.join(file).display()),
    }
}

/// Startup: the theme font to register and use, from the saved pref.
/// A file yields its bytes (leaked once: iced keeps fonts for the
/// process) and the family name inside it.
pub(crate) fn startup_theme_font(raw: &str) -> Option<(FontFamily, Option<&'static [u8]>)> {
    let raw = raw.trim();
    if let Some(name) = raw.strip_prefix("name:") {
        let name = name.trim();
        return (!name.is_empty()).then(|| (FontFamily::Custom(intern_font_name(name)), None));
    }
    let path = std::path::Path::new(raw.strip_prefix("file:")?.trim());
    let ext_ok = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| FONT_EXTENSIONS.iter().any(|f| f.eq_ignore_ascii_case(e)));
    if !ext_ok {
        return None;
    }
    let bytes = read_capped(path, MAX_FONT_BYTES)?;
    let family = font_family_of(&bytes)?;
    let leaked: &'static [u8] = Box::leak(bytes.into_boxed_slice());
    Some((FontFamily::Custom(intern_font_name(&family)), Some(leaked)))
}

/// The first family name a font file declares.
pub(crate) fn font_family_of(bytes: &[u8]) -> Option<String> {
    let mut db = fontdb::Database::new();
    db.load_font_data(bytes.to_vec());
    family_names_of(&db).into_iter().next()
}

/// The `theme_font` value this run started with (Settings compares it
/// with the active theme's to say a restart is needed).
pub(crate) static STARTUP_THEME_FONT: std::sync::OnceLock<String> = std::sync::OnceLock::new();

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
        // Font for the next launch.
        let pref = font_pref(&style.font, &dir);
        if self.theme_assets.font_saved.as_deref() != Some(pref.as_str()) {
            self.save_theme_pref(THEME_FONT_PREF, &pref);
            self.theme_assets.font_saved = Some(pref);
        }
        self.theme_assets.synced = Some(id);
    }

    /// The active theme's font differs from the one this run started
    /// with (Settings says to restart).
    pub(crate) fn theme_font_needs_restart(&self) -> bool {
        let wanted = font_pref(
            &self.active_theme().style.font,
            &themes_dir(&self.library_path),
        );
        STARTUP_THEME_FONT.get().map_or("", String::as_str) != wanted
    }

    /// The window background: the theme color, or the theme's picture
    /// (cropped to fill) under a veil of the window color. A live
    /// Windows backdrop replaces both with a light veil (`app_bg`).
    pub(crate) fn window_background(&self) -> iced::Element<'_, Message> {
        use iced::widget::{container, image, Space, Stack};
        use iced::Fill;
        let plain = container(Space::new())
            .style(app_bg)
            .width(Fill)
            .height(Fill);
        let Some((_, handle)) = &self.theme_assets.background else {
            return plain.into();
        };
        if live_backdrop().is_some() {
            return plain.into();
        }
        let dim = self.active_theme().style.images.background_dim;
        Stack::with_children(vec![
            plain.into(),
            image(handle.clone())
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
