# Feature notes

Detailed behavior per area, for agents and contributors. `AGENTS.md`
holds the rules that apply everywhere; read the matching file here
before changing an area, and update it in the same PR when behavior
changes.

| File | Area |
| --- | --- |
| `playback.md` | mpv/rodio, volume, resolver, queue contracts, karaoke, MPRIS |
| `lyrics.md` | providers, timing, romaji, translation, caches, word-by-word |
| `layout.md` | layout modes, Now Playing fullscreen and tabs, visualizer |
| `ui-design.md` | design rules for every new or changed UI (unslop), checklist |
| `ui-patterns.md` | icons, row clicks, artist art, Iced 0.14 workarounds |
| `queue-sync.md` | the queue on the YouTube Music account |
| `library.md` | history, imports, search, home feed, Explore, sync, explicit, info |
| `downloads.md` | saved songs, playlists and albums, their folder and videos |
| `auth.md` | cookie sessions, Sign in with Google, refresh |
| `mini-player.md` | mini player window |
| `themes.md` | themes, style sections, Windows backdrop, Winamp skins |
| `cast.md` | network speakers |
| `music-video.md` | synced music video, full screen, PiP |
| `recognize.md` | Recognize song |
| `settings.md` | account button, Settings dialog, Discord presence |

Also in `docs/`: `CONTROL.md` (control socket), `THEMES.md` and
`CREATING_A_THEME.md` (theme format), `AUTH.md`, `INNERTUBE.md`,
`PACKAGING.md`.

## Key files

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
  `yutu-mux-login` helper; `helper_answer.rs` reads its JSON answer;
  `src/login/`: the helper itself (`page_window.rs` hosts the page for
  both the sign-in and the lyrics check).
- `crates/yutu-core/src/app_log.rs`: file logging (`<data>/logs/`,
  7-day retention) + stderr mirror; every prod `eprintln!` routes here.
- `crates/yutu-core/src/models.rs`: Track/Album/Artist.
- `crates/yutu-core/src/ytdlp.rs`: yt-dlp resolver flags.
- `crates/yutu-core/src/ytdlp_update.rs`: the app's own yt-dlp copy,
  updated after a failure.
- `crates/yutu-core/src/lyrics_providers.rs`: `parse_lrc`, `line_at`,
  LRCLIB fetch.
- `crates/yutu-core/src/better_lyrics.rs`: Better Lyrics (Unison) fetch,
  TTML flattening to line timing.
- `crates/yutu-core/src/skin_museum.rs`: Winamp Skin Museum list, search
  and downloads; `crates/yutu-ui/src/theme_grid.rs`: the theme cards.
- `crates/yutu-core/src/better_lyrics_api.rs`: Better Lyrics full API
  (session, hidden check runner, SSE pick, QRC);
  `src/login/lyrics_check.rs`: the hidden check itself.
- `crates/yutu-core/src/theme.rs`: theme file model (palette keys,
  derivation, contrast, folder scan, art accent picking).
- `crates/yutu-core/src/theme_style.rs`: the non-color sections
  (shape, font, images, layout, player bar) and their validation.
- `crates/yutu-ui/src/theme_assets.rs`: theme background, icons, font.
- `crates/yutu-ui/src/glass.rs`: see-through boxes over a blurred frame.
- `crates/yutu-ui/src/theme.rs` / `themes.rs`: live tokens and style
  fns / theme catalog, picks, Settings block, art accent.
- `crates/yutu-ui/assets/themes/`: built-in themes (user format).
- `crates/yutu-core/src/winamp.rs` / `crates/yutu-ui/src/classic.rs`:
  Winamp `.wsz` reading, sprites, skin palette / classic mini player.
- `crates/yutu-core/src/recognize/`: song fingerprint (`signature.rs`),
  ask schedule (`session.rs`), Shazam request (`shazam.rs`);
  `crates/yutu-player/src/capture.rs`: system/mic recording;
  `crates/yutu-ui/src/recognize.rs`: the run and its dialog.
- `crates/yutu-ui/src/select_text.rs`: Alt + drag text selection.
- `crates/yutu-ui/src/strips.rs`: sideways strips and their arrows.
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
