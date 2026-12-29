# Auth

Cookie sessions, Sign in with Google, session refresh. Read before changing this area.

## Auth

- Auth: cookie sessions only (the OAuth device-flow backend stays for
  legacy saved sessions only). **Sign in with Google** is the main
  login path: the `yutu-mux-login` helper opens Google's page in the
  system webview (incognito), and once music.youtube.com has a
  `SAPISID` it prints one JSON line on stdout (`signed-in` with the
  cookies, `closed` or `error`; `helper_answer.rs`), the only channel the session travels on
  (never argv/env/file; helper stderr dropped). The app finds it beside
  its own exe (then absolute `PATH`), never links a web engine itself
  (the UI stays pure Iced) and, without it, says the window is not
  installed. No cookie-file import in the UI (every package ships the
  helper; the Flatpak uses the GNOME runtime for WebKitGTK); core's
  `CookieAuth::from_file` stays for tests (`YUTU_TEST_COOKIE_FILE`).
  The session stays fresh like a browser tab's
  (`yutu_core::cookie_refresh`): `RotateCookies` every 10 min plus the
  connect page's `Set-Cookie` (youtube.com-wide only, no deletions,
  tagged by `SAPISID`), saved back to the keychain; it starts only
  once this run read the keychain (`session_unlocked`, no prompts) and
  a 401 signs out with a failure line (`session_gen` drops stale
  answers). Never paste cookie contents; secrets only via env
  vars at test time. Signed-in cookie rows carry no import button:
  Sync now (Sync section) is the one refresh.
