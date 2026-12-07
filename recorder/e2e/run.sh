#!/usr/bin/env bash
# End-to-end run of the recorder image: a local LiveKit server, a synthetic
# 3440x1440 screen share with audio (pub.py: a flash and a beep at the same
# capture instant every 5 s, over a continuous tone), Redis, and the recorder
# taking the recording from Redis the way the backend asks for one. Then
# analyze.py joins the chunks with a plain concat and checks them, and
# observer.py's samples show whether other clients could see the recorder.
#
#   docker build -t semaphore-recorder:e2e recorder
#   recorder/e2e/run.sh [run-name]          # output in recorder/e2e/out-<run-name>
#   PUB=chromium recorder/e2e/run.sh h264   # an H.264 share from headless Chromium
#
# PUB=py (default) publishes VP8 with pub.py (the native client's libwebrtc).
# PUB=chromium publishes H.264 from headless Chromium with livekit-client
# (pub.mjs, as the web client will), and by default runs its scenario: the
# top simulcast layer off for GAP_SECONDS (10) at GAP_AT (40 s after
# publishing), and the window resized at RESIZE_AT (82 s); set either to 0
# to skip it. analyze.py then also checks the H.264 rules (keyframe cadence,
# no lower-layer chunk, a chunk at the new size).
#
# Env: IMAGE (semaphore-recorder:e2e), RECORD_SECONDS (80; 110 with
# chromium), CHUNK_SECONDS (20), LK_PORT (7880; the RTC TCP port is the
# next one), RTC_PORTS (UDP range, 50000-50100), RECORDER_H264 (true).
# Uses the host network (LiveKit on LK_PORT and UDP RTC_PORTS, Redis on 16379,
# recorder metrics on 18090): stop anything on those ports first. The output
# directory holds the recorder's logs, which include network addresses: it is
# git-ignored, don't publish it.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
RUN=${1:-run}
OUT="$HERE/out-$RUN"
IMAGE=${IMAGE:-semaphore-recorder:e2e}
P=rec-e2e
KEY=e2ekey
SECRET=$(openssl rand -hex 32)
PUB=${PUB:-py}
if [[ $PUB == chromium ]]; then RECORD_SECONDS=${RECORD_SECONDS:-110}; fi
RECORD_SECONDS=${RECORD_SECONDS:-80}
CHUNK_SECONDS=${CHUNK_SECONDS:-20}
LK_PORT=${LK_PORT:-7880}
RTC_PORTS=${RTC_PORTS:-50000-50100}
LK_URL=ws://127.0.0.1:$LK_PORT
PLAYWRIGHT_IMAGE=mcr.microsoft.com/playwright:v1.64.0-noble
REDIS_PORT=16379
METRICS_PORT=18090
SESSION=e2e-session-1
CONTAINERS=($P-livekit $P-redis $P-pub $P-observer $P-rec)
log() { printf '%s e2e: %s\n' "$(date +%T)" "$*" >&2; }
cleanup() { docker rm -f "${CONTAINERS[@]}" >/dev/null 2>&1 || true; }
trap cleanup EXIT
# Polls a condition once a second, at most $2 times
wait_for() {
  local what="$1" max="$2" i
  shift 2
  for ((i = 0; i < max; i++)); do
    if "$@" >/dev/null 2>&1; then return 0; fi
    sleep 1
  done
  log "timed out waiting for $what"
  return 1
}
rcli() { docker exec $P-redis redis-cli -p $REDIS_PORT "$@"; }
has_event() { rcli XRANGE replay:rec:events - + | grep -qx "$1"; }
running() { [[ "$(docker inspect -f '{{.State.Running}}' "$1" 2>/dev/null)" == true ]]; }

cleanup
rm -rf "$OUT" && mkdir -p "$OUT/rec" && chmod 777 "$OUT" "$OUT/rec"
docker build -q -t recorder-e2e-py "$HERE" >/dev/null

docker run -d --name $P-livekit --network host -e LIVEKIT_CONFIG="
port: $LK_PORT
rtc:
  tcp_port: $((LK_PORT + 1))
  port_range_start: ${RTC_PORTS%-*}
  port_range_end: ${RTC_PORTS#*-}
  use_external_ip: false
  node_ip: 127.0.0.1
# Replay: keep H.264 for everyone (the recorder too) when a viewer needs the VP8 backup codec.
video:
  codec_regression_threshold: 1
keys:
  $KEY: $SECRET
" livekit/livekit-server:v1.13.7 >/dev/null
docker run -d --name $P-redis --network host redis:7-alpine redis-server --port $REDIS_PORT --save '' >/dev/null
wait_for livekit 60 curl -sf http://127.0.0.1:$LK_PORT
wait_for redis 30 rcli PING

if [[ $PUB == chromium ]]; then
  # livekit-client and playwright, installed once into a git-ignored cache
  NODE_DIR="$HERE/out-node"
  mkdir -p "$NODE_DIR"
  if [[ ! -d $NODE_DIR/node_modules/livekit-client ]]; then
    log "installing livekit-client and playwright"
    docker run --rm -u "$(id -u):$(id -g)" -e HOME=/tmp -e PLAYWRIGHT_SKIP_BROWSER_DOWNLOAD=1 -v "$NODE_DIR:/w" -w /w \
      $PLAYWRIGHT_IMAGE sh -c 'echo "{}" > package.json && npm install --no-audit --no-fund livekit-client@2.22.3 playwright@1.64.0' >/dev/null
  fi
  cp "$HERE/pub.mjs" "$NODE_DIR/pub.mjs"
  docker run -d --name $P-pub --network host --ipc=host -u "$(id -u):$(id -g)" -e HOME=/tmp \
    -v "$OUT:/out" -v "$NODE_DIR:/w" -w /w \
    -e LK_URL=$LK_URL -e ROOM=e2e -e IDENTITY=pub -e PUB_JSON=/out/pub.json -e LK_KEY=$KEY -e LK_SECRET="$SECRET" \
    -e GAP_AT=${GAP_AT:-40} -e GAP_SECONDS=${GAP_SECONDS:-10} -e RESIZE_AT=${RESIZE_AT:-82} \
    $PLAYWRIGHT_IMAGE node pub.mjs >/dev/null
else
  docker run -d --name $P-pub --network host -v "$OUT:/out" -v "$HERE:/h:ro" \
    -e LK_URL=$LK_URL -e ROOM=e2e -e IDENTITY=pub -e PUB_JSON=/out/pub.json -e LK_KEY=$KEY -e LK_SECRET="$SECRET" \
    recorder-e2e-py python /h/pub.py >/dev/null
fi
wait_for publisher 60 test -s "$OUT/pub.json"

docker run -d --name $P-rec --network host -u "$(id -u):$(id -g)" -v "$OUT/rec:/rec" \
  -e LIVEKIT_URL=$LK_URL -e LIVEKIT_API_KEY=$KEY -e LIVEKIT_API_SECRET="$SECRET" \
  -e REDIS_HOST=127.0.0.1 -e REDIS_PORT=$REDIS_PORT -e RECORDER_OUTPUT_PATH=/rec \
  -e RECORDER_HTTP_PORT=$METRICS_PORT -e RECORDER_ID=e2e-recorder -e RECORDER_H264=${RECORDER_H264:-true} "$IMAGE" >/dev/null
wait_for "recorder ready" 30 curl -sf http://127.0.0.1:$METRICS_PORT/readyz

# Ask for the recording, as the backend does
video=$(sed -E 's/.*"video": *"([^"]+)".*/\1/' "$OUT/pub.json")
audio=$(sed -E 's/.*"audio": *"([^"]+)".*/\1/' "$OUT/pub.json")
spec=$(printf '{"sessionId":"%s","room":"e2e","participantIdentity":"pub","videoTrackSid":"%s","audioTrackSid":"%s","dir":"sessions/%s","chunkSeconds":%s}' \
  "$SESSION" "$video" "$audio" "$SESSION" "$CHUNK_SECONDS")
rcli HSET replay:rec:want "$SESSION" "$spec" >/dev/null
rcli PUBLISH replay:rec:changed 1 >/dev/null
wait_for "the started event" 60 has_event started
log "recording ${RECORD_SECONDS}s"

docker run -d --name $P-observer --network host -v "$OUT:/out" -v "$HERE:/h:ro" \
  -e LK_URL=$LK_URL -e ROOM=e2e -e LK_KEY=$KEY -e LK_SECRET="$SECRET" -e SECONDS=20 -e OUT_JSON=/out/observer.json \
  recorder-e2e-py python /h/observer.py >/dev/null

# The recording runs RECORD_SECONDS; meanwhile sample the recorder's cgroup
# (CPU and memory) every 5 s, and stop early if it exits
cg=/sys/fs/cgroup/system.slice/docker-$(docker inspect -f '{{.Id}}' $P-rec).scope
: >"$OUT/cgroup.txt"
end=$((SECONDS + RECORD_SECONDS))
while ((SECONDS < end)); do
  running $P-rec || { log "the recorder exited during the recording"; break; }
  if [[ -r $cg/cpu.stat ]]; then
    echo "$(date +%s.%N) $(grep usage_usec "$cg/cpu.stat") mem $(cat "$cg/memory.current") peak $(cat "$cg/memory.peak" 2>/dev/null)" >>"$OUT/cgroup.txt"
  fi
  sleep 5
done
curl -sf http://127.0.0.1:$METRICS_PORT/metrics >"$OUT/metrics.txt" || true

# Stop it, as the backend does, and wait for the ended event
rcli HDEL replay:rec:want "$SESSION" >/dev/null
rcli PUBLISH replay:rec:changed 1 >/dev/null
wait_for "the ended event" 30 has_event ended
rcli --json XRANGE replay:rec:events - + >"$OUT/events.json"
wait_for "the observer" 30 test -s "$OUT/observer.json"
docker logs $P-rec >"$OUT/recorder.log" 2>&1
docker logs $P-pub >"$OUT/pub.log" 2>&1
docker logs $P-livekit >"$OUT/livekit.log" 2>&1
log "analyzing"
docker run --rm -v "$OUT:/out" -v "$HERE:/h:ro" recorder-e2e-py python -I /h/analyze.py /out | tee "$OUT/result.json"
