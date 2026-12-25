#!/usr/bin/env bash
# Tests release-parts.sh (the `Parts:` line, in temporary git repositories with tags),
# release-version.sh, previous-release.sh, release-needs-build.sh, the release notes of a partial release, and that no
# app crate depends on a crate that counts for the other app only.
#
#   .github/scripts/test-release-parts.sh
#
# Needs bash, git, python3 (3.11 or later) and coreutils. No network. Writes only under a
# temporary directory. release.yml runs it in its prepare job.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
SCRIPTS="$ROOT/.github/scripts"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
passed=0
ok() { passed=$((passed + 1)); echo "ok   $*"; }
fail() { echo "FAIL $*" >&2; exit 1; }

unset RELEASE_PARTS_CHECK_PUBLISHED
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_SYSTEM=/dev/null
export GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@example.invalid
export GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@example.invalid

n=0
# A repository whose first release, $1 (default 0.17.0), shipped everything.
newrepo() {
  n=$((n + 1)); repo="$work/repo$n"
  git init -q "$repo"; cd "$repo"
  printf '# Changelog\n\n## [Unreleased]\n' >CHANGELOG.md
  change backend/a native/crates/semaphore-core/a
  release "${1:-0.17.0}" ""
}
change() {
  local path
  for path in "$@"; do mkdir -p "$(dirname "$path")"; echo "$RANDOM$RANDOM" >>"$path"; done
}
# section <version> <Parts line, or nothing>: add it above the older ones and commit.
section() {
  local text=$'## ['"$1"$'] - 2026-12-28\n\n'
  [ -z "$2" ] || text+="$2"$'\n\n'
  text+=$'### Fixed\n- fixture'
  TEXT="$text" awk '/^## \[Unreleased\]/ { print; print ""; print ENVIRON["TEXT"]; next } { print }' \
    CHANGELOG.md >next && mv next CHANGELOG.md
  git add -A; git commit -qm "release $1"
}
release() { section "$1" "$2"; git tag "v$1"; }

run() { "$SCRIPTS/release-parts.sh" "$1" >"$work/out" 2>"$work/err"; }
# expect <version> <what> <key=value>...
expect() {
  local version="$1" what="$2" line; shift 2
  run "$version" || { cat "$work/err" >&2; fail "$what"; }
  for line in "$@"; do
    grep -qxF "$line" "$work/out" || { cat "$work/out" >&2; fail "$what: no line $line"; }
  done
  ok "$what"
}
# refuses <version> <what> <part of the message>
refuses() {
  if run "$1"; then fail "$2 was accepted"; fi
  grep -qF -- "$3" "$work/err" || { cat "$work/err" >&2; fail "$2 was refused for another reason than '$3'"; }
  [ ! -s "$work/out" ] || fail "$2 printed outputs although it was refused"
  ok "$2 is refused: $(tail -1 "$work/err")"
}

echo "== full releases"
newrepo
change backend/a native/android/x
section 0.17.1 ""
expect 0.17.1 "no Parts line ships everything" server=true desktop=true android=true apps=true \
  partial=false server_tag=v0.17.1 desktop_tag=v0.17.1 android_tag=v0.17.1
expect 0.18.0 "a missing changelog section ships everything" server=true desktop=true android=true \
  partial=false android_tag=v0.18.0
newrepo
section 0.18.0 "parts: android, SERVER , Desktop"
expect 0.18.0 "all three listed, in any letter case, is a full release" partial=false apps=true
newrepo
sed -i 's/$/\r/' CHANGELOG.md
change native/x; section 0.17.1 "Parts: Android, Desktop"
expect 0.17.1 "apps only (CRLF in older sections)" server=false desktop=true android=true apps=true \
  partial=true server_tag=v0.17.0 desktop_tag=v0.17.1 android_tag=v0.17.1

echo "== what the line may say"
for bad in "Parts: Sever" "Parts: Server, Web" "Parts: Server Desktop"; do
  newrepo; section 0.17.1 "$bad"
  refuses 0.17.1 "'$bad'" "is not Server, Desktop or Android"
done
newrepo; section 0.17.1 "Parts:"
refuses 0.17.1 "an empty line" "is empty"
newrepo; section 0.17.1 "Parts: Server,"
refuses 0.17.1 "a trailing comma" "ends in a comma"
newrepo; section 0.17.1 "Parts: Server, server"
refuses 0.17.1 "a repeated part" "twice"
newrepo; section 0.17.1 $'Parts: Server\nParts: Android'
refuses 0.17.1 "two Parts lines" "more than one"
for bad in "Part: Server" "**Parts:** Server" "- Parts: Server" "  Parts: Server" "Parts : Server"; do
  newrepo; section 0.17.1 "$bad"
  refuses 0.17.1 "'$bad'" "must be written"
done
for bad in '`Parts: Server`' '`Parts`: Server' '`Parts:` Server' '`Parts: Sever`' \
           '<!-- Parts: Server -->' '1. Parts: Server' '2) Parts: Server'; do
  newrepo; section 0.17.1 "$bad"
  refuses 0.17.1 "'$bad'" "must be written"
done
newrepo; section 0.17.1 $'- `Parts:` lines can now limit a release.\n- Spare parts: none.\n\n### Upgrading from 0.17.1'
expect 0.17.1 "prose about parts is not the setting" partial=false
for bad in '## 0.17.1' '## [v0.17.1] - 2026-12-28' '## v0.17.1' '### [0.17.1]' '##[0.17.1]' '## Release 0.17.1'; do
  newrepo; printf '\n%s\n\nParts: Server\n' "$bad" >>CHANGELOG.md
  refuses 0.17.1 "the heading '$bad'" "must be written '## [0.17.1]'"
done
newrepo; printf '\n## 10.17.1\n\n## 0.17.10\n' >>CHANGELOG.md
expect 0.17.1 "another version's odd heading is not this one's" partial=false
# Every section this repository already has is still accepted.
cp "$ROOT/CHANGELOG.md" "$work/CHANGELOG.real"
newrepo; cp "$work/CHANGELOG.real" CHANGELOG.md
count=0
while IFS= read -r real; do
  run "$real" || { cat "$work/err" >&2; fail "CHANGELOG.md section $real is refused"; }
  grep -qx partial=false "$work/out" || fail "CHANGELOG.md section $real reads as partial"
  count=$((count + 1))
done < <(sed -n 's/^## \[\([0-9]*\.[0-9]*\.[0-9]*\)\].*/\1/p' CHANGELOG.md)
[ "$count" -ge 27 ] || fail "only $count CHANGELOG.md sections read"
ok "all $count CHANGELOG.md sections are accepted"

newrepo; section 0.18.0 "Parts: Server"
refuses 0.18.0 "a partial minor release" "not a patch release"
newrepo; section 0.17.1 "Parts: Server"; git tag v0.18.0
refuses 0.17.1 "a partial release older than another tag" "v0.18.0 is newer"
newrepo; section 0.17.1 "Parts: Server"; git tag v0.17.10
refuses 0.17.1 "a partial release older than v0.17.10 (compared as numbers)" "v0.17.10 is newer"
newrepo; section 0.17.1 "Parts: Server"; git tag v0.17.1; git tag v0.18.0-rc.1; git tag native-v9.0.0
expect 0.17.1 "its own tag, a pre-release tag and a native-v tag are not other releases" server=true
refuses 1.0 "a version that isn't X.Y.Z" "is not X.Y.Z"

echo "== one app only"
newrepo; change native/android/x; section 0.17.1 "Parts: Android"
expect 0.17.1 "Android alone" server=false desktop=false android=true apps=true partial=true \
  server_tag=v0.17.0 desktop_tag=v0.17.0 android_tag=v0.17.1 previous_tag=v0.17.0
newrepo; change native/crates/semaphore-app/a backend/a; section 0.17.1 "Parts: Server, Desktop"
expect 0.17.1 "Desktop without Android" desktop_tag=v0.17.1 android_tag=v0.17.0 previous_tag=v0.17.0
newrepo; change native/android/x; release 0.17.1 "Parts: Android"
change native/crates/semaphore-app/a; section 0.17.2 "Parts: Desktop"
expect 0.17.2 "desktop only after Android only carries from the newest app release" \
  android_tag=v0.17.1 previous_tag=v0.17.1
git tag v0.17.2
change native/android/x; section 0.17.3 "Parts: Android"
expect 0.17.3 "Android only after desktop only" desktop_tag=v0.17.2 previous_tag=v0.17.2
git tag v0.17.3
change backend/a; section 0.17.4 "Parts: Server"
expect 0.17.4 "server only needs no previous manifest" desktop_tag=v0.17.2 android_tag=v0.17.3 previous_tag=
newrepo; change native/crates/semaphore-core/a; section 0.17.1 "Parts: Android"
refuses 0.17.1 "Android alone with the shared core changed" "desktop is left out"
newrepo; change native/android/x; section 0.17.1 "Parts: Desktop"
refuses 0.17.1 "Desktop alone with the Android app changed" "android is left out"
newrepo 0.16.1; section 0.16.2 "Parts: Desktop"
refuses 0.16.2 "Desktop alone after an Android app older than 0.17.0" "older than 0.17.0"
newrepo 0.16.1; section 0.16.2 "Parts: Android"
refuses 0.16.2 "Android alone after an Android app older than 0.17.0" "older than 0.17.0"

echo "== left-out parts must not have changed"
# left_out <Parts line> <path> yes|no: is a release with that line refused after <path> changed?
left_out() {
  newrepo; change "$2"; section 0.17.1 "$1"
  if [ "$3" = yes ]; then
    refuses 0.17.1 "'$1' with $2 changed" "changed since v0.17.0"
    grep -qxF "  $2" "$work/err" || fail "the changed file isn't named"
  else
    expect 0.17.1 "'$1' with $2 changed" partial=true
  fi
}
apps="Parts: Desktop, Android"
for path in backend/a frontend/a shared/a docker-compose.yml some-new-file backend/README.md \
            design/tokens.json .github/workflows/docker-publish.yml .github/workflows/helm-publish.yml; do
  left_out "$apps" "$path" yes
done
for path in native/x docs/a docs-site/a scripts/a README.md design/guide/a.md \
            .github/workflows/release.yml; do
  left_out "$apps" "$path" no
done
server="Parts: Server"
for path in native/crates/semaphore-core/a native/crates/semaphore-app/a \
            native/crates/semaphore-mobile/a native/android/a native/Cargo.lock native/contract/FLOOR \
            native/scripts/a design/tokens.json native/packaging/windows/a \
            .github/workflows/native-package.yml .github/workflows/native-build-release.yml; do
  left_out "$server" "$path" yes
done
for path in backend/a native/README.md native/docs/a native/results/a native/rigs/a \
            design/guide/a.md .github/workflows/native.yml; do
  left_out "$server" "$path" no
done
newrepo; mkdir -p native; git mv backend/a native/a; section 0.17.1 "$apps"
refuses 0.17.1 "a file moved out of the server" "server is left out"

echo "== chains"
newrepo
change native/android/x; release 0.17.1 "Parts: Desktop, Android"
change backend/a; release 0.17.2 "Parts: Server"
expect 0.17.2 "server only after apps only" server=true desktop=false android=false apps=false \
  partial=true server_tag=v0.17.2 desktop_tag=v0.17.1 android_tag=v0.17.1
change native/x; section 0.17.3 "Parts: Desktop, Android"
expect 0.17.3 "apps only after server only" server_tag=v0.17.2 android_tag=v0.17.3
git tag v0.17.3
change backend/a native/x; section 0.18.0 ""
expect 0.18.0 "the full release after partial ones" partial=false server_tag=v0.18.0 \
  desktop_tag=v0.18.0 android_tag=v0.18.0

# A tag whose Parts line was refused published nothing.
newrepo
change backend/a; release 0.17.1 "Parts: Sever"
change native/x; section 0.17.2 "Parts: Desktop, Android"
refuses 0.17.2 "leaving out a server fix whose only tag was refused" "server is left out"
newrepo
change native/x; release 0.17.1 "Parts: Sever"
change backend/a; section 0.17.2 "Parts: Server"
refuses 0.17.2 "leaving out an app fix whose only tag was refused" "desktop is left out"

echo "== only what was published counts"
# A stand-in for curl: every HEAD answers 200 unless $STUB/answers has a "<part of URL> <code>"
# line for it (code 000: no connection). Each URL asked for goes to $STUB/calls.
export STUB="$work/stub"
mkdir -p "$STUB/bin"
cat >"$STUB/bin/curl" <<'SH'
#!/usr/bin/env bash
url="${!#}"
echo "$url" >>"$STUB/calls"
code=200
while read -r match answer; do
  if [[ "$url" == *"$match"* ]]; then code="$answer"; break; fi
done <"$STUB/answers"
if [[ "$url" == *ghcr.io/token* ]]; then
  [ "$code" = 200 ] || exit 22
  echo '{"token":"t"}'
  exit 0
fi
printf '%s' "$code"
[ "$code" != 000 ] || exit 7
SH
chmod +x "$STUB/bin/curl"
real_path="$PATH"
export PATH="$STUB/bin:$PATH" RELEASE_PARTS_CHECK_PUBLISHED=1 GITHUB_REPOSITORY=Own/Repo
# answers <"part of URL> <code>">...
answers() { : >"$STUB/calls"; : >"$STUB/answers"; [ $# -eq 0 ] || printf '%s\n' "$@" >"$STUB/answers"; }
asked() { grep -qxF "$1" "$STUB/calls" || { cat "$STUB/calls" >&2; fail "not asked: $1"; }; }
stub_says() { grep -qF -- "$1" "$work/err" || { cat "$work/err" >&2; fail "the message lacks '$1'"; }; }

newrepo; change backend/a; section 0.17.1 ""; answers
expect 0.17.1 "a full release" partial=false
[ ! -s "$STUB/calls" ] || fail "a full release asked what was published"
ok "a full release asks nothing"

newrepo; change backend/a; section 0.17.1 "Parts: Server"; answers
expect 0.17.1 "the first server-only release after a full one" desktop_tag=v0.17.0 android_tag=v0.17.0
asked https://github.com/Own/Repo/releases/download/v0.17.0/native-latest.json
grep -q ghcr "$STUB/calls" && fail "asked about the part that ships"
newrepo; change native/x; section 0.17.1 "Parts: Desktop, Android"; answers
expect 0.17.1 "the first apps-only release after a full one" server_tag=v0.17.0
for image in repo-backend repo-frontend repo-recorder repo/charts/semaphore-chat; do
  asked "https://ghcr.io/v2/own/$image/manifests/0.17.0"
done
ok "it asks for the three images and the chart"

# 0.17.1 lists the apps (and changes nothing in them) but published nothing.
newrepo; release 0.17.1 "Parts: Desktop, Android"; change backend/a; section 0.17.2 "Parts: Server"
answers "download/v0.17.1/ 404"
expect 0.17.2 "an unpublished tag is passed over" desktop_tag=v0.17.0 android_tag=v0.17.0
newrepo; change native/x; release 0.17.1 "Parts: Desktop, Android"
change backend/a; section 0.17.2 "Parts: Server"; answers "download/v0.17.1/ 404"
refuses 0.17.2 "leaving out an app fix that was never published" "changed since v0.17.0"
stub_says "v0.17.1 lists desktop but hasn't published it"
for missing in own/repo-recorder/manifests own/repo/charts/semaphore-chat/manifests; do
  newrepo; change backend/a; release 0.17.1 "Parts: Server"
  change native/x; section 0.17.2 "Parts: Desktop, Android"; answers "$missing/0.17.1 404"
  refuses 0.17.2 "leaving out a server fix with ${missing%/manifests} unpublished" "changed since v0.17.0"
  stub_says "v0.17.1 lists server but hasn't published it"
done
newrepo; change backend/a; section 0.17.1 "Parts: Server"; answers "download/v0.17.0/ 404"
refuses 0.17.1 "an unpublished full release before" "no earlier release published desktop"
stub_says "re-run its failed jobs"

newrepo; change backend/a; section 0.17.1 "Parts: Server"
for code in 500 403 000; do
  answers "native-latest.json $code"
  refuses 0.17.1 "an answer of $code" "can't tell what was published"
done
newrepo; change native/x; section 0.17.1 "Parts: Desktop, Android"; answers "ghcr.io/token 403"
refuses 0.17.1 "no pull token" "no ghcr.io pull token"
# 0.17.1 (Android) is tagged but not yet published when 0.17.2 (desktop) is released without it.
newrepo; git checkout -q -b android; change native/android/x; release 0.17.1 "Parts: Android"
git checkout -q -b desktop v0.17.0; change native/crates/semaphore-app/a; section 0.17.2 "Parts: Desktop"
answers "download/v0.17.1/ 404"
expect 0.17.2 "an unpublished Android release is passed over" android_tag=v0.17.0 previous_tag=v0.17.0
git tag v0.17.2
# It publishes; the next desktop release carries its APK, not 0.17.2's copy of 0.17.0's.
git checkout v0.17.1 -- native/android; change native/crates/semaphore-app/a
section 0.17.3 "Parts: Desktop"; answers
expect 0.17.3 "the APK comes from the left-out app's own release" android_tag=v0.17.1 previous_tag=v0.17.1
export PATH="$real_path"
unset RELEASE_PARTS_CHECK_PUBLISHED GITHUB_REPOSITORY
for workflow in release docker-publish helm-publish; do
  grep -qF "RELEASE_PARTS_CHECK_PUBLISHED: '1'" "$ROOT/.github/workflows/$workflow.yml" \
    || fail "$workflow.yml doesn't check what was published"
done
ok "all three workflows check what was published"

echo "== release notes of a partial release"
# The backticks in its patterns are Markdown.
notes_say() { grep -qF "$1" "$work/notes.md" || fail "$2"; }
newrepo
change backend/a; release 0.17.1 "Parts: Server"
printf 'changes\n' >"$work/changes.md"
echo "## Desktop and Android apps" >"$work/native.md"
SERVER_TAG=v0.17.1 DESKTOP_TAG=v0.17.0 ANDROID_TAG=v0.17.0 \
  "$SCRIPTS/release-notes.sh" 0.17.1 o/r "$work/changes.md" /dev/null >"$work/notes.md"
[ "$(head -1 "$work/notes.md")" = "| Part | Version |" ] || fail "the table isn't first"
grep -qx '| Server and web app | 0.17.1 |' "$work/notes.md" || fail "server row"
grep -qx '| Android app | 0.17.0 |' "$work/notes.md" || fail "Android row"
grep -qi '^parts:' "$work/notes.md" && fail "the Parts line was copied"
grep -q '^- fixture' "$work/notes.md" || fail "no changelog section"
grep -qF "Current apps: [0.17.0](https://github.com/o/r/releases/tag/v0.17.0)." "$work/notes.md" \
  || fail "no link to the current apps"
grep -q '^## Desktop and Android apps$' "$work/notes.md" && fail "a server-only release has downloads"
# shellcheck disable=SC2016
notes_say 'Images, tagged `0.17.1`' "server version"
ok "server only: table, one line about the apps, the server's version"
SERVER_TAG=v0.17.0 DESKTOP_TAG=v0.17.1 ANDROID_TAG=v0.17.1 \
  "$SCRIPTS/release-notes.sh" 0.17.1 o/r "$work/changes.md" "$work/native.md" >"$work/notes.md"
grep -q '^## Desktop and Android apps$' "$work/notes.md" || fail "no native section"
# shellcheck disable=SC2016
notes_say 'Images, tagged `0.17.0`' "server version"
# shellcheck disable=SC2016
notes_say 'version `0.17.0`' "chart version"
ok "apps only: the download section, the older server's version"

echo "== release-version.sh"
version() { REF_TYPE="$1" REF_NAME="$2" INPUT_VERSION="$3" "$SCRIPTS/release-version.sh" >"$work/out" 2>"$work/err"; }
is() { [ "$(tr '\n' ' ' <"$work/out")" = "version=$1 is_release=$2 " ] || fail "got $(cat "$work/out")"; }
version tag v1.2.3 ""; is 1.2.3 true
version branch main 1.2.3; is 1.2.3 false
version branch main v1.2.3; is 1.2.3 false
version branch main ""; is "" false
ok "a tag, an input with and without a v, and a branch push"
for bad in 'v1.2.3-rc.1' 'v1.2' 'v01.2.3' 'v1.2.3;echo x' $'v1.2.3\nversion=9'; do
  if version tag "$bad" ""; then fail "tag $bad was accepted"; fi
  if version branch main "$bad"; then fail "input $bad was accepted"; fi
done
ok "anything else is refused, from a tag or an input"

echo "== previous-release.sh"
# previous <version> <expected>
previous() {
  local got
  got="$("$SCRIPTS/previous-release.sh" "$1")" || fail "previous-release.sh $1 failed"
  [ "$got" = "$2" ] || fail "previous release of $1: got '$got', not '$2'"
}
newrepo 0.9.0
previous 0.9.0 ""
previous 0.1.0 ""
git tag v0.14.0; git tag v0.14.1; git tag v0.9.10
git tag v0.20.0-rc.1; git tag native-v0.19.0; git tag v0.19; git tag v0.019.0
# Tagged off this branch's line, where `git describe` can't find it.
git checkout -q -b side; change backend/a; git add -A; git commit -qm side; git tag v0.16.1
git checkout -q -; change backend/b; git add -A; git commit -qm main
previous 0.17.0 v0.16.1
previous 0.16.1 v0.14.1
previous 0.14.1 v0.14.0
previous 0.14.0 v0.9.10
previous 0.9.10 v0.9.0
previous 99.0.0 v0.16.1
ok "the highest lower plain tag, on any branch, compared as numbers"
for bad in v1.2.3 1.2 '1.2.3;echo x' $'1.2.3\nv9'; do
  if "$SCRIPTS/previous-release.sh" "$bad" >"$work/out" 2>"$work/err"; then fail "version $bad was accepted"; fi
done
ok "a version that isn't X.Y.Z is refused"
# shellcheck disable=SC2016
grep -qF '.github/scripts/previous-release.sh "$version"' "$ROOT/.github/workflows/release.yml" \
  || fail "release.yml doesn't use previous-release.sh"
ok "release.yml uses it"

echo "== release-needs-build.sh"
needs() {
  local want="$1" got; shift
  got="$(printf '%s\n' "$@" | "$SCRIPTS/release-needs-build.sh")"
  [ "$got" = "$want" ] || fail "needs-build $*: got $got, not $want"
}
needs none .github/scripts/release-notes.sh native/scripts/release-notes.sh backend/a
needs none .github/scripts/release-parts.sh native/scripts/update-feed.sh
needs all .github/scripts/combine-release.py
needs all .github/scripts/release-notes.sh .github/workflows/release.yml
needs all native/scripts/assemble-release.py
needs all native/packaging/update-signing-key.pub.pem
needs all ""
needs desktop native/packaging/windows/a .github/scripts/release-notes.sh backend/a
needs desktop .github/workflows/native-package.yml native/packaging/linux/a native/packaging/openh264/a
needs android native/scripts/android.sh native/scripts/android-version-code.sh
needs android native/packaging/android-release-cert.sha256 native/scripts/update-feed.sh
needs all native/scripts/android.sh .github/workflows/native-package.yml
needs all native/scripts/android.sh .github/workflows/native-build-release.yml
ok "script-only changes build nothing, one app's build that app, anything else both"
listed="$(sed -n "/^  pull_request:/,/^concurrency:/s/^      - '\(.*\)'\$/\1/p" "$ROOT/.github/workflows/release.yml")"
[ -n "$listed" ] || fail "no paths read from release.yml"
while IFS= read -r path; do
  path="${path/\*\*/a}"
  # A listed path is either built or a script the fixture tests cover: alone, and next to a
  # covered script, it builds (or not) the same.
  alone="$(echo "$path" | "$SCRIPTS/release-needs-build.sh")"
  both="$(printf '%s\n' "$path" .github/scripts/x | "$SCRIPTS/release-needs-build.sh")"
  case "$path" in
    .github/scripts/combine-release.py)
      [ "$alone $both" = "all all" ] || fail "$path: it shapes the built release" ;;
    .github/scripts/* | native/scripts/release-notes.sh | native/scripts/update-feed.sh)
      [ "$alone $both" = "none none" ] || fail "$path: a covered script builds" ;;
    *) [ "$alone" != none ] && [ "$alone" = "$both" ] \
      || fail "$path is on no list of release-needs-build.sh" ;;
  esac
done <<<"$listed"
ok "every path release.yml starts on is classified"

echo "== app crates"
python3 -I - "$ROOT/native/crates" <<'PY'
import pathlib, sys, tomllib

crates = pathlib.Path(sys.argv[1])


def normal(name, seen):
    manifest = tomllib.loads((crates / name / "Cargo.toml").read_text())
    for table in [manifest, *manifest.get("target", {}).values()]:
        for key, spec in table.get("dependencies", {}).items():
            dep = spec.get("package", key) if isinstance(spec, dict) else key
            if dep.startswith("semaphore-") and dep not in seen:
                seen.add(dep)
                normal(dep, seen)
    return seen


# The same lists as changes_part in release-parts.sh.
desktop = {"semaphore-" + c for c in ("app", "ui", "platform-desktop", "player", "sysaudio", "media-livekit")}
android = {"semaphore-ffi", "semaphore-mobile"}
for root, other in (("semaphore-mobile", desktop), ("semaphore-app", android)):
    deps = normal(root, set())
    if not deps:
        sys.exit(f"FAIL no dependencies read for {root}")
    if deps & other:
        sys.exit(f"FAIL {root} depends on {sorted(deps & other)}")
PY
ok "semaphore-mobile needs no desktop-only crate, semaphore-app no Android-only one"

echo
echo "test-release-parts: $passed checks passed"
