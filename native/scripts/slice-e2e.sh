#!/usr/bin/env bash
# U13: the real app, headless on lavapipe, against semaphore-fake-server, twice.
#
#   native/scripts/in-image.sh scripts/slice-e2e.sh [out-dir] [steps-file]
#     no steps-file: every rigs/slice/scripts/*.steps except voice and real, in sorted order, each
#     with a fresh fake server per run. text.steps writes <out-dir>/run-N (as it always did);
#     any other file writes <out-dir>/<name>/run-N. A steps-file argument runs just that file.
#   native/scripts/slice-e2e.sh --voice [out-dir] [steps-file]  # on the host: brings up LiveKit too
#   native/scripts/in-image.sh scripts/slice-e2e.sh --player [out-dir]
#     the app built with its inline attachment players (`rig-slice --features player`), running
#     rigs/slice/scripts/w3-player-wire.steps. The default run skips that file: it needs the feature.
#
# --voice starts lk-stack's LiveKit and two publishers (`demo-peer`, video, in Squad Up; priya in her
# DM's room), then runs rigs/slice/scripts/voice.steps, voice-w4.steps and voice-w9.steps the same way, with the
# fake server minting real tokens for it, the app built with its player (soundboard decoding).
#
# Each run starts a fresh fake server (scenario showcase) on 127.0.0.1 inside this container and
# drives rig-slice through the steps: state checks, and screenshots into <run dir>/run-N. The
# second run must give the same pixels for every static shot, the ones not named *-live-* (at most
# 16 pixels may be one level off per channel; the count is printed).
# Each run also leaves the fake server's log (fake-server.log), the steps' (steps.log) and the
# app's own, at SEMAPHORE_LOG (rig.log: where a dropped socket says why).
# Exits non-zero on any failed step or differing shot, after running every steps file.
set -euo pipefail

LK_NAME="${SLICE_LK_NAME:-u13-voice-livekit}"
LK_KEY=devkey
LK_SECRET=secret-that-is-at-least-32-characters-long
LK_CLI=livekit/livekit-cli@sha256:04eff828f8edd810b996c18456a6260ba0698a60f8ea309d0f015c2b09696413

if [ "${1:-}" = "--voice" ]; then
  # The host half: LiveKit and the publishers are containers of their own on semaphore-test.
  shift
  out_arg=("$@")
  NATIVE_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
  publisher="$LK_NAME-demo"
  dm_publisher="$LK_NAME-priya"
  # Squad Up's room: the channel id the showcase serves vc-squad as (`entity_uuid`, pinned in
  # semaphore-fake-server's tests/message_ids.rs).
  squad=deedc434-97b9-503b-ac44-7b93a25560fd
  # W4 (voice-w4.steps): priya's DM's room, with priya in it, as the DM's call. The DM's and
  # priya's ids as the showcase serves dm-priya and u-priya.
  dm_room=6ab2806d-d03a-560f-b667-c86afba11999
  priya=cb3a8928-c631-5907-bc77-cd89514d87ab
  cleanup() {
    docker rm -f "$publisher" "$dm_publisher" >/dev/null 2>&1 || true
    LK_STACK_NAME="$LK_NAME" "$NATIVE_DIR/scripts/lk-stack.sh" down
  }
  trap cleanup EXIT INT TERM
  LK_STACK_NAME="$LK_NAME" "$NATIVE_DIR/scripts/lk-stack.sh" up >/dev/null
  docker run -d --rm --name "$publisher" --network semaphore-test "$LK_CLI" \
    --url "ws://$LK_NAME:7880" --api-key "$LK_KEY" --api-secret "$LK_SECRET" \
    room join --identity demo-peer --publish-demo "$squad" >/dev/null
  docker run -d --rm --name "$dm_publisher" --network semaphore-test "$LK_CLI" \
    --url "ws://$LK_NAME:7880" --api-key "$LK_KEY" --api-secret "$LK_SECRET" \
    room join --identity "$priya" --publish-demo "$dm_room" >/dev/null
  # Bounded: each publisher is in its room once LiveKit lists it.
  for pair in "$squad demo-peer" "$dm_room $priya"; do
    set -- $pair
    for _ in $(seq 1 60); do
      if docker run --rm --network semaphore-test "$LK_CLI" \
        --url "ws://$LK_NAME:7880" --api-key "$LK_KEY" --api-secret "$LK_SECRET" \
        room participants list "$1" 2>/dev/null | grep -q "$2"; then
        break
      fi
      sleep 0.5
    done
  done
  set -- ${out_arg[@]+"${out_arg[@]}"}
  # voice-replay.steps records the rig's share, which takes an H.264 encoder.
  openh264="$("$NATIVE_DIR/scripts/fetch-openh264.sh")"
  # The inner half reaches LiveKit by the same name (SLICE_LK_NAME), so it goes along.
  NATIVE_DOCKER_ARGS="${NATIVE_DOCKER_ARGS:-} -e SLICE_LK_NAME=$LK_NAME -e SLICE_OPENH264=$openh264" \
    "$NATIVE_DIR/scripts/in-image.sh" scripts/slice-e2e.sh --voice-inner "${1:-results/slice/e2e-voice}" ${2:+"$2"}
  exit $?
fi

voice=false
player=false
if [ "${1:-}" = "--voice-inner" ]; then
  voice=true
  shift
elif [ "${1:-}" = "--player" ]; then
  player=true
  shift
fi
out_dir="${1:-results/slice/e2e}"
# Each entry is "steps-file|run-dir|rig flags". text.steps keeps the original <out-dir>/run-N
# layout. w13-update.steps gets --update: the rig hosts a release feed on loopback for it;
# w13-update-windows.steps gets --update-windows: the same, for the Windows installer copy.
suites=()
if $voice && [ -n "${2:-}" ]; then
  # One voice steps file, while working on it.
  flags=""
  [ "$(basename "$2" .steps)" = voice-replay ] && flags=--local-replays
  suites=("$2|$out_dir|$flags")
elif $voice; then
  suites=("rigs/slice/scripts/voice.steps|$out_dir|" "rigs/slice/scripts/voice-w4.steps|$out_dir/voice-w4|" "rigs/slice/scripts/voice-w9.steps|$out_dir/voice-w9|" "rigs/slice/scripts/voice-replay.steps|$out_dir/voice-replay|--local-replays")
elif $player; then
  suites=("rigs/slice/scripts/w3-player-wire.steps|$out_dir/w3-player-wire|")
elif [ -n "${2:-}" ]; then
  flags=""
  [ "$(basename "$2" .steps)" = w13-update ] && flags=--update
  [ "$(basename "$2" .steps)" = w13-update-windows ] && flags=--update-windows
  suites=("$2|$out_dir|$flags")
else
  for f in rigs/slice/scripts/*.steps; do
    name="$(basename "$f" .steps)"
    # voice.steps needs --voice; real.steps a real backend (scripts/slice-real.sh); w3-player-wire
    # the player feature (--player).
    case "$name" in voice | voice-w4 | voice-w9 | voice-replay | real | w3-player-wire) continue ;; esac
    flags=""
    [ "$name" = w13-update ] && flags=--update
    [ "$name" = w13-update-windows ] && flags=--update-windows
    if [ "$name" = text ]; then suites+=("$f|$out_dir|$flags"); else suites+=("$f|$out_dir/$name|$flags"); fi
  done
fi
scenario=showcase
port="${SLICE_PORT:-3999}"
server_args=()
rig_args=()
if $voice; then
  server_args=(--livekit-url "ws://$LK_NAME:7880" --livekit-key "$LK_KEY" --livekit-secret "$LK_SECRET")
  rig_args=(--heartbeat-ms 1000 --livekit-http "http://$LK_NAME:7880" --livekit-key "$LK_KEY" --livekit-secret "$LK_SECRET")
fi

export VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json
export XDG_RUNTIME_DIR="${XDG_RUNTIME_DIR:-/tmp}"
export TZ=UTC
export SEMAPHORE_LOG="${SEMAPHORE_LOG:-warn}"

started_ms="$(date +%s%3N)"
# --voice too: soundboard sounds the engine doesn't decode itself (MP3, AAC) go through the player.
if $player || $voice; then
  cargo build -q -p semaphore-fake-server -p rig-slice --features rig-slice/player
else
  cargo build -q -p semaphore-fake-server -p rig-slice
fi
built_ms="$(date +%s%3N)"
target="${CARGO_TARGET_DIR:-target}/debug"

server_pid=""
second_pid=""
stop_server() {
  if [ -n "$second_pid" ]; then
    kill "$second_pid" 2>/dev/null || true
    wait "$second_pid" 2>/dev/null || true
    second_pid=""
  fi
  if [ -n "$server_pid" ]; then
    kill "$server_pid" 2>/dev/null || true
    wait "$server_pid" 2>/dev/null || true
    server_pid=""
  fi
}
trap stop_server EXIT INT TERM

# The other server of w31-servers.steps: the same ids, on port 4000 as the steps say.
start_second_server() {
  local log="$1"
  "$target/fake-server" --scenario "$scenario" --second --port 4000 >"$log" 2>&1 &
  second_pid=$!
  for _ in $(seq 1 200); do
    if grep -q 'listening on' "$log"; then return 0; fi
    if ! kill -0 "$second_pid" 2>/dev/null; then cat "$log" >&2; return 1; fi
    sleep 0.05
  done
  echo "slice-e2e: the second fake server never said it was listening" >&2
  return 1
}

start_server() {
  local log="$1"
  "$target/fake-server" --scenario "$scenario" --port "$port" ${server_args[@]+"${server_args[@]}"} >"$log" 2>&1 &
  server_pid=$!
  # Bounded: the server prints its address once it is listening, within a second or so.
  for _ in $(seq 1 200); do
    if grep -q 'listening on' "$log"; then return 0; fi
    if ! kill -0 "$server_pid" 2>/dev/null; then cat "$log" >&2; return 1; fi
    sleep 0.05
  done
  echo "slice-e2e: the fake server never said it was listening" >&2
  cat "$log" >&2
  return 1
}

total_different=0
total_compared=0
for suite in "${suites[@]}"; do
  IFS='|' read -r steps suite_dir suite_flags <<<"$suite"
  suite_args=()
  suite_env=()
  # Not a rig flag: the app's own switch, and the encoder a recorded share needs.
  if [ "$suite_flags" = --local-replays ]; then
    suite_env=(env SEMAPHORE_LOCAL_REPLAYS=1 "SEMAPHORE_OPENH264_PATH=$SLICE_OPENH264")
  elif [ -n "$suite_flags" ]; then
    suite_args=($suite_flags)
  fi
  echo "== $steps" >&2
  for run in 1 2; do
    dir="$suite_dir/run-$run"
    rm -rf "$dir"
    mkdir -p "$dir"
    start_server "$dir/fake-server.log"
    if [ "$(basename "$steps" .steps)" = w31-servers ]; then
      # Its address is written in the steps file.
      start_second_server "$dir/fake-server-second.log"
    fi
    echo "== run $run" >&2
    run_started="$(date +%s%3N)"
    # The rig's own log (the app's, at SEMAPHORE_LOG) lands in the run directory too: it is where
    # a socket that dropped says why ("socket disconnected: ping timeout").
    { ${suite_env[@]+"${suite_env[@]}"} "$target/rig-slice" \
      --server "http://127.0.0.1:$port" \
      --scenario "fixtures/scenarios/$scenario.json" \
      --script "$steps" \
      --out "$dir" ${rig_args[@]+"${rig_args[@]}"} ${suite_args[@]+"${suite_args[@]}"} 2> >(tee "$dir/rig.log" >&2); } | tee "$dir/steps.log" >&2
    echo "run $run: $(( $(date +%s%3N) - run_started )) ms" >&2
    stop_server
  done

  different=0
  compared=0
  for first in "$suite_dir"/run-1/*.png; do
    name="$(basename "$first")"
    case "$name" in *-live-*) continue ;; esac
    second="$suite_dir/run-2/$name"
    compared=$((compared + 1))
    if [ ! -f "$second" ]; then
      echo "slice-e2e: $steps: run 2 has no $name" >&2
      different=$((different + 1))
    # A rounding step in the software renderer is allowed (#1077): `--same-shot` has the bounds,
    # and prints what differed.
    elif ! cmp -s "$first" "$second" && ! "$target/rig-slice" --same-shot "$first" "$second"; then
      echo "slice-e2e: $steps: $name differs between runs" >&2
      different=$((different + 1))
    fi
  done
  (cd "$suite_dir/run-1" && sha256sum ./*.png) >"$suite_dir/shots.sha256"
  echo "slice-e2e: $steps: $compared static shots compared, $different differ" >&2
  total_different=$((total_different + different))
  [ "$compared" -gt 0 ] || total_different=$((total_different + 1))
  total_compared=$((total_compared + compared))
done
echo "slice-e2e: $total_compared static shots compared, $total_different differ; build $(( built_ms - started_ms )) ms, total $(( $(date +%s%3N) - started_ms )) ms" >&2
[ "$total_different" -eq 0 ] && [ "$total_compared" -gt 0 ]
