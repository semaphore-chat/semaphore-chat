#!/usr/bin/env bash
# Runs the blip tests (tests/blip.rs) against a real LiveKit server, with scripts/voice-fault.sh on
# the host freezing or restarting it on the tests' request. Run from anywhere.
#   native/crates/semaphore-media-livekit/proof/test-blip.sh [cargo test filter]
set -euo pipefail
NATIVE="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
ROOT="$(cd "$NATIVE/.." && pwd)"
export LK_STACK_NAME="${LK_STACK_NAME:-blip-livekit}"
# Inside the checkout, so the build container (which mounts it at the same path) sees it too.
BLIP_DIR="$NATIVE/target-blip-faults"
rm -rf "$BLIP_DIR"
mkdir -p "$BLIP_DIR"

"$NATIVE/scripts/lk-stack.sh" up 200 >/dev/null
"$ROOT/scripts/voice-fault.sh" "$BLIP_DIR" "$LK_STACK_NAME" 2>"$BLIP_DIR/daemon.log" &
daemon=$!
# shellcheck disable=SC2329 # invoked by the EXIT trap
cleanup() {
  kill "$daemon" 2>/dev/null || true
  wait "$daemon" 2>/dev/null || true
  "$NATIVE/scripts/lk-stack.sh" down
}
trap cleanup EXIT
# Bounded: the daemon is ready once LiveKit answers, within seconds.
for _ in $(seq 1 100); do
  [ -e "$BLIP_DIR/ready" ] && break
  kill -0 "$daemon" 2>/dev/null || { cat "$BLIP_DIR/daemon.log" >&2; exit 1; }
  sleep 0.1
done

export NATIVE_DOCKER_ARGS="-e LK_URL=ws://$LK_STACK_NAME:7880 -e BLIP_DIR=$BLIP_DIR -e RUST_LOG=${RUST_LOG:-warn}"
status=0
"$NATIVE/scripts/in-image.sh" cargo test -p semaphore-media-livekit --test blip "${@:-}" -- --ignored --test-threads=1 --nocapture || status=$?
echo "== fault daemon log" >&2
cat "$BLIP_DIR/daemon.log" >&2
exit "$status"
