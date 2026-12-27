//! yutu-desktop: OS integration (MPRIS on Linux, Now Playing on macOS,
//! SMTC on Windows).
//!
//! * [`mpris`] : Linux MPRIS2 D-Bus service skeleton (`zbus`-based).
//! * [`discord`] : Discord Rich Presence over the local IPC socket.
//! * [`sleep_guard`] : blocks idle system sleep while music plays.
//! * [`tray`] : toolkit-free tray state model feeding a future tray backend.
//! * [`media`] : shared souvlaki driver behind the macOS/Windows shims.
//! * [`macos`] : macOS Now Playing + media keys driver (souvlaki).
//! * [`windows`] : Windows SMTC + media keys driver (souvlaki).
//! * [`macos_notes`] : macOS integration plan (kept: design constraints).
//! * `macos_window` : macOS-only mini player resize fix (layer gravity).
//! * `windows_window` : Windows-only DWM tweaks (mini player rounded
//!   corners, main window backdrop: Mica, Mica Alt, Acrylic) and main
//!   window show/hide.

/// MPRIS identity advertised on D-Bus.
pub const MPRIS_IDENTITY: &str = "yutu-mux";

pub mod discord;
#[cfg(target_os = "linux")]
pub mod hyprland;
pub mod macos;
pub mod macos_nav;
pub mod macos_notes;
#[cfg(target_os = "macos")]
pub mod macos_window;
pub mod media;
pub mod mpris;
#[cfg(test)]
mod mpris_tests;
pub mod sleep_guard;
pub mod tray;
pub mod windows;
#[cfg(target_os = "windows")]
pub mod windows_window;

pub use mpris::{
    LoopStatus, MprisPlayer, MprisRoot, MprisService, PlaybackStatus, PlayerCommand, SharedPlayer,
    KEY_ALBUM, KEY_ARTIST, KEY_ART_URL, KEY_LENGTH, KEY_TITLE, KEY_TRACK_ID, OBJECT_PATH,
    SERVICE_NAME,
};
pub use tray::TrayState;

/// Metadata mapped to MPRIS fields; pure data for unit tests.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NowPlaying {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub track_id: String,
    pub length_secs: u32,
    pub art_url: String,
}

impl NowPlaying {
    pub fn mpris_track_id(&self) -> String {
        format!("/yutu_mux/{}", self.track_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn track_id_format() {
        let n = NowPlaying {
            track_id: "m1".into(),
            ..Default::default()
        };
        assert_eq!(n.mpris_track_id(), "/yutu_mux/m1");
    }
}
