# Account and Settings

Account button and the Settings dialog. Read before changing this area.

## Account and Settings

- **Account button + Settings dialog** (`account.rs`, `settings.rs`,
  `yutu_core::raw_account`): the header's top-right button is the
  account's avatar (`account/account_menu` photo, its initial until
  the photo lands, the person placeholder signed out), read once per
  `session_gen` from Tick only once `session_unlocked`, saved as the
  `account_profile` pref (painted at boot, dropped on sign out). It
  opens a menu (dropdown `align_end`): the account, Settings, Sign in
  with Google / Sign out (the confirm dialog). Settings is a modal
  dialog, never a page (no `Route::Settings`; `ctl nav settings` opens
  it): sections on the left (an icon strip on narrow cards), every
  setting on the right in one continuous scroll; a section pick
  scrolls there (`SectionProbe` measures the blocks, tail room lets
  the last reach the top) and the section in view stays lit while the
  others dim (`settings.dim` veils, eased on Animate). One
  `SettingItem` per setting with its section and search words (UI
  language labels + section title, accents folded); a search shows
  only the matches, grouped, nothing dimmed. No volume (player bar
  only); scrobbling fields (Connections section) are inline, the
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
