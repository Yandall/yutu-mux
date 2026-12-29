# Music video

The synced video beside the song. Read before changing this area.

## Music video

- **Music video** (`yutu_core::video_version`, `yutu-player`
  `video.rs` / `video_stream.rs` / `align.rs`, `yutu-ui/src/video_view.rs`,
  `mpv` feature): songs with a video version get a Song / Video switch
  on Now Playing. The song's audio never changes: the video is a
  second, audio-less libmpv (software render API, frames drawn by
  `video_surface.rs`) that follows the song clock (`sync_step`: speed
  nudge, seek past `HARD_SYNC_SECS`), so switching is instant and never
  cuts the sound. Lookup: only YouTube Music's own `next` counterpart
  (signed in; segment map, else lined up by ear with
  `align::best_offset`, unsure means offset 0). No link means no video,
  as on YouTube Music: no search guesses one. Looked up
  and buffered only while Now Playing or a video window shows; a new
  song drops it. googlevideo trickles open-ended GETs, so mpv reads
  the stream through `yutuvideo://` from 1 MiB ranged fetches (whole
  video in memory). Hover shows full screen (main window, Esc leaves)
  and picture in picture (own frameless on-top window, app id
  `yutu-mux-video`) buttons, bottom-right. One picture at a time: the
  PiP shows a note in Now Playing, full screen closes the PiP, and the
  PiP and the mini player replace each other. Both windows carry
  player controls (existing messages; full screen's bar hides after
  `FS_IDLE` unless paused). PiP resizes from its corner grip on the
  video aspect: Hyprland drags natively with the window's
  `keep_aspect_ratio` set, elsewhere the window is not resizable and
  follows the pointer (`pip_drag_size`, top-left fixed); a size off
  the aspect still snaps once it settles (`pip_snap`). PiP Close
  never raises the main window (Hyprland: focus returns to the
  previous `focusHistoryID` window; macOS: yields activation first,
  like the mini player's Close); Back to app does. Quality
  (`video_quality` pref, `VIDEO_HEIGHTS`): a showing video keeps
  playing while the new stream opens on a standby engine parked
  `SWITCH_LEAD_SECS` (1s) ahead (`switch_step`), doubling per missed
  spot up to `SWITCH_LEAD_MAX_SECS`, then takes over on the clock;
  the alignment offset is kept. Refused stream ranges fetch a fresh
  link (`RangedSource::start_with`, a yt-dlp re-resolve) instead of
  ending the stream. Controls are
  drawers (`fs_anim` / `pip_anim` on the Animate tick, slid with
  `float`). Frames draw through a wgpu shader primitive with one
  texture per window (`video_surface.rs`), never image handles: a
  handle per frame churned iced's atlas and flickered at 720p+. The
  picture pauses whenever nothing shows it (`was_showing`).
- **Click** on the picture toggles pause (Now Playing and full screen;
  an open quality list closes first); a play glyph shows while paused.
  The PiP keeps press-to-move.
- **Waiting**: mpv's `seeking` / `paused-for-cache`
  (`MpvVideo::is_waiting`, read on every sync) keeps the last frame,
  dimmed under the loader, after `WAIT_SPIN_AFTER` (quick seeks inside
  the buffer never flash it). No frame at all spins at once.
- **Streams** come from yt-dlp (`resolve_video_blocking`): anonymous
  first, then as the account (`resolve_video_urls_with_session`,
  `web_music`, cookies via `cookie_jar.rs`) when that fails, which gets
  past YouTube's "not a bot" check. Picture-only formats (`bv`, never
  `bv*`: at 360p that picks the combined itag 18); a combined stream
  is the last resort. A video that won't open sets
  `VideoUi::failed`: the cover shows, the link and the switch stay, and
  picking Video again or replaying the song retries. A failure never
  marks the song as having no video. When yt-dlp looks outdated the
  resolve waits for its update and tries once more (`resolve_video`,
  see `playback.md`).
- **Downloaded videos** play from their file (`open_saved_video`), with
  the clock map saved with them: see `downloads.md`.
