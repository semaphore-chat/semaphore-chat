#!/usr/bin/env bash
# Runs the share bitrate tests (#1156: a 1080p60 share's estimate climbs past 8 Mbps, and the
# publisher's 100 Mbps cap comes back after a full reconnect) against a real LiveKit server, with
# Cisco's pinned OpenH264. The NVENC test needs a GPU: test-video.sh runs it with NVENC=1. Each
# test measures the estimate, so they run one at a time. Run from anywhere.
#   native/crates/semaphore-media-livekit/proof/test-share-bitrate.sh [cargo test filter]
# SHARE_BITRATE_ATTEMPTS (default 1): how often to run them before failing. A starved CI runner
# can stall the estimate near 5 Mbps (#1284); without the cap they fail every time.
set -euo pipefail
NATIVE="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
openh264="$("$NATIVE/scripts/fetch-openh264.sh" linux-x86_64)"
export LK_STACK_NAME="${LK_STACK_NAME:-av-share-bitrate-livekit}"
"$NATIVE/scripts/lk-stack.sh" up 200 >/dev/null
# A failed run prints the server's log tail first: a stalled stream often shows up only there.
trap 'rc=$?; [ "$rc" -eq 0 ] || "$NATIVE/scripts/lk-stack.sh" logs 300; "$NATIVE/scripts/lk-stack.sh" down' EXIT
export NATIVE_DOCKER_ARGS="${NATIVE_DOCKER_ARGS:-} -e LK_URL=ws://$LK_STACK_NAME:7880 -e RUST_LOG=warn -e SEMAPHORE_OPENH264_PATH=$openh264 -e SEMAPHORE_OPENH264_REQUIRED=1"
attempts="${SHARE_BITRATE_ATTEMPTS:-1}"
for ((attempt = 1; ; attempt++)); do
  rc=0
  "$NATIVE/scripts/in-image.sh" nice -n 10 cargo test --locked -p semaphore-media-livekit --test share_bitrate "${@:-}" -- --test-threads=1 --nocapture --skip an_nvenc || rc=$?
  if ((rc == 0 || attempt >= attempts)); then exit "$rc"; fi
  echo "test-share-bitrate: attempt $attempt of $attempts failed (exit $rc), trying again" >&2
done
