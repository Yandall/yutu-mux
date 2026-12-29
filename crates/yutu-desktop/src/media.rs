//! Shared souvlaki media driver behind the macOS and Windows shims.
//!
//! Shape mirrors the Linux side: the Iced layer keeps publishing into
//! the same shared [`MprisPlayer`] state (no UI changes), and this
//! driver pushes that state to the OS on a 1 Hz watch loop while media
//! keys and OS media panels land in the same
//! [`crate::mpris::PlayerCommand`] inbox the Tick already drains.
//! Everything is best-effort: any failure logs and the GUI runs
//! regardless, like the MPRIS spawn.
//!
//! The souvlaki dependency (and the OS calls) only exist on macOS and
//! Windows: other platforms compile just the pure snapshot helpers,
//! which double as the unit-test surface.

use crate::mpris::MprisPlayer;
#[cfg(any(target_os = "macos", target_os = "windows"))]
use crate::mpris::{PlaybackStatus, PlayerCommand, SharedPlayer};
use crate::NowPlaying;
#[cfg(any(target_os = "macos", target_os = "windows"))]
use crate::MPRIS_IDENTITY;

/// Track-shaped half of the OS state: pushed only when it changes, so
/// the OS media panel is not spammed with identical updates.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MediaMeta {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub track_id: String,
    pub length_secs: u32,
    pub art_url: String,
}

/// Read the track-shaped half out of the shared player state.
#[must_use]
pub fn meta_of(player: &MprisPlayer) -> MediaMeta {
    let t: &NowPlaying = player.now_playing();
    MediaMeta {
        title: t.title.clone(),
        artist: t.artist.clone(),
        album: t.album.clone(),
        track_id: t.track_id.clone(),
        length_secs: t.length_secs,
        art_url: t.art_url.clone(),
    }
}

/// `file://` URL of an absolute path. Anything else than plain ASCII is
/// escaped: `NSURL` gives nothing at all for a raw space.
#[must_use]
pub fn file_url(path: &str) -> String {
    let mut url = String::from("file://");
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || b"/-._~".contains(&b) {
            url.push(char::from(b));
        } else {
            url.push_str(&format!("%{b:02X}"));
        }
    }
    url
}

/// Cover the OS may load. macOS: souvlaki opens it without checking the
/// result, and a cover that does not open (no connection, a broken file)
/// ends the app with an Objective-C exception. So only local files, and
/// only once they opened here.
#[cfg(target_os = "macos")]
fn cover_for_os(url: &str) -> Option<&str> {
    use objc2::rc::{autoreleasepool, Allocated, Retained};
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_core_foundation::CGSize;
    use objc2_foundation::NSString;
    if !url.starts_with("file://") {
        return None;
    }
    let opens = autoreleasepool(|_| {
        let text = NSString::from_str(url);
        // SAFETY: documented AppKit/Foundation calls with matching types;
        // both results may be nil and are checked. `NSImage` may be made
        // off the main thread.
        unsafe {
            let url: Option<Retained<AnyObject>> = msg_send![class!(NSURL), URLWithString: &*text];
            let Some(url) = url else {
                return false;
            };
            let image: Allocated<AnyObject> = msg_send![class!(NSImage), alloc];
            let image: Option<Retained<AnyObject>> = msg_send![image, initWithContentsOfURL: &*url];
            image.is_some_and(|image| {
                let size: CGSize = msg_send![&*image, size];
                size.width > 0.0 && size.height > 0.0
            })
        }
    });
    opens.then_some(url)
}

#[cfg(target_os = "windows")]
fn cover_for_os(url: &str) -> Option<&str> {
    (!url.is_empty()).then_some(url)
}

/// Fixed step for undetermined `Seek` events. Windows FastForward and
/// Rewind buttons report no amount, so a 10s hop keeps them useful
/// (macOS never emits this event: its backend registers no
/// skip-interval commands).
#[cfg(any(target_os = "macos", target_os = "windows"))]
pub(crate) const UNDETERMINED_SEEK_SECS: f64 = 10.0;

/// Map one souvlaki remote event to our command inbox. Desktop-only
/// actions (open/raise/quit) have no mapping.
#[cfg(any(target_os = "macos", target_os = "windows"))]
pub(crate) fn command_from(event: souvlaki::MediaControlEvent) -> Option<PlayerCommand> {
    use souvlaki::{MediaControlEvent as E, SeekDirection};
    let signed = |dir: SeekDirection, secs: f64| match dir {
        SeekDirection::Forward => secs,
        SeekDirection::Backward => -secs,
    };
    match event {
        E::Play => Some(PlayerCommand::Play),
        E::Pause => Some(PlayerCommand::Pause),
        E::Toggle => Some(PlayerCommand::PlayPause),
        E::Next => Some(PlayerCommand::Next),
        E::Previous => Some(PlayerCommand::Previous),
        E::Stop => Some(PlayerCommand::Stop),
        E::SeekBy(dir, amount) => Some(PlayerCommand::Seek(signed(dir, amount.as_secs_f64()))),
        E::Seek(dir) => Some(PlayerCommand::Seek(signed(dir, UNDETERMINED_SEEK_SECS))),
        E::SetPosition(pos) => Some(PlayerCommand::SetPosition(pos.0.as_secs_f64())),
        E::SetVolume(v) => Some(PlayerCommand::SetVolume(v)),
        E::Raise => Some(PlayerCommand::Raise),
        E::OpenUri(_) | E::Quit => None,
    }
}

/// Push the shared state to the OS: metadata on change, playback state
/// plus position every pass (this keeps the OS progress bar live).
/// `hwnd` is the SMTC owner window on Windows (`None` elsewhere);
/// `wait` blocks for one watch interval (Windows pumps its window's
/// messages while waiting). Runs until the process exits; any OS error
/// is logged under `log_module`, never fatal.
#[cfg(any(target_os = "macos", target_os = "windows"))]
pub(crate) fn drive(
    state: SharedPlayer,
    hwnd: Option<*mut std::ffi::c_void>,
    log_module: &str,
    mut wait: impl FnMut(std::time::Duration),
) {
    use souvlaki::{MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig};
    use std::time::Duration;

    let mut controls = match souvlaki::MediaControls::new(PlatformConfig {
        display_name: MPRIS_IDENTITY,
        dbus_name: MPRIS_IDENTITY,
        hwnd,
    }) {
        Ok(c) => c,
        Err(e) => {
            yutu_core::app_log::error(log_module, format_args!("controls unavailable: {e:?}"));
            return;
        }
    };
    let inbox = state.clone();
    if controls
        .attach(move |event| {
            if let Some(cmd) = command_from(event) {
                inbox
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner())
                    .push_command(cmd);
            }
        })
        .is_err()
    {
        yutu_core::app_log::error(log_module, "remote commands unavailable");
        return;
    }
    let mut last_meta = MediaMeta::default();
    let mut last_play: Option<(PlaybackStatus, f64)> = None;
    loop {
        wait(Duration::from_secs(1));
        let (meta, status, position_secs) = {
            let player = state.lock().unwrap_or_else(|poison| poison.into_inner());
            (meta_of(&player), player.status(), player.position_secs())
        };
        // Cleared queues keep the last track card (souvlaki has no
        // clear API): a blank entry would be worse than the just-played
        // one sitting at Stopped. Same gap: a track without art keeps
        // the previous cover, since souvlaki only ever replaces it.
        if meta != last_meta && !meta.track_id.is_empty() {
            last_meta = meta.clone();
            let metadata = MediaMetadata {
                title: Some(meta.title.as_str()),
                artist: Some(meta.artist.as_str()),
                album: Some(meta.album.as_str()),
                cover_url: cover_for_os(&meta.art_url),
                duration: Some(Duration::from_secs(u64::from(meta.length_secs))),
            };
            if controls.set_metadata(metadata).is_err() {
                yutu_core::app_log::error(log_module, "metadata push failed");
            }
            // The new card starts without a clock.
            last_play = None;
        }
        // Playback re-pushes only on real change (frozen pause/stop
        // costs nothing; playing ticks keep progress live). The clock
        // is sanitized: `from_secs_f64` panics on infinite/huge input,
        // and a corrupt value must never kill the driver thread.
        let position_secs = if position_secs.is_finite() {
            position_secs.clamp(0.0, 86_400.0)
        } else {
            0.0
        };
        if last_play.is_none_or(|(s, p)| s != status || p != position_secs) {
            last_play = Some((status, position_secs));
            let progress = Some(MediaPosition(Duration::from_secs_f64(position_secs)));
            let playback = match status {
                PlaybackStatus::Playing => MediaPlayback::Playing { progress },
                PlaybackStatus::Paused => MediaPlayback::Paused { progress },
                PlaybackStatus::Stopped => MediaPlayback::Stopped,
            };
            if controls.set_playback(playback).is_err() {
                yutu_core::app_log::error(log_module, "playback push failed");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mpris::{MprisPlayer, PlaybackStatus};

    fn player() -> MprisPlayer {
        let mut p = MprisPlayer::new(NowPlaying::default(), PlaybackStatus::Stopped, 0.8);
        p.update_track(NowPlaying {
            title: "Song".into(),
            artist: "Band".into(),
            album: "Album".into(),
            track_id: "abc".into(),
            length_secs: 200,
            art_url: "https://example.invalid/x".into(),
        });
        p
    }

    #[test]
    fn meta_snapshot_mirrors_shared_state() {
        let meta = meta_of(&player());
        assert_eq!(meta.title, "Song");
        assert_eq!(meta.artist, "Band");
        assert_eq!(meta.album, "Album");
        assert_eq!(meta.track_id, "abc");
        assert_eq!(meta.length_secs, 200);
        assert_eq!(meta.art_url, "https://example.invalid/x");
    }

    #[test]
    fn unchanged_meta_compares_equal() {
        let (a, b) = (player(), player());
        assert_eq!(meta_of(&a), meta_of(&b));
        let mut c = player();
        c.update_track(NowPlaying {
            title: "Other".into(),
            ..NowPlaying::default()
        });
        assert_ne!(meta_of(&a), meta_of(&c));
    }

    #[test]
    fn file_urls_escape_what_nsurl_refuses() {
        assert_eq!(
            file_url("/Users/Ana María/art/a_1.jpg"),
            "file:///Users/Ana%20Mar%C3%ADa/art/a_1.jpg"
        );
    }

    /// Souvlaki would throw on each of these.
    #[cfg(target_os = "macos")]
    #[test]
    fn covers_that_do_not_open_are_left_out() {
        let broken = std::env::temp_dir().join(format!("yutu-cover-{}.jpg", std::process::id()));
        std::fs::write(&broken, b"not a picture").unwrap();
        let broken_url = file_url(&broken.to_string_lossy());
        for url in [
            "",
            "https://example.invalid/x",
            "file:///nope.jpg",
            &broken_url,
        ] {
            assert_eq!(cover_for_os(url), None, "{url}");
        }
        let _ = std::fs::remove_file(&broken);
    }

    #[test]
    fn empty_art_url_stays_empty() {
        let mut p = player();
        p.update_track(NowPlaying::default());
        assert_eq!(meta_of(&p).art_url, "");
    }

    /// Remote-event mapping (souvlaki types only exist on macOS and
    /// Windows, so this runs under those CI jobs).
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    #[test]
    fn remote_events_map_to_commands() {
        use crate::mpris::PlayerCommand;
        use souvlaki::{MediaControlEvent as E, MediaPosition, SeekDirection};
        use std::time::Duration;
        assert_eq!(command_from(E::Play), Some(PlayerCommand::Play));
        assert_eq!(command_from(E::Pause), Some(PlayerCommand::Pause));
        assert_eq!(command_from(E::Toggle), Some(PlayerCommand::PlayPause));
        assert_eq!(command_from(E::Next), Some(PlayerCommand::Next));
        assert_eq!(command_from(E::Previous), Some(PlayerCommand::Previous));
        assert_eq!(command_from(E::Stop), Some(PlayerCommand::Stop));
        assert_eq!(
            command_from(E::SeekBy(SeekDirection::Backward, Duration::from_secs(10))),
            Some(PlayerCommand::Seek(-10.0))
        );
        assert_eq!(
            command_from(E::Seek(SeekDirection::Forward)),
            Some(PlayerCommand::Seek(UNDETERMINED_SEEK_SECS))
        );
        assert_eq!(
            command_from(E::Seek(SeekDirection::Backward)),
            Some(PlayerCommand::Seek(-UNDETERMINED_SEEK_SECS))
        );
        assert_eq!(
            command_from(E::SetPosition(MediaPosition(Duration::from_secs(42)))),
            Some(PlayerCommand::SetPosition(42.0))
        );
        assert_eq!(command_from(E::Raise), Some(PlayerCommand::Raise));
        assert_eq!(command_from(E::Quit), None);
    }
}
