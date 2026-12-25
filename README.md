# Yutu Mux

Native Rust YouTube Music desktop app. Iced UI (no webview). Linux, macOS, and Windows.

## Content

- [Highlights](#highlights)
- [Features](#features)
- [Screenshots](#screenshots)
- [Install](#install)
  - [Linux and macOS (one-command installer)](#linux-and-macos-one-command-installer)
  - [Windows](#windows)
  - [Manual development build](#manual-development-build)
- [Sign in](#sign-in)
- [Cast to speakers](#cast-to-speakers)
- [Recognize song](#recognize-song)
- [Mini player](#mini-player)
- [Disclaimer of use](#disclaimer-of-use)
- [Layout](#layout)
- [Contributing](#contributing)
- [License](#license)

## Highlights

- **Lightweight and native**: pure Rust with an Iced UI, no browser
  engine or Electron inside. The whole app uses only about 100 MB of
  memory while playing (measured on macOS).
- **Premium quality when you have it**: signed-in YouTube Music Premium
  accounts stream 256 kbps AAC; everyone else gets the standard 128 kbps.
- **Synced lyrics everywhere**: time-synced lyrics from LRCLIB and Better Lyrics in Now
  Playing, the Lyrics page and the mini player, with optional romaji
  under Japanese lyrics so you can sing along.
- **Mini player**: a small floating, always-on-top window with controls,
  a progress ring tinted by the cover and a rolling lyrics ticker. It
  stands in for the main window, which comes back when you open or
  close the mini player.
- **Music videos**: switch Now Playing from the song to its music video
  without a break in the sound, then go full screen or picture in
  picture.
- **Bring your playlists**: import from YouTube Music, Spotify, Apple
  Music or Deezer links, or a CSV export. Music videos are swapped for
  their song versions, and any playlist exports back to CSV.
- **Your library, in sync**: sign in with Google to get your
  playlists and likes with two-way sync; what you play lands in your
  YouTube Music history (recommendations and recap, can be off).
- **Better sound**: a 10-band graphic EQ and volume leveling so quiet
  songs play as loud as the rest.
- **Smart queue**: a manual queue kept apart from the autoplay radio
  tail, true shuffle, repeat, and drag-to-reorder.
- **Fits your desktop**: MPRIS and media keys (Windows media flyout
  too), Last.fm and ListenBrainz scrobbling, a responsive layout from
  phone-sized windows to ultrawide, a UI in 12 languages (English,
  Spanish, Portuguese, French, German, Italian, Russian, Turkish,
  Indonesian, Japanese, Korean and Simplified Chinese), and in-app
  updates.
- **Scriptable**: an opt-in local control socket lets you drive the
  running app with `yutu-mux ctl` (see [docs/CONTROL.md](docs/CONTROL.md)).

## Features

- Real search, artist/album/playlist pages, queue + autoplay tail,
  shuffle/repeat, lyrics (LRCLIB, Better Lyrics), user playlists, likes/history
- 10-band graphic EQ (mpv-only, honest fallback message on rodio)
- Local file scan, scrobble (Last.fm + ListenBrainz), live MPRIS
- Sign in with Google with two-way library sync
- Higher quality audio with YouTube Premium: sign in with a Premium
  account and songs stream at 256 kbps AAC
  instead of the free tier's 128 kbps
- Themes: built-in light/dark and popular palettes, your own theme
  files, accent from album art, classic Winamp skins with a Winamp
  mini player ([docs/THEMES.md](docs/THEMES.md))
- Theme styles beyond colors: corner shapes, outlines, spacing, font,
  background picture, your own icons, player bar on top or bottom,
  swapped side panels, and your pick of player bar controls (make your
  own with [docs/CREATING_A_THEME.md](docs/CREATING_A_THEME.md))
- Cast to speakers (experimental): play on Google Cast (Chromecast,
  Nest, Google TV) and DLNA speakers (Sonos, smart TVs, AV receivers)
- Recognize song (experimental): name the song playing in another app
  or near your microphone and search for it here

## Screenshots

![Playlist view](assets/screenshots/yutu-mux-screenshot-1.png)
![Now Playing drawer with synced lyrics](assets/screenshots/yutu-mux-screenshot-2.png)

## Install

### Linux and macOS (one-command installer)

```sh
curl -fsSL https://raw.githubusercontent.com/Yandall/yutu-mux/main/packaging/install.sh | sh -s -- --yes
```

This installs the app per-user below `~/.local`: the `yutu-mux` command
plus a desktop launcher on Linux, or `YutuMux.app` on macOS (first launch
is right-click, Open). It downloads the prebuilt artifacts from the
[releases page](https://github.com/Yandall/yutu-mux/releases) (pass
`--version` to pin one). Run
`packaging/uninstall.sh` to remove it later. Details, options, and manual
build steps: `docs/INSTALL.md`.

### Windows

No admin rights needed: mpv DLLs and the yt-dlp sidecar ship beside the
exe, so no dependencies are ever installed.

1. **Setup exe (recommended):** download
   `YutuMux-<version>-windows-x86_64-Setup.exe` from the
   [releases page](https://github.com/Yandall/yutu-mux/releases) and run
   it. Installs to `%LOCALAPPDATA%\Programs\YutuMux` with a Start Menu
   shortcut.
2. **PowerShell installer:** downloads the release zip, verifies its
   checksum, and extracts it to the same location:

   ```powershell
   irm -o install.ps1 https://raw.githubusercontent.com/Yandall/yutu-mux/main/packaging/windows/install.ps1
   powershell -ExecutionPolicy Bypass -File install.ps1 -Yes
   ```
3. **Scoop:**
   `scoop install https://raw.githubusercontent.com/Yandall/yutu-mux/main/packaging/windows/scoop/yutu-mux.json`

First launch: Windows SmartScreen warns because the binaries are not
code-signed yet: More info, Run anyway. Full details: `docs/INSTALL.md`.

### Manual development build

Rust 1.99+ via `mise use -g rust@stable`. System deps:

```sh
# Arch
sudo pacman -S mpv alsa-lib sqlite openssl yt-dlp webkit2gtk-4.1
# Debian/Ubuntu
sudo apt install libasound2-dev pkg-config libx11-dev libwayland-dev \
  libxkbcommon-dev libsqlite3-dev libssl-dev libmpv-dev yt-dlp \
  libgtk-3-dev libwebkit2gtk-4.1-dev
# macOS
brew install mpv yt-dlp
```

Then:

```sh
cargo run            # native Iced GUI (needs display + audio)
cargo run --features debug-panel   # with the debug UI (bug reports)
cargo test           # headless-safe (audio/D-Bus/network tests skip)
```

`cargo run --no-default-features` builds the rodio-only check (no
Innertube, no mpv, no lyrics). See `docs/PACKAGING.md` for Flatpak and
the portable tarball, `docs/TROUBLESHOOTING.md` for common failures.

## Sign in

The profile button (top right) > **Sign in with Google** (also in
Settings > Account) opens Google's sign-in
page in its own window (the system web engine: WebKitGTK on Linux).
Your password goes only to Google; the app keeps the YouTube Music
session in the OS keychain. Never paste cookie contents anywhere.
With a Premium account, songs stream in 256 kbps
AAC (needs Deno or Node 20+ installed). Details and ToS notes
in `docs/AUTH.md`.

## Cast to speakers

The cast button in the player bar lists the speakers on your network:
Google Cast devices (Chromecast, Google Nest / Home, Google TV, Cast
TVs and speaker groups) and DLNA / UPnP renderers (Sonos, most smart
TVs, AV receivers, Kodi). Pick one and the current song moves there at
the same position; the queue, autoplay, media keys and lyrics keep
working, and the volume slider controls the speaker. "This computer"
brings playback back. The equalizer is off while casting (the speaker
decodes the audio itself).

The speaker fetches the audio from a small relay inside the app, on a
random port of your LAN address, so a firewall must allow incoming
connections from the speaker (on Linux with `ufw`, for example, allow
your LAN subnet). Discovery uses mDNS (UDP 5353) and SSDP (UDP 1900).

Not supported: AirPlay (Apple has no public protocol for sending to
AirPlay 2 speakers such as the HomePod) and Alexa / Echo (Amazon offers
no local casting protocol to third-party apps). Echo speakers still work
over Bluetooth from your system's sound settings.

## Recognize song

The listen button in the search bar names the song that is playing and
searches YouTube Music for it as soon as it is recognized. Pick the
source in its dialog:

- **This computer**: what your computer plays (a browser tab, a video,
  another player). On Linux this records the default output's monitor
  through `parec` (pulseaudio-utils / libpulse) or `pw-record`
  (PipeWire); on Windows and macOS 14.2+ the system audio directly
  (macOS asks for the audio recording permission once).
- **Microphone**: music playing in the room.

yutu-mux pauses its own song while listening and resumes it after. The
recording stays on your computer: the app computes a fingerprint (the
peaks of the sound, which can't be played back) and sends only that to
Shazam's recognition service, with random ids and no location. Shazam's
endpoint is unofficial, so the feature is experimental and may stop
working without notice. Also `yutu-mux ctl recognize` (see
`docs/CONTROL.md`).

## Disclaimer of use

Unofficial, not affiliated with YouTube or Google. For personal and
educational use. YouTube Music has no official API; this client uses
reverse-engineered Innertube calls plus a `yt-dlp` sidecar for stream
resolution, which may violate YouTube's Terms of Service and risks
account action, including suspension or termination. Use at your own
risk: the software is provided as is, without warranty of any kind, and
the author accepts no liability for account actions, data loss, or any
other damages. Recognize song calls Shazam's unofficial recognition
endpoint, which may violate Shazam's terms and can stop working at any
time. Streaming only: the app keeps no offline copies. Cookie
sessions are stored in the OS keychain (or locally at `0600`); never
share or paste cookie contents anywhere. System package installation via the
installer script uses `sudo` on Linux and Homebrew on macOS; review
`packaging/install.sh` (or run with `--dry-run`) before piping it to a
shell.

## Layout

- `crates/yutu-core`: models, backend trait, Innertube client, SQLite
  cache/history/likes/playlists, yt-dlp resolver, lyrics, scrobble
- `crates/yutu-player`: queue state machine, audio backend trait
  (rodio + mpv), controller
- `crates/yutu-ui`: Iced app shell (thin views only)
- `crates/yutu-desktop`: MPRIS2 D-Bus service, tray model
- `crates/yutu-cast`: cast to network speakers (Google Cast, DLNA)
- `src/main.rs`: binary wiring

## Contributing

See `CONTRIBUTING.md`. Branch per feature (`feat/<name>`), PR to
`main`. Run `cargo fmt`, 3-config clippy, and `cargo test --workspace`
before pushing.

## License

MIT, see `LICENSE`. By using or contributing to this project you agree to
the MIT license terms. Third-party notices in `NOTICE.md` (Adwaita Sans OFL-1.1,
Lucide ISC, symphonia MPL-2.0, and others).

Note: the default build links the system `libmpv`
(GPL-2.0-or-later) at runtime, so distributed default binaries are
GPL-affected combined works. The `--no-default-features` build is
GPL-free.
