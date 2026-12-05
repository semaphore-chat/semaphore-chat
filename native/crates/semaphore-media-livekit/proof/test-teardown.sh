#!/usr/bin/env bash
# Runs the teardown test (tests/teardown.rs) against a real LiveKit server: a publisher and a
# viewer join, decode, and leave three times, and the WebRTC runtime, its threads and the memory
# must go with each call. Run from anywhere.
#   native/crates/semaphore-media-livekit/proof/test-teardown.sh
# TEARDOWN_REPORT=1 only prints the numbers (the TEARDOWN lines), without asserting.
set -euo pipefail
NATIVE="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
export LK_STACK_NAME="${LK_STACK_NAME:-teardown-livekit}"
"$NATIVE/scripts/lk-stack.sh" up 200 >/dev/null
trap '"$NATIVE/scripts/lk-stack.sh" down' EXIT
export NATIVE_DOCKER_ARGS="-e LK_URL=ws://$LK_STACK_NAME:7880 -e RUST_LOG=${RUST_LOG:-warn} -e TEARDOWN_REPORT=${TEARDOWN_REPORT:-0}"
"$NATIVE/scripts/in-image.sh" cargo test --locked -p semaphore-media-livekit --test teardown -- --ignored --test-threads=1 --nocapture
