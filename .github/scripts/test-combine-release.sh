#!/usr/bin/env bash
# Tests the combined vX.Y.Z release plumbing with fixture files, no network and no secret:
# native/scripts/assemble-release.py with a v tag, .github/scripts/combine-release.py (the asset
# set, the renames, the one SHA256SUMS, and what it refuses), .github/scripts/release-notes.sh
# (CHANGELOG section or change list, downloads, native section) and native/scripts/update-feed.sh
# (against a stub gh: the feed never moves backwards, and is retitled).
#
#   .github/scripts/test-combine-release.sh
#
# Needs bash, python3, jq, git and coreutils. Writes only under a temporary directory. release.yml
# runs it in its prepare job.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT"
V=0.12.0
REPO=semaphore-chat/semaphore-chat
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
passed=0
ok() { passed=$((passed + 1)); echo "ok   $*"; }
fail() { echo "FAIL $*" >&2; exit 1; }
refuses() {
  local what="$1"; shift
  if "$@" >"$work/refused.log" 2>&1; then
    cat "$work/refused.log" >&2
    fail "$what was accepted"
  fi
  ok "$what is refused: $(tail -1 "$work/refused.log")"
}
random() { head -c "$((2048 + RANDOM))" /dev/urandom >"$1"; }

echo "== fixtures ($V)"
electron="$work/electron"
mkdir -p "$electron/a" "$electron/b"
for name in "Semaphore-Chat-Setup-$V.exe" "Semaphore-Chat-Setup-$V.exe.blockmap" \
            "Semaphore-Chat-$V.AppImage" "semaphore-chat_${V}_amd64.deb"; do
  random "$electron/a/$name"
done
random "$electron/b/semaphore-chat-$V.x86_64.rpm"
printf 'version: %s\nfiles:\n  - url: Semaphore-Chat-Setup-%s.exe\n' "$V" "$V" >"$electron/a/latest.yml"
printf 'version: %s\nfiles:\n  - url: Semaphore-Chat-%s.AppImage\n' "$V" "$V" >"$electron/b/latest-linux.yml"

packages="$work/packages"
mkdir -p "$packages"
for name in "Semaphore-Chat-Native-$V-x86_64.AppImage" "semaphore-chat-native_${V}_amd64.deb" \
            "semaphore-chat-native-$V-1.x86_64.rpm" "semaphore-chat-native-$V-windows-x86_64.zip" \
            "Semaphore-Chat-Native-Setup-$V-x64.exe" "semaphore-chat-native-$V-android-arm64.apk"; do
  random "$packages/$name"
done

echo "== assemble-release.py with a v tag"
native="$work/native"
mkdir -p "$native"
python3 native/scripts/assemble-release.py --version "$V" --tag "v$V" --repo "$REPO" \
  --out "$native/release" "$packages"/* >/dev/null
[ "$(jq -r .notes_url "$native/release/latest.json")" = "https://github.com/$REPO/releases/tag/v$V" ] \
  || fail "notes_url isn't the v tag's page"
jq -r '.artifacts[].url' "$native/release/latest.json" | grep -qv "/releases/download/v$V/" \
  && fail "an artifact URL isn't under the v tag"
ok "a v$V tag is accepted and every URL points at it"
refuses "a v tag of another version" python3 native/scripts/assemble-release.py --version "$V" \
  --tag v0.12.1 --repo "$REPO" --out "$work/x1" "$packages"/*
python3 native/scripts/assemble-release.py --version "$V" --tag "native-v$V" --repo "$REPO" \
  --out "$work/x2" "$packages"/* >/dev/null
ok "a native-v tag is still accepted"
echo "## Native clients (preview)" >"$native/notes.md"

echo "== combine-release.py"
combine() { python3 .github/scripts/combine-release.py --version "$V" "$@"; }
out="$work/out1"
combine --electron "$electron" --native "$native" --out "$out" >/dev/null
expected="$(printf '%s\n' "Semaphore-Chat-Setup-$V.exe" "Semaphore-Chat-Setup-$V.exe.blockmap" \
  latest.yml "Semaphore-Chat-$V.AppImage" "semaphore-chat_${V}_amd64.deb" \
  "semaphore-chat-$V.x86_64.rpm" latest-linux.yml "Semaphore-Chat-Native-$V-x86_64.AppImage" \
  "semaphore-chat-native_${V}_amd64.deb" "semaphore-chat-native-$V-1.x86_64.rpm" \
  "semaphore-chat-native-$V-windows-x86_64.zip" "Semaphore-Chat-Native-Setup-$V-x64.exe" \
  "semaphore-chat-native-$V-android-arm64.apk" native-latest.json SHA256SUMS | sort)"
[ "$(ls "$out" | sort)" = "$expected" ] || { diff <(echo "$expected") <(ls "$out" | sort); fail "the asset set"; }
ok "15 assets: Electron's 7, native's 6, native-latest.json, SHA256SUMS"
[ ! -e "$out/latest.json" ] || fail "a bare latest.json next to latest.yml"
cmp -s "$out/latest.yml" "$electron/a/latest.yml" && cmp -s "$out/latest-linux.yml" "$electron/b/latest-linux.yml" \
  || fail "Electron's update manifests were changed"
cmp -s "$out/native-latest.json" "$native/release/latest.json" || fail "native-latest.json isn't the signed bytes"
ok "Electron's manifests untouched; native's renamed byte for byte"
[ "$(wc -l <"$out/SHA256SUMS")" -eq 14 ] || fail "SHA256SUMS should list 14 files"
( cd "$out" && sha256sum --quiet -c SHA256SUMS ) || fail "SHA256SUMS doesn't match"
grep -q "  latest.yml$" "$out/SHA256SUMS" || fail "SHA256SUMS leaves out Electron"
ok "one SHA256SUMS over every asset, Electron's included"
ls "$out" | grep -v -i native | grep -q -i native && fail "unreachable"
for name in $(ls "$out" | grep -i native); do
  case "$name" in latest*.yml) fail "$name would be read by electron-updater" ;; esac
done
ok "no native asset matches latest*.yml, which electron-updater reads"

cp -r "$native" "$work/signed"
echo "c2lnbmF0dXJl" >"$work/signed/release/latest.json.sig"
combine --electron "$electron" --native "$work/signed" --require-signature --out "$work/out2" >/dev/null
[ -f "$work/out2/native-latest.json.sig" ] || fail "no native-latest.json.sig"
ok "a signed release carries native-latest.json.sig"
refuses "a publishing run without the signature" combine --electron "$electron" --native "$native" \
  --require-signature --out "$work/out3"
combine --electron "$electron" --out "$work/out4" >/dev/null
[ "$(ls "$work/out4" | wc -l)" -eq 8 ] || fail "Electron only should be 7 files and SHA256SUMS"
ok "include_native=false: Electron's 7 files and SHA256SUMS"

mv "$electron/b/latest-linux.yml" "$work/held"
refuses "a missing Electron file" combine --electron "$electron" --native "$native" --out "$work/r1"
mv "$work/held" "$electron/b/latest-linux.yml"
sed 's/^version: .*/version: 0.11.0/' "$electron/a/latest.yml" >"$work/held" && cp "$electron/a/latest.yml" "$work/good.yml"
cp "$work/held" "$electron/a/latest.yml"
refuses "an Electron manifest of another version" combine --electron "$electron" --out "$work/r2"
cp "$work/good.yml" "$electron/a/latest.yml"
cp "$electron/a/latest.yml" "$native/release/latest.yml"
refuses "an Electron-named file among the native ones" combine --electron "$electron" --native "$native" --out "$work/r3"
rm "$native/release/latest.yml"
random "$electron/a/semaphore-chat-native-extra.zip"
refuses "an extra file among the Electron ones" combine --electron "$electron" --out "$work/r4"
rm "$electron/a/semaphore-chat-native-extra.zip"
cp "$native/release/semaphore-chat-native_${V}_amd64.deb" "$work/held"
random "$native/release/semaphore-chat-native_${V}_amd64.deb"
refuses "a native package that doesn't match its SHA256SUMS" combine --electron "$electron" --native "$native" --out "$work/r5"
cp "$work/held" "$native/release/semaphore-chat-native_${V}_amd64.deb"
refuses "a version with a 'v'" combine --version "v$V" --electron "$electron" --out "$work/r6"
mkdir -p "$work/r7" && touch "$work/r7/stale"
refuses "an output folder that isn't empty" combine --electron "$electron" --out "$work/r7"

echo "== release notes"
native/scripts/release-notes.sh --section "$V" HEAD "$REPO" >"$work/native.md"
grep -q '^## Native clients (preview)$' "$work/native.md" || fail "no native section heading"
grep -q "semaphore-chat-native-$V-android-arm64.apk" "$work/native.md" || fail "the section doesn't list the APK"
grep -q 'title filter `^Semaphore Chat`' "$work/native.md" || fail "the section's Obtainium filter"
grep -q 'native-latest.json' "$work/native.md" || fail "the section doesn't name native-latest.json"
grep -q '^## Changes' "$work/native.md" && fail "the section shouldn't carry a change list"
ok "native section: downloads, Obtainium, the feed, no change list"
native/scripts/release-notes.sh "$V" HEAD "$REPO" >"$work/native-only.md"
grep -q '^## .*native/' "$work/native-only.md" || fail "a native-only body has no change list"
ok "a native-only body keeps its change list"

printf '## What'"'"'s changed\n\n- fixture change (abc1234)\n' >"$work/changes.md"
.github/scripts/release-notes.sh "$V" "$REPO" "$work/changes.md" "$work/native.md" >"$work/notes.md"
grep -q 'fixture change' "$work/notes.md" || fail "the change list is missing"
grep -q "^| Windows 10/11 x64 | \`Semaphore-Chat-Setup-$V.exe\` |$" "$work/notes.md" || fail "no Electron download"
grep -q "ghcr.io/semaphore-chat/semaphore-chat-backend" "$work/notes.md" || fail "no server images"
grep -q "oci://ghcr.io/semaphore-chat/semaphore-chat/charts/semaphore-chat" "$work/notes.md" || fail "no Helm chart"
grep -q '^## Native clients (preview)$' "$work/notes.md" || fail "no native section"
ok "combined body: changes, Electron, server, native"
.github/scripts/release-notes.sh "$V" "$REPO" "$work/changes.md" >"$work/notes-electron.md"
grep -q 'Native clients' "$work/notes-electron.md" && fail "an Electron-only body names native"
ok "an Electron-only body has no native section"
.github/scripts/release-notes.sh 0.11.0 "$REPO" "$work/changes.md" "$work/native.md" >"$work/notes-cl.md"
grep -q 'fixture change' "$work/notes-cl.md" && fail "the CHANGELOG section should win over the change list"
grep -q '^### ' "$work/notes-cl.md" || fail "the CHANGELOG section is missing"
grep -q '^## \[0.11.0\]' "$work/notes-cl.md" && fail "the CHANGELOG heading should be left out"
grep -q '^## \[0.10.0\]' "$work/notes-cl.md" && fail "the next CHANGELOG section leaked in"
ok "a CHANGELOG.md section for the version replaces the change list"

echo "== update-feed.sh (stub gh)"
stub="$work/bin"
mkdir -p "$stub"
cat >"$stub/gh" <<'EOF'
#!/usr/bin/env bash
# A stub gh: logs every call; the feed's current latest.json is $FEED_CURRENT (or none).
echo "gh $*" >>"$GH_LOG"
case "$1 $2" in
  "release view") [ -n "${FEED_EXISTS:-}" ] ;;
  "release download")
    [ -n "${FEED_CURRENT:-}" ] || exit 1
    dir="${@: -1}"; printf '{"version": "%s"}\n' "$FEED_CURRENT" >"$dir/latest.json" ;;
  *) exit 0 ;;
esac
EOF
chmod +x "$stub/gh"
manifest="$work/signed/release/latest.json" signature="$work/signed/release/latest.json.sig"
feed() { PATH="$stub:$PATH" GH_REPO="$REPO" GH_LOG="$work/gh.log" GITHUB_STEP_SUMMARY= \
  native/scripts/update-feed.sh "$manifest" "$signature" deadbeef >/dev/null; }
: >"$work/gh.log"; FEED_EXISTS=1 FEED_CURRENT=0.1.1 feed
grep -q '^gh release upload native-preview-feed .*/latest.json .*/latest.json.sig --clobber$' "$work/gh.log" \
  || fail "0.1.1 -> $V didn't upload latest.json and latest.json.sig"
grep -q '^gh release edit native-preview-feed --title Native update feed' "$work/gh.log" \
  || fail "the feed isn't retitled"
ok "the feed moves 0.1.1 -> $V (sort -V orders 0.12.0 after 0.1.1) and is retitled"
: >"$work/gh.log"; FEED_EXISTS=1 FEED_CURRENT=0.13.0 feed
grep -q "release upload" "$work/gh.log" && { cat "$work/gh.log" >&2; fail "a newer feed was replaced by an older release"; }
ok "a newer feed (0.13.0) is left alone"
: >"$work/gh.log"; FEED_EXISTS= FEED_CURRENT= feed
grep -q '^gh release create native-preview-feed --target deadbeef --prerelease --latest=false --title Native update feed' "$work/gh.log" \
  || fail "a missing feed isn't created"
ok "a missing feed release is created as a pre-release"

echo
echo "test-combine-release: $passed checks passed"
