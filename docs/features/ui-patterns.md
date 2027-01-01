# UI patterns and Iced 0.14 notes

App-wide visual rules and the Iced gaps we work around. Read before changing this area.
Design rules for new UI: `ui-design.md`.

## Visual rules

- Zero emoji in the app. **Lucide SVG icons only** (ISC, pinned 0.469.0,
  verbatim files in `crates/yutu-ui/assets/icons/`, see its README).
  Icon rule: hollow outline for **inactive** states, **filled** version
  for **active** states (e.g. heart vs heart-filled for liked); with no
  active/inactive distinction, prefer the filled version.
- Type sizes: page titles are `PAGE_TITLE` (28, bold), section and
  dialog titles `SECTION_TITLE` (18), switch labels 13, hints 12. No
  all-caps labels: YouTube Music's own go through `sentence_case`.
- One selected look: chips use `search_chip`, segmented choices
  `segment` in a `segment_group` (text-colored fill, window-colored
  label), pill-shaped and the same size in every picker. The Song /
  Video switch has the same shape on dark glass, over the art.
  The accent is for playback, the live song, switches and the main
  button of a dialog, never for status text, pins or plain icons.
  Errors and warnings use `warn_color()` (amber), so they never read as
  a selection. A secondary action beside a heading is a `quiet_button`.
- Release notes in the update dialog are Markdown (`release_notes.rs`,
  iced's `markdown` widget with our fonts and tokens), parsed once in
  `open_update_modal`, never in `view`; only http(s) links open.
- Copy: a one-sentence hint or status has no trailing period, and
  placeholders have no "…".
- One-line row titles end in "…" (`with_row_title_budget`,
  `with_column_title_budget`), never cut mid-letter.
- Row click rule (app-wide UI pattern, no exceptions for new lists):
  song rows play on **art click** (hover play overlay via
  `art_play_button`) **and title click** (`row_button` with
  `Message::PlayNow`), with **no separate play button** and no other
  inline action buttons than the like heart and a `⋮` menu button,
  both shown on hover only (a liked heart stays: `song_actions`,
  `coll_more`); every action lives in the right-click context menu,
  which the `⋮` opens. The queue panel's rows (queue and autoplay) show
  a remove `x` and the `⋮` in place of the duration on hover
  (`queue_row_end`, fixed width). Playlist rows add an album column
  (`row_album`) from `ROW_ALBUM_MIN_CONTENT` up. Cards behave the same
  (the whole card is the press target). Page headers (artist, album, playlist) end in one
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

- Sideways strips (`strips.rs`): every one goes through `strip_view`,
  its title row through `strip_controls` (or `shelf_header`), fed the
  same `Strip`. "More" is a `quiet_button`, the arrows are
  `icon_hover`: they show only when the items overflow, go dim at the end they point to, and move one page. Page
  starts are fixed (every screenful of whole items, then the end), so
  back retraces forward. The slide runs at 70% of the animation speed
  (`SLIDE_SPEED`), a jump with animations off. Each strip lights only
  its own scrollbar. The strip id names page and shelf: iced keeps scroll offsets by
  position, so `Keyed` drops them when the id changes.

## Selecting text

- Alt held alone + drag selects any text in a window, Ctrl+C (Cmd+C)
  copies it (`select_text.rs`, wrapped around every window in
  `view_for`). The press never reaches the widget under it. The
  selection outlives Alt; a plain press or Esc drops it, as does its
  text leaving the screen.
- It spans neighboring texts (lyrics lines) but stays in the scroll
  area it started in. Texts side by side join with a space, others with
  a line break. It copies what is shown, so a title cut with "…" copies
  cut.
- Rich text goes through `RichLine`, never iced's `rich_text` (which
  reports no text in 0.14, so it could not be selected).
- A new card or panel that floats over other text takes the `COVER`
  container id (`click_shield` already does), or the text under it
  could be picked through it.
- Out of reach: overlays (dropdown menus, tooltips) and canvas text (EQ
  labels, Winamp skins). Text inputs keep their own selection.

## Iced 0.14 notes

- Right-click: `mouse_area.on_right_press` + cursor tracking + frozen menu
  anchor; dismiss via scrim left-click or Esc; right-clicking another row
  moves the menu in one step (scrim sets no right-press handler).
- Search popup: its rows keep their hover while the popup freezes the
  rows behind it (`suggest` / `suggest-link` hover scopes). Right-click
  opens the menu above the popup; dismissing the menu keeps the popup,
  picking an action closes both.
- Context menu placement: cursor-anchored, clamped on screen, frozen on
  open. Menu and dialog cards go through `click_shield` so blank card
  areas never reach the dismiss scrim; song menus never offer Play now
  for the song already playing. Their header is `menu_header`: the
  title takes two lines at most, then "…".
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
  Queue and autoplay songs drag across: an autoplay song drops into
  the queue, a queued song (never the one playing, switch on) drops
  into autoplay; the other list opens a gap sized to what the held
  row's list gives back.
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
- Canvas paths cost memory: the first triangle mesh (any canvas
  `fill`/`stroke`/`fill_rectangle`) makes iced's wgpu renderer allocate
  a window-sized 4x MSAA buffer plus its resolve copy (~160 MB on a
  3600x2260 window) that it never frees. Shapes that are only rounded
  rectangles and circles paint as quads through `painted` (seek bar,
  live visualizer); a canvas that only handles events returns no
  geometry. Real canvas drawing stays for views opened on purpose (EQ
  graph, mini player ring, Winamp skin).
- GPU cover eviction: iced's image cache keeps a texture per decoded
  image (~1.2 MB per 544px cover) and only evicts undrawn ones in a
  frame where a new image arrives, so browsing cached art or idling
  pinned every cover seen. Every window draws a transparent pixel
  (`image_sweep.rs`, `view_for`) whose handle is replaced twice,
  `IMAGE_SWEEP_SECS` apart, after any message: covers off screen for a
  few seconds leave the GPU; an idle app stops ticking.
- Bundled font: Adwaita Sans is one variable file that declares
  Regular only, so Medium and Bold used to fall back to a system font.
  `bundled_fonts` (`fonts.rs`) registers a copy per weight. iced's
  `advanced-shaping` feature must stay on: its basic path spaces every
  weight like Regular. Code that measures text calls
  `ensure_bundled_fonts` first, or it measures the fallback font.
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
- Text buttons come from shared helpers, never a hand-set size or
  padding: `pill_button` and `icon_pill_button` on pages (`PILL_H`
  tall), `dialog_button` and `dialog_icon_button` in dialogs, Settings
  included (`DIALOG_BUTTON_H`), and `heading_button` (quiet, beside a
  heading). Labels are 13px in all of them.
- A dialog ends with `dialog_actions`: right-aligned, 16px below the
  content, secondary buttons first and the main one (`accent_button`)
  last. Its X is `dialog_close`.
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
