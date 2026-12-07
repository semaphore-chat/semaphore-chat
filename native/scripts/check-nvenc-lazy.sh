#!/bin/sh
# The Linux x86 binary has the NVENC H.264 encoder built in, and neither libcuda nor
# libnvidia-encode is ever a link-time dependency: CUDA goes through the dlopen stubs and the
# encode API is dlopened by the probe, both only when a screen share's probe runs
# (third_party/PATCHES.md, the NVENC row).
#
#   native/scripts/check-nvenc-lazy.sh <binary>
set -eu
binary="${1:?usage: check-nvenc-lazy.sh <binary>}"
if readelf -d "$binary" | grep -E 'NEEDED.*(libcuda|libnvcuvid|libnvidia-encode)'; then
  echo "check-nvenc-lazy: $binary links a CUDA/NVIDIA library; it must only dlopen it" >&2
  exit 1
fi
# NVENC is compiled in: the probe's own message is there, and the CUDA stub's (the release binary
# is stripped, so look for strings, not symbols).
if ! grep -aq 'NVENC API entry points are not in' "$binary" \
  || ! grep -aq 'libnvidia-encode.so.1' "$binary" \
  || ! grep -aq "implib-gen: libcuda.so.1" "$binary"; then
  echo "check-nvenc-lazy: $binary has no NVENC encoder (was cuda.h missing at build time?)" >&2
  exit 1
fi
echo "check-nvenc-lazy: $binary has the NVENC encoder and doesn't link CUDA or NVENC"
