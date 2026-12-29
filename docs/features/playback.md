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
  Its audio is then downloaded too (`preload.rs`, one song ahead, up to
  40 MiB), so Next plays a file instead of opening a connection. Files
  live in `<data>/preload/` while their song is next or playing, then
  are deleted; a crash's leftovers go at the next preload. A failed,
  incomplete or too long one streams as usual. Works offline too.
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
- **yt-dlp updates itself after a failure** (`ytdlp_update.rs`, `update`
  feature; no setting, no UI, log only). A run that fails like an
  outdated yt-dlp (challenge solver, extractor, missing formats; never
  a bot check, a private video or the network) makes `run_if_needed`
  look up the latest official release. A newer one downloads to
  `<data>/ytdlp/`, must match `SHA2-256SUMS` and run `--version` before
  it goes in place. `find_yt_dlp` runs the newer of that copy and the
  installed one, which is never touched; `YUTU_YTDLP_BIN` always wins
  and turns updates off. Rests 6 h after an answer, 10 min after an
  error (per run of the app). Videos wait for it and retry once; songs
  get the new version on their next resolve. Live check:
  `latest_release_installs_live` (ignored, network).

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

## Offline

- `yutu_core::net` holds the one answer. `connection_tick`
  (`connection.rs`) asks the system for a route every 2 s (no packets);
  none means offline at once. With a route, a failed name lookup or
  stream marks it suspect and `probe` opens a connection to YouTube;
  while that fails the app is offline and asks again every 5 s. Behind
  a proxy only the route counts.
- **Nothing is requested while offline**: every HTTP client comes from
  `net::client_builder`, which refuses to look names up
  (`every_http_client_uses_the_shared_builder`), and yt-dlp and the
  lyrics check do not start. Fetchers also check `connection.offline`,
  so nothing is marked failed. `yutu-cast` is exempt (local network).
- A song without a file is held (`hold_offline`): paused at its
  position, no retries, no skipping. Next and the end of a song go to
  the next saved one (`advance_to_saved`).
- Back online (`catch_up`): failure waits are cleared, the page on
  screen loads, and a held song resumes if it was playing under a minute
  ago, else it only gets ready.
- The header shows `wifi-off` right of the search bar (`offline_mark`,
  counted in `header_trail_w`); `ctl state` has `offline`.

## Karaoke (vocals lowered)

Not the word-by-word lyrics clock (`karaoke.rs`, `KaraokeTick`, see
`lyrics.md`): this is the Now Playing menu's Karaoke switch and its
Vocals level (0 to 100%, default 10%, step 5%; the row shows the level
and opens a Vocals page with the slider, like Translate's language), prefs `karaoke` and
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
  with `dlopen` (`ort` `load-dynamic`), and only in the worker process:
  the app never links or maps it.
- **Worker process** (`worker.rs`): the model runs in a child,
  `yutu-mux --karaoke-worker <runtime> <plugin|-> <model> <threads>
  <gpu|cpu> [scnet|lead]` (handled first thing in `main`, before `ctl`), at nice
  10, fed windows over stdin and answering over stdout (little-endian
  binary, see the module doc). It ends when karaoke turns off, after
  60 s with nothing to separate (`IDLE_UNLOAD`), or when its stdin
  closes (the app quit). A window that takes over 60 s means a hung
  driver: a watchdog kills the child and the song stays plain.
  Measured (264 s song): the app side stays about 80 to 100 MB; the
  worker peaks at 240 MB on the GPU and 1.3 GB on the CPU, and all of
  it goes back to the system when the worker exits. The CPU session
  runs without ONNX Runtime's arena and memory pattern (2.2 GB peak
  with them, 7% faster).
- **GPU first**: the WebGPU plugin (Vulkan, Metal or D3D12 through
  Dawn) runs the model when it finds a GPU: about 3.7 s per 11 s
  window (RTF 0.46), almost no CPU and 240 MB of system RAM (VRAM
  about 2 GB while running). Without a GPU, when a run fails, or when
  a window takes over 70% of its own length, a new worker runs on the
  CPU (a quarter of the cores, 2 to 4 threads; RTF 0.27 on 4 threads,
  1.3 GB peak). On a fast desktop the CPU is quicker, but the GPU
  leaves the CPU and RAM free. Graph optimization is off: folding
  SCNet's constants costs gigabytes for no speedup.
- **Device setting**: Settings > Playback "Run karaoke on the CPU"
  (`karaoke_cpu` pref, `ctl karaoke cpu`) skips the GPU (the worker
  does not even load the plugin); changing it reloads the model before
  the next window. When the GPU cannot run the model (no usable GPU,
  the plugin missing, a failed load or run: `gpu_problem`), the Tick
  poll turns the setting on, saves it and shows a `triangle-alert`
  with the reason beside it (`karaoke_gpu_failed` pref); turning the
  setting off retries the GPU and clears the alert. A GPU that is only
  too slow falls back silently for the session.
- **Shift and average**: when there is time, a window runs twice, the
  second pass over the input shifted by half a second (off the STFT
  grid and the window edges), and the two vocals are averaged (the
  second faded in over 4096 samples); each pass's artifacts fall in
  different places, so the average has fewer. Only when both passes
  fit the device's share of playback time (`double_pass`): half of a
  window's 8.25 s step on the GPU, 80% on the CPU (low priority, a few
  cores). On the RX 7900 XT (3.75 s a pass) the GPU runs once; the
  5700X3D's CPU (about 3 s a pass) runs twice.
- **Pacing (GPU load)**: a window keeps the GPU at 100% for its whole
  run (3.75 s here), and the desktop shares that GPU: separating whole
  songs at full speed held it at 100% for minutes and made the whole
  computer stutter. Now separation runs at most 30 s past playback
  (`LEAD_AHEAD`, `Job::claim_ahead`) and covers the first 30 s of the
  next song ahead of time; after a GPU window that was not urgent
  (starting a step or more past playback) the GPU rests as long as it
  worked (`rest`). Measured over 75 s of simulated playback: about
  11 s at 100% while it gets ahead at the song start, then 3.7 s busy
  and about 4.5 s idle in turn (45% on average). The rest of a song is
  separated as it plays, so a song is cached once it has played to
  the end. `YUTU_KARAOKE_REALTIME=<secs>` makes the ignored live test
  play at real time to watch this.
- **Pipeline**: a silent second mpv decodes the whole song to 44.1 kHz
  s16 stereo (`decode.rs`, about a second for four minutes, songs over
  30 minutes refused) into `data_dir/karaoke/work/<pid>-<n>.mix`; the
  separated vocals build up in the matching `.voc` file (both `0600`,
  about 45 MB each for four minutes, deleted with the job; files of a
  run that crashed go at the next start unless that process still
  runs). Nothing of the song is held in RAM. Not the OS temp dir: on
  many Linux systems `/tmp` is RAM. The model sees 11 s windows
  (476 frames of a 4096-point STFT, hop 1024, no window function,
  `1/sqrt(4096)`, centered reflect padding, input normalized by the
  whole song's mean and deviation) every 8.25 s, crossfaded over 1.1 s
  (`dsp.rs`). The iSTFT divides by the real frame overlap (3 at a
  window's first hop, 4 inside). Checked against the reference Python
  pipeline: 71.9 dB SNR on a whole song (`live_model_separates_a_song`,
  ignored).
- **Low end protected**: each separated window's vocals go through a
  zero-phase 100 Hz high-pass (`protect_low_end`, a 2nd-order
  Butterworth run both ways over the window's audio) before they are
  stored, so bass and kick (almost never singing) always play as in
  the original whatever the model made of them.
- **Playback**: mpv plays `yutukaraoke://<job>` (`stream.rs`, a libmpv
  custom stream): a 4-channel float WAV, channels 1-2 the music (mix
  minus vocals), 3-4 the vocals. Reads wait only for the decoder, never
  for the model: where no vocals are separated yet the whole song is in
  channels 1-2, so it plays as it is. Once separation is 3 s ahead of
  the reader (`ENGAGE_MARGIN`) the vocals move to channels 3-4 over
  50 ms (`RAMP_FRAMES`, per reader), and back the same way before an
  unseparated stretch. A seek moves the separation to the new position
  first (`job.rs`). A song in the disk cache waits up to 3 s at its
  start for the cached vocals instead. The `af` stage `@yutukaraoke`
  (`karaoke_filter`, front of the chain) adds the vocals back at the
  slider's gain, turns the remix down by `karaoke_headroom` (a quarter
  of the vocals' reduction: -2.2 dB at 10%, 1 at full vocals) and
  limits what peaks remain to full scale (`alimiter` `level_in`, 1 ms
  lookahead). The music alone peaks above the mix (1.4 on a loud master
  at 10%): without the headroom the limiter acted on a third of 50 ms
  stretches and pumped the drums, with it on 0.2%. At full vocals the
  song passes untouched. A slider change is `af-command yutukaraoke
  volume <g> volume` plus `af-command yutukaraoke level_in <h>
  alimiter` (live, no re-init). Live commands leave the `af` property
  as it was, and mpv rebuilds the stage from it on every load and
  seek: `karaoke_chain` tracks the property's gain, and a load or seek
  whose live gain differs writes it first (the seek hides the swap).
  Without that, Prev restarting a song after karaoke went off played
  it without vocals again. Plain stereo passes the stage unchanged.
- **Toggling never cuts the song**: off stops separating (the worker
  ends) and glides the stage's vocals back to full over about 50 ms;
  the stream keeps playing, and the engine and the stage go with the
  next song. On again during that song glides them back down and
  separation resumes. While off (engine files downloaded), the engine
  idles without a model process (`karaoke_standby`), and a song whose
  vocals are in the cache still plays through it at full vocals: the
  stage at gain 1 passes it untouched, and turning karaoke on is a
  glide there too. Songs never prepared play plain.
  Only turning it on for a song that started plain
  reloads it through the engine at the same position (`loadfile ...
  start=`, keeping pause; the UI resets `heard_audio`), and that song
  plays at once, with the vocals dropping a few seconds later.
- **Waiting**: none for playback. The menu says "Preparing" while the
  song plays as it is and the first windows separate (about 5 s). The
  next queued song is decoded and its first 30 s separated once the
  current one is 30 s ahead, so its vocals are ready at its start. It
  starts once the next song's URL is known: from the prefetch, or
  (`karaoke_poll`, every Tick while a song plays) from a fresh cached
  URL, which gets no prefetch, and when karaoke turns on after the
  prefetch. A prepared song is matched by track id as well as URL
  (`Job::is_for`), so a newer URL for it keeps the work.
- **Cache**: finished vocals go to `data_dir/karaoke/cache/<track
  id>.vox`, valid only for the exact decode (sample count and hash),
  trimmed to 512 MB least recently used first. A song heard again
  plays karaoke immediately, without the model. Coded by `vox.rs`:
  samples rounded to 12 bits (57 dB under the music at 0% vocals,
  about 30 dB below the model's own error, inaudible), then FLAC-style
  lossless coding (per 4096-frame block the cheapest stereo pair of
  left/right/mid/side, a fixed predictor of order 0 to 4 per channel,
  residuals Rice coded in up to 16 runs), streamed block by block.
  13.5 MB for four minutes of dense singing (16-bit raw: 42 MB; the
  old deflate saved nothing on audio), less with instrumental parts.
  Format `YUTUVOX3` (2: low end protected; older files miss and are
  separated again). Opus and other lossy codecs were measured and
  rejected: their noise hides under the voice, which karaoke removes
  (25 dB under the music at 128 kbps, audible).
- **Lead vocal only**: a switch on the Vocals page (`karaoke_lead`
  pref, `ctl karaoke lead [on|off]`, `ctl state` `karaoke.lead`)
  lowers only the lead singer and keeps the backing vocals. SCNet
  cannot tell them apart, so this runs UVR's MDX-Net Karaoke 2
  (`UVR_MDXNET_KARA_2.onnx`, 53 MB, from the UVR model repo at a pinned
  size and SHA-256, downloaded the first time the switch is on, into
  `data_dir/karaoke/kara2-bf32e151/`) instead of SCNet: the worker
  gets `lead` as its sixth argument (`ModelKind`). The model takes the
  raw mix (`wants_raw`, no normalization) as a 5120-point STFT (hop
  1024, periodic Hann, 2048 bins x 256 frames, re/im per channel,
  `mdx.rs`) and returns the music plus the backing vocals; the lead is
  the mix minus 1.065 times that (measured: halves what is left where
  nobody sings). Same windows, shift and average, low-end protection
  and pacing as SCNet. Measured (30 s, RX 7900 XT / 5700X3D): GPU RTF
  0.11, 223 MB worker peak, 34% GPU busy; CPU RTF 0.52 with two passes,
  843 MB. Checked against the reference Python pipeline: -24.7 dB
  error vs one pass, -26.7 dB vs two averaged (the windows' crossfades
  and the shift). Its cache is `cache/lead/` (the 512 MB cap counts
  both folders). Switching mid-song restarts the current and next
  songs' separation (`Job::restart` bumps a generation so a window in
  flight for the old mode is discarded): a cached copy for the new
  mode answers at once, otherwise the vocals play at full for the few
  seconds until the new model is ahead again.
- **Failures** never stop the music: a model failure leaves the song
  playing as it is (the menu says it failed); a decode failure swaps
  the song back to plain playback at the same position on the next
  Tick (`karaoke_check`) and the status says why; a model that cannot
  load leaves later songs plain too. A failed download shows in the
  menu; toggling off and on retries. mpv-only like the EQ: rodio and
  casting keep the choice and say so.
- **Tests**: unit tests for the framing, windows, WAV header, reader,
  cache, worker protocol and engine (fake models, the model ending
  when karaoke turns off); `karaoke_stream_remixes_the_vocals_live` (ignored,
  libmpv: the stream, the stage, the live level, off without a
  reload); `live_model_separates_a_song` (ignored, real model; with
  `YUTU_KARAOKE_WORKER_EXE` set to a built `yutu-mux`, through the
  worker); `live_karaoke_files_download_and_verify` (ignored,
  network).

## MPRIS

- **MPRIS**: `PlayerCommand` inbox drained on Tick (≤0.5s lag) +
  1Hz `PropertiesChanged` watch loop with `Rate`. Must support
  play/pause/next/prev/seek/volume/shuffle/loop and track the timeline.
