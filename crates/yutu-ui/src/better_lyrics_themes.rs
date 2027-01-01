//! Importing Better Lyrics themes: the store list (Settings,
//! Appearance), a `.css` / `.rics` file, and `ctl theme store`.
//! Conversion and downloads live in
//! `yutu_core::better_lyrics_theme`; this module keeps the list,
//! writes what comes back into the themes folder and selects it.
//!
//! Rules:
//! - The list is asked for when its menu opens (or `ctl` asks), never
//!   on its own, and kept for the session once it arrived.
//! - One import at a time: a newer pick makes an older answer stale.

use super::*;
use yutu_core::better_lyrics_theme::{self as bl, Imported, StoreTheme};
use yutu_core::theme_style::is_bare_name;

/// Messages of the Better Lyrics theme import.
#[derive(Debug, Clone)]
pub enum StoreThemeMsg {
    /// Open the store menu (fetches the list when there is none).
    OpenMenu,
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
    /// An import is running.
    pub(crate) importing: bool,
    /// Number of the latest import.
    seq: u64,
}

impl ThemeStore {
    fn start(&mut self) -> u64 {
        self.seq += 1;
        self.importing = true;
        self.seq
    }
}

fn wrap(msg: StoreThemeMsg) -> Message {
    Message::StoreTheme(msg)
}

impl AppState {
    pub(crate) fn store_theme_update(&mut self, msg: StoreThemeMsg) -> iced::Task<Message> {
        match msg {
            StoreThemeMsg::OpenMenu => {
                self.open_select_menu(SelectMenu::ThemeStore);
                if self.theme_store.themes.is_empty() {
                    return self.store_theme_update(StoreThemeMsg::Fetch);
                }
            }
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
            }
            StoreThemeMsg::Import(id) => {
                self.sort_menu = None;
                let seq = self.theme_store.start();
                let installed = self.system_font_rows.clone();
                return iced::Task::perform(bl::import_store(id, installed), move |r| {
                    wrap(StoreThemeMsg::Ready(seq, r))
                });
            }
            StoreThemeMsg::Ready(seq, result) => {
                if seq != self.theme_store.seq {
                    return iced::Task::none();
                }
                self.theme_store.importing = false;
                match result.and_then(|t| self.save_imported_theme(&t)) {
                    Ok(id) => return self.update(Message::ThemeSelected(id)),
                    Err(e) => {
                        yutu_core::app_log::warn("theme", format_args!("import: {e}"));
                        self.status = self.language.theme_import_failed(&e);
                    }
                }
            }
        }
        iced::Task::none()
    }

    /// Import a Better Lyrics stylesheet from disk.
    pub(crate) fn import_style_file(&mut self, path: std::path::PathBuf) -> iced::Task<Message> {
        let seq = self.theme_store.start();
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
            std::fs::write(dir.join(&file.name), &file.bytes).map_err(|e| e.to_string())?;
        }
        let _ = std::fs::remove_file(dir.join(format!("{id}.json")));
        std::fs::write(dir.join(format!("{id}.toml")), &theme.toml).map_err(|e| e.to_string())?;
        self.reload_themes();
        Ok(id)
    }

    /// Rows of the store menu: the themes, or the one line that says
    /// why there are none (a click on a failure tries again).
    pub(crate) fn theme_store_rows(&self) -> Vec<(String, bool, Message)> {
        let store = &self.theme_store;
        if store.themes.is_empty() {
            let line = if store.failed {
                self.language.theme_store_failed()
            } else {
                self.language.theme_store_loading()
            };
            return vec![(line, false, wrap(StoreThemeMsg::Fetch))];
        }
        store
            .themes
            .iter()
            .map(|t| {
                (
                    t.title.clone(),
                    self.theme_pick == t.local_id(),
                    wrap(StoreThemeMsg::Import(t.id.clone())),
                )
            })
            .collect()
    }

    /// Settings: the button that opens the store menu.
    pub(crate) fn theme_store_button(&self) -> iced::Element<'_, Message> {
        let label = if self.theme_store.importing {
            self.language.theme_store_importing()
        } else {
            self.language.theme_store()
        };
        let button = dialog_button(label, ghost_button)
            .on_press_maybe((!self.theme_store.importing).then(|| wrap(StoreThemeMsg::OpenMenu)));
        let menu = (self.sort_menu == Some(SelectMenu::ThemeStore))
            .then(|| self.select_menu_card(&SelectMenu::ThemeStore, 280.0));
        dropdown::dropdown(button, menu).into()
    }

    /// `ctl theme store`.
    pub(crate) fn control_theme_store(&self) -> serde_json::Value {
        serde_json::json!({
            "loading": self.theme_store.loading,
            "failed": self.theme_store.failed,
            "importing": self.theme_store.importing,
            "themes": self.theme_store.themes.iter().map(|t| serde_json::json!({
                "id": t.id,
                "title": t.title,
                "creators": t.creators,
                "imported": self.themes.iter().any(|m| m.id == t.local_id()),
            })).collect::<Vec<_>>(),
        })
    }
}
