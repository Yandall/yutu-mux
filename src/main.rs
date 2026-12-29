// Release builds on Windows are GUI-subsystem (no console window next
// to the app). Debug builds keep the console for diagnostics. Panics
// and errors still land in the log file on every platform, so hiding
// the console loses no trail.
#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

mod ctl;

use std::sync::{Arc, Mutex};
use yutu_desktop::mpris::{MprisPlayer, PlaybackStatus, SharedPlayer};
use yutu_desktop::NowPlaying;

/// Process-wide allocator: returns freed pages to the OS promptly, so
/// image/audio churn does not linger as retained footprint (the macOS
/// "Memory" column counts retained + compressed pages, not just the
/// resident set in "Real Memory").
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// Best-effort MPRIS advertisement on a helper thread. Any failure
/// (headless, no bus) is a logged no-op: the GUI runs regardless.
/// The shared handle is also handed to the UI, which publishes the current
/// track/status/volume on every state change, so external clients
/// (`playerctl`, desktop widgets) observe live updates on property read.
/// `PropertiesChanged` signals on mutation are the remaining follow-up.
/// macOS uses the Now Playing driver instead: this spawn is Linux-only
/// (Windows has no D-Bus session bus, so MPRIS never applies there).
#[cfg(target_os = "linux")]
fn spawn_mpris(state: SharedPlayer) {
    std::thread::spawn(move || {
        let rt = match tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            Ok(rt) => rt,
            Err(e) => {
                yutu_core::app_log::warn("mpris", format_args!("no async runtime: {e}"));
                return;
            }
        };
        let conn = match rt.block_on(yutu_desktop::mpris::serve(state.clone())) {
            Ok(conn) => conn,
            Err(e) => {
                yutu_core::app_log::warn("mpris", format_args!("unavailable: {e}"));
                return;
            }
        };
        // Property-change signals (timeline/track widgets) alongside the
        // connection keeper until the process exits.
        rt.block_on(async {
            let watch = tokio::spawn(yutu_desktop::mpris::watch_and_signal(
                conn.clone(),
                state.clone(),
            ));
            let _ = tokio::signal::ctrl_c().await;
            watch.abort();
        });
    });
}

/// mimalloc v3 option ids (`mi_option_e` in the bundled C header; the
/// Rust bindings carry no constants for these two). The test below
/// pins them against their documented defaults.
const MI_OPTION_ARENA_EAGER_COMMIT: libmimalloc_sys::mi_option_t = 4;
const MI_OPTION_PURGE_DELAY: libmimalloc_sys::mi_option_t = 15;

/// Hand freed Rust memory back to the OS promptly. By default mimalloc
/// keeps freed arena pages resident for 10 s (1 s purge delay x10 for
/// arenas) and commits whole arena chunks up front on Linux: with the
/// per-frame view churn that held ~100 MB for ~40 MB of live data.
/// Immediate purge measured ~100 -> 60-75 MB over an 8 minute session.
/// (Arenas reserved before `main` keep eager commit; later ones don't.)
fn tune_mimalloc() {
    // SAFETY: option setters only store an integer; called first thing
    // in main, before the app spawns threads.
    unsafe {
        libmimalloc_sys::mi_option_set(MI_OPTION_PURGE_DELAY, 0);
        libmimalloc_sys::mi_option_set(MI_OPTION_ARENA_EAGER_COMMIT, 0);
    }
}

/// glibc gives every thread that mallocs its own 64 MB arena (up to
/// 8 per core). Only libmpv, ffmpeg and the GPU driver allocate there
/// (Rust goes to mimalloc), and their per-track threads left ~70 MB
/// of mostly idle arenas after a few songs. Two arenas measured ~40 MB
/// lower with no playback difference. Must run before any thread
/// starts; an explicit `MALLOC_ARENA_MAX` in the environment wins.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn cap_malloc_arenas() {
    if std::env::var_os("MALLOC_ARENA_MAX").is_none() {
        // SAFETY: plain glibc tuning call, made on the main thread
        // before any other thread exists; a failure only keeps the
        // default.
        unsafe {
            libc::mallopt(libc::M_ARENA_MAX, 2);
        }
    }
}

/// Linux: render through Vulkan alone when a Vulkan driver is
/// installed. wgpu's default probe also brings up OpenGL, which maps
/// Mesa's GL driver and LLVM (~15 MB resident) for an adapter iced
/// never picks over Vulkan. Machines without a Vulkan driver (no ICD
/// manifest) keep the default probe, and an explicit WGPU_BACKEND
/// always wins.
#[cfg(target_os = "linux")]
fn pin_vulkan_backend() {
    if std::env::var_os("WGPU_BACKEND").is_some() {
        return;
    }
    let env_dirs = ["XDG_DATA_HOME", "XDG_CONFIG_HOME"]
        .into_iter()
        .filter_map(std::env::var_os)
        .map(std::path::PathBuf::from);
    let explicit = ["VK_DRIVER_FILES", "VK_ICD_FILENAMES"]
        .into_iter()
        .any(|key| std::env::var_os(key).is_some_and(|v| !v.is_empty()));
    let dirs: Vec<std::path::PathBuf> = ["/usr/share", "/usr/local/share", "/etc"]
        .into_iter()
        .map(std::path::PathBuf::from)
        .chain(env_dirs)
        .map(|d| d.join("vulkan/icd.d"))
        .collect();
    if explicit || dirs.iter().any(|d| has_icd_manifest(d)) {
        // Main thread, before any other thread exists (see `main`).
        std::env::set_var("WGPU_BACKEND", "vulkan");
    }
}

/// True when `dir` holds a Vulkan driver manifest (`*.json`).
#[cfg(target_os = "linux")]
fn has_icd_manifest(dir: &std::path::Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|entries| {
        entries
            .flatten()
            .any(|e| e.path().extension().is_some_and(|x| x == "json"))
    })
}

/// Linux: opt this process out of transparent huge pages. With THP
/// set to `always` (CachyOS, Fedora and others ship it), the kernel
/// backs allocator arenas with 2 MB pages, so a few live objects pin
/// a whole huge page: measured 62 of 75 MB of mimalloc RSS against
/// ~15 MB of live data. A GUI's small, scattered heap gains nothing
/// from huge pages. Runs before anything allocates much; a kernel
/// without the flag just keeps the default.
#[cfg(target_os = "linux")]
fn disable_huge_pages() {
    // SAFETY: plain process-flag syscall with integer arguments.
    unsafe {
        libc::prctl(libc::PR_SET_THP_DISABLE, 1, 0, 0, 0);
    }
}

/// Cap the async runtime's worker threads (iced builds it with one
/// worker per CPU core: 16+ threads on a desktop, each with its own
/// stack and allocator pages). The app's async work is network waits,
/// SQLite and short decodes; heavy work already runs on the blocking
/// pool. An explicit TOKIO_WORKER_THREADS wins. Must run before any
/// thread starts.
fn cap_async_workers() {
    if std::env::var_os("TOKIO_WORKER_THREADS").is_none() {
        std::env::set_var("TOKIO_WORKER_THREADS", ASYNC_WORKERS.to_string());
    }
}

/// Worker count for [`cap_async_workers`].
const ASYNC_WORKERS: usize = 4;

fn main() -> iced::Result {
    // The karaoke model's worker process (started by the app itself):
    // no window, no log of its own, nothing else of the app.
    {
        let args: Vec<String> = std::env::args().collect();
        if let Some(code) = yutu_player::karaoke_worker_main(&args) {
            std::process::exit(code);
        }
    }
    #[cfg(target_os = "linux")]
    disable_huge_pages();
    tune_mimalloc();
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    cap_malloc_arenas();
    let args: Vec<String> = std::env::args().collect();
    // `yutu-mux ctl ...` drives an already running instance and exits
    // (no window, no log file of its own).
    if args.get(1).map(String::as_str) == Some("ctl") {
        std::process::exit(ctl::run(&args[2..]));
    }
    // Already running (maybe with only the mini player, or no window
    // at all): that instance shows its main window, this launch ends.
    // Debug builds skip this to run beside an installed instance.
    if yutu_core::activation::enabled()
        && yutu_core::activation::ask_running(&yutu_core::activation::socket_path(
            &yutu_ui::data_dir(),
        ))
    {
        return Ok(());
    }
    #[cfg(target_os = "linux")]
    pin_vulkan_backend();
    cap_async_workers();
    // File logging first (everything below lands in today's log, kept
    // a week): panics are chained into it too, so a wedge or crash
    // always leaves a trail even when stderr is lost (Finder launch).
    yutu_core::app_log::init(&format!("{}/logs", yutu_ui::data_dir()));
    yutu_core::set_cache_dir(yutu_ui::data_dir());
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        yutu_core::app_log::log_panic("panic", &info.to_string());
        default_hook(info);
    }));
    let state: SharedPlayer = Arc::new(Mutex::new(MprisPlayer::new(
        NowPlaying::default(),
        PlaybackStatus::Stopped,
        0.8,
    )));
    // Platform media service on a helper thread (MPRIS on Linux,
    // Now Playing + media keys on macOS, SMTC + media keys on
    // Windows): failures log, GUI runs on.
    #[cfg(target_os = "macos")]
    yutu_desktop::macos::spawn_media_integration(Arc::clone(&state));
    #[cfg(target_os = "linux")]
    spawn_mpris(Arc::clone(&state));
    #[cfg(target_os = "windows")]
    yutu_desktop::windows::spawn_media_integration(Arc::clone(&state));
    // Block idle system sleep while music plays (the screen may still
    // turn off): suspend would otherwise cut the song mid-play.
    yutu_desktop::sleep_guard::spawn_sleep_guard(Arc::clone(&state));
    // Discord "Listening to" card (opt-in; idle until the switch is on).
    yutu_desktop::discord::spawn(Arc::clone(&state));
    // Windows: pin the GPU backend to DX12 unless the user chose one.
    // wgpu's default backend probe hangs on machines with a broken
    // Vulkan/GL stack (no window ever appears, no error either); DX12 is
    // the native API and works where the default does not. Explicit user
    // choice wins: only fill the default when WGPU_BACKEND is unset.
    #[cfg(target_os = "windows")]
    if std::env::var_os("WGPU_BACKEND").is_none() {
        std::env::set_var("WGPU_BACKEND", "dx12");
    }
    // Opt-in control socket for scripts and agents (`yutu-mux ctl`).
    let control =
        yutu_core::control::enabled_from(&args, std::env::var("YUTU_CONTROL").ok().as_deref());
    yutu_ui::run(Some(state), control)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The hardcoded option ids must still name the options we mean:
    /// a mimalloc bump that renumbers `mi_option_e` fails here instead
    /// of silently tuning the wrong knob. Reads the documented v3
    /// defaults before anything sets them.
    #[test]
    fn mimalloc_option_ids_match_their_defaults() {
        // SAFETY: plain option reads.
        let (eager, delay) = unsafe {
            (
                libmimalloc_sys::mi_option_get(MI_OPTION_ARENA_EAGER_COMMIT),
                libmimalloc_sys::mi_option_get(MI_OPTION_PURGE_DELAY),
            )
        };
        assert_eq!(eager, 2, "arena_eager_commit default (2 = on overcommit)");
        assert_eq!(delay, 1000, "purge_delay default (ms)");
    }
}
