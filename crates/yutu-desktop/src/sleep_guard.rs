//! Keep the computer awake while music plays.
//!
//! Idle suspend stops playback mid-song, so while the shared player
//! reports `Playing` the app holds a system-sleep inhibitor. Only system
//! sleep is blocked: the screen may still blank, dim, or lock as usual,
//! except while the app is fullscreen (Now Playing or a music video,
//! [`set_fullscreen`]): then a second, display hold keeps the screen on
//! too, like a video player.
//!
//! * Linux: systemd-logind `Inhibit("sleep", ..., "block")`. The returned
//!   file descriptor is the lock; dropping it releases it. GNOME, KDE,
//!   and logind's own `IdleAction` all honor it.
//! * macOS: IOKit `PreventUserIdleSystemSleep` power assertion (the
//!   display may still sleep).
//! * Windows: `SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED)`
//!   on the guard thread (no `ES_DISPLAY_REQUIRED`, so the screen may
//!   turn off).
//!
//! Display hold (fullscreen + playing):
//!
//! * Linux: `org.freedesktop.ScreenSaver.Inhibit` on the session bus
//!   (KDE, hypridle, xfce, ...), else the portal's `Inhibit` with the
//!   idle flag (GNOME), plus a logind `idle` lock (swayidle, hypridle).
//!   The hold owns its session connection: closing it releases the
//!   inhibitors even if `UnInhibit` never ran.
//! * macOS: `PreventUserIdleDisplaySleep` power assertion.
//! * Windows: `ES_DISPLAY_REQUIRED` added to the guard thread's state.
//!
//! Rules: the hold is taken as soon as playback starts and released once
//! playback has been off for [`RELEASE_GRACE`] (track changes and buffering
//! briefly leave `Playing`; a short grace avoids flapping the lock, and an
//! overdue idle timer firing in that gap). The display hold follows the
//! same grace but drops at once when fullscreen ends. Failures log once
//! and the app plays on without the guard.

use crate::mpris::{PlaybackStatus, SharedPlayer};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Whether the app is fullscreen right now (written by the UI).
static FULLSCREEN: AtomicBool = AtomicBool::new(false);

/// Tell the guard whether the app is fullscreen. Cheap (one atomic
/// store): the UI calls it after every update. While fullscreen and
/// playing, the screen is kept on as well.
pub fn set_fullscreen(on: bool) {
    FULLSCREEN.store(on, Ordering::Relaxed);
}

/// How long playback must stay off before the sleep hold is dropped.
pub const RELEASE_GRACE: Duration = Duration::from_secs(15);

/// How often the guard thread samples the player status.
const POLL: Duration = Duration::from_secs(1);

/// Pure hold/release decision, separated from the OS calls for tests.
#[derive(Debug, Default)]
pub struct SleepPolicy {
    /// Last instant the player was seen `Playing`.
    last_playing: Option<Instant>,
}

impl SleepPolicy {
    /// Whether the sleep hold should be held right now.
    pub fn want_hold(&mut self, status: PlaybackStatus, now: Instant) -> bool {
        if status == PlaybackStatus::Playing {
            self.last_playing = Some(now);
            return true;
        }
        self.last_playing
            .is_some_and(|t| now.saturating_duration_since(t) < RELEASE_GRACE)
    }

    /// Whether the display hold should be held: only on top of the sleep
    /// hold (`hold`, from [`Self::want_hold`]) and only while fullscreen.
    pub fn want_display(hold: bool, fullscreen: bool) -> bool {
        hold && fullscreen
    }
}

/// Track one hold: take it when wanted, drop it when not. A failure
/// logs once per streak (not once per second) and leaves `slot` empty.
fn sync_hold<H>(
    slot: &mut Option<H>,
    want: bool,
    warned: &mut bool,
    what: &str,
    acquire: impl FnOnce() -> Result<H, String>,
) {
    match (want, slot.is_some()) {
        (true, false) => match acquire() {
            Ok(h) => {
                *slot = Some(h);
                *warned = false;
            }
            Err(e) => {
                if !*warned {
                    yutu_core::app_log::warn("sleep-guard", format_args!("cannot {what}: {e}"));
                    *warned = true;
                }
            }
        },
        (false, true) => *slot = None,
        _ => {}
    }
}

/// Spawn the guard thread. Best effort: platforms without a backend
/// (or a missing bus) just log and play on.
pub fn spawn_sleep_guard(state: SharedPlayer) {
    let spawned = std::thread::Builder::new()
        .name("sleep-guard".into())
        .spawn(move || run(state));
    if let Err(e) = spawned {
        yutu_core::app_log::warn("sleep-guard", format_args!("thread: {e}"));
    }
}

fn run(state: SharedPlayer) {
    let mut policy = SleepPolicy::default();
    let mut backend = platform::Backend::new();
    let mut hold: Option<platform::Hold> = None;
    let mut display: Option<platform::DisplayHold> = None;
    let (mut warned, mut display_warned) = (false, false);
    loop {
        let status = state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .status();
        let want = policy.want_hold(status, Instant::now());
        let want_display = SleepPolicy::want_display(want, FULLSCREEN.load(Ordering::Relaxed));
        // Display first: on Windows its release falls back to the plain
        // sleep hold, which the sleep step below may then drop as well.
        sync_hold(
            &mut display,
            want_display,
            &mut display_warned,
            "keep the screen on",
            platform::DisplayHold::acquire,
        );
        sync_hold(&mut hold, want, &mut warned, "block system sleep", || {
            backend.acquire()
        });
        std::thread::sleep(POLL);
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use zbus::blocking::Connection;
    use zbus::zvariant::OwnedFd;

    /// Cached system-bus connection (reconnects after a failure).
    #[derive(Default)]
    pub struct Backend {
        conn: Option<Connection>,
    }

    /// logind inhibitor lock: closing the fd releases it.
    pub struct Hold {
        _fd: OwnedFd,
    }

    impl Backend {
        pub fn new() -> Self {
            Self::default()
        }

        pub fn acquire(&mut self) -> Result<Hold, String> {
            let conn = match &self.conn {
                Some(conn) => conn.clone(),
                None => {
                    let conn = Connection::system().map_err(|e| e.to_string())?;
                    self.conn = Some(conn.clone());
                    conn
                }
            };
            let reply = conn
                .call_method(
                    Some("org.freedesktop.login1"),
                    "/org/freedesktop/login1",
                    Some("org.freedesktop.login1.Manager"),
                    "Inhibit",
                    &("sleep", crate::MPRIS_IDENTITY, "Playing music", "block"),
                )
                .map_err(|e| {
                    self.conn = None;
                    e.to_string()
                })?;
            let fd: OwnedFd = reply.body().deserialize().map_err(|e| e.to_string())?;
            Ok(Hold { _fd: fd })
        }
    }

    /// Screen-on hold: every inhibitor that could be taken. Dropping it
    /// releases them (explicit calls, then the connections close).
    pub struct DisplayHold {
        session: Option<Connection>,
        cookie: Option<u32>,
        portal: Option<zbus::zvariant::OwnedObjectPath>,
        _idle: Option<OwnedFd>,
    }

    const REASON: &str = "Playing music in fullscreen";

    impl DisplayHold {
        pub fn acquire() -> Result<Self, String> {
            let mut errors = Vec::new();
            let mut hold = DisplayHold {
                session: None,
                cookie: None,
                portal: None,
                _idle: logind_idle().map_err(|e| errors.push(e)).ok(),
            };
            match Connection::session() {
                Ok(conn) => {
                    match screensaver_inhibit(&conn) {
                        Ok(cookie) => hold.cookie = Some(cookie),
                        Err(e) => {
                            errors.push(e);
                            // GNOME's ScreenSaver has no Inhibit: the
                            // portal reaches its session manager.
                            match portal_inhibit(&conn) {
                                Ok(handle) => hold.portal = Some(handle),
                                Err(e) => errors.push(e),
                            }
                        }
                    }
                    hold.session = Some(conn);
                }
                Err(e) => errors.push(e.to_string()),
            }
            if hold.cookie.is_none() && hold.portal.is_none() && hold._idle.is_none() {
                return Err(errors.join("; "));
            }
            Ok(hold)
        }
    }

    impl Drop for DisplayHold {
        fn drop(&mut self) {
            let Some(conn) = &self.session else {
                return;
            };
            // Best effort: the connection closing right after releases
            // them anyway on implementations that track the sender.
            if let Some(cookie) = self.cookie {
                let _ = conn.call_method(
                    Some("org.freedesktop.ScreenSaver"),
                    "/org/freedesktop/ScreenSaver",
                    Some("org.freedesktop.ScreenSaver"),
                    "UnInhibit",
                    &(cookie,),
                );
            }
            if let Some(handle) = &self.portal {
                let _ = conn.call_method(
                    Some("org.freedesktop.portal.Desktop"),
                    handle.as_ref(),
                    Some("org.freedesktop.portal.Request"),
                    "Close",
                    &(),
                );
            }
        }
    }

    fn screensaver_inhibit(conn: &Connection) -> Result<u32, String> {
        let reply = conn
            .call_method(
                Some("org.freedesktop.ScreenSaver"),
                "/org/freedesktop/ScreenSaver",
                Some("org.freedesktop.ScreenSaver"),
                "Inhibit",
                &(crate::MPRIS_IDENTITY, REASON),
            )
            .map_err(|e| format!("ScreenSaver: {e}"))?;
        reply.body().deserialize().map_err(|e| e.to_string())
    }

    /// Portal flag for "idle" (screen blank / screensaver).
    const PORTAL_INHIBIT_IDLE: u32 = 8;

    fn portal_inhibit(conn: &Connection) -> Result<zbus::zvariant::OwnedObjectPath, String> {
        let mut options = std::collections::HashMap::new();
        options.insert("reason", zbus::zvariant::Value::from(REASON));
        let reply = conn
            .call_method(
                Some("org.freedesktop.portal.Desktop"),
                "/org/freedesktop/portal/desktop",
                Some("org.freedesktop.portal.Inhibit"),
                "Inhibit",
                &("", PORTAL_INHIBIT_IDLE, options),
            )
            .map_err(|e| format!("portal: {e}"))?;
        reply.body().deserialize().map_err(|e| e.to_string())
    }

    fn logind_idle() -> Result<OwnedFd, String> {
        let conn = Connection::system().map_err(|e| e.to_string())?;
        let reply = conn
            .call_method(
                Some("org.freedesktop.login1"),
                "/org/freedesktop/login1",
                Some("org.freedesktop.login1.Manager"),
                "Inhibit",
                &("idle", crate::MPRIS_IDENTITY, REASON, "block"),
            )
            .map_err(|e| format!("logind: {e}"))?;
        reply.body().deserialize().map_err(|e| e.to_string())
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use std::ffi::{c_char, c_void, CStr};

    type CFStringRef = *const c_void;

    const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
    const K_IOPM_ASSERTION_LEVEL_ON: u32 = 255;
    const K_IO_RETURN_SUCCESS: i32 = 0;

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFStringCreateWithCString(
            alloc: *const c_void,
            c_str: *const c_char,
            encoding: u32,
        ) -> CFStringRef;
        fn CFRelease(cf: *const c_void);
    }

    #[link(name = "IOKit", kind = "framework")]
    extern "C" {
        fn IOPMAssertionCreateWithName(
            assertion_type: CFStringRef,
            level: u32,
            name: CFStringRef,
            id: *mut u32,
        ) -> i32;
        fn IOPMAssertionRelease(id: u32) -> i32;
    }

    pub struct Backend;

    /// IOKit power assertion, released on drop.
    pub struct Hold {
        id: u32,
    }

    impl Drop for Hold {
        fn drop(&mut self) {
            // SAFETY: `id` came from a successful IOPMAssertionCreateWithName
            // and is released exactly once here.
            unsafe {
                IOPMAssertionRelease(self.id);
            }
        }
    }

    fn cf_string(s: &CStr) -> Result<CFStringRef, String> {
        // SAFETY: `s` is a valid NUL-terminated string for the call.
        let r = unsafe {
            CFStringCreateWithCString(std::ptr::null(), s.as_ptr(), K_CF_STRING_ENCODING_UTF8)
        };
        if r.is_null() {
            Err("CFStringCreateWithCString failed".into())
        } else {
            Ok(r)
        }
    }

    impl Backend {
        pub fn new() -> Self {
            Backend
        }

        pub fn acquire(&mut self) -> Result<Hold, String> {
            assertion(c"PreventUserIdleSystemSleep", c"yutu-mux: playing music")
        }
    }

    /// Screen-on assertion, released on drop.
    pub struct DisplayHold {
        _hold: Hold,
    }

    impl DisplayHold {
        pub fn acquire() -> Result<Self, String> {
            let hold = assertion(
                c"PreventUserIdleDisplaySleep",
                c"yutu-mux: playing music in fullscreen",
            )?;
            Ok(DisplayHold { _hold: hold })
        }
    }

    fn assertion(kind: &CStr, name: &CStr) -> Result<Hold, String> {
        let kind = cf_string(kind)?;
        let name = match cf_string(name) {
            Ok(name) => name,
            Err(e) => {
                // SAFETY: `kind` is a live CFString we own.
                unsafe { CFRelease(kind) };
                return Err(e);
            }
        };
        let mut id = 0u32;
        // SAFETY: both CFStrings are live; `id` is a valid out pointer.
        // The strings are released right after (IOKit retains them).
        let rc = unsafe {
            let rc = IOPMAssertionCreateWithName(kind, K_IOPM_ASSERTION_LEVEL_ON, name, &mut id);
            CFRelease(kind);
            CFRelease(name);
            rc
        };
        if rc == K_IO_RETURN_SUCCESS {
            Ok(Hold { id })
        } else {
            Err(format!("IOPMAssertionCreateWithName returned {rc:#x}"))
        }
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use windows::Win32::System::Power::{
        SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED,
    };

    pub struct Backend;

    /// Thread execution state; cleared on drop. Acquire and drop both run
    /// on the guard thread, which is what the per-thread flag requires.
    pub struct Hold;

    impl Drop for Hold {
        fn drop(&mut self) {
            // SAFETY: plain Win32 call with valid flags.
            unsafe {
                SetThreadExecutionState(ES_CONTINUOUS);
            }
        }
    }

    impl Backend {
        pub fn new() -> Self {
            Backend
        }

        pub fn acquire(&mut self) -> Result<Hold, String> {
            // SAFETY: plain Win32 call with valid flags.
            let prev = unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
            if prev.0 == 0 {
                Err("SetThreadExecutionState failed".into())
            } else {
                Ok(Hold)
            }
        }
    }

    /// Display flag on top of the sleep hold. The state is one value per
    /// thread: dropping this goes back to the plain sleep hold (the guard
    /// drops it before the sleep hold, which then clears everything).
    pub struct DisplayHold;

    impl Drop for DisplayHold {
        fn drop(&mut self) {
            // SAFETY: plain Win32 call with valid flags.
            unsafe {
                SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED);
            }
        }
    }

    impl DisplayHold {
        pub fn acquire() -> Result<Self, String> {
            // SAFETY: plain Win32 call with valid flags.
            let prev = unsafe {
                SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED)
            };
            if prev.0 == 0 {
                Err("SetThreadExecutionState failed".into())
            } else {
                Ok(DisplayHold)
            }
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
mod platform {
    pub struct Backend;

    pub struct Hold;

    pub struct DisplayHold;

    impl Backend {
        pub fn new() -> Self {
            Backend
        }

        pub fn acquire(&mut self) -> Result<Hold, String> {
            Err("not supported on this platform".into())
        }
    }

    impl DisplayHold {
        pub fn acquire() -> Result<Self, String> {
            Err("not supported on this platform".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn holds_while_playing_and_through_the_grace() {
        let mut p = SleepPolicy::default();
        let t0 = Instant::now();
        assert!(!p.want_hold(PlaybackStatus::Stopped, t0));
        assert!(p.want_hold(PlaybackStatus::Playing, t0));
        // A brief gap (track change, buffering) keeps the hold.
        assert!(p.want_hold(PlaybackStatus::Stopped, t0 + Duration::from_secs(3)));
        assert!(p.want_hold(PlaybackStatus::Paused, t0 + RELEASE_GRACE / 2));
    }

    #[test]
    fn releases_after_the_grace() {
        let mut p = SleepPolicy::default();
        let t0 = Instant::now();
        assert!(p.want_hold(PlaybackStatus::Playing, t0));
        assert!(!p.want_hold(PlaybackStatus::Paused, t0 + RELEASE_GRACE));
        // Resuming takes the hold again at once.
        assert!(p.want_hold(PlaybackStatus::Playing, t0 + RELEASE_GRACE * 2));
    }

    #[test]
    fn screen_stays_on_only_fullscreen_and_playing() {
        let mut p = SleepPolicy::default();
        let t0 = Instant::now();
        let hold = p.want_hold(PlaybackStatus::Playing, t0);
        assert!(SleepPolicy::want_display(hold, true));
        // Windowed playback lets the screen turn off.
        assert!(!SleepPolicy::want_display(hold, false));
        // Paused past the grace: the screen may sleep even fullscreen.
        let hold = p.want_hold(PlaybackStatus::Paused, t0 + RELEASE_GRACE);
        assert!(!SleepPolicy::want_display(hold, true));
    }

    #[test]
    fn sync_hold_takes_and_drops() {
        let mut slot = None;
        let mut warned = false;
        sync_hold(&mut slot, true, &mut warned, "t", || Ok(1));
        assert_eq!(slot, Some(1));
        // Held already: no second acquire.
        sync_hold(
            &mut slot,
            true,
            &mut warned,
            "t",
            || -> Result<i32, String> { panic!("acquired twice") },
        );
        sync_hold(&mut slot, false, &mut warned, "t", || Ok(2));
        assert_eq!(slot, None);
        sync_hold(&mut slot, true, &mut warned, "t", || {
            Err::<i32, _>("no".into())
        });
        assert!(slot.is_none() && warned);
    }

    #[test]
    fn never_holds_without_playback() {
        let mut p = SleepPolicy::default();
        let t0 = Instant::now();
        assert!(!p.want_hold(PlaybackStatus::Paused, t0));
        assert!(!p.want_hold(PlaybackStatus::Stopped, t0 + Duration::from_secs(60)));
    }
}

#[cfg(all(test, target_os = "linux"))]
mod live {
    #[test]
    #[ignore = "needs a system bus with logind"]
    fn logind_grants_a_sleep_inhibitor() {
        let _hold = super::platform::Backend::new().acquire().unwrap();
        let out = std::process::Command::new("systemd-inhibit")
            .arg("--list")
            .output()
            .unwrap();
        assert!(String::from_utf8_lossy(&out.stdout).contains("Playing music"));
    }

    #[test]
    #[ignore = "needs a desktop session bus (screensaver or portal)"]
    fn desktop_grants_a_screen_on_hold() {
        let hold = super::platform::DisplayHold::acquire().unwrap();
        drop(hold);
    }
}
