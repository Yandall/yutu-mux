# Auth (free-tier, no Premium assumed)

## Anonymous (default)

Search + browse via unauthenticated Innertube clients. No login, no cookies.
Some streams/playlists will 403 or be unavailable — expected.

## Cookie login (Phase 4)

1. Fresh browser private window → log into YouTube Music → export cookies
   (`Get cookies.txt LOCALLY` addon) → save as `cookies.txt`.
2. `Settings → Choose cookies.txt` opens the system file picker (portal
   on Linux, native panel on macOS), then `Import`. The session itself
   is kept in the OS keychain (`yutu-mux` / `cookie-session`, stable
   across releases), with a 0600 file fallback when the keychain is
   unreachable.
3. Close the browser window after export (prevents rotation).
4. After a successful import the app offers to delete the `cookies.txt`
   export (Delete is the CTA; Esc keeps it). The session itself is kept
   in the OS keychain (`yutu-mux` / `cookie-session`, stable across
   releases), with a 0600 file fallback when the keychain is unreachable.
   Opening the app never unlocks the keychain; the first connect, sync,
   or search after launch does (silent while the login keychain is
   unlocked, so no OS password on every launch). Sign out clears the
   keychain entry and every fallback file.

## Premium audio (256 kbps)

Signed in with a YouTube Premium account, each song is first resolved
natively (`crates/yutu-core/src/premium_player.rs`): one signed-in
`player` request as the YouTube Music web client, which offers the
256 kbps AAC stream (itag 141) to Premium accounts only, then the
stream URL's `n` and signature challenges are solved by yt-dlp's own
EJS solver (bundled in `crates/yutu-core/assets/ejs/`) running in Deno
or Node 20+ with no permissions (Deno's sandbox, Node's `--permission`).
The JS runtime only ever sees the player script and the challenges,
never cookies. The player script is downloaded and preprocessed once
per YouTube player version (at startup for signed-in sessions) and
kept in `<data>/player/`, so a song costs about a second instead of a
3-4 s yt-dlp run. The log line `Premium audio for <id>: itag 141 in N
ms` confirms it.

Premium is read from the answer: a plain song without itag 141, from a
session that never got it, means the account has no Premium (standard
quality, and Premium attempts pause for 30 minutes); other videos
without it just play at standard quality. If the native path fails
(no Deno/Node, a player the solver cannot read, network), the song
goes through yt-dlp's `web_music` client as before (the native path
rests for 10 minutes): yt-dlp needs a JavaScript runtime for it too
(`deno` is enabled by default), with the `tv` player variant pinned
first (the solver can lag behind yt-dlp's default `main` variant),
then yt-dlp's default. A song that is unavailable for the account does
not pause Premium for others. Free accounts, a missing runtime or an
expired session fall back to the standard 128 kbps path; the
signed-in attempt then pauses for 30 minutes so songs do not pay for a
failing lookup each time. The yt-dlp log line `signed-in audio for
<id>: format 141` confirms Premium quality on that path.

How the session reaches yt-dlp (it only reads cookies from a file):

- Read from the keychain on the resolver thread for each lookup; never
  kept in app state, never on the command line (`ps` shows it to every
  user) and never in environment variables.
- Written to a fresh, randomly named directory created `0700` with a
  `0600` file (`O_EXCL`, so a planted path or symlink is never used),
  in `$XDG_RUNTIME_DIR` (per-user tmpfs, never on disk) when it is
  private, else the OS temp dir.
- Every row is limited to `.youtube.com` and `secure`, with a one-hour
  expiry, so yt-dlp cannot send the session to any other host.
- Deleted as soon as the yt-dlp run ends; jars left by a crash are
  swept after an hour. The stream URL it returns must still be a
  `googlevideo.com` URL, and playback itself sends no cookies.

Warnings:

- Unofficial API use violates YouTube ToS. Personal/open-source use only.
- Never share `cookies.txt`, `rustypipe_cache.json`, or `reports/` payloads.
- If Google forces re-login, re-export. Logout = delete cookie store + cache.
