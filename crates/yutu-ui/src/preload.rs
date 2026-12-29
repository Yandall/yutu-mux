//! The next song's audio, downloaded while the current one plays, so
//! Next and the end of a song start it from disk at once.
//!
//! One song ahead only. A file lives while its song is the next or the
//! current one (karaoke may reopen it mid-song) and is deleted when its
//! [`PreloadedAudio`] drops. Files sit in the data folder, not the OS
//! temp dir (RAM on many Linux systems); what a crash leaves goes with
//! the next preload.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use yutu_core::{AudioFormat, Track};

use crate::layout::{PREFETCH_AFTER_SECS, RESOLVE_BYTES_TIMEOUT_SECS};
use crate::{AppState, Message};

/// Largest file preloaded (about 20 minutes at 256 kbps): long mixes
/// stream as usual.
pub(crate) const PRELOAD_MAX_BYTES: u64 = 40 * 1024 * 1024;

/// A downloaded song on disk, deleted with its last clone.
#[derive(Debug, Clone)]
pub struct PreloadedAudio {
    file: Arc<TempAudio>,
    format: Option<AudioFormat>,
}

#[derive(Debug)]
struct TempAudio(PathBuf);

impl Drop for TempAudio {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

pub(crate) struct Preload {
    dir: PathBuf,
    /// The next song's file, and the current one's while it plays.
    files: Vec<(String, PreloadedAudio)>,
    /// Download in flight; dropping the handle cancels it.
    loading: Option<(String, iced::task::Handle)>,
    /// Song already tried during the current one (no retry every Tick).
    attempted: Option<String>,
}

impl Preload {
    pub(crate) fn new(library_path: &str) -> Self {
        let path = Path::new(library_path);
        let name = match path.file_stem().and_then(|s| s.to_str()) {
            Some("library") | None => "preload".to_string(),
            Some(stem) => format!("{stem}-preload"),
        };
        Self {
            dir: path.with_file_name(name),
            files: Vec::new(),
            loading: None,
            attempted: None,
        }
    }

    fn get(&self, id: &str) -> Option<&PreloadedAudio> {
        self.files
            .iter()
            .find(|(i, a)| i == id && a.file.0.is_file())
            .map(|(_, a)| a)
    }

    pub(crate) fn has(&self, id: &str) -> bool {
        self.get(id).is_some()
    }

    /// `id` starts playing: only its own file is still of use.
    pub(crate) fn start_song(&mut self, id: &str) {
        self.files.retain(|(i, _)| i == id);
        self.loading = None;
        self.attempted = None;
    }

    /// Drop a file that did not play. True when there was one.
    pub(crate) fn forget(&mut self, id: &str) -> bool {
        let before = self.files.len();
        self.files.retain(|(i, _)| i != id);
        self.files.len() != before
    }
}

/// The file size a stream URL announces (`clen`).
fn announced_len(url: &str) -> Option<u64> {
    url.split_once('?')?
        .1
        .split('&')
        .find_map(|kv| kv.strip_prefix("clen="))
        .and_then(|v| v.parse().ok())
}

/// Check and write a download.
fn store(dir: &Path, url: &str, bytes: &[u8]) -> Result<PreloadedAudio, String> {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let ext = crate::downloads::audio_ext(bytes).ok_or("the server sent no audio")?;
    let len = bytes.len() as u64;
    if announced_len(url).map_or(len >= PRELOAD_MAX_BYTES, |total| total != len) {
        return Err("incomplete download".into());
    }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    yutu_player::clean_work_dir(dir);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    // Guarded before the write: a failed one leaves nothing behind.
    let file = TempAudio(dir.join(format!("{}-{n}.{ext}", std::process::id())));
    std::fs::write(&file.0, bytes).map_err(|e| e.to_string())?;
    Ok(PreloadedAudio {
        file: Arc::new(file),
        format: AudioFormat::from_stream_url(url),
    })
}

async fn fetch(dir: PathBuf, url: String) -> Result<PreloadedAudio, String> {
    let wait = std::time::Duration::from_secs(RESOLVE_BYTES_TIMEOUT_SECS);
    let bytes = tokio::time::timeout(wait, yutu_player::fetch_prefix(&url, PRELOAD_MAX_BYTES))
        .await
        .map_err(|_| "timed out".to_string())?
        .map_err(|e| e.to_string())?;
    tokio::task::spawn_blocking(move || store(&dir, &url, &bytes))
        .await
        .map_err(|e| e.to_string())?
}

impl AppState {
    /// The next song to download and its URL, when it is time to.
    pub(crate) fn preload_due(&self) -> Option<(String, String)> {
        if self.connection.offline || self.paused || self.position_secs < PREFETCH_AFTER_SECS {
            return None;
        }
        let (id, url) = self.next_known_url()?;
        let skip = self.downloads.is_saved(&id)
            || self.preload.has(&id)
            || self.preload.attempted.as_deref() == Some(id.as_str())
            || announced_len(&url).is_some_and(|len| len >= PRELOAD_MAX_BYTES);
        (!skip).then_some((id, url))
    }

    /// Every Tick: follow the queue's next song.
    pub(crate) fn preload_tick(&mut self) -> iced::Task<Message> {
        let next = self.peek_next_id();
        let live = self.queue.current().map(|t| t.id.clone());
        let p = &mut self.preload;
        p.files
            .retain(|(id, _)| Some(id) == next.as_ref() || Some(id) == live.as_ref());
        if p.loading
            .as_ref()
            .is_some_and(|(id, _)| Some(id) != next.as_ref())
        {
            p.loading = None;
            // Back in line later, it gets another try.
            p.attempted = None;
        }
        let Some((id, url)) = self.preload_due() else {
            return iced::Task::none();
        };
        let dir = self.preload.dir.clone();
        let track_id = id.clone();
        let (task, handle) =
            iced::Task::perform(fetch(dir, url), move |result| Message::AudioPreloaded {
                track_id: track_id.clone(),
                result,
            })
            .abortable();
        self.preload.attempted = Some(id.clone());
        self.preload.loading = Some((id, handle.abort_on_drop()));
        task
    }

    pub(crate) fn audio_preloaded(&mut self, id: String, result: Result<PreloadedAudio, String>) {
        if self.preload.loading.as_ref().is_some_and(|(i, _)| *i == id) {
            self.preload.loading = None;
        }
        match result {
            // The queue changed meanwhile: the file goes with `audio`.
            Ok(_) if self.peek_next_id().as_deref() != Some(id.as_str()) => {}
            Ok(audio) => {
                self.preload.forget(&id);
                self.preload.files.push((id, audio));
            }
            // The song streams as usual.
            Err(e) => {
                yutu_core::app_log::info("yutu-stream", format_args!("preloading {id}: {e}"));
            }
        }
    }

    /// `id` needs no connection: saved, or preloaded.
    pub(crate) fn plays_from_file(&self, id: &str) -> bool {
        self.saved_file(id).is_some() || self.preload.has(id)
    }

    /// Play a song from its saved or preloaded file. False: stream it.
    pub(crate) fn try_play_file(&mut self, t: &Track) -> bool {
        self.try_play_saved(t) || self.try_play_preloaded(t)
    }

    fn try_play_preloaded(&mut self, t: &Track) -> bool {
        let (Some(found), Some(audio)) = (self.preload.get(&t.id).cloned(), &self.audio) else {
            return false;
        };
        if let Err(e) = audio.play_saved_file(&found.file.0, &self.preload.dir, t) {
            yutu_core::app_log::warn("yutu-play", format_args!("preloaded {}: {e}", t.id));
            self.preload.forget(&t.id);
            return false;
        }
        if let Some(format) = found.format {
            self.info.put_stream_format(&t.id, format);
        }
        self.land_playback(t);
        true
    }
}

/// A stored file for tests, in the state's own folder.
#[cfg(test)]
pub(crate) fn fake_audio(s: &AppState, url: &str, bytes: &[u8]) -> Result<PreloadedAudio, String> {
    store(&s.preload.dir, url, bytes)
}

#[cfg(test)]
impl PreloadedAudio {
    pub(crate) fn path(&self) -> &Path {
        &self.file.0
    }
}
