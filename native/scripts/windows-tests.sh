#!/usr/bin/env bash
# The Windows job's extra binaries (.github/workflows/native.yml), built once.
#
#   native/scripts/windows-tests.sh build [--sysaudio]
#   native/scripts/windows-tests.sh run <package> [<test target>] [-- <harness args>...]
#
# Every `cargo ... -p <one package>` resolves its own feature set, so building the smoke tests, the
# player's tests and the rigs one by one rebuilt windows, gpui, tokio and libwebrtc each time.
# `build` compiles all of them for one package list: the test harnesses, then the rigs' exes and
# capture_probe. `run` starts the harnesses `build` made, as `cargo test` would (from the package's
# directory), and never calls cargo again; it fails when there is none to run, or when one fails.
#
# Cargo can't pick targets per package, so --lib also compiles semaphore-media-livekit's unit test
# harness. It is not run here: those tests run on Linux (verify.sh).
#
# WINDOWS_TESTS_PROFILE: the cargo profile, `release` by default.
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/.."
profile="${WINDOWS_TESTS_PROFILE:-release}"
# Where `build` records the harnesses it made.
list="${CARGO_TARGET_DIR:-target}/windows-tests.json"

case "${1:-}" in
  build)
    packages=(-p semaphore-media-livekit -p semaphore-player -p rig-surface-smoke)
    bins=(--bin rig-surface-smoke)
    if [ "${2:-}" = --sysaudio ]; then
      packages+=(-p rig-sysaudio)
      bins+=(--bin rig-sysaudio)
    elif [ -n "${2:-}" ]; then
      echo "windows-tests.sh: unknown option $2" >&2
      exit 1
    fi
    targets=(--lib --test openh264_smoke --test mediafoundation --test encoder_tap)
    # Every integration test the player has, so a new file is run without an edit here.
    for file in crates/semaphore-player/tests/*.rs; do
      targets+=(--test "$(basename "$file" .rs)")
    done
    mkdir -p "$(dirname "$list")"
    cargo test --locked --profile "$profile" --no-run --message-format=json-render-diagnostics \
      "${packages[@]}" "${targets[@]}" >"$list"
    cargo build --locked --profile "$profile" "${packages[@]}" "${bins[@]}" --example capture_probe
    ;;
  run)
    package="${2:?run needs a package}"
    shift 2
    target=""
    if [ $# -gt 0 ] && [ "$1" != -- ]; then target="$1"; shift; fi
    if [ "${1:-}" = -- ]; then shift; fi
    # tr: jq on Windows ends lines with CRLF.
    # The delimiters stay inside the filter: Git Bash rewrites an argument that starts with / to a
    # Windows path before a native jq sees it.
    exes="$(jq -r --arg package "$package" --arg target "$target" '
      select(.reason == "compiler-artifact" and .profile.test and .executable != null
        and (.package_id | contains("/" + $package + "#"))
        and ($target == "" or .target.name == $target)) | .executable' "$list" | tr -d '\r')"
    [ -n "$exes" ] || { echo "windows-tests.sh: build made no test harness for $package $target" >&2; exit 1; }
    export CARGO_MANIFEST_DIR="$PWD/crates/$package"
    cd "crates/$package"
    failed=0
    while IFS= read -r exe; do
      echo "=== $exe"
      # Not the loop's stdin: a test that reads it would swallow the list.
      "$exe" "$@" </dev/null || failed=1
    done <<<"$exes"
    exit "$failed"
    ;;
  *)
    echo "usage: windows-tests.sh build [--sysaudio] | run <package> [<test target>] [-- <args>...]" >&2
    exit 1
    ;;
esac
