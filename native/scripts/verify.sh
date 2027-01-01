#!/usr/bin/env bash
# Phase 0's definition of done, with real exit codes. Run from anywhere:
#
#   RESULT_SCHEMA_HOST=/path/to/result.schema.json native/scripts/verify.sh
#
# RESULT_SCHEMA_HOST defaults to scripts/native-baseline/result.schema.json in this checkout.
# Every step runs even if an earlier one fails, and the summary lists all of them.
#
#   native/scripts/verify.sh                            # every step
#   native/scripts/verify.sh --part lint [--part build] # only the steps of those parts
#   native/scripts/verify.sh --list                     # "part<TAB>step", running nothing
#
# Every step belongs to one part, so CI can run them in separate jobs (.github/workflows/native.yml):
#   build      build, tests and probes
#   lint       formatting, lints, policy and the cross-target checks
#   main-only  what pull requests leave to main: the player without AAC and the release build with
#              its checks
# scripts/test-verify-parts.sh holds this to the workflow.
set -uo pipefail

PARTS="build lint main-only"
selected=" "
LIST=0
while [ $# -gt 0 ]; do
  case "$1" in
    --part)
      case " $PARTS " in *" ${2:-} "*) ;; *) echo "verify: --part takes one of: $PARTS" >&2; exit 2 ;; esac
      selected="$selected$2 "; shift 2 ;;
    --list) LIST=1; shift ;;
    *) echo "verify: unknown option $1" >&2; exit 2 ;;
  esac
done
[ "$selected" != " " ] || selected=" $PARTS "

NATIVE_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ROOT="$(cd "$NATIVE_DIR/.." && pwd)"
IN_IMAGE="$NATIVE_DIR/scripts/in-image.sh"
SCHEMA="${RESULT_SCHEMA_HOST:-$ROOT/scripts/native-baseline/result.schema.json}"
COMMIT="$(git -C "$ROOT" rev-parse HEAD)"

if [ -f "$SCHEMA" ]; then
  export NATIVE_DOCKER_ARGS="-v $SCHEMA:/schema/result.schema.json:ro -e RESULT_SCHEMA=/schema/result.schema.json -e GIT_COMMIT=$COMMIT"
else
  [ "$LIST" = 1 ] ||
  echo "verify: no schema at $SCHEMA, so the two result steps will fail" >&2
  export NATIVE_DOCKER_ARGS="-e GIT_COMMIT=$COMMIT"
fi

names=()
codes=()
step() { # <part> <name> <command...>
  local part="$1"
  case " $PARTS " in *" $part "*) ;; *) echo "verify: step '$part' is in no part ($PARTS)" >&2; exit 2 ;; esac
  local name="$2"; shift 2
  case "$selected" in *" $part "*) ;; *) return 0 ;; esac
  if [ "$LIST" = 1 ]; then printf '%s\t%s\n' "$part" "$name"; return 0; fi
  echo
  echo "=== $name"
  echo "\$ $*"
  "$@"
  local rc=$?
  echo "--- $name: exit $rc"
  names+=("$name")
  codes+=("$rc")
}

step lint "every verify step is in a part" "$NATIVE_DIR/scripts/test-verify-parts.sh"
step lint "CI: which app a change affects" "$NATIVE_DIR/scripts/test-ci-apps.sh"
step lint "UI review: which stories render twice" "$NATIVE_DIR/scripts/test-ui-review-second-render.sh"
step lint "UI review: the PR section splice" "$NATIVE_DIR/scripts/test-ui-review-splice.sh"
step lint "vendored crates match series" "$NATIVE_DIR/third_party/vendor.sh" --check
step lint "the apps' minimum apiLevel is one the server sends" "$NATIVE_DIR/scripts/check-api-level.sh"
step lint "contract matches PIN" "$NATIVE_DIR/scripts/pin-contract.sh" --check
# A sentence both apps need lives in core; the list of old copies only shrinks.
step lint "shared text: the check's tests" python3 -B -m unittest discover -s "$NATIVE_DIR/scripts" -p 'test_check_shared_text.py'
step lint "no sentence typed in both apps" python3 -B "$NATIVE_DIR/scripts/check-shared-text.py"
step lint "e2ee vectors: reader agrees with every case" python3 -I -B "$NATIVE_DIR/crates/semaphore-e2ee/tests/vectors.py"
step lint "e2ee vectors: every check is noticed" python3 -I -B "$NATIVE_DIR/crates/semaphore-e2ee/tests/vectors.py" --mutate
step lint "e2ee rules: the second implementation agrees with every case" python3 -I -B "$NATIVE_DIR/crates/semaphore-e2ee/tests/vectors/rules_model.py" --check
step lint "generated client matches the contract" "$NATIVE_DIR/scripts/gen-api.sh" --check
step lint "an edited generated file is refused" "$NATIVE_DIR/scripts/test-gen-api.sh"
step build "cargo build --workspace" "$IN_IMAGE" cargo build --locked --workspace
# Cisco's OpenH264 for the encoder smoke test (crates/semaphore-media-livekit/tests/openh264_smoke.rs),
# downloaded here on the host and checked against its pinned hashes; REQUIRED makes the test fail
# rather than skip without it.
openh264_args=""
case "$LIST$selected" in
  0*" build "*)
    if openh264_lib="$("$NATIVE_DIR/scripts/fetch-openh264.sh" linux-x86_64)"; then
      openh264_args="-e SEMAPHORE_OPENH264_PATH=$openh264_lib"
    else
      echo "verify: couldn't fetch OpenH264, so the encoder smoke test will fail" >&2
    fi ;;
esac
step build "cargo test --workspace" env NATIVE_DOCKER_ARGS="$NATIVE_DOCKER_ARGS $openh264_args -e SEMAPHORE_OPENH264_REQUIRED=1" \
  "$IN_IMAGE" cargo test --locked --workspace
# The player without AAC: the shipped default has it (docs/player.md), the refusal paths need both.
step main-only "player without AAC" "$IN_IMAGE" cargo test --locked -p semaphore-player --no-default-features
# The app's code behind the shipped `player` feature, which the workspace run leaves out.
step build "the app with its players" "$IN_IMAGE" cargo test --locked -p semaphore-app --features player
step lint "cargo fmt --check" "$IN_IMAGE" cargo fmt --all --check
step lint "cargo clippy" "$IN_IMAGE" cargo clippy --locked --workspace --all-targets -- -D warnings
step lint "cargo clippy, the app with its players" "$IN_IMAGE" cargo clippy --locked -p semaphore-app --features player --all-targets -- -D warnings
step lint "cargo deny check" "$IN_IMAGE" cargo deny check
step lint "zbus 5 has no tokio feature" "$IN_IMAGE" scripts/check-zbus-tokio.sh
step lint "zbus and zvariant have their fixes" "$IN_IMAGE" scripts/check-zbus-patched.sh
step lint "core boundary" "$IN_IMAGE" python3 scripts/check-core-boundary.py
step lint "guards reject bad input" "$IN_IMAGE" scripts/test-policy.sh
step lint "core: cargo check Android" "$IN_IMAGE" cargo check --locked -p semaphore-core --target aarch64-linux-android
step lint "core: cargo check iOS" "$IN_IMAGE" cargo check --locked -p semaphore-core --target aarch64-apple-ios
step lint "patched Windows renderer: cargo check" "$IN_IMAGE" cargo check --locked -p gpui-pre-windows --target x86_64-pc-windows-msvc
step build "video surface draws on lavapipe" "$IN_IMAGE" sh -c 'cargo build --locked -q -p rig-surface-smoke && VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json XDG_RUNTIME_DIR=/tmp /cache/target/debug/rig-surface-smoke'
step lint "rig-surface-smoke: cargo check Windows" "$IN_IMAGE" cargo check --locked -p rig-surface-smoke --target x86_64-pc-windows-msvc
# The OS sleep and network listeners: the furthest the image gets towards the app on Windows (net and
# media need MSVC headers for ring and libwebrtc; the windows-link CI job builds the rest).
step lint "platform-desktop: cargo clippy Windows" "$IN_IMAGE" cargo clippy --locked -p semaphore-platform-desktop --target x86_64-pc-windows-msvc --all-targets -- -D warnings
step lint "T11 Windows capture: cargo check" "$IN_IMAGE" cargo check --locked -p semaphore-sysaudio --no-default-features --target x86_64-pc-windows-msvc
# The replay buffer's Windows code (free space, lock files): nothing links it into the app yet.
step lint "replay: cargo clippy Windows" "$IN_IMAGE" env WINDOWS_CARGO=clippy sh scripts/check-webrtc-windows.sh \
  -p semaphore-replay --all-targets -- -D warnings
# The capture shim's Rust (webrtc-sys and libwebrtc bridges, the probe): C++ isn't built here.
step lint "capture shim + probe: cargo check Windows" "$IN_IMAGE" sh scripts/check-webrtc-windows.sh \
  -p semaphore-media-livekit --lib --tests --example capture_probe -p rig-fake-camera
step build "capture probe: Xvfb screen and PipeWire camera" "$NATIVE_DIR/scripts/capture-probe.sh"
step build "desktop: hide/show on X11 and Wayland, tray and notifier on private buses" "$NATIVE_DIR/scripts/desktop-probe.sh"
step build "T10 harness: screenshot on lavapipe" "$IN_IMAGE" scripts/shot.sh shell-connected 800 480 results/phase0/shots
step main-only "cargo build --release -p semaphore-app" "$IN_IMAGE" nice -n 10 cargo build --locked --release -p semaphore-app
step main-only "release binary has no static OpenH264" "$IN_IMAGE" scripts/check-no-static-openh264.sh \
  /cache/target/release/semaphore-app /cache/target
step main-only "release binary: VA-API built in, libva only dlopened" "$IN_IMAGE" scripts/check-vaapi-lazy.sh \
  /cache/target/release/semaphore-app
step main-only "release binary: NVENC built in, CUDA only dlopened" "$IN_IMAGE" scripts/check-nvenc-lazy.sh \
  /cache/target/release/semaphore-app
step main-only "release binary joins a real LiveKit room" "$NATIVE_DIR/scripts/media-probe.sh"
step main-only "emit result JSON" "$IN_IMAGE" python3 scripts/emit-result.py \
  /cache/target/release/semaphore-app results/phase0/native-shell.json
step main-only "validate result JSON" "$IN_IMAGE" python3 scripts/validate-result.py results/phase0/native-shell.json

[ "$LIST" = 0 ] || exit 0
echo
echo "=== summary"
failed=0
for i in "${!names[@]}"; do
  printf '%-44s exit %s\n' "${names[$i]}" "${codes[$i]}"
  [ "${codes[$i]}" = 0 ] || failed=1
done
exit "$failed"
