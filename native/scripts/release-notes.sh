#!/usr/bin/env bash
# Write the native part of a release's notes to stdout.
#
#   scripts/release-notes.sh [--section] <version> <ref> <repo>
#
# --section: the "Native clients (preview)" section of a full vX.Y.Z release, which
# .github/scripts/release-notes.sh puts into the combined body next to Electron, the server and
# the change list: downloads, Obtainium, and how the update feed works. No change list (the
# combined body has one).
#
# Without it: the whole body of a native-only native-vX.Y.Z release: the same section, then the
# commits that touch native/ since the previous native-v* or v* tag reachable from <ref> (merges
# left out), or the latest 100 when there is none. <ref> is what is released (the tag on a tag
# build, the commit on a dispatch). Needs the full history (actions/checkout with fetch-depth: 0).
set -euo pipefail

die() { echo "release-notes: $*" >&2; exit 1; }
section=false
if [ "${1:-}" = --section ]; then section=true; shift; fi
[ $# -eq 3 ] || die "usage: $0 [--section] <version> <ref> <owner/repo>"
version="$1" ref="$2" repo="$3"
git rev-parse --verify --quiet "$ref^{commit}" >/dev/null || die "no commit $ref"

if $section; then
  heading="## Native clients (preview)"
  intro="The native Semaphore Chat clients (Rust: GPUI on the desktop, Jetpack Compose on Android) are
a **preview** next to the Electron app, which stays the supported desktop client. Expect rough edges."
else
  heading="**Preview** of the native Semaphore Chat clients"
  intro="Rust: GPUI on the desktop, Jetpack Compose on Android. Released next to the Electron app, which is
unchanged and stays the supported client. Expect rough edges."
fi

cat <<EOF
$heading

$intro

| Platform | Download |
|---|---|
| Linux, any distribution | \`Semaphore-Chat-Native-$version-x86_64.AppImage\` (updates itself) |
| Debian, Ubuntu | \`semaphore-chat-native_${version}_amd64.deb\` |
| Fedora, openSUSE | \`semaphore-chat-native-$version-1.x86_64.rpm\` |
| Windows 10/11 x64 | \`Semaphore-Chat-Native-Setup-$version-x64.exe\` (installer) or \`semaphore-chat-native-$version-windows-x86_64.zip\` (portable) |
| Android (arm64) | \`semaphore-chat-native-$version-android-arm64.apk\` (Android 8.0 or later) |

The Windows files are not code-signed yet, so SmartScreen warns before the first start.
On Android, install the APK directly, or add this repository to
[Obtainium](https://github.com/ImranR98/Obtainium) with "Include prereleases" on, the release
title filter \`^Semaphore Chat\` and the APK filter \`android-arm64\\.apk$\` to be offered
each new version. There is no Play Store or
F-Droid listing. A debug build of the app must be uninstalled first (it is signed with another key).

EOF

if $section; then
  cat <<EOF
\`native-latest.json\` is the native desktop update manifest and \`native-latest.json.sig\` its
Ed25519 signature; installed native copies read the same two files from the
[native update feed](https://github.com/$repo/releases/tag/native-preview-feed) and refuse
an unsigned or wrongly signed feed. \`SHA256SUMS\` lists the SHA-256 of every file in this release.
EOF
  exit 0
fi

tag="native-v$version"
cat <<EOF
\`SHA256SUMS\` lists every file's SHA-256. \`latest.json\` is the update feed's manifest and
\`latest.json.sig\` its Ed25519 signature; installed desktop copies read them from the
[native update feed](https://github.com/$repo/releases/tag/native-preview-feed) and refuse
an unsigned or wrongly signed feed.

EOF

# The newest release tag before <ref> that shipped native (native-v*, or v* from 0.12.0 on):
# describe from the parent, so a tag on <ref> itself (the tag build) isn't its own previous
# release.
previous=""
if git rev-parse --verify --quiet "$ref^" >/dev/null; then
  previous="$(git describe --tags --abbrev=0 --match 'native-v*' --match 'v[0-9]*.[0-9]*.[0-9]*' \
    "$ref^" 2>/dev/null || true)"
fi

if [ -n "$previous" ]; then
  echo "## Changes in native/ since $previous"
  range="$previous..$ref"
  limit=()
else
  echo "## Recent changes in native/ (first preview release)"
  range="$ref"
  limit=(--max-count=100)
fi
echo
changes="$(git log --no-merges "${limit[@]}" --format='- %s (%h)' "$range" -- ':(top)native/')"
if [ -n "$changes" ]; then
  printf '%s\n' "$changes"
else
  echo "- No commits touched native/."
fi
if [ -n "$previous" ]; then
  echo
  echo "Full diff: https://github.com/$repo/compare/$previous...$tag"
fi
