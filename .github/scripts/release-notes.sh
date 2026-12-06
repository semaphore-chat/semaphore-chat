#!/usr/bin/env bash
# Write the body of a full vX.Y.Z GitHub release to stdout: one body for the server, the web
# app, the Electron desktop app and the native clients.
#
#   .github/scripts/release-notes.sh <version> <owner/repo> <changes-file> [<native-section-file>]
#
# 1. What changed: the `## [X.Y.Z]` section of CHANGELOG.md when there is one (the release
#    procedure writes it before tagging), else <changes-file> (release.yml passes GitHub's
#    generated notes when it publishes, a commit list in a dry run).
# 2. Downloads: the Electron files, the container images and the Helm chart.
# 3. The native section (native/scripts/release-notes.sh --section), when the release ships
#    native.
# Run from the repository root.
set -euo pipefail

die() { echo "release-notes: $*" >&2; exit 1; }
[ $# -eq 3 ] || [ $# -eq 4 ] || die "usage: $0 <version> <owner/repo> <changes-file> [<native-section-file>]"
version="$1" repo="$2" changes="$3" native="${4:-}"
[ -f "$changes" ] || die "no changes file at $changes"
[ -z "$native" ] || [ -s "$native" ] || die "no native section at $native"
[ -f CHANGELOG.md ] || die "run from the repository root (no CHANGELOG.md)"
image="ghcr.io/${repo,,}"

# The changelog section: from its heading (left out) to the next `## [` heading.
section="$(awk -v head="## [$version]" '
  index($0, head) == 1 { inside = 1; next }
  inside && /^## \[/ { exit }
  inside { print }
' CHANGELOG.md)"
# Trim leading and trailing blank lines.
section="$(printf '%s\n' "$section" | sed -e '/./,$!d' | tac | sed -e '/./,$!d' | tac)"
if [ -n "$section" ]; then
  printf '%s\n' "$section"
else
  cat "$changes"
fi

cat <<EOF

## Downloads

### Desktop app (Electron)

| Platform | Download |
|---|---|
| Windows 10/11 x64 | \`Semaphore-Chat-Setup-$version.exe\` |
| Linux, any distribution | \`Semaphore-Chat-$version.AppImage\` |
| Debian, Ubuntu | \`semaphore-chat_${version}_amd64.deb\` |
| Fedora, openSUSE | \`semaphore-chat-$version.x86_64.rpm\` |

Installed copies update themselves (\`latest.yml\`, \`latest-linux.yml\`).

### Server

- Images, tagged \`$version\`: \`$image-backend\`, \`$image-frontend\`, \`$image-replay-worker\` and \`$image-recorder\`
- Helm chart: \`oci://ghcr.io/${repo,,}/charts/semaphore-chat\`, version \`$version\`
EOF

if [ -n "$native" ]; then
  echo
  cat "$native"
fi
