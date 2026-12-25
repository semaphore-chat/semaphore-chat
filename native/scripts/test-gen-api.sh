#!/usr/bin/env bash
# Proves gen-api.sh --check can fail: it accepts the tree, then must refuse a copy of one
# generated file with a line edited by hand. Needs the build image, as gen-api.sh does.
set -euo pipefail

NATIVE_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
files=(crates/semaphore-wire/src/generated.rs crates/semaphore-wire/src/events.rs
  crates/semaphore-api/src/generated.rs)

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
for file in "${files[@]}"; do
  mkdir -p "$work/$(dirname "$file")"
  cp "$NATIVE_DIR/$file" "$work/$file"
done
echo "// edited by hand" >>"$work/${files[2]}"

if output="$(GEN_API_COMMITTED="$work" "$NATIVE_DIR/scripts/gen-api.sh" --check 2>&1)"; then
  echo "test-gen-api: an edited generated file passed the check" >&2
  exit 1
fi
if ! grep -qx "out of date: ${files[2]}" <<<"$output" ||
  [ "$(grep -c '^out of date: ' <<<"$output")" != 1 ]; then
  echo "$output" >&2
  echo "test-gen-api: the check failed for another reason" >&2
  exit 1
fi
echo "test-gen-api: an edited ${files[2]} is refused"
