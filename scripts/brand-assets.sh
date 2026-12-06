#!/usr/bin/env bash
# Render every icon in the repository from branding/ (branding/README.md), in a pinned image.
#
#   scripts/brand-assets.sh            write the assets into the working tree
#   scripts/brand-assets.sh --check    exit 1 if any committed asset differs from a fresh render
#                                      (CI runs this: .github/workflows/brand-assets.yml)
#
# The image (branding/Dockerfile) pins librsvg and Pillow, so the output is byte-for-byte the same
# on any machine. Docker is the only host requirement. The network is off inside the container,
# and nothing outside the repository is written.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
mode=(--out "$ROOT")
case "${1:-}" in
  "") ;;
  --check) mode=(--check) ;;
  -h|--help) sed -n '2,10p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'; exit 0 ;;
  *) echo "brand-assets: unknown argument '$1' (try --help)" >&2; exit 2 ;;
esac

command -v docker >/dev/null 2>&1 || { echo "brand-assets: docker is required" >&2; exit 1; }
tag="$(sha256sum "$ROOT/branding/Dockerfile" | cut -c1-12)"
image="semaphore-brand:$tag"
if ! docker image inspect "$image" >/dev/null 2>&1; then
  echo "brand-assets: building $image (first use) ..." >&2
  docker build -q -t "$image" -f "$ROOT/branding/Dockerfile" "$ROOT/branding" >/dev/null
fi

exec docker run --rm --init \
  --network none \
  --user "$(id -u):$(id -g)" \
  -v "$ROOT:$ROOT" \
  -w "$ROOT" \
  -e HOME=/tmp \
  "$image" python3 -I "$ROOT/branding/generate.py" "${mode[@]}"
