# Yutu Mux

Native Rust YouTube Music desktop app. Iced UI (no webview). Linux, macOS, and Windows.

## Content

- [Features](#features)
- [Screenshots](#screenshots)
- [Install](#install)
  - [Linux and macOS (one-command installer)](#linux-and-macos-one-command-installer)
  - [Windows](#windows)
  - [Manual development build](#manual-development-build)
- [Sign in](#sign-in)
- [Cast to speakers](#cast-to-speakers)
- [Mini player](#mini-player)
- [Disclaimer of use](#disclaimer-of-use)
- [Layout](#layout)
- [Contributing](#contributing)
- [License](#license)

## Features

- Real search, artist/album/playlist pages, queue + autoplay tail,
  shuffle/repeat, lyrics (LRCLIB), user playlists, likes/history
- Streaming playback: mpv default (progressive URL streaming, seek,
  EQ), rodio fallback (memory-only fetch)
- 10-band graphic EQ (mpv-only, honest fallback message on rodio)
- Local file scan, scrobble (Last.fm + ListenBrainz), live MPRIS
- Cookie import sign-in with two-way library sync
- Cast to Google Cast (Chromecast, Nest, Google TV) and DLNA speakers
  (Sonos, smart TVs, AV receivers)

Honest limits: free-tier bitrate ceiling (128 kbps AAC is YouTube's,
not ours; a signed-in Premium account streams 256 kbps AAC), no offline keep (streaming only), PO-token 403s
surface as errors.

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
sudo pacman -S mpv alsa-lib sqlite openssl yt-dlp
# Debian/Ubuntu
sudo apt install libasound2-dev pkg-config libx11-dev libwayland-dev \
  libxkbcommon-dev libsqlite3-dev libssl-dev libmpv-dev yt-dlp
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

Settings imports a Netscape `cookies.txt` (private window, export via a
"Get cookies.txt" extension). The file picker reads it, the app never
shows its contents, the session is stored at 0600. Never paste cookie
contents anywhere. With a Premium account, songs stream in 256 kbps
AAC (needs a JS runtime for yt-dlp, e.g. `deno`). Details and ToS notes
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

## Disclaimer of use

Unofficial, not affiliated with YouTube or Google. For personal and
educational use. YouTube Music has no official API; this client uses
reverse-engineered Innertube calls plus a `yt-dlp` sidecar for stream
resolution, which may violate YouTube's Terms of Service and risks
account action, including suspension or termination. Use at your own
risk: the software is provided as is, without warranty of any kind, and
the author accepts no liability for account actions, data loss, or any
other damages. Streaming only: the app keeps no offline copies. Cookie
sessions are stored locally at `0600`; never share your `cookies.txt`
or paste its contents anywhere. System package installation via the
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
