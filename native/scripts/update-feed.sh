#!/usr/bin/env bash
# Move the native update feed to a published release.
#
#   scripts/update-feed.sh <latest.json> <latest.json.sig> <target-commit>
#
# Puts the two files, as latest.json and latest.json.sig, on the fixed pre-release
# native-preview-feed (FEED_TAG), whose asset URL installed desktop copies have compiled in.
# Run it LAST, after the versioned release is published and every file the manifest names is
# checked to be there, so the feed never names a file that isn't. The desktop's version (the top
# level) and Android's (the APK entry's) are compared separately, and neither ever goes back: if
# one would, the feed is left alone, so re-running an old release changes nothing. It fails when
# one app is newer and the other older: that newer build doesn't reach anyone. Creates the feed
# release (at <target-commit>) if it doesn't exist, and keeps its title and description current.
#
# Safe to re-run, and a failure never leaves a half-written feed behind for long:
#   1. both files are uploaded under temporary names (latest.json.new, latest.json.sig.new),
#      so a failed upload leaves the live pair untouched;
#   2. then swapped in, the signature first: delete the live file, rename the new one (two quick
#      API calls each). A client reading in between fails one check and retries an hour later;
#   3. then both live files are downloaded and compared byte for byte with the inputs. Any
#      difference fails the run; running the script again repairs it.
# A feed that already serves exactly these bytes is left alone.
#
# Needs gh with GH_TOKEN (contents: write) and GH_REPO, and jq. Callers: release.yml's `feed`
# job, in the concurrency group native-release-feed.
# Manual recovery: native/docs/packaging.md, "The update feed".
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
jq -er .version "$manifest" >/dev/null || die "$manifest has no version"
# "<desktop version> <Android version>" of a manifest.
versions() {
  jq -er '"\(.version) \(([.artifacts[]? | select(.kind == "apk") | .version] | first) // .version)"' "$1"
}
both="$(versions "$manifest")" || die "can't read the versions of $manifest"
read -r desktop android <<<"$both"
version="desktop $desktop, Android $android"

# older A B: is version A lower than B?
older() { [ "$1" != "$2" ] && [ "$(printf '%s\n%s\n' "$1" "$2" | sort -V | head -1)" = "$1" ]; }

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/new" "$work/current" "$work/check"
cp "$manifest" "$work/new/latest.json"
cp "$signature" "$work/new/latest.json.sig"
cp "$manifest" "$work/new/latest.json.new"
cp "$signature" "$work/new/latest.json.sig.new"

summary() {
  echo "$1"
  if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then echo "$1" >> "$GITHUB_STEP_SUMMARY"; fi
}

# The feed's assets as "<id> <name>" lines.
assets() {
  gh api "repos/$GH_REPO/releases/tags/$FEED_TAG" --jq '.assets[] | "\(.id) \(.name)"'
}
asset_id() { assets | awk -v name="$1" '$2 == name { print $1 }'; }

# Whether the live pair is exactly the new pair.
serves_new() {
  rm -f "$work/check"/*
  gh release download "$FEED_TAG" --pattern latest.json --pattern latest.json.sig \
    --dir "$work/check" 2>/dev/null || return 1
  cmp -s "$work/check/latest.json" "$work/new/latest.json" \
    && cmp -s "$work/check/latest.json.sig" "$work/new/latest.json.sig"
}

if ! gh release view "$FEED_TAG" >/dev/null 2>&1; then
  gh release create "$FEED_TAG" --target "$target" --prerelease --latest=false \
    --title "$TITLE" --notes "$NOTES" "$work/new/latest.json" "$work/new/latest.json.sig"
  serves_new || die "the new feed release doesn't serve the files just uploaded"
  summary "feed: created https://github.com/$GH_REPO/releases/download/$FEED_TAG/latest.json -> $version"
  exit 0
fi

if serves_new; then
  summary "feed: already serves $version; nothing to do"
  gh release edit "$FEED_TAG" --title "$TITLE" --notes "$NOTES" --prerelease --latest=false >/dev/null
  exit 0
fi

if ! gh release download "$FEED_TAG" --pattern latest.json --dir "$work/current" 2>/dev/null; then
  # Nothing to compare with only if the feed really has none: otherwise it could go back.
  live_id="$(asset_id latest.json)" || die "can't list the feed's assets: run this script again"
  [ -z "$live_id" ] || die "the feed has a latest.json that can't be downloaded: run this script again"
else
  if live="$(versions "$work/current/latest.json" 2>/dev/null)"; then
    read -r live_desktop live_android <<<"$live"
    if older "$desktop" "$live_desktop" || older "$android" "$live_android"; then
      at="the feed is at desktop $live_desktop, Android $live_android, and this is $version"
      if older "$live_desktop" "$desktop" || older "$live_android" "$android"; then
        die "$at: one app is newer and the other would go back, so the feed is left as it is (native/docs/packaging.md, \"If a release run fails\")"
      fi
      echo "::warning::$at: it would go back, so it is left as it is"
      exit 0
    fi
  fi
fi

# 1. Stage both under temporary names: the live pair is untouched if this fails.
gh release upload "$FEED_TAG" "$work/new/latest.json.sig.new" "$work/new/latest.json.new" --clobber

# 2. Swap, the signature first.
swap() {
  local name="$1" staged old
  staged="$(asset_id "$name.new")"
  [ -n "$staged" ] || die "$name.new is not on the feed release"
  old="$(asset_id "$name")"
  if [ -n "$old" ]; then
    gh api -X DELETE "repos/$GH_REPO/releases/assets/$old" >/dev/null
  fi
  gh api -X PATCH "repos/$GH_REPO/releases/assets/$staged" -f "name=$name" >/dev/null
}
swap latest.json.sig
swap latest.json

# 3. Verify what the feed serves now.
serves_new || die "after the swap the feed doesn't serve the new latest.json and latest.json.sig: run this script again"
gh release edit "$FEED_TAG" --title "$TITLE" --notes "$NOTES" --prerelease --latest=false >/dev/null
summary "feed: https://github.com/$GH_REPO/releases/download/$FEED_TAG/latest.json -> $version"
