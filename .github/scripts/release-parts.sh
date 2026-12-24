#!/usr/bin/env bash
# Which parts a release ships, from the `Parts:` line of its CHANGELOG.md section:
#
#   ## [0.17.1] - 2026-12-28
#
#   Parts: Server
#
#   .github/scripts/release-parts.sh <X.Y.Z>    # from a full checkout with tags
#
# Prints key=value lines for $GITHUB_OUTPUT: server, desktop, android (true/false), apps
# (desktop or android), partial, and server_tag, desktop_tag, android_tag: the release that holds
# each part's current build (this one's tag if the part ships, else the newest lower v* tag that
# shipped it). previous_tag, set only when exactly one of the apps ships: the newest lower v* tag
# that shipped an app, whose update manifest the other app's entries are carried over from.
#
# Any subset of Server, Desktop, Android, in any letter case. No section or no line means all
# three, and nothing else is checked. A partial release is refused unless it is a patch release,
# is newer than every other v* tag, and each part it leaves out has no changed files since its
# tag. release.yml, docker-publish.yml and helm-publish.yml run this before they publish anything.
# With RELEASE_PARTS_CHECK_PUBLISHED set (all three set it), a partial release counts an older tag
# for a part only if that part was published, which it asks GitHub and ghcr.io anonymously (needs
# curl and GITHUB_REPOSITORY).
# Tested by .github/scripts/test-release-parts.sh.
set -euo pipefail

die() { echo "release-parts: $*" >&2; exit 1; }

PARTS=(server desktop android)
ANDROID_OWN_VERSION_FROM=0.17.0 # the first Android app that reads its own version from the feed

# The `## [X.Y.Z]` section of the CHANGELOG on stdin, without its heading.
section_of() {
  awk -v head="## [$1]" '
    { sub(/\r$/, "") }
    index($0, head) == 1 { inside = 1; next }
    /^## \[/ { inside = 0 }
    inside { print }
  '
}

# Sets ships[part]=true/false from a section, or sets `problem` and returns 1.
declare -A ships
problem=""
parse_parts() {
  local lines value word part
  local -a words
  for part in "${PARTS[@]}"; do ships[$part]=true; done
  # Also the near misses (`Part:`, `**Parts:**`, `- parts :`): a line meant to limit the release
  # must never be passed over, which would ship everything.
  # In backticks only a line that is nothing but the setting: notes may mention `Parts:` in prose.
  local lead='^([[:space:]*_>#+-]|<!--|[0-9]+[.)])*'
  lines="$(grep -iE \
    -e "$lead"'parts?[[:space:]*_]*:' \
    -e "$lead"'`+[[:space:]]*parts?[[:space:]]*:[^`]*`+[[:space:].*_]*(-->)?[[:space:]]*$' \
    -e "$lead"'`+[[:space:]]*parts?[[:space:]*_`:]*:[[:space:]*_`]*((server|desktop|android|and)[[:space:],.*_`]*)+(-->)?[[:space:]]*$' \
    <<<"$1" || true)"
  [ -n "$lines" ] || return 0
  [[ "$lines" != *$'\n'* ]] || { problem="more than one Parts line"; return 1; }
  [[ "$lines" =~ ^[Pp][Aa][Rr][Tt][Ss]:(.*)$ ]] \
    || { problem="'$lines' must be written 'Parts: Server, Desktop, Android' (any of the three)"; return 1; }
  value="${BASH_REMATCH[1]}"
  [[ ! "$value" =~ ,[[:space:]]*$ ]] || { problem="the Parts line ends in a comma"; return 1; }
  [[ "$value" =~ [^[:space:]] ]] || { problem="the Parts line is empty"; return 1; }
  for part in "${PARTS[@]}"; do ships[$part]=false; done
  IFS=, read -ra words <<<"$value"
  for word in "${words[@]}"; do
    word="${word#"${word%%[![:space:]]*}"}"
    word="${word%"${word##*[![:space:]]}"}"
    case "${word,,}" in
      server | desktop | android) ;;
      *) problem="'$word' on the Parts line is not Server, Desktop or Android"; return 1 ;;
    esac
    [ "${ships[${word,,}]}" = false ] || { problem="'$word' is on the Parts line twice"; return 1; }
    ships[${word,,}]=true
  done
}

# A heading for version $1 that section_of would not read (`## 1.2.3`, `## [v1.2.3]`), from the
# CHANGELOG on stdin: its section, and any Parts line in it, would be passed over.
misheaded() {
  awk -v version="$1" '
    BEGIN { v = version; gsub(/\./, "\\.", v) }
    { sub(/\r$/, "") }
    !/^[ \t]*#/ { next }
    /^## \[[0-9]+\.[0-9]+\.[0-9]+\]/ { next }
    $0 !~ ("(^|[^0-9.])v?" v "($|[^0-9.]|\\.($|[^0-9]))") { next }
    # Deeper headings may mention a version ("### Upgrading from 1.2.3").
    /^[ \t]*##?[^#]/ || $0 ~ ("^[ \t]*#+[ \t]*\\[?[vV]?" v) { print; exit }
  '
}

# read_parts <X.Y.Z> <CHANGELOG text>: parse_parts of that version's section.
read_parts() {
  local heading
  heading="$(misheaded "$1" <<<"$2")"
  [ -z "$heading" ] || { problem="the heading '$heading' must be written '## [$1]'"; return 1; }
  parse_parts "$(section_of "$1" <<<"$2")"
}

# Does a change to <path> change <part>? A path on no list counts for every part it could affect.
changes_part() {
  local part="$1" path="$2" only=both
  if [ "$part" = server ]; then
    case "$path" in
      .github/workflows/docker-publish.yml | .github/workflows/helm-publish.yml) return 0 ;;
      native/* | docs/* | docs-site/* | scripts/* | .github/* | design/*.md) return 1 ;;
      */*) return 0 ;;
      *.md) return 1 ;; # root documents
      *) return 0 ;;
    esac
  fi
  case "$path" in
    .github/workflows/native-build-release.yml) ;;
    .github/workflows/native-package.yml) only=desktop ;;
    native/*.md | design/*.md | native/docs/* | native/results/* | native/rigs/*) return 1 ;;
    native/crates/semaphore-app/* | native/crates/semaphore-ui/* | \
      native/crates/semaphore-platform-desktop/* | native/crates/semaphore-player/* | \
      native/crates/semaphore-sysaudio/* | native/crates/semaphore-media-livekit/* | \
      native/packaging/linux/* | native/packaging/windows/* | native/packaging/openh264/* | \
      native/scripts/package-linux.sh | native/scripts/package-windows.sh | \
      native/scripts/test-packages.sh | native/scripts/test-package-windows.sh | \
      native/docker/Dockerfile.package | native/docker/Dockerfile.nsis) only=desktop ;;
    native/android/* | native/crates/semaphore-ffi/* | native/crates/semaphore-mobile/* | \
      native/scripts/android*.sh | native/docker/*android* | \
      native/packaging/android-release-cert.sha256) only=android ;;
    native/* | design/*) ;;
    *) return 1 ;;
  esac
  [ "$only" = both ] || [ "$only" = "$part" ]
}

CURL=(curl -sS --connect-timeout 10 --max-time 20 --retry 3 --retry-all-errors --retry-max-time 60)

# head_says <URL> [curl options]: 0 if it answers 200, 1 if 404. Anything else stops the script:
# guessing either way could ship the wrong set of parts.
head_says() {
  local url="$1" code; shift
  code="$("${CURL[@]}" -IL -o /dev/null -w '%{http_code}' "$@" "$url")" || code="${code:-000} (curl failed)"
  case "$code" in
    200) return 0 ;;
    404) return 1 ;;
    *) die "can't tell what was published: $url answered $code. Re-run this job" ;;
  esac
}

# published <part> <X.Y.Z>: is that part of that release there to download?
published() {
  local repo="${GITHUB_REPOSITORY,,}" name token
  if [ "$1" != server ]; then
    head_says "https://github.com/$GITHUB_REPOSITORY/releases/download/v$2/native-latest.json"
    return
  fi
  for name in "$repo-backend" "$repo-frontend" "$repo-recorder" "$repo/charts/semaphore-chat"; do
    token="$("${CURL[@]}" -f "https://ghcr.io/token?scope=repository:$name:pull")" \
      || die "can't tell what was published: no ghcr.io pull token for $name. Re-run this job"
    token="$(sed -n 's/.*"token":"\([^"]*\)".*/\1/p' <<<"$token")"
    [ -n "$token" ] || die "can't tell what was published: ghcr.io sent no pull token for $name"
    head_says "https://ghcr.io/v2/$name/manifests/$2" -H "Authorization: Bearer $token" \
      -H 'Accept: application/vnd.oci.image.index.v1+json, application/vnd.oci.image.manifest.v1+json, application/vnd.docker.distribution.manifest.list.v2+json, application/vnd.docker.distribution.manifest.v2+json' \
      || return 1
  done
}

# older A B: is version A lower than B?
older() { [ "$1" != "$2" ] && [ "$(printf '%s\n%s\n' "$1" "$2" | sort -V | head -1)" = "$1" ]; }

[ $# -eq 1 ] || die "usage: $0 <X.Y.Z>"
version="$1"
plain='^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$'
[[ "$version" =~ $plain ]] || die "version $(printf %q "$version") is not X.Y.Z"
[ -f CHANGELOG.md ] || die "run from the repository root (no CHANGELOG.md)"

read_parts "$version" "$(<CHANGELOG.md)" || die "CHANGELOG.md, $version: $problem"
declare -A wanted tag
partial=false
previous_tag=""
for part in "${PARTS[@]}"; do
  wanted[$part]=${ships[$part]}
  tag[$part]="v$version"
  [ "${ships[$part]}" = true ] || partial=true
done

if [ "$partial" = true ]; then
  [ "${version##*.}" != 0 ] || die "$version is not a patch release, so it ships everything: remove the Parts line"

  tags="$(git tag --list 'v*')" || die "no git repository"
  lower=()
  while IFS= read -r other; do
    other="${other#v}"
    if ! [[ "$other" =~ $plain ]] || [ "$other" = "$version" ]; then continue; fi
    older "$other" "$version" \
      || die "v$other is newer than $version: a partial release must be the newest one"
    lower+=("$other")
  done <<<"$tags"
  [ ${#lower[@]} -gt 0 ] || die "no earlier v* tag to take the left-out parts from"

  check="${RELEASE_PARTS_CHECK_PUBLISHED:-}"
  [ -z "$check" ] || [ -n "${GITHUB_REPOSITORY:-}" ] || die "GITHUB_REPOSITORY is not set"

  # The parts to find an earlier release of: those left out, and both apps when only one ships.
  needed=()
  for part in "${PARTS[@]}"; do
    if [ "${wanted[$part]}" = false ] \
      || { [ "$part" != server ] && [ "${wanted[desktop]}" != "${wanted[android]}" ]; }; then
      needed+=("$part")
    fi
  done

  # Newest first; each tag's own CHANGELOG section says what it was to ship.
  declare -A found unpublished
  while IFS= read -r other; do
    changelog="$(git show "v$other:CHANGELOG.md" 2>/dev/null || true)"
    # A tag with a bad heading or Parts line was refused by every workflow, so it shipped nothing.
    read_parts "$other" "$changelog" || continue
    missing=false
    for part in "${needed[@]}"; do
      [ -z "${found[$part]:-}" ] || continue
      if [ "${ships[$part]}" = true ]; then
        if [ -z "$check" ] || published "$part" "$other"; then
          found[$part]="v$other"
          continue
        fi
        [ -n "${unpublished[$part]:-}" ] || unpublished[$part]="v$other"
      fi
      missing=true
    done
    [ "$missing" = true ] || break
  done < <(printf '%s\n' "${lower[@]}" | sort -rV)

  # What to do when a tag that lists a part has not published it.
  advice() {
    [ -z "${unpublished[$1]:-}" ] || printf '%s' ". ${unpublished[$1]} lists $1 but hasn't published it: if its run is still going or failed, wait for it or re-run its failed jobs, then re-run this one. Otherwise add $1 to the Parts line"
  }

  for part in "${PARTS[@]}"; do
    [ "${wanted[$part]}" = false ] || continue
    [ -n "${found[$part]:-}" ] || die "no earlier release published $part$(advice "$part")"
    tag[$part]=${found[$part]}
  done

  if [ "${wanted[desktop]}" != "${wanted[android]}" ]; then
    android="${found[android]:-}"
    [ -n "$android" ] || die "no earlier release shipped android"
    ! older "${android#v}" "$ANDROID_OWN_VERSION_FROM" \
      || die "the last Android app released is ${android#v}, older than $ANDROID_OWN_VERSION_FROM: it would offer itself again after a desktop-only release. Ship Desktop and Android together"
    previous_tag="$(printf '%s\n' "$android" "${found[desktop]:-}" | sort -V | tail -1)"
  fi

  for part in "${PARTS[@]}"; do
    [ "${wanted[$part]}" = false ] || continue
    since=${tag[$part]}
    changed=()
    diff="$(mktemp)"
    git -c core.quotePath=false diff --no-renames --name-only -z "$since" HEAD -- >"$diff" \
      || die "can't compare with $since"
    while IFS= read -r -d '' path; do
      if changes_part "$part" "$path"; then changed+=("$path"); fi
    done <"$diff"
    rm -f "$diff"
    if [ ${#changed[@]} -gt 0 ]; then
      printf '  %s\n' "${changed[@]}" >&2
      die "$part is left out, but the files above changed since $since. Add it to the Parts line, or release from a branch without them$(advice "$part")"
    fi
  done
fi

apps=false
if [ "${wanted[desktop]}" = true ] || [ "${wanted[android]}" = true ]; then apps=true; fi
for part in "${PARTS[@]}"; do echo "$part=${wanted[$part]}"; done
echo "apps=$apps"
echo "partial=$partial"
for part in "${PARTS[@]}"; do echo "${part}_tag=${tag[$part]}"; done
echo "previous_tag=$previous_tag"
