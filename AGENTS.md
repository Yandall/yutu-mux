# AGENTS.md: yutu-mux contributor guide

> Native Rust YouTube Music desktop app. Iced UI (no webview/Tauri).
> Linux + macOS. Free-tier (no Premium assumptions). Open source (MIT).
> This file is the source of truth for future agents. Follow it.

## 1. What this is

- Workspace `yutu-mux`, binary `yutu-mux` (`src/main.rs`).
- Crates (`Cargo.toml` `[workspace] members`):
  - `crates/yutu-core`: models, `MusicBackend` trait, Innertube client,
    auth, SQLite cache/history/likes/playlists, yt-dlp resolver, lyrics,
    scrobble submit, discovery mixes.
  - `crates/yutu-player`: `Queue` state machine, `AudioBackend` trait,
    rodio backend, mpv backend (`mpv` feature), disk cache, EQ, controller.
  - `crates/yutu-ui`: Iced app shell. Thin views only; all logic lives in
    `yutu-core` / `yutu-player`. Iced 0.14 with `tokio`, `image`, `svg`
    features.
  - `crates/yutu-desktop`: MPRIS2 D-Bus service, tray model, macOS notes.
  - `crates/yutu-cast`: cast to network speakers: discovery (mDNS +
    SSDP), Google Cast (CASTV2) and DLNA/UPnP sessions, local relay.
  - `src/login/`: `yutu-mux-login`, the Sign in with Google window
    (wry + tao on the system webview). The root package's second
    `[[bin]]`, shipped beside `yutu-mux`; uses no workspace crate.
  - `packaging/install.sh`: Linux/macOS per-user installer; dependency
    setup plus prebuilt tarball/dmg download only, never compiles,
    desktop launcher or macOS app bundle.
  - `packaging/uninstall.sh`: removes installed app files, keeps user data.
  - `packaging/macos/build-app.sh`: macOS `.app` bundle builder used by
    the installer; optional self-contained distribution packaging.
  - `src/main.rs`: wires MPRIS `serve` + `watch_and_signal` loop, then
    runs `yutu_ui::run`.
- Dependency rule (hard): `yutu-ui -> yutu-player -> yutu-core`.
  `yutu-desktop` and `yutu-cast` depend only on `yutu-core`
  (`yutu-ui` uses `yutu-cast` behind the default `cast` feature).
  Only `yutu-mux-login` may use wry/tao (sign-in window, hidden lyrics
  check): the app binary spawns it and
  must never link a web engine (`tests/link_check.rs`). No cycles.
  UI never touches HTTP or audio directly: it goes through traits/tasks.

## 2. Locked product decisions (do not relitigate)

- UI is **Iced**, pure Rust. Rejected: Tauri/webview, Electron wrappers
  (e.g. pear-desktop), fastframe (egui-only, Iced-incompatible).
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
- Lyrics: **LRCLIB** (free, no credentials), **Better Lyrics** and
  YouTube Music, all fetched at song start; no default provider: the
  richest answer shows (`LyricsResult::richness`: words, then the
  provider's romanization, then line timing, then plain; ties
  `LYRICS_AUTO_ORDER`), a poorer one waits `LYRICS_AUTO_WAIT` for
  providers in flight, the `< >` stepper pins one per track
  (`lyrics_manual`). Better Lyrics' full API (`better_lyrics_api.rs`:
  golyrics/BiniLyrics TTML, QQ QRC, KuGou, LRCLIB in one SSE answer, richest kept) needs a
  24 h session from Cloudflare Turnstile on the API's own `/challenge`
  page, which `yutu-mux-login --lyrics-check` loads in a window that is
  never shown, like the extension's zero-size frame (always on, no
  switch). The real page runs
  as itself: never fake, solve, spoof or disguise the check (no UA or
  stealth tricks, no solver services, no proxies); when it wants a
  person the open Unison catalog (`better_lyrics.rs`, by video id, no
  token) answers and the check rests (`check_backoff`). Never show a
  window or prompt for it. Session file `<data>/better-lyrics-session`
  (`0600`), renewed an hour early, dropped on 401/403. Spicy Lyrics
  answers are ignored (30-day storage terms). Translations: the TTML's
  own `<translations>` (`LyricLine::translations`, by language), then
  Unison's `POST /translate`, Google only for what it leaves (see Lyrics
  translation). Never Google's extension-only endpoints (`clients5`,
  `dict-chrome-ex`): that is posing as another client. TTML word spans and QRC syllables become
  `LyricLine::words`, transliterations `romanized`. No
  Genius/Musixmatch for MVP.
- No mock data in the app. Real search, real click-to-play, real queue.
  `MockBackend` exists only for tests.
- Zero emoji in the app. **Lucide SVG icons only** (ISC, pinned 0.469.0,
  verbatim files in `crates/yutu-ui/assets/icons/`, see its README).
  Icon rule: hollow outline for **inactive** states, **filled** version
  for **active** states (e.g. heart vs heart-filled for liked); with no
  active/inactive distinction, prefer the filled version.
- Row click rule (app-wide UI pattern, no exceptions for new lists):
  song rows play on **art click** (hover play overlay via
  `art_play_button`) **and title click** (`row_button` with
  `Message::PlayNow`), with **no separate play button** and no other
  inline action buttons than the like heart and a `⋮` menu button,
  both shown on hover only (a liked heart stays: `song_actions`,
  `coll_more`); every action lives in the right-click context menu,
  which the `⋮` opens. Cards behave the same (the whole card is the
  press target). Page headers (artist, album, playlist) end in one
  `header_menu_button` (vertical `⋮` in a `PILL_H` outlined circle).
  Exception: album page rows (`album_track_row`) carry no art and no
  artist (the header owns both); the track number turns into the
  hover play button in place of the art. Album cards right-click
  into the album menu (`OpenAlbumMenu`) wherever they render.
- Artist pictures are circles everywhere (cards, rows, headers,
  menus, search popup), like YouTube Music: render them with
  `artist_art` (or `art_or_artist` in shared helpers), never
  `art_thumb`. Albums, playlists and songs stay square. Exception:
  the artist page header is a full-width banner (`artist_banner`,
  `artist_banner_url`: the page's wide header image, a placeholder
  while the page loads (never the photo first: it would swap), the
  photo only without one), cropped toward the top like YouTube Music
  (`banner_crop`, source size from the URL), name over a bottom fade,
  actions below it.
- Never write em dashes (neither in the UI nor in code comments/docs):
  use a hyphen, comma, colon, or the `·` separator instead.
- Helper text under settings and controls stays very short (one
  clause) and appears only when something truly needs explaining: a
  self-explanatory switch gets none. Sources, privacy notes, edge cases
  and gotchas belong in the docs, never in the UI.
- Search-only UX: no video-ID paste field. The one paste field is the
  New playlist dialog's playlist-link import (playlists only).
- Theme: the default (built-in Dark) keeps the vivid red accent
  `#FF0033` (hover `#FF3366`), dark Spotify-style surfaces and rounded
  inputs/surfaces. Themes (`docs/THEMES.md`) change colors plus a
  fixed set of style options (shapes, font, background, icons, layout,
  player bar controls), never behavior: views read semantic tokens via
  `tk()` (`theme.rs`), never literal colors
  (`views_use_theme_tokens_not_raw_colors` enforces it), and radii
  through `tk().shape` / `card_r` / `button_r`. Glyphs on
  the accent use `on_accent` (kept readable, never assume white);
  content over cover art uses `ART_FG` (always white).
- Auth: cookie sessions only (the OAuth device-flow backend stays for
  legacy saved sessions only). **Sign in with Google** is the main
  login path: the `yutu-mux-login` helper opens Google's page in the
  system webview (incognito), and once music.youtube.com has a
  `SAPISID` it prints `cookie <header>` (else `cancelled` /
  `failed <why>`) on stdout, the only channel the session travels on
  (never argv/env/file; helper stderr dropped). The app finds it beside
  its own exe (then absolute `PATH`), never links a web engine itself
  (the UI stays pure Iced) and, without it, says the window is not
  installed. No cookie-file import in the UI (every package ships the
  helper; the Flatpak uses the GNOME runtime for WebKitGTK); core's
  `CookieAuth::from_file` stays for tests (`YUTU_TEST_COOKIE_FILE`).
  The session stays fresh like a browser tab's
  (`yutu_core::cookie_refresh`): `RotateCookies` every 10 min plus the
  connect page's `Set-Cookie` (youtube.com-wide only, no deletions,
  tagged by `SAPISID`), saved back to the keychain; it starts only
  once this run read the keychain (`session_unlocked`, no prompts) and
  a 401 signs out with a failure line (`session_gen` drops stale
  answers). Never paste cookie contents; secrets only via env
  vars at test time. Signed-in cookie rows carry no import button:
  Sync now (Sync section) is the one refresh.

## 3. Behavioral contracts (regressions live here)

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
  off empties the tail and fetches nothing.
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
- **Lyrics `line_at`** = index of last line with `start_ms <= position`
  (binary search). Empty-text stanza markers share the next line's
  timestamp and must never steal the highlight (test asserts this).
- **LRC blank lines survive parsing** as stanza separators (empty-text
  markers), rendered as vertical gaps.
- **Status text**: full last-action log only with the `debug-panel`
  feature (e.g. `cargo run --features debug-panel`); without the flag
  only failures surface (human labels, never provider internals), in
  dev builds just like release. In-app error panel, cache census, and
  FPS meter are flag-only UI too (stderr/log file always).
- **Layout modes** (`layout_mode`, window width): Narrow < 800 <
  Medium < 1100 <= Normal < 1600 <= Wide. Narrow: no rails, library
  and queue are drawers (header menu/queue buttons, scrim, Esc and
  navigation close them), Settings lives in the library drawer.
  Medium: both panels are rails that hover-expand **over** the
  content (pins ignored, restored when wide again). Normal/Wide push
  the content like before. All center geometry goes through
  `center_width()` / `content_width()`: never re-derive it from
  `sidebar_w` / `right_w`. Minimum window 360 x 480.
  Content follows `content_width()`: rows drop the heart < 480,
  headers stack < 560, quick picks single column < 600, Now Playing
  two-column once art + lyrics fit (`NP_TWO_COL_MIN_CONTENT`, body
  height `NP_TWO_COL_MIN_BODY_H`) (hero and provider stepper fixed, only
  the lyrics scroll; grows with `np_scale`), Wide caps the body at 1400. Row
  titles ellipsize to a per-frame char budget (`row_title_chars`).
  Player bar: title and artist one line each, cut to the measured room
  (`fit_lines`, never wrapped); the right group never shrinks below its
  buttons; volume is one button whose vertical slider card floats
  above it (`volume_popup.rs`: hover/press opens, a click mutes /
  unmutes, leaving or Esc closes, never mid-drag). Snapshot widths
  cover every bar mode.
- **Now Playing fullscreen** (`np_fullscreen`, `ToggleNpFullscreen`,
  header top-right button, `f` / F11, `ctl fullscreen`): one layout
  tree at every step (never a separate fullscreen view: a swap resets
  the lyrics scroll). `np_fs_anim` glides 0..1 and `np_chrome()` slides
  panels, header and player bar off their window edges through
  `reveal` (`reveal.rs`) while geometry (`center_width`, `np_body_h`,
  `content_cap`) follows it. The window goes fullscreen at once on
  entry; on exit the chrome slides back first, then `sync_np_window`
  restores the window. The hover player bar (`np_fs_bar`) slides up
  from the bottom edge. Esc leaves fullscreen before closing the
  drawer; anything that closes the drawer leaves fullscreen.
  Fullscreen (this or the music video's) while playing keeps the
  screen on (`sleep_guard::set_fullscreen`, after every update; the
  guard thread adds a display hold to the sleep hold, same grace).
- **History follows YouTube** (`yutu_core::server_history`,
  `history_rows`): signed in, the History page shows the account's
  YouTube Music history (`FEmusic_history`, raw signed-in POST with
  the local `utcOffsetMinutes` + `timeZone` (`ClientClock`: without
  them YouTube buckets "Today" in its own zone), tolerant rows, one
  row per song), re-read on Tick every `SERVER_HISTORY_REFRESH_SECS`
  while the page is open (Sync now forces it), tied to `session_gen`.
  This app's plays since the fetch sit on top (deduped); days bucket
  on the local clock (`history_section_local`). Signed in before the
  first answer: a skeleton (`history_server_pending`), never the local
  log swapped out later; signed out or that fetch failed: the local
  log as before. The local log is kept.
- **Link import prefers songs**: every music video row (OMV/UGC) of an
  imported playlist is swapped for its song version via one filtered
  song search (`song_match::best_song_match`, `SWAP_MIN_SCORE`); live,
  remix, cover etc. never replace a plain video, weak matches keep the
  video. The server create sends the resolved ids (batched), never a
  `sourcePlaylistId` copy (that would bring the videos back).
- **Search page** (`search.rs` `all_plan`, `views_search.rs`): chips
  are YouTube Music's own for the query (`SearchAll.chips`, kind read
  from each chip's `params`, server order, only kinds the app lists;
  fixed row on old caches). All tab: top result beside its songs
  (`SearchAll.top_tracks`, the card's own rows, topped up with song
  rows) from `SEARCH_SPLIT_MIN`, stacked below it; then one section per
  kind in the order the server ranked each kind's best hit, each with
  Show all. View and art slots (`search_all_art_slots`) read the same
  plan: change one, change both. The page glows with the top result.
  The answer for the query on screen shows whole (never narrowed);
  clearing the box keeps the last results until the next search.
- **Search history** (`yutu_core::raw_suggest`): suggestions are a raw
  `get_search_suggestions` as the session; history rows carry their
  `feedback` token, and the trash button sends it (account-side, never
  local-only). The empty box opens recent searches on focus gained or
  when the query is cleared while typing (signed in only); removed
  texts stay hidden this run (`history_removed`) until a failure.
- **Foreign playlist imports** (`playlist_sources.rs`): one link field
  routes by host (`detect_source`). Deezer uses its public API; Spotify
  (embed page, max 100 rows) and Apple Music (page JSON) read only the
  anonymous public page on a user-pasted link: no login, no token
  extraction, no cookies, no background fetches. CSV/text exports are
  the documented fallback when a page format breaks. Rows match via
  `song_match::resolve_foreign` (songs first, video fallback); misses
  and capped reads show in the dialog summary (release status lines
  hide info).
- **Mini player** (`mini_player.rs`, design "Pill · Glow"): the app is
  an `iced::daemon`; the main window opens at boot and closing it
  quits (`Message::WindowClosed`). The mini player is a second
  frameless, transparent, always-on-top window that stands in for
  the main one: opening it **closes** the main window
  (`close_main_for_mini`, `main_closed`; never minimize or hide:
  Wayland can do neither), all app state stays. Open
  (`restore_from_mini`) closes the mini and reopens the main window
  (same size, maximized state, position where clients may place
  windows); the mini's Close (`close_mini_behind`, also a mini
  closed from outside) reopens it unfocused (macOS yields
  activation first), so the app is never windowless (a Dock click
  could not bring it back). `ShowMainWindow` shows it too: a second launch
  (`yutu_core::activation`, always-on Unix socket keyed by data
  dir, the new process exits), MPRIS `Raise`, `ctl show`. Window
  events are filtered to `main_window` (`event_window`: none while
  it is closed), so the mini window never moves the app's cursor,
  layout mode or drag arming. Views/titles/themes go
  through `view_for` / `title_for` / `theme_for`; `view()` stays the
  main window. Lyrics toggle resizes downward, kept in `mini_lyrics`.
  The progress ring seeks (press/drag on the ring band, `ring_hit`;
  the art inside still drags the window) via `SeekPreview`/`SeekRelease`.
  Own app id `yutu-mux-mini` (README has the Hyprland rule). Every
  open centers it on the main window (`mini_open_position` on
  X11/macOS/Windows, `hyprctl` under Hyprland before the main window
  closes; never a saved spot), top edge re-pinned after a lyrics
  resize since Hyprland keeps centers. Close is instant (no
  `hyprctl` read first) and the closing window draws nothing
  (`mini_closing`), never the main view.
  Hyprland dispatchers address windows by `address:`, never `pid:`
  (two windows). Platform workarounds are gated on `MiniPlatform`
  (detected at open: Hyprland, Wayland, X11, MacOs, Windows), never
  applied everywhere; macOS/Windows get their own fixes when needed,
  and tests set the platform explicitly. Wayland only: the move grab's
  leave (within `MINI_GRAB_LEAVE_MS` of a drag) is ignored and resizes
  re-pin the size hints. macOS only: the Metal layers are pinned to
  top-left gravity (no stretched frame on resize). Windows only: the
  window is opaque (iced's DX12 surface cannot be transparent), sized
  to the capsule, DWM-rounded; Open/Close replace the title on hover. Synced ticker (`ticker_lines`): no verse is
  ever cut. Each is broken once at the size it takes as the current
  line (`ticker_verse`, steps down `MINI_TICKER_SIZES` when long, by
  the verse alone) and keeps those lines current or not: no word
  hops lines. Neighbors (±1, ±2) always show; rows fade toward the
  ticker edges (`wheel_rows`, `MINI_EDGE_FADE`), never the current
  verse, so long verses still show what is before and after them.
  It renders as a wheel (`wheel_layout`, current line on the center
  band) and glides 450ms between lines (`TickerGlide`, `wheel_frame`).
  `update` calls `verse_sync` after every message (the position
  changes in many handlers); far seeks, new songs and disabled
  animations jump instead of gliding.
- **Lyrics romaji** (`yutu_core::romaji`, `yutu-ui/src/romaji.rs`,
  `romaji` feature, default on): one switch (`lyrics_romaji` pref,
  `Message::SetLyricsRomaji`: Settings with an info tooltip saying it
  is automatic, stepper quick toggle shown only for Japanese lyrics,
  `ctl lyrics romaji`). Dictionary: UniDic (lindera 7 prebuilt zip,
  pinned SHA-256, ~46 MB, ~190 MB unpacked into `<data>/romaji/`),
  never embedded; bump `BUILT_DIR` when the download changes (setup
  deletes other folders). UniDic over IPADIC on purpose: it knows the
  archaic/poetic words lyrics use. Joining rules follow lyric sites
  (Genius): を "wo", て-auxiliaries apart ("toozakatte yuku"), な
  joins adjectival nouns; ー spelled from the lemma reading
  (`spell_long_vowels`). Artist-chosen readings (運命 "sadame") are
  out of reach by design. Romaji is computed when lyrics land, never
  in `view`, by a job that opens the dictionary, romanizes the queued
  lines and drops it (never kept loaded: ~115 MB mapped). Songs need kana to count as Japanese; lines without
  Japanese get no romaji. A provider's own romanization
  (`LyricLine::romanized`, any language, no dictionary) wins for its
  line under the same switch, and also shows the stepper toggle
  (`lyrics_shown_romanizable`). Every lyrics view shows it (page, drawer,
  mini ticker); `lyric_row_h` and the ticker fit
  (`ticker_slot_height`) count the romaji line.
- **Lyrics translation** (`yutu_core::lyrics_translate`,
  `yutu-ui/src/lyrics_translate.rs`, `lyrics` feature): one switch
  (`lyrics_translate` pref, off by default: Settings, the Now Playing
  `⋮` menu, `ctl lyrics translate`). Language: the menu's pick for
  this run (`lang_override`, its own list page, `ctl lyrics
  translate-lang`), else the Settings default (`lyrics_translate_lang`,
  empty = the app language via `target_for_ui_language`). The menu
  keeps it to one row (`translate_menu_row`: label, warning icon when
  the last job failed with the reason in its tooltip, language button,
  switch); `np_menu_width` measures it. Sources in order: the
  lyrics' own translation (`own_translations`, Better Lyrics TTML), the
  saved ones (`lyric_translations`), Unison's translate service (JSON
  lines + target, one POST per batch, `needsTranslation` honored), then
  Google Translate's free anonymous `gtx` endpoint only for Unison's
  leftovers or when Unison fails (lines joined by newlines, a
  misaligned answer split in halves until the parts line up, never one
  request per line: Google rate limits); only the lyric text and target
  go out. Answers are saved (`Translated::complete` false: only the
  translated lines). One job at a time, only for the lyrics on
  screen, started after every update (`translate_job_task`), never in
  `view`; a failure (`TranslateError`: network, refused, unreadable)
  rests those lyrics `TRANSLATE_RETRY_SECS`, or until the switch or
  language changes. Lines already in the target language get none.
  The note under a verse is romaji then translation (`lyric_note`, one
  `\n` between, `note_breaks` breaks each part alone,
  `note_sung_levels` keeps the translation lit), so every lyrics view
  and row height counts it. The dropdown forwards its menu's own
  overlays (tooltips in menus show).
- **Lyrics caches on disk** (`yutu_core::lyric_cache`, tables in the
  library db): found lyrics per (track, provider) for
  `LYRICS_CACHE_TTL_SECS` (read in `start_lyrics_fetch` before any
  request, saved on `LyricsReady`; misses never kept), translations
  per (language, line) with `NULL` = needs none, generated romaji per
  (`ROMAJI_CACHE_VERSION`, line) with its word ranges, read before the
  dictionary loads (bump the version with the dictionary or the
  joining rules). `prune_lyric_caches` once per launch (TTL, other
  romaji versions, row cap).
- **Word-by-word lyrics** (`karaoke.rs`): lines with `words` (their
  texts joined always spell the line) sweep only on the current verse:
  a soft edge `KARAOKE_EDGE_CHARS` wide fills the sung word like a
  loading bar (`LyricLine::sung_levels`: a word starts fully dim, every
  letter takes at least `KARAOKE_MIN_FADE_MS` to light so fast words
  never flash), glyphs eased between the verse color and
  `KARAOKE_REST_ALPHA`, equal shades sharing a span, mapped onto the
  pre-broken verse (`karaoke_runs`, never re-wrap). A `KaraokeTick` at
  the animation rate refreshes the position only while word lyrics are
  on screen and playing (`karaoke_running`) and only in the
  free-running clock state (drag, load, queued seek, seek hold and
  pause keep their own clocks). Line-timed providers look as before.
  The current verse's romaji sweeps too (`romaji_sung_levels`): a
  provider's timed transliteration on its own clock
  (`LyricLine::romanized_words`), generated romaji following the
  verse's fill word by word (`RomajiWord` char ranges from the
  analyzer, `follow_levels`, sampled inside each word only). Each map
  entry knows its source (`RomajiLine`, `RomajiSource`); `debug-panel`
  builds tag romaji lines `[API]` / `[auto]`.
- **Home feed** (`yutu_core::raw_home`, `yutu-ui/src/home_feed.rs`):
  Home is YouTube Music's own `FEmusic_home` (raw browse as the
  session), shelves in server order, mood chips reload it with their
  params. Continuations need the first page's `visitorData` in the
  request context; up to `HOME_FEED_MAX_PAGES` follow by themselves.
  Fetched from Tick while Home shows (first sight, `HOME_FEED_TTL`,
  `session_gen` change); the plain feed is saved (`home_feed` pref)
  and paints at boot. The local shelves stay as the fallback (offline
  builds, never fetched); the feed has no local rows (Made for you,
  and its Discovery link, live only in the local Home).
- **Sign-in library choice + playlist sync state**
  (`playlist_sync.rs`): Sign in with Google over a non-empty local
  library first opens the `ImportChoice` dialog (Keep my playlists /
  Start fresh / Cancel; `ctl sign-in keep|fresh` answers it). The pick
  opens the window and applies only once it signs in (cancel clears
  nothing). Both drop favorites, dislikes and every pending
  push (`reset_library`); Keep turns synced lists missing from the
  account into device-only copies instead of pruning them. An empty
  library still drops pending pushes, silently. Playlist headers show
  Synced / Uploading / Only on this device; the playlist menu uploads
  a local list or stops syncing a server one (`detach_to_local` +
  `unsynced_playlists` skip list, so it never returns as a twin;
  each record links its copy: deleting the copy drops the record and
  the list's pending pushes via `forget_playlist`, an upload relinks).
  Pending replay runs over one connection, sequentially (one login
  per row once overran the network), and a transient connect failure
  (`connect_error_is_transient`) never deletes the saved session.
  Server removes are idempotent (already gone = success).
- **Control socket** (`docs/CONTROL.md`): opt-in only (`--control` /
  `YUTU_CONTROL=1`), Unix socket `0600` in a `0700` dir, no TCP.
  Commands parse in `yutu_core::control` and execute in
  `yutu-ui/src/control.rs` strictly by dispatching existing `Message`s
  (no side doors around UI contracts). New user actions should get a
  `ctl` command too. Agents: no live testing (launching the app,
  `yutu-mux ctl`) unless the user explicitly asks for it (see the
  workflow rules); when asked, drive it with `ctl` (state, play,
  search, nav, screenshot) rather than synthetic input.
- **Themes** (`yutu_core::theme`, `yutu-ui/src/themes.rs`): a theme
  is data (TOML or JSON): `base` + optional semantic colors,
  omitted keys derived from the set ones, an unchanged base stays
  byte-identical. Built-ins are bundled `.toml` files; user files in
  `<data>/themes/` (beside the library db) replace a built-in of the
  same id. Picks persist (`theme`, `theme_light`, `theme_dark`,
  `accent_from_art`); `system` follows iced's system theme events.
  Resolve enforces WCAG floors (`CONTRAST_RULES`, `ensure_contrast`):
  never hand-check a color, and built-ins must parse warning-free.
  Backdrop veils thicken over bright/dark covers (`art_tones`,
  `backdrop_veil_floor`); the logo takes accent + text colors.
  Every change goes through `apply_theme` (live tokens are
  thread-local). Reload on button, `ctl theme reload` and main
  window focus. Art accent: read from the cover on disk (Tick),
  keyed by cover URL + window color, glides `ACCENT_GLIDE_MS`.
  Style sections (`yutu_core::theme_style`, all optional, defaults
  are the app's own look: the default theme must stay pixel-identical,
  check with layout snapshots against the base branch): `[shape]`
  lands in `Tokens.shape` (default radii pass through unchanged:
  `card_r(8.0) == 8.0`), `layout.density` in `density_pads` (center
  math uses `window_pad_x()` / `panel_gap()`, never the Normal
  consts). `layout.player = top`: the search popup lives inside the
  body Stack (bar height unknown), hover gating uses
  `in_player_zone`. `layout.library = right`: panel order, overlays,
  edge hover (`edge_latch`), pin icons, Narrow drawer buttons and
  `left_slot_w` all mirror. `[player_bar]` places `BarItem`s (existing
  messages only, `play` always kept); themed groups drop their last
  items to fit (`fit`), the default bar keeps its tuned squeeze;
  `seek = top` moves the seek row above the groups. Palette keys
  `player_bar` / `play_button` / `on_play_button` default to panel /
  accent / on_accent (a play button equal to the accent follows the
  art accent too). `density = flush` is zero gaps. User guide:
  `docs/CREATING_A_THEME.md` (its TOML blocks must parse warning-free,
  `creating_a_theme_guide_examples_parse_cleanly`).
  Files (`theme_assets.rs`) are bare names in the themes folder,
  read capped, once per path + mtime: background (`window_background`),
  icon folder (`icon_override`, thread-local), font saved as the
  `theme_font` pref and loaded by `run` at the next start (restart
  note in Settings). `YUTU_SNAPSHOT_THEME_DIR` renders a themes
  folder in the layout snapshots.
- **Winamp skins** (`yutu_core::winamp`, `yutu-ui/src/classic.rs`):
  `.wsz` read in memory with caps (8 MB file, 512 entries, 4 MB per
  entry, 32 MB unpacked), names matched by lowercase base name, only
  `main.bmp` required (missing sheets just go undrawn: the base skin
  is Nullsoft's, never ship it). A theme names its skin by bare file
  name (`skin = "x.wsz"`, paths refused); a bare `.wsz` in the folder
  is a theme by itself, import writes an editable `.toml` beside it
  (`skin_theme_toml`, colors pre-resolved so it loads warning-free).
  Sprite/layout coordinates follow Webamp (MIT); tests use the
  synthetic `fixture_wsz` (no third-party skins in the repo). The
  classic mini player is one canvas (`ClassicWindow`) drawing a
  `Stack`: main window, then equalizer and playlist (main EQ/PL
  buttons, prefs `skin_eq`/`skin_pl`), resized via `sync_mini_style`.
  Seek goes through `SeekPreview`/`SeekRelease`, bands `SetEqBand`,
  playlist double-click `QueueJump`, Rem `RemoveFromQueue`; buttons
  fire on release over themselves (`Message::ClassicButton`), no
  minimize (Wayland). Every window shades (`skin_*_shade`); the time
  flips to remaining (`skin_remaining`); clutter D toggles 1x/2x.
  Spectrum analyzer (main box and shaded strip): libmpv exposes no
  PCM, so mpv `af` always ends with a lavfi graph (`meter_filter`)
  that bandpasses a mono copy into `SPECTRUM_BANDS` (19) channels
  merged beside the real pair, one `astats` tags each band's level,
  `pan` drops the bands (audio untouched, forced stereo). Read as
  `af-metadata/yutumeter` (`spectrum_db`, channels 3..) on a 40ms
  tick only while the classic player plays (`classic_vis_running`);
  bars jump up, fall `VIS_FALL`, peaks float down. A graph that fails
  to build kills mpv's audio: keep to core FFmpeg filters and keep
  `analyzer_reads_band_levels_from_mpv` (ignored, libmpv) passing.
  Held sliders show a Winamp readout in the marquee (`status_for`,
  canvas-local). The EQ preamp (`eq_preamp`, `SetEqPreamp`) is a
  lavfi `volume` in front of the bands (`af_chain_with_preamp`, left
  out at 0 dB), bypassed with them, throttled and saved like a band.
  `classic_controls_each_send_their_message` clicks every control
  through the real widget; `every_drawn_sprite_is_loaded` guards the
  crop list. Canvas fills draw beneath images: anything over
  a sprite must be an image (EQ curve dots). Size `skin_scale` (1 to 4,
  2 default): the bottom-right corner drags it, client-side (canvas
  tracks the pointer, window grows from its fixed top-left) except on
  Hyprland, which keeps a resized window's center: there it is a
  compositor `drag_resize` (`ClassicResizeNative`, sizes back as
  `MiniResized`, Tick settles after `RESIZE_SETTLE_MS`). Ends snap to
  quarter steps and are saved. Shape from `region.txt` only on transparent
  platforms. Decoded once per file (`sync_classic_skin`: name compare
  per frame, stat on reload).
- **Cast** (`yutu-cast`, `yutu-ui/src/cast.rs`, `cast` feature): a
  speaker is one more `AudioOut` variant (`AudioOut::Cast`), so every
  playback contract above holds unchanged. Picking a device parks the
  local backend and reloads the current song there via the autoload
  path (same position, same play/pause, no history entry); the slider
  adopts the speaker's own volume (never pushes ours) and the local
  level comes back on return. "This computer" keeps playing; a device
  that drops returns paused (never blasts the laptop). Devices fetch
  audio from the sink's relay (LAN address of the route to the device,
  one random token at a time, GET/HEAD + Range), never from YouTube.
  Sink calls never block; seek is refused until the device holds the
  media (the UI's queued-seek retry covers it) and duration reads 0
  until then. EQ is honestly off while casting. AirPlay/Alexa are out
  of scope (no public sender protocol). Cast certs are self-signed:
  not verified, like every open sender.
- **Music video** (`yutu_core::video_version`, `yutu-player`
  `video.rs` / `video_stream.rs` / `align.rs`, `yutu-ui/src/video_view.rs`,
  `mpv` feature): songs with a video version get a Song / Video switch
  on Now Playing. The song's audio never changes: the video is a
  second, audio-less libmpv (software render API, frames drawn by
  `video_surface.rs`) that follows the song clock (`sync_step`: speed
  nudge, seek past `HARD_SYNC_SECS`), so switching is instant and never
  cuts the sound. Lookup: the signed-in `next` counterpart (segment
  map) first, else a Videos-filter search (`best_video_match`) lined
  up by ear (`align::best_offset`, unsure means offset 0). Looked up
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
- **Recognize song** (`yutu_core::recognize`, `yutu_player::capture`,
  `yutu-ui/src/recognize.rs`, `recognize` feature, default on): the
  search pill's listen button opens a dialog that records "This
  computer" (Linux: `parec` on `@DEFAULT_MONITOR@`, else `pw-record`
  with `stream.capture.sink`; Windows/macOS: cpal loopback) or the
  microphone (`recognize_source` pref), as a child process or thread,
  never to disk. The fingerprint is our own code (`signature.rs`: FFT,
  peak picker, encoder) written to Shazam's signature layout: never
  copy SongRec or other GPL code into it. `Session` asks at
  `ASK_AFTER_SECS` (only after 1.5 s of sound, the service's retry
  hint defers), silence ends as "nothing playing". Only the signature,
  two random ids and a zero location go to Shazam (unofficial,
  experimental, rate limits surface as a wait). A match closes the
  dialog straight into a search for `artist title` (no result screen);
  that search's results put the song on top (`pin_heard`: songs half
  first, then a video, scored by `best_foreign_match`, weak matches
  keep the server order); the dialog shows no timer. Our own playback pauses while listening
  and resumes after. Live checks: `recognizes_a_known_clip_live` (core)
  and `recognizes_a_clip_through_the_run_live` (UI), both ignored,
  `YUTU_TEST_RECOGNIZE_FILE` = raw 16 kHz mono s16le.
- **Explicit songs** (`yutu-ui/src/explicit.rs`): `Track.explicit`
  comes from YouTube Music's `MUSIC_EXPLICIT_BADGE` (typed rows via
  `Explicit`, raw rows via `has_explicit_badge`, radio via the raw
  watch page) and is sticky once true (cache, catalog). Rows show the
  "E" label (`with_explicit_badge`). `hide_explicit` (off by
  default) filters browse lists, recommendations and bulk plays
  through `hides_track` / `drop_hidden`; history and the existing
  queue stay as they are, and hiding never edits a playlist.
- **Info dialogs + lyrics credits** (`yutu_core::raw_info`,
  `yutu-ui/src/info.rs`): song, album and artist menus end with an
  info entry (`InfoMsg::Open`, `ctl info`) opening one modal dialog.
  Song credits are YouTube Music's own (`MPTC<videoId>` browse,
  anonymous, roles worded by the server in the UI language), fetched
  once per song alongside its lyrics (`start_lyrics_fetch`) and shown
  as a footnote after the last lyric row in `lyrics_content_in` (after
  every row, so follow geometry never moves; not in the mini ticker).
  Album notes are a raw browse of the album id; the artist About rides
  the artist page parse (`ArtistPage.about`). `info_sync` (after every
  update) starts a read once an album browse id or artist channel
  lands. Wikipedia prose keeps its CC-BY-SA source line as a link.
- **Now Playing tabs** (`yutu_core::raw_watch_next`,
  `yutu-ui/src/np_tabs.rs`): Up next / Lyrics / Comments / Related sit
  where the provider stepper was; the provider, romaji switch and
  lyrics size (`lyrics_size` pref, scales `lyric_text_scale`) live in
  the `⋮` options menu (`SelectMenu::NowPlaying`) beside the fullscreen
  button, then a divider and the playing song's own actions
  (`song_menu_groups`, no Play now or Lyrics). Up next shows only in
  fullscreen (reorders through the queue drag, `np_drag_list`; carries
  the Autoplay switch). Clicking the open tab hides the panel
  (`NpTabsMsg::Click`, `np_tabs.hidden`; `Select`, used by `ctl
  np-tab`, only opens): `np_panel` glides the cover between
  `np_art_open_size` and `np_art_cover_size` while the panel slides
  out through `reveal` at its full width (lyrics geometry keeps the
  open `np_hero_w`, nothing re-wraps). Two columns put the tab bar in
  the sheet header (top right); stacked keeps it under the hero.
  Settled fullscreen fades the tabs and fullscreen button (top band
  `NP_FS_TOP_BAND`, `np_fs_top`), the Song / Video switch (cover
  hover, `np_fs_face`) until the cursor is near; collapse and `⋮`
  stay. The cover toggles play on click (`TogglePause`, glyph fading
  in on hover, `np_art_hover`); its heart sits inside it near the
  bottom (hover, a liked one always, `np_fs_heart`). Icon fades use
  `btn_icon_alpha` / `heart_icon_alpha`: the svg tint ignores alpha.
  Autoplay rows drag like queue rows (`auto_drag.rs`, `DragState::auto`):
  autoplay slots reorder, queue slots drop the song into the queue.
  Up next lists the whole queue (played songs above) and opens
  scrolled to the current song (`np_up_next_scroll`). The
  song's `next` tabs are read once per song while Now
  Playing shows (`np_tabs_sync`); Comments is grayed out until they say
  the song has comments (server marks the tab unselectable when not).
  Comments and Related fetch only when their tab opens. Lyrics follow
  and the resume pill run only on the Lyrics tab (`np_lyrics_open`);
  other tabs scroll in their own area (`np_tab_scroll`, wrapped so the
  lyrics scroll state never leaks between them).
- **Account button + Settings dialog** (`account.rs`, `settings.rs`,
  `yutu_core::raw_account`): the header's top-right button is the
  account's avatar (`account/account_menu` photo, its initial until
  the photo lands, the person placeholder signed out), read once per
  `session_gen` from Tick only once `session_unlocked`, saved as the
  `account_profile` pref (painted at boot, dropped on sign out). It
  opens a menu (dropdown `align_end`): the account, Settings, Sign in
  with Google / Sign out (the confirm dialog). Settings is a modal
  dialog, never a page (no `Route::Settings`; `ctl nav settings` opens
  it): sections on the left (an icon strip on narrow cards), every
  setting on the right in one continuous scroll; a section pick
  scrolls there (`SectionProbe` measures the blocks, tail room lets
  the last reach the top) and the section in view stays lit while the
  others dim (`settings.dim` veils, eased on Animate). One
  `SettingItem` per setting with its section and search words (UI
  language labels + section title, accents folded); a search shows
  only the matches, grouped, nothing dimmed. No volume (player bar
  only); scrobbling fields are inline, secrets saved on close. Other
  dialogs (sign-out) stack above it; Esc closes an open dropdown in
  it first. New settings add a
  `SettingItem` (keywords included); `ctl settings`, `ctl account-menu`.
- **Live song visualizer** (`live_vis.rs`): the live song's art dims
  under small white bars wherever it shows (`live_art`: song cards,
  `art_play_button` rows, playlist/history rows, the top search result;
  hover keeps the play overlay); the album page's live row shows accent
  bars in place of its number. Decorative (no audio read). One clock
  (`live_vis_t`) ticks only while the last main frame drew one
  (`live_vis_drawn`, reset in `view`) and the song plays, like the lava
  lamp; paused, the bars rest. New song art sites use `live_art`.
- **MPRIS**: `PlayerCommand` inbox drained on Tick (≤0.5s lag) +
  1Hz `PropertiesChanged` watch loop with `Rate`. Must support
  play/pause/next/prev/seek/volume/shuffle/loop and track the timeline.

## 4. Iced 0.14 notes (gaps we work around)

- Right-click: `mouse_area.on_right_press` + cursor tracking + frozen menu
  anchor; dismiss via scrim left-click or Esc; right-clicking another row
  moves the menu in one step (scrim sets no right-press handler).
- Context menu placement: cursor-anchored, clamped on screen, frozen on
  open. Menu and dialog cards go through `click_shield` so blank card
  areas never reach the dismiss scrim; song menus never offer Play now
  for the song already playing.
- Add to playlist (`save_to_playlist.rs`, `ctl save-to`): song and
  album menus open a modal dialog (search field, whole-row toggles with
  a round check: hollow ring off, filled accent disc + `check` on) that
  only dispatches the existing playlist messages and stays open for
  several picks; no hover flyout.
- Drag-drop queue: grip press + hover target + release-anywhere; ghost row
  + live preview.
  Queue, autoplay and playlist lists render through one builder
  (`drag_list_rows`, `DragList`): rows pick the drop slot by row half
  (`half_targets`: top = before, bottom = after) instead of lanes, so
  rows keep their height and only the gap moves (dividers stay; the
  gap takes the held row's place). Manual-order playlist pages use
  the same builder (`DragList::Playlist`, their own `pl_drag`).
- Drag edge auto-scroll: a live (not merely armed) queue or playlist
  drag near the list's top/bottom edge, or past it, scrolls it on the
  `Animate` tick (`drag_edge_speed`, runs even with animations off).
  Geometry comes from `ScrolledView` (viewports republish on every
  redraw); row hover lanes re-fire as the list slides, so the slot
  follows. New draggable lists use the same path.
  A held queue drag (armed or live) keeps the hover-expanded queue
  panel latched open (`hover_latch`); `update` re-latches from the
  cursor once the drag ends.
- Animations: `ease_toward` converging on a 33ms `Animate` subscription
  that only runs while `animating()` is true. Sidebars/drawer animate;
  keep steps small or motion feels clunky.
- Sliders: custom `themed_slider` style (accent rail, `handle` knob).
  Apply `.style(themed_slider)` explicitly at every slider site.
  Stock sliders hardcode Grab/Grabbing cursors (no style knob), so all
  slider sites use `pointing_slider` (maps grab votes to Pointer).
- Icon-only buttons use `icon_hover` (round hover, `ctrl_box` keeps
  it a circle) or `accent_button` when active; never `hover_row`,
  which is the rounded-square hover for rows and menu items.
- Cursor: every clickable component shows the pointing hand
  (`RowButton` votes Pointer when pressable, plain buttons/toggles/
  checkboxes/pick lists already do, `PointingSlider` maps the stock
  grab votes, seek bar and EQ graph vote Pointer, queue sidebar rows
  vote Pointer via their whole-row `mouse_area` interaction). Exception:
  the player bar's blank space (click toggles Now Playing) keeps the
  arrow on purpose. Text fields keep
  the I-beam, disabled rows keep the arrow, invisible dismiss scrims
  keep the arrow.
- `text_input` padding: use the widget's own `.padding(10)` **at the end
  of the chain**. Never insert `.padding` mid-chain inside `row!`/`column!`
  macros: it breaks macro parsing ("no rules expected `.`"). Never let
  scripted edits eat/restore legitimate `,`-terminated chain lines.
- `Column`/`Row::push` silently drops a child whose width or height is
  `Fixed(0.0)`: a spacer animated to 0 in front of siblings shifts them
  a slot and rebuilds their state (scroll, focus). Animate padding
  instead (`modal_frame`'s entrance rise).
- Art placeholders must keep **full fixed dimensions**
  (`Length::Fixed(size)`, centered) so rows don't jump when art lands.
- `scrollable.on_scroll(|v| ... v.absolute_offset().y ...)` is how sticky
  headers read scroll offset. `AbsoluteOffset` lives in
  `iced_core::widget::operation::scrollable`.
- Text fields have no native right-click menu: wrap every input with
  `edit_menu(input, value, Some(on_input), secure)` (`input_menu.rs`:
  Cut / Copy / Paste / Select all on the input's own state and the
  system clipboard; secure fields never copy). New inputs must use it.
- Row budgets that sit beside an `icon_pill_button` reserve
  `icon_pill_width(label)` (13px label + icon + padding), never a
  `text_line_width + N` guess (that undercount wrapped the playlist
  menu button on Medium windows). The playlist action row never wraps
  from Medium up; Narrow gives the "…" menu its own line on purpose
  (`pl_menu_own_line`), so the search keeps its width.
- Translations never break a label: pill buttons use `pill_label`
  (one line, never wraps) and rows of side by side pills `.wrap()`
  so a long label moves its whole pill down. Context menus share
  `menu_width(language.context_menu_labels())` (300px, wider when a
  label needs it): a new menu row adds its label to
  `context_menu_labels`. Fixed widths that hold text come from
  measured labels (`button_text_width`), never an English-sized
  constant. `button_and_menu_labels_fit_in_every_language` checks
  every language plus a pseudo-locale (`PSEUDO_LOCALE`, every
  string about a third longer); add new dialogs and menus to it.
- Handle radius literal must be `8.0` (f32), not `8.0.into()` (clippy
  `useless_conversion` + `float_literal_f32_fallback` are deny-level).

## 5. Data model rules

- `Track.thumbnail_url` = small art; `thumbnail_large_url` = hero art
  (drawer). When adding a field to `Track`, update **every** constructor:
  `innertube.rs` (all song/video arms), `backend.rs`, `discovery.rs`,
  `library.rs`, plus UI test fixtures: or `E0063/E0560` will list them.
  `Album`/`Artist` do NOT share `Track` fields; don't blanket-apply.
- `Track.album_id` = the album's browse id (`MPRE...`) from the source
  row (never a second fetch): `ax-` album routes resolve through it
  (`catalog_album_id`) before any title search. Merges never drop a
  known id unless the album name changed; SQLite stores it too.
- `thumbnail_large_url` needs `pick_large_thumb_url` (max width);
  `pick_thumb_url` stays min-width. Both return `None` on empty input.
- Lyrics cache keyed by track id; `lyrics_content(id)` helper is shared by
  the lyrics page and the Now Playing drawer: don't fork it. Every
  lyrics view uses one look, `mini_player::verse_style` (size, opacity,
  bold by distance from the current line), and one line-change glide
  (`verse_sync` after every update, `verse_focus`). Synced verses are
  broken once at the current-line style (`verse_breaks`) and drawn
  from that text at every size: never re-wrap a lyric at a glide's
  in-between size (words hop between lines mid-scroll).
- Drawer follow (`lyric_follow_task`): a verse change steps from the
  settled measured target by the modeled distance between the verses
  (`lyric_center_y`) and scrolls on the verse glide's clock; probes are
  ignored mid-resize (one confirms after). Only real user scrolls (not
  command echoes, clamped echoes or relayouts) light the scrollbar or
  take over; a takeover floats the "Back to autoscroll" pill
  (`with_resume_follow`, `LyricsResumeFollow`, `ctl lyrics follow`)
  over the scroller. `lyric_follow_never_bounces_on_verse_change` (ignored,
  needs the renderer) checks the path frame by frame.

## 6. Features & build matrix

- `yutu-ui` default = `["submit", "innertube", "mpv", "lyrics",
  "update", "romaji", "file-picker", "cast", "recognize"]`
  (`file-picker`: theme import, `recognize`: Recognize song) (the real
  app). Opt-in `debug-panel` shows the debug UI (error panel,
  cache census, FPS meter, full status text with failure detail) in any
  build, including dev runs: `cargo run` without it behaves like
  release. Pass the flag for user bug reports.
- `--no-default-features` = offline/rodio-only compile check. Must stay
  green; gate Innertube-only UI (`cookie_section`, etc.) with
  `#[cfg(feature = "innertube")]`.
- `--all-features` must also stay green.
- `yutu-core` features: `innertube` (ytmapi-rs+tokio+reqwest), `lyrics`,
  `submit`, `recognize` (signature + Shazam request). `yutu-player` feature: `mpv` (libmpv2).

## 7. Verification (run before every commit)

```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo clippy -p yutu-ui --all-targets --no-default-features -- -D warnings
cargo test --workspace
cargo test -p yutu-ui --no-default-features
# headless layout screenshots at every width (no display needed),
# written to target/layout-snapshots (YUTU_SNAPSHOT_ONLY=home,queue,
# YUTU_SNAPSHOT_LANG=de for another UI language):
cargo test -p yutu-ui --lib layout_snapshots -- --ignored
# live (needs network + yt-dlp): YUTU_YTDLP_BIN=/path/to/yt-dlp cargo test -p yutu-ui --lib -- --ignored
```

- Clippy gotchas seen in this repo: `doc_lazy_continuation` (keep doc
  list continuations indented, first line must not look like a lazy list
  item: merge short docs into the existing `/// Rules:` block style);
  `needless_return` (no `return` tail in `error_section`-style fns);
  unused `use super::*;` (keep it at the **top** of `mod tests`, before
  the first `#[test]`, or imports resolve wrong).
- Test env: `YUTU_TEST_VIDEO_ID` (default `dQw4w9WgXcQ`; player e2e
  defaults `JWW8KK8kd1I`; verified-good `F8qqWkmtCG0`, `JWW8KK8kd1I`),
  `YUTU_YTDLP_BIN` or PATH yt-dlp, `YUTU_OAUTH_CLIENT_ID` /
  `YUTU_OAUTH_CLIENT_SECRET`, `YUTU_TEST_OAUTH_FILE`,
  `YUTU_TEST_COOKIE_FILE`, `YUTU_TEST_LYRICS_VIDEO_ID`.
- System deps: ALSA, X11/Wayland, SQLite, OpenSSL + `libmpv`
  (`sudo pacman -S mpv` / `sudo apt install libmpv-dev` / `brew install mpv`),
  plus GTK 3 + WebKitGTK 4.1 on Linux for `yutu-mux-login`
  (`webkit2gtk-4.1` / `libwebkit2gtk-4.1-dev`). `cargo build` builds
  both binaries; `cargo run` builds only the one it runs, so the Unix
  runner (`.cargo/config.toml`, `scripts/cargo-runner.sh`) builds the
  helper before starting the app (Windows dev: `cargo build` first).
  Packaging (tarball, macOS bundle, Windows zip/Setup, `install.sh`,
  the in-app tarball updater) ships the helper beside the app binary.
- GUI/audio confirmation needs a display+audio machine; headless env
  verifies logic paths only. Never ask the user to paste secrets.

## 8. Workflow rules

- Toolchain via mise (rust 1.99+). Prefer dedicated file tools over
  shell for edits; use `shell` for cargo commands.
- **Parallelize with subagents**: fan out independent workstreams to
  background subagents (read-only specs or isolated tasks), integrate
  sequentially when they share files (especially the single-file UI).
- **Changelog on every change (hard rule)**: every user-visible change
  (feature, fix, behavior change, removal) adds a line to `CHANGELOG.md`
  under the `## Unreleased` section at the top, in the **same commit/PR**
  as the change itself. Group lines under `### Added`, `### Changed`,
  `### Fixed`, `### Removed`; one plain-language line per change, written
  for users (what changed for them, not how), with the PR number when
  known. Keep each entry short: **1 or 2 lines maximum** (wrapped at
  ~72 cols), no detail on edge cases or internals; split a change in
  two entries rather than writing a paragraph. Create the `## Unreleased` section if it is missing. Pure
  refactors, tests, and CI-only changes may skip it. At release, rename
  `## Unreleased` to the version heading so the release notes are ready.
- Only committer. New features go on a branch per feature
  (`feat/<name>`, `fix/<name>`), pushed for review as a PR; merge to
  `main` only once the feature is complete (3-config clippy + fmt +
  workspace tests green).
  NEVER merge a PR (via gh or otherwise) unless the user explicitly
  asked for that merge: the user tests every feature on their machine
  before it lands on `main`. Opening the PR is fine; merging is not.
  When working on a feature/fix, create a new branch and open a PR
  using the gh CLI (e.g. `gh pr create --base main --head <branch>
  --title ... --body ...`).
  Trivial direct-to-`main` pushes are for docs/changelog-only or
  seconds-old broken commits (`force-with-lease` only there).
- Run `cargo run` = real app. User verifies GUI/audio on their machine.
- **No live testing unless asked (hard rule)**: never launch the app or
  drive it with `yutu-mux ctl` to test a change unless the user
  explicitly asks for a live test (the user runs their own instance
  while agents work). Verify with unit tests, the headless
  `iced_test` simulator and the layout snapshots instead; when only
  a live check would confirm a fix, say so and offer it.
- Commit messages: `feat|fix|docs(scope): ...` with behavior + test
  summary. Verify 3-config clippy + fmt + workspace tests and the
  `CHANGELOG.md` entry before push.

## 9. Key files

- `CHANGELOG.md`: release notes, `## Unreleased` section on top (see
  the changelog rule in section 8).
- `crates/yutu-ui/src/lib.rs`: Iced app, playback flow, all views
  (large; grep for `fn drawer_view`, `fn lyrics_content`,
  `fn sidebar_target`, `themed_slider`, `status_text`).
- `crates/yutu-player/src/queue.rs`: queue state machine (`reorder`,
  `move_to`, `remove_id`, `insert_next`, `cycle_repeat`).
- `crates/yutu-player/src/mpv.rs`: mpv backend (stream URLs, seek, EQ).
- `crates/yutu-desktop/src/mpris.rs`: Player inbox, properties, signal
  watch loop.
- `crates/yutu-core/src/innertube.rs`: search, OAuth variant, library,
  suggestions, recommendations, thumb pickers.
- `crates/yutu-core/src/auth.rs`: OAuth device flow + `OAuthPersist` +
  cookie auth (redacted Debug).
- `crates/yutu-core/src/sign_in_window.rs`: finds and runs the
  `yutu-mux-login` helper, parses its answer;
  `src/login/`: the sign-in window itself.
- `crates/yutu-core/src/app_log.rs`: file logging (`<data>/logs/`,
  7-day retention) + stderr mirror; every prod `eprintln!` routes here.
- `crates/yutu-core/src/models.rs`: Track/Album/Artist.
- `crates/yutu-core/src/ytdlp.rs`: yt-dlp resolver flags.
- `crates/yutu-core/src/lyrics_providers.rs`: `parse_lrc`, `line_at`,
  LRCLIB fetch.
- `crates/yutu-core/src/better_lyrics.rs`: Better Lyrics (Unison) fetch,
  TTML flattening to line timing.
- `crates/yutu-core/src/better_lyrics_api.rs`: Better Lyrics full API
  (session, hidden check runner, SSE pick, QRC);
  `src/login/lyrics_check.rs`: the hidden check itself.
- `crates/yutu-core/src/theme.rs`: theme file model (palette keys,
  derivation, contrast, folder scan, art accent picking).
- `crates/yutu-core/src/theme_style.rs`: the non-color sections
  (shape, font, images, layout, player bar) and their validation.
- `crates/yutu-ui/src/theme_assets.rs`: theme background, icons, font.
- `crates/yutu-ui/src/theme.rs` / `themes.rs`: live tokens and style
  fns / theme catalog, picks, Settings block, art accent.
- `crates/yutu-ui/assets/themes/`: built-in themes (user format).
- `crates/yutu-core/src/winamp.rs` / `crates/yutu-ui/src/classic.rs`:
  Winamp `.wsz` reading, sprites, skin palette / classic mini player.
- `crates/yutu-core/src/recognize/`: song fingerprint (`signature.rs`),
  ask schedule (`session.rs`), Shazam request (`shazam.rs`);
  `crates/yutu-player/src/capture.rs`: system/mic recording;
  `crates/yutu-ui/src/recognize.rs`: the run and its dialog.
- `crates/yutu-ui/src/mini_player.rs`: mini player window (settings,
  pill view, progress ring, lyrics ticker, per-window dispatch).
- `crates/yutu-ui/src/i18n.rs`: app `Language` (one `SPECS` row per
  language), Fluent lookup with English fallback, plural-ready counts.
- `crates/yutu-ui/assets/locales/<lang>/app.ftl`: UI strings per
  language (translators edit these, never Rust; tests pin keys,
  placeables and failure verdicts (`failure-markers`) per message).
- `scripts/i18n/verify_translations.py`: checks a catalog against
  YouTube Music's own labels, Unicode CLDR and GNOME translations
  (network); run it after any translation change.
- `crates/yutu-ui/assets/icons/`: Lucide SVGs + attribution README.
- `src/main.rs`: MPRIS serve + watch loop wiring, log init, panic hook,
  `ctl` subcommand dispatch (`src/ctl.rs` client).
- `crates/yutu-core/src/control.rs`: control protocol (command parser,
  socket path, wire format); `crates/yutu-ui/src/control.rs` executes.

## 10. Known judgment calls / quirks (don't "fix" blindly)

- Unpinned sidebars shift layout instead of overlaying in Normal and
  Wide; Medium and Narrow overlay on purpose (no room to shift).
- Shuffle with current-last visibly does little (tail already ordered).
- Widget seek-while-paused applies silently until resume.
- Repeat All/One starves autoplay by design.
- Favorites' Manual order is local only (`favorites_manual_order` pref):
  YouTube Music cannot reorder liked songs. New likes show after it.
- Favorites' cover is generated (`favorites_cover.rs`): a random gradient
  saved once in the `favorites_cover` pref, rendered lazily on first
  display; its glow is the same 8x8 Triangle downscale as image covers.
- `README.md` has a duplicated `## Run` section (historical).
