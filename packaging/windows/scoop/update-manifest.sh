#!/bin/sh
# Point the Scoop manifest at a published release.
#
#   packaging/windows/scoop/update-manifest.sh 0.4.2 [sha256]
#
# Rewrites version, the 64bit url and the 64bit hash in yutu-mux.json.
# Without a hash it reads the release's .zip.sha256 asset, so run it
# only after the Windows zip is attached. The release workflow runs it
# on every tag and commits the result to main; run it by hand only to
# repair a release the workflow missed. Needs curl and jq.
set -eu

VERSION="${1:?usage: update-manifest.sh VERSION [SHA256]}"
VERSION="${VERSION#v}"
REPO="${YUTU_REPO:-Yandall/yutu-mux}"
MANIFEST="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)/yutu-mux.json"
URL="https://github.com/$REPO/releases/download/v$VERSION/yutu-mux-$VERSION-windows-x86_64.zip"

HASH="${2:-}"
if [ -z "$HASH" ]; then
    HASH="$(curl -fsSL --retry 5 --retry-delay 10 "$URL.sha256" | cut -d' ' -f1)"
fi
HASH="$(printf '%s' "$HASH" | tr 'A-F' 'a-f')"
if ! printf '%s' "$HASH" | grep -Eq '^[0-9a-f]{64}$'; then
    echo "error: not a sha256 hash: '$HASH'" >&2
    exit 1
fi

tmp="$MANIFEST.tmp"
jq --indent 2 --arg v "$VERSION" --arg u "$URL" --arg h "$HASH" '
  .version = $v
  | .architecture."64bit".url = $u
  | .architecture."64bit".hash = $h
' "$MANIFEST" >"$tmp"
mv "$tmp" "$MANIFEST"
echo "scoop manifest -> $VERSION ($HASH)"
