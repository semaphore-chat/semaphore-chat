#!/usr/bin/env bash
# Every step of verify.sh is in exactly one part, and the workflow runs every part. No image, no
# network: verify.sh --list runs nothing.
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
workflow="$here/../../.github/workflows/native.yml"
fail() { echo "test-verify-parts: $*" >&2; exit 1; }

# Fails by itself on a step whose first argument is no part.
all="$("$here/verify.sh" --list)" || fail "verify.sh --list failed"
written="$(grep -cE '^[[:space:]]*step ' "$here/verify.sh")"
listed="$(grep -c . <<<"$all")"
[ "$written" = "$listed" ] || fail "verify.sh has $written step lines but lists $listed"
twice="$(cut -f2 <<<"$all" | sort | uniq -d)"
[ -z "$twice" ] || fail "step names used twice: $twice"

by_part=""
for part in $(sed -n 's/^PARTS="\(.*\)"$/\1/p' "$here/verify.sh"); do
  steps="$("$here/verify.sh" --list --part "$part")"
  [ -n "$steps" ] || fail "part $part has no steps"
  by_part+="$steps"$'\n'
  grep -qE -- "--part $part([^a-z-]|$)" "$workflow" || fail "native.yml never runs --part $part"
done
[ "$(grep . <<<"$by_part" | sort)" = "$(sort <<<"$all")" ] || fail "the parts don't add up to the full list"
echo "test-verify-parts: $listed steps, each in one part, every part run by native.yml"
