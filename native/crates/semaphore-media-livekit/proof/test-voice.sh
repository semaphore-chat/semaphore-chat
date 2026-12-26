#!/usr/bin/env bash
# Runs the voice tests against a real LiveKit server. Run from anywhere.
#   native/crates/semaphore-media-livekit/proof/test-voice.sh [cargo test filter]
#
# Four test files: voice.rs, negotiation_race.rs (a share started while a negotiation is ending),
# mic_bitrate.rs (what the mic sends at a channel's bitrate), then share_while_watching.rs (someone's video while our own share or camera starts and stops) with
# Cisco's pinned OpenH264 for H.264.
set -euo pipefail
NATIVE="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
openh264="$("$NATIVE/scripts/fetch-openh264.sh" linux-x86_64)"
export LK_STACK_NAME="${LK_STACK_NAME:-u11-livekit}"
"$NATIVE/scripts/lk-stack.sh" up 200 >/dev/null
# A failed run shows what the server saw before it is removed.
trap 'rc=$?; [ "$rc" = 0 ] || "$NATIVE/scripts/lk-stack.sh" logs; "$NATIVE/scripts/lk-stack.sh" down; exit "$rc"' EXIT
export NATIVE_DOCKER_ARGS="-e LK_URL=ws://$LK_STACK_NAME:7880 -e RUST_LOG=warn"
# 28 engines in 4 test threads outgrow the container's soft 2048 open files.
"$NATIVE/scripts/in-image.sh" sh -c 'ulimit -n 65536 && exec nice -n 10 "$@"' sh cargo test -p semaphore-media-livekit --test voice "${@:-}" -- --test-threads=4 --nocapture
"$NATIVE/scripts/in-image.sh" nice -n 10 cargo test -p semaphore-media-livekit --test negotiation_race "${@:-}" -- --nocapture
"$NATIVE/scripts/in-image.sh" nice -n 10 cargo test -p semaphore-media-livekit --test mic_bitrate "${@:-}" -- --nocapture
export NATIVE_DOCKER_ARGS="$NATIVE_DOCKER_ARGS -e SEMAPHORE_OPENH264_PATH=$openh264 -e SEMAPHORE_OPENH264_REQUIRED=1"
# One at a time: each call encodes and decodes several real video streams in software.
"$NATIVE/scripts/in-image.sh" nice -n 10 cargo test -p semaphore-media-livekit --test share_while_watching "${@:-}" -- --test-threads=1 --nocapture
