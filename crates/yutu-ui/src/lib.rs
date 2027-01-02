//! yutu-ui: native Iced app: real YouTube Music data only, no mock fixtures.

mod dropdown;
mod eq_graph;
mod favorites_cover;
mod i18n;
mod image_sweep;
mod input_menu;
mod menu_anchor;
mod painted;
mod pointing_slider;
mod reload;
mod reveal;
mod row_button;
mod seek_bar;
mod select_text;
mod volume_popup;

pub use i18n::Language;

mod account;
mod activation;
mod app;
mod app_state;
mod better_lyrics;
mod catalog;
mod control;
mod discord_presence;
pub use control::{ControlCall, ControlReply, ReplySlot};
mod blur_text;
#[cfg(feature = "cast")]
mod cast;
mod classic;
mod connection;
mod fonts;
mod glass;
mod helpers;
mod icons;
mod karaoke;
mod karaoke_mode;
mod key_hint;
mod keybinds;
mod layout;
mod playback_sink;
mod preload;
#[cfg(test)]
mod preload_tests;
#[cfg(feature = "cast")]
pub use cast::CastMsg;
mod info;
#[cfg(test)]
mod info_tests;
#[cfg(test)]
mod settings_tests;
pub use info::{InfoMsg, InfoTarget};
mod save_to_playlist;
pub use downloads::{DownloadGroup, DownloadMsg};
pub use library_page::{LibraryFilter, LibraryMsg, LibrarySort, LibraryTab};
pub use save_to_playlist::{SaveMsg, SaveTarget};
mod radio;
#[cfg(feature = "recognize")]
mod recognize;
#[cfg(feature = "recognize")]
pub use recognize::RecognizeMsg;
mod lyrics_translate;
#[cfg(test)]
mod lyrics_translate_tests;
mod romaji;
mod search;
mod settings;
mod state;
mod storage;
mod theme;
mod theme_assets;
mod themes;
#[cfg(feature = "mpv")]
mod video_surface;
mod video_view;
mod widgets;
pub use app::*;
pub use app_state::*;
pub(crate) use auto_drag::DragList;
pub(crate) use classic::*;
pub(crate) use fonts::*;
use glass::{glass, Pane};
pub(crate) use helpers::*;
pub(crate) use icons::*;
pub(crate) use karaoke::*;
pub(crate) use karaoke_mode::*;
pub use keybinds::{KeyAction, KeybindMsg};
pub(crate) use layout::*;
pub(crate) use pending::*;
pub(crate) use playback_sink::*;
pub use preload::PreloadedAudio;
pub use radio::*;
pub(crate) use romaji::*;
pub use search::*;
pub(crate) use skeleton::*;
pub use state::*;
pub use storage::*;
pub(crate) use theme::*;
pub(crate) use theme_assets::*;
pub(crate) use themes::*;
pub(crate) use widgets::*;
#[cfg(test)]
mod app_tests;
mod artist_shelves;
mod backdrop;
mod better_lyrics_themes;
mod theme_grid;
pub(crate) use backdrop::*;
pub use better_lyrics_themes::StoreThemeMsg;
pub use theme_grid::{ThemeGridMsg, ThemeList};
#[cfg(test)]
mod artist_shelves_tests;
mod autoplay;
mod dialogs_menus;
mod download_files;
mod download_settings;
mod download_videos;
mod downloads;
mod explicit;
mod explore;
#[cfg(all(test, feature = "innertube"))]
mod explore_tests;
mod home_backdrop;
mod home_feed;
#[cfg(all(test, feature = "innertube"))]
mod home_feed_tests;
mod lava;
mod live_vis;
#[cfg(all(test, feature = "innertube"))]
mod reload_tests;
pub(crate) use explicit::*;
mod auto_drag;
mod cloud_queue;
mod library_ops;
mod library_page;
mod lifecycle;
#[cfg(target_os = "macos")]
mod macos_nav;
mod menu_actions;
mod mini_player;
mod np_tabs;
#[cfg(test)]
mod np_tabs_tests;
mod pending;
mod persist;
mod play_report;
mod playback;
#[cfg(feature = "innertube")]
mod playlist_sync;
mod scrobbling;
#[cfg(feature = "innertube")]
pub(crate) use playlist_sync::PlaylistSyncState;
mod player_cards;
mod playlist_mosaic;
mod queue_artwork;
mod release_notes;
mod seek_status;
mod skeleton;
mod strips;
#[cfg(test)]
mod strips_tests;
mod tasks;
mod update;
mod views_main;
mod views_search;
