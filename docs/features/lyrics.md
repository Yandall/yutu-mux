# Lyrics

Providers, timing, romaji, translation, disk caches, word-by-word sweep, follow scroll. Read before changing this area.

## Providers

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
  switch). When it wants a
  person the open Unison catalog (`better_lyrics.rs`, by video id, no
  token) answers and the check rests (`check_backoff`). Never show a
  window or prompt for it. Session file `<data>/better-lyrics-session`
  (`0600`), renewed an hour early, dropped on 401/403. Translations: the TTML's
  own `<translations>` (`LyricLine::translations`, by language), then
  Unison's `POST /translate`, Google only for what it leaves (see Lyrics
  translation). Never Google's extension-only endpoints (`clients5`,
  `dict-chrome-ex`): that is posing as another client. TTML word spans and QRC syllables become
  `LyricLine::words`, transliterations `romanized`. No
  Genius/Musixmatch for MVP.

## Timing

- **Lyrics `line_at`** = index of last line with `start_ms <= position`
  (binary search). Empty-text stanza markers share the next line's
  timestamp and must never steal the highlight (test asserts this).
- **LRC blank lines survive parsing** as stanza separators (empty-text
  markers), rendered as vertical gaps.

## Romaji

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

## Translation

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

## Caches on disk

- **Lyrics caches on disk** (`yutu_core::lyric_cache`, tables in the
  library db): found lyrics per (track, provider) for
  `LYRICS_CACHE_TTL_SECS` (read in `start_lyrics_fetch` before any
  request, saved on `LyricsReady`; misses never kept), translations
  per (language, line) with `NULL` = needs none, generated romaji per
  (`ROMAJI_CACHE_VERSION`, line) with its word ranges, read before the
  dictionary loads (bump the version with the dictionary or the
  joining rules). `prune_lyric_caches` once per launch (TTL, other
  romaji versions, row cap). Lyrics of downloaded songs skip the TTL
  and the prune (`downloads.md`).

## Word-by-word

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

## Shared view and follow

- Lyrics cache keyed by track id; `lyrics_content(id)` helper is shared by
  the lyrics page and the Now Playing drawer: don't fork it. Every
  lyrics view uses one look, `mini_player::verse_style` (size, opacity,
  bold by distance from the current line; only the current line is
  bigger, all others share one size), and one line-change glide
  (`verse_sync` after every update, `verse_focus`). Synced verses are
  broken once at the current-line style (`verse_breaks`) and drawn
  from that text at every size: never re-wrap a lyric at a glide's
  in-between size (words hop between lines mid-scroll).
- Drawer follow (`lyric_follow_task`) runs on the same update that moves
  the highlight (`update` after `verse_sync`), not only on the 500ms
  Tick: the karaoke clock moves the position between Ticks. A verse
  change steps from the settled measured target by the modeled distance
  between the verses (`lyric_center_y`) and scrolls on the verse glide's
  clock; probes are ignored mid-resize (one confirms after). Only real
  user scrolls (not command echoes, clamped echoes, relayouts, viewport
  resizes or unmoved reports) light the scrollbar or take over. Every
  follow command stays pending until a later one echoes (`lyrics_cmds`),
  so a stall that queues many glide ticks never reads as a user scroll;
  a takeover floats the "Back to autoscroll" pill (`with_resume_follow`,
  `LyricsResumeFollow`, `ctl lyrics follow`) over the scroller.
  `lyric_follow_never_bounces_on_verse_change` (ignored, needs the
  renderer) checks the path frame by frame.
