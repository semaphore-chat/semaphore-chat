#!/usr/bin/env bash
# Checks which interfaces the native client gathers ICE candidates on (#1200). Run from anywhere.
#   native/crates/semaphore-media-livekit/proof/test-ice-interfaces.sh
# The interfaces are made up inside a container without any network (`--network none`), so the
# host's interfaces and Docker networks are untouched.
set -euo pipefail
NATIVE="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
ROOT="$(cd "$NATIVE/.." && pwd)"

"$NATIVE/scripts/in-image.sh" cargo test --locked -p semaphore-media-livekit --test network_filter --no-run
image="$("$NATIVE/scripts/in-image.sh" --print-image)"
checkout="$(printf '%s' "$ROOT" | sha256sum | cut -c1-8)"

# [DEFAULT_ROUTE=<interface>] run <expected addresses> <interface>=<address>...
run() {
  local expected="$1"; shift
  echo "=== interfaces: $*, default route: ${DEFAULT_ROUTE:-none} -> candidates: $expected"
  docker run --rm --init --network none --cap-add NET_ADMIN --user 0 \
    -v "semaphore-native-target-$checkout:/cache/target:ro" \
    -e "SEMAPHORE_ICE_ADDRESSES=$expected" \
    -e "DEFAULT_ROUTE=${DEFAULT_ROUTE:-}" \
    "$image" bash -ceu '
      n=0
      for pair in "$@"; do
        # One end of a veth pair each: unlike a dummy or an empty bridge, it has a carrier.
        ip link add "${pair%=*}" type veth peer name "peer$n"
        ip addr add "${pair#*=}/24" dev "${pair%=*}"
        ip link set "peer$n" up
        ip link set "${pair%=*}" up
        n=$((n + 1))
      done
      if [ -n "$DEFAULT_ROUTE" ]; then ip route add default dev "$DEFAULT_ROUTE"; fi
      bin=$(ls -t /cache/target/debug/deps/network_filter-* | grep -v "\.d$" | head -1)
      "$bin" --ignored --exact candidates_come_from_the_expected_interfaces
    ' bash "$@"
}

# A real uplink whose name looks virtual, next to a split-tunnel VPN: the default route keeps it.
DEFAULT_ROUTE=veth0 run 10.1.0.1,10.2.0.1 veth0=10.1.0.1 wg0=10.2.0.1 docker0=172.30.0.1
# Virtual interfaces next to a real and a VPN one.
run 10.1.0.1,10.2.0.1 eth9=10.1.0.1 wg0=10.2.0.1 docker0=172.30.0.1 \
  br-0123456789ab=172.31.0.1 veth1a2b3c4=172.29.0.1 virbr0=192.168.122.1 \
  podman0=10.88.0.1 cni-podman0=10.89.0.1 cni0=10.90.0.1 lxcbr0=10.0.3.1 lxdbr0=10.91.0.1
# Nothing else: the unfiltered list, not a call with no candidates.
run 172.30.0.1 docker0=172.30.0.1
