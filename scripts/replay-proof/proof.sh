#!/usr/bin/env bash
# End-to-end proof of passthrough replay recording (REPLAY_RECORDING=passthrough):
# a synthetic 3440x1440 screen share is recorded by the replay recorder (built
# from recorder/) for the production backend image, previewed through a
# snapshot, and clipped by the replay worker (the replay worker image,
# backend/Dockerfile.prod target replay-worker; REPLAY_ENCODER picks its
# encoder and WORKER_DOCKER_ARGS gives it a GPU, e.g. "--gpus all").
# drive.py checks the clip: H.264 High + AAC-LC, its length, A/V flat across
# the clip, frame continuity and tone continuity across the chunk joins. See
# README.md.
#
# CODEC=h264 publishes the share in H.264 instead: no replay worker is
# started, and the clips and the download must be stream copies of the
# recording (the published H.264 profile, an edit list on both tracks, a
# "Copied clip ... no encode" line per clip in the backend log).
#
# Everything runs on host networking with plain `docker run` (no compose
# project, no Docker network is created or removed). Ports used on the host:
# 3091 (backend), 6391 (redis), 55433 (postgres), 7880/7881 + UDP 50000-50100
# (livekit; LK_PORT, LK_TCP_PORT and RTC_PORTS=<first>-<last> move them),
# 18091 (recorder health and metrics).
#
# Usage: scripts/replay-proof/proof.sh        (KEEP=1 leaves the containers up)
#        CODEC=h264 scripts/replay-proof/proof.sh
#        REPLAY_ENCODER=h264_nvenc WORKER_DOCKER_ARGS="--gpus all" scripts/replay-proof/proof.sh
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
OUT="$HERE/out"
P=replay-proof
LIVEKIT_IMAGE=livekit/livekit-server:v1.13.7
KEY=proofkey
SECRET=$(openssl rand -hex 32) # the backend refuses published placeholder secrets
DB_URL=postgresql://semaphore:semaphore@127.0.0.1:55433/semaphore_proof
CONTAINERS=($P-redis $P-pg $P-livekit $P-recorder $P-backend $P-worker $P-pub)
CODEC=${CODEC:-vp8}
[[ "$CODEC" == vp8 || "$CODEC" == h264 ]] || { echo "CODEC must be vp8 or h264" >&2; exit 2; }
LK_PORT=${LK_PORT:-7880}
LK_TCP_PORT=${LK_TCP_PORT:-7881}
RTC_PORTS=${RTC_PORTS:-50000-50100}

log() { printf '%s proof: %s\n' "$(date +%T)" "$*" >&2; }

cleanup() {
  local c
  for c in $P-backend $P-worker $P-recorder; do
    docker logs "$c" >"$OUT/$c.log" 2>&1 || true
  done
  if [[ "${KEEP:-0}" == 1 ]]; then
    log "KEEP=1: leaving ${CONTAINERS[*]} running"
    return
  fi
  docker rm -f "${CONTAINERS[@]}" >/dev/null 2>&1 || true
}
trap cleanup EXIT

# wait_for <description> <seconds> <command...>: poll the condition every second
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

docker rm -f "${CONTAINERS[@]}" >/dev/null 2>&1 || true
# The recorder and the backend leave files owned by their own user: remove them as root
if [[ -d "$OUT" ]]; then docker run --rm -v "$HERE:/h" alpine:3 rm -rf /h/out; fi
mkdir -p "$OUT/replay" "$OUT/proof"
chmod 777 "$OUT/replay" "$OUT/proof" # the recorder and the backend write as uid 1001

log "building images"
docker build -q -t $P-py "$HERE" >/dev/null
docker build -q -f "$ROOT/backend/Dockerfile.prod" -t $P-backend "$ROOT" >/dev/null
if [[ "$CODEC" == vp8 ]]; then
  docker build -q -f "$ROOT/backend/Dockerfile.prod" --target replay-worker -t $P-worker "$ROOT" >/dev/null
fi
docker build -q --target production -t $P-recorder "$ROOT/recorder" >/dev/null

log "starting redis, postgres, livekit, the recorder"
docker run -d --name $P-redis --network host redis:7-alpine \
  redis-server --port 6391 >/dev/null
docker run -d --name $P-pg --network host -e POSTGRES_USER=semaphore \
  -e POSTGRES_PASSWORD=semaphore -e POSTGRES_DB=semaphore_proof postgres:17 \
  -p 55433 >/dev/null
docker run -d --name $P-livekit --network host -e LIVEKIT_CONFIG="
port: $LK_PORT
rtc:
  tcp_port: $LK_TCP_PORT
  port_range_start: ${RTC_PORTS%-*}
  port_range_end: ${RTC_PORTS#*-}
  use_external_ip: false
  node_ip: 127.0.0.1
redis:
  address: 127.0.0.1:6391
# Replay: keep H.264 for everyone (the recorder too) when a viewer needs the VP8 backup codec.
video:
  codec_regression_threshold: 1
keys:
  $KEY: $SECRET
webhook:
  api_key: $KEY
  urls: [http://127.0.0.1:3091/api/livekit/webhook]
" $LIVEKIT_IMAGE >/dev/null
# The backend image's user (1001), so the backend can link and delete the chunks
docker run -d --name $P-recorder --network host --user 1001:1001 -v "$OUT/replay:/out" \
  -e LIVEKIT_URL=ws://127.0.0.1:$LK_PORT -e LIVEKIT_API_KEY=$KEY -e LIVEKIT_API_SECRET="$SECRET" \
  -e REDIS_HOST=127.0.0.1 -e REDIS_PORT=6391 -e RECORDER_OUTPUT_PATH=/out -e RECORDER_H264=true \
  -e RECORDER_ID=proof-recorder -e RECORDER_HTTP_PORT=18091 $P-recorder >/dev/null
wait_for postgres 60 docker exec $P-pg pg_isready -p 55433 -U semaphore -d semaphore_proof
wait_for livekit 60 curl -sf http://127.0.0.1:$LK_PORT
wait_for recorder 60 curl -sf http://127.0.0.1:18091/readyz

COMMON_ENV=(
  -e DATABASE_URL=$DB_URL -e REDIS_HOST=127.0.0.1 -e REDIS_PORT=6391
  -e JWT_SECRET="$(openssl rand -hex 32)" -e JWT_REFRESH_SECRET="$(openssl rand -hex 32)"
  -e LIVEKIT_URL=ws://127.0.0.1:$LK_PORT -e LIVEKIT_API_KEY=$KEY -e LIVEKIT_API_SECRET=$SECRET
  -e REPLAY_SEGMENTS_PATH=/replay
  -e REPLAY_RECORDING=passthrough -e REPLAY_CHUNK_SECONDS="${REPLAY_CHUNK_SECONDS:-20}"
  -e SKIP_INVITE_CODE=true -e PORT=3091 -e FILE_UPLOAD_DEST=/app/uploads
)
log "starting the backend (production image, REPLAY_RECORDING=passthrough)"
docker run -d --name $P-backend --network host -v "$OUT/replay:/replay" \
  "${COMMON_ENV[@]}" $P-backend >/dev/null
wait_for "backend health" 180 curl -sf http://127.0.0.1:3091/api/health || {
  docker logs --tail 60 $P-backend
  exit 1
}

log "seeding the e2e fixtures (development image)"
DEV_IMAGE=$(docker images --format '{{.Repository}}:{{.Tag}}' semaphore-test-backend | head -n 1)
[[ -n "$DEV_IMAGE" ]] || { log "no semaphore-test-backend image: run scripts/test-stack.sh <ticket> run-backend true first"; exit 1; }
docker run --rm --network host -e DATABASE_URL=$DB_URL \
  -v "$ROOT/backend:/app/backend" -v "$ROOT/shared:/app/shared" \
  -v /app/backend/node_modules -v /app/shared/node_modules -w /app/backend \
  "$DEV_IMAGE" sh -c 'pnpm exec prisma generate >/dev/null && pnpm run seed:e2e >/dev/null'

if [[ "$CODEC" == vp8 ]]; then
  log "starting the replay worker (replay worker image, REPLAY_ENCODER=${REPLAY_ENCODER:-libx264})"
  # Like the Helm chart: Redis and the REPLAY_* settings only, read-only root
  # shellcheck disable=SC2086 # WORKER_DOCKER_ARGS is a list of docker flags
  docker run -d --name $P-worker --network host -v "$OUT/replay:/replay" \
    --read-only --tmpfs /tmp:rw,uid=1001,gid=1001 ${WORKER_DOCKER_ARGS:-} \
    -e REDIS_HOST=127.0.0.1 -e REDIS_PORT=6391 -e REPLAY_SEGMENTS_PATH=/replay \
    -e REPLAY_RECORDING=passthrough -e REPLAY_ENCODER="${REPLAY_ENCODER:-libx264}" \
    $P-worker >/dev/null
  wait_for "replay worker" 60 sh -c "docker logs $P-worker 2>&1 | grep -q 'Replay worker encoding clips'" || {
    docker logs --tail 40 $P-worker
    exit 1
  }
else
  log "no replay worker: H.264 clips are copied by the backend"
fi

psql() { docker exec $P-pg psql -p 55433 -U semaphore -d semaphore_proof -tAc "$1"; }
USER_ID=$(psql "select id from \"User\" where username = 'admin'")
ROOM=$(psql "select id from \"Channel\" where name = 'voice-chat' limit 1")
log "publishing a 3440x1440 $CODEC share as admin in voice channel $ROOM"
docker run -d --name $P-pub --network host -v "$OUT/proof:/proof" -v "$HERE:/h:ro" \
  -e ROOM="$ROOM" -e IDENTITY="$USER_ID" -e PUB_JSON=/proof/pub.json -e LK_KEY=$KEY -e LK_SECRET="$SECRET" \
  -e LK_URL=ws://127.0.0.1:$LK_PORT -e CODEC="$CODEC" \
  $P-py python /h/pub.py >/dev/null
wait_for publisher 60 test -s "$OUT/proof/pub.json"

log "driving the replay (about $((${RECORD_SECONDS:-100} + 60)) s)"
status=0
docker stats --format '{{.CPUPerc}} {{.MemUsage}}' $P-recorder >"$OUT/proof/recorder-stats.txt" 2>&1 &
stats_pid=$!
docker run --rm --network host -v "$OUT/proof:/proof" -v "$OUT/replay:/out" -v "$HERE:/h:ro" \
  -e BACKEND=http://127.0.0.1:3091 -e LK_HTTP=http://127.0.0.1:$LK_PORT -e ROOM="$ROOM" -e CODEC="$CODEC" \
  -e PUB_JSON=/proof/pub.json -e OUT=/proof -e RECORD_SECONDS="${RECORD_SECONDS:-100}" \
  -e CLIP_SECONDS="${CLIP_SECONDS:-60}" \
  $P-py python /h/drive.py | tee "$OUT/proof/result.txt" || status=$?
kill $stats_pid 2>/dev/null || true

if [[ "$CODEC" == vp8 ]]; then
  log "worker log:"
  docker logs $P-worker 2>&1 | grep -E 'Encoded clip|ERROR' | tee -a "$OUT/proof/result.txt" >&2 || true
else
  # Every clip (sync, async) and the download is a copy: one line each, and no encode anywhere
  copies=$(docker logs $P-backend 2>&1 | grep -c 'Copied clip .*no encode' || true)
  encodes=$(docker logs $P-backend 2>&1 | grep -ci 'encoded clip' || true)
  log "backend: $copies copied clips, $encodes encoded; replay worker containers: $(docker ps -q --filter name=$P-worker | wc -l)"
  echo "copied_clips=$copies encoded_clips=$encodes" >>"$OUT/proof/result.txt"
  if [[ "$copies" -lt 3 || "$encodes" -ne 0 ]]; then status=1; fi
fi
log "backend log (replay):"
docker logs $P-backend 2>&1 | grep -E 'Passthrough|Recorder|recorder|Snapshot|Copied clip|ERROR' | tail -20 | tee -a "$OUT/proof/result.txt" >&2 || true
log "recorder: chunks, PLIs, CPU and memory"
curl -sf http://127.0.0.1:18091/metrics |
  grep -E '^recorder_(chunks|keyframe_requests|dropped_frames|lost_packets|arrival_sync|write_errors)' |
  tee -a "$OUT/proof/result.txt" >&2 || true
# CPU % and memory while recording: median and peak of docker stats' samples
python3 -I - "$OUT/proof/recorder-stats.txt" <<'PY' | tee -a "$OUT/proof/result.txt" >&2 || true
import re, statistics, sys
cpu, mem = [], []
for m in re.finditer(r"([0-9.]+)%\s+([0-9.]+)(KiB|MiB|GiB)", open(sys.argv[1], errors="replace").read()):
    cpu.append(float(m[1]))
    mem.append(float(m[2]) * {"KiB": 1 / 1024, "MiB": 1, "GiB": 1024}[m[3]])
if cpu:
    print(f"recorder cpu median {statistics.median(cpu):.1f}% peak {max(cpu):.1f}%, "
          f"memory median {statistics.median(mem):.0f} MiB peak {max(mem):.0f} MiB ({len(cpu)} samples)")
PY
log "exit $status"
exit $status
