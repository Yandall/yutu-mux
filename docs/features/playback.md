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
`ctl karaoke vocals <0..1>`.

- **How**: mpv `af` stage `@yutukaraoke` (`yutu_player::karaoke_filter`)
  at the front of the chain (before the EQ, so leveling makes up the
  lost loudness, and the analyzer sees what is heard). A Linkwitz-Riley
  `acrossover` at 150 Hz and 8 kHz splits the sound, `stereotools`
  lowers the mid (L+R) signal of the middle band to `mlev` (floor 1/64,
  -36 dB: the filter's own minimum; never print it rounded below, mpv
  then drops the audio), `amix` sums the bands back. At 100% the bands
  sum to the original. Lead vocals are mixed to the center, so they
  drop; bass and kick (below), cymbals (above) and anything panned off
  center stay.
- **Live**: a level change while karaoke is on is an `af-command
  yutukaraoke mlev <v> stereotools` (no chain re-init, no glitch);
  only turning it on or off pushes the whole `af`. Checked by
  `karaoke_lowers_the_center_voice_live` (ignored, libmpv: a centered
  1 kHz voice drops over 20 dB, a centered 100 Hz bass stays, the live
  raise brings the voice back).
- **Limits** (judgment calls, not bugs): centered instruments in the
  vocal band (snare, a centered keyboard) drop with the voice; stereo
  reverb and wide backing vocals stay; hard-panned parts in the band
  lose 6 dB and leak, phase-inverted, to the other side; mono songs
  lose the whole vocal band. mpv-only like the EQ: rodio and casting
  keep the choice and say so.
- **Why not ML separation** (researched 2026-12): models such as
  HT-Demucs, MDX-Net and Mel/BS-RoFormer separate vocals far better,
  but none runs inside mpv's filter graph (FFmpeg has no separation
  filter). They would need ONNX Runtime in the app, a 50 to 300 MB
  model download, stems computed ahead of the playhead and played as
  a second track mixed in lavfi, at seconds of CPU per song. Causal
  low-latency models (HS-TasNet, Band-SCNet) give up quality and ship
  no ready weights. FFmpeg's `surround` and `dialoguenhance` were
  measured too: neither takes the center out of the left and right
  channels, so lowering their center barely changes the vocal. The
  stem path stays the upgrade if the DSP cut is not enough.

## MPRIS

- **MPRIS**: `PlayerCommand` inbox drained on Tick (≤0.5s lag) +
  1Hz `PropertiesChanged` watch loop with `Rate`. Must support
  play/pause/next/prev/seek/volume/shuffle/loop and track the timeline.
