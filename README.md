# Yutu Mux

A YouTube Music desktop app written in Rust, with an Iced UI instead of
a web view. Runs on Linux, macOS and Windows.

![Now Playing with synced lyrics, full screen, Home and the mini player](assets/screenshots/overview.png)

## Features

- No browser engine inside, so it stays around 100 MB of memory while
  playing.
- Sign in with Google and your playlists, likes and history sync both
  ways. Songs you play show up in your YouTube Music history.
- Premium accounts stream 256 kbps AAC; free accounts get 128 kbps.
- Synced, often word-by-word lyrics from LRCLIB, Better Lyrics and
  YouTube Music in Now Playing, the Lyrics page and the mini player,
  with optional romaji for Japanese songs and translation.
- A mini player: a small always-on-top window with the controls, a
  progress ring and a lyrics ticker.
- Switch a song to its music video without the sound skipping, then
  watch it full screen or picture in picture.
- Import playlists from YouTube Music, Spotify, Apple Music, Deezer or
  a CSV file. Music videos get swapped for the song versions.
- A queue kept separate from autoplay, real shuffle, repeat and
  drag-to-reorder.
- 10-band EQ and volume leveling.
- Cast to Google Cast and DLNA speakers (Chromecast, Nest, Sonos, smart
  TVs).
- Recognize the song playing in another app or near your microphone.
- Themes: light and dark built-ins, your own theme files, an accent
  taken from the album art, custom shapes, fonts, backgrounds and
  icons, and Winamp skins for the mini player
  ([docs/THEMES.md](docs/THEMES.md)).
- Media keys and MPRIS, ListenBrainz scrobbling, in-app
  updates, and a layout that works from phone-sized windows to
  ultrawide.
- The UI is available in 12 languages: English, Spanish, Portuguese,
  French, German, Italian, Russian, Turkish, Indonesian, Japanese,
  Korean and Simplified Chinese.
- An opt-in control socket to script the app with `yutu-mux ctl`
  ([docs/CONTROL.md](docs/CONTROL.md)).

## Themes

![The nine built-in themes](assets/screenshots/themes.png)
![Three Winamp skins with the player, equalizer and playlist](assets/screenshots/winamp-skins.png)

## Install

**Linux and macOS:**

```sh
curl -fsSL https://raw.githubusercontent.com/Yandall/yutu-mux/main/packaging/install.sh | sh -s -- --yes
```

It installs per user under `~/.local` (a desktop launcher on Linux,
`YutuMux.app` on macOS). Remove it with `packaging/uninstall.sh`.

**Windows:** download the `Setup.exe` from the
[releases page](https://github.com/Yandall/yutu-mux/releases), or use
Scoop:

```powershell
scoop install https://raw.githubusercontent.com/Yandall/yutu-mux/main/packaging/windows/scoop/yutu-mux.json
```

The binaries aren't code-signed yet, so macOS needs right-click, Open
on first launch and Windows SmartScreen needs More info, Run anyway.

More options in [docs/INSTALL.md](docs/INSTALL.md). To build from
source, see [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md).

## Disclaimer

Unofficial, not affiliated with YouTube or Google. For personal and
educational use. YouTube Music has no official API; this client uses
reverse-engineered Innertube calls plus a `yt-dlp` sidecar for stream
resolution, which may violate YouTube's Terms of Service and risks
account action, including suspension or termination. Use at your own
risk: the software is provided as is, without warranty of any kind, and
the author accepts no liability for account actions, data loss, or any
other damages. Song recognition calls Shazam's unofficial recognition
endpoint, which may violate Shazam's terms and can stop working at any
time. Streaming only: the app keeps no offline copies. Sessions are
stored in the OS keychain (or locally at `0600`); never share or paste
cookie contents anywhere. The installer script uses `sudo` on Linux and
Homebrew on macOS for system packages; review `packaging/install.sh`
(or run it with `--dry-run`) before piping it to a shell.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) and
[docs/DEVELOPMENT.md](docs/DEVELOPMENT.md).

## Inspiration

[Aeri](https://github.com/grapedjuice/aeri), another native YouTube Music
app written in Rust, was used as inspiration.

## License

MIT, see `LICENSE`. Third-party notices are in `NOTICE.md` (Adwaita
Sans OFL-1.1, Lucide ISC, symphonia MPL-2.0, and others).

The default build links the system `libmpv` (GPL-2.0-or-later) at
runtime, so distributed default binaries are GPL-affected combined
works. The `--no-default-features` build is GPL-free.
