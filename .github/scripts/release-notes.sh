#!/usr/bin/env bash
# Write the body of a vX.Y.Z GitHub release to stdout: one body for the server, the web app and
# the native clients.
#
#   .github/scripts/release-notes.sh <version> <owner/repo> <changes-file> <native-section-file>
#
# 1. A table of the current version of each part, from SERVER_TAG, DESKTOP_TAG and ANDROID_TAG
#    (release-parts.sh; unset means this release).
# 2. What changed: the `## [X.Y.Z]` section of CHANGELOG.md when there is one (the release
#    procedure writes it before tagging), else <changes-file> (release.yml passes GitHub's
#    generated notes when it publishes, a commit list in a dry run). Its `Parts:` line is left out.
# 3. The native apps (native/scripts/release-notes.sh --section). When neither app is in this
#    release, one line linking the current ones instead, and <native-section-file> is not read.
# 4. The container images and the Helm chart, at the server's version.
# Run from the repository root.
set -euo pipefail

die() { echo "release-notes: $*" >&2; exit 1; }
[ $# -eq 4 ] || die "usage: $0 <version> <owner/repo> <changes-file> <native-section-file>"
version="$1" repo="$2" changes="$3" native="$4"
server_tag="${SERVER_TAG:-v$version}"
desktop_tag="${DESKTOP_TAG:-v$version}"
android_tag="${ANDROID_TAG:-v$version}"
apps=false
if [ "$desktop_tag" = "v$version" ] || [ "$android_tag" = "v$version" ]; then apps=true; fi
[ -f "$changes" ] || die "no changes file at $changes"
[ "$apps" = false ] || [ -s "$native" ] || die "no native section at $native"
[ -f CHANGELOG.md ] || die "run from the repository root (no CHANGELOG.md)"
image="ghcr.io/${repo,,}"

# The changelog section: from its heading (left out) to the next `## [` heading.
section="$(awk -v head="## [$version]" '
  index($0, head) == 1 { inside = 1; next }
  inside && /^## \[/ { exit }
  inside && tolower($0) !~ /^parts:/ { print }
' CHANGELOG.md)"
# Trim leading and trailing blank lines.
section="$(printf '%s\n' "$section" | sed -e '/./,$!d' | tac | sed -e '/./,$!d' | tac)"

cat <<EOF
| Part | Version |
|---|---|
| Server and web app | ${server_tag#v} |
| Desktop app (Linux, Windows) | ${desktop_tag#v} |
| Android app | ${android_tag#v} |

EOF

if [ -n "$section" ]; then
  printf '%s\n' "$section"
else
  cat "$changes"
fi

app_link() { echo "[${1#v}](https://github.com/$repo/releases/tag/$1)"; }

echo
if [ "$apps" = true ]; then
  cat "$native"
elif [ "$desktop_tag" = "$android_tag" ]; then
  echo "The desktop and Android apps don't change in this release. Current apps: $(app_link "$desktop_tag")."
else
  echo "The desktop and Android apps don't change in this release. Current apps: desktop $(app_link "$desktop_tag"), Android $(app_link "$android_tag")."
fi

cat <<EOF

## Server

- Images, tagged \`${server_tag#v}\`: \`$image-backend\`, \`$image-frontend\` and \`$image-recorder\`
- Helm chart: \`oci://ghcr.io/${repo,,}/charts/semaphore-chat\`, version \`${server_tag#v}\`
EOF
