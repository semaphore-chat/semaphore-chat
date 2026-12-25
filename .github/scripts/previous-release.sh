#!/usr/bin/env bash
# The release that <X.Y.Z> follows: the highest plain vX.Y.Z tag lower than it, or an empty line.
# By version, not by ancestry: a release may be tagged off main's line, where `git describe` can't
# see it. Pre-release and native-v* tags don't count.
#
#   .github/scripts/previous-release.sh <X.Y.Z>    # from a full checkout with tags
#
# Tested by .github/scripts/test-release-parts.sh.
set -euo pipefail

die() { echo "previous-release: $*" >&2; exit 1; }
plain='^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$'
[ $# -eq 1 ] || die "usage: $0 <X.Y.Z>"
version="$1"
[[ "$version" =~ $plain ]] || die "version $(printf %q "$version") is not X.Y.Z"

tags="$(git tag --list 'v*')" || die "no git repository"
previous=""
# The version sorted among the tags': the plain one before it is the answer.
while IFS= read -r other; do
  [ "$other" != "$version" ] || break
  previous="v$other"
done < <({
  while IFS= read -r tag; do
    if [[ "${tag#v}" =~ $plain ]] && [ "${tag#v}" != "$version" ]; then echo "${tag#v}"; fi
  done <<<"$tags"
  echo "$version"
} | sort -V)
echo "$previous"
