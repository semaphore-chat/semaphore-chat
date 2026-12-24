#!/usr/bin/env bash
# Which app a change can affect, so that CI leaves out the other one's jobs on a pull request: the
# Android jobs (native-android.yml) and the Windows job (native.yml). The Linux jobs always run.
#
#   git diff --no-renames --name-only <base>...HEAD | native/scripts/ci-apps.sh
#
# Reads changed paths on stdin (repo-relative, one per line) and prints `desktop=true|false` and
# `android=true|false`, for $GITHUB_OUTPUT. A path on neither list counts for both, and so does an
# empty list.
# Test, which holds the lists to the crates' dependencies: native/scripts/test-ci-apps.sh
set -euo pipefail

desktop=false
android=false
seen=false
while IFS= read -r path; do
  [ -n "$path" ] || continue
  seen=true
  case "$path" in
    # Android's CallCuesRobolectricTest compares its copies with these files.
    native/crates/semaphore-app/assets/sounds/*) desktop=true; android=true ;;
    native/crates/semaphore-app/* | native/crates/semaphore-ui/* | \
      native/crates/semaphore-platform-desktop/* | native/crates/semaphore-player/* | \
      native/crates/semaphore-sysaudio/* | native/crates/semaphore-media-livekit/* | \
      native/rigs/* | \
      native/packaging/linux/* | native/packaging/windows/* | native/packaging/openh264/* | \
      native/scripts/package-linux.sh | native/scripts/package-windows.sh | \
      native/scripts/test-packages.sh | native/scripts/test-package-windows.sh | \
      native/scripts/ui-review.sh | native/scripts/ui-review-render.sh | \
      native/scripts/ui-review-needed.sh | native/scripts/windows-tests.sh | \
      native/docker/Dockerfile.package | native/docker/Dockerfile.nsis | \
      .github/workflows/native-package.yml) desktop=true ;;
    native/android/* | native/crates/semaphore-ffi/* | native/crates/semaphore-mobile/* | \
      native/scripts/android*.sh | native/docker/*android* | \
      native/packaging/android-release-cert.sha256 | \
      .github/workflows/native-android.yml) android=true ;;
    *) desktop=true; android=true ;;
  esac
done
if [ "$seen" = false ]; then desktop=true; android=true; fi
echo "desktop=$desktop"
echo "android=$android"
