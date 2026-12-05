#!/usr/bin/env bash
# Print the Android versionCode of a native release version.
#
#   scripts/android-version-code.sh <X.Y.Z>
#
# versionCode = major * 1_000_000 + minor * 1_000 + patch. Android installs an update only when
# its versionCode is higher than the installed one's, so the code must grow with every release:
# that holds for plain X.Y.Z with minor and patch below 1000, and anything else is refused (a
# pre-release suffix, leading zeros, a 'v', minor or patch over 999). The largest versionCode
# Android accepts is 2_100_000_000, so major stays at or below 2099; 0.0.0 (code 0) is refused,
# as Android needs a positive code. The one place the scheme lives: native/scripts/android.sh
# --release passes the result to Gradle, and the release workflow compares the APK's against it.
set -euo pipefail

die() { echo "android-version-code: $*" >&2; exit 1; }
[ $# -eq 1 ] || die "usage: $0 <X.Y.Z>"
version="$1"
[[ "$version" =~ ^(0|[1-9][0-9]{0,3})\.(0|[1-9][0-9]{0,2})\.(0|[1-9][0-9]{0,2})$ ]] \
  || die "'$version' is not X.Y.Z with major <= 2099 and minor, patch <= 999 (no 'v', no suffix)"
major="${BASH_REMATCH[1]}" minor="${BASH_REMATCH[2]}" patch="${BASH_REMATCH[3]}"
[ "$major" -le 2099 ] || die "major $major is over 2099 (versionCode would pass 2100000000)"
code=$((major * 1000000 + minor * 1000 + patch))
[ "$code" -gt 0 ] || die "'$version' gives versionCode 0; Android needs a positive one"
echo "$code"
