//! Fast video stream for the music video player. googlevideo trickles
//! one open-ended GET at about the playback rate (mpv's own HTTP reader
//! starves on any seek ahead), but serves ranged requests at full
//! speed. A [`RangedSource`] downloads the stream in [`CHUNK`] ranges on
//! its own thread, starting where mpv reads and then filling the rest,
//! so the whole video lands in memory within seconds and every switch
//! or seek after that is instant. mpv reads it through a custom
//! read-only protocol (`yutuvideo://<n>`, registered per instance).

use crate::backend::PlayerError;
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};

/// Range size per request.
pub const CHUNK: u64 = 1024 * 1024;
/// Largest stream held in memory (a 720p video is tens of MB).
pub const MAX_STREAM_BYTES: u64 = 256 * 1024 * 1024;
/// Longest a read waits for its range before failing (room for a
/// link refresh after a few refused ranges).
const READ_WAIT: std::time::Duration = std::time::Duration::from_secs(45);
/// Failed ranges in a row retried before the source gives up (with no
/// way to refresh its link).
const MAX_FAILURES: u32 = 6;
/// Failed ranges in a row before the link is refreshed.
const REFRESH_AFTER: u32 = 2;
/// Refreshes in a row (no range landing between them) before the
/// source gives up.
const MAX_REFRESHES: u32 = 4;
/// Longest pause between retries.
const MAX_BACKOFF_MS: u64 = 4000;

/// Fetches a fresh stream link (googlevideo links get refused once
/// they age, or on a bad network stretch). Runs on the fetch thread.
pub type Refresh = Box<dyn Fn() -> Option<String> + Send>;

/// Protocol name mpv sees.
pub const PROTOCOL: &str = "yutuvideo";

#[derive(Default)]
struct State {
    chunks: BTreeMap<u64, bytes::Bytes>,
    total: Option<u64>,
    /// Where mpv reads now: the fetcher serves this chunk first.
    want: u64,
    failed: bool,
}

/// One video stream being downloaded in ranges.
pub struct RangedSource {
    state: Mutex<State>,
    cond: Condvar,
    closed: AtomicBool,
}

impl RangedSource {
    /// Start downloading `url` (allowlisted hosts only) on a thread of
    /// its own.
    pub fn start(url: String) -> Arc<Self> {
        Self::start_with(url, None)
    }

    /// [`Self::start`] with a way to fetch a fresh link: refused ranges
    /// then get a new link instead of ending the stream.
    pub fn start_with(url: String, refresh: Option<Refresh>) -> Arc<Self> {
        let source = Arc::new(Self {
            state: Mutex::new(State::default()),
            cond: Condvar::new(),
            closed: AtomicBool::new(false),
        });
        let worker = source.clone();
        let spawned = std::thread::Builder::new()
            .name("yutu-video-fetch".into())
            .spawn(move || worker.fetch_loop(url, refresh));
        if spawned.is_err() {
            source.fail();
        }
        source
    }

    /// Stop downloading; blocked reads return an error.
    pub fn close(&self) {
        self.closed.store(true, Ordering::Release);
        self.cond.notify_all();
    }

    fn fail(&self) {
        if let Ok(mut s) = self.state.lock() {
            s.failed = true;
        }
        self.cond.notify_all();
    }

    /// Bytes downloaded so far.
    #[must_use]
    pub fn buffered(&self) -> u64 {
        self.state
            .lock()
            .map(|s| s.chunks.values().map(|c| c.len() as u64).sum())
            .unwrap_or(0)
    }

    /// Total length, waiting for the first answer.
    fn total(&self) -> Option<u64> {
        let mut s = self.state.lock().ok()?;
        let deadline = std::time::Instant::now() + READ_WAIT;
        while s.total.is_none() && !s.failed && !self.closed.load(Ordering::Acquire) {
            let left = deadline.checked_duration_since(std::time::Instant::now())?;
            s = self.cond.wait_timeout(s, left).ok()?.0;
        }
        s.total
    }

    /// Copy bytes at `pos` into `buf`, waiting for their range. `None`
    /// on failure, `Some(0)` at the end.
    fn read_at(&self, pos: u64, buf: &mut [u8]) -> Option<usize> {
        let total = self.total()?;
        if pos >= total {
            return Some(0);
        }
        let index = pos / CHUNK;
        let mut s = self.state.lock().ok()?;
        if s.want != index {
            s.want = index;
            self.cond.notify_all();
        }
        let deadline = std::time::Instant::now() + READ_WAIT;
        loop {
            if self.closed.load(Ordering::Acquire) || s.failed {
                return None;
            }
            if let Some(chunk) = s.chunks.get(&index) {
                let offset = (pos - index * CHUNK) as usize;
                if offset >= chunk.len() {
                    return None;
                }
                let n = buf.len().min(chunk.len() - offset);
                buf[..n].copy_from_slice(&chunk[offset..offset + n]);
                // Read-ahead hint: the next chunk is wanted soon.
                if offset + n == chunk.len() {
                    s.want = index + 1;
                    self.cond.notify_all();
                }
                return Some(n);
            }
            let left = deadline.checked_duration_since(std::time::Instant::now())?;
            s = self.cond.wait_timeout(s, left).ok()?.0;
        }
    }

    /// Next chunk to fetch: the one mpv waits for, then onward from
    /// there, then from the start. `None` once everything is in.
    fn next_missing(s: &State) -> Option<u64> {
        let Some(total) = s.total else {
            return Some(0);
        };
        let count = total.div_ceil(CHUNK);
        (s.want..count)
            .chain(0..s.want.min(count))
            .find(|i| !s.chunks.contains_key(i))
    }

    fn fetch_loop(self: Arc<Self>, mut url: String, refresh: Option<Refresh>) {
        if !crate::backend::is_fetchable(&url) {
            return self.fail();
        }
        let Ok(rt) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        else {
            return self.fail();
        };
        let client = crate::backend::new_http_client();
        let mut failures = 0u32;
        let mut refreshes = 0u32;
        while !self.closed.load(Ordering::Acquire) {
            let Some(index) = self.state.lock().ok().and_then(|s| Self::next_missing(&s)) else {
                // Everything is in: nothing left to do.
                return;
            };
            let start = index * CHUNK;
            let end = start + CHUNK - 1;
            match rt.block_on(crate::backend::fetch_range(&client, &url, start, end)) {
                Ok((body, total)) => {
                    let Ok(mut s) = self.state.lock() else {
                        return;
                    };
                    let total = total.or(s.total).unwrap_or(body.len() as u64);
                    if total > MAX_STREAM_BYTES || body.is_empty() {
                        drop(s);
                        return self.fail();
                    }
                    s.total = Some(total);
                    if body.len() as u64 > CHUNK {
                        // Server ignored the range: keep the whole body
                        // split into chunks.
                        for (i, part) in body.chunks(CHUNK as usize).enumerate() {
                            s.chunks.insert(i as u64, body.slice_ref(part));
                        }
                    } else {
                        s.chunks.insert(index, body);
                    }
                    failures = 0;
                    refreshes = 0;
                    drop(s);
                    self.cond.notify_all();
                }
                Err(e) => {
                    failures += 1;
                    match retry_step(failures, refreshes, refresh.is_some()) {
                        Retry::Wait(ms) => std::thread::sleep(std::time::Duration::from_millis(ms)),
                        Retry::Refresh => {
                            refreshes += 1;
                            yutu_core::app_log::warn(
                                "video",
                                format_args!("stream fetch: {e}; refreshing the link"),
                            );
                            let fresh = refresh.as_ref().and_then(|f| f());
                            if self.closed.load(Ordering::Acquire) {
                                return;
                            }
                            match fresh {
                                Some(u) if crate::backend::is_fetchable(&u) => {
                                    url = u;
                                    failures = 0;
                                }
                                _ => std::thread::sleep(std::time::Duration::from_millis(
                                    MAX_BACKOFF_MS,
                                )),
                            }
                        }
                        Retry::GiveUp => {
                            yutu_core::app_log::warn("video", format_args!("stream fetch: {e}"));
                            return self.fail();
                        }
                    }
                }
            }
        }
    }
}

/// Download a whole stream to `path` in ranges, without holding it in
/// memory: its size. Refused ranges retry, then get a fresh link, like a
/// playing video. A failed download leaves no file.
pub async fn save_stream(
    mut url: String,
    refresh: impl Fn() -> Option<String> + Send + Sync + 'static,
    path: &std::path::Path,
) -> Result<u64, String> {
    if !crate::backend::is_fetchable(&url) {
        return Err("blocked untrusted URL".to_string());
    }
    let refresh = Arc::new(refresh);
    let run = async {
        let mut file = std::fs::File::create(path).map_err(|e| e.to_string())?;
        let client = crate::backend::new_http_client();
        let (mut at, mut failures, mut refreshes) = (0u64, 0u32, 0u32);
        loop {
            match crate::backend::fetch_range(&client, &url, at, at + CHUNK - 1).await {
                Ok((body, total)) => {
                    if body.is_empty() {
                        return Err("the server sent no video".to_string());
                    }
                    std::io::Write::write_all(&mut file, &body).map_err(|e| e.to_string())?;
                    at += body.len() as u64;
                    if at > MAX_STREAM_BYTES || total.is_some_and(|t| t > MAX_STREAM_BYTES) {
                        return Err("the video is too large".to_string());
                    }
                    // No length: the server sent the whole body at once.
                    if total.is_none_or(|t| at >= t) {
                        return Ok(at);
                    }
                    (failures, refreshes) = (0, 0);
                }
                Err(e) => {
                    failures += 1;
                    match retry_step(failures, refreshes, true) {
                        Retry::Wait(ms) => {
                            tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
                        }
                        Retry::Refresh => {
                            refreshes += 1;
                            let ask = refresh.clone();
                            let fresh = tokio::task::spawn_blocking(move || ask()).await;
                            let ok = |u: &String| crate::backend::is_fetchable(u);
                            if let Some(fresh) = fresh.ok().flatten().filter(ok) {
                                url = fresh;
                                failures = 0;
                            }
                        }
                        Retry::GiveUp => return Err(e.to_string()),
                    }
                }
            }
        }
    };
    let result = run.await;
    if result.is_err() {
        let _ = std::fs::remove_file(path);
    }
    result
}

impl Drop for RangedSource {
    fn drop(&mut self) {
        self.close();
    }
}

/// Sources mpv may open, by number (`yutuvideo://<n>`).
#[derive(Default)]
pub(crate) struct Registry {
    sources: Mutex<BTreeMap<u64, Arc<RangedSource>>>,
    next: AtomicU64,
}

impl Registry {
    /// Register a source; returns the URI mpv opens it by. Older
    /// sources are dropped (one video at a time).
    pub(crate) fn add(&self, source: Arc<RangedSource>) -> String {
        let n = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        if let Ok(mut map) = self.sources.lock() {
            for old in map.values() {
                old.close();
            }
            map.clear();
            map.insert(n, source);
        }
        format!("{PROTOCOL}://{n}")
    }

    /// Close and forget every source.
    pub(crate) fn clear(&self) {
        if let Ok(mut map) = self.sources.lock() {
            for old in map.values() {
                old.close();
            }
            map.clear();
        }
    }

    fn get(&self, uri: &str) -> Option<Arc<RangedSource>> {
        let n: u64 = uri
            .strip_prefix(PROTOCOL)?
            .strip_prefix("://")?
            .parse()
            .ok()?;
        self.sources.lock().ok()?.get(&n).cloned()
    }
}

/// What one open stream holds (mpv's cookie).
struct Cookie {
    source: Arc<RangedSource>,
    pos: u64,
}

/// Register the protocol on `mpv`. `registry` must outlive the mpv
/// core (mpv keeps the pointer until it is destroyed).
pub(crate) fn register(mpv: &libmpv2::Mpv, registry: &Arc<Registry>) -> Result<(), PlayerError> {
    let name = std::ffi::CString::new(PROTOCOL).expect("static");
    // SAFETY: live handle; the registry pointer stays valid for the
    // core's lifetime (owner contract above).
    let rc = unsafe {
        libmpv2_sys::mpv_stream_cb_add_ro(
            mpv.ctx.as_ptr(),
            name.as_ptr(),
            Arc::as_ptr(registry) as *mut c_void,
            Some(open_cb),
        )
    };
    if rc < 0 {
        return Err(PlayerError::NoDevice(format!(
            "mpv stream protocol unavailable ({rc})"
        )));
    }
    Ok(())
}

unsafe extern "C" fn open_cb(
    user_data: *mut c_void,
    uri: *mut std::os::raw::c_char,
    info: *mut libmpv2_sys::mpv_stream_cb_info,
) -> std::os::raw::c_int {
    // SAFETY: `user_data` is the registry registered in `register`,
    // `uri` a C string from mpv, `info` mpv's out struct.
    let registry = unsafe { &*(user_data as *const Registry) };
    let uri = unsafe { std::ffi::CStr::from_ptr(uri) }.to_string_lossy();
    let Some(source) = registry.get(&uri) else {
        return libmpv2_sys::mpv_error_MPV_ERROR_LOADING_FAILED;
    };
    let cookie = Box::into_raw(Box::new(Cookie { source, pos: 0 }));
    unsafe {
        (*info).cookie = cookie as *mut c_void;
        (*info).read_fn = Some(read_cb);
        (*info).seek_fn = Some(seek_cb);
        (*info).size_fn = Some(size_cb);
        (*info).close_fn = Some(close_cb);
        (*info).cancel_fn = Some(cancel_cb);
    }
    0
}

unsafe extern "C" fn read_cb(cookie: *mut c_void, buf: *mut std::os::raw::c_char, n: u64) -> i64 {
    // SAFETY: cookie from `open_cb`; mpv hands a writable buffer of `n`.
    let c = unsafe { &mut *(cookie as *mut Cookie) };
    let out = unsafe { std::slice::from_raw_parts_mut(buf as *mut u8, n as usize) };
    match c.source.read_at(c.pos, out) {
        Some(read) => {
            c.pos += read as u64;
            read as i64
        }
        None => -1,
    }
}

unsafe extern "C" fn seek_cb(cookie: *mut c_void, offset: i64) -> i64 {
    // SAFETY: cookie from `open_cb`.
    let c = unsafe { &mut *(cookie as *mut Cookie) };
    let Ok(offset) = u64::try_from(offset) else {
        return i64::from(libmpv2_sys::mpv_error_MPV_ERROR_GENERIC);
    };
    c.pos = offset;
    offset as i64
}

unsafe extern "C" fn size_cb(cookie: *mut c_void) -> i64 {
    // SAFETY: cookie from `open_cb`.
    let c = unsafe { &*(cookie as *const Cookie) };
    c.source.total().map_or(
        i64::from(libmpv2_sys::mpv_error_MPV_ERROR_UNSUPPORTED),
        |t| t as i64,
    )
}

unsafe extern "C" fn close_cb(cookie: *mut c_void) {
    // SAFETY: cookie from `open_cb`, closed once by mpv.
    drop(unsafe { Box::from_raw(cookie as *mut Cookie) });
}

unsafe extern "C" fn cancel_cb(cookie: *mut c_void) {
    // SAFETY: cookie from `open_cb` (mpv calls this before close).
    let c = unsafe { &*(cookie as *const Cookie) };
    c.source.close();
}

/// What a failed range does next.
#[derive(Debug, PartialEq)]
enum Retry {
    /// Try the same link again after this many ms.
    Wait(u64),
    /// Fetch a fresh link first.
    Refresh,
    /// The stream ends here.
    GiveUp,
}

/// Retry policy: `failures` ranges failed in a row, `refreshes` links
/// fetched since the last range landed. With a refresher a stuck link
/// gets replaced (a few times) instead of ending the stream.
fn retry_step(failures: u32, refreshes: u32, can_refresh: bool) -> Retry {
    if can_refresh {
        if failures >= REFRESH_AFTER {
            return if refreshes >= MAX_REFRESHES {
                Retry::GiveUp
            } else {
                Retry::Refresh
            };
        }
    } else if failures >= MAX_FAILURES {
        return Retry::GiveUp;
    }
    Retry::Wait((300 * u64::from(failures)).min(MAX_BACKOFF_MS))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(total: u64, have: &[u64], want: u64) -> State {
        State {
            chunks: have.iter().map(|i| (*i, bytes::Bytes::new())).collect(),
            total: Some(total),
            want,
            failed: false,
        }
    }

    #[test]
    fn fetches_where_mpv_reads_then_onward_then_from_the_start() {
        let total = CHUNK * 5;
        assert_eq!(RangedSource::next_missing(&state(total, &[], 3)), Some(3));
        assert_eq!(RangedSource::next_missing(&state(total, &[3], 3)), Some(4));
        assert_eq!(
            RangedSource::next_missing(&state(total, &[3, 4], 3)),
            Some(0)
        );
        assert_eq!(
            RangedSource::next_missing(&state(total, &[0, 1, 2, 3, 4], 0)),
            None
        );
    }

    #[test]
    fn refused_ranges_refresh_the_link_before_giving_up() {
        // No refresher: a few backed-off retries, then the end.
        assert_eq!(retry_step(1, 0, false), Retry::Wait(300));
        assert_eq!(retry_step(5, 0, false), Retry::Wait(1500));
        assert_eq!(retry_step(MAX_FAILURES, 0, false), Retry::GiveUp);
        // A refresher: a second refusal in a row fetches a new link,
        // and only links that keep failing end the stream.
        assert_eq!(retry_step(1, 0, true), Retry::Wait(300));
        assert_eq!(retry_step(REFRESH_AFTER, 0, true), Retry::Refresh);
        assert_eq!(
            retry_step(REFRESH_AFTER, MAX_REFRESHES - 1, true),
            Retry::Refresh
        );
        assert_eq!(
            retry_step(REFRESH_AFTER, MAX_REFRESHES, true),
            Retry::GiveUp
        );
    }

    #[test]
    fn first_request_learns_the_length() {
        assert_eq!(RangedSource::next_missing(&State::default()), Some(0));
    }

    #[test]
    fn registry_keeps_one_source_and_parses_its_uri() {
        let reg = Registry::default();
        let a = RangedSource::start("https://evil.example/x".into());
        let uri_a = reg.add(a.clone());
        assert!(reg.get(&uri_a).is_some());
        let uri_b = reg.add(RangedSource::start("https://evil.example/y".into()));
        assert!(reg.get(&uri_a).is_none());
        assert!(reg.get(&uri_b).is_some());
        assert!(a.closed.load(Ordering::Acquire));
        assert!(reg.get("yutuvideo://nope").is_none());
        reg.clear();
        assert!(reg.get(&uri_b).is_none());
    }

    /// Downloads a whole real video stream through the fetcher (env
    /// `YUTU_TEST_VIDEO_ID`, default a 6 min 1080p video) and checks
    /// every range arrives.
    #[test]
    #[ignore = "network + yt-dlp"]
    fn downloads_a_whole_video_live() {
        let bin = std::env::var("YUTU_YTDLP_BIN").unwrap_or_else(|_| "yt-dlp".into());
        let id = std::env::var("YUTU_TEST_VIDEO_ID").unwrap_or_else(|_| "fJ9rUzIMcZQ".into());
        let (url, _) = yutu_core::ytdlp::resolve_video_urls(&bin, &id, 1080).expect("resolve");
        let source = RangedSource::start(url);
        let total = source.total().expect("length");
        let began = std::time::Instant::now();
        while source.buffered() < total {
            let failed = source.state.lock().map(|s| s.failed).unwrap_or(true);
            assert!(!failed, "failed at {} of {total} bytes", source.buffered());
            assert!(began.elapsed().as_secs() < 240, "too slow");
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        eprintln!("{total} bytes in {:?}", began.elapsed());
    }

    #[test]
    #[ignore = "network + yt-dlp"]
    fn saves_a_whole_video_live() {
        let bin = std::env::var("YUTU_YTDLP_BIN").unwrap_or_else(|_| "yt-dlp".into());
        let id = std::env::var("YUTU_TEST_VIDEO_ID").unwrap_or_else(|_| "F8qqWkmtCG0".into());
        let (url, _) = yutu_core::ytdlp::resolve_video_urls(&bin, &id, 360).expect("resolve");
        let path = std::env::temp_dir().join(format!("yutu-save-{}.video", std::process::id()));
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let size = rt
            .block_on(save_stream(url, || None, &path))
            .expect("download");
        assert!(size > CHUNK, "{size}");
        assert_eq!(std::fs::metadata(&path).unwrap().len(), size);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_refused_download_leaves_no_file() {
        let path = std::env::temp_dir().join(format!("yutu-refused-{}.video", std::process::id()));
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let url = "https://evil.example/v.mp4".to_string();
        assert!(rt.block_on(save_stream(url, || None, &path)).is_err());
        assert!(!path.exists());
    }

    #[test]
    fn untrusted_urls_fail_the_source() {
        let source = RangedSource::start("https://evil.example/x".into());
        let mut buf = [0u8; 4];
        assert_eq!(source.read_at(0, &mut buf), None);
    }
}
