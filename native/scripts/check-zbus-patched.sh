#!/usr/bin/env bash
# The guard of third_party/vendor/zbus and zbus-4 (RUSTSEC-2026-0724, see third_party/PATCHES.md).
# Fails when the lock has a zbus before 6.9 that isn't one of our copies (a bump went past the
# patch), or when a copy is in no dependency's tree any more (delete it).
#
#   scripts/check-zbus-patched.sh [Cargo.lock]
set -euo pipefail

lock="${1:-$(dirname "${BASH_SOURCE[0]}")/../Cargo.lock}"

# One line per zbus entry: version, whether it comes from a registry, whether it is unused.
entries="$(awk '
  function flush() { if (name == "zbus") print version, source, unused; name = ""; source = "path" }
  /^\[\[/ { flush(); unused = ($0 == "[[patch.unused]]") ? "unused" : "used"; next }
  $1 == "name" { gsub(/"/, "", $3); name = $3 }
  $1 == "version" { gsub(/"/, "", $3); version = $3 }
  $1 == "source" { source = "registry" }
  END { flush() }
' "$lock")"

failed=0
while read -r version source unused; do
  [ -n "$version" ] || continue
  major="${version%%.*}"
  rest="${version#*.}"
  minor="${rest%%.*}"
  if [ "$unused" = unused ]; then
    echo "check-zbus-patched: nothing uses the patched zbus $version: delete the copy (third_party/PATCHES.md)" >&2
    failed=1
  elif [ "$source" = registry ] && { [ "$major" -lt 6 ] || { [ "$major" = 6 ] && [ "$minor" -lt 9 ]; }; }; then
    echo "check-zbus-patched: zbus $version from crates.io lacks the RUSTSEC-2026-0724 fix: move our copy to it" >&2
    failed=1
  fi
done <<<"$entries"
[ "$failed" = 0 ] || exit 1
echo "check-zbus-patched: every zbus before 6.9 is a patched copy"
