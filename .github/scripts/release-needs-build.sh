#!/usr/bin/env bash
# Does a pull request need the release dry run to build the apps? Reads its changed paths on
# stdin and prints true or false. false: every path among them that release.yml starts on is one
# of the notes, parts or feed scripts, which the fixture tests cover without a build.
#
#   git diff --no-renames --name-only HEAD^1 HEAD | .github/scripts/release-needs-build.sh
#
# A path added to release.yml's pull_request list belongs on one of the two lists below
# (test-release-parts.sh checks that).
set -euo pipefail

build=false seen=false
while IFS= read -r path; do
  case "$path" in
    .github/workflows/release.yml | .github/workflows/native-build-release.yml | \
      .github/workflows/native-package.yml | native/scripts/assemble-release.py | \
      native/scripts/manifest-signature.sh | native/scripts/check-manifest.py | \
      native/scripts/previous-manifest.sh | \
      native/scripts/android.sh | native/scripts/android-version-code.sh | native/packaging/* | \
      .github/scripts/combine-release.py)
      build=true ;;
    .github/scripts/* | native/scripts/release-notes.sh | native/scripts/update-feed.sh)
      seen=true ;;
  esac
done
# No known script among them (an empty list, say): build.
[ "$seen" = true ] || build=true
echo "$build"
