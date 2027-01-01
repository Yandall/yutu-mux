//! Importing Better Lyrics themes: the store list (a list of the theme
//! grid, `theme_grid.rs`), a `.css` / `.rics` file, and `ctl theme store`.
//! Conversion and downloads live in
//! `yutu_core::better_lyrics_theme`; this module keeps the list,
//! writes what comes back into the themes folder and selects it.
//!
//! Rules:
//! - The list is asked for when the grid shows it (or `ctl` asks), never
//!   on its own, and kept for the session once it arrived.
//! - One import at a time: a newer pick makes an older answer stale.

use super::*;
use yutu_core::better_lyrics_theme::{self as bl, Imported, StoreTheme};
use yutu_core::theme_style::is_bare_name;

/// Messages of the Better Lyrics theme import.
#[derive(Debug, Clone)]
pub enum StoreThemeMsg {
    /// Fetch the list (again, after a failure).
    Fetch,
    Listed(Result<Vec<StoreTheme>, String>),
    /// Import a store theme by id.
    Import(String),
    /// A converted theme, for the import numbered so.
    Ready(u64, Result<Imported, String>),
}

/// State of the store list and of the running import.
#[derive(Debug, Default)]
pub(crate) struct ThemeStore {
    pub(crate) themes: Vec<StoreTheme>,
    pub(crate) loading: bool,
    pub(crate) failed: bool,
    /// Card of the import that is running (museum skins share it).
    pub(crate) importing: Option<String>,
    /// Number of the latest import.
    seq: u64,
}

impl ThemeStore {
    pub(crate) fn start(&mut self, card: String) -> u64 {
        self.seq += 1;
        self.importing = Some(card);
        self.seq
    }

    /// Import `seq` is over; false when a newer one took its place.
    pub(crate) fn finish(&mut self, seq: u64) -> bool {
        let live = seq == self.seq;
        if live {
            self.importing = None;
        }
        live
    }
}

fn wrap(msg: StoreThemeMsg) -> Message {
    Message::StoreTheme(msg)
}

/// The store's screenshot, made small (dropped when it is no picture:
/// the card then shows the theme's colors).
async fn small_preview(mut theme: Imported) -> Result<Imported, String> {
    let name = bl::preview_name(&theme.id);
    tokio::task::spawn_blocking(move || {
        theme.files.retain_mut(|f| {
            if f.name != name {
                return true;
            }
            match crate::theme_grid::small_jpeg(&f.bytes) {
                Some(small) => {
                    f.bytes = small;
                    true
                }
                None => false,
            }
        });
        theme
    })
    .await
    .map_err(|e| e.to_string())
}

impl AppState {
    pub(crate) fn store_theme_update(&mut self, msg: StoreThemeMsg) -> iced::Task<Message> {
        match msg {
            StoreThemeMsg::Fetch => {
                if !self.theme_store.loading {
                    self.theme_store.loading = true;
                    self.theme_store.failed = false;
                    return iced::Task::perform(bl::fetch_store(), |r| {
                        wrap(StoreThemeMsg::Listed(r))
                    });
                }
            }
            StoreThemeMsg::Listed(result) => {
                self.theme_store.loading = false;
                match result {
                    Ok(themes) => self.theme_store.themes = themes,
                    Err(e) => {
                        yutu_core::app_log::warn("theme", format_args!("store: {e}"));
                        self.theme_store.failed = true;
                    }
                }
                return self.theme_grid_task();
            }
            StoreThemeMsg::Import(id) => {
                self.theme_grid.error = None;
                let seq = self.theme_store.start(format!("store:{id}"));
                let installed = self.system_font_rows.clone();
                return iced::Task::perform(
                    async move { small_preview(bl::import_store(id, installed).await?).await },
                    move |r| wrap(StoreThemeMsg::Ready(seq, r)),
                );
            }
            StoreThemeMsg::Ready(seq, result) => {
                if !self.theme_store.finish(seq) {
                    return iced::Task::none();
                }
                match result.and_then(|t| self.save_imported_theme(&t)) {
                    Ok(id) => return self.theme_imported(id),
                    Err(e) => self.theme_import_error(&e),
                }
            }
        }
        iced::Task::none()
    }

    /// Import a Better Lyrics stylesheet from disk.
    pub(crate) fn import_style_file(&mut self, path: std::path::PathBuf) -> iced::Task<Message> {
        self.theme_grid.error = None;
        let seq = self.theme_store.start(String::new());
        let installed = self.system_font_rows.clone();
        iced::Task::perform(
            async move {
                let (theme, style) = tokio::task::spawn_blocking(move || {
                    let theme = StoreTheme::of_file(&path);
                    let meta = std::fs::metadata(&path).map_err(|e| e.to_string())?;
                    if meta.len() > bl::MAX_STYLE_BYTES as u64 {
                        return Err(bl::ConvertError::TooLarge.to_string());
                    }
                    let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
                    Ok((theme, String::from_utf8_lossy(&bytes).into_owned()))
                })
                .await
                .map_err(|e| e.to_string())??;
                bl::import_style(style, theme, installed).await
            },
            move |r| wrap(StoreThemeMsg::Ready(seq, r)),
        )
    }

    /// Write a converted theme and its files into the themes folder
    /// (an earlier import of the same theme is replaced).
    fn save_imported_theme(&mut self, theme: &Imported) -> Result<String, String> {
        let id = yutu_core::theme::sanitize_id(&theme.id);
        let dir = themes_dir(&self.library_path);
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        for file in &theme.files {
            if !is_bare_name(&file.name, &[]) {
                return Err(format!("unexpected file name {}", file.name));
            }
            let mut at = dir.clone();
            if let Some(folder) = &file.folder {
                if !is_bare_name(folder, &[]) {
                    return Err(format!("unexpected folder name {folder}"));
                }
                at.push(folder);
                std::fs::create_dir_all(&at).map_err(|e| e.to_string())?;
            }
            std::fs::write(at.join(&file.name), &file.bytes).map_err(|e| e.to_string())?;
        }
        let _ = std::fs::remove_file(dir.join(format!("{id}.json")));
        std::fs::write(dir.join(format!("{id}.toml")), &theme.toml).map_err(|e| e.to_string())?;
        self.reload_themes();
        Ok(id)
    }

    /// `ctl theme store`.
    pub(crate) fn control_theme_store(&self) -> serde_json::Value {
        serde_json::json!({
            "loading": self.theme_store.loading,
            "failed": self.theme_store.failed,
            "importing": self.theme_store.importing.is_some(),
            "themes": self.theme_store.themes.iter().map(|t| serde_json::json!({
                "id": t.id,
                "title": t.title,
                "creators": t.creators,
                "imported": self.themes.iter().any(|m| m.id == t.local_id()),
            })).collect::<Vec<_>>(),
        })
    }
}
