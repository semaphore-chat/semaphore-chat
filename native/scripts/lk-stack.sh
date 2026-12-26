#!/usr/bin/env bash
# A LiveKit server for native rigs, on semaphore-test, and the port measurement T1 needs.
#
#   native/scripts/lk-stack.sh up [<udp ports, default 200>]
#   native/scripts/lk-stack.sh down
#   native/scripts/lk-stack.sh logs [<lines, default 200>]
#                                            # the server's log tail, for a failed test's output
#   native/scripts/lk-stack.sh save <file>   # the server's whole log, each line cut short, into <file>
#   native/scripts/lk-stack.sh url           # ws:// address, reachable from containers and the host
#   native/scripts/lk-stack.sh key           # the API key tokens are signed with
#   native/scripts/lk-stack.sh secret        # its secret (the device test mints an admin token)
#   native/scripts/lk-stack.sh join-demo <room> [<identity, default demo>]
#                                            # a participant publishing call-tone.ogg as its mic and
#                                            # the CLI's demo video as its camera, left joined until down
#   native/scripts/lk-stack.sh measure <publishers> <subscribers>
#
# LK_STACK_NAME names the containers (default native-spike-livekit); the Android device test sets
# a per-checkout one so parallel checkouts do not remove each other's server.
# LK_LOG_LEVEL sets the server's log level (default info). The Android device test runs it at
# debug, so a call that never negotiates shows whether the server received and answered each offer.
#
# native/fixtures/media/call-tone.ogg is a generated 90-minute mono 48 kHz Opus tone (440 Hz sine,
# ~5 kb/s, ~3.4 MB). To regenerate it, from the repository root:
#   docker run --rm --user "$(id -u):$(id -g)" -v "$PWD/native/fixtures/media:/out" --entrypoint ffmpeg \
#     linuxserver/ffmpeg:version-7.1-cli -hide_banner -y \
#     -f lavfi -i "sine=frequency=440:sample_rate=48000:duration=5400" \
#     -ac 1 -c:a libopus -b:a 4k -application voip /out/call-tone.ogg
#
# Why not the voice-e2e compose stack: it brings up the whole app, and its host overlay
# publishes fixed ports. A rig that only needs media gets this instead. Nothing is
# published: a host binary reaches the container's semaphore-test address directly, which
# means no port mapping and no fixed host ports. No Docker network is created or removed.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
NAME="${LK_STACK_NAME:-native-spike-livekit}"
PORT_START=51000
# The same tags as docker-compose.yml's server and the CLI verified for this spike.
SERVER_IMAGE=livekit/livekit-server:v1.14.1
CLI_IMAGE=livekit/livekit-cli@sha256:04eff828f8edd810b996c18456a6260ba0698a60f8ea309d0f015c2b09696413
KEY=devkey
SECRET=secret-that-is-at-least-32-characters-long
ROOM=native-port-measure
LOG_LEVEL="${LK_LOG_LEVEL:-info}"
WORKERS=()

ip_of() {
  docker inspect -f '{{(index .NetworkSettings.Networks "semaphore-test").IPAddress}}' "$NAME"
}

up() {
  local ports="${1:-200}"
  "$ROOT/scripts/test-net.sh" >/dev/null
  docker rm -f "$NAME" >/dev/null 2>&1 || true
  docker run -d --name "$NAME" --network semaphore-test \
    -e LIVEKIT_CONFIG="$(printf 'port: 7880\nlogging:\n  level: %s\nrtc:\n  tcp_port: 7881\n  port_range_start: %d\n  port_range_end: %d\n  use_external_ip: false\nvideo:\n  codec_regression_threshold: 1\nkeys:\n  %s: %s\n' \
      "$LOG_LEVEL" "$PORT_START" "$((PORT_START + ports - 1))" "$KEY" "$SECRET")" \
    "$SERVER_IMAGE" >/dev/null
  local address; address="$(ip_of)"
  for _ in $(seq 1 60); do
    curl -sf -o /dev/null "http://$address:7880" && { echo "ws://$address:7880"; return 0; }
    sleep 0.5
  done
  docker logs --tail 20 "$NAME" >&2
  echo "lk-stack: server did not answer on $address:7880" >&2
  return 1
}

down() { docker rm -f "$NAME" "$NAME-demo" >/dev/null 2>&1 || true; }

# A join's log line carries both SDPs (tens of KB), so each line is cut short.
logs() {
  local lines="${1:-200}"
  echo "--- LiveKit server log ($NAME), last $lines lines ---"
  docker logs --tail "$lines" "$NAME" 2>&1 | cut -c1-1500 || true
  echo "--- end of LiveKit server log ---"
}

# The whole log, for a run's artifacts: at debug level a call's offers and answers are in it.
save() {
  local file="${1:?file}"
  docker logs "$NAME" 2>&1 | cut -c1-4000 >"$file" || true
}

# A participant that publishes audio, for a call's subscribe side: the CLI publishes a file as its
# microphone and keeps the room, and the 90-minute tone outlasts the whole device-test run.
join-demo() {
  local room="${1:?room}" who="${2:-demo}" attempt
  # Joined means it is in the room before the caller's test looks for it; a CLI that exits (a
  # missing file, a refused join) is reported now, not as a test timeout later. It is started again
  # twice: on a busy CI runner one join can time out, and the CLI does not try again.
  for attempt in 1 2 3; do
    docker rm -f "$NAME-demo" >/dev/null 2>&1 || true
    docker run -d --name "$NAME-demo" --network semaphore-test \
      -v "$ROOT/native/fixtures/media:/fixtures:ro" "$CLI_IMAGE" \
      --url "ws://$NAME:7880" --api-key "$KEY" --api-secret "$SECRET" \
      room join --identity "$who" --publish-demo --publish /fixtures/call-tone.ogg "$room" >/dev/null
    for _ in $(seq 1 40); do
      docker logs "$NAME-demo" 2>&1 | grep -q 'connected to room' && return 0
      docker ps --filter "name=$NAME-demo" --format '{{.Names}}' | grep -q . || break
      sleep 0.25
    done
    docker logs "$NAME-demo" >&2 || true
    echo "lk-stack: the demo participant did not join $room (attempt $attempt of 3)" >&2
  done
  return 1
}

lk() {
  docker run --rm --network semaphore-test "$CLI_IMAGE" \
    --url "ws://$NAME:7880" --api-key "$KEY" --api-secret "$SECRET" "$@"
}

# Sockets the server holds in its ICE range. The helper joins the server's namespace, which
# creates no network.
udp_ports_in_use() {
  docker run --rm --network "container:$NAME" alpine:3 cat /proc/net/udp \
    | awk 'NR > 1 { split($2, local_addr, ":"); print local_addr[2] }' \
    | while read -r hex; do
        port=$((16#$hex))
        [ "$port" -ge "$PORT_START" ] && echo "$port"
      done | sort -u | wc -l
}

# ACTIVE means ICE connected, which is the part a too-small range would break.
active_participants() {
  lk room participants list "$ROOM" 2>/dev/null | grep -c 'ACTIVE' || true
}

stop_workers() {
  [ "${#WORKERS[@]}" -gt 0 ] && docker rm -f "${WORKERS[@]}" >/dev/null 2>&1
  WORKERS=()
}

measure() {
  local publishers="$1" subscribers="$2" total=$(($1 + $2)) i name
  trap stop_workers EXIT
  echo "participants=0 udp_ports=$(udp_ports_in_use)"
  for i in $(seq 1 "$total"); do
    name="$NAME-peer-$i"
    WORKERS+=("$name")
    if [ "$i" -le "$publishers" ]; then
      docker run -d --name "$name" --network semaphore-test "$CLI_IMAGE" \
        --url "ws://$NAME:7880" --api-key "$KEY" --api-secret "$SECRET" \
        room join --identity "pub-$i" --publish-demo "$ROOM" >/dev/null
    else
      docker run -d --name "$name" --network semaphore-test "$CLI_IMAGE" \
        --url "ws://$NAME:7880" --api-key "$KEY" --api-secret "$SECRET" \
        room join --identity "sub-$i" --auto-subscribe "$ROOM" >/dev/null
    fi
    # Bounded poll on the condition: this peer's connection is up, or we report it isn't.
    local active=0
    for _ in $(seq 1 40); do
      active="$(active_participants)"
      [ "$active" -ge "$i" ] && break
      sleep 0.5
    done
    echo "participants=$i active=$active udp_ports=$(udp_ports_in_use)"
  done
  echo "final active=$(active_participants)/$total udp_ports=$(udp_ports_in_use)"
  # grep -c prints 0 and exits 1 on no matches, which is the good case.
  docker logs "$NAME" 2>&1 | grep -c -E 'address already in use|ports? exhausted|no available port|ICE failed|could not listen' \
    | sed 's/^/server_port_errors=/' || true
}

case "${1:-}" in
  up) shift; up "$@" ;;
  down) down ;;
  logs) shift; logs "$@" ;;
  save) shift; save "$@" ;;
  url) echo "ws://$(ip_of):7880" ;;
  key) echo "$KEY" ;;
  secret) echo "$SECRET" ;;
  join-demo) shift; join-demo "$@" ;;
  measure) shift; measure "$@" ;;
  *) sed -n '2,16p' "$0" >&2; exit 2 ;;
esac
