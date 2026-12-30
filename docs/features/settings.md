# Account and Settings

Account button and the Settings dialog. Read before changing this area.

## Account and Settings

- **Account button + Settings dialog** (`account.rs`, `settings.rs`,
  `yutu_core::raw_account`): the header's top-right button is the
  account's avatar (`account/account_menu` photo, its initial until
  the photo lands, the person placeholder signed out), read once per
  `session_gen` from Tick only once `session_unlocked`, saved as the
  `account_profile` pref (painted at boot, dropped on sign out). It
  opens a menu (dropdown `align_end`): the account, Settings, History
  (both in the library drawer on Narrow), Sign in with Google / Sign
  out (the confirm dialog). Settings is a modal
  dialog, never a page (no `Route::Settings`; `ctl nav settings` opens
  it): sections on the left (an icon strip on narrow cards), every
  setting on the right in one continuous scroll; a section pick
  scrolls there (`SectionProbe` measures the blocks, tail room lets
  the last reach the top) and the section in view stays lit while the
  others dim (`settings.dim` veils, eased on Animate). One
  `SettingItem` per setting with its section and search words (UI
  language labels + section title, accents folded); a search shows
  only the matches, grouped, nothing dimmed (shortcuts match row by
  row, `keybinds_shown`). No volume (player bar
  only); karaoke's CPU switch is in Playback (alert icon when the GPU
  failed, `playback.md`); scrobbling fields (Connections section) are inline, the
  token saved on close. Other
  dialogs (sign-out) stack above it; Esc closes an open dropdown in
  it first. New settings add a
  `SettingItem` (keywords included); `ctl settings`, `ctl account-menu`.

## Scrobbling (Connections section)

- ListenBrainz only (Last.fm was removed; its keychain entries are
  deleted once at launch, `lastfm_removed` pref). Rules live in
  `crates/yutu-ui/src/scrobbling.rs`. Listening is counted on Tick
  with the play-report gate (heard, not paused, not loading, no seek
  drag) and resets on every load, so every play path scrobbles.
  `playing_now` goes out once audio is heard; the `single` listen
  once `should_scrobble` passes (songs over 30 s, half the song or
  4 minutes), stamped with the start time. `Artist - Topic` loses
  its suffix.
- Likes and dislikes become ListenBrainz love (1) and hate (-1),
  removing either clears it (0). Sent only on the Like/Dislike action
  and when a liked or disliked song starts playing, once per song and
  score per session (`lb_feedback`); never a bulk backfill. The song is
  named by the `recording_msid` from its `playing_now` reply
  (`?return_msid=true`), else matched by artist and title
  (`metadata/lookup`, then a 1 s pause before the feedback). No match
  is skipped and logged; failures are logged and retried on the next
  play. Every request sends a `yutu-mux/<version>` User-Agent.
- `ctl scrobble [on|off]`; `ctl settings connections` (`scrobbling`
  still works); `ctl state` reports `scrobbling`.

## Discord presence

- **Show on Discord** (`discord_presence.rs`, `yutu_desktop::discord`):
  opt-in switch in the Connections section (`discord_presence` pref,
  off by default; `ctl discord [on|off]`). A helper thread reads the
  shared MPRIS player state 1 Hz and talks to the local Discord client
  over its IPC socket (`discord-ipc-N` under `$XDG_RUNTIME_DIR` /
  `$TMPDIR` / `/tmp`, Flatpak and Snap folders included; the named
  pipe on Windows): no SDK, no network. The card is a "Listening to"
  activity: song title, artist, album cover (the hero art URL),
  start/end timestamps (Discord draws the progress bar) and a "Play on
  YouTube Music" link. Pause, stop or an empty queue clears it after
  5s; seeks re-push past 3s of drift; pushes are at least 4s apart
  (Discord's rate limit). The switch off closes the socket. Discord not
  running is normal: retried every 15s, nothing logged.
- The application id is `DISCORD_CLIENT_ID` (the "yutu-mux" Discord
  application); `YUTU_DISCORD_CLIENT_ID` overrides it for testing.

## Keyboard shortcuts

- **Keymap** (`keybinds.rs`): every shortcut is a `KeyAction` that
  dispatches an existing `Message` (play/pause, next, previous, seek
  5s, jump to 0% to 90% of the song, volume 5%, mute, shuffle, repeat, add to favorites, search,
  search in this page, fullscreen, mini player, Settings, interface
  scale 5% up/down and reset, back, forward), each with two
  chord slots. Keys reach the app only when no widget took them, so a
  focused text field keeps its typing. `on_key` resolves a press in
  order: the slot being recorded, the fixed keys (Esc closes, the
  Browser Back/Forward keys that mouse drivers send always navigate),
  then the keymap. The open search suggestions keep Up/Down.
- **Defaults**: Space, `n`, `p`, Shift+Right/Left (seek), `0` to `9` (jump
  to 0% to 90%, `ctl keys press seek-50`; past 0% they need a known
  song length), `=` and `-`
  (volume), Shift+= and Shift+- (interface scale, down to 50%), Shift+0
  (scale back to 100%), `m`, `s`,
  `r`, `l`, `/`, Ctrl+F (search in this page), `f` and F11, Ctrl+,
  (Settings), Alt+Left/Right; on macOS Cmd+F, Cmd+, and Cmd+[ / Cmd+].
  The mini player starts unbound. Plain and Ctrl arrows stay free for scrolling
  and text carets.
- **Settings section** (Shortcuts, between Appearance and Language): a
  row per action, two chord boxes and a reset when it differs. A click
  on a box listens (it drops input focus first); the next key with its
  modifiers binds, Esc cancels, Backspace/Delete clears, modifier-only
  presses keep listening. A chord already used elsewhere moves (one
  key never runs two actions). Reset all restores the defaults. Narrow
  cards put the label above the boxes. Empty slots read "Not set";
  keycaps (boxes and hints) draw Shift and Alt as the Lucide
  `arrow-big-up` and `option` icons (1.3x the text size), Cmd as
  `command` on macOS.
- **Search in this page** focuses the page's own search field (own
  playlists, History) and falls back to the top search elsewhere.
- **Bindable keys**: one character, as printed on the key, with every
  held modifier (letters fold to lowercase; `+` saves as `plus`), so
  Shift+= is its own chord (not the `+` it types). When the chord is
  unbound, the symbol Shift typed counts without Shift
  (`Chord::typed`): a `+` binding also answers Shift+= on a US layout. Also Space, Enter, arrows, Home/End, Page
  Up/Down, Insert, Pause, F1 to F12. Never Esc, Tab, Backspace,
  Delete, or media keys (MPRIS already routes those, a binding would
  run twice).
- **Saved** as the `keybinds` pref: JSON of the actions that differ
  from the defaults (`{"next": ["ctrl+j"]}`, `[]` = unbound); unknown
  actions or chords are skipped. `ctl keys` lists, sets, resets, runs
  (`press`) and records; `state` carries the same block.
- **Hints** (`key_hint.rs`): while Alt is held alone (any other
  modifier with it hides them, as does losing window focus or a
  dialog; an open overlay drawer only hides the account button's,
  which it covers), controls
  with a shortcut show their first bound key as an accent keycap on
  their bottom edge: player bar transport, favorites, volume (mute),
  mini player, back/forward, the account button (Settings), the Now
  Playing fullscreen button; the search bar's keycap covers its
  magnifier; the in-page search pills (`page_search`) show theirs at
  the leading edge and move their text over while it shows, keeping
  their size. `key_hint` wraps the control in a Stack whose top layer
  draws in an overlay: no layout change, never clamped to a small
  button, clicks pass through, and the Stack stays with hints off so
  Alt never rebuilds widget state. `ctl keys hints [on|off]`.

