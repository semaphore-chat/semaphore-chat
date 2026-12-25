#!/usr/bin/env bash
# Tests ci-apps.sh with sample path lists, then against the Cargo.toml files: every workspace crate
# that an app's CI builds depend on must count for that app. No image, no network.
#
#   native/scripts/test-ci-apps.sh
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
fail=0
check() { # <desktop> <android> <paths...>
  local want="desktop=$1 android=$2" got
  shift 2
  got="$(printf '%s\n' "$@" | "$here/ci-apps.sh" | tr '\n' ' ')"
  [ "$got" = "$want " ] || { echo "FAIL $*: want $want, got $got" >&2; fail=1; }
}
check true false native/crates/semaphore-ui/src/lib.rs
check true false native/crates/semaphore-media-livekit/src/engine/mod.rs
check true false native/rigs/slice/src/main.rs native/scripts/package-windows.sh
check false true native/crates/semaphore-ffi/src/lib.rs
check false true native/android/app/build.gradle.kts native/scripts/android.sh
check false true native/docker/Dockerfile.android-emulator
check true true native/crates/semaphore-ui/src/lib.rs native/android/app/build.gradle.kts
check true true native/crates/semaphore-core/src/lib.rs
check true true native/Cargo.lock
check true true native/third_party/vendor/webrtc-sys/build.rs
check true true native/scripts/in-image.sh
check true true design/tokens.json
check true true .github/workflows/native.yml
check true true native/crates/semaphore-app/assets/sounds/pluck.wav
check true true a/path/nobody/listed
check true true ''

python3 - "$here" <<'PY' || fail=1
import glob, os, re, subprocess, sys, tomllib

here = sys.argv[1]
native = os.path.dirname(here)

# What each app's CI jobs build by name.
ROOTS = {
    "desktop": {"semaphore-app", "semaphore-media-livekit", "semaphore-player",
                "semaphore-platform-desktop", "rig-surface-smoke", "rig-sysaudio"},
    "android": {"semaphore-mobile", "semaphore-ffi", "semaphore-fake-server"},
}

manifests = {}
for path in glob.glob(native + "/crates/*/Cargo.toml") + glob.glob(native + "/rigs/*/Cargo.toml"):
    with open(path, "rb") as handle:
        data = tomllib.load(handle)
    manifests[data["package"]["name"]] = (os.path.relpath(os.path.dirname(path), native), data)


def dependencies(data, dev):
    kinds = ["dependencies", "build-dependencies"] + (["dev-dependencies"] if dev else [])
    for table in [data, *data.get("target", {}).values()]:
        for kind in kinds:
            for key, spec in table.get(kind, {}).items():
                yield spec.get("package", key) if isinstance(spec, dict) else key


failed = False
for app, roots in ROOTS.items():
    missing = roots - set(manifests)
    if missing:
        sys.exit(f"FAIL no such crate: {sorted(missing)}")
    # A root's dev-dependencies are built too (its tests); those of what it depends on are not.
    todo = [(name, True) for name in roots]
    closure = set()
    while todo:
        name, dev = todo.pop()
        closure.add(name)
        todo += [(d, False) for d in dependencies(manifests[name][1], dev)
                 if d in manifests and d not in closure]
    for name in sorted(closure):
        path = f"native/{manifests[name][0]}/src/lib.rs"
        out = subprocess.run([here + "/ci-apps.sh"], input=path + "\n", text=True,
                             capture_output=True, check=True).stdout.split()
        if f"{app}=true" not in out:
            print(f"FAIL the {app} builds depend on {name}, but ci-apps.sh says a change in "
                  f"{manifests[name][0]} can't affect {app}")
            failed = True

# The roots above are all the scripts and the Windows job ask cargo for by name.
for app, files in {"desktop": ["windows-tests.sh", "../../.github/workflows/native.yml:windows-link"],
                   "android": ["android.sh", "android-device-test.sh"]}.items():
    for entry in files:
        file, _, job = entry.partition(":")
        with open(os.path.join(here, file), encoding="utf-8") as handle:
            text = handle.read()
        if job:
            text = re.split(r"\n  [a-z-]+:\n", text.split(f"\n  {job}:\n", 1)[1])[0]
        named = set(re.findall(r"(?:-p|--package) ((?:semaphore|rig)-[a-z-]+)", text))
        if named - ROOTS[app]:
            print(f"FAIL {file} builds {sorted(named - ROOTS[app])} for {app}: add it to ROOTS")
            failed = True
sys.exit(1 if failed else 0)
PY

[ "$fail" = 0 ] && echo "test-ci-apps: ok"
exit "$fail"
