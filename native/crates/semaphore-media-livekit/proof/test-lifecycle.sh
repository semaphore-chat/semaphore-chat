#!/usr/bin/env bash
# Runs the overlapping join, leave and start tests against a real LiveKit server. Run from anywhere.
#   native/crates/semaphore-media-livekit/proof/test-lifecycle.sh [cargo test filter]
set -euo pipefail
NATIVE="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
export LK_STACK_NAME="${LK_STACK_NAME:-life-livekit}"
"$NATIVE/scripts/lk-stack.sh" up 200 >/dev/null
# A failed run shows what the server saw before it is removed.
trap 'rc=$?; [ "$rc" = 0 ] || "$NATIVE/scripts/lk-stack.sh" logs; "$NATIVE/scripts/lk-stack.sh" down; exit "$rc"' EXIT
export NATIVE_DOCKER_ARGS="-e LK_URL=ws://$LK_STACK_NAME:7880 -e RUST_LOG=warn"
# Several engines a test outgrow the container's soft 2048 open files.
"$NATIVE/scripts/in-image.sh" sh -c 'ulimit -n 65536 && exec nice -n 10 "$@"' sh cargo test -p semaphore-media-livekit --test lifecycle "${@:-}" -- --test-threads=4 --nocapture
