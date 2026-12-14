#!/usr/bin/env bash
# Tests the PR-section splice of ui-review-report.py (used by ui-review.sh and
# android-ui-review.sh) on sample descriptions. No GitHub, no Docker, no network.
#
#   native/scripts/test-ui-review-splice.sh
set -uo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
fail=0

cat >"$work/block.md" <<'BLOCK'
<!-- android-ui-review:start -->
## Android UI review

2 changed · base 1111111 (origin/main) → head 2222222 · exact pixels
<!-- android-ui-review:end -->
BLOCK
clean="$(<"$work/block.md")"
clean="${clean%$'\n'}"
attribution=$'🤖 Generated with [Claude Code](https://claude.com/claude-code)\n\nhttps://claude.ai/code/session_abc\n'

check() { # <name> <body> <expected>
  local name="$1"
  printf '%s' "$2" >"$work/body.md"
  printf '%s' "$3" >"$work/expected.md"
  if ! python3 "$here/ui-review-report.py" splice --flavour android \
    --body "$work/body.md" --block "$work/block.md" --out "$work/out.md" >/dev/null; then
    echo "FAIL $name: splice failed"
    fail=1
    return
  fi
  if diff -u "$work/expected.md" "$work/out.md" >&2; then
    echo "ok   $name"
  else
    echo "FAIL $name"
    fail=1
  fi
}

check "attribution: section above it, attribution last" \
  $'## Summary\n\nA change.\n\n'"$attribution" \
  $'## Summary\n\nA change.\n\n'"$clean"$'\n\n'"$attribution"

check "no attribution: appended" \
  $'## Summary\n\nA change.\n' \
  $'## Summary\n\nA change.\n\n'"$clean"$'\n'

check "empty description" "" "$clean"$'\n'

check "existing section: replaced in place, attribution kept" \
  $'## Summary\n\n<!-- android-ui-review:start -->\n## Android UI review\n\nold\n<!-- android-ui-review:end -->\n\n'"$attribution" \
  $'## Summary\n\n'"$clean"$'\n\n'"$attribution"

check "other review's section: untouched, ours above the attribution" \
  $'## Summary\n\n<!-- native-ui-review:start -->\n## Native UI review\n\nstays\n<!-- native-ui-review:end -->\n\n'"$attribution" \
  $'## Summary\n\n<!-- native-ui-review:start -->\n## Native UI review\n\nstays\n<!-- native-ui-review:end -->\n\n'"$clean"$'\n\n'"$attribution"

check "attribution only: section above it" \
  "$attribution" \
  "$clean"$'\n\n'"$attribution"

exit "$fail"
