#!/usr/bin/env bash
# End-to-end proof of passthrough replay recording (REPLAY_RECORDING=passthrough):
# a synthetic 3440x1440 screen share is recorded by the production backend image
# with LiveKit egress v1.8.4 (TrackEgress chunks + audio), previewed through a
# snapshot, and clipped by the replay worker (same image, `node dist/src/worker.js`).
# drive.py checks the clip: H.264 High + AAC-LC, its length, the A/V offset
# against a concurrent TrackComposite, and frame continuity across the chunk
# rollovers. See README.md.
#
# Everything runs on host networking with plain `docker run` (no compose
# project, no Docker network is created or removed). Ports used on the host:
# 3091 (backend), 6391 (redis), 55433 (postgres), 7880/7881 + UDP 50000-50100
# (livekit), 8089 (egress health).
#
# Usage: scripts/replay-proof/proof.sh        (KEEP=1 leaves the containers up)
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
OUT="$HERE/out"
P=replay-proof
EGRESS_IMAGE=${EGRESS_IMAGE:-livekit/egress:v1.8.4}
LIVEKIT_IMAGE=livekit/livekit-server:v1.13.7
KEY=proofkey
SECRET=$(openssl rand -hex 32) # the backend refuses published placeholder secrets
DB_URL=postgresql://semaphore:semaphore@127.0.0.1:55433/semaphore_proof
CONTAINERS=($P-redis $P-pg $P-livekit $P-egress $P-backend $P-worker $P-pub)

log() { printf '%s proof: %s\n' "$(date +%T)" "$*" >&2; }

cleanup() {
  local c
  for c in $P-backend $P-worker $P-egress; do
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
# The egress and the backend leave files owned by their own users: remove them as root
if [[ -d "$OUT" ]]; then docker run --rm -v "$HERE:/h" alpine:3 rm -rf /h/out; fi
mkdir -p "$OUT/replay" "$OUT/proof"
chmod 777 "$OUT/replay" "$OUT/proof" # egress and the backend write as their own users

log "building images"
docker build -q -t $P-py "$HERE" >/dev/null
docker build -q -f "$ROOT/backend/Dockerfile.prod" -t $P-backend "$ROOT" >/dev/null

log "starting redis, postgres, livekit, egress"
docker run -d --name $P-redis --network host redis:7-alpine \
  redis-server --port 6391 >/dev/null
docker run -d --name $P-pg --network host -e POSTGRES_USER=semaphore \
  -e POSTGRES_PASSWORD=semaphore -e POSTGRES_DB=semaphore_proof postgres:17 \
  -p 55433 >/dev/null
docker run -d --name $P-livekit --network host -e LIVEKIT_CONFIG="
port: 7880
rtc:
  tcp_port: 7881
  port_range_start: 50000
  port_range_end: 50100
  use_external_ip: false
  node_ip: 127.0.0.1
redis:
  address: 127.0.0.1:6391
keys:
  $KEY: $SECRET
webhook:
  api_key: $KEY
  urls: [http://127.0.0.1:3091/api/livekit/webhook]
" $LIVEKIT_IMAGE >/dev/null
docker run -d --name $P-egress --network host -v "$OUT/replay:/out" -e EGRESS_CONFIG_BODY="
api_key: $KEY
api_secret: $SECRET
ws_url: ws://127.0.0.1:7880
insecure: true
redis:
  address: 127.0.0.1:6391
health_port: 8089
log_level: info
" "$EGRESS_IMAGE" >/dev/null
wait_for postgres 60 docker exec $P-pg pg_isready -p 55433 -U semaphore -d semaphore_proof
wait_for livekit 60 curl -sf http://127.0.0.1:7880
wait_for egress 60 curl -sf http://127.0.0.1:8089

COMMON_ENV=(
  -e DATABASE_URL=$DB_URL -e REDIS_HOST=127.0.0.1 -e REDIS_PORT=6391
  -e JWT_SECRET="$(openssl rand -hex 32)" -e JWT_REFRESH_SECRET="$(openssl rand -hex 32)"
  -e LIVEKIT_URL=ws://127.0.0.1:7880 -e LIVEKIT_API_KEY=$KEY -e LIVEKIT_API_SECRET=$SECRET
  -e REPLAY_SEGMENTS_PATH=/replay -e REPLAY_EGRESS_OUTPUT_PATH=/out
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

log "starting the replay worker (same image, node dist/src/worker.js)"
docker run -d --name $P-worker --network host -v "$OUT/replay:/replay" \
  -e SKIP_PRISMA_MIGRATE=true "${COMMON_ENV[@]}" $P-backend node dist/src/worker.js >/dev/null
wait_for "replay worker" 60 sh -c "docker logs $P-worker 2>&1 | grep -q 'Replay worker encoding clips'" || {
  docker logs --tail 40 $P-worker
  exit 1
}

psql() { docker exec $P-pg psql -p 55433 -U semaphore -d semaphore_proof -tAc "$1"; }
USER_ID=$(psql "select id from \"User\" where username = 'admin'")
ROOM=$(psql "select id from \"Channel\" where name = 'voice-chat' limit 1")
log "publishing a 3440x1440 share as admin in voice channel $ROOM"
docker run -d --name $P-pub --network host -v "$OUT/proof:/proof" -v "$HERE:/h:ro" \
  -e ROOM="$ROOM" -e IDENTITY="$USER_ID" -e PUB_JSON=/proof/pub.json -e LK_KEY=$KEY -e LK_SECRET="$SECRET" \
  $P-py python /h/pub.py >/dev/null
wait_for publisher 60 test -s "$OUT/proof/pub.json"

log "driving the replay (about $((${RECORD_SECONDS:-100} + 60)) s)"
status=0
docker run --rm --network host -v "$OUT/proof:/proof" -v "$OUT/replay:/out" -v "$HERE:/h:ro" \
  -e BACKEND=http://127.0.0.1:3091 -e LK_HTTP=http://127.0.0.1:7880 -e ROOM="$ROOM" \
  -e PUB_JSON=/proof/pub.json -e OUT=/proof -e RECORD_SECONDS="${RECORD_SECONDS:-100}" \
  -e CLIP_SECONDS="${CLIP_SECONDS:-60}" -e LK_KEY=$KEY -e LK_SECRET="$SECRET" \
  $P-py python /h/drive.py | tee "$OUT/proof/result.txt" || status=$?

log "worker log:"
docker logs $P-worker 2>&1 | grep -E 'Encoded clip|ERROR' | tee -a "$OUT/proof/result.txt" >&2 || true
log "backend log (replay):"
docker logs $P-backend 2>&1 | grep -E 'Passthrough|Rollover|Snapshot|ERROR' | tail -20 | tee -a "$OUT/proof/result.txt" >&2 || true
log "chunks: $(ls "$OUT/replay"/*/ | tr '\n' ' ')"
exit $status
