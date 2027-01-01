#!/usr/bin/env bash
# The guard of third_party/vendor/zbus-4 and zvariant-4 (see third_party/PATCHES.md), and of the
# fixed versions the other majors need:
#   zbus      RUSTSEC-2026-0724, fixed in 5.19.1 and 6.9.0
#   zvariant  RUSTSEC-2026-0741, fixed in 5.15.2
# Fails when the lock takes a version without the fix from a registry (a bump went past a patch),
# or when a copy is in no dependency's tree any more (delete it).
#
#   scripts/check-zbus-patched.sh [Cargo.lock]
set -euo pipefail

lock="${1:-$(dirname "${BASH_SOURCE[0]}")/../Cargo.lock}"

# One line per entry: name, version, whether it comes from a registry, whether it is unused.
entries="$(awk '
  function flush() { if (name == "zbus" || name == "zvariant") print name, version, source, unused; name = ""; source = "path" }
  /^\[\[/ { flush(); unused = ($0 == "[[patch.unused]]") ? "unused" : "used"; next }
  $1 == "name" { gsub(/"/, "", $3); name = $3 }
  $1 == "version" { gsub(/"/, "", $3); version = $3 }
  $1 == "source" { source = "registry" }
  END { flush() }
' "$lock")"

# before <version> <version>: the first is older than the second.
before() { [ "$1" != "$2" ] && [ "$(printf '%s\n%s\n' "$1" "$2" | sort -V | head -n1)" = "$1" ]; }

lacks_fix() { # <name> <version>
  case "$1 $2" in
    "zbus 6."*) before "$2" 6.9.0 ;;
    "zbus "*) before "$2" 5.19.1 ;;
    *) before "$2" 5.15.2 ;;
  esac
}

failed=0
while read -r name version source unused; do
  [ -n "$name" ] || continue
  advisory=RUSTSEC-2026-0724
  [ "$name" = zbus ] || advisory=RUSTSEC-2026-0741
  if [ "$unused" = unused ]; then
    echo "check-zbus-patched: nothing uses the patched $name $version: delete the copy (third_party/PATCHES.md)" >&2
    failed=1
  elif [ "$source" = registry ] && lacks_fix "$name" "$version"; then
    echo "check-zbus-patched: $name $version from crates.io lacks the $advisory fix (third_party/PATCHES.md)" >&2
    failed=1
  fi
done <<<"$entries"
[ "$failed" = 0 ] || exit 1
echo "check-zbus-patched: every zbus and zvariant has its fix"
