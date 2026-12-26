#!/usr/bin/env bash
# Runs the encoder-tap tests against a real LiveKit server (a share nobody watches is still tapped
# at full size), with Cisco's pinned OpenH264. Run from anywhere.
#   native/crates/semaphore-media-livekit/proof/test-encoder-tap.sh [cargo test filter]
set -euo pipefail
NATIVE="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
openh264="$("$NATIVE/scripts/fetch-openh264.sh" linux-x86_64)"
export LK_STACK_NAME="${LK_STACK_NAME:-av-encoder-tap-livekit}"
"$NATIVE/scripts/lk-stack.sh" up 200 >/dev/null
# A failed run prints the server's log tail first: a stalled stream often shows up only there.
trap 'rc=$?; [ "$rc" -eq 0 ] || "$NATIVE/scripts/lk-stack.sh" logs 300; "$NATIVE/scripts/lk-stack.sh" down' EXIT
export NATIVE_DOCKER_ARGS="${NATIVE_DOCKER_ARGS:-} -e LK_URL=ws://$LK_STACK_NAME:7880 -e RUST_LOG=warn -e SEMAPHORE_OPENH264_PATH=$openh264 -e SEMAPHORE_OPENH264_REQUIRED=1"
"$NATIVE/scripts/in-image.sh" timeout 900 nice -n 10 cargo test --locked -p semaphore-media-livekit --test keep_top_layer "${@:-}" -- --nocapture
