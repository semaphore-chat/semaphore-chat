#!/usr/bin/env bash
# The version a publishing workflow stamps on what it builds, for $GITHUB_OUTPUT:
#   version=X.Y.Z    empty for a branch push or a dispatch without a version
#   is_release=      true for a tag
#
#   REF_TYPE=tag|branch REF_NAME=... INPUT_VERSION=... .github/scripts/release-version.sh
#
# The values come in through the environment. A version that isn't a plain X.Y.Z (with or without
# a leading v) is refused. Tested by .github/scripts/test-release-parts.sh.
set -euo pipefail

version="" is_release=false
if [ "${REF_TYPE:-}" = tag ]; then
  version="${REF_NAME:?}"
  version="${version#v}"
  is_release=true
elif [ -n "${INPUT_VERSION:-}" ]; then
  version="${INPUT_VERSION#v}"
fi
if [ -n "$version" ] && ! [[ "$version" =~ ^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ ]]; then
  # %q: a value with a newline must not start a line of its own in the log.
  printf '::error::version %q is not X.Y.Z\n' "$version" >&2
  exit 1
fi
printf 'version=%s\nis_release=%s\n' "$version" "$is_release"
