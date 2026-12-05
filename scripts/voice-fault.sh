#!/usr/bin/env bash
# Server-side voice faults on request, for blip tests that run inside a container (the native
# engine tests in native/scripts/in-image.sh, Playwright in the voice-e2e image) and so can't run
# docker themselves. The test asks through files in a directory both sides can see.
#
#   scripts/voice-fault.sh <dir> <livekit-container> [extra docker-run args for the 503 stand-in]
#
# A test writes <dir>/req-<id> holding one line, and waits for <dir>/done-<id> ("ok" or "error ..."):
#   pause <s>     docker pause the LiveKit container for <s> seconds: every connection freezes,
#                 no packet is answered (a server or a network path that hangs).
#   restart <s>   kill -9 LiveKit (its rooms are gone), answer its address with "503 no available
#                 server" for <s> seconds, as the ingress did while the real one was down
#                 (2026-12-05), then start it again and return once it answers.
# <dir>/ready exists while the daemon runs; tests skip without it. Ctrl-C or kill stops it, and
# the LiveKit container is left running and unpaused.
set -euo pipefail

dir="${1:?usage: voice-fault.sh <dir> <livekit-container> [stub docker-run args]}"
lk="${2:?usage: voice-fault.sh <dir> <livekit-container> [stub docker-run args]}"
shift 2
stub_args=("$@")
stub="$lk-fault-stub"

# What a load balancer with no backend says: every request gets a 503.
STUB_PY='import http.server as h
class H(h.BaseHTTPRequestHandler):
    def answer(self):
        body = b"no available server\n"
        self.send_response(503)
        self.send_header("Content-Type", "text/plain")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    do_GET = do_POST = do_HEAD = answer
    def log_message(self, *args):
        pass
h.ThreadingHTTPServer(("", 7880), H).serve_forever()'

lk_ip() {
  docker inspect -f '{{(index .NetworkSettings.Networks "semaphore-test").IPAddress}}' "$lk" 2>/dev/null
}

# Bounded: LiveKit answers HTTP on 7880 within a few seconds of starting.
wait_lk() {
  local ip
  for _ in $(seq 1 300); do
    ip="$(lk_ip)"
    if [ -n "$ip" ] && curl -sf -o /dev/null -m 1 "http://$ip:7880"; then return 0; fi
    sleep 0.2
  done
  return 1
}

# shellcheck disable=SC2329 # invoked by the EXIT trap
restore() {
  docker rm -f "$stub" >/dev/null 2>&1 || true
  docker unpause "$lk" >/dev/null 2>&1 || true
  docker start "$lk" >/dev/null 2>&1 || true
  rm -f "$dir/ready"
}
trap restore EXIT
trap 'exit 130' INT TERM

mkdir -p "$dir"
rm -f "$dir"/req-* "$dir"/done-*
wait_lk || { echo "voice-fault: $lk does not answer" >&2; exit 1; }
touch "$dir/ready"
echo "voice-fault: ready, watching $dir for $lk" >&2

run() {
  local verb="$1" secs="$2"
  case "$verb" in
    pause)
      docker pause "$lk" >/dev/null
      # The fault's own length, not a wait for anything.
      sleep "$secs"
      docker unpause "$lk" >/dev/null
      ;;
    restart)
      docker kill "$lk" >/dev/null
      docker run -d --rm --name "$stub" --network semaphore-test --network-alias "$lk" \
        ${stub_args[@]+"${stub_args[@]}"} python:3-alpine python -c "$STUB_PY" >/dev/null
      # The outage's own length, not a wait for anything.
      sleep "$secs"
      docker rm -f "$stub" >/dev/null
      docker start "$lk" >/dev/null
      wait_lk || { echo "error: $lk did not come back"; return 0; }
      ;;
    *)
      echo "error: unknown fault '$verb'"
      return 0
      ;;
  esac
  echo ok
}

# A daemon's poll for requests: a request is picked up within 0.2 s.
while :; do
  for req in "$dir"/req-*; do
    [ -e "$req" ] || continue
    id="${req##*/req-}"
    read -r verb secs <"$req" || true
    rm -f "$req"
    echo "voice-fault: $(date -u +%H:%M:%S) $verb ${secs:-} (request $id)" >&2
    result="$(run "$verb" "${secs:-0}" 2>&1 | tail -1)"
    echo "voice-fault: $(date -u +%H:%M:%S) done: $result" >&2
    echo "$result" >"$dir/done-$id.tmp"
    mv "$dir/done-$id.tmp" "$dir/done-$id"
  done
  sleep 0.2
done
