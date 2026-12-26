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
  only); scrobbling fields are inline, secrets saved on close. Other
  dialogs (sign-out) stack above it; Esc closes an open dropdown in
  it first. New settings add a
  `SettingItem` (keywords included); `ctl settings`, `ctl account-menu`.
