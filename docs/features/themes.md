# Themes and Winamp skins

Theme data, tokens, style sections, classic skins. Read before changing this area.

## Default theme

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

## Themes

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
  `seek = edge` (the default) is a thin line without a knob on the bar's
  top edge (`edge_bar`, it follows the rounded corners) whose height
  leaves `player_zone_h`, `top` moves the seek row above the groups, `above` is the time and a short line over the
  controls. `player_bar.floating` (`player_floats`, the default): the bar moves to the
  top layer of `main_base`'s Stack and everything but the pages keeps
  `floating_bar_h()` free under it, pages in their bottom padding.
  `[controls]` fills go through `or_fill` in the shared style functions
  and `nav_fg` / `label_on` pick their labels. `[backdrop].blur` decodes
  covers at `ART_BLUR_SHARP_PX`; a new picture look clears the decoded
  ones (`same_picture`), `moving = false` stops the lava, and the
  contrast floor still wins over `veil`. `[now_playing]` lands in `Tokens.now_playing`: read
  it through `np_shows_info`, `np_tabs_below` and `np_art_size`. Titles
  go through `section_title_size()` / `page_title_size()` and
  `heading_font`. Theme font files hold few weights and the text engine
  falls back to another family for a missing one: every weight passes
  `held_weight`. Palette keys
  `player_bar` / `play_button` / `on_play_button` default to panel /
  accent / on_accent (a play button the theme does not set follows the
  art accent too). `density = flush` is zero gaps. User guide:
  `docs/CREATING_A_THEME.md` (its TOML blocks must parse warning-free,
  `creating_a_theme_guide_examples_parse_cleanly`).
  Files (`theme_assets.rs`) are bare names in the themes folder,
  read capped, once per path + mtime: background (`window_background`),
  icon folder (`icon_override`, thread-local), fonts saved as the
  `theme_font` / `theme_lyrics_font` prefs (`file:` paths, one per
  line) for the next start's first frame. Fonts change while the app
  runs: `use_fonts` registers the files with the text engine and swaps
  `Fonts` (`set_fonts`, read by `body_font` and friends; per thread in
  tests), and the vendored renderer's `set_default_font` covers text
  that names no font. Any cache of measured text must key on the
  `iced::Font`.
  The live song uses `tk().playing`: the accent, or the base palette's
  when the theme's accent looks like its text, so it always stands out. `[lyrics]` lands in `Tokens.lyrics` (`LyricsLook`): read
  it only through `verse_style`, `lyric_color`, `lyric_rest_color`,
  `lyric_font`, `lyric_row_spacing` and `lyrics_align`. `blur` draws a
  line as several faint copies (`blur_text.rs`, iced cannot blur text);
  blur and hidden sung lines pause while scrolled by hand.
  `YUTU_SNAPSHOT_THEME_DIR` renders a themes
  folder in the layout snapshots.

## Glass and glow

- **Glass** (`glass.rs`): the player bar, side panels and menus are drawn
  over a blurred copy of what is already on the frame (`Glass`: blur,
  tint, border; `player_bar_glass`, `panel_glass`, `menu_glass`). It is a
  wgpu primitive: copy the frame, shrink, blur twice, draw back with
  rounded corners. The window surface needs `COPY_SRC` for that (vendored
  `iced_wgpu`); where it is missing, or on the software renderer, the box
  is a nearly solid fill. Each `Pane` keeps its textures, so one box uses
  one `Pane`. The container inside must not paint its own fill
  (`player_bg` / `sidebar_bg` go clear).
- **Glow** (`[glow]`, `theme_glow` in `home_backdrop.rs`): a theme's own
  gradient is rendered once per look (`sync_theme_glow`) and served by
  `page_glow` / `np_glow`; the app's own gradient stays when the section
  changes nothing.

## Theme cards

- **Settings, Appearance** (`theme_grid.rs`, `ThemeGridMsg`): one grid
  over three lists (`ThemeList`): installed themes, the Better Lyrics
  store, the Winamp Skin Museum (`yutu_core::skin_museum`). Two rows,
  then Show more. The search filters the first two here; the museum is
  searched by its server after `SEARCH_PAUSE`, pages by offset, and a
  stale answer is dropped by number. Cards and pictures on their way are
  skeletons (`theme_card_skeleton`, `theme_grid_pending` keeps the pulse).
  Imports write the store's authors as the file's `author`.
- `theme_grid_task` asks for what the cards on show miss (list, next
  page, pictures) and is the only place that does: nothing while
  Settings is closed, nothing online while Installed is picked. Closing
  Settings resets the grid and drops the pictures.
- Pictures: the theme's `preview` file, a skin's own windows, else
  `theme_sketch` from its colors. Online ones are cut to 16:10, kept as
  a small JPEG in the artwork cache (one day) and saved beside the
  theme on import.
- Follow system is a switch; while it is on the cards set one half of
  the pair (`slot_light`) and an import goes to the half its base fits
  (`use_theme`). Turning it on or off keeps the theme in use.
- `live_pictures_load` (ignored, network) loads every store picture.

## Better Lyrics themes

- **Conversion** (`yutu_core::better_lyrics_theme`, stylesheet reader
  in `theme_css.rs`): CSS or RICS in, an ordinary theme `.toml` out
  (`convert` -> `Draft` -> `to_toml`), so nothing at runtime knows
  about Better Lyrics. Values that cannot be worked out are left out,
  never guessed; a stylesheet with nothing usable is refused. A font
  set only on the lyrics stays a lyrics font. Every result starts from
  YouTube Music's own arrangement (bar groups, edge seek line, title
  sizes), and from the extension's own lyrics (Satoshi, 3rem), because
  that is the page those themes restyle. Window-relative sizes are read
  for a 1920x1080 window.
- The bar always keeps cast and the mini player, which the web page does
  not have; shuffle and repeat sit where the page has them.
- Fonts a theme only names come from Google Fonts or Fontshare
  (`library_faces`, first three families).
- **Cover behind the whole window** (`layout.cover_backdrop`,
  `window_cover`): replaces the page glow and its lava, and a fully open
  Now Playing sheet goes clear so the picture has no edges. The veil
  keeps `BACKDROP_TEXT_CONTRAST`. Imports set it when the page or the
  player bar lets the cover through.
- To compare with a store screenshot: `YUTU_THEMES_OUT=<dir>` with
  `live_store_themes_convert`, then `layout_snapshots` with
  `YUTU_SNAPSHOT_THEME_DIR`, `YUTU_SNAPSHOT_THEME`,
  `YUTU_SNAPSHOT_COVER=<picture>` and `YUTU_SNAPSHOT_AT=9`.
- The extension is GPLv3: only its format is read. Never copy its code
  or ship its themes; tests use synthetic CSS.
- Everything downloaded is untrusted: size caps, no redirects, assets
  only from the host allowlist, file names checked again before
  writing (`save_imported_theme`).
- **UI** (`yutu-ui/src/better_lyrics_themes.rs`, `StoreThemeMsg`): the
  list is fetched when its cards are picked or `ctl theme store` asks,
  kept for the session; a newer import (museum skins share the counter)
  makes an older answer stale. `.css` / `.rics` in Import theme take
  the same path.
- `live_store_themes_convert` (ignored, network) converts the whole
  store: run it after touching the reader.

## Windows backdrop

- **Window backdrop** (`yutu_core::backdrop`, `yutu-ui/src/backdrop.rs`,
  `yutu_desktop::windows_window::apply_backdrop`): Windows only, the
  Appearance setting (hidden elsewhere) and `ctl theme backdrop
  <off|mica|mica-alt|acrylic>`, saved as the `window_backdrop` pref,
  off by default. iced 0.14 draws Windows windows through a DX12
  swapchain made from the HWND, which is always opaque; the vendored
  `iced_wgpu` (`vendor/iced_wgpu`, `[patch.crates-io]`) builds it from
  a DirectComposition visual instead (`DxgiFromVisual`, the only DX12
  surface with alpha) with premultiplied alpha (its PostMultiplied is
  DXGI straight alpha, which flip swapchains reject: "Invalid surface"
  panic at launch). That surface is opt-in, decided once at launch from
  the saved pick (`startup_composition_surface`, iced_wgpu's
  `use_composition_surface`): with the default (off) Windows runs stock
  iced; a pick made later shows Relaunch now (`backdrop_needs_relaunch`)
  and DWM is not asked until then. `WGPU_DX12_PRESENTATION_SYSTEM`
  overrides both ways. The main window is created `transparent` only
  with that surface. Frames
  stay opaque until DWM accepts the material (`DWMWA_SYSTEMBACKDROP_TYPE`,
  Windows 11 22H2+, frame extended over the client area,
  `DWMWA_USE_IMMERSIVE_DARK_MODE` from the theme's light flag);
  only then (`Message::BackdropApplied`) the main window gets the
  `BACKDROP_THEME` name, the daemon style (`window_style`) clears it
  see-through and `window_fill` / `panel_fill` / `player_bar_fill`
  thin the window, docked panels and player bar (`backdrop_alphas`:
  the window keeps no veil so it matches the bare material of the
  title bar; panels keep half, a bit more on Acrylic). The page glow and a theme
  background picture yield to the backdrop. Floating panels, menus,
  dialogs, cards and music video full screen stay opaque. winit leaves
  the GDI redirection surface unpainted (it showed as a light gray
  sheet over the material): while live, `apply_backdrop` gives the
  window class a black brush, see-through under the extended frame. A refusal keeps the opaque look and Settings shows the
  version note. Asked again on main window reopen and light/dark
  switches (`backdrop_sync`), never per frame. The mini player is
  unchanged (still opaque on Windows).

## Winamp skins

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
  PCM, so mpv `af` ends with a lavfi graph (`meter_filter`)
  that bandpasses a mono copy into `SPECTRUM_BANDS` (19) channels
  merged beside the real pair, one `astats` tags each band's level,
  `pan` drops the bands (audio untouched, forced stereo). Read as
  `af-metadata/yutumeter` (`spectrum_db`, channels 3..) on a 40ms
  tick only while the classic player plays (`classic_vis_running`);
  bars jump up, fall `VIS_FALL`, peaks float down. The graph costs
  CPU on every audio frame, so it is only in the chain while the
  classic mini player is open (`set_meter`, synced in `update`). A
  graph that fails to build kills mpv's audio: keep to core FFmpeg filters and keep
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
