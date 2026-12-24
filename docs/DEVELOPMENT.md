# Development build

Rust 1.99+ (for example `mise use -g rust@stable`), plus the system
dependencies:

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
cargo run                          # the app (needs a display and audio)
cargo run --features debug-panel   # with the debug UI, for bug reports
cargo test                         # headless; audio, D-Bus and network tests skip
```

`cargo run --no-default-features` builds the rodio-only check (no
Innertube, no mpv, no lyrics).

## Layout

- `crates/yutu-core`: models, backend trait, Innertube client, SQLite
  cache/history/likes/playlists, yt-dlp resolver, lyrics, scrobble
- `crates/yutu-player`: queue state machine, audio backends (rodio +
  mpv), controller
- `crates/yutu-ui`: Iced app shell (thin views only)
- `crates/yutu-desktop`: MPRIS2 D-Bus service, tray model
- `crates/yutu-cast`: cast to network speakers (Google Cast, DLNA)
- `src/main.rs`: binary wiring; `src/login/`: the sign-in window

## See also

- `docs/PACKAGING.md`: Flatpak and the portable tarball
- `docs/TROUBLESHOOTING.md`: common failures
- `docs/AUTH.md`: sign-in details and ToS notes
- `AGENTS.md`: the full contributor guide
