#!/usr/bin/env bash
# Cut the desktop client's static fonts (crates/semaphore-ui/assets/fonts) from the design
# system's variable fonts (design/fonts), with fonttools in a pinned container.
#
#   native/scripts/gen-fonts.sh          # write the TTFs and SOURCES
#   native/scripts/gen-fonts.sh --check  # fail if a fresh cut differs from the committed files
#
# Why static files: GPUI's text system draws a variable font at its default instance only (see
# native/tools/fonts/instance_fonts.py). semaphore-ui's font tests check SOURCES against
# design/fonts, so a change there fails `cargo test` until this is run again.
#
# Runs in Docker on the default network (pip needs it); it creates and removes no network.
set -euo pipefail

NATIVE_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ROOT="$(cd "$NATIVE_DIR/.." && pwd)"
ASSETS="$NATIVE_DIR/crates/semaphore-ui/assets/fonts"
# python:3.13-slim, pinned by digest, and fonttools pinned: a newer instancer may cut other bytes.
IMAGE="python@sha256:e48f59cdba69a3cbd9ed2cf0f348d90d45a8d350d98134cf1070bc106ee9ed90"
FONTTOOLS="fonttools==4.60.1"

check=0
[ "${1:-}" = --check ] && check=1

"$ROOT/design/fonts/fetch.sh" --check >/dev/null

out="$(mktemp -d "${TMPDIR:-/tmp}/gen-fonts.XXXXXX")"
trap 'rm -rf "$out"' EXIT

docker run --rm --name "gen-fonts-$$" \
  --user "$(id -u):$(id -g)" -e HOME=/tmp -e PIP_DISABLE_PIP_VERSION_CHECK=1 \
  -v "$ROOT/design/fonts:/in:ro" \
  -v "$NATIVE_DIR/tools/fonts:/tool:ro" \
  -v "$out:/out" \
  "$IMAGE" sh -c "pip install -q --user --no-warn-script-location '$FONTTOOLS' && python -P /tool/instance_fonts.py /in /out"

generated=(SOURCES Figtree-400.ttf Figtree-400-italic.ttf Figtree-500.ttf Figtree-600.ttf
  BricolageGrotesque-600.ttf BricolageGrotesque-700.ttf)
if (( check )); then
  status=0
  for name in "${generated[@]}"; do
    if ! cmp -s "$out/$name" "$ASSETS/$name"; then
      echo "gen-fonts: $name differs from a fresh cut (run native/scripts/gen-fonts.sh)" >&2
      status=1
    fi
  done
  (( status == 0 )) && echo "gen-fonts: fonts up to date"
  exit "$status"
fi
for name in "${generated[@]}"; do
  cp "$out/$name" "$ASSETS/$name"
done
echo "gen-fonts: wrote ${#generated[@]} files to $ASSETS"
