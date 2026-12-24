#!/usr/bin/env bash
# Write the "Desktop and Android apps" section (the native clients) of a vX.Y.Z release's notes to stdout.
#
#   scripts/release-notes.sh --section <version> <ref> <repo>
#
# .github/scripts/release-notes.sh puts the section into the combined body, above the
# server: downloads, Obtainium, and how the update feed works. No change list
# (the combined body has one). There is no native-only body: the native-only release path is
# retired, and every native release is a vX.Y.Z release.
set -euo pipefail

die() { echo "release-notes: $*" >&2; exit 1; }
[ "${1:-}" = --section ] || die "usage: $0 --section <version> <ref> <owner/repo> (a native-only body is retired)"
shift
[ $# -eq 3 ] || die "usage: $0 --section <version> <ref> <owner/repo>"
version="$1" ref="$2" repo="$3"
git rev-parse --verify --quiet "$ref^{commit}" >/dev/null || die "no commit $ref"

heading="## Desktop and Android apps"
intro="The Semaphore Chat apps for Linux, Windows and Android."
# The importer: native/crates/semaphore-app/src/electron_import.rs. No session is carried over.
electron="The old Electron app is no longer built; 0.16.1 was its last version. Install the app below: on its first start it can take over your server address and some settings from the old one. You sign in again."

cat <<EOF
$heading

$intro

$electron

| Platform | Download |
|---|---|
| Linux, any distribution | \`Semaphore-Chat-Native-$version-x86_64.AppImage\` (updates itself) |
| Debian, Ubuntu | \`semaphore-chat-native_${version}_amd64.deb\` |
| Fedora, openSUSE | \`semaphore-chat-native-$version-1.x86_64.rpm\` |
| Windows 10/11 x64 | \`Semaphore-Chat-Native-Setup-$version-x64.exe\` (installer) or \`semaphore-chat-native-$version-windows-x86_64.zip\` (portable) |
| Android (arm64) | \`semaphore-chat-native-$version-android-arm64.apk\` (Android 8.0 or later) |

The Windows files are not code-signed yet, so SmartScreen warns before the first start.
On Android, install the APK directly: a release build updates itself from the signed feed
(Android asks once for permission to install apps from this app). Or add this repository to
[Obtainium](https://github.com/ImranR98/Obtainium) with the release
title filter \`^Semaphore Chat\` and the APK filter \`android-arm64\\.apk$\` to be offered
each new version. There is no Play Store or
F-Droid listing. A debug build of the app must be uninstalled first (it is signed with another key).

EOF

cat <<EOF
\`native-latest.json\` is these apps' update manifest and \`native-latest.json.sig\` its
Ed25519 signature; installed desktop and Android copies read the same two files from the
[native update feed](https://github.com/$repo/releases/tag/native-preview-feed) and refuse
an unsigned or wrongly signed feed. \`SHA256SUMS\` lists the SHA-256 of every file in this release.
EOF
