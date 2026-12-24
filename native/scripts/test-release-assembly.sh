#!/usr/bin/env bash
# A local dry run of the native release job, everything that doesn't need the signing secret:
# assemble a release from fixture artifacts, sign latest.json with a THROWAWAY key generated in
# a temporary directory, verify it, validate it with check-manifest.py, and check that a tampered
# manifest, a tampered signature and the wrong key all fail. Also checks the committed Rust test
# fixture verifies with OpenSSL, the Android versionCode scheme (scripts/android-version-code.sh),
# and that release notes can be written for this checkout.
#
#   scripts/in-image.sh scripts/test-release-assembly.sh
#
# Needs bash, python3, OpenSSL 3 and git (the build image has them). Writes only under a
# temporary directory, which it removes; contacts nothing.
set -euo pipefail

NATIVE_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SCRIPTS="$NATIVE_DIR/scripts"
VERSION=0.10.0
TAG="v$VERSION"
REPO=semaphore-chat/semaphore-chat
BASE="https://github.com/$REPO/releases/download/$TAG"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
passed=0
ok() { passed=$((passed + 1)); echo "ok   $*"; }
fail() { echo "FAIL $*" >&2; exit 1; }
# `refuses <what> <command...>`: the command must exit non-zero.
refuses() {
  local what="$1"; shift
  if "$@" >"$work/refused.log" 2>&1; then
    cat "$work/refused.log" >&2
    fail "$what was accepted"
  fi
  ok "$what is refused: $(tail -1 "$work/refused.log")"
}

# A refusal must be for the reason under test, not some other check.
refuses_for() {
  local why="$1" what="$2"; shift 2
  refuses "$what" "$@"
  grep -qF -- "$why" "$work/refused.log" || fail "$what was refused for another reason than '$why'"
}

echo "== fixture artifacts ($VERSION)"
artifacts="$work/artifacts"
mkdir -p "$artifacts"
for name in "Semaphore-Chat-Native-$VERSION-x86_64.AppImage" \
            "semaphore-chat-native_${VERSION}_amd64.deb" \
            "semaphore-chat-native-$VERSION-1.x86_64.rpm" \
            "semaphore-chat-native-$VERSION-windows-x86_64.zip" \
            "Semaphore-Chat-Native-Setup-$VERSION-x64.exe" \
            "semaphore-chat-native-$VERSION-android-arm64.apk"; do
  head -c "$((4096 + RANDOM))" /dev/urandom >"$artifacts/$name"
done
files=("$artifacts"/*)

echo "== assemble"
release="$work/release"
python3 "$SCRIPTS/assemble-release.py" --version "$VERSION" --tag "$TAG" --repo "$REPO" \
  --out "$release" "${files[@]}"
for name in latest.json SHA256SUMS; do
  [ -s "$release/$name" ] || fail "no $name"
done
( cd "$release" && sha256sum --quiet -c SHA256SUMS ) || fail "SHA256SUMS doesn't match"
[ "$(wc -l <"$release/SHA256SUMS")" -eq 6 ] || fail "SHA256SUMS should list 6 files"
grep -qE "^[0-9a-f]{64}  semaphore-chat-native-$VERSION-android-arm64\.apk\$" "$release/SHA256SUMS" \
  || fail "SHA256SUMS doesn't list the APK"
[ -s "$release/semaphore-chat-native-$VERSION-android-arm64.apk" ] || fail "the APK isn't among the assets"
ok "latest.json and SHA256SUMS for 6 artifacts, the APK among them"
python3 - "$release/latest.json" <<'EOF' || fail "latest.json should list all six files, with the APK for arm64"
import json, sys
artifacts = json.load(open(sys.argv[1]))["artifacts"]
assert len(artifacts) == 6, artifacts
apk = [a for a in artifacts if a["kind"] == "apk"]
assert len(apk) == 1 and apk[0]["arch"] == "arm64", artifacts
assert apk[0]["url"].endswith(".apk"), apk[0]
assert all(a["arch"] == "x86_64" for a in artifacts if a["kind"] != "apk"), artifacts
EOF
ok "latest.json lists the 5 desktop files and the APK (kind apk, arch arm64)"

python3 - "$release/latest.json" "$VERSION" "https://github.com/$REPO/releases/tag/$TAG" <<'EOF' || fail "the APK entry alone should carry the version and notes link"
import json, sys
manifest = json.load(open(sys.argv[1]))
for artifact in manifest["artifacts"]:
    own = (artifact.get("version"), artifact.get("notes_url"))
    assert own == ((sys.argv[2], sys.argv[3]) if artifact["kind"] == "apk" else (None, None)), artifact
EOF
ok "the APK entry has its own version and notes_url"

assembled=("$release"/*.AppImage "$release"/*.deb "$release"/*.rpm "$release"/*.zip "$release"/*.exe "$release"/*.apk)
python3 "$SCRIPTS/check-manifest.py" --base-url "$BASE" \
  --notes-url "https://github.com/$REPO/releases/tag/$TAG" "$release/latest.json" "${assembled[@]}"
ok "check-manifest.py accepts the assembled manifest against the files"

echo "== what assembly refuses"
refuses "a tag that doesn't match the version" python3 "$SCRIPTS/assemble-release.py" \
  --version "$VERSION" --tag v0.10.1 --repo "$REPO" --out "$work/r1" "${files[@]}"
refuses "a pre-release version" python3 "$SCRIPTS/assemble-release.py" \
  --version "$VERSION-rc.1" --tag "v$VERSION-rc.1" --repo "$REPO" --out "$work/r2" "${files[@]}"
refuses "a 'v' in the version" python3 "$SCRIPTS/assemble-release.py" \
  --version "v$VERSION" --tag "vv$VERSION" --repo "$REPO" --out "$work/r3" "${files[@]}"
refuses "a native-v tag (the retired native-only path)" python3 "$SCRIPTS/assemble-release.py" \
  --version "$VERSION" --tag "native-v$VERSION" --repo "$REPO" --out "$work/r8" "${files[@]}"
cp "$artifacts/semaphore-chat-native_${VERSION}_amd64.deb" "$work/semaphore-chat-native_0.9.0_amd64.deb"
refuses "a package built as another version" python3 "$SCRIPTS/assemble-release.py" \
  --version "$VERSION" --tag "$TAG" --repo "$REPO" --out "$work/r4" \
  "${files[@]/*.deb/$work/semaphore-chat-native_0.9.0_amd64.deb}"
without_exe=()
for file in "${files[@]}"; do [[ "$file" == *.exe ]] || without_exe+=("$file"); done
refuses "a missing Windows installer" python3 "$SCRIPTS/assemble-release.py" \
  --version "$VERSION" --tag "$TAG" --repo "$REPO" --out "$work/r5" "${without_exe[@]}"
without_apk=()
for file in "${files[@]}"; do [[ "$file" == *.apk ]] || without_apk+=("$file"); done
refuses "a missing Android APK" python3 "$SCRIPTS/assemble-release.py" \
  --version "$VERSION" --tag "$TAG" --repo "$REPO" --out "$work/r6" "${without_apk[@]}"
cp "$artifacts/semaphore-chat-native-$VERSION-android-arm64.apk" "$work/semaphore-chat-native-0.9.0-android-arm64.apk"
refuses "an APK built as another version" python3 "$SCRIPTS/assemble-release.py" \
  --version "$VERSION" --tag "$TAG" --repo "$REPO" --out "$work/r7" \
  "${without_apk[@]}" "$work/semaphore-chat-native-0.9.0-android-arm64.apk"

echo "== what check-manifest.py refuses"
refuses "a manifest pointing at another release" python3 "$SCRIPTS/check-manifest.py" \
  --base-url "https://github.com/$REPO/releases/download/v0.9.0" \
  "$release/latest.json" "${assembled[@]}"
refuses "a manifest missing a file that is published" python3 "$SCRIPTS/check-manifest.py" \
  "$release/latest.json" "${assembled[@]:0:4}"
python3 - "$release/latest.json" "$work/edited.json" <<'EOF'
import json, sys
manifest = json.load(open(sys.argv[1]))
manifest["artifacts"][3]["size"] += 1
json.dump(manifest, open(sys.argv[2], "w"), indent=2)
EOF
refuses "a manifest whose size doesn't match the zip" python3 "$SCRIPTS/check-manifest.py" \
  "$work/edited.json" "${assembled[@]}"
# `apk_field <field> <json value>`: the manifest with that field of the APK entry replaced.
apk_field() {
  python3 - "$release/latest.json" "$work/edited.json" "$1" "$2" <<'EOF'
import json, sys
manifest = json.load(open(sys.argv[1]))
[apk] = [a for a in manifest["artifacts"] if a["kind"] == "apk"]
apk[sys.argv[3]] = json.loads(sys.argv[4])
json.dump(manifest, open(sys.argv[2], "w"), indent=2)
EOF
}
apk_field version '"v0.10.0"'
refuses "a bad version on the APK entry" python3 "$SCRIPTS/check-manifest.py" \
  "$work/edited.json" "${assembled[@]}"
apk_field version '"99.0.0"'
refuses "an APK entry whose version isn't its file's" python3 "$SCRIPTS/check-manifest.py" \
  "$work/edited.json" "${assembled[@]}"
apk_field version null
refuses "an APK entry with no version" python3 "$SCRIPTS/check-manifest.py" \
  "$work/edited.json" "${assembled[@]}"
apk_field notes_url '"http://example.org/notes"'
refuses "a plain-http notes_url on the APK entry" python3 "$SCRIPTS/check-manifest.py" \
  "$work/edited.json" "${assembled[@]}"
apk_field notes_url "\"https://github.com/$REPO/releases/tag/v0.9.0\""
refuses "an APK entry linking another release's notes" python3 "$SCRIPTS/check-manifest.py" \
  --notes-url "https://github.com/$REPO/releases/tag/$TAG" "$work/edited.json" "${assembled[@]}"

echo "== a release of one app"
apk="$artifacts/semaphore-chat-native-$VERSION-android-arm64.apk"
assemble_one() {
  python3 "$SCRIPTS/assemble-release.py" --version "$VERSION" --tag "$TAG" --repo "$REPO" "$@"
}
refuses_for "such a release needs it" "one app without the previous manifest" assemble_one --parts android --out "$work/p1" "$apk"
refuses_for "such a release needs it" "a previous manifest for a full release" assemble_one --previous "$release/latest.json" \
  --out "$work/p2" "${files[@]}"
refuses_for "leaves desktop out" "a file of the app that is left out" assemble_one --parts android \
  --previous "$release/latest.json" --out "$work/p3" "${files[@]}"
refuses_for "is not desktop, android or both" "a part that isn't an app" assemble_one --parts android,server \
  --previous "$release/latest.json" --out "$work/p4" "$apk"
printf '{"version": "0.9.0", "artifacts": []}\n' >"$work/empty.json"
refuses_for "to carry over" "a previous manifest with nothing to carry" assemble_one --parts android \
  --previous "$work/empty.json" --out "$work/p5" "$apk"
# A previous APK entry from before it had its own version.
python3 - "$release/latest.json" "$work/old.json" <<'EOF'
import json, sys
manifest = json.load(open(sys.argv[1]))
[apk] = [a for a in manifest["artifacts"] if a["kind"] == "apk"]
del apk["version"], apk["notes_url"]
json.dump(manifest, open(sys.argv[2], "w"), indent=2)
EOF
desktop_files=("$artifacts"/*.AppImage "$artifacts"/*.deb "$artifacts"/*.rpm "$artifacts"/*.zip "$artifacts"/*.exe)
assemble_one --parts desktop --previous "$work/old.json" --out "$work/p6" "${desktop_files[@]}" >/dev/null
python3 - "$work/p6/latest.json" "$VERSION" <<'EOF' || fail "the copied APK entry should get the previous top-level version"
import json, sys
[apk] = [a for a in json.load(open(sys.argv[1]))["artifacts"] if a["kind"] == "apk"]
assert apk["version"] == sys.argv[2] and apk["notes_url"].endswith("v" + sys.argv[2]), apk
EOF
check_one() { python3 "$SCRIPTS/check-manifest.py" --previous "$work/old.json" "$@"; }
check_one "$work/p6/latest.json" "$work"/p6/*.{AppImage,deb,rpm,zip,exe} >/dev/null
ok "desktop only: the copied APK entry gets the previous version, and the manifest checks"
refuses_for "some desktop files are missing" "a release with some desktop files missing" check_one "$work/p6/latest.json" "$work"/p6/*.deb

assemble_one --parts android --previous "$release/latest.json" --out "$work/p7" "$apk" >/dev/null
# `edited <python on the manifest m>`: the Android-only manifest, changed, in $work/edited.json.
edited() {
  python3 - "$work/p7/latest.json" "$work/edited.json" "$1" <<'EOF'
import json, sys
m = json.load(open(sys.argv[1]))
exec(sys.argv[3])
json.dump(m, open(sys.argv[2], "w"), indent=2)
EOF
}
check_android() {
  python3 "$SCRIPTS/check-manifest.py" --previous "$release/latest.json" "$work/edited.json" "$work"/p7/*.apk
}
edited 'pass'
check_android >/dev/null
ok "Android only: the manifest checks"
edited 'm["artifacts"] = [a for a in m["artifacts"] if a["kind"] != "windows-nsis"]'
refuses_for "is not listed any more" "a manifest that drops a previous entry" check_android
edited 'm["version"] = "99.0.0"'
refuses_for "version is not the previous manifest's" "an Android-only release that moves the desktop's version" check_android
edited 'm["notes_url"] += "x"'
refuses_for "notes_url is not the previous manifest's" "an Android-only release that moves the desktop's notes" check_android

echo "== sign with a throwaway key, verify"
keys="$work/keys"
mkdir -m 700 "$keys"
openssl genpkey -algorithm ed25519 -out "$keys/throwaway.pem" 2>/dev/null
chmod 600 "$keys/throwaway.pem"
openssl pkey -in "$keys/throwaway.pem" -pubout -out "$keys/throwaway.pub.pem"
"$SCRIPTS/manifest-signature.sh" sign "$keys/throwaway.pem" "$release/latest.json"
[ "$(wc -l <"$release/latest.json.sig")" -eq 0 ] || fail "latest.json.sig should be one line, no newline"
"$SCRIPTS/manifest-signature.sh" verify "$keys/throwaway.pub.pem" "$release/latest.json"
ok "a fresh signature verifies"

echo "== tampering"
cp "$release/latest.json" "$work/tampered.json"
sed -i "0,/$VERSION/s//0.10.9/" "$work/tampered.json"
cmp -s "$release/latest.json" "$work/tampered.json" && fail "the tampered manifest is unchanged"
refuses "a tampered manifest" "$SCRIPTS/manifest-signature.sh" verify "$keys/throwaway.pub.pem" \
  "$work/tampered.json" "$release/latest.json.sig"
printf '%s\n' "$(cat "$release/latest.json")" | head -c -1 >"$work/no-newline.json"
refuses "the manifest without its last newline" "$SCRIPTS/manifest-signature.sh" verify \
  "$keys/throwaway.pub.pem" "$work/no-newline.json" "$release/latest.json.sig"
python3 - "$release/latest.json.sig" "$work/flipped.sig" <<'EOF'
import base64, sys
raw = bytearray(base64.b64decode(open(sys.argv[1]).read()))
raw[5] ^= 0x01
open(sys.argv[2], "w").write(base64.b64encode(bytes(raw)).decode())
EOF
refuses "a signature with one bit flipped" "$SCRIPTS/manifest-signature.sh" verify \
  "$keys/throwaway.pub.pem" "$release/latest.json" "$work/flipped.sig"
printf 'not base64!' >"$work/junk.sig"
refuses "a signature that isn't base64" "$SCRIPTS/manifest-signature.sh" verify \
  "$keys/throwaway.pub.pem" "$release/latest.json" "$work/junk.sig"
refuses "the release key, which didn't sign it" "$SCRIPTS/manifest-signature.sh" verify \
  "$NATIVE_DIR/packaging/update-signing-key.pub.pem" "$release/latest.json"
openssl genpkey -algorithm ed448 -out "$keys/ed448.pem" 2>/dev/null
refuses "signing with a key that isn't Ed25519" "$SCRIPTS/manifest-signature.sh" sign \
  "$keys/ed448.pem" "$work/tampered.json"

echo "== the Android versionCode (major * 1000000 + minor * 1000 + patch)"
code() { "$SCRIPTS/android-version-code.sh" "$@"; }
for pair in 0.0.1=1 0.1.1=1001 0.10.0=10000 1.2.3=1002003 1.0.0=1000000 0.999.999=999999 \
            2099.999.999=2099999999; do
  got="$(code "${pair%%=*}")"
  [ "$got" = "${pair#*=}" ] || fail "versionCode of ${pair%%=*} is $got, not ${pair#*=}"
done
ok "versionCode of 0.0.1, 0.1.1, 0.10.0, 1.2.3, 1.0.0, 0.999.999 and 2099.999.999"
# Each release in version order gets a higher code (Android installs only a higher one).
previous=0
for version in 0.0.1 0.0.2 0.0.999 0.1.0 0.1.1 0.9.9 0.10.0 0.99.0 0.999.999 1.0.0 1.0.1 1.1.0 2.0.0; do
  current="$(code "$version")"
  [ "$current" -gt "$previous" ] || fail "versionCode of $version ($current) is not above $previous"
  previous="$current"
done
ok "versionCode grows with the version"
for bad in 0.0.0 1.2 1.2.3.4 v1.2.3 01.2.3 1.02.3 1.2.3-rc.1 1.2.3+build 1.1000.0 1.0.1000 \
           2100.0.0 '' ' 1.2.3' 1.2.x; do
  refuses "versionCode of '$bad'" "$SCRIPTS/android-version-code.sh" "$bad"
done
refuses "versionCode with no version" "$SCRIPTS/android-version-code.sh"

echo "== the committed Rust fixture"
fixture="$NATIVE_DIR/fixtures/update-signature"
"$SCRIPTS/manifest-signature.sh" verify "$fixture/throwaway.pub.pem" "$fixture/latest.json"
ok "the fixture the Rust tests verify is an OpenSSL signature"
python3 "$NATIVE_DIR/scripts/check-manifest.py" "$fixture/latest.json" >/dev/null 2>&1 \
  && fail "the fixture should lack the Linux .deb and .rpm (it is not a release)"
openssl pkey -pubin -in "$NATIVE_DIR/packaging/update-signing-key.pub.pem" -noout \
  || fail "packaging/update-signing-key.pub.pem is not a public key"
ok "the committed release public key reads as one"

echo "== release notes"
# A worktree's .git points outside the checkout, which the build image doesn't mount: there the
# notes are skipped (say so), and the host run or CI covers them.
if git -C "$NATIVE_DIR" rev-parse --verify --quiet HEAD >/dev/null 2>&1; then
  "$SCRIPTS/release-notes.sh" --section "$VERSION" HEAD "$REPO" >"$work/notes.md"
  grep -q "Semaphore-Chat-Native-Setup-$VERSION-x64.exe" "$work/notes.md" || fail "the notes don't list the installer"
  grep -q "^| Android (arm64) | \`semaphore-chat-native-$VERSION-android-arm64.apk\`" "$work/notes.md" \
    || fail "the notes don't list the APK"
  grep -q "Obtainium" "$work/notes.md" || fail "the notes don't say how to track the APK with Obtainium"
  grep -q '^## Desktop and Android apps$' "$work/notes.md" || fail "the notes have no native section"
  ok "release notes section for HEAD"
  refuses "notes without --section (the native-only body is retired)" "$SCRIPTS/release-notes.sh" "$VERSION" HEAD "$REPO"
  refuses "notes for a commit that doesn't exist" "$SCRIPTS/release-notes.sh" --section "$VERSION" \
    0000000000000000000000000000000000000000 "$REPO"
else
  echo "skip release notes: no git history in this container (run the script on the host too)"
fi

echo
echo "test-release-assembly: $passed checks passed"
