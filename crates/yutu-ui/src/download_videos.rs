//! Music videos saved with downloaded songs (Settings, Downloads): off
//! by default, one at a time, after the songs. The picture only, as the
//! player shows it (`video_view.rs`): the song keeps its own audio, and
//! the clocks are lined up while downloading so nothing needs a
//! connection later.

use std::time::Instant;

use super::*;
#[cfg(all(feature = "mpv", feature = "innertube"))]
use crate::download_files::INCOMING;
use crate::download_files::VIDEOS_DIR;
#[cfg(all(feature = "mpv", feature = "innertube"))]
use crate::downloads::DownloadMsg;
use yutu_core::video_version::{VersionSource, VideoSegment, VideoVersion};
use yutu_core::{LibraryStore, OfflineVideo, Track};

/// Pref of the switch ("1": on).
pub(crate) const VIDEOS_PREF: &str = "download_videos";

/// Pref of the quality videos are saved at.
pub(crate) const QUALITY_PREF: &str = "download_video_quality";

/// This build can find, save and show music videos.
pub(crate) const AVAILABLE: bool = cfg!(all(feature = "mpv", feature = "innertube"));

/// Failures of videos wait apart from those of their songs.
pub(crate) fn fail_key(id: &str) -> String {
    format!("video:{id}")
}

pub(crate) fn version_of(song_id: &str, v: &OfflineVideo) -> VideoVersion {
    VideoVersion {
        song_id: song_id.to_string(),
        video_id: v.video_id.clone(),
        segments: v
            .segments
            .iter()
            .map(|&(song_ms, video_ms, len_ms)| VideoSegment {
                song_ms,
                video_ms,
                len_ms,
            })
            .collect(),
        source: if v.video_id == song_id {
            VersionSource::Itself
        } else {
            VersionSource::Server
        },
    }
}

/// Look up, download and line up one song's video: `None` when it has
/// none. The file waits in the incoming folder.
#[cfg(all(feature = "mpv", feature = "innertube"))]
async fn fetch_video(
    track: Track,
    known: Option<VideoVersion>,
    auth: yutu_core::SearchAuth,
    height: u32,
    song_file: std::path::PathBuf,
    root: std::path::PathBuf,
) -> Result<Option<OfflineVideo>, String> {
    let version = match known {
        Some(v) => Some(v),
        None => yutu_core::video_version::find_video_version(&track, &auth).await?,
    };
    let Some(mut version) = version else {
        return Ok(None);
    };
    let resolve = {
        let id = version.video_id.clone();
        move || {
            let bin = yutu_core::find_yt_dlp().ok_or("yt-dlp not found")?;
            yutu_core::ytdlp::resolve_video_urls(&bin, &id, height).map_err(|e| e.to_string())
        }
    };
    let (video_url, audio_url) = tokio::task::spawn_blocking(resolve.clone())
        .await
        .map_err(|e| e.to_string())??;
    let name = format!("{}.video", sanitize_filename(&track.id));
    let dir = root.join(INCOMING);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let part = dir.join(&name);
    let refresh = move || resolve().ok().map(|(video, _)| video);
    let bytes = yutu_player::video_stream::save_stream(video_url, refresh, &part).await?;
    if version.needs_alignment() {
        let offset = crate::video_view::align_saved(&song_file, &audio_url).await;
        version.set_offset(offset.unwrap_or(0.0));
    }
    // Named by what it is, so other players open it.
    let mut head = [0u8; 12];
    let read = std::fs::File::open(&part)
        .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut head))
        .map_err(|e| e.to_string());
    let ext = match read.map(|()| crate::downloads::audio_ext(&head)) {
        Ok(Some("m4a")) => "mp4",
        Ok(Some(other)) => other,
        _ => {
            let _ = std::fs::remove_file(&part);
            return Err("the server sent no video".into());
        }
    };
    let file = format!("{INCOMING}/{name}.{ext}");
    std::fs::rename(&part, root.join(&file)).map_err(|e| e.to_string())?;
    Ok(Some(OfflineVideo {
        file,
        bytes,
        height,
        video_id: version.video_id,
        segments: version
            .segments
            .iter()
            .map(|s| (s.song_ms, s.video_ms, s.len_ms))
            .collect(),
    }))
}

impl AppState {
    /// A saved song still to be asked for its video.
    pub(crate) fn next_saved_video(&self, now: Instant) -> Option<Track> {
        let d = &self.downloads;
        if !d.videos_on || d.video_active.is_some() {
            return None;
        }
        #[cfg(feature = "innertube")]
        let signed_in = self.signed_in() && session_unlocked();
        #[cfg(not(feature = "innertube"))]
        let signed_in = false;
        d.saved_ids()
            .iter()
            .filter(|id| d.lacks_video(id) && !d.cooling(&fail_key(id), now))
            .filter_map(|id| self.find_track(id))
            // Only an account knows the videos of songs.
            .find(|t| signed_in || t.is_video)
    }

    #[cfg(all(feature = "mpv", feature = "innertube"))]
    pub(crate) fn video_download_task(&mut self, track: Track) -> iced::Task<Message> {
        let Some(song_file) = self.saved_file(&track.id) else {
            return iced::Task::none();
        };
        let id = track.id.clone();
        self.downloads.video_active = Some(id.clone());
        let known = VideoVersion::of_video_track(&track)
            .or_else(|| self.video.version_of(&track.id).cloned());
        let auth = Self::session_search_auth();
        let (height, root) = (self.download_quality(), self.downloads.dir.clone());
        iced::Task::perform(
            fetch_video(track, known, auth, height, song_file, root),
            move |result| {
                Message::Downloads(DownloadMsg::VideoLanded {
                    id: id.clone(),
                    result,
                })
            },
        )
    }

    #[cfg(not(all(feature = "mpv", feature = "innertube")))]
    pub(crate) fn video_download_task(&mut self, _track: Track) -> iced::Task<Message> {
        iced::Task::none()
    }

    pub(crate) fn video_landed(
        &mut self,
        id: String,
        result: Result<Option<OfflineVideo>, String>,
    ) -> iced::Task<Message> {
        let now = Instant::now();
        self.downloads.video_active = None;
        let wanted = self.downloads.videos_on && self.downloads.lacks_video(&id);
        match result {
            Ok(Some(v)) if !wanted => {
                crate::download_files::remove(&self.downloads.dir, &v.file);
            }
            Ok(found) => {
                if let Some(v) = &found {
                    let version = version_of(&id, v);
                    self.video.versions.insert(id.clone(), Some(version));
                }
                self.downloads.set_video(&id, found);
                self.arrange_downloads(Some(&id));
                self.save_download_rows(std::slice::from_ref(&id));
            }
            Err(e) => {
                yutu_core::app_log::warn("downloads", format_args!("video of {id}: {e}"));
                self.downloads.fail(fail_key(&id), now);
            }
        }
        self.downloads_pump(now)
    }

    /// Quality videos are saved at: the picked one, else the player's.
    pub(crate) fn download_quality(&self) -> u32 {
        (self.downloads.video_quality).unwrap_or_else(|| self.video.quality())
    }

    /// Pick that quality. Saved videos stay as they are.
    pub(crate) fn set_download_quality(&mut self, height: u32) {
        if !yutu_core::ytdlp::VIDEO_HEIGHTS.contains(&height) {
            return;
        }
        self.downloads.video_quality = Some(height);
        if let Ok(store) = LibraryStore::open(&self.library_path) {
            let _ = store.set_pref(QUALITY_PREF, &height.to_string());
        }
    }

    /// The switch. Songs without a video are asked again when it turns
    /// on (one may exist by now); turning it off keeps what is saved.
    pub(crate) fn set_download_videos(&mut self, on: bool) -> iced::Task<Message> {
        self.downloads.videos_on = on && AVAILABLE;
        if let Ok(store) = LibraryStore::open(&self.library_path) {
            let _ = store.set_pref(VIDEOS_PREF, if on { "1" } else { "0" });
        }
        if on {
            let asked = self.downloads.forget_missing_videos();
            self.save_download_rows(&asked);
        }
        self.downloads_pump(Instant::now())
    }

    /// Delete every saved video, and stop saving more.
    pub(crate) fn remove_saved_videos(&mut self) {
        if self.downloads.busy() {
            return;
        }
        let _ = self.set_download_videos(false);
        let (ids, files) = self.downloads.take_videos();
        for rel in files {
            crate::download_files::remove(&self.downloads.dir, &rel);
        }
        self.save_download_rows(&ids);
    }

    /// The saved video of a song, when its file is there.
    pub(crate) fn saved_video(&self, id: &str) -> Option<(std::path::PathBuf, &OfflineVideo)> {
        let v = self.downloads.video(id)?;
        let path = self.downloads.dir.join(&v.file);
        path.is_file().then_some((path, v))
    }

    /// Folder of a video inside the downloads folder.
    pub(crate) fn video_slot(stem: &str, id: &str) -> crate::download_files::Slot {
        crate::download_files::Slot::new(VIDEOS_DIR, stem, id)
    }
}
