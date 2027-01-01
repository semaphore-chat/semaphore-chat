#!/usr/bin/env bash
# Proves the guards can fail: a check that has never rejected anything proves nothing.
# Run inside the image from native/. Builds throwaway workspaces under a temp directory.
#
#   native/scripts/in-image.sh scripts/test-policy.sh
set -uo pipefail

NATIVE_DIR="$(pwd)"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
failures=0

# expect <description> <grep pattern> <fail|pass> <command...>
expect() {
  local description="$1" pattern="$2" want="$3"; shift 3
  local output rc=0
  output="$("$@" 2>&1)" || rc=$?
  local ok=true
  if [ "$want" = fail ] && [ "$rc" = 0 ]; then ok=false; fi
  if [ "$want" = pass ] && [ "$rc" != 0 ]; then ok=false; fi
  if ! grep -qE -- "$pattern" <<<"$output"; then ok=false; fi
  if [ "$ok" = true ]; then
    echo "ok   $description (exit $rc)"
    grep -E -- "$pattern" <<<"$output" | head -2 | cut -c1-130 | sed 's/^/       /'
  else
    echo "FAIL $description (exit $rc, wanted $want, pattern '$pattern')"
    echo "$output" | tail -15 | cut -c1-160 | sed 's/^/       /'
    failures=$((failures + 1))
  fi
}

# --- cargo-deny: an AGPL crate of ours is allowed, a GPL dependency is rejected.
fixture="$TMP/deny"
mkdir -p "$fixture/app/src" "$fixture/gpl-dep/src"
printf '[workspace]\nresolver = "3"\nmembers = ["app", "gpl-dep"]\n' >"$fixture/Cargo.toml"
cat >"$fixture/app/Cargo.toml" <<'EOF'
[package]
name = "semaphore-app"
version = "0.0.0"
edition = "2024"
license = "AGPL-3.0-only"
publish = false
[dependencies]
gpl-dep = { path = "../gpl-dep" }
EOF
cat >"$fixture/gpl-dep/Cargo.toml" <<'EOF'
[package]
name = "gpl-dep"
version = "0.0.0"
edition = "2024"
license = "GPL-3.0-only"
publish = false
EOF
touch "$fixture/app/src/lib.rs" "$fixture/gpl-dep/src/lib.rs"
deny_output="$TMP/deny.out"
( cd "$fixture" && cargo generate-lockfile -q && \
  cargo deny --config "$NATIVE_DIR/deny.toml" check licenses ) >"$deny_output" 2>&1
deny_rc=$?
expect "cargo-deny rejects a GPL dependency" 'gpl-dep = GPL-3.0-only|GPL-3.0-only' fail \
  sh -c "cat '$deny_output'; exit $deny_rc"
if grep -qE 'semaphore-app = AGPL' "$deny_output"; then
  echo "FAIL cargo-deny rejected our own AGPL crate"
  failures=$((failures + 1))
else
  echo "ok   cargo-deny accepts our own AGPL crate in the same run"
fi

expect "cargo-deny accepts the real workspace's licenses" 'licenses ok' pass \
  cargo deny check licenses

# --- Boundary: core plus one bad dependency must fail.
boundary_fixture() { # <name> <dependency line> [<path crate name>]
  local dir="$TMP/$1"
  mkdir -p "$dir/crates"
  cp -r "$NATIVE_DIR/crates/semaphore-core" "$dir/crates/semaphore-core"
  # Core's API speaks wire types and holds the theme rules, so the fixture needs those crates
  # too, and semaphore-e2ee for the key storage.
  # They're checked as well, which doesn't change what these cases prove: the bad dependency is
  # added to core.
  cp -r "$NATIVE_DIR/crates/semaphore-wire" "$dir/crates/semaphore-wire"
  cp -r "$NATIVE_DIR/crates/semaphore-design" "$dir/crates/semaphore-design"
  cp -r "$NATIVE_DIR/crates/semaphore-e2ee" "$dir/crates/semaphore-e2ee"
  cat >"$dir/Cargo.toml" <<'EOF'
[workspace]
resolver = "3"
members = ["crates/*"]
[workspace.package]
version = "0.0.0"
edition = "2024"
license = "AGPL-3.0-only"
publish = false
[workspace.dependencies]
semaphore-wire = { path = "crates/semaphore-wire" }
semaphore-design = { path = "crates/semaphore-design" }
async-trait = "0.1"
serde = { version = "1", features = ["derive"] }
serde_json = "1"
thiserror = "2"
# For semaphore-e2ee's own manifest.
proptest = "1.12"
EOF
  echo "$2" >>"$dir/crates/semaphore-core/Cargo.toml"
  if [ -n "${3:-}" ]; then
    mkdir -p "$dir/crates/$3/src"
    printf '[package]\nname = "%s"\nversion = "0.0.0"\nedition = "2024"\n' "$3" >"$dir/crates/$3/Cargo.toml"
    touch "$dir/crates/$3/src/lib.rs"
  fi
  echo "$dir/Cargo.toml"
}

expect "boundary rejects a C build (ring)" 'ring: C build dependency' fail \
  python3 scripts/check-core-boundary.py --manifest-path "$(boundary_fixture ring 'ring = "0.17"')"
expect "boundary rejects a UI crate" 'gpui-fake: UI crate' fail \
  python3 scripts/check-core-boundary.py --manifest-path \
  "$(boundary_fixture ui 'gpui-fake = { path = "../gpui-fake" }' gpui-fake)"
expect "boundary rejects a desktop-only crate" 'livekit-fake: desktop-only crate' fail \
  python3 scripts/check-core-boundary.py --manifest-path \
  "$(boundary_fixture media 'livekit-fake = { path = "../livekit-fake" }' livekit-fake)"
expect "boundary accepts the real core" 'boundary ok' pass \
  python3 scripts/check-core-boundary.py

# --- libwebrtc prebuilt: checked against its pinned sha256 (third_party/patches/webrtc-sys-build.patch).
# Tested from a copy, so vendor/ gets no Cargo.lock change or target directory.
cp -r "$NATIVE_DIR/third_party/vendor/webrtc-sys-build" "$TMP/wsb"
expect "webrtc prebuilt pins: a corrupted download is refused" 'test result: ok' pass \
  env CARGO_TARGET_DIR="$TMP/wsb-target" cargo test -q --manifest-path "$TMP/wsb/Cargo.toml" --lib pin_tests
cp -r "$TMP/wsb" "$TMP/wsb-unchecked"
python3 - "$TMP/wsb-unchecked/src/lib.rs" <<'PY'
import sys
path = sys.argv[1]
text = open(path).read()
text = text.replace("    if actual != expected {", "    if false && actual != expected {", 1)
open(path, "w").write(text)
PY
expect "webrtc prebuilt pins: the tests catch a check that accepts anything" 'test result: FAILED' fail \
  env CARGO_TARGET_DIR="$TMP/wsb-target" cargo test -q --manifest-path "$TMP/wsb-unchecked/Cargo.toml" --lib pin_tests

# --- zbus and zvariant: the guard of the patched copies and fixed versions must reject a lock that
# lost one.
zbus_lock() { # <file> <crate> <version> [source]
  printf '[[package]]\nname = "%s"\nversion = "%s"\n%b' "$2" "$3" "${4:+source = \"$4\"\n}" >"$TMP/$1.lock"
  echo "$TMP/$1.lock"
}
for old in 'zbus 4.4.0 0724' 'zbus 5.19.0 0724' 'zbus 6.8.0 0724' 'zvariant 4.2.0 0741' 'zvariant 5.15.1 0741'; do
  read -r crate version advisory <<<"$old"
  expect "zbus guard rejects $crate $version from crates.io" "lacks the RUSTSEC-2026-$advisory fix" fail \
    scripts/check-zbus-patched.sh "$(zbus_lock old "$crate" "$version" registry+x)"
done
for fixed in 'zbus 5.19.1' 'zbus 6.9.0' 'zvariant 5.15.2' 'zvariant 6.0.0'; do
  read -r crate version <<<"$fixed"
  expect "zbus guard accepts $crate $version from crates.io" 'has its fix' pass \
    scripts/check-zbus-patched.sh "$(zbus_lock fixed "$crate" "$version" registry+x)"
done
for copy in 'zbus 4.4.0' 'zvariant 4.2.0'; do
  read -r crate version <<<"$copy"
  expect "zbus guard rejects a $crate copy nothing uses" 'delete the copy' fail \
    scripts/check-zbus-patched.sh <(printf '[[patch.unused]]\nname = "%s"\nversion = "%s"\n' "$crate" "$version")
done
expect "zbus guard accepts the real lock" 'has its fix' pass scripts/check-zbus-patched.sh

# --- Results: the validator must reject a result the schema forbids.
if [ -n "${RESULT_SCHEMA:-}" ]; then
  echo '{"schema_version": 1, "client": "native"}' >"$TMP/bad.json"
  expect "validator rejects an incomplete result" 'INVALID' fail \
    python3 scripts/validate-result.py "$TMP/bad.json"
else
  echo "FAIL RESULT_SCHEMA is not set, so the validator was not tested"
  failures=$((failures + 1))
fi

echo "policy failures: $failures"
[ "$failures" = 0 ]
