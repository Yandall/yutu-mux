# Creating a theme

This guide walks you through making your own yutu-mux theme, from a
first color change to a custom layout. You only need a text editor.
A theme is one small text file, and the same file works on Linux,
macOS and Windows.

Every option is listed in the [theme reference](THEMES.md). This page
shows how to use them, one step at a time.

## 1. Open the themes folder

In yutu-mux, go to **Settings > Appearance** and press **Open themes
folder**. It opens in your file manager (and is created if it does not
exist yet):

| OS | Folder |
|---|---|
| Linux | `~/.local/share/yutu-mux/themes/` |
| macOS | `~/.local/share/yutu-mux/themes/` |
| Windows | `%APPDATA%\yutu-mux\themes\` |

Everything for your theme goes in this folder: the theme file and any
picture, icon folder or font it uses.

## 2. Create the theme file

Create a new text file in that folder named, for example,
`my-theme.toml`. The file name (without `.toml`) is the theme's id:
use lowercase letters, numbers and dashes. Do not reuse a built-in's
name (`dark`, `light`, `nord`, ...) unless you want to replace that
built-in.

Paste this in and save:

```toml
name = "My theme"
base = "dark"

[colors]
accent = "#8B5CF6"
```

- `name` is what its card in Settings shows.
- `base` is `"dark"` or `"light"`: the starting point. Every color you
  do not set comes from it.
- `accent` is the color of active buttons, sliders and the playing song.

## 3. Pick it

Back in **Settings > Appearance**, press **Reload themes**, then choose
**My theme** in the **Theme** list. The accent turns purple.

From now on you can keep the file open in your editor: save it, switch
back to the yutu-mux window, and the change shows right away (the app
re-reads the folder when its window gets focus).

## 4. Change the main colors

Colors are hex codes: `#RRGGBB`, or `#RRGGBBAA` for see-through colors
(`AA` is the opacity, `00` invisible to `FF` solid). A good order to
work in:

```toml
[colors]
window = "#14121F"      # the app background
panel = "#1C1930"       # side panels (library, queue)
surface = "#24203B"     # cards and rows
text = "#F2F0FF"        # titles and icons
text_muted = "#B4AED6"  # secondary text
accent = "#8B5CF6"
```

You rarely need more: hover colors, borders, input fields and the rest
are worked out from these. If something still looks off, set that one
key too; the full list is in
[Color keys](THEMES.md#color-keys).

Text stays readable on its own: if a text color is too close to its
background, yutu-mux adjusts it and lists the change under the theme
picker. Pick a stronger color there to get exactly the shade you want.

## 5. Shape the corners

```toml
[shape]
radius = 4        # corner roundness for everything (0 = square)
border = 1        # a thin outline around panels and cards (0 = none)
shadows = false   # no drop shadows under menus and floating panels
```

Want only some parts changed? Use `button`, `card`, `panel`, `field`,
`art` or `menu` instead of `radius`, for example `art = 8` for rounded
album covers.

## 6. Rearrange the window

```toml
[layout]
player = "top"       # player bar at the top ("bottom" is the default)
library = "right"    # library panel on the right, queue on the left
density = "compact"  # less space between parts: "flush", "compact",
                     # "normal" (default) or "roomy"
cover_backdrop = 0.7 # the song's blurred cover behind the whole window
panel_opacity = 0.4  # let it show through the panels and the player bar
panel_blur = 24      # like frosted glass
```

The colors glowing behind pages can be your own too:

```toml
[glow]
colors = ["#FF6A00", "#C2185B", "#1E88E5"]
style = "radial"     # or "linear" or "conic"
position = "full"    # the whole window ("top" is the default)
pages = "all"        # not only Home
```

The [reference](THEMES.md#glow) has the rest: angle, center, height.

## 7. Choose the player bar's controls

The player bar has three groups: `left`, `center` and `right`. List the
controls you want in each, in order:

```toml
[player_bar]
left = ["art", "title", "like"]
center = ["shuffle", "prev", "play", "stop", "next", "repeat"]
right = ["queue", "volume", "lyrics"]
seek = "center"   # or "top": across the whole bar, or "above": over the center group
                  # (left out: a thin line on the bar's top edge)
# play = "plain"  # the play button as a bare symbol
# song = "card"   # a tinted card behind the song
# floating = false  # pages end above the bar
# opacity = 1     # a solid bar
# blur = 40       # softer behind it
```

Available controls: `art`, `title`, `time`, `like`, `shuffle`, `prev`, `play`,
`next`, `repeat`, `stop`, `volume`, `cast`, `mini_player`, `lyrics`,
`queue`, `radio`. Each can appear once. Leave one out and it is gone from the
bar; `play` is always kept. A group you do not write keeps its usual
controls. On a small window, a full group hides its last controls
until it fits.

The player bar and its play button can have their own colors:

```toml
[colors]
player_bar = "#0B0A12"
play_button = "#FFFFFF"
on_play_button = "#000000"   # the play / pause symbol
```

Buttons, rows and cards take their own fills too, as a color or
`"none"` (all the keys are in the
[reference](THEMES.md#buttons-rows-and-cards)):

```toml
[controls]
button_hover = "#FFFFFF1A"
nav_selected = "#FFFFFF"
card = "none"
```

## 8. Add a background picture

Copy a picture (`.png`, `.jpg` or `.webp`) into the themes folder,
then:

```toml
[images]
background = "my-wallpaper.jpg"
background_dim = 0.5   # 0 = picture as is, 1 = hidden behind the window color
```

The panels and cards cover most of the window. To let the picture show
through them, give them see-through colors:

```toml
[colors]
panel = "#1C1930CC"
surface = "#24203BB0"
```

## 9. Use your own icons

Make a folder next to the theme, for example `my-icons`, and put
`.svg` files in it named after the icons they replace: `play.svg`,
`pause.svg`, `skip-back.svg`, `skip-forward.svg`, `heart.svg`, ...
(the full list is in the [reference](THEMES.md#background-picture-and-icons)).
Then:

```toml
[images]
icons = "my-icons"
```

Icons you do not provide stay as they are. Draw them in a single color
with `currentColor` (most icon sets already do) so they follow the
theme's colors.

## 10. Use a different font

```toml
[font]
family = "Inter"          # a font installed on your computer
# file = "MyFont.ttf"     # or a .ttf / .otf file in the themes folder
```

## 11. Change the lyrics

```toml
[lyrics]
size = 1.2                # bigger text (1 is the app's size)
active_color = "#FFD166"  # the line being sung
color = "#C8C8D0"         # the other lines
align = "left"            # or "center", "right"
blur = 1.5                # soften the lines around it
```

All the keys are in the [reference](THEMES.md#lyrics). The page around
them has its own section:

```toml
[now_playing]
cover = 400        # largest cover, in pixels
info = false       # no title and artist under the cover
tabs = "bottom"
backdrop = 0.3     # the cover's colors behind the page, 0 to 1
cover_side = "right"  # the lyrics on the left

[backdrop]
blur = 80          # keep the cover's shapes, this much blurred
brightness = 0.7
moving = false     # no lights drifting over it
```

## 12. Give it a picture

The theme's card in Settings draws its colors. To show a screenshot
instead, put one in the themes folder and name it at the top of the
file, above the first `[section]`:

```toml
preview = "my-theme.png"
```

## Start from a Better Lyrics theme

**Settings > Appearance > Better Lyrics** imports themes made
for that browser extension as normal theme files, ready to edit. See
[what is converted](THEMES.md#better-lyrics-themes).

## Something did not work?

- **The theme is not in the list.** Press **Reload themes**. If it
  still is missing, the list under the cards says why (usually a typo
  such as a missing quote or `]`).
- **A value did nothing.** Settings lists every value it skipped under
  the theme cards, with the reason, for example
  `layout.player must be "bottom" or "top"`.
- **A picture, icon folder or font is ignored.** It must be directly in
  the themes folder, and the theme names it by file name only
  (`"bg.jpg"`, never `"pictures/bg.jpg"` or a full path).
- **A color looks different from what you wrote.** It was too hard to
  read on its background and was adjusted; see the list under the
  cards.

## A complete example

```toml
name = "Night Violet"
base = "dark"

[colors]
window = "#14121F"
panel = "#1C1930"
surface = "#24203B"
text = "#F2F0FF"
text_muted = "#B4AED6"
accent = "#8B5CF6"
player_bar = "#0B0A12"

[shape]
radius = 4
art = 6
shadows = false

[layout]
player = "top"
density = "compact"

[player_bar]
left = ["art", "title", "like"]
center = ["shuffle", "prev", "play", "next", "repeat"]
right = ["queue", "volume", "mini_player", "lyrics"]
```

The built-in themes are good starting points too: copy one from
[`crates/yutu-ui/assets/themes/`](../crates/yutu-ui/assets/themes/)
into your themes folder under a new name and edit it. `studio.toml`
uses most of the options above.

## Sharing a theme

Send the `.toml` file, plus any picture, icon folder or font it uses.
The other person can drop them all into their themes folder, or use
**Import theme** for the `.toml` alone (then copy the extra files into
the folder by hand).
