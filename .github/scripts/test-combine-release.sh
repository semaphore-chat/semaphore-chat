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
refuses_for "not the 6 packages" "a SHA256SUMS that leaves a package out" combine --native "$work/broken" --out "$work/r7"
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
    [ -z "${FAIL_DOWNLOAD:-}" ] || { echo "HTTP 502" >&2; exit 1; }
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

echo "== releases of one app, each carrying from the one before"
# 99.0.0 above is the full release they start from. `pub/<version>/` is what GitHub would serve.
openssl genpkey -algorithm ed25519 -out "$work/key.pem" 2>/dev/null
openssl pkey -in "$work/key.pem" -pubout -out "$work/pub.pem"
base="https://github.com/$REPO/releases"
publish_release() {  # <version> <assets dir>: sign its manifest and put it up
  mkdir -p "$work/pub"
  cp -R "$2" "$work/pub/v$1"
  native/scripts/manifest-signature.sh sign "$work/key.pem" "$work/pub/v$1/native-latest.json" >/dev/null
}
publish_release "$V" "$out"
# curl, serving $work/pub.
cat >"$stub/curl" <<'EOF'
#!/usr/bin/env bash
url="${!#}" out=""
while [ $# -gt 0 ]; do [ "$1" = -o ] && out="$2"; shift; done
cp "$PUB/${url#*/releases/download/}" "$out"
EOF
chmod +x "$stub/curl"
previous() {  # <tag> <app> <out dir> [<public key>] [<repository>]
  PATH="$stub:$PATH" PUB="$work/pub" native/scripts/previous-manifest.sh "$1" "$2" "${5:-$REPO}" "$3" \
    "${4:-$work/pub.pem}"
}
apk_name() { echo "semaphore-chat-native-$1-android-arm64.apk"; }
desktop_names() {
  printf '%s\n' "Semaphore-Chat-Native-$1-x86_64.AppImage" "semaphore-chat-native_${1}_amd64.deb" \
    "semaphore-chat-native-$1-1.x86_64.rpm" "semaphore-chat-native-$1-windows-x86_64.zip" \
    "Semaphore-Chat-Native-Setup-$1-x64.exe"
}
# one_app <version> <desktop|android|desktop,android> <previous version>: the release as the
# workflows make it, into $work/<version>.
one_app() {
  local version="$1" parts="$2" from="$3" d="$work/$1" name url
  local files=() assemble=() combine=() check=()
  mkdir -p "$d/packages" "$d/carried"
  if [[ "$parts" == *desktop* ]]; then
    while read -r name; do random "$d/packages/$name"; done < <(desktop_names "$version")
  fi
  if [[ "$parts" == *android* ]]; then random "$d/packages/$(apk_name "$version")"; fi
  if [ "$parts" != desktop,android ]; then
    local left_out=android
    [ "$parts" = desktop ] || left_out=desktop
    previous "v$from" "$left_out" "$d/previous" >/dev/null
    assemble=(--parts "$parts" --previous "$d/previous/native-latest.json")
    combine=(--parts "$parts" --carried "$d/carried")
    check=(--previous "$d/previous/native-latest.json")
  fi
  python3 native/scripts/assemble-release.py --version "$version" --tag "v$version" --repo "$REPO" \
    --out "$d/native" "${assemble[@]}" "$d/packages"/* >/dev/null
  files=("$d"/packages/*)
  python3 native/scripts/check-manifest.py "${check[@]}" --base-url "$base/download/v$version" \
    --notes-url "$base/tag/v$version" "$d/native/latest.json" "${files[@]}" >/dev/null
  while read -r url; do
    [[ "$url" == */download/v$version/* || "$url" == *.zip ]] && continue
    cp "$work/pub/${url#*/download/}" "$d/carried/"
  done < <(jq -r '.artifacts[].url' "$d/native/latest.json")
  python3 .github/scripts/combine-release.py --version "$version" --native "$d/native" \
    "${combine[@]}" --out "$d/assets" >/dev/null
  publish_release "$version" "$d/assets"
}
# versions_are <manifest> <desktop> <android>
versions_are() {
  [ "$(jq -r .version "$1")" = "$2" ] && [ "$(jq -r .notes_url "$1")" = "$base/tag/v$2" ] \
    && [ "$(jq -r '.artifacts[] | select(.kind == "apk") | .version' "$1")" = "$3" ] \
    && [ "$(jq '.artifacts | length' "$1")" = 6 ]
}
stable="Semaphore-Chat-Android.apk Semaphore-Chat-Linux.AppImage Semaphore-Chat-Linux.deb \
Semaphore-Chat-Linux.rpm Semaphore-Chat-Windows.exe"
assets_are() {  # <assets dir> <versioned names>...
  local dir="$1"; shift
  # shellcheck disable=SC2086
  diff <(printf '%s\n' "$@" $stable native-latest.json SHA256SUMS | sort) \
    <(find "$dir" -type f ! -name '*.sig' -printf '%f\n' | sort) || fail "the asset set of $dir"
  ( cd "$dir" && sha256sum --quiet -c SHA256SUMS ) || fail "SHA256SUMS of $dir"
  [ "$(wc -l <"$dir/SHA256SUMS")" -eq $(($# + 6)) ] || fail "SHA256SUMS of $dir leaves a file out"
}

one_app 99.0.1 android "$V"
a="$work/99.0.1/assets"
versions_are "$a/native-latest.json" "$V" 99.0.1 || fail "Android only: versions"
assets_are "$a" "$(apk_name 99.0.1)"
cmp -s "$a/Semaphore-Chat-Android.apk" "$a/$(apk_name 99.0.1)" || fail "not the new APK"
cmp -s "$a/Semaphore-Chat-Linux.deb" "$out/Semaphore-Chat-Linux.deb" || fail "not the old .deb"
ok "Android only: desktop entries and version kept, its fixed names carried over"

mapfile -t new_desktop < <(desktop_names 99.0.2)
one_app 99.0.2 desktop 99.0.1
d="$work/99.0.2/assets"
versions_are "$d/native-latest.json" 99.0.2 99.0.1 || fail "desktop only: versions"
assets_are "$d" "${new_desktop[@]}"
cmp -s "$d/Semaphore-Chat-Android.apk" "$a/$(apk_name 99.0.1)" || fail "not the 99.0.1 APK"
jq -e '.artifacts[] | select(.kind == "apk") | .url | contains("/v99.0.1/")' "$d/native-latest.json" >/dev/null \
  || fail "the APK entry should still point at 99.0.1"
ok "desktop only: the APK entry and its fixed name carried over from the Android-only release"

mapfile -t new_desktop < <(desktop_names 99.1.0)
one_app 99.1.0 desktop,android 99.0.2
versions_are "$work/99.1.0/assets/native-latest.json" 99.1.0 99.1.0 || fail "full: versions"
assets_are "$work/99.1.0/assets" "${new_desktop[@]}" "$(apk_name 99.1.0)"
ok "the full release after them: both versions match again"

echo "== what a release of one app refuses"
previous v99.0.2 desktop "$work/prev" >/dev/null
ok "the previous manifest verifies"
refuses "a previous manifest signed by another key" previous v99.0.2 desktop "$work/x20" \
  native/packaging/update-signing-key.pub.pem
cp -R "$work/pub/v99.0.2" "$work/pub/v99.0.3"
refuses_for "is not 99.0.3" "another release's signed manifest" previous v99.0.3 desktop "$work/x21"
refuses_for "is not 99.0.2" "a release that only carried the app over" previous v99.0.2 android "$work/x21a"
refuses_for "is not desktop or android" "an app that isn't one" previous v99.0.2 server "$work/x21b"
refuses_for "is not owner/name" "a repository that isn't owner/name" \
  previous v99.0.2 desktop "$work/x21c" "" "$REPO/extra"
refuses "a tag that isn't vX.Y.Z" previous 'v99.0.2/../x' desktop "$work/x22"
sed -i 's/99\.0\.1/99.0.9/' "$work/pub/v99.0.3/native-latest.json"
refuses "a tampered previous manifest" previous v99.0.3 desktop "$work/x23"
grep -q 'NOT a signature' "$work/refused.log" || fail "refused for another reason than the signature"

c="$work/99.0.1"
again() {
  python3 .github/scripts/combine-release.py --version 99.0.1 --native "$c/native" \
    --parts android --carried "$work/carried" --out "$work/x24$1"
}
recarry() { rm -rf "$work/carried"; cp -R "$c/carried" "$work/carried"; }
deb="semaphore-chat-native_${V}_amd64.deb"
recarry; size="$(stat -c %s "$work/carried/$deb")"; head -c "$size" /dev/urandom >"$work/carried/$deb"
refuses_for "doesn't match latest.json's SHA-256" "a carried file with the wrong hash" again a
recarry; echo x >>"$work/carried/$deb"
refuses_for "not the size" "a carried file of the wrong size" again b
recarry; rm "$work/carried/$deb"
refuses_for "is missing" "a missing carried file" again c
recarry; random "$work/carried/extra"
refuses_for "unexpected carried files" "an extra carried file" again d
refuses_for "such a release needs it" "one app with nothing carried" python3 \
  .github/scripts/combine-release.py --version 99.0.1 --native "$c/native" --parts android --out "$work/x25"
refuses_for "is not desktop, android or both" "a part that isn't an app" python3 \
  .github/scripts/combine-release.py --version 99.0.1 --native "$c/native" --parts android,server \
  --carried "$c/carried" --out "$work/x27"
refuses_for "such a release needs it" "a full release with carried files" combine --native "$native" \
  --carried "$c/carried" --out "$work/x28"
recarry; cp -R "$c/native" "$work/twice"
jq '.artifacts += [.artifacts[] | select(.kind == "deb")]' "$c/native/latest.json" >"$work/twice/latest.json"
refuses_for "has 2 entries for Semaphore-Chat-Linux.deb" "two entries for one carried package" \
  python3 .github/scripts/combine-release.py --version 99.0.1 --native "$work/twice" --parts android \
  --carried "$work/carried" --out "$work/x29"
jq '.artifacts[0].size += 1' "$c/native/latest.json" >"$work/x26.json"
refuses "a carried entry that isn't the previous one" python3 native/scripts/check-manifest.py \
  --previous "$c/previous/native-latest.json" "$work/x26.json" "$c"/packages/*

echo "== the feed, one app at a time"
feed_at() {  # <version>: the feed serves that release's manifest
  rm -rf "$feeddir"; mkdir -p "$feeddir"
  cp "$work/pub/v$1/native-latest.json" "$feeddir/latest.json"
  cp "$work/pub/v$1/native-latest.json.sig" "$feeddir/latest.json.sig"
}
moves() {  # <from> <to>
  manifest="$work/pub/v$2/native-latest.json" signature="$manifest.sig"
  feed_at "$1"; : >"$work/gh.log"
  feed || { cat "$work/feed.log" >&2; fail "feed $1 -> $2 failed"; }
  { serves && only_pair; } || fail "the feed didn't move from $1 to $2"
}
stays() {  # <at> <older release>
  manifest="$work/pub/v$2/native-latest.json" signature="$manifest.sig"
  feed_at "$1"; : >"$work/gh.log"
  feed || { cat "$work/feed.log" >&2; fail "feed at $1 with $2 failed"; }
  grep -q 'release upload' "$work/gh.log" && fail "the feed at $1 was replaced by $2"
  grep -q 'would go back' "$work/feed.log" || fail "no warning"
}
mixed() {  # one app newer, the other older: the run fails and the feed stays
  : >"$work/gh.log"
  feed && fail "$1 passed"
  grep -q 'release upload' "$work/gh.log" && fail "$1 replaced the feed"
  grep -q 'the other would go back' "$work/feed.log" || { cat "$work/feed.log" >&2; fail "$1: wrong reason"; }
}
moves "$V" 99.0.1
ok "the feed moves when only the APK is newer"
moves 99.0.1 99.0.2
ok "the feed moves when only the desktop is newer"
stays 99.0.1 "$V"
ok "the feed refuses to take the APK back"
stays 99.0.2 99.0.1
ok "the feed refuses to take the desktop back"
# Desktop newer but Android older than the live feed, and the other way round.
jq '.version = "99.0.5"' "$work/pub/v$V/native-latest.json" >"$work/mixed.json"
manifest="$work/mixed.json" signature="$work/pub/v$V/native-latest.json.sig"
feed_at 99.0.1; mixed "a newer desktop with an older APK"
jq '(.artifacts[] | select(.kind == "apk") | .version) = "99.0.5"' "$work/pub/v$V/native-latest.json" \
  >"$work/mixed.json"
feed_at 99.0.2; mixed "a newer APK with an older desktop"
ok "one app newer and the other older fails, and the feed stays"

# 99.1.1 (Android) is still unpublished when 99.1.2 (desktop) is built, so that carries 99.1.0's APK.
one_app 99.1.1 android 99.1.0
one_app 99.1.2 desktop 99.1.0
one_app 99.1.3 desktop 99.1.1
versions_are "$work/99.1.3/assets/native-latest.json" 99.1.3 99.1.1 || fail "99.1.3 doesn't carry APK 99.1.1"
ok "the next desktop release carries the late release's APK"
for order in "99.1.1 99.1.2" "99.1.2 99.1.1"; do
  read -r first late <<<"$order"
  moves 99.1.0 "$first"
  manifest="$work/pub/v$late/native-latest.json" signature="$manifest.sig"
  mixed "$late after $first"
  manifest="$work/pub/v99.1.3/native-latest.json" signature="$manifest.sig"
  : >"$work/gh.log"; feed || { cat "$work/feed.log" >&2; fail "99.1.3 after $first failed"; }
  serves || fail "99.1.3 didn't move the feed after $first"
  ok "published $first then $late: the second fails, and 99.1.3 moves the feed"
done

manifest="$work/pub/v99.0.2/native-latest.json" signature="$manifest.sig"
feed_at 99.0.1; : >"$work/gh.log"
FAIL_DOWNLOAD=1 feed && fail "a feed that can't be downloaded was replaced"
grep -q 'release upload' "$work/gh.log" && fail "it was uploaded over unread"
grep -q "can't be downloaded" "$work/feed.log" || { cat "$work/feed.log" >&2; fail "wrong reason"; }
ok "a live latest.json that can't be downloaded fails the run"
rm "$feeddir/latest.json"
feed || { cat "$work/feed.log" >&2; fail "a feed with no latest.json wasn't filled"; }
serves || fail "a feed with no latest.json doesn't serve the new pair"
ok "a feed with no latest.json is filled"

echo "== release notes of one app"
DESKTOP_TAG=v99.0.0 ANDROID_TAG=v99.0.1 native/scripts/release-notes.sh --section 99.0.1 HEAD "$REPO" \
  >"$work/one.md"
grep -qF "\`semaphore-chat-native_99.0.0_amd64.deb\` from [99.0.0]($base/tag/v99.0.0)" "$work/one.md" \
  || fail "the desktop row should name and link the older release"
grep -qF "\`$(apk_name 99.0.1)\` (Android 8.0 or later) |" "$work/one.md" || fail "the APK row"
ok "each download row has its own version, and links the older release"

echo
echo "test-combine-release: $passed checks passed"
