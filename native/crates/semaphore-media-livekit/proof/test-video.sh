#!/usr/bin/env bash
# Runs the camera and screen share tests against a real LiveKit server. Run from anywhere.
#   native/crates/semaphore-media-livekit/proof/test-video.sh [cargo test filter]
#
# OPENH264=1 also fetches Cisco's pinned OpenH264 and runs the H.264 screen-share tests. The
# "library loaded after the call connected" test needs a process where nothing loaded it yet, so it
# runs on its own first; the rest then skip it by name.
set -euo pipefail
NATIVE="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
export LK_STACK_NAME="${LK_STACK_NAME:-av-video-livekit}"
"$NATIVE/scripts/lk-stack.sh" up 200 >/dev/null
trap '"$NATIVE/scripts/lk-stack.sh" down' EXIT
late=h264_that_arrives_after_connect_starts_on_the_next_call
if [ "${OPENH264:-0}" = "1" ]; then
  openh264="$("$NATIVE/scripts/fetch-openh264.sh" linux-x86_64)"
  export NATIVE_DOCKER_ARGS="${NATIVE_DOCKER_ARGS:-} -e LK_URL=ws://$LK_STACK_NAME:7880 -e RUST_LOG=warn -e SEMAPHORE_OPENH264_PATH=$openh264 -e SEMAPHORE_OPENH264_REQUIRED=1"
  "$NATIVE/scripts/in-image.sh" nice -n 10 cargo test --locked -p semaphore-media-livekit --test video "$late" -- --exact --test-threads=1 --nocapture
  # The H.264 viewer test sets a process-wide receive codec filter: no other viewer may connect
  # while it runs.
  threads=1
  skip=(--skip "$late")
else
  export NATIVE_DOCKER_ARGS="${NATIVE_DOCKER_ARGS:-} -e LK_URL=ws://$LK_STACK_NAME:7880 -e RUST_LOG=warn"
  threads=4
  # Without the library the test skips loudly on its own, like the other OpenH264 tests.
  skip=()
fi
"$NATIVE/scripts/in-image.sh" nice -n 10 cargo test --locked -p semaphore-media-livekit --test video "${@:-}" -- --test-threads="$threads" "${skip[@]}" --nocapture
