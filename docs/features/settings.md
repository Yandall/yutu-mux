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
  only); scrobbling fields are inline, secrets saved on close (a
  Last.fm session from Connect saves at once). Other
  dialogs (sign-out) stack above it; Esc closes an open dropdown in
  it first. New settings add a
  `SettingItem` (keywords included); `ctl settings`, `ctl account-menu`.

## Scrobbling

- Rules live in `crates/yutu-ui/src/scrobbling.rs`. Listening is
  counted on Tick with the play-report gate (heard, not paused, not
  loading, no seek drag) and resets on every load, so every play path
  scrobbles. "Now playing" goes out once audio is heard; the scrobble
  once `should_scrobble` passes (songs over 30 s, half the song or
  4 minutes), stamped with the start time. `Artist - Topic` loses
  its suffix.
- Last.fm: the user's own API key + shared secret (from
  last.fm/api/account/create); the session key comes from Connect
  Last.fm (`auth.getToken`, approval page in the browser,
  `auth.getSession` polled every 3 s for up to 5 minutes). A new API
  key drops the session. Scrobbles Last.fm accepts but ignores
  (`accepted: 0`) count as failures.
- ListenBrainz: the user token; `single` listens and `playing_now`.
- `ctl scrobble [on|off]`, `ctl lastfm connect|disconnect`; `ctl state`
  reports `scrobbling`.
