#!/usr/bin/env bash
# Fails if a linked binary contains the OpenH264 encoder compiled into the prebuilt libwebrtc.
#
#   native/scripts/check-no-static-openh264.sh <binary> <target-dir>
#
# Only Cisco's own binary, downloaded separately at runtime, carries Cisco's patent licence
# (crates/semaphore-media-livekit/src/openh264.rs), so the copy inside libwebrtc must never be
# linked. Nothing references it today and the linker drops it; this keeps it that way. It looks
# for the encoder's own log strings, which survive stripping, unlike symbols. The libwebrtc
# archive under <target-dir> is the control: it must contain them, or this check is blind.
set -euo pipefail

binary="${1:?usage: check-no-static-openh264.sh <binary> <target-dir>}"
target_dir="${2:?usage: check-no-static-openh264.sh <binary> <target-dir>}"
pattern='CWelsH264SVCEncoder'

control="$(find "$target_dir" \( -name libwebrtc.a -o -name webrtc.lib \) -path '*livekit*' 2>/dev/null | head -n 1)"
if [ -z "$control" ]; then
  echo "check-no-static-openh264: no libwebrtc archive under $target_dir to check the pattern against" >&2
  exit 2
fi
if ! grep -a -q "$pattern" "$control"; then
  echo "check-no-static-openh264: $control doesn't contain '$pattern', so this check can't see OpenH264" >&2
  exit 2
fi

count="$(grep -a -c "$pattern" "$binary" || true)"
if [ "$count" != 0 ]; then
  echo "check-no-static-openh264: $binary contains libwebrtc's OpenH264 encoder ('$pattern' x$count)." >&2
  echo "Something references webrtc::H264Encoder or OpenH264's Wels* functions; use the runtime" >&2
  echo "OpenH264 in webrtc-sys src/openh264 instead." >&2
  exit 1
fi
echo "check-no-static-openh264: $binary has no OpenH264 encoder (control: $control has it)"
