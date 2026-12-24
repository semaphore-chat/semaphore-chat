#!/usr/bin/env bash
# W2-desktop's headless proof, in the desktop image (the build image plus weston, sway and a passwd entry
# so dbus-daemon starts):
#
# - Close to tray's hide and show on the patched GPUI: rig-window-hide on X11 (Xvfb) and on Wayland
#   (weston's headless backend), both on lavapipe; and the compositor's close request (sway's
#   headless backend: `swaymsg kill`), answered by hiding from the should-close callback or closing.
# - The Linux tray on a private dbus-daemon with a fake StatusNotifierWatcher
#   (crates/semaphore-platform-desktop/tests/tray_linux.rs), and the notifier on one with a fake
#   org.freedesktop.Notifications (tests/notify_linux.rs: replace by tag, click with its activation
#   token, closed cleanup, withdraw). Plain `cargo test` skips both because the build image can't
#   start a bus.
# - The computer's idle time (tests/idle_linux.rs): X11 on Xvfb, ext-idle-notify on sway, and
#   fake and unanswering GNOME idle monitor and logind session on private dbus-daemons, and coming
#   back from idle on input (XTEST, a virtual pointer).
# - A live-region announcement out of a real window: on a private session bus, the AT-SPI bus
#   launcher and an accessibility bus, rig-announce opens the message list scrolled away from the
#   bottom and inserts one message from another user and one of its own. dbus-monitor must see
#   exactly one polite `Announcement` reading "Alice: hello from Alice", and none for the own row.
#
#   native/scripts/desktop-probe.sh
#
# No network, no devices, nothing on the host's display or session bus. Exit 0 only if all pass.
set -euo pipefail

NATIVE_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

if [ "${1:-}" != --inner ]; then
  # The build image's name only: it is pulled or built below only if this image has to be built.
  # The uid the Dockerfile takes is already in the base's tag.
  base="$("$NATIVE_DIR/scripts/in-image.sh" --print-name)"
  # Everything the image is built from: the base and the Dockerfile (it copies no files).
  tag="$( { echo "$base"; cat "$NATIVE_DIR/docker/Dockerfile.desktop"; } | sha256sum | cut -c1-12)"
  image="semaphore-native-desktop:$tag"
  # shellcheck source=image-cache.sh
  . "$NATIVE_DIR/scripts/image-cache.sh"
  if ! native_image_fetch "$image"; then
    "$NATIVE_DIR/scripts/in-image.sh" --print-image >/dev/null
    echo "desktop-probe: building $image" >&2
    native_image_build "$image" -f "$NATIVE_DIR/docker/Dockerfile.desktop" --build-arg "BASE=$base" \
      --build-arg "HOST_UID=$(id -u)" \
      "$NATIVE_DIR/docker"
  fi
  # Prints the image, pulled or built first, and runs nothing (.github/workflows/native-images.yml).
  if [ "${1:-}" = --print-image ]; then echo "$image"; exit 0; fi
  NATIVE_IMAGE="$image" exec "$NATIVE_DIR/scripts/in-image.sh" bash scripts/desktop-probe.sh --inner
fi

nice -n 10 cargo build --locked -q -p rig-window-hide
RIG=/cache/target/debug/rig-window-hide
export VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json
export XDG_RUNTIME_DIR="/tmp/desktop-probe-$$"
mkdir -p -m 700 "$XDG_RUNTIME_DIR"
LOGS="$XDG_RUNTIME_DIR/logs"
mkdir -p "$LOGS"
pids=()
cleanup() { for pid in "${pids[@]}"; do kill "$pid" 2>/dev/null || true; done; }
trap cleanup EXIT

wait_for() { # what, then a test command: polls it for up to 10 s
  local what="$1"; shift
  for _ in $(seq 1 200); do "$@" && return 0; sleep 0.05; done
  echo "desktop-probe: $what never came up" >&2
  return 1
}

status=0

echo "=== X11 (Xvfb)"
Xvfb :98 -screen 0 1280x720x24 -nolisten tcp >"$LOGS/xvfb.log" 2>&1 & pids+=($!)
wait_for Xvfb test -S /tmp/.X11-unix/X98
env -u WAYLAND_DISPLAY DISPLAY=:98 timeout 60 "$RIG" | tee /dev/stderr | grep -q "WINDOW_HIDE result=pass" || status=1
echo "=== idle time: X11 screensaver extension"
env -u WAYLAND_DISPLAY DISPLAY=:98 SEMAPHORE_IDLE_PROBE=x11 nice -n 10 \
  cargo test --locked -q -p semaphore-platform-desktop --test idle_linux x11 || status=1

if command -v weston >/dev/null; then
  echo "=== Wayland (weston, headless)"
  weston --backend=headless --renderer=pixman --fake-seat --socket=wayland-probe --idle-time=0 \
    >"$LOGS/weston.log" 2>&1 & pids+=($!)
  wait_for weston test -S "$XDG_RUNTIME_DIR/wayland-probe"
  if ! env -u DISPLAY WAYLAND_DISPLAY=wayland-probe timeout 60 "$RIG" | tee /dev/stderr | grep -q "WINDOW_HIDE result=pass"; then
    status=1
    echo "--- weston log"; tail -20 "$LOGS/weston.log"
  fi
else
  echo "desktop-probe: no weston in this image" >&2
  status=1
fi

# Weston can't ask a client to close; sway's `kill` sends the xdg_toplevel close that Hyprland's
# `killactive` or a title bar's close button does. Its own runtime dir, so its sockets are the only
# ones there.
if command -v sway >/dev/null; then
  echo "=== Wayland (sway, headless): the compositor's close request"
  SWAY_RUNTIME="$XDG_RUNTIME_DIR/sway"
  mkdir -p -m 700 "$SWAY_RUNTIME"
  : >"$SWAY_RUNTIME/config"
  env -u DISPLAY -u WAYLAND_DISPLAY XDG_RUNTIME_DIR="$SWAY_RUNTIME" WLR_BACKENDS=headless \
    WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1 sway -c "$SWAY_RUNTIME/config" \
    >"$LOGS/sway.log" 2>&1 & pids+=($!)
  sway_up() { compgen -G "$SWAY_RUNTIME/sway-ipc.*.sock" >/dev/null && compgen -G "$SWAY_RUNTIME/wayland-[0-9]" >/dev/null; }
  if wait_for sway sway_up; then
    sock="$(compgen -G "$SWAY_RUNTIME/sway-ipc.*.sock" | head -1)"
    display="$(basename "$(compgen -G "$SWAY_RUNTIME/wayland-[0-9]" | head -1)")"
    echo "=== idle time: ext-idle-notify on sway"
    env -u DISPLAY XDG_RUNTIME_DIR="$SWAY_RUNTIME" WAYLAND_DISPLAY="$display" \
      SEMAPHORE_IDLE_PROBE=wayland nice -n 10 \
      cargo test --locked -q -p semaphore-platform-desktop --test idle_linux wayland || status=1
    close_cmd="swaymsg -s '$sock' '[app_id=\"^app\\.semaphorechat\\.rig-window-hide$\"] kill'"
    for on_close in hide quit; do
      if ! env -u DISPLAY XDG_RUNTIME_DIR="$SWAY_RUNTIME" WAYLAND_DISPLAY="$display" \
        RIG_CLOSE_CMD="$close_cmd" timeout 60 "$RIG" close-request "$on_close" \
        | tee /dev/stderr | grep -q "CLOSE_REQUEST result=pass"; then
        status=1
        echo "--- sway log"; tail -20 "$LOGS/sway.log"
      fi
    done
  else
    status=1
    echo "--- sway log"; tail -20 "$LOGS/sway.log"
  fi
else
  echo "desktop-probe: no sway in this image" >&2
  status=1
fi
echo "=== tray and notifications on private session buses"
SEMAPHORE_REQUIRE_DBUS=1 nice -n 10 cargo test --locked -q -p semaphore-platform-desktop \
  --test tray_linux --test notify_linux || status=1
SEMAPHORE_REQUIRE_DBUS=1 nice -n 10 cargo test --locked -q -p semaphore-platform-desktop \
  --test idle_linux gnome || status=1

echo "=== a live-region announcement reaches the accessibility bus"
nice -n 10 cargo build --locked -q -p rig-announce || status=1
announce_dir="$XDG_RUNTIME_DIR/announce"
mkdir -p "$announce_dir"
export DBUS_SESSION_BUS_ADDRESS="unix:path=$XDG_RUNTIME_DIR/announce-bus"
bus_pid="$(dbus-daemon --session --address="$DBUS_SESSION_BUS_ADDRESS" --fork --print-pid=1 | tr -d '\n')"
[ -n "$bus_pid" ] && pids+=("$bus_pid")
if ! gdbus call --session --dest org.a11y.Bus --object-path /org/a11y/bus \
    --method org.a11y.Bus.GetAddress >"$announce_dir/address" 2>"$announce_dir/address.err"; then
  echo "desktop-probe: the AT-SPI bus did not start" >&2
  cat "$announce_dir/address.err" >&2
  status=1
else
  at_spi_address="$(sed -n "s/^('\(.*\)',)\$/\1/p" "$announce_dir/address")"
  if [ -z "$at_spi_address" ]; then
    echo "desktop-probe: GetAddress said $(cat "$announce_dir/address")" >&2
    status=1
  else
    monitor="$announce_dir/announcements.log"
    timeout 120 dbus-monitor --address "$at_spi_address" \
      "type='signal',interface='org.a11y.atspi.Event.Object',member='Announcement'" \
      >"$monitor" 2>&1 & monitor_pid=$!
    pids+=("$monitor_pid")
    coproc RIG {
      env -u WAYLAND_DISPLAY DISPLAY=:98 timeout 60 \
        /cache/target/debug/rig-announce 2>&1 | tee "$announce_dir/rig.log"
    }
    ready=1
    while IFS= read -r line <&"${RIG[0]}"; do
      [ "$line" = READY ] && { ready=0; break; }
    done
    if [ "$ready" -ne 0 ]; then
      echo "desktop-probe: rig-announce never said READY" >&2
      cat "$announce_dir/rig.log" >&2
      status=1
    else
      gdbus call --session --dest org.a11y.Bus --object-path /org/a11y/bus \
        --method org.freedesktop.DBus.Properties.Set org.a11y.Status IsEnabled "<true>" \
        >/dev/null || status=1
      while IFS= read -r line <&"${RIG[0]}"; do :; done
      rig_status=0
      wait "$RIG_PID" || rig_status=$?
      cat "$announce_dir/rig.log"
      [ "$rig_status" -eq 0 ] || status=1
    fi
    # Its own shell without `pipefail`: grep stops at the first match and closes tail's pipe,
    # which makes tail exit 141, and the pipeline's status is what this waits on.
    if ! (set +o pipefail; timeout 10 tail -n +1 -f "$monitor" | grep -q -m1 "member=Announcement"); then
      echo "desktop-probe: no Announcement reached the accessibility bus" >&2
      status=1
    fi
    kill "$monitor_pid" 2>/dev/null || true
    if ! python3 - "$monitor" <<'PY'
import sys

text = open(sys.argv[1], errors="replace").read()
blocks = [b for b in text.split("signal time=")[1:] if "member=Announcement" in b]
problems = []
if len(blocks) != 1:
    problems.append(f"{len(blocks)} announcements, want 1")
else:
    block = blocks[0]
    if "Alice: hello from Alice" not in block:
        problems.append("the announcement does not read 'Alice: hello from Alice'")
    if "int32 1" not in block:
        problems.append("the announcement is not polite (detail1 is not 1)")
if "my own message" in text:
    problems.append("the reader's own message was announced")
if problems:
    print("desktop-probe: " + "; ".join(problems), file=sys.stderr)
    print(text, file=sys.stderr)
    sys.exit(1)
print('announcement: polite "Alice: hello from Alice", once; nothing for the reader\'s own')
PY
    then
      status=1
    fi
  fi
fi
exit $status
