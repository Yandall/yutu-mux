# UI design rules (unslop)

Apply these to **every new or changed piece of UI**: page, dialog,
menu, row, setting, tooltip, empty state. They keep the app from
drifting into the generic, AI-generated look. Existing UI that breaks a
rule is fixed when a change touches it, not in a separate sweep.

The idea: the chrome (navigation, buttons, text, panels) stays quiet and
the richness lives in the content, which here is cover art, lyrics and
the song playing. `ui-patterns.md` has the widgets that implement these
rules; where the two differ, `ui-patterns.md` wins.

## Before writing the view

1. Say in one sentence what the user comes to this UI to do. That thing
   is the most visible one; everything else is quieter.
2. Find the closest existing UI and reuse its helpers, sizes and gaps. A
   new style needs a reason the existing ones cannot cover.
3. Leave out what the user did not ask for: extra cards, badges, stats,
   icons, subtitles.

## Spacing

- New gaps and padding come from 4, 8, 12, 16, 20, 24, 32. Steps of 2
  (2, 6, 10) are for the inside of small controls and rows, or to match
  a neighbour that already uses them.
- Same thing, same size: rows of a list share one height and one gap,
  sibling cards one padding.
- Space inside a group is smaller than space between groups. A heading
  sits closer to its own items than to what comes before it.
- Icons share one column, labels start on one line, durations and counts
  align right. No nudging with odd paddings.

## Color

- All color comes from `tk()`: window and surface steps for
  depth, `text`, `text_body` and `text_muted` for the text roles.
- One accent, used rarely: playback, the live song, switches, and the
  main button of a dialog. If several things on a screen are accented,
  remove some.
- No gradients, gradient text, colored glows, colored shadows, blurred
  blobs or neon borders on chrome. The exceptions already exist and get
  no siblings without the user asking: the page glow, the generated
  Favorites cover, fades over art that keep text readable.
- Depth is a surface step, a hairline, or the shared `soft_shadow` /
  `menu_shadow`.
- Amber (`warn_color()`) means a problem, never decoration.
- It has to work in every theme, light ones included.

## Icons

- Lucide only, no emoji, no sparkle for "smart" features.
- One size per row or group (14 in pills and menus, 16 or 18 for
  standalone buttons), in the color of the text beside it.
- An icon earns its place by being the control or by speeding up
  recognition. None in front of headings or on every settings row.

## Copy

- Titles name the thing: `History`, not a greeting or a slogan.
- Labels are short and say what happens: `Search`, `Save`, `Remove`.
- No exclamation marks, no hype (seamless, unlock, magic, supercharge,
  powered by AI), no "Oops".
- No trailing period on titles, labels, buttons or one-sentence hints.
- Failures say what went wrong and what to do next, in human words.
- No `New`, `Beta` or `Pro` badges. State and counts are muted text, not
  colored pills.
- Never show invented data. An empty state is one plain line, plus the
  one action that fills it when there is one.

## Type

- Sizes: `PAGE_TITLE`, `SECTION_TITLE`, 14, 13, 12, and 11 for the
  smallest meta. No new size for a single view.
- Hierarchy comes from size and text role first. Bold belongs to titles;
  Medium is enough for the rest.
- Sentence case everywhere, no all-caps labels, no wide tracking, no
  italic for emphasis.
- Times and numbers keep one format across a view, and a value that
  changes live never shifts what is beside it.
- Chinese, Japanese and Korean need air: no line height squeezed to
  Latin text, no italic.

## Layout and details

- One main action per view or dialog, at most one secondary beside it.
  The rest goes in the `⋮` or right-click menu.
- Do not wrap everything in cards. A list is rows on the page; a card is
  for something that is one object.
- No grids of equal cards with an icon, a title and a vague line each.
- Radii through `card_r` / `button_r`. Nested corners: inner radius =
  outer radius minus the padding between them, at least 4.
- Selected is the app's one selected look (`search_chip`, `seg_button`),
  never a gradient or a glow.
- Every control has hover and disabled states, and shortcuts show as the
  existing keycaps (`key_hint`).
- Charts: one accent series, the rest neutral, quiet grid.

## Motion

- Motion explains a change: a menu opening, a panel sliding, a value
  moving. It uses the app's animation speed and is instant with
  animations off.
- No loops on things that are not live. Playback visuals, loading
  states and the page glow are the live ones.
- No bounce, no growing cards on hover, no items flying in one by one.
  Hover is a surface or color step.

## Check before committing

Look at the layout snapshots of the changed view (`AGENTS.md` section 7),
in Narrow and Normal, and answer:

- [ ] Is the main thing on the view obvious at a glance?
- [ ] Are gaps, sizes and icon columns consistent with the nearest
      existing view?
- [ ] Is the accent only where the rules above allow it?
- [ ] No emoji, gradient, glow, badge, all-caps label or exclamation
      mark?
- [ ] Can any text, icon, border or card go without losing meaning? Then
      remove it.
- [ ] Does it look like yutu-mux, rather than any app with the name
      swapped?

If a view has no snapshot, add one or say in the PR that it was not
checked visually.

---

Adapted for a native Iced app from
[unslop](https://github.com/heydamir/unslop) by Damir Sokolovsky
([@heydamir](https://x.com/heydamir)),
[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). Changed: web,
landing page, image and video parts removed, values matched to this app.
Keep this credit in copies and adaptations.
