# AGENTS.md: yutu-mux contributor guide

> Native Rust YouTube Music desktop app. Iced UI (no webview/Tauri).
> Linux + macOS. Free-tier (no Premium assumptions). Open source (MIT).
> This file holds the rules that apply everywhere. Per-area detail
> lives in `docs/features/` (index: `docs/features/README.md`): read
> the matching file before changing an area, and update it in the same
> PR when that behavior changes.

## 1. Hard rules

- **Never merge a PR** (gh or otherwise) unless the user explicitly
  asks for that merge: the user tests every feature first. Opening
  one is fine.
- **No live testing unless asked**: never launch the app or drive it
  with `yutu-mux ctl` to test a change (the user runs their own
  instance). Verify with unit tests, the headless `iced_test`
  simulator and the layout snapshots; when only a live check would
  confirm a fix, say so and offer it.
- **Changelog on every user-visible change**: see section 8.
- **Never write em dashes** (UI, comments, docs): use a hyphen, comma,
  colon or `·`.
- **Zero emoji in the app; Lucide SVG icons only** (pinned 0.469.0,
  `crates/yutu-ui/assets/icons/`): outline when inactive, filled when
  active, filled when there is no distinction.
- **Every new or changed UI follows `docs/features/ui-design.md`**
  (unslop): read it before writing the view and run its checklist
  before committing. Quiet chrome, one rare accent, spacing on the
  scale, plain short copy; no gradients, glows, badges, all-caps labels
  or decorative icons, cards and motion.
- **No mock data in the app**: `MockBackend` is for tests only.
- **Helper text** under settings and controls: one short clause, only
  when something truly needs explaining. Sources, privacy notes and
  edge cases belong in the docs, never in the UI.
- **Views read theme tokens** via `tk()`, never literal colors
  (`views_use_theme_tokens_not_raw_colors`); radii via `tk().shape` /
  `card_r` / `button_r`. Glyphs on the accent use `on_accent`, content
  over cover art `ART_FG`. The default theme stays pixel-identical.
- **Dependency rule**: `yutu-ui -> yutu-player -> yutu-core`;
  `yutu-desktop` and `yutu-cast` depend only on `yutu-core`. Only
  `yutu-mux-login` links wry/tao; the app never links a web engine
  (`tests/link_check.rs`). UI never touches HTTP or audio directly.
- **Secrets**: cookies reach yt-dlp only via `cookie_jar.rs` and the
  login helper only via stdout, never argv/env. Never paste cookie
  contents or ask the user to paste secrets.

## 2. Map

- `src/main.rs`: binary `yutu-mux` (MPRIS wiring, `ctl` client, then
  `yutu_ui::run`). `src/login/`: `yutu-mux-login`, the Sign in with
  Google window, shipped beside the app.
- `crates/yutu-core`: models, `MusicBackend`, Innertube, auth, SQLite,
  resolvers, lyrics, scrobbling, discovery.
- `crates/yutu-player`: `Queue`, `AudioBackend`, mpv (`mpv` feature)
  and rodio backends, disk cache, EQ, video.
- `crates/yutu-ui`: Iced 0.14 app. Thin views; logic lives in core and
  player.
- `crates/yutu-desktop`: MPRIS2, tray. `crates/yutu-cast`: Google Cast
  and DLNA.
- `packaging/`: installer (never compiles), uninstaller, macOS bundle.
- `vendor/iced_wgpu`: iced's renderer with one Windows surface patch
  (backdrop transparency, `themes.md`); keep it on iced's version.
- Key files: `docs/features/README.md`.

## 3. Locked decisions (do not relitigate)

- UI is **Iced**, pure Rust. Rejected: Tauri/webview, Electron
  wrappers, egui-only libraries.
- Playback: **mpv default**, **rodio fallback**, behind `AudioOut`. EQ
  is mpv-only and rodio says so, never fakes it.
- Resolver: direct `player` request first, yt-dlp fallback, AAC first;
  signed-in sessions try the Premium (itag 141) path first.
- Lyrics: LRCLIB, Better Lyrics, YouTube Music; the richest answer
  shows. No Genius/Musixmatch.
- Auth: cookie sessions via Sign in with Google (OAuth only for legacy
  saved sessions). No cookie-file import in the UI.
- Search-only UX: no video-ID paste field (the playlist-link import is
  the one paste field).
- AirPlay/Alexa casting is out of scope.

Details: `playback.md`, `lyrics.md`, `auth.md` in `docs/features/`.

## 4. Behavioral contracts (regressions live here)

One line each; full text in the linked feature file.

- **Same-song no-op**: `PlayNow`/`QueueJump` on the live track does
  nothing; guard in the `Message` handler
  (`replaying_the_live_song_is_a_noop`). `playback.md`
- **Click-to-play** replaces queue + autoplay tail; **add-to-queue**
  only appends; new loads `audio.stop()` first. `playback.md`
- **Shuffle** physically reorders and restores on disable; starts off
  at launch. Repeat All/One starves autoplay by design. `playback.md`
- **Queue and Autoplay** are separate lists; the Autoplay switch fills
  an empty tail from the last song's mix. `playback.md`
- **Seek**: 1.2s hold after a seek, paused seeks freeze the clock,
  drags preview and seek on release. `playback.md`
- **Prev** restarts past 3s (`PREV_RESTART_SECS`), shared `prev_task`.
  `playback.md`
- **EOF-idle advance**: a silent backend after heard audio advances.
  `playback.md`
- **Queue sync**: the account's queue is taken over once per launch,
  only untouched and only when newer, later only by asking; a song never counts as two plays
  to resend the queue. `queue-sync.md`
- **Lyrics `line_at`**: last line with `start_ms <= position`; empty
  stanza markers never take the highlight; LRC blank lines survive.
  `lyrics.md`
- **Lyrics jobs** (romaji, translation) run after updates, never in
  `view`; lyrics, translations and romaji are cached on disk (bump
  `ROMAJI_CACHE_VERSION` with the dictionary or joining rules).
  `lyrics.md`
- **Status text**: full log only with `debug-panel`; otherwise
  failures only, human labels.
- **Layout**: Narrow < 800 < Medium < 1100 <= Normal < 1600 <= Wide;
  center geometry only via `center_width()` / `content_width()`.
  `layout.md`
- **Now Playing fullscreen**: one layout tree, never a separate view.
  `layout.md`
- **Row click rule**: art and title play, heart and `⋮` on hover only,
  every action in the right-click menu. Artist pictures are circles
  (`artist_art`). `ui-patterns.md`
- **Control socket** (`docs/CONTROL.md`): opt-in, Unix socket `0600`,
  commands only dispatch existing `Message`s. New user actions get a
  `ctl` command.
- **Platform workarounds** are gated on the detected platform
  (`MiniPlatform`), never applied everywhere. `mini-player.md`
- **Offline**: no request leaves the app (`net::client_builder` for
  every HTTP client); an unsaved song waits, never retries or skips.
  `playback.md`
- **Downloads**: a saved song plays from its file, else streams; a
  saved playlist never follows an empty list. `downloads.md`
- Other areas: `library.md`, `themes.md`, `cast.md`, `music-video.md`,
  `recognize.md`, `settings.md`.

## 5. Gotchas

- `text_input`: `.padding(10)` **at the end of the chain**, never
  mid-chain inside `row!`/`column!` (macro parse error).
- `Column`/`Row::push` drops a child sized `Fixed(0.0)`: animate
  padding, not a spacer.
- Art placeholders keep full fixed dimensions so rows don't jump.
- Every slider: `.style(themed_slider)` + `pointing_slider`. Every text
  input: `edit_menu(...)`. Icon-only buttons: `icon_hover`.
- Labels never break: `pill_label`, measured widths
  (`button_text_width`, `icon_pill_width`), new menu labels added to
  `context_menu_labels` and the
  `button_and_menu_labels_fit_in_every_language` test.
- Handle radius literal is `8.0` (f32), not `8.0.into()`.
- Clippy: `doc_lazy_continuation` (indent doc list continuations),
  `needless_return`, keep `use super::*;` at the top of `mod tests`.
- More Iced workarounds: `ui-patterns.md`.

## 6. Data model

- Adding a `Track` field: update **every** constructor (`innertube.rs`
  arms, `backend.rs`, `discovery.rs`, `library.rs`, UI test fixtures).
  `Album`/`Artist` don't share `Track` fields.
- `thumbnail_url` = small art (`pick_thumb_url`, min width);
  `thumbnail_large_url` = hero art (`pick_large_thumb_url`, max width).
- `Track.album_id` comes from the source row, never a second fetch;
  merges keep a known id unless the album name changed.
- One shared lyrics view (`lyrics_content`, `verse_style`): don't fork
  it. `lyrics.md`

## 7. Features & verification

- `yutu-ui` default features = the real app; `debug-panel` adds debug
  UI in any build. `--no-default-features` (offline/rodio) and
  `--all-features` must stay green; gate Innertube-only UI with
  `#[cfg(feature = "innertube")]`.

Run before every commit:

```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo clippy -p yutu-ui --all-targets --no-default-features -- -D warnings
cargo test --workspace
cargo test -p yutu-ui --no-default-features
# headless layout screenshots (target/layout-snapshots;
# YUTU_SNAPSHOT_ONLY=home,queue, YUTU_SNAPSHOT_LANG=de):
cargo test -p yutu-ui --lib layout_snapshots -- --ignored
# live (network + yt-dlp): YUTU_YTDLP_BIN=/path/to/yt-dlp cargo test -p yutu-ui --lib -- --ignored
```

- Test env: `YUTU_TEST_VIDEO_ID` (verified-good `F8qqWkmtCG0`,
  `JWW8KK8kd1I`), `YUTU_YTDLP_BIN`, `YUTU_TEST_COOKIE_FILE`,
  `YUTU_TEST_OAUTH_FILE`, `YUTU_TEST_LYRICS_VIDEO_ID`.
- System deps: ALSA, X11/Wayland, SQLite, OpenSSL, `libmpv`, plus GTK 3
  + WebKitGTK 4.1 on Linux for the login helper. `cargo run` builds the
  helper first via the Unix runner (`scripts/cargo-runner.sh`).

## 8. Workflow

- Toolchain via mise (rust 1.99+).
- Branch per change (`feat/<name>`, `fix/<name>`, `docs/<name>`), PR
  via `gh pr create --base main`. Direct pushes to `main` only for
  docs/changelog-only or seconds-old broken commits.
- **Changelog**: every user-visible change adds one line (1 or 2 lines
  max, written for users, PR number when known) to `CHANGELOG.md`
  under `## Unreleased` (`### Added` / `Changed` / `Fixed` /
  `Removed`), in the same PR. Refactors, tests, CI may skip it.
- Commit messages: `feat|fix|docs(scope): ...` with behavior + test
  summary.
- Fan out independent work to subagents; integrate sequentially when
  they share files.

## 9. Known judgment calls (don't "fix" blindly)

- Unpinned sidebars shift layout in Normal/Wide; Medium/Narrow overlay.
- Shuffle with the current song last visibly does little.
- Widget seek-while-paused applies silently until resume.
- Favorites' Manual order is local only (YouTube Music can't reorder
  likes); new likes show after it.
- Favorites' cover is a generated random gradient, saved once.
