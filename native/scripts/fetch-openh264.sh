#!/usr/bin/env bash
# Downloads Cisco's pinned OpenH264 binary, checks both pinned SHA-256s, and prints the library's
# path. For tests, CI and manual runs: point SEMAPHORE_OPENH264_PATH at the output.
#
#   native/scripts/fetch-openh264.sh [target] [dest-dir]
#     target: as crates/semaphore-media-livekit/openh264.pin names it (default: this host's,
#             e.g. linux-x86_64 or windows-x86_64)
#     dest-dir: default native/.cache/openh264 (gitignored)
#
# An already-downloaded library whose hash matches is reused. The library is Cisco's: see
# crates/semaphore-media-livekit/src/openh264.rs for why it is never bundled.
set -euo pipefail

NATIVE_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PIN="$NATIVE_DIR/crates/semaphore-media-livekit/openh264.pin"

host_target() {
  local os arch
  case "$(uname -s)" in
    Linux) os=linux ;;
    Darwin) os=macos ;;
    MINGW*|MSYS*|CYGWIN*) os=windows ;;
    *) echo "fetch-openh264: unknown OS $(uname -s)" >&2; exit 2 ;;
  esac
  case "$(uname -m)" in
    x86_64|amd64) arch=x86_64 ;;
    aarch64|arm64) arch=aarch64 ;;
    *) echo "fetch-openh264: unknown arch $(uname -m)" >&2; exit 2 ;;
  esac
  echo "$os-$arch"
}

target="${1:-$(host_target)}"
dest="${2:-$NATIVE_DIR/.cache/openh264}"

read -r _ file bz2_sha lib_sha _bz2_size < <(awk -v t="$target" '$1 == t' "$PIN") || true
if [ -z "${file:-}" ]; then
  echo "fetch-openh264: no pin for $target in $PIN" >&2
  exit 2
fi

sha256() {
  if command -v sha256sum >/dev/null; then sha256sum "$1" | cut -d' ' -f1
  else shasum -a 256 "$1" | cut -d' ' -f1; fi
}

lib="$dest/$file"
if [ -f "$lib" ] && [ "$(sha256 "$lib")" = "$lib_sha" ]; then
  echo "$lib"
  exit 0
fi

mkdir -p "$dest"
tmp="$(mktemp -d "$dest/.fetch.XXXXXX")"
trap 'rm -rf "$tmp"' EXIT
url="https://ciscobinary.openh264.org/$file.bz2"
curl -fsSL --retry 3 -o "$tmp/$file.bz2" "$url"
actual="$(sha256 "$tmp/$file.bz2")"
if [ "$actual" != "$bz2_sha" ]; then
  echo "fetch-openh264: $url has SHA-256 $actual, not the pinned $bz2_sha" >&2
  exit 1
fi
if command -v bunzip2 >/dev/null; then
  bunzip2 -c "$tmp/$file.bz2" > "$tmp/$file"
else
  py="$(command -v python3 || command -v python)"
  "$py" -c 'import bz2, sys; open(sys.argv[2], "wb").write(bz2.decompress(open(sys.argv[1], "rb").read()))' \
    "$tmp/$file.bz2" "$tmp/$file"
fi
actual="$(sha256 "$tmp/$file")"
if [ "$actual" != "$lib_sha" ]; then
  echo "fetch-openh264: $file has SHA-256 $actual, not the pinned $lib_sha" >&2
  exit 1
fi
chmod 755 "$tmp/$file"
mv -f "$tmp/$file" "$lib"
echo "$lib"
