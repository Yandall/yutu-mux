# Playback

Audio backends, volume, stream resolver, queue contracts and MPRIS. Read before changing this area.

## Decisions

- Playback: **mpv default** (progressive URL streaming, real seek/position,
  EQ via `af` chain), **rodio fallback** (full fetch path, memory-only).
  `AudioOut` shields the UI from backend choice. EQ is honestly mpv-only;
  rodio must say so in the UI, never fake it. EQ bands are 1-octave-wide
  (`t=o:w=1`): Hertz widths are inaudible 1 Hz slivers on music.
  Volume: `AppState.volume` is always the slider position. Off, mpv's
  own cubic `volume` curve (rodio: linear). Logarithmic volume
  (`log_volume` pref, `ctl log-volume`, `yutu_player::volume_curve`):
  60 dB window, 6 dB per tenth, linear fade to 0 in the bottom 10%,
  cube-rooted for mpv; speakers keep their own curve.
- Resolver: **direct visionOS `player` request first**
  (`yutu_core::direct_player`, ~0.3s, one cached `visitorData` token),
  **yt-dlp sidecar fallback** (`--get-url --quiet --no-warnings`, ~2.5s,
  AAC preferred), both AAC first. Raw rustypipe path removed. The
  direct path is anonymous and plain-URL only; any failure falls to
  yt-dlp, and client-level ones (bot check after a fresh token,
  ciphered URLs, a stream refused past 1 MiB by the late-byte probe,
  mpv never opening a stream, its 7s budget) rest it for 10 min.
  Live check: `direct_resolve_plays_past_one_mib_live` (ignored,
  network). Signed-in sessions owed a Premium attempt go first through
  `yutu_core::premium_player`: signed-in `WEB_REMIX` `player` POST
  (`signatureTimestamp` from the player script), itag 141, `n`/sig
  solved by the bundled yt-dlp EJS solver (`assets/ejs/`, pinned by
  hash, update per its README) in Deno or Node 20+ with no permissions
  (never pass cookies or `--allow-*` to the runtime). Player
  preprocessed once per version (`<data>/player/`, warmed at boot).
  ATV song without 141 on a never-Premium session = not Premium
  (shared 30 min backoff via `ytdlp::record_premium`); engine failures
  rest it 10 min and fall to yt-dlp's signed-in run below. Live check:
  `premium_resolves_itag_141_natively_live` (ignored).
  Next-song prefetch fires 5s into a song (`PREFETCH_AFTER_SECS`).
  Signed-in cookie sessions try `web_music` first for Premium 256 kbps
  AAC (itag 141), player JS variant `tv` pinned first then yt-dlp's
  default (`PREMIUM_JS_VARIANTS`: the challenge solver can break on one
  variant), falling back to the anonymous path (30 min backoff, never
  for a per-video `NotFound`). Live check: `premium_session_resolves_
  itag_141_live` (ignored, `YUTU_TEST_COOKIE_FILE` of a Premium account).
  Cookies reach yt-dlp only via `cookie_jar.rs` (private 0700 dir,
  0600 file, `.youtube.com` rows, removed after the run): never argv/env.
  Windows: sidecars run with a `PATH` whose entries are resolved to
  their real folders (`ytdlp::sidecar_path`, unresolvable ones
  dropped): yt-dlp dies with `WinError 448` on any entry crossing an
  untrusted junction (Scoop's `apps\<app>\current`).

## Contracts

- **Same-song no-op**: `PlayNow`/`QueueJump` targeting the live track does
  nothing: never restarts audio. Guard in the `Message` handler, not the
  backend. Covered by `replaying_the_live_song_is_a_noop`.
- **Click-to-play replaces the queue + autoplay tail**; **add-to-queue is
  append-only** and never hijacks playback; **new loads cut the old song
  instantly** (`audio.stop()` before resolving, for feedback).
- **Shuffle = physical reorder**: snapshot original order on enable,
  Fisher-Yates shuffle, restore snapshot on disable. Shuffle always
  starts off at launch (saved order kept as-is). Advance walks with no
  repeats to a real end, then autoplay. Repeat All/One loops the manual
  queue and starves autoplay by design.
- **Queue vs Autoplay split**: manual queue and radio/autoplay tail are
  separate lists. Clear sits with the manual list. Bulk queue adds absorb
  matching autoplay ids (dedup). The queue panel's Autoplay switch
  (`autoplay.rs`, `autoplay` pref, on by default, `ctl autoplay`):
  on, `autoplay_sync` (after every update) fills an empty tail with
  the mix of the queue's last song, whatever the source, once per
  seed (`autoplay_for`), so the tail refills as its last song plays;
  off empties the tail and fetches nothing. Songs move between the
  lists: autoplay to queue by drag, Add to queue or Play next; queue
  to autoplay by drag or Move to autoplay (`ctl to-autoplay`, top of
  the list), never the song playing and only with the switch on.
- **Seek anti-flicker**: 1.2s manual position clock after a seek
  (`seek_hold_until`); a seek that lands **while paused** freezes the
  manual clock until resume (`paused_seek` flag). New loads clear both.
- **Prev restarts past 3s**: past `PREV_RESTART_SECS` the back button
  seeks to 00:00 (no reload); inside it the previous song plays. At
  the head with no previous song, restart in place instead of
  reloading. Bar, `p` key, and widget share `prev_task`.
- **Seek drag**: the bar previews while held (display only, Pointer
  cursor); backend seek + both advance paths wait for release. First
  preview pauses, release resumes only then. New loads, Stop, and a
  10s-motionless watchdog clear the drag; all position intents become
  preview while held.
- **EOF-idle advance**: at end-of-file the backend goes idle (raw 0/0)
  while metadata duration survives, so the threshold path can miss;
  a silent backend after heard playback (`heard_audio`, any nonzero
  raw position) advances like the threshold path. The `idle-active`
  property is the second witness (the duration property can outlive
  the file, so 0/0 alone can miss). New loads and both
  Stops clear `heard_audio`; paused/loading/never-heard never qualify.

## Karaoke (vocals lowered)

Not the word-by-word lyrics clock (`karaoke.rs`, `KaraokeTick`, see
`lyrics.md`): this is the Now Playing menu's Karaoke switch and its
Vocals level (0 to 100%, default 10%, step 5%), prefs `karaoke` and
`karaoke_vocals` (percent), `ctl karaoke [on|off]` and
`ctl karaoke vocals <0..1>`; `ctl state` reports
`karaoke.state` (`off`, `on`, `downloading`, `preparing`, `playing`,
`failed`). UI glue: `karaoke_mode.rs`; engine:
`yutu_player::karaoke`; downloads: `yutu_core::karaoke_assets`.

- **Separation**: SCNet (Tong et al. 2024, int8 ONNX export by
  audiojs, MIT weights, 13 MB) on ONNX Runtime. It splits a song into
  drums, bass, other and vocals; only the vocals are kept. Chosen over
  HT-Demucs, MDX-Net (Kim Vocal 2) and SCNet-large after measuring all
  of them (2026-12, Ryzen 7 5700X3D + RX 7900 XT): best quality per
  CPU second, 175 MB loaded, the only one that runs live on 2 CPU
  threads. Better than the DSP center cut it replaced, which also took
  out the centered music (snare, keys).
- **Engine files** (first enable, about 48 MB on Linux x86_64): the
  ONNX Runtime 1.32.0 library and the WebGPU plugin 0.6.0 from
  Microsoft's PyPI wheels, the model from its Hugging Face repo at a
  pinned commit. Every file has a pinned size and SHA-256, unpacks into
  `data_dir/karaoke/<name-version>/` and only counts once its `.done`
  marker is written; older version folders are deleted. Platforms:
  Linux x86_64/aarch64, macOS arm64, Windows x64; elsewhere (Intel
  Macs) the switch says karaoke is unavailable. The runtime is loaded
  with `dlopen` (`ort` `load-dynamic`) only when karaoke starts: the
  app never links it. ONNX Runtime allows one environment per process,
  so the library stays loaded after that; the model session (the real
  memory) is dropped when karaoke turns off.
- **GPU first**: the WebGPU plugin (Vulkan, Metal or D3D12 through
  Dawn) runs the model when it finds a GPU: about 3.7 s per 11 s
  window, almost no CPU and 350 MB of system RAM (VRAM about 2 GB
  while running). Without a GPU, when a run fails, or when a window
  takes over 70% of its own length, it switches to the CPU (a quarter
  of the cores, 2 to 4 threads; about 3.4 s per window on 2 threads,
  1.3 GB peak). Graph optimization is off: folding SCNet's constants
  costs gigabytes for no speedup.
- **Pipeline**: a silent second mpv decodes the whole song to 44.1 kHz
  s16 stereo (`decode.rs`, about a second for four minutes, temp file
  `0600`, songs over 30 minutes refused). The model sees 11 s windows
  (476 frames of a 4096-point STFT, hop 1024, no window function,
  `1/sqrt(4096)`, centered reflect padding, input normalized by the
  whole song's mean and deviation) every 8.25 s, crossfaded over 1.1 s
  (`dsp.rs`). The iSTFT divides by the real frame overlap (3 at a
  window's first hop, 4 inside). Checked against the reference Python
  pipeline: 71.9 dB SNR on a whole song (`live_model_separates_a_song`,
  ignored).
- **Playback**: mpv plays `yutukaraoke://<job>` (`stream.rs`, a libmpv
  custom stream): a 4-channel float WAV, channels 1-2 the music (mix
  minus vocals), 3-4 the vocals. Reads block until their samples are
  separated (every covering window done), so mpv waits like a slow
  stream; a seek moves the separation to the new position first
  (`job.rs`). The `af` stage `@yutukaraoke` (`karaoke_filter`, front
  of the chain) adds the vocals back at the slider's gain and limits
  peaks to 0.97 (`alimiter`, 1 ms lookahead): the music alone peaks
  above the mix. A slider change is an `af-command yutukaraoke volume
  <g> volume` (live, no re-init). Plain stereo passes the stage
  unchanged, so the stage stays while karaoke is on.
- **Toggling mid-song** reloads the song at the same position, through
  the engine or plain (`loadfile ... start=`), keeping pause; the UI
  resets `heard_audio` so the EOF net waits for the new audio.
- **Waiting**: the first window of a new song takes about 5 s (decode
  plus one model run); the menu says "Preparing" while playback waits.
  The next queued song is decoded and separated once the current one
  is done (it starts when its URL is prefetched), so it starts at once.
- **Cache**: finished vocals go to `data_dir/karaoke/cache/<track
  id>.vox` (deflate, 20 to 40 MB a song), valid only for the exact
  decode (sample count and hash), trimmed to 512 MB least recently
  used first. A song heard again plays karaoke immediately.
- **Failures** never stop the music: a decode or model failure swaps
  the song back to plain playback at the same position on the next
  Tick (`karaoke_check`) and the status says why; a model that cannot
  load leaves later songs plain too. A failed download shows in the
  menu; toggling off and on retries. mpv-only like the EQ: rodio and
  casting keep the choice and say so.
- **Tests**: unit tests for the framing, windows, WAV header, reader,
  cache and engine (fake models); `karaoke_stream_remixes_the_vocals_live`
  (ignored, libmpv: the stream, the stage, the live level and the
  reload); `live_karaoke_files_download_and_verify` (ignored, network).

## MPRIS

- **MPRIS**: `PlayerCommand` inbox drained on Tick (≤0.5s lag) +
  1Hz `PropertiesChanged` watch loop with `Rate`. Must support
  play/pause/next/prev/seek/volume/shuffle/loop and track the timeline.
