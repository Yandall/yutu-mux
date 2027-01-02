# Layout and Now Playing

Window layout modes, Now Playing fullscreen, tabs, live visualizer. Read before changing this area.

## Layout modes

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
  headers stack < 560, Now Playing
  two-column once art + lyrics fit (`NP_TWO_COL_MIN_CONTENT`, body
  height `NP_TWO_COL_MIN_BODY_H`) (hero and provider stepper fixed, only
  the lyrics scroll; grows with `np_scale`), Wide caps the body at seven whole strip
  cards (`CENTER_MAX_W_WIDE`). Row
  titles ellipsize to a per-frame char budget (`row_title_chars`).
  Player bar: title and artist one line each, cut to the measured room
  (`fit_lines`, never wrapped), the heart and menu right beside them;
  the time goes before the title gets short; the right group never shrinks below its
  buttons; volume is one button whose vertical slider card floats
  above it (`volume_popup.rs`: hover/press opens, a click mutes /
  unmutes, leaving or Esc closes, never mid-drag). Snapshot widths
  cover every bar mode.

## Now Playing fullscreen

- **Now Playing fullscreen** (`np_fullscreen`, `ToggleNpFullscreen`,
  header top-right button, `f` / F11, `ctl fullscreen`): one layout
  tree at every step (never a separate fullscreen view: a swap resets
  the lyrics scroll). `np_fs_anim` glides 0..1 and `np_chrome()` slides
  panels, header and player bar off their window edges through
  `reveal` (`reveal.rs`) while geometry (`center_width`, `np_body_h`,
  `content_cap`) follows it. The window goes fullscreen at once on
  entry; on exit the chrome slides back first, then `sync_np_window`
  restores the window. The hover player bar (`np_fs_bar`) slides up
  from the bottom edge and stays while its volume card is open
  (`volume_popup_open`, the card floats above the reveal band). Esc leaves fullscreen before closing the
  drawer; anything that closes the drawer leaves fullscreen.
  Fullscreen (this or the music video's) while playing keeps the
  screen on (`sleep_guard::set_fullscreen`, after every update; the
  guard thread adds a display hold to the sleep hold, same grace).

## Now Playing tabs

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
  With two columns Up next, Comments and Related run to `NP_TAB_EDGE`
  from the sheet's right edge (`np_tab_col_w`); only the lyrics keep the
  `NP_EDGE_GAP` margin.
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

## Live song visualizer

- **Live song visualizer** (`live_vis.rs`): the live song's art dims
  under small white bars wherever it shows (`live_art`: song cards,
  `art_play_button` rows, playlist/history rows, the top search result;
  hover keeps the play overlay); the album page's live row shows accent
  bars in place of its number. Decorative (no audio read). One clock
  (`live_vis_t`) ticks only while the last main frame drew one
  (`live_vis_drawn`, reset in `view`) and the song plays, like the lava
  lamp; paused, the bars rest. New song art sites use `live_art`.
