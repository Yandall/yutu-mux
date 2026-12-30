# Packaging

How a release ships: every `v*` tag makes `.github/workflows/release.yml`
build the portable Linux tarball, the macOS arm64 disk image (ad-hoc
signed) and the Windows zip + Setup exe, attach them to the GitHub
Release, then point the Scoop manifest at the new zip. The Flatpak
manifest and an Intel-mac image are still built by hand.

## 1. Prerequisites

### Linux (tarball + local builds)

```sh
sudo apt-get update
sudo apt-get install -y libasound2-dev pkg-config libx11-dev \
  libwayland-dev libxkbcommon-dev libmpv-dev libgtk-3-dev \
  libwebkit2gtk-4.1-dev
```

Same set the release workflow installs (see `.github/workflows/release.yml`),
plus `libmpv-dev`: the default `mpv` cargo feature links the system library at runtime (see `NOTICE.md`
for the GPL note). GTK and WebKitGTK are for the `yutu-mux-login`
sign-in window, the second binary `cargo build --release` makes
(only it links WebKitGTK, `tests/link_check.rs`); every package ships
it beside the app binary (the Flatpak too: the GNOME runtime
ships WebKitGTK 4.1). Rust via `mise use -g rust@stable` (rust 1.99+).

### Flatpak tooling (Linux only)

```sh
flatpak remote-add --if-not-exists flathub \
  https://dl.flathub.org/repo/flathub.flatpakrepo
flatpak install flathub org.gnome.Platform//51 org.gnome.Sdk//51 \
  org.freedesktop.Sdk.Extension.rust-stable//26.08
flatpak install flathub org.flatpak.Builder
```

Runtime decision: `org.gnome.Platform//51` + matching SDK, because it
ships WebKitGTK 4.1 for the Sign in with Google window (the freedesktop
runtime does not). The SDK has no Rust toolchain, so the manifest adds
the `rust-stable` extension on the runtime's freedesktop base (GNOME 51
is built on 26.08). When bumping `runtime-version`, check the new GNOME
release's base in `flatpak remote-info --show-metadata flathub
runtime/org.gnome.Sdk/x86_64/<version>` (its `org.freedesktop.Platform.GL`
versions) and install the matching `rust-stable` branch.

Known gaps before the Flatpak is usable: the manifest bundles neither
`libmpv` (the default `mpv` feature links it; the GNOME runtime does
not ship it) nor the `yt-dlp` sidecar, so a build fails at the mpv link step.

### Windows (CI-built, see Section 6)

No local prerequisites: the `windows-zip-setup` release job runs
`packaging/windows/build-windows.ps1` on `windows-latest`, which
downloads the mpv dev package and the yt-dlp sidecar itself.
To reproduce the link step by hand you need the MSVC toolchain plus 7-Zip;
without mpv, the rodio-only escape hatch works on Windows too
(`$env:CARGO_FLAGS="--no-default-features --features submit,innertube,lyrics"`).

### macOS (arm64 CI-built, Intel by hand, see Section 5)

Xcode command-line tools + a stable Rust toolchain, plus
`brew install mpv` (libmpv for the default feature set) and pkg-config.
The repo's `.cargo/config.toml` already points the linker at Homebrew's
lib dir. Rodio-only builds (`CARGO_FLAGS="--no-default-features
--features submit,innertube,lyrics"`) skip the mpv requirement.

## 2. Flatpak: offline-vendor step (required before build)

Flatpak builds are network-isolated, so crates.io sources must be staged
up front. Generated files are NEVER committed (`flatpak/vendor/`,
`flatpak/vendor-config.toml`, `flatpak/cargo-sources.json` are already in
`.gitignore`).

Option A: local/dev builds, pure cargo (no extra tooling):

```sh
git checkout v0.1.0  # or the release tag under test
cargo vendor vendor > flatpak/vendor-config.toml
```

This writes `flatpak/vendor-config.toml` (a `[source.crates-io]
replace-with = "vendored-sources"` snippet pointing at `directory =
"vendor"`) plus the `vendor/` tree. The manifest's first build command
copies that snippet to `.cargo/config.toml` inside the build dir and then
runs `cargo --offline build --release --locked`. If you skip this step,
that `cp` fails loudly, by design.

Option B: Flathub submission (network at download time, offline at build
time): use `flatpak-cargo-generator.py` from `flatpak-builder-tools` to
turn `Cargo.lock` into downloadable archive sources, and inline the
generated entries into the manifest per that tool's README:

```sh
python3 flatpak-cargo-generator.py Cargo.lock -o flatpak/cargo-sources.json
```

Keep the generated file out of git either way.

## 3. Flatpak: build / test / install

```sh
# Build (from the repo root, after the vendor step above):
flatpak-builder --force-clean build-dir flatpak/org.yutu_mux.YutuMux.yaml

# Smoke-test without installing:
flatpak-builder --run build-dir flatpak/org.yutu_mux.YutuMux.yaml yutu-mux

# Install per-user and run:
flatpak-builder --user --install --force-clean build-dir \
  flatpak/org.yutu_mux.YutuMux.yaml
flatpak run org.yutu_mux.YutuMux

# Verify the MPRIS name is owned on the session bus:
gdbus introspect --session \
  --dest org.mpris.MediaPlayer2.yutu_mux \
  --object-path /org/mpris/MediaPlayer2 | head
```

Sandbox notes: graphics via Wayland with X11 fallback
(`--socket=wayland`, `--socket=fallback-x11`); audio via the PulseAudio
socket, which also covers PipeWire-pulse and ALSA clients (the runtime
ships `alsa-plugins-pulse`: there is no separate ALSA flatpak socket);
`--share=network` is required (streaming + Innertube API);
`--own-name=org.mpris.MediaPlayer2.yutu_mux` is the only session-bus
grant (no blanket `--socket=session-bus`). GPU acceleration via
`--device=dri`. The sign-in window (`yutu-mux-login`) is installed
beside the app in `/app/bin`, where the app looks for it.

Desktop file: `flatpak/org.yutu_mux.YutuMux.desktop`
(`Exec=yutu-mux`, `Icon=org.yutu_mux.YutuMux`) is installed by the
manifest to `/app/share/applications/`. Icon expectation: scalable SVG at
`flatpak/org.yutu_mux.YutuMux.svg`, installed to
`/app/share/icons/hicolor/scalable/apps/` (the rings + M mark, now in
the repo, so the conditional install in the manifest fires).
Follow-up before Flathub submission: AppStream metainfo
(`org.yutu_mux.YutuMux.metainfo.xml`).

## 4. Portable tarball

The `linux-tarball` job of `.github/workflows/release.yml` runs on
every `v*` tag: checkout, apt deps, toolchain,
`packaging/linux/build-tarball.sh --output dist` (release build plus
staging), then upload to the GitHub Release via
`softprops/action-gh-release@v2` (MIT-licensed action). The workflow is
build-only: tests and lint run locally before tagging (AGENTS.md
section 7). There is no per-push CI; the release run is the only
Actions usage.

The script writes a versioned folder,
`dist/yutu-mux-<version>-linux-<arch>/`, holding the tarball
`yutu-mux-<version>-linux-<arch>.tar.gz` plus its `.tar.gz.sha256`
checksum (the two files uploaded). Tarball contents (under a top-level
directory of the same name):

- `yutu-mux` (release binary, x86_64 Linux)
- `icons/` (hicolor PNGs plus the scalable SVG, all rendered from the
  `assets/logo/yutu-mux-background.png` master, same layout the
  installer copies below `~/.local/share/icons`)
- `README.md`
- `LICENSE` (if present in the repo)
- `flatpak/org.yutu_mux.YutuMux.yaml` + `flatpak/org.yutu_mux.YutuMux.desktop`
  (so tarball users can rebuild/install the Flatpak manifest)

`packaging/install.sh` downloads the tarball next to its checksum and
refuses to unpack or install on a missing or mismatched checksum.

Local repro: `packaging/linux/build-tarball.sh --output dist` (after
installing the Section-1 build libraries).

Note: the tarball binary is linked against system ALSA/X11/Wayland, so it
is "portable" across similar desktop distros, not static. Recipients need
the Section-1 libraries installed.

## 5. macOS `.app` (arm64 built in CI, Intel by hand)

Supported path: `packaging/macos/build-app.sh` (reads the version from
`Cargo.toml`, wraps the release binary with a launcher shim, ad-hoc
signs; `--self-contained` bundles libmpv plus a standalone yt-dlp.
It also writes a `YutuMux-<version>-macos-<arch>.sha256` manifest of
every file in the signed bundle (verify from the stage dir with
`shasum -a 256 -c`). App icon comes from
`assets/logo/yutu-mux-background.png` (near-black rounded square,
downscaled to every iconset slot). The disk image holds the app plus
an Applications shortcut for the standard drag-install:

```sh
packaging/macos/build-app.sh --self-contained
```

One architecture per run (native): repeat per arch and lipo the two
binaries together for a universal bundle. The `macos-dmg` release job
builds the self-contained arm64 image in CI and uploads the versioned
folder contents (`YutuMux-<version>-macos-<arch>.dmg` plus its
`.dmg.sha256`, under `dist/YutuMux-<version>-macos-<arch>/`) to the
GitHub Release automatically; an Intel Mac still builds by hand
(`gh release upload` or the web UI). The script tries `--locked` first (same pinned deps as the
Linux tarball) and falls back to unlocked with a warning when
`Cargo.lock` is missing or stale. First launch is right-click, Open
(unsigned bundle).

Honest status: no maintainer Mac has verified this end to end. Do NOT
advertise a macOS release until someone with a Mac walks through it
and updates this doc.

Manual equivalent (what the script automates, plus `.dmg` options):

```sh
# 1. Release build on the Mac:
cargo build --release --locked

# 2. Assemble a minimal app bundle:
APP="YutuMux.app"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/release/yutu-mux "$APP/Contents/MacOS/YutuMux"
cat > "$APP/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleExecutable</key><string>YutuMux</string>
  <key>CFBundleIdentifier</key><string>dev.yutu-mux.YutuMux</string>
  <key>CFBundleName</key><string>YutuMux</string>
  <key>CFBundleVersion</key><string>0.1.0</string>
  <key>LSMinimumSystemVersion</key><string>15.0</string>
</dict></plist>
PLIST

# 3. Ad-hoc sign (no Developer ID; Gatekeeper will still warn):
codesign --force --deep --sign - "$APP"

# 4a. Build the .dmg with create-dmg (MIT-licensed), or:
create-dmg "$APP" --dmg-title="YutuMux" .

# 4b. ... manually with system hdiutil (no third-party tool):
hdiutil create -volname YutuMux -srcfolder "$APP" -ov -format UDZO YutuMux.dmg
```

Notarization (paid Apple Developer ID, stapling, `notarytool`) is out of
scope until there is a Mac-owning maintainer; until then any `.dmg` is
ad-hoc-signed only.

## 6. Windows zip + installer (built in CI on every `v*` tag)

The `windows-zip-setup` release job runs on `windows-latest`: checkout,
toolchain, Inno Setup install, then
`packaging/windows/build-windows.ps1 -Output dist`, which:

1. Downloads the pinned mpv dev 7z archive
   (`shinchiro/mpv-winbuild-cmake`, `-MpvTag`/`-MpvCommit` at the top of
   the script) and extracts it with 7-Zip.
2. Resolves the MSVC import library: uses `mpv.lib` from the dev package
   when present, otherwise generates one from the shipped `libmpv-2.dll`
   with `dumpbin` + `lib.exe` (located via `vswhere` or `PATH`), and
   prepends its directory to `LIB` for the link. (The dev package only
   ships the MinGW `libmpv.dll.a`, which MSVC cannot consume.)
3. `cargo build --release --locked` (honors `CARGO_FLAGS`, so the
   rodio-only escape hatch from Section 1 works).
4. Downloads the latest `yt-dlp.exe` sidecar (freshness is deliberate:
   a pinned yt-dlp rots against YouTube changes within weeks).
5. Stages `yutu-mux.exe` with `libmpv-2.dll` (a fully static build: the
   one file carrying mpv + ffmpeg), `yt-dlp.exe`, `yutu-mux.ico`,
   `README.md`, `LICENSE` into
   `dist/yutu-mux-<version>-windows-x86_64/`, zips it, and writes the
   `.zip.sha256` checksum. The build fails if `libmpv-2.dll` is missing.

The same job then compiles `packaging/windows/YutuMux.iss` with Inno
Setup 6 (`ISCC.exe`) into
`YutuMux-<version>-windows-x86_64-Setup.exe` plus its `.exe.sha256`.
The installer is per-user (`PrivilegesRequired=lowest`, no admin),
copies the staged files to `%LOCALAPPDATA%\Programs\YutuMux`, adds a
Start Menu shortcut (optional desktop icon), and registers the standard
uninstaller. The `AppId` GUID in the `.iss` is stable: never change it,
or upgrades will pile up duplicate Add/Remove Programs entries.

Local repro on a Windows machine with Rust (MSVC), 7-Zip, and VS Build
Tools installed: run the `.ps1` by hand, then `ISCC.exe` with the
defines shown in the `.iss` header comment.

No Windows machine around: `packaging/windows/build-windows-docker.sh`
builds the same zip on Linux through Docker (Rust 1.99 + MinGW-w64 image
defined by `packaging/windows/Dockerfile`, compiled for
`x86_64-pc-windows-gnu` against the dev package's `libmpv.dll.a`; a
cargo registry cache below `~/.cache` keeps rebuilds fast). The inner
`build-windows-cross.sh` also runs on any Linux host with MinGW
installed. An `objdump` pass over the exe and the DLL auto-bundles any
MinGW runtime DLL the bundle actually needs and fails loudly otherwise,
so the zip never ships a bundle that dies on launch. This path produces
the portable zip only (what `install.ps1` and Scoop consume): the Inno
Setup.exe still needs Windows, since `ISCC.exe` is a Windows-only
compiler.

Scoop distribution is the manifest
`packaging/windows/scoop/yutu-mux.json` (self-contained zip URL, no
`depends` because the zip already carries mpv and yt-dlp, `checkver` +
`autoupdate` with hash extraction from the `.zip.sha256` file). Install
directly from the URL or from a bucket. The `scoop-manifest` release
job keeps it current: once the zip is attached it runs
`packaging/windows/scoop/update-manifest.sh <tag>` (new `version`,
`url`, and the `hash` read from the published `.zip.sha256`) and
commits the result to `main`. Pre-release tags (`v1.2.3-rc1`) are
skipped. If that job ever fails, run the script by hand with the tag
and push the manifest.

First-launch honesty note (same class as the macOS ad-hoc signature):
the zip, the PowerShell installer, and the Setup exe are unsigned until
code signing (Azure Trusted Signing or a cert + `signtool`) is set up,
so Windows SmartScreen warns on first run: More info, Run anyway. The
published `.sha256` files are integrity checks, not signatures.

## 7. Version-bump checklist (next release)

There are SIX `Cargo.toml` version fields (the binary crate counts
too); today all read `0.4.4`:

1. `Cargo.toml` (binary `yutu-mux`)
2. `crates/yutu-core/Cargo.toml`
3. `crates/yutu-player/Cargo.toml`
4. `crates/yutu-ui/Cargo.toml`
5. `crates/yutu-desktop/Cargo.toml`
6. `crates/yutu-cast/Cargo.toml`

Then:

7. Move the shipped notes under a dated `## X.Y.Z` entry in
   `CHANGELOG.md` (add a fresh heading on top for the next cycle).
8. Commit, tag `git tag vX.Y.Z`, push tag: `release.yml` builds the
   Linux tarball, the macOS disk image, and the Windows zip + installer
   and attaches all of them to the GitHub Release automatically.
9. Check that the `scoop-manifest` job committed
   `chore(scoop): update manifest to X.Y.Z` to `main` (pull before the
   next change).
10. Only an Intel-mac asset still needs a by-hand build on a Mac
    (Section 5) and a `gh release upload` of the
    `YutuMux-<version>-macos-x86_64.dmg` plus its `.dmg.sha256` to the
    same Release.
11. Regenerate the Flatpak vendor outputs (Section 2) from the tagged tree
    before `flatpak-builder`, and verify `flatpak run` + the MPRIS check.

## 8. License hygiene

Everything added here is MIT-clean: the manifest, desktop file, workflow,
and this doc contain no GPL tooling and vendor nothing. `create-dmg` is
MIT-licensed; `hdiutil`/`codesign` are macOS system tools, not bundled;
`flatpak-cargo-generator.py` (`flatpak-builder-tools`) is only ever run by
the maintainer, never checked in.
