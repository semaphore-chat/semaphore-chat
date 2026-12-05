#!/usr/bin/env bash
# How often a video TrackEgress never starts recording ("stuck"), per egress version:
#   scripts/replay-proof/startrate.sh livekit/egress:v1.8.4 20
# Odd trials start the egress right after the publisher (re)publishes ("cold"), even trials on a
# publisher that has been up for a while ("warm"). Same host ports as proof.sh; don't run both.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
EGRESS_IMAGE="${1:-livekit/egress:v1.8.4}"
N="${2:-20}"
OUT="$HERE/out-startrate"
P=replay-startrate
KEY=proofkey
SECRET=$(openssl rand -hex 32)
ROOM=startrate
CONTAINERS=($P-redis $P-livekit $P-egress $P-pub)
log() { printf '%s startrate: %s\n' "$(date +%T)" "$*" >&2; }
cleanup() { docker logs $P-egress >"$OUT/egress.log" 2>&1 || true; docker rm -f "${CONTAINERS[@]}" >/dev/null 2>&1 || true; }
trap cleanup EXIT
wait_for() {
  local what="$1" max="$2" i
  shift 2
  for ((i = 0; i < max * 4; i++)); do
    if "$@" >/dev/null 2>&1; then return 0; fi
    sleep 0.25
  done
  log "timed out waiting for $what"
  return 1
}
docker rm -f "${CONTAINERS[@]}" >/dev/null 2>&1 || true
if [[ -d "$OUT" ]]; then docker run --rm -v "$HERE:/h" alpine:3 rm -rf /h/out-startrate; fi
mkdir -p "$OUT/trial" && chmod -R 777 "$OUT"
docker build -q -t replay-proof-py "$HERE" >/dev/null
docker run -d --name $P-redis --network host redis:7-alpine redis-server --port 6391 >/dev/null
docker run -d --name $P-livekit --network host -e LIVEKIT_CONFIG="
port: 7880
rtc: {tcp_port: 7881, port_range_start: 50000, port_range_end: 50100, use_external_ip: false, node_ip: 127.0.0.1}
redis: {address: 127.0.0.1:6391}
keys: {$KEY: $SECRET}
" livekit/livekit-server:v1.13.7 >/dev/null
docker run -d --name $P-egress --network host -v "$OUT:/out" -e EGRESS_CONFIG_BODY="
api_key: $KEY
api_secret: $SECRET
ws_url: ws://127.0.0.1:7880
insecure: true
redis: {address: 127.0.0.1:6391}
health_port: 8089
log_level: ${EGRESS_LOG_LEVEL:-info}
" "$EGRESS_IMAGE" >/dev/null
wait_for livekit 60 curl -sf http://127.0.0.1:7880
wait_for egress 60 curl -sf http://127.0.0.1:8089
PY=(docker run --rm --network host -v "$OUT:/out" -v "$HERE:/h:ro" -e ROOM=$ROOM -e PUB_JSON=/out/pub.json
  -e LK_KEY=$KEY -e LK_SECRET="$SECRET")
publish() {
  docker rm -f $P-pub >/dev/null 2>&1 || true
  rm -f "$OUT/pub.json"
  docker run -d --name $P-pub --network host -v "$OUT:/out" -v "$HERE:/h:ro" -e ROOM=$ROOM -e IDENTITY=pub \
    -e PUB_JSON=/out/pub.json -e LK_KEY=$KEY -e LK_SECRET="$SECRET" replay-proof-py python /h/pub.py >/dev/null
  wait_for publisher 60 test -s "$OUT/pub.json"
}
publish
stuck=0
for ((i = 1; i <= N; i++)); do
  if ((i % 2)); then kind=cold; publish; else kind=warm; fi
  line=$("${PY[@]}" replay-proof-py python /h/starttrial.py)
  echo "$EGRESS_IMAGE trial $i $kind $line"
  [[ "$line" == ok* ]] || stuck=$((stuck + 1))
done
echo "$EGRESS_IMAGE: $stuck of $N starts did not record"
