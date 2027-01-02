# Themes

> New to themes? Start with the step-by-step guide,
> [Creating a theme](CREATING_A_THEME.md). This page is the full
> reference.

yutu-mux ships a few built-in themes and reads your own from plain
text files. There is no in-app editor: a theme is a small TOML (or
JSON) file you write in any editor. The same file works on Linux,
macOS and Windows.

Pick a theme in **Settings > Appearance > Theme**. **Follow system**
switches between a light and a dark theme of your choice when your
OS changes mode.

## Built-in themes

Dark (default, the YouTube Music look), Light, Catppuccin Mocha, Catppuccin
Latte, Nord, Rose Pine, Tokyo Night, Gruvbox Dark, and Studio (an
example of the [style sections](#beyond-colors): square corners,
player bar on top, compact spacing, extra controls). Their files live in
[`crates/yutu-ui/assets/themes/`](../crates/yutu-ui/assets/themes/)
and are good starting points.

## Where theme files go

| OS | Folder |
|---|---|
| Linux | `$XDG_DATA_HOME/yutu-mux/themes/` (usually `~/.local/share/yutu-mux/themes/`) |
| macOS | `~/.local/share/yutu-mux/themes/` (or `$XDG_DATA_HOME/yutu-mux/themes/`) |
| Windows | `%APPDATA%\yutu-mux\themes\` |

**Open themes folder** in Settings creates and opens it. **Import
theme** copies a file you pick into it (after checking that it
parses) and selects it. Every `.toml` and `.json` file directly in the
folder is a theme; the file name (without extension) is its id.

The folder is re-read when you press **Reload themes**, run
`yutu-mux ctl theme reload`, or switch back to the app window, so you
can keep the file open in an editor and alt-tab to see changes.

A user file with the same id as a built-in (for example `nord.toml`)
replaces that built-in.

Limits: 64 KiB per file, 128 files. Files that cannot be used are
listed under the cards with the reason; the rest still load.

## Format

```toml
#:schema ./theme.schema.json
name = "Midnight"      # shown on its card (default: the file name)
base = "dark"          # "dark" or "light": fills every key you omit
accent_from_art = false

[colors]
window = "#0B0B12"
surface = "#161624"
text = "#E8E8F0"
accent = "#7C5CFF"
```

Every key is optional. Colors are `#RGB`, `#RRGGBB` or `#RRGGBBAA`.
Unknown keys are ignored with a warning, so a theme written for a newer
version still loads.

You rarely need many keys. Keys you leave out are **derived** from the
ones you set: set `window`, `text` and `accent` and you get matching
surfaces, hovers, borders and muted text. A key you set always wins
over derivation.

`on_accent` (glyphs drawn on the accent) is always kept readable: when
it has less than 3:1 contrast against `accent`, black or white is used
instead and the file gets a warning.

### Color keys

Besides `name`, `author` (shown on its card), `base`, `accent_from_art`
and `[colors]`, a theme can name a Winamp skin with
`skin = "file.wsz"` (see Winamp skins below) and the picture its card shows in Settings with `preview = "file.png"`
(without one the card draws the theme's colors).

| Key | Used for | Dark | Light |
|---|---|---|---|
| `window` | app background | `#0A0A0A` | `#F0F0F2` |
| `panel` | sidebars, drawers | `#121212` | `#FAFAFB` |
| `surface` | cards, Now Playing sheet | `#181818` | `#FFFFFF` |
| `surface_hover` | card and row hover | `#282828` | `#ECECEE` |
| `surface_active` | active nav row, focused field | `#2A2A2A` | `#E4E4E7` |
| `inset` | segmented pickers (EQ presets) | `#161616` | `#F3F3F5` |
| `field` | text inputs, secondary buttons | `#222222` | `#F2F2F4` |
| `field_hover` | secondary buttons hovered | `#333333` | `#E6E6E9` |
| `menu` | text field context menu | `#242424` | `#FFFFFF` |
| `outline` | borders, slider rails, seek track | `#3A3A3A` | `#D2D2D6` |
| `outline_strong` | focused borders | `#6E6E6E` | `#9A9AA0` |
| `text` | titles, icons | `#FFFFFF` | `#121214` |
| `text_body` | plain labels | `#E6E6E6` | `#1E1E22` |
| `text_muted` | secondary text, idle icons | `#B3B3B3` | `#5C5C63` |
| `text_disabled` | disabled entries | `#6E6E6E` | `#A8A8AE` |
| `placeholder` | input placeholders | `#9A9A9A` | `#6E6E75` |
| `accent` | active controls, the live song | `#FF0033` | `#E0002D` |
| `accent_hover` | accent under the pointer | `#FF3366` | `#FF0033` |
| `on_accent` | glyphs on the accent | `#FFFFFF` | `#FFFFFF` |
| `handle` | slider, toggle and seek knobs | `#FFFFFF` | `#FFFFFF` |
| `handle_edge` | knob outline | transparent | `#9A9AA0` |
| `scrim` | dim behind dialogs and drawers | `#0000008C` | `#00000059` |
| `shadow` | drop shadows | `#000000` | `#00000080` |
| `player_bar` | player bar background | `panel` | `panel` |
| `play_button` | the player bar's play button | `accent` | `accent` |
| `on_play_button` | glyph on the play button | `on_accent` | `on_accent` |

Derived when omitted (from the keys in brackets): `surface` (window,
text), `panel` and `inset` (window, surface), `surface_hover`,
`surface_active`, `field`, `field_hover`, `menu`, `outline`,
`outline_strong` (surface, text), `text_body`, `text_muted`,
`text_disabled`, `placeholder` (text, surface), `accent_hover` and
`on_accent` (accent), `handle_edge` (an outline only when the knob
has less than 3:1 contrast with `panel`), `player_bar` (panel),
`play_button` (accent, and it follows the album art accent too),
`on_play_button` (kept readable on `play_button` like `on_accent`).

### Readability

Every theme is checked for contrast (WCAG ratios), and colors that
fall short are moved toward white or black just enough to pass, so a
theme can never make text unreadable:

| Role | Minimum |
|---|---|
| `text`, `text_body` | 7:1 on `panel` and `surface`, 4.5:1 on `window`, `surface_hover`, `field` |
| `text_muted` | 4.5:1 on `window`, `panel`, `surface` |
| `placeholder` | 4.5:1 on `field` |
| `text_disabled` | 2:1 on `menu` (faint on purpose) |
| `accent` | 3:1 on `window`, `panel`, `surface` |
| `on_accent` | 3:1 on `accent` (black or white) |

A color you set yourself that had to move gets a warning in the log
(and `ctl theme`), so you can pick a better one. Over cover art (Now
Playing, album and playlist headers) the backdrop veil also thickens
for bright or dark covers, keeping text at 7:1 on the art.

Content drawn over cover art (the hover play icon, the mini player's
glow) stays white in every theme: it sits on the art, not on a theme
surface.

### Accent from album art

`accent_from_art = true` makes the theme take its accent from the
playing song's cover (the most vivid common color, adjusted so it
always reads on `window`). The **Accent color from album art** switch
in Settings, or `yutu-mux ctl theme art on|off`, overrides the theme's
choice.

## Beyond colors

A theme can also change shapes, the font, the background, the layout
and which controls the player bar has. Every section and key is
optional: leave one out and the app keeps its own look for it. Values
that cannot be used are skipped (listed under the theme cards), the
rest of the theme still applies.

```toml
[shape]
radius = 2          # one radius for everything, or per part:
# button = 20       # round buttons (20 keeps them circles)
# card = 8          # cards, rows, the player bar
# panel = 12        # side panels
# field = 20        # search and text fields
# art = 0           # album art and thumbnails
# menu = 8          # right-click menus
border = 1          # outline around panels, cards and the bar (0 to 4)
shadows = false     # drop shadows under floating panels and menus

[font]
family = "Inter"    # an installed font
# file = "MyFont.ttf"  # or a .ttf / .otf file in the themes folder
                       # (a list of up to 4: one file per weight)
heading_size = 1.3  # page and section titles, 1 is the app's size (0.8 to 1.8)
heading_weight = 700  # 100 to 900

[images]
background = "wallpaper.jpg"  # .png / .jpg / .webp in the themes folder
background_dim = 0.4          # window color over it, 0 to 1
icons = "my-icons"            # folder of .svg icons in the themes folder

[layout]
player = "top"      # player bar: "bottom" (default) or "top"
library = "right"   # library panel side: "left" (default) or "right"
density = "compact" # spacing: "flush", "compact", "normal" (default), "roomy"
glow = 0.3          # colors glowing behind pages, 0 to 1.5 (1 by default)
cover_backdrop = 0.7  # the playing song's cover, blurred behind the whole
                      # window, 0 (default, none) to 1
panel_opacity = 0.4   # how solid the side panels are, 0 to 1 (default)
panel_blur = 24       # blur what shows through them, in pixels (0 to 64)
menu_opacity = 0.7    # popup menus too, 0.4 to 1 (default)
menu_blur = 24

[glow]                # the gradient behind pages
colors = ["#FF6A00", "#C2185B", "#1E88E5"]  # 1 to 5
style = "linear"      # or "radial" or "conic"
angle = 30            # degrees: 0 runs right, 90 down
center = [0.5, 0.0]   # middle of a radial or conic one, 0 to 1 across and down
position = "top"      # or "bottom" or "full": the whole window
height = 400          # of a top or bottom one, in pixels (80 to 2000)
pages = "home"        # or "all": every page, in place of its cover's colors
now_playing = false   # true: behind Now Playing too
fixed = false         # true: stays while the page scrolls

[player_bar]
seek = "edge"       # a thin line along the bar's top edge (default),
                    # or "center": under the center group, or "top": across the bar,
                    # or "above": a short one over the center group
play = "plain"      # "filled" (default) or "plain": a bare symbol
song = "card"       # "plain" (default) or "card": a tinted card behind the song
left = ["art", "title", "like"]
center = ["shuffle", "prev", "play", "stop", "next", "repeat"]
right = ["queue", "volume", "mini_player", "lyrics"]
floating = true     # pages scroll under the bar (default)
opacity = 0.85      # how solid the bar is, 0.2 to 1 (0.6, or panel_opacity)
blur = 24           # blur what shows through it, in pixels (0 to 64)
seek_color = "#FFFFFF"  # the played part (default: the accent)
seek_height = 5     # thickness of the seek line, in pixels (1 to 12)
seek_knob = false   # the seek line's round handle (true by default)

[controls]          # fills: a color, or "none"
nav_selected = "#FFFFFF"
button_hover = "#FFFFFF1A"
card = "none"

[backdrop]          # the cover's colors behind pages and Now Playing
blur = 80           # pixels, 20 to 200 (left out: the app's soft wash)
saturation = 1.25   # 0 to 3, 1 is the cover's own
brightness = 0.7    # 0.1 to 2
veil = 0            # how much of the window color covers it, 0 to 1
moving = false      # soft lights drifting over it (true by default)

[now_playing]
cover_side = "left" # or "right": the lyrics on the left
cover_radius = 600  # the big cover's corners (0 to 600, this is a circle)
cover = 400         # largest cover beside the lyrics, in pixels (160 to 1200)
info = false        # title and artist under the cover (true by default)
tabs = "bottom"     # lyrics / comments / related: "top" (default) or "bottom"
backdrop = 0.3      # the cover's colors behind the page, 0 to 1 (0.7)

[lyrics]
size = 1.2             # all lyrics text, 1 is the app's size (0.5 to 2.4)
active_scale = 1.15    # the current line next to the others (1 to 1.6)
active_color = "#FFFFFF"
color = "#C8C8D0"      # the other lines
align = "left"         # "left", "center" or "right"
```

### Shapes

Radii are pixels (0 to 32). `radius` sets every part at once (buttons
and fields keep their round shape until it is smaller). Song art is
square by default; `art = 6` rounds it.

### Font

A theme font wins over the Font setting while that theme is active. `file` names a font file
next to the theme; the family inside it is used. A list
(`file = ["Mine-Regular.ttf", "Mine-Bold.ttf"]`) gives one file per
weight.

### Background picture and icons

The picture fills the window behind the content, cropped to fit, under
a veil of the theme's `window` color (`background_dim`, 0.4 by
default) so text stays readable. The panels, cards and player bar keep
their colors: lower `layout.panel_opacity` to let the picture show
through the side panels and the player bar, and give `surface` some
transparency (`"#151A21CC"`) for the cards.

`icons` points at a folder of `.svg` files named like the app's icons;
each replaces the one with its name, the rest stay as they are.
Single-color icons drawn with `currentColor` take the theme's colors.
Names: `play`, `pause`, `skip-back`, `skip-forward`, `shuffle`,
`repeat`, `repeat-1`, `square` (stop), `heart`, `heart-filled` (liked),
`volume`, `volume-x`, `mic-vocal` (lyrics), `queue`, `radio`,
`picture-in-picture-2` (mini player), `search`, `house`, `library`,
`settings`, `menu`, `plus`, `x`, `music`, `ellipsis-vertical` (menus), `chevron-left`,
`chevron-right`, `panel-left`, `panel-right` (and the rest of the
names in `crates/yutu-ui/src/icons.rs`). Limits: 256 icons of 256 KiB,
a 16 MB picture, an 8 MB font.

### Layout

- `player = "top"` puts the player bar above everything.
- `library = "right"` swaps the side panels: the library on the right,
  the queue on the left. Hovering a window edge opens the panel on that
  side, and on small windows the header's drawer buttons follow.
- `glow` is how strong the colors behind pages are; 0 turns them off.
- `cover_backdrop` puts the playing song's blurred cover behind the
  whole window, in place of the page glow and the background picture;
  it is darkened (or lightened) as far as the text needs. Pair it with
  `panel_opacity` so the cover shows through the panels too.
- `density` changes the space around the window's main parts;
  `flush` has none, so panels meet edge to edge.

### See-through parts

`opacity` and `blur` of the player bar, and `panel_opacity` /
`panel_blur` and `menu_opacity` / `menu_blur` in `[layout]`, make frosted
glass: the lower the opacity, the more shows through; the higher the
blur, the softer it is. Text over them keeps the theme's colors, so stay
above 0.3 over pictures.

### Glow

`[glow]` replaces the gradient behind pages. Without `colors` the other
keys shape the app's own. Its strength is `layout.glow`. Pages with a
cover (albums, playlists, artists) keep their cover's colors unless
`pages = "all"`. `cover_backdrop` hides it.

### Backdrop

`[backdrop]` is how the song's cover is drawn behind the Now Playing
page, album pages and, with `layout.cover_backdrop`, the whole window.
A theme's own `blur` keeps the cover's shapes; without it the app uses
its own wash of color. The cover still gets darker (or lighter) than
you ask for where text would not read.

### Buttons, rows and cards

`[controls]` sets fills, each a color (with transparency if you like)
or `"none"`. What you leave out keeps the app's own:

| Key | What |
|---|---|
| `button_hover` | Icon buttons under the pointer |
| `play_hover` | The player bar's play button under the pointer |
| `row_hover` | Songs and list rows under the pointer |
| `card`, `card_hover` | Cards, at rest and under the pointer |
| `nav_hover`, `nav_selected` | Home, Explore and the other pages in the side panel |
| `chip`, `chip_hover`, `chip_selected` | Filter chips |

Labels on a selected fill turn black or white when the theme's text
would not read there; any other fill the text does not read on is
ignored with a warning.

### Player bar

Three groups, left to right. The seek bar is a thin line along the
bar's top edge, without times (`time` in a group shows them).
`seek = "center"` puts it under the center group, `"top"` across the
whole bar above the groups. `seek = "above"` puts the time and
a short line over the center group. Pages scroll under the bar and show
through it, blurred; `floating = false` ends them above it and
`opacity = 1` makes it solid. Now Playing and the side panels always
end above it. The center group's song card is for wide bars: the
narrowest one stays the app's. Each name is a control the app already has, placed once:

| Name | Control |
|---|---|
| `art`, `title` | Cover; song title and artist |
| `time` | Position and length, `1:07 / 6:31` |
| `like` | Add to / remove from Favorites |
| `shuffle`, `prev`, `play`, `next`, `repeat` | Transport (`play` is always kept) |
| `stop` | Stop playback |
| `volume` | Volume button: click mutes, hover shows the slider above it |
| `cast` | Play on a speaker (speaker picker) |
| `mini_player` | Open the mini player |
| `lyrics` | Now Playing (lyrics) |
| `queue` | Show or pin the queue panel |
| `radio` | Song radio from the playing song |

A group you leave out keeps its usual controls (minus any you placed
elsewhere). On a small window a busy group drops its last controls
until it fits (never play, the art or the title), and the narrowest
stacked bar shows only the default controls you kept.

### Now Playing

`[now_playing]` changes the page with the cover beside the lyrics; the
stacked one on narrow windows always shows the song's title. `cover`
is a limit: a small window still shrinks it.

### Lyrics

`[lyrics]` changes the synced lyrics in Now Playing and the Lyrics
page (the mini player only follows `glide_ms`):

| Key | What | Default |
|---|---|---|
| `size` | Text size, times the app's (0.5 to 2.4) | 1 |
| `active_scale` | Current line's size next to the others (1 to 1.6) | about 1.18 |
| `weight`, `active_weight` | Font weight, 100 to 900 | 500, 700 |
| `color`, `active_color` | Other lines, current line | the theme's `text` |
| `opacity`, `far_opacity` | Lines next to the current one, lines further away (0.15 to 1) | 0.72, 0.5 |
| `sung_opacity` | Lines already sung (0 hides them while the lyrics follow the song) | like the others |
| `blur` | Blur of the lines around the current one, in pixels (0 to 6) | 0 |
| `rest_opacity` | Words of the current line not sung yet | 0.45 |
| `spacing` | Pixels between lines (4 to 96) | 40 |
| `align` | `left`, `center` or `right` | by page |
| `glide_ms` | Scroll time between lines (100 to 2000) | 450 |
| `font_family`, `font_file` | A font for the lyrics only, like `[font]` | the app's font |

## Better Lyrics themes

Themes made for the [Better Lyrics](https://github.com/better-lyrics/better-lyrics)
browser extension can be imported:

- **Settings > Appearance > Better Lyrics** shows the themes of its
  store, with a search; a click downloads and applies one.
- **Import theme** also takes a theme's `.css` or `.rics` file.
- `yutu-mux ctl theme store` and `yutu-mux ctl theme import <file>`.

The result is a normal theme file (`better-lyrics-<name>.toml`, plus
its picture and fonts) in the themes folder, yours to edit. Importing
it again replaces it.

Those themes are stylesheets for a web page, so only what has a
counterpart here is converted: colors, corner radii, fonts, the
background picture, the previous and next icons, the player bar (with
YouTube Music's own arrangement as the starting point), the Now
Playing page, the picture behind it (blur, saturation, brightness),
hover and selected fills, and the lyrics look (size, weight, colors,
opacity, blur, spacing, side, scroll time). Cast and the mini player
stay in the bar even though the web page has no such buttons. Glow,
gradients, shaders, blurred glass, per-letter animation and per-singer
colors are left out. A theme made only of those is refused.

Pictures and fonts are downloaded only from Google Fonts, jsDelivr and
GitHub; an import without them still works. Fonts apply at the next
start.

## JSON themes

JSON files load too: `base` plus `colors` with the same key names.
The `secondary`, `dim` and `overlay` keys map to `text_muted`,
`text_disabled` and `scrim`; `danger`, `warning` and `tint` are
accepted and ignored.

```json
{ "base": "dark", "colors": { "accent": "#1DB954", "secondary": "#A0A0A0" } }
```

## Winamp skins

Classic Winamp 2 skins (`.wsz`, e.g. from
[skins.webamp.org](https://skins.webamp.org)) work as themes:

- **Import theme** accepts a `.wsz`: it is copied into the themes
  folder with a generated `.toml` beside it (the skin's colors, ready
  to tweak). A `.wsz` dropped straight into the folder works too.
- **Settings > Appearance > Winamp skins** browses and searches the
  [Winamp Skin Museum](https://skins.webamp.org); a click downloads and
  applies a skin.
- The whole app takes the skin's colors: its playlist colors
  (`pledit.txt`) become the surfaces and text, the main window's tone
  the background, its most vivid playlist or visualizer color the
  accent. The readability rules above still apply.
- The mini player becomes the skin's classic 275x116 window: title
  marquee, time, play state, seek bar, volume, transport buttons,
  shuffle and repeat all work. Drag it by the title bar. Close closes
  the mini player; minimize and eject bring back the full app. The
  window takes the skin's shape (`region.txt`) on Linux and macOS.
- The main window's EQ and PL buttons show the skin's equalizer
  (On, Presets, the preamp and the 10 bands drive the app's EQ) and playlist (the
  queue: double-click plays a song, Rem removes the selected one, Sel
  selects the current one, the wheel scrolls) windows, stacked below
  it like Winamp 2.
- While you drag a slider, the title area shows what it sets, like
  Winamp: `VOLUME: 48%`, `SEEK TO: 1:23/3:48 (36%)`,
  `EQ: 250HZ +3.0 DB`, `PREAMP: -2.0 DB`.
- The visualizer box shows a live spectrum analyzer (19 bars with
  falling peaks, in the skin's visualizer colors) while music plays,
  with the mpv backend (the rodio fallback cannot measure).
- Each window's shade button collapses it to a thin strip (Winamp's
  windowshade, the main strip keeps a small analyzer); clicking the
  time shows the remaining time; the
  clutter bar's D toggles 1x / 2x, O and I (like Options, List, Add
  and eject) bring back the full app.
- Drag the mini player's bottom-right corner to resize it (1x to 4x,
  keeping the skin's shape; 2x by default), or use
  `yutu-mux ctl theme size 1.5`.

Any theme can use a skin with `skin = "file.wsz"` (a file name in the
themes folder, never a path). Only classic skins are supported:
modern `.wal` skins are not. Clicking the visualizer (Winamp's
oscilloscope mode), balance, Auto, the clutter bar's V and the playlist's Misc menu have no matching
feature in the app and do nothing. Skins are read with size limits (8 MB
file, 32 MB unpacked).

## Editor completion

[`theme.schema.json`](theme.schema.json) describes the format. Editors
with TOML schema support (Taplo, VS Code's Even Better TOML) pick it up
from a `#:schema ./theme.schema.json` first line when the schema sits
next to your theme (copy it into the themes folder), or from its URL.

## Control socket

```sh
yutu-mux ctl theme                 # themes, picks, failures (JSON)
yutu-mux ctl theme set nord        # or: theme set system
yutu-mux ctl theme reload
yutu-mux ctl theme art on
yutu-mux ctl theme store           # Better Lyrics themes
yutu-mux ctl theme skins zelda     # search the Winamp Skin Museum
yutu-mux ctl theme size 2          # Winamp skin mini player scale (1 to 4)
```
