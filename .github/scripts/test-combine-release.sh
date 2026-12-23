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
  --tag v99.0.1 --repo "$REPO" --out "$work/x1" "$packages"/*
refuses "a native-v tag (the retired native-only path)" python3 native/scripts/assemble-release.py \
  --version "$V" --tag "native-v$V" --repo "$REPO" --out "$work/x2" "$packages"/*
echo "## Desktop and Android apps" >"$native/notes.md"

echo "== combine-release.py"
combine() { python3 .github/scripts/combine-release.py --version "$V" "$@"; }
out="$work/out1"
combine --electron "$electron" --native "$native" --out "$out" >/dev/null
expected="$(printf '%s\n' "Semaphore-Chat-Setup-$V.exe" "Semaphore-Chat-Setup-$V.exe.blockmap" \
  latest.yml "Semaphore-Chat-$V.AppImage" "semaphore-chat_${V}_amd64.deb" \
  "semaphore-chat-$V.x86_64.rpm" latest-linux.yml "Semaphore-Chat-Native-$V-x86_64.AppImage" \
  "semaphore-chat-native_${V}_amd64.deb" "semaphore-chat-native-$V-1.x86_64.rpm" \
  "semaphore-chat-native-$V-windows-x86_64.zip" "Semaphore-Chat-Native-Setup-$V-x64.exe" \
  "semaphore-chat-native-$V-android-arm64.apk" native-latest.json SHA256SUMS \
  Semaphore-Chat-Windows.exe Semaphore-Chat-Linux.AppImage Semaphore-Chat-Linux.deb \
  Semaphore-Chat-Linux.rpm Semaphore-Chat-Android.apk | sort)"
[ "$(ls "$out" | sort)" = "$expected" ] || { diff <(echo "$expected") <(ls "$out" | sort); fail "the asset set"; }
ok "20 assets: Electron's 7, native's 6, native-latest.json, 5 stable copies, SHA256SUMS"
[ ! -e "$out/latest.json" ] || fail "a bare latest.json next to latest.yml"
cmp -s "$out/latest.yml" "$electron/a/latest.yml" && cmp -s "$out/latest-linux.yml" "$electron/b/latest-linux.yml" \
  || fail "Electron's update manifests were changed"
cmp -s "$out/native-latest.json" "$native/release/latest.json" || fail "native-latest.json isn't the signed bytes"
ok "Electron's manifests untouched; native's renamed byte for byte"
[ "$(wc -l <"$out/SHA256SUMS")" -eq 19 ] || fail "SHA256SUMS should list 19 files"
( cd "$out" && sha256sum --quiet -c SHA256SUMS ) || fail "SHA256SUMS doesn't match"
grep -q "  latest.yml$" "$out/SHA256SUMS" || fail "SHA256SUMS leaves out Electron"
ok "one SHA256SUMS over every asset, Electron's included"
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
grep -q "^| Windows 10/11 x64 | \`Semaphore-Chat-Setup-$V.exe\` |$" "$work/notes.md" || fail "no Electron download"
grep -q "ghcr.io/semaphore-chat/semaphore-chat-backend" "$work/notes.md" || fail "no server images"
grep -q "oci://ghcr.io/semaphore-chat/semaphore-chat/charts/semaphore-chat" "$work/notes.md" || fail "no Helm chart"
grep -q '^## Desktop and Android apps$' "$work/notes.md" || fail "no native section"
ok "combined body: changes, Electron, server, native"
.github/scripts/release-notes.sh "$V" "$REPO" "$work/changes.md" >"$work/notes-electron.md"
grep -q '^## Desktop and Android apps$' "$work/notes-electron.md" && fail "an Electron-only body names native"
ok "an Electron-only body has no native section"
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
