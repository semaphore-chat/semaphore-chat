#!/usr/bin/env bash
# Move the native update feed to a published release.
#
#   scripts/update-feed.sh <latest.json> <latest.json.sig> <target-commit>
#
# Uploads the two files, as latest.json and latest.json.sig, to the fixed pre-release
# native-preview-feed (FEED_TAG), whose asset URL installed desktop copies have compiled in.
# Run it LAST, after the versioned release is published and every file the manifest names is
# checked to be there, so the feed never names a file that isn't. An older version never
# replaces a newer one: re-running an old release leaves the feed alone. Creates the feed
# release (at <target-commit>) if it doesn't exist, and keeps its title and description current.
#
# Needs gh with GH_TOKEN (contents: write) and GH_REPO. Callers: release.yml (a vX.Y.Z release)
# and native-release.yml (a native-vX.Y.Z release); both run it in the concurrency group
# native-release-feed so two feed updates never interleave.
set -euo pipefail

die() { echo "update-feed: $*" >&2; exit 1; }
[ $# -eq 3 ] || die "usage: $0 <latest.json> <latest.json.sig> <target-commit>"
manifest="$1" signature="$2" target="$3"
: "${GH_REPO:?GH_REPO must be set}"
FEED_TAG="${FEED_TAG:-native-preview-feed}"
TITLE="Native update feed"
NOTES="The update feed of the native desktop client: latest.json and its Ed25519 signature, replaced by each release that ships the native client. Downloads are on the versioned releases."

[ -s "$manifest" ] || die "no manifest at $manifest"
[ -s "$signature" ] || die "no signature at $signature"
version="$(jq -er .version "$manifest")" || die "$manifest has no version"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
# The feed's asset names are fixed: the client fetches .../latest.json and .../latest.json.sig.
cp "$manifest" "$work/latest.json"
cp "$signature" "$work/latest.json.sig"

if gh release view "$FEED_TAG" >/dev/null 2>&1; then
  mkdir -p "$work/current"
  if gh release download "$FEED_TAG" --pattern latest.json --dir "$work/current" 2>/dev/null; then
    current="$(jq -r .version "$work/current/latest.json")"
    newest="$(printf '%s\n%s\n' "$current" "$version" | sort -V | tail -1)"
    if [ "$current" != "$version" ] && [ "$newest" = "$current" ]; then
      echo "::warning::the feed is at $current, newer than $version: left as it is"
      exit 0
    fi
  fi
  gh release upload "$FEED_TAG" "$work/latest.json" "$work/latest.json.sig" --clobber
  gh release edit "$FEED_TAG" --title "$TITLE" --notes "$NOTES" --prerelease --latest=false >/dev/null
else
  gh release create "$FEED_TAG" --target "$target" --prerelease --latest=false \
    --title "$TITLE" --notes "$NOTES" "$work/latest.json" "$work/latest.json.sig"
fi
line="feed: https://github.com/$GH_REPO/releases/download/$FEED_TAG/latest.json -> $version"
echo "$line"
if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then echo "$line" >> "$GITHUB_STEP_SUMMARY"; fi
