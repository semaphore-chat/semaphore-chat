#!/usr/bin/env bash
# Tests the combined vX.Y.Z release plumbing with fixture files, no network and no secret:
# native/scripts/assemble-release.py with a v tag, .github/scripts/combine-release.py (the asset
# set, the renames, the one SHA256SUMS, and what it refuses), .github/scripts/release-notes.sh
# (CHANGELOG section or change list, native section, server) and native/scripts/update-feed.sh
# (against a stub gh: the feed never moves backwards, and is retitled).
#
#   .github/scripts/test-combine-release.sh
#
# Needs bash, python3, jq, git and coreutils. Writes only under a temporary directory. release.yml
# runs it in its prepare job.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT"
# A version no CHANGELOG.md section will ever have, so the "change list" path is the one tested.
V=99.0.0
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
  --tag v99.0.1 --repo "$REPO" --out "$work/x1" "$packages"/*
refuses "a native-v tag (the retired native-only path)" python3 native/scripts/assemble-release.py \
  --version "$V" --tag "native-v$V" --repo "$REPO" --out "$work/x2" "$packages"/*
echo "## Desktop and Android apps" >"$native/notes.md"

echo "== combine-release.py"
combine() { python3 .github/scripts/combine-release.py --version "$V" "$@"; }
good="$native/release"
# A refusal must be for the reason under test, not some other check.
refuses_for() {
  local why="$1" what="$2"; shift 2
  refuses "$what" "$@"
  grep -qF -- "$why" "$work/refused.log" || fail "$what was refused for another reason than '$why'"
}
# A fresh copy of the good native folder, to break in one way.
broken() { rm -rf "$work/broken"; cp -R "$good" "$work/broken"; }

out="$work/out1"
combine --native "$native" --out "$out" >/dev/null
expected="$(printf '%s\n' "Semaphore-Chat-Native-$V-x86_64.AppImage" \
  "semaphore-chat-native_${V}_amd64.deb" "semaphore-chat-native-$V-1.x86_64.rpm" \
  "semaphore-chat-native-$V-windows-x86_64.zip" "Semaphore-Chat-Native-Setup-$V-x64.exe" \
  "semaphore-chat-native-$V-android-arm64.apk" native-latest.json SHA256SUMS \
  Semaphore-Chat-Windows.exe Semaphore-Chat-Linux.AppImage Semaphore-Chat-Linux.deb \
  Semaphore-Chat-Linux.rpm Semaphore-Chat-Android.apk | sort)"
[ "$(ls "$out" | sort)" = "$expected" ] || { diff <(echo "$expected") <(ls "$out" | sort); fail "the asset set"; }
ok "13 assets: native's 6, native-latest.json, 5 stable copies, SHA256SUMS"
cmp -s "$out/native-latest.json" "$good/latest.json" || fail "native-latest.json isn't the signed bytes"
ok "native's manifest renamed byte for byte, no bare latest.json or notes.md"
[ "$(wc -l <"$out/SHA256SUMS")" -eq 12 ] || fail "SHA256SUMS should list 12 files"
( cd "$out" && sha256sum --quiet -c SHA256SUMS ) || fail "SHA256SUMS doesn't match"
ok "one SHA256SUMS over every asset"
while read -r copy versioned; do
  cmp -s "$out/$copy" "$out/$versioned" || fail "$copy isn't a copy of $versioned"
  grep -q "  $copy$" "$out/SHA256SUMS" || fail "SHA256SUMS leaves out $copy"
  [[ "$copy" =~ android-arm64\.apk$ ]] && fail "$copy matches Obtainium's APK filter"
done <<EOF
Semaphore-Chat-Windows.exe Semaphore-Chat-Native-Setup-$V-x64.exe
Semaphore-Chat-Linux.AppImage Semaphore-Chat-Native-$V-x86_64.AppImage
Semaphore-Chat-Linux.deb semaphore-chat-native_${V}_amd64.deb
Semaphore-Chat-Linux.rpm semaphore-chat-native-$V-1.x86_64.rpm
Semaphore-Chat-Android.apk semaphore-chat-native-$V-android-arm64.apk
EOF
jq -r '.artifacts[].url' "$out/native-latest.json" | grep -qE '/Semaphore-Chat-(Windows|Linux|Android)\.' \
  && fail "the signed manifest names a stable copy"
ok "the stable copies are the versioned native files, summed, and no updater names them"
for name in "$out"/*; do
  case "${name##*/}" in latest*.yml) fail "$name would be read by the old Electron app" ;; esac
done
ok "no asset matches latest*.yml, which the old Electron app reads"

cp -r "$native" "$work/signed"
echo "c2lnbmF0dXJl" >"$work/signed/release/latest.json.sig"
combine --native "$work/signed" --require-signature --out "$work/out2" >/dev/null
[ -f "$work/out2/native-latest.json.sig" ] || fail "no native-latest.json.sig"
ok "a signed release carries native-latest.json.sig"
refuses_for "latest.json.sig" "a publishing run without the signature" combine --native "$native" \
  --require-signature --out "$work/out3"

for manifest_name in latest.yml latest-linux.yml latest-mac.yml Latest.yml; do
  broken; echo "version: $V" >"$work/broken/$manifest_name"
  refuses_for "old Electron app" "a $manifest_name in the build" combine --native "$work/broken" --out "$work/r1"
done
broken; rm "$work/broken/semaphore-chat-native_${V}_amd64.deb"
refuses_for "missing ['semaphore-chat-native_${V}_amd64.deb']" "a missing package" combine --native "$work/broken" --out "$work/r2"
broken; random "$work/broken/Semaphore-Chat-Setup-$V.exe"
refuses_for "unexpected ['Semaphore-Chat-Setup-$V.exe']" "an extra file (an Electron installer)" combine --native "$work/broken" --out "$work/r3"
broken; mv "$work/broken/semaphore-chat-native_${V}_amd64.deb" "$work/broken/semaphore-chat-native_98.0.0_amd64.deb"
refuses_for "semaphore-chat-native_98.0.0_amd64.deb" "a package of another version" combine --native "$work/broken" --out "$work/r4"
broken; : >"$work/broken/latest.json"
refuses_for "latest.json is empty" "an empty file" combine --native "$work/broken" --out "$work/r5"
broken; random "$work/broken/semaphore-chat-native_${V}_amd64.deb"
refuses_for "doesn't match native SHA256SUMS" "a package that doesn't match its SHA256SUMS" combine --native "$work/broken" --out "$work/r6"
broken; sed -i '/\.deb$/d' "$work/broken/SHA256SUMS"
refuses_for "not the six packages" "a SHA256SUMS that leaves a package out" combine --native "$work/broken" --out "$work/r7"
broken; mkdir "$work/broken/nested"; cp "$good/latest.json" "$work/broken/nested/"
refuses_for "two files called latest.json" "two files of one name" combine --native "$work/broken" --out "$work/r8"
refuses_for "plain semantic version" "a version with a 'v'" python3 .github/scripts/combine-release.py \
  --version "v$V" --native "$native" --out "$work/r9"
refuses_for "plain semantic version" "a pre-release version" python3 .github/scripts/combine-release.py \
  --version "$V-rc.1" --native "$native" --out "$work/r10"
mkdir -p "$work/r11" && touch "$work/r11/stale"
refuses_for "is not empty" "an output folder that isn't empty" combine --native "$native" --out "$work/r11"

echo "== release notes"
native/scripts/release-notes.sh --section "$V" HEAD "$REPO" >"$work/native.md"
grep -q '^## Desktop and Android apps$' "$work/native.md" || fail "no native section heading"
grep -q "semaphore-chat-native-$V-android-arm64.apk" "$work/native.md" || fail "the section doesn't list the APK"
grep -q 'title filter `^Semaphore Chat`' "$work/native.md" || fail "the section's Obtainium filter"
grep -q 'native-latest.json' "$work/native.md" || fail "the section doesn't name native-latest.json"
grep -q '^## Changes' "$work/native.md" && fail "the section shouldn't carry a change list"
ok "native section: downloads, Obtainium, the feed, no change list"
refuses "a native-only notes body (retired)" native/scripts/release-notes.sh "$V" HEAD "$REPO"

printf '## What'"'"'s changed\n\n- fixture change (abc1234)\n' >"$work/changes.md"
.github/scripts/release-notes.sh "$V" "$REPO" "$work/changes.md" "$work/native.md" >"$work/notes.md"
grep -q 'fixture change' "$work/notes.md" || fail "the change list is missing"
grep -q "ghcr.io/semaphore-chat/semaphore-chat-backend" "$work/notes.md" || fail "no server images"
grep -q "oci://ghcr.io/semaphore-chat/semaphore-chat/charts/semaphore-chat" "$work/notes.md" || fail "no Helm chart"
grep -q '^## Desktop and Android apps$' "$work/notes.md" || fail "no native section"
ok "combined body: changes, server, native"
[ "$(grep -c 'Electron' "$work/notes.md")" -eq 1 ] || fail "Electron should be named in one line only"
grep -q '^The old Electron app is no longer built; 0.16.1 was its last version\.' "$work/notes.md" \
  || fail "no line for people still on the Electron app"
grep -qE 'Older desktop app|Semaphore-Chat-Setup-|latest(-linux)?\.yml' "$work/notes.md" \
  && fail "the body still offers Electron files"
ok "one line about the old Electron app, none of its files"
refuses "a body without the native section" .github/scripts/release-notes.sh "$V" "$REPO" "$work/changes.md"
.github/scripts/release-notes.sh 0.11.0 "$REPO" "$work/changes.md" "$work/native.md" >"$work/notes-cl.md"
grep -q 'fixture change' "$work/notes-cl.md" && fail "the CHANGELOG section should win over the change list"
grep -q '^### ' "$work/notes-cl.md" || fail "the CHANGELOG section is missing"
grep -q '^## \[0.11.0\]' "$work/notes-cl.md" && fail "the CHANGELOG heading should be left out"
grep -q '^## \[0.10.0\]' "$work/notes-cl.md" && fail "the next CHANGELOG section leaked in"
ok "a CHANGELOG.md section for the version replaces the change list"

echo "== update-feed.sh (stub gh, a folder per release)"
# The stub keeps the feed release as a folder ($FEED_DIR, absent = no release); an asset's id is
# its name. FAIL_ON names an upload basename to fail on (a dropped connection mid-upload).
stub="$work/bin"
mkdir -p "$stub"
cat >"$stub/gh" <<'EOF'
#!/usr/bin/env bash
echo "gh $*" >>"$GH_LOG"
args=("$@")
last="${args[-1]}"
case "$1 $2" in
  "release view") [ -d "$FEED_DIR" ] ;;
  "release create")
    mkdir -p "$FEED_DIR"
    for a in "$@"; do [ -f "$a" ] && cp "$a" "$FEED_DIR/"; done; true ;;
  "release upload")
    for a in "$@"; do
      [ -f "$a" ] || continue
      [ -n "${FAIL_ON:-}" ] && [ "$(basename "$a")" = "$FAIL_ON" ] && { echo "HTTP 502" >&2; exit 1; }
      cp "$a" "$FEED_DIR/"
    done ;;
  "release download")
    dir=""; patterns=()
    while [ $# -gt 0 ]; do
      case "$1" in --dir) dir="$2"; shift ;; --pattern) patterns+=("$2"); shift ;; esac; shift
    done
    found=0
    for p in "${patterns[@]}"; do [ -f "$FEED_DIR/$p" ] && cp "$FEED_DIR/$p" "$dir/" && found=1; done
    [ "$found" = 1 ] ;;
  "release edit") true ;;
  "api repos/"*) for f in "$FEED_DIR"/*; do echo "$(basename "$f") $(basename "$f")"; done ;;
  "api -X")
    case "$3" in
      DELETE) rm -f "$FEED_DIR/${last##*/}" ;;
      PATCH) id="${4##*/}"; mv "$FEED_DIR/$id" "$FEED_DIR/${last#name=}" ;;
    esac ;;
  *) echo "stub gh: unexpected $*" >&2; exit 2 ;;
esac
EOF
chmod +x "$stub/gh"
feeddir="$work/feed"
mkfeed() {  # a feed serving version $1
  rm -rf "$feeddir"; mkdir -p "$feeddir"
  printf '{"version": "%s"}\n' "$1" >"$feeddir/latest.json"
  echo "old-signature" >"$feeddir/latest.json.sig"
}
manifest="$work/signed/release/latest.json" signature="$work/signed/release/latest.json.sig"
feed() { PATH="$stub:$PATH" GH_REPO="$REPO" GH_LOG="$work/gh.log" FEED_DIR="$feeddir" GITHUB_STEP_SUMMARY= \
  native/scripts/update-feed.sh "$manifest" "$signature" deadbeef >"$work/feed.log" 2>&1; }
serves() { cmp -s "$feeddir/latest.json" "$manifest" && cmp -s "$feeddir/latest.json.sig" "$signature"; }
only_pair() { [ "$(ls "$feeddir" | sort | tr '\n' ' ')" = "latest.json latest.json.sig " ]; }

mkfeed 0.1.1; : >"$work/gh.log"
feed || { cat "$work/feed.log" >&2; fail "0.1.1 -> $V failed"; }
serves && only_pair || fail "after 0.1.1 -> $V the feed isn't exactly the new pair"
grep -q 'release upload native-preview-feed .*/latest.json.sig.new .*/latest.json.new --clobber' "$work/gh.log" \
  || fail "the pair wasn't staged under temporary names"
grep -q '^gh release edit native-preview-feed --title Native update feed' "$work/gh.log" || fail "not retitled"
sig_at="$(grep -n 'PATCH .*latest.json.sig.new' "$work/gh.log" | cut -d: -f1)"
json_at="$(grep -n 'PATCH .*/latest.json.new ' "$work/gh.log" | cut -d: -f1)"
[ -n "$sig_at" ] && [ -n "$json_at" ] && [ "$sig_at" -lt "$json_at" ] || fail "the signature wasn't swapped in first"
ok "the feed moves 0.1.1 -> $V through staged names, the signature swapped first, and is retitled"

: >"$work/gh.log"; feed || fail "a re-run on a current feed failed"
grep -q 'release upload' "$work/gh.log" && fail "a feed already serving $V was uploaded again"
ok "a re-run when the feed already serves $V changes nothing"

mkfeed 99.1.0; : >"$work/gh.log"; feed
grep -q 'release upload' "$work/gh.log" && fail "a newer feed was replaced by an older release"
ok "a newer feed (99.1.0) is left alone"

mkfeed 0.1.1
FAIL_ON=latest.json.new feed && fail "a failed upload was reported as success"
grep -q '"version": "0.1.1"' "$feeddir/latest.json" && grep -q old-signature "$feeddir/latest.json.sig" \
  || fail "a failed upload changed the live pair"
ok "an upload that fails part way leaves the live pair as it was"
feed || { cat "$work/feed.log" >&2; fail "the re-run after a failed upload failed"; }
serves && only_pair || fail "the re-run didn't repair the feed"
ok "re-running after the failure moves the feed and leaves no staged files"

rm -rf "$feeddir"; : >"$work/gh.log"; feed || fail "creating the feed failed"
grep -q '^gh release create native-preview-feed --target deadbeef --prerelease --latest=false --title Native update feed' "$work/gh.log" \
  || fail "a missing feed isn't created as a pre-release"
serves || fail "the created feed doesn't serve the pair"
ok "a missing feed release is created as a pre-release with the pair"

echo
echo "test-combine-release: $passed checks passed"
