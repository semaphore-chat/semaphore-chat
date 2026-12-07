#!/bin/sh
# The Linux x86 binary has the VA-API H.264 encoder built in, and libva is never a link-time
# dependency: the encoder reaches libva and libva-drm through dlopen stubs, loaded only when a
# screen share's probe runs (third_party/PATCHES.md, the VA-API row).
#
#   native/scripts/check-vaapi-lazy.sh <binary>
set -eu
binary="${1:?usage: check-vaapi-lazy.sh <binary>}"
if readelf -d "$binary" | grep -E 'NEEDED.*libva'; then
  echo "check-vaapi-lazy: $binary links libva; it must only dlopen it" >&2
  exit 1
fi
# VA-API is compiled in: the probe's own message is there, and the dlopen stub's (the release
# binary is stripped, so look for strings, not symbols).
if ! grep -aq 'skipped before vaInitialize' "$binary" \
  || ! grep -aq "implib-gen: libva.so.2" "$binary"; then
  echo "check-vaapi-lazy: $binary has no VA-API encoder (was libva's pkg-config missing at build time?)" >&2
  exit 1
fi
echo "check-vaapi-lazy: $binary has the VA-API encoder and doesn't link libva"
