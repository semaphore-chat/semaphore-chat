#!/usr/bin/env bash
# Run the instrumented Android tests on an x86_64 emulator, in Docker, on the shared
# semaphore-test network.
#
#   native/scripts/android-device-test.sh
#
# What a JVM test cannot reach, on a real Android runtime: the TLS verifier's Android half
# (NativeLib.init -> rustls-platform-verifier), KeystoreSecretStore over the Android Keystore, and
# the core signing in, hearing a live message and restoring its session against
# semaphore-fake-server with both of them in place
# (native/android/app/src/androidTest/.../DeviceCoreTest.kt). What each test does and does not
# prove is listed in native/android/README.md.
#
# Steps:
#  1. build (or reuse) semaphore-native-android-emulator, layered on the Android image by
#     native/docker/Dockerfile.android-emulator: the emulator and the x86_64 AOSP Android
#     14 system image, each pinned by URL and sha256;
#  2. in one container on semaphore-test, as the host user, with --device /dev/kvm:
#     - the emulator starts headless in the background while
#       `ANDROID_ABIS=x86_64 scripts/android.sh --inner` builds the x86_64 libraries, the Kotlin
#       bindings, the debug APK and runs the JVM test;
#     - semaphore-fake-server on 127.0.0.1:<fake port>, and an HTTPS server with a self-signed
#       certificate on 127.0.0.1:<tls port>;
#     - adb wait-for-device, then sys.boot_completed, then ./gradlew connectedDebugAndroidTest,
#       with the fake server's address and the certificate's fingerprint as instrumentation
#       arguments. The results are printed one test at a time and counted.
#  3. on exit (EXIT, INT, TERM) the container is removed, and with it the emulator, the AVD (under
#     the container's /tmp) and both servers. The container is named per checkout and labelled for
#     `scripts/test-stack.sh ls`, so one left by a SIGKILL shows up there and the next run in this
#     checkout removes it. No network is created or removed; no other container is touched.
#
# SEMAPHORE_PR_DEVICE_TESTS=1 leaves out the @MainOnly tests, which a JVM test covers as well (CI
# sets it on pull requests; MainOnly.kt). Unset, every test but the @StressTest ones runs.
#
# SEMAPHORE_SKIP_JVM_TESTS=1 leaves android.sh's JVM tests out of step 2 (CI sets it: its APK job
# runs them). Unset, they run.
#
# Optional variables that narrow a run, for a developer's loop (CI sets none of them):
#   ANDROID_TEST_CLASS      the instrumented tests to run (the runner's `class` argument), e.g.
#                           app.semaphorechat.android.DeviceCallTeardownTest
#   SEMAPHORE_LIVEKIT_PATCH off: install the APK with the SDK's own PeerConnectionTransport and
#                           LocalParticipant, without native/android/livekit-patch (README.md,
#                           "LiveKit patch"), to see a test fail without it. The build's JVM tests
#                           still run on the patched SDK (the patch's own JVM tests would fail).
#   ANDROID_TEST_ARGS       more `-Pandroid.testInstrumentationRunnerArguments.<name>=<value>`
#                           words, e.g. teardownRuns=40 for DeviceCallTeardownTest. Without
#                           ANDROID_TEST_CLASS, the run leaves out @StressTest classes unless
#                           these include stress=true.
#
# Why the servers share the emulator's container: inside an emulator, 10.0.2.2 is QEMU's user-mode
# network's alias for the *emulator process's* own loopback. A server in a second container is a
# different host, reachable only as that container's bridge address, with the guest routing out
# through the emulator's NAT to get there. In the same container it is 10.0.2.2, and the guest
# needs no DNS and no address discovery.
#
# The trusted-certificate test signs in to https://dl.google.com: a chain the platform store trusts,
# which a locally generated certificate is not, on a host the run's own downloads need anyway. It
# needs outbound HTTPS from the container.
set -euo pipefail

NATIVE_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ROOT="$(cd "$NATIVE_DIR/.." && pwd)"
HOST_UID="$(id -u)"
HOST_GID="$(id -g)"

# The scenario's ids, as semaphore-fake-server's entity_uuid serves them (android.sh computes the
# same, for the JVM test).
entity_uuid() {
  python3 -c 'import sys, uuid; print(uuid.uuid5(uuid.UUID(int=0x5e3a9b0e000040008000656e74697479), sys.argv[1]))' "$1"
}

if [ "${1:-}" != --inner ]; then
  # Every tap, long press and swipe waits for a layout that has stopped moving (whenStill, in
  # DeviceUi.kt): a bare one is aimed at where a control was before the keyboard moved it, and
  # misses now and then on a slow emulator (#1040). Checked before anything is built or booted.
  bare="$(grep -rnE '\.perform(Click|TouchInput) *[({]' "$NATIVE_DIR/android/app/src/androidTest" \
            | grep -v 'whenStill(compose)\.perform' || true)"
  if [ -n "$bare" ]; then
    echo "$bare" >&2
    echo "android-device-test: these gestures do not wait for a still layout: write" >&2
    echo "  compose.onNode(...).whenStill(compose).performClick()   (on one line; see DeviceUi.kt)" >&2
    exit 1
  fi

  # The Android image, built if this is its first use: the emulator image is layered on it.
  # Its name only: it is pulled or built below only if the emulator image has to be built.
  android_image="$(bash "$NATIVE_DIR/scripts/android.sh" --print-name)"
  # Everything the image is built from: the Dockerfile, the package XML files it copies, the base.
  tag="$( { cat "$NATIVE_DIR/docker/Dockerfile.android-emulator" \
              "$NATIVE_DIR/docker/android-emulator/emulator-package.xml" \
              "$NATIVE_DIR/docker/android-emulator/system-image-package.xml";
            echo "$android_image"; } | sha256sum | cut -c1-12)"
  image="semaphore-native-android-emulator:$tag"

  # shellcheck source=image-cache.sh
  . "$NATIVE_DIR/scripts/image-cache.sh"
  if ! native_image_fetch "$image"; then
    bash "$NATIVE_DIR/scripts/android.sh" --print-image >/dev/null
    echo "android-device-test: building $image (the emulator and its system image) ..." >&2
    native_image_build "$image" -f "$NATIVE_DIR/docker/Dockerfile.android-emulator" \
      --build-arg "BASE=$android_image" \
      "$NATIVE_DIR"
  fi
  # Prints the image, pulled or built first, and runs nothing (.github/workflows/native-images.yml).
  if [ "${1:-}" = --print-image ]; then echo "$image"; exit 0; fi

  if [ ! -r /dev/kvm ] || [ ! -w /dev/kvm ]; then
    echo "android-device-test: /dev/kvm must be readable and writable: the emulator needs it" >&2
    echo "(on a bare machine: add your user to the kvm group)" >&2
    exit 1
  fi

  "$ROOT/scripts/test-net.sh" >/dev/null

  checkout="$(printf '%s' "$ROOT" | sha256sum | cut -c1-8)"
  container="native-android-device-$checkout"
  # DeviceVoiceTest calls a real LiveKit: the server and one audio publisher live on
  # semaphore-test, reached from the emulator by IP through QEMU's user-mode network. They are
  # containers only, and down removes them; no network is created or removed.
  LK_STACK="$NATIVE_DIR/scripts/lk-stack.sh"
  lk_up=0
  # Named per checkout, like the emulator's container, so a run in another checkout (which
  # starts and removes its own LiveKit) never removes this one's.
  export LK_STACK_NAME="native-android-lk-$checkout"
  # At debug level the server logs each offer it receives and each answer it sends; the whole log
  # is saved with the test results (CI uploads them), so a call that never negotiated says which
  # side dropped its offer or answer (#1303).
  export LK_LOG_LEVEL=debug
  lk_log="$NATIVE_DIR/android/app/build/outputs/androidTest-results/livekit-server.log"
  voice_room="$(entity_uuid vc-squad)"
  remove_container() {
    if [ -n "$watcher_pid" ]; then kill "$watcher_pid" 2>/dev/null || true; fi
    rm -rf "$signal_dir"
    docker rm -f "$container" >/dev/null 2>&1 || true
    if [ "$lk_up" = 1 ]; then
      if [ -d "$(dirname "$lk_log")" ]; then bash "$LK_STACK" save "$lk_log" >/dev/null 2>&1 || true; fi
      bash "$LK_STACK" down >/dev/null 2>&1 || true
    fi
  }
  # Set before anything starts, so no signal can leave the container behind. A signal exits the
  # script, which runs the EXIT trap that removes the container. It
  # never removes the network or anything it did not start.
  trap remove_container EXIT
  trap 'exit 143' INT TERM
  # The inner script writes `go` just before Gradle; the watcher below joins the demo participant
  # then and writes `joined` (or `failed`), which the inner script waits for. A directory under the
  # checkout, which the container mounts at the same path.
  signal_dir="$NATIVE_DIR/android/.device-test-signal"
  watcher_pid=""
  # A leftover of a killed run in this checkout (and a second run here would share the build dirs).
  remove_container

  # Started before the emulator container, so the fake server can sign tokens for it from the
  # start, and the call has someone publishing audio to subscribe to.
  echo "android-device-test: LiveKit on semaphore-test ..." >&2
  # Set before the start, so the EXIT trap downs it after a failed or interrupted `up`.
  lk_up=1
  lk_url="$(bash "$LK_STACK" up 40)"
  lk_key="$(bash "$LK_STACK" key)"
  lk_secret="$(bash "$LK_STACK" secret)"
  # The demo participant is NOT joined here: it publishes a 30-minute file as its microphone and
  # the CLI unpublishes the track when the file ends (it stays in the room, silent). A cold CI
  # runner can spend a good part of that building before the tests start, so the demo joins when the
  # container says it is about to run them (see the signal below).

  # --sysctl: the modem simulator binds an IPv6 loopback socket that QEMU's chardev cannot resolve
  # without an IPv6 address; disabling IPv6 in the container makes it fall back to IPv4, so a
  # simulated cellular call reaches the emulated phone (DeviceTelecomCallTest).
  # --device /dev/kvm: the emulator accelerates in hardware, as it does in CI. --group-add: the
  # container's user has no supplementary groups, so a /dev/kvm that is 0660 root:kvm needs the
  # device's own gid. The label is the one scripts/test-stack.sh ls filters on.
  docker run -d --init \
    --name "$container" \
    --label "org.semaphore-chat.test-stack.ticket=android-device-$checkout" \
    --label "org.semaphore-chat.test-stack.role=android-device-test" \
    --network semaphore-test \
    --sysctl net.ipv6.conf.all.disable_ipv6=1 \
    --device /dev/kvm \
    --group-add "$(stat -c %g /dev/kvm)" \
    --user "$HOST_UID:$HOST_GID" \
    -v "$ROOT:$ROOT" \
    -v "$(native_cache_mount "${NATIVE_CARGO_CACHE:-semaphore-native-cargo}" /cache/cargo)" \
    -v "semaphore-native-target-android-$checkout:/cache/target" \
    -v "$(native_cache_mount "${NATIVE_GRADLE_CACHE:-semaphore-android-gradle}" /cache/gradle)" \
    -v semaphore-android-home:/cache/home \
    -e "CARGO_INCREMENTAL=${CARGO_INCREMENTAL:-0}" \
    -e "CI=${CI:-false}" \
    -e "SEMAPHORE_LK_URL=$lk_url" \
    -e "SEMAPHORE_LK_KEY=$lk_key" \
    -e "SEMAPHORE_LK_SECRET=$lk_secret" \
    -e "SEMAPHORE_VOICE_ROOM=$voice_room" \
    -e "SEMAPHORE_DEMO_SIGNAL=$signal_dir" \
    -e "ANDROID_TEST_CLASS=${ANDROID_TEST_CLASS:-}" \
    -e "SEMAPHORE_LIVEKIT_PATCH=${SEMAPHORE_LIVEKIT_PATCH:-}" \
    -e "SEMAPHORE_SKIP_JVM_TESTS=${SEMAPHORE_SKIP_JVM_TESTS:-}" \
    -e "ANDROID_TEST_ARGS=${ANDROID_TEST_ARGS:-}" \
    -e "SEMAPHORE_PR_DEVICE_TESTS=${SEMAPHORE_PR_DEVICE_TESTS:-}" \
    -w "$NATIVE_DIR" \
    "$image" bash scripts/android-device-test.sh --inner "$@" >/dev/null

  mkdir -p "$signal_dir"
  (
    until [ -e "$signal_dir/go" ]; do
      docker ps -q --filter "name=^$container\$" | grep -q . || exit 0
      sleep 1
    done
    if bash "$LK_STACK" join-demo "$voice_room" demo >"$signal_dir/join.log" 2>&1; then
      touch "$signal_dir/joined"
    else
      touch "$signal_dir/failed"
    fi
  ) &
  watcher_pid=$!

  # In the background and waited for: bash runs a trap when `wait` is interrupted, not while a
  # foreground command (docker logs -f, docker wait) is running.
  status_file="$(mktemp)"
  docker logs -f "$container" &
  logs_pid=$!
  docker wait "$container" >"$status_file" &
  wait_pid=$!
  trap 'remove_container; kill "$logs_pid" "$wait_pid" 2>/dev/null || true; rm -f "$status_file"' EXIT
  trap 'exit 143' INT TERM
  wait "$wait_pid" || true
  wait "$logs_pid" 2>/dev/null || true
  status="$(cat "$status_file")"
  [ "$status" = 0 ] || { echo "android-device-test: the container exited ${status:-?}" >&2; exit 1; }
  exit 0
fi

# ----- inside the emulator image ----------------------------------------------

ANDROID_DIR="$NATIVE_DIR/android"
APP="$ANDROID_DIR/app"
ADB="$ANDROID_HOME/platform-tools/adb"
EMULATOR="$ANDROID_HOME/emulator/emulator"
AVD="semaphore-device-test"
# Under the container's /tmp: it goes with the container and never lands in the shared HOME volume.
export ANDROID_AVD_HOME=/tmp/avd
SERIAL=emulator-5554
SYSTEM_IMAGE="system-images;android-34;default;x86_64"
FAKE_PORT=18080
TLS_PORT=18443
TRUSTED_SERVER="https://dl.google.com"
FAKE_LOG=/tmp/fake-server.log
EMULATOR_LOG=/tmp/emulator.log
# The LiveKit stack the outer script started: what the fake server signs tokens for, and the room
# DeviceVoiceTest joins.
LK_URL="${SEMAPHORE_LK_URL:?set by the outer script}"
LK_KEY="${SEMAPHORE_LK_KEY:?set by the outer script}"
LK_SECRET="${SEMAPHORE_LK_SECRET:?set by the outer script}"
VOICE_ROOM="${SEMAPHORE_VOICE_ROOM:?set by the outer script}"
DEMO_SIGNAL="${SEMAPHORE_DEMO_SIGNAL:?set by the outer script}"


emulator_pid=""
fake_pid=""
tls_pid=""
tls_dir=""
cell_pid=""
cell_adb_pid=""
cell_fifo=""

cleanup() {
  if [ -n "$cell_pid" ]; then kill "$cell_pid" 2>/dev/null || true; fi
  if [ -n "$cell_adb_pid" ]; then kill "$cell_adb_pid" 2>/dev/null || true; fi
  if [ -n "$tls_pid" ]; then kill "$tls_pid" 2>/dev/null || true; fi
  if [ -n "$fake_pid" ]; then kill "$fake_pid" 2>/dev/null || true; fi
  if [ -n "$emulator_pid" ]; then kill "$emulator_pid" 2>/dev/null || true; fi
  "$ADB" kill-server >/dev/null 2>&1 || true
  if [ -n "$tls_dir" ]; then rm -rf "$tls_dir"; fi
  if [ -n "$cell_fifo" ]; then rm -f "$cell_fifo"; fi
}
trap cleanup EXIT INT TERM

entity() { entity_uuid "$1"; }

echo "=== emulator acceleration"
"$EMULATOR" -accel-check || {
  echo "android-device-test: no hardware acceleration for the emulator" >&2
  exit 1
}

echo "=== emulator (headless, $AVD)"
# Fresh every run: the AVD is cheap to create and must match the image in this image.
mkdir -p "$ANDROID_AVD_HOME"
echo no | avdmanager create avd --force -n "$AVD" -k "$SYSTEM_IMAGE" -d pixel_5 >/dev/null
# Started before the build below, which takes longer than a boot.
"$EMULATOR" -avd "$AVD" -port "${SERIAL#emulator-}" \
  -no-window -no-audio -no-boot-anim -no-snapshot -no-metrics \
  -gpu swiftshader_indirect -accel on -cores 4 -memory 2048 \
  >"$EMULATOR_LOG" 2>&1 &
emulator_pid=$!

echo "=== x86_64 libraries, bindings, APK and the JVM tests unless skipped (android.sh --inner)"
# Always on the patched SDK: SEMAPHORE_LIVEKIT_PATCH applies to the APK installed below only.
SEMAPHORE_LIVEKIT_PATCH= SEMAPHORE_MOBILE_TEST_SUPPORT=1 ANDROID_ABIS=x86_64 \
  bash "$NATIVE_DIR/scripts/android.sh" --inner

echo "=== semaphore-fake-server on 127.0.0.1:$FAKE_PORT"
/cache/target/debug/fake-server --scenario showcase --port "$FAKE_PORT" --bind 127.0.0.1 \
  --livekit-url "$LK_URL" --livekit-key "$LK_KEY" --livekit-secret "$LK_SECRET" \
  >"$FAKE_LOG" 2>&1 &
fake_pid=$!
for _ in $(seq 1 300); do
  grep -q 'listening on' "$FAKE_LOG" && break
  kill -0 "$fake_pid" 2>/dev/null || { cat "$FAKE_LOG" >&2; echo "android-device-test: fake-server exited" >&2; exit 1; }
  sleep 0.1
done
grep -q 'listening on' "$FAKE_LOG" \
  || { cat "$FAKE_LOG" >&2; echo "android-device-test: fake-server never listened" >&2; exit 1; }
cat "$FAKE_LOG"

echo "=== HTTPS server with a self-signed certificate on 127.0.0.1:$TLS_PORT"
# The device must refuse this one. Its fingerprint is passed to the test, which checks it saw the
# same certificate before checking that the core refuses it.
tls_dir="$(mktemp -d)"
openssl req -x509 -newkey rsa:2048 -nodes -days 1 -sha256 \
  -subj "/CN=Semaphore device test" -addext "subjectAltName=IP:10.0.2.2" -keyout "$tls_dir/key.pem" -out "$tls_dir/cert.pem" \
  >/dev/null 2>&1
tls_sha="$(openssl x509 -in "$tls_dir/cert.pem" -outform DER | sha256sum | cut -d' ' -f1)"
echo "certificate sha256: $tls_sha"
openssl s_server -quiet -www -accept "127.0.0.1:$TLS_PORT" \
  -cert "$tls_dir/cert.pem" -key "$tls_dir/key.pem" >/tmp/tls-server.log 2>&1 &
tls_pid=$!
for _ in $(seq 1 100); do
  (exec 3<>"/dev/tcp/127.0.0.1/$TLS_PORT") 2>/dev/null && break
  sleep 0.1
done

export ANDROID_SERIAL="$SERIAL"
echo "=== boot"
"$ADB" start-server >/dev/null
timeout 600 "$ADB" wait-for-device || { tail -50 "$EMULATOR_LOG" >&2; echo "android-device-test: adb saw no device" >&2; exit 1; }
deadline=$((SECONDS + 600))
while [ "$("$ADB" shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" != 1 ]; do
  kill -0 "$emulator_pid" 2>/dev/null \
    || { tail -50 "$EMULATOR_LOG" >&2; echo "android-device-test: the emulator exited" >&2; exit 1; }
  [ "$SECONDS" -lt "$deadline" ] \
    || { tail -50 "$EMULATOR_LOG" >&2; echo "android-device-test: boot timed out" >&2; exit 1; }
  sleep 2
done
"$ADB" devices
"$ADB" shell getprop ro.build.version.release

# The system's own animations end at once: the keyboard's slide, which moves most of a screen under
# the tests' taps, and activity and window transitions. What still moves is waited for by whenStill
# (DeviceUi.kt). Compose's animations run on the tests' clock either way.
echo "=== system animations off"
for scale in window_animation_scale transition_animation_scale animator_duration_scale; do
  "$ADB" shell settings put global "$scale" 0
done

# DeviceVoiceTest joins with the microphone: the permissions are granted here, before Gradle
# installs over this APK (an update keeps runtime grants, and connectedAndroidTest installs with -r).
echo "=== microphone and camera permissions for DeviceVoiceTest"
"$ADB" install -r -t "$APP/build/outputs/apk/debug/app-debug.apk" >/dev/null
"$ADB" shell pm grant app.semaphorechat.android android.permission.RECORD_AUDIO
"$ADB" shell pm grant app.semaphorechat.android android.permission.BLUETOOTH_CONNECT
# The camera test skips only on a device whose CameraManager lists no camera (the CI emulator has one).
"$ADB" shell pm grant app.semaphorechat.android android.permission.CAMERA
# Room in the log buffer for the LiveKit SDK's debug lines: the per-test logcat and a test's own
# read of the peer connections' states must not lose a call's start (#1303).
"$ADB" logcat -G 16M || true

# The demo participant joins now, not at the start: its tone is 30 minutes long (the run itself takes
# about 7), and the build above can take a good part of that on a cold runner.
echo "=== demo participant joins LiveKit"
touch "$DEMO_SIGNAL/go"
for _ in $(seq 1 240); do
  [ -e "$DEMO_SIGNAL/joined" ] && break
  if [ -e "$DEMO_SIGNAL/failed" ]; then cat "$DEMO_SIGNAL/join.log" >&2; echo "android-device-test: the demo participant did not join" >&2; exit 1; fi
  sleep 0.5
done
[ -e "$DEMO_SIGNAL/joined" ] || { echo "android-device-test: the demo participant never joined" >&2; exit 1; }

# The narrowing a developer asked for (the header's ANDROID_TEST_CLASS, SEMAPHORE_LIVEKIT_PATCH and
# ANDROID_TEST_ARGS; none in CI) and a pull request's (SEMAPHORE_PR_DEVICE_TESTS).
narrow_args=()
[ -n "${ANDROID_TEST_CLASS:-}" ] && narrow_args+=("-Pandroid.testInstrumentationRunnerArguments.class=$ANDROID_TEST_CLASS")
[ "${SEMAPHORE_LIVEKIT_PATCH:-}" = off ] && narrow_args+=(-Psemaphore.livekitPatch=off)
for arg in ${ANDROID_TEST_ARGS:-}; do narrow_args+=("-Pandroid.testInstrumentationRunnerArguments.$arg"); done
# Stress loops (@StressTest, e.g. DeviceAudioInitRaceTest) are opt-in. The default run leaves them
# out rather than skipping them, since a skip fails the run (below). Naming classes in
# ANDROID_TEST_CLASS runs what was named; `stress=true` in ANDROID_TEST_ARGS keeps them in.
# A pull request also leaves out @MainOnly. The runner takes one comma-separated notAnnotation.
if [ -z "${ANDROID_TEST_CLASS:-}" ]; then
  left_out=()
  [[ " ${ANDROID_TEST_ARGS:-} " == *" stress=true "* ]] || left_out+=(app.semaphorechat.android.StressTest)
  [ "${SEMAPHORE_PR_DEVICE_TESTS:-}" = 1 ] && left_out+=(app.semaphorechat.android.MainOnly)
  if [ "${#left_out[@]}" != 0 ]; then
    narrow_args+=("-Pandroid.testInstrumentationRunnerArguments.notAnnotation=$(IFS=,; echo "${left_out[*]}")")
  fi
fi

# DeviceTelecomCallTest logs `CALL <number>` / `HANGUP <number>` under SemaphoreCellular;
# the watcher turns those into the emulator console's cellular call and cancel.
echo "=== cellular call watcher (SemaphoreCellular)"
cell_fifo="$(mktemp -u)"
mkfifo "$cell_fifo"
"$ADB" -s "$SERIAL" logcat -v brief -s SemaphoreCellular:I >"$cell_fifo" &
cell_adb_pid=$!
(
  while IFS= read -r line; do
    if [[ "$line" =~ (CALL|HANGUP)[[:space:]]+([^[:space:]]+) ]]; then
      action="${BASH_REMATCH[1]}"
      number="${BASH_REMATCH[2]}"
      if [ "$action" = CALL ]; then
        echo "android-device-test: cellular call $number" >&2
        "$ADB" -s "$SERIAL" emu gsm call "$number" </dev/null >/dev/null 2>&1 || true
      else
        echo "android-device-test: cellular hangup $number" >&2
        "$ADB" -s "$SERIAL" emu gsm cancel "$number" </dev/null >/dev/null 2>&1 || true
      fi
    fi
  done <"$cell_fifo"
) &
cell_pid=$!

echo "=== gradle connectedDebugAndroidTest"
results="$APP/build/outputs/androidTest-results"
cd "$ANDROID_DIR"
ran_tests() { [ -n "$(find "$results" -name '*.xml' -print -quit 2>/dev/null)" ]; }
gradle_log="$(mktemp)"
# A failing test fails the Gradle task, but the results below still say which: so its status is
# kept rather than ending the script here.
#
# The instrumented test's own dependencies (its classpath, and the test platform Gradle runs it
# with) are downloaded by this task, and Maven Central answers 429 now and then: that ended a run
# before any test started (#1040). So a run that failed on a download, with no test run yet, is
# tried again, twice at most. Any other failure is final.
for attempt in 1 2 3; do
  rm -rf "$results"
  gradle_status=0
  ./gradlew --no-daemon --console=plain connectedDebugAndroidTest \
    -Psemaphore.abis=x86_64 \
    -Pandroid.testInstrumentationRunnerArguments.server="http://10.0.2.2:$FAKE_PORT" \
    -Pandroid.testInstrumentationRunnerArguments.community="$(entity c-couch)" \
    -Pandroid.testInstrumentationRunnerArguments.channel="$(entity cc-general)" \
    -Pandroid.testInstrumentationRunnerArguments.author="$(entity u-priya)" \
    -Pandroid.testInstrumentationRunnerArguments.mod="$(entity u-marcus)" \
    -Pandroid.testInstrumentationRunnerArguments.dmGroup="$(entity dm-priya)" \
    -Pandroid.testInstrumentationRunnerArguments.bulkChannel="$(entity cc-lfg)" \
    -Pandroid.testInstrumentationRunnerArguments.tlsServer="https://10.0.2.2:$TLS_PORT" \
    -Pandroid.testInstrumentationRunnerArguments.tlsSha256="$tls_sha" \
    -Pandroid.testInstrumentationRunnerArguments.trustedServer="$TRUSTED_SERVER" \
    -Pandroid.testInstrumentationRunnerArguments.voiceChannel="$VOICE_ROOM" \
    -Pandroid.testInstrumentationRunnerArguments.voiceIdentity="$(entity me)" \
    -Pandroid.testInstrumentationRunnerArguments.voiceDemo="demo" \
    -Pandroid.testInstrumentationRunnerArguments.livekitUrl="$LK_URL" \
    -Pandroid.testInstrumentationRunnerArguments.livekitKey="$LK_KEY" \
    -Pandroid.testInstrumentationRunnerArguments.livekitSecret="$LK_SECRET" \
    -Pandroid.testInstrumentationRunnerArguments.ci="${CI:-false}" \
    "${narrow_args[@]}" \
    2>&1 | tee "$gradle_log" || gradle_status=$?
  if [ "$gradle_status" = 0 ] || ran_tests || [ "$attempt" = 3 ]; then break; fi
  grep -qE 'Could not (resolve|GET|HEAD|download) |status code (429|5[0-9][0-9])|Too Many Requests|Read timed out|Connection (reset|refused|timed out)' "$gradle_log" \
    || break
  # A rate limit's backoff, inside this bounded retry: there is no condition to wait on.
  backoff=$((attempt * 30))
  echo "android-device-test: a dependency download failed before any test ran (attempt $attempt of 3): again in ${backoff}s" >&2
  sleep "$backoff"
done
if [ -n "$cell_pid" ]; then kill "$cell_pid" 2>/dev/null || true; fi
if [ -n "$cell_adb_pid" ]; then kill "$cell_adb_pid" 2>/dev/null || true; fi
cell_pid=""
cell_adb_pid=""
rm -f "$cell_fifo"
cell_fifo=""
rm -f "$gradle_log"

# Gradle failed with no test run: a build or download failure, which the device's log knows nothing
# about. Said in so many words: "0 run" under a device crash log read as an emulator failure.
if [ "$gradle_status" != 0 ] && ! ran_tests; then
  echo "android-device-test: Gradle failed before any test ran (exit $gradle_status): the reason is in its output above, not on the device" >&2
  exit 1
fi

# DeviceChatTest's timing of a 1000-row reset crossing the FFI into the chat's state and its avatar
# check (pixels found, and where the screenshot went), and DeviceNotifyTest's report of whether a
# mention arrives under forced Doze, and DeviceCallTeardownTest's count of closes that landed, and
# DeviceTelecomIncomingTest's evidence (the call in `dumpsys telecom`, the answer's log lines), and
# the fake server's retried controls (FakeControl.kt).
echo "=== timings, avatar, Doze, teardown and telecom"
# From the log saved for each test, not the device's: a full run overwrites that one, and with it what
# a test that failed minutes ago had to say.
find "$results" -name 'logcat-*.txt' -exec grep -haE " (SemaphoreTiming|SemaphoreAvatar|SemaphoreDoze|SemaphoreTeardown|SemaphorePublishLoop|SemaphoreTelecomTest|SemaphoreFakeControl) *: " {} + || true
# The other side of a retried control: listed here, the first try arrived and its answer was lost;
# not listed, the request never got here (#1621).
echo "=== controls the fake server got again"
grep 'was sent again' "$FAKE_LOG" || true

# A crash ends the instrumentation with no stack trace in the results: print the device's.
if [ "$gradle_status" != 0 ]; then
  echo "=== device crash log"
  "$ADB" logcat -d -b crash 2>/dev/null | grep -E "Abort message|signal [0-9]|#0[0-9] pc" | head -n 40 || true
  "$ADB" logcat -d 2>/dev/null | grep -E "AndroidRuntime|FATAL EXCEPTION|runtime.cc|Caused by|panicked" | head -n 80 || true
fi

python3 - "$results" <<'PY'
import glob, sys, xml.etree.ElementTree as ET

tests = failures = skipped = 0
for path in sorted(glob.glob(sys.argv[1] + "/**/*.xml", recursive=True)):
    suite = ET.parse(path).getroot()
    for case in suite.iter("testcase"):
        if case.find("failure") is not None or case.find("error") is not None:
            outcome = "FAILED"
            failures += 1
        elif case.find("skipped") is not None:
            outcome = "SKIPPED"
            skipped += 1
        else:
            outcome = "passed"
        tests += 1
        print(f"{outcome:8} {case.get('classname')}.{case.get('name')} ({case.get('time')}s)")
print(f"\ninstrumented tests: {tests} run, {failures} failed, {skipped} skipped")
sys.exit(1 if failures or skipped or not tests else 0)
PY

# The reason, not only the symptom: the saved per-test logcat has the verifier's own verdict. A run
# narrowed to other tests (ANDROID_TEST_CLASS) has no TLS tests to read.
if [ -n "${ANDROID_TEST_CLASS:-}" ]; then
  echo "TLS reasons: not checked (ANDROID_TEST_CLASS=$ANDROID_TEST_CLASS)"
  [ "$gradle_status" = 0 ] || { echo "android-device-test: gradle exited $gradle_status" >&2; exit 1; }
  exit 0
fi
logcat_of() { find "$results" -name "logcat-*$1.txt" | head -1; }
refused="$(logcat_of tlsVerifierRefusesACertificateTheDeviceDoesNotTrust)"
accepted="$(logcat_of tlsVerifierAcceptsACertificateThePlatformStoreTrusts)"
[ -n "$refused" ] && grep -q 'UnknownIssuer' "$refused" \
  || { echo "android-device-test: the refused certificate's logcat has no UnknownIssuer" >&2; exit 1; }
[ -n "$accepted" ] && ! grep -q 'failed to verify TLS certificate' "$accepted" \
  || { echo "android-device-test: the trusted host's logcat is missing or shows a failed verification" >&2; exit 1; }
echo "TLS reasons: refused for UnknownIssuer; the trusted host verified"

# Gradle can fail after the tests (an uninstall, a device that dropped): that is a failure too.
[ "$gradle_status" = 0 ] \
  || { echo "android-device-test: gradle exited $gradle_status" >&2; exit 1; }
