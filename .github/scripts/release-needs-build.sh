#!/usr/bin/env bash
# Which apps does a pull request's release dry run need to build? Reads its changed paths on stdin
# and prints one word:
#   all       both, and the assembled release is checked
#   desktop   the desktop packages alone, not assembled
#   android   the Android APK alone, not assembled
#   none      every path among them that release.yml starts on is one of the notes, parts or feed
#             scripts, which the fixture tests cover without a build
#
#   git diff --no-renames --name-only HEAD^1 HEAD | .github/scripts/release-needs-build.sh
#
# A path added to release.yml's pull_request list belongs on one of the lists below
# (test-release-parts.sh checks that).
set -euo pipefail

all=false desktop=false android=false covered=false
while IFS= read -r path; do
  case "$path" in
    native/packaging/linux/* | native/packaging/windows/* | native/packaging/openh264/*)
      desktop=true ;;
    native/scripts/android.sh | native/scripts/android-version-code.sh | \
      native/packaging/android-release-cert.sha256)
      android=true ;;
    # native-package.yml names the artifacts and files that the assembly looks for.
    .github/workflows/release.yml | .github/workflows/native-build-release.yml | \
      .github/workflows/native-package.yml | \
      native/scripts/assemble-release.py | native/scripts/manifest-signature.sh | \
      native/scripts/check-manifest.py | native/scripts/previous-manifest.sh | \
      native/packaging/* | .github/scripts/combine-release.py)
      all=true ;;
    .github/scripts/* | native/scripts/release-notes.sh | native/scripts/update-feed.sh)
      covered=true ;;
  esac
done
if [ "$all" = true ] || [ "$desktop$android" = truetrue ]; then
  echo all
elif [ "$desktop" = true ]; then
  echo desktop
elif [ "$android" = true ]; then
  echo android
elif [ "$covered" = true ]; then
  echo none
else
  # No known path among them (an empty list, say): build.
  echo all
fi
