#!/usr/bin/env bash
# Write the "Desktop and Android apps" section (the native clients) of a vX.Y.Z release's notes to stdout.
#
#   scripts/release-notes.sh --section <version> <ref> <repo>
#
# .github/scripts/release-notes.sh puts the section into the combined body, above the
# server: downloads, Obtainium, and how the update feed works. No change list
# (the combined body has one). DESKTOP_TAG and ANDROID_TAG (release-parts.sh; unset means this
# release) name the release holding each app: its files have that version and, when it isn't this
# release, a link to that one. There is no native-only body: the native-only release path is
# retired, and every native release is a vX.Y.Z release.
set -euo pipefail

die() { echo "release-notes: $*" >&2; exit 1; }
[ "${1:-}" = --section ] || die "usage: $0 --section <version> <ref> <owner/repo> (a native-only body is retired)"
shift
[ $# -eq 3 ] || die "usage: $0 --section <version> <ref> <owner/repo>"
version="$1" ref="$2" repo="$3"
git rev-parse --verify --quiet "$ref^{commit}" >/dev/null || die "no commit $ref"
desktop_tag="${DESKTOP_TAG:-v$version}" android_tag="${ANDROID_TAG:-v$version}"
desktop="${desktop_tag#v}" android="${android_tag#v}"
# " from <link>" for an app that isn't in this release.
from() {
  [ "$1" = "v$version" ] || echo " from [${1#v}](https://github.com/$repo/releases/tag/$1)"
}
desktop_from="$(from "$desktop_tag")" android_from="$(from "$android_tag")"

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
| Linux, any distribution | \`Semaphore-Chat-Native-$desktop-x86_64.AppImage\` (updates itself)$desktop_from |
| Debian, Ubuntu | \`semaphore-chat-native_${desktop}_amd64.deb\`$desktop_from |
| Fedora, openSUSE | \`semaphore-chat-native-$desktop-1.x86_64.rpm\`$desktop_from |
| Windows 10/11 x64 | \`Semaphore-Chat-Native-Setup-$desktop-x64.exe\` (installer) or \`semaphore-chat-native-$desktop-windows-x86_64.zip\` (portable)$desktop_from |
| Android (arm64) | \`semaphore-chat-native-$android-android-arm64.apk\` (Android 8.0 or later)$android_from |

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
