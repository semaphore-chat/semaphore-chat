#!/usr/bin/env bash
# Compile the Media Foundation encoder for x86_64-pc-windows-msvc with clang-cl on the host.
#
#   native/scripts/check-mediafoundation-msvc.sh
#
# CI's Windows job is the authority (real MSVC, real link). This is the local loop: the Windows
# SDK from xwin, the same libwebrtc prebuilt the build script downloads, and the same defines
# webrtc-sys/build.rs passes on Windows. Every changed C++ file is compiled to an object; any
# error exits non-zero.
#
# The SDK, prebuilt and cxx header live under ~/.cache (nothing is written to the repo). Each is
# downloaded and checksum-verified on first use; set XWIN_SDK, WEBRTC_WIN_DIR, CXX_CRATE_DIR or
# CXXBRIDGE to reuse copies elsewhere. cxxbridge (same version as Cargo.lock's cxx) generates the
# cxx bridge headers build.rs would generate:
#
#   cargo install cxxbridge-cmd --version <cxx version> --locked --root ~/.cache/semaphore-mf/cxxbridge
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
WEBRTC_SYS="$ROOT/native/third_party/vendor/webrtc-sys"
CACHE="${XDG_CACHE_HOME:-$HOME/.cache}/semaphore-mf"

XWIN_SDK="${XWIN_SDK:-$CACHE/xwin-sdk}"
WEBRTC_WIN_DIR="${WEBRTC_WIN_DIR:-$CACHE/webrtc-win-x64}"
CXX_CRATE_DIR="${CXX_CRATE_DIR:-$CACHE/cxx}"
CXXBRIDGE="${CXXBRIDGE:-$CACHE/cxxbridge/bin/cxxbridge}"
CLANG_CL="${CLANG_CL:-clang-cl}"

die() {
  echo "check-mediafoundation-msvc: $*" >&2
  exit 1
}

# Prints "version sha256" for a crate from the lock file.
crate_pin() {
  awk -v crate="$1" '
    $0 == "name = \"" crate "\"" { found = 1; next }
    found && /^version = / { gsub(/[",]/, "", $3); version = $3; next }
    found && /^checksum = / { gsub(/[",]/, "", $3); print version, $3; exit }
  ' "$ROOT/native/Cargo.lock"
}

# The Windows prebuilt webrtc-sys downloads: URL tag and pinned sha256 from its build crate.
webrtc_pin() {
  awk '
    /^pub const WEBRTC_TAG: &str = "/ { tag = $0; sub(/.*"([^"]+)".*/, "\\1", tag) }
    /"win-x64-release", "/ { pin = $0; sub(/.*"win-x64-release", "([0-9a-f]+)".*/, "\\1", pin) }
    END { if (tag == "" || pin == "") exit 1; print tag, pin }
  ' "$ROOT/native/third_party/vendor/webrtc-sys-build/src/lib.rs"
}

download() {
  echo "check-mediafoundation-msvc: downloading $2" >&2
  curl -fsSL --retry 3 -o "$1" "$2"
}

verify_sha256() {
  local file="$1" expected="$2" actual
  actual="$(sha256sum "$file" | cut -d' ' -f1)"
  [ "$actual" = "$expected" ] ||
    die "$file has sha256 $actual, expected $expected"
}

# The MSVC CRT and Windows SDK headers.
if [ ! -d "$XWIN_SDK/sdk/include/um" ]; then
  xwin="$(command -v xwin || true)"
  if [ -z "$xwin" ]; then
    # The release binary; the .sha256 asset pins the archive.
    mkdir -p "$CACHE/xwin"
    archive="$CACHE/xwin/xwin.tar.gz"
    url="https://github.com/Jake-Shadle/xwin/releases/download/0.10.0/xwin-0.10.0-x86_64-unknown-linux-musl.tar.gz"
    if [ ! -f "$archive" ]; then
      download "$archive" "$url"
      download "$archive.sha256" "$url.sha256"
      verify_sha256 "$archive" "$(cut -d' ' -f1 "$archive.sha256")"
    fi
    tar xzf "$archive" -C "$CACHE/xwin"
    xwin="$CACHE/xwin/xwin-0.10.0-x86_64-unknown-linux-musl/xwin"
  fi
  echo "check-mediafoundation-msvc: splatting the Windows SDK into $XWIN_SDK" >&2
  "$xwin" --accept-license splat --output "$XWIN_SDK"
fi

# The libwebrtc release prebuilt build.rs would download for this target.
if [ ! -d "$WEBRTC_WIN_DIR/include" ]; then
  read -r webrtc_tag webrtc_sha < <(webrtc_pin) ||
    die "cannot read the Windows prebuilt pin from webrtc-sys-build/src/lib.rs"
  mkdir -p "$CACHE"
  archive="$CACHE/webrtc-win-x64-release.zip"
  if [ ! -f "$archive" ]; then
    download "$archive" \
      "https://github.com/livekit/rust-sdks/releases/download/$webrtc_tag/webrtc-win-x64-release.zip"
  fi
  verify_sha256 "$archive" "$webrtc_sha"
  tmp="$(mktemp -d "$CACHE/.webrtc.XXXXXX")"
  unzip -q "$archive" -d "$tmp"
  mv "$tmp/win-x64-release" "$WEBRTC_WIN_DIR"
  rmdir "$tmp"
fi

# rust/cxx.h, the version the crates are locked to.
read -r cxx_version cxx_sha < <(crate_pin cxx) || die "cannot read cxx from native/Cargo.lock"
if [ ! -f "$CXX_CRATE_DIR/rust/cxx.h" ]; then
  mkdir -p "$CXX_CRATE_DIR"
  archive="$CACHE/cxx-$cxx_version.crate"
  if [ ! -f "$archive" ]; then
    download "$archive" "https://static.crates.io/crates/cxx/cxx-$cxx_version.crate"
  fi
  verify_sha256 "$archive" "$cxx_sha"
  tar xzf "$archive" --strip-components=1 -C "$CXX_CRATE_DIR" include
  mkdir -p "$CXX_CRATE_DIR/rust"
  cp "$CXX_CRATE_DIR/include/cxx.h" "$CXX_CRATE_DIR/rust/cxx.h"
fi

command -v "$CLANG_CL" >/dev/null ||
  die "$CLANG_CL not found (install clang, or set CLANG_CL)"
if [ ! -x "$CXXBRIDGE" ] && ! command -v "$CXXBRIDGE" >/dev/null; then
  die "cxxbridge not found: cargo install cxxbridge-cmd --version $cxx_version --locked --root $CACHE/cxxbridge"
fi

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# build.rs reads the first line of each ninja file with this regex and skips these two; so do we.
defines="$(
  for ninja in webrtc.ninja desktop_capture.ninja; do
    head -n 1 "$WEBRTC_WIN_DIR/$ninja" |
      grep -oE -- '-D[A-Za-z_][A-Za-z0-9_]*(=[^ ]+)?' || true
  done |
    grep -vE '^-D(CR_CLANG_REVISION|CR_XCODE_VERSION)(=|$)'
)"
mapfile -t define_args <<<"$defines"

# The generated headers build.rs gets from cxx-build, in the layout its #includes expect.
mkdir -p "$work/bridge/webrtc-sys/src"
for rs in "$WEBRTC_SYS"/src/*.rs; do
  grep -q 'cxx::bridge' "$rs" || continue
  "$CXXBRIDGE" "$rs" --header --cfg 'target_os="windows"' \
    >"$work/bridge/webrtc-sys/src/$(basename "$rs" .rs).rs.h"
done

include_args=(
  -I"$WEBRTC_SYS"
  -I"$WEBRTC_SYS/include"
  -I"$WEBRTC_WIN_DIR/include"
  -I"$WEBRTC_WIN_DIR/include/third_party/abseil-cpp"
  -I"$WEBRTC_WIN_DIR/include/third_party/libyuv/include"
  -I"$WEBRTC_WIN_DIR/include/third_party/libc++"
  -I"$WEBRTC_WIN_DIR/include/sdk/objc"
  -I"$WEBRTC_WIN_DIR/include/sdk/objc/base"
  -I"$CXX_CRATE_DIR"
  -I"$work/bridge"
)

sdk_args=(
  -imsvc "$XWIN_SDK/crt/include"
  -imsvc "$XWIN_SDK/sdk/include/ucrt"
  -imsvc "$XWIN_SDK/sdk/include/um"
  -imsvc "$XWIN_SDK/sdk/include/shared"
  -imsvc "$XWIN_SDK/sdk/include/winrt"
  -imsvc "$XWIN_SDK/sdk/include/cppwinrt"
)

# /W4 like cc's MSVC default. The suppressions are third-party only: libwebrtc's headers have
# unused parameters, cxx's generated headers unused helpers, and an upstream call is deprecated.
warn_args=(
  /W4 -Werror
  -Wno-unused-parameter
  -Wno-unused-function
  -Wno-nullability-completeness
  -Wno-deprecated-declarations
)

files=(
  src/mediafoundation/mediafoundation_common.cpp
  src/mediafoundation/mediafoundation_encoder_factory.cpp
  src/mediafoundation/mediafoundation_h264_encoder.cpp
  src/mediafoundation.cpp
  src/video_encoder_factory.cpp
)

status=0
for file in "${files[@]}"; do
  echo "== $file"
  if ! (cd "$WEBRTC_SYS" && "$CLANG_CL" --target=x86_64-pc-windows-msvc \
    /nologo /c /std:c++20 /EHsc \
    "${warn_args[@]}" "${sdk_args[@]}" "${include_args[@]}" \
    -DWEBRTC_APM_DEBUG_DUMP=0 -DLIVEKIT_TEST "${define_args[@]}" \
    /Fo"$work/$(basename "$file").obj" "$file"); then
    status=1
  fi
done

if [ "$status" -ne 0 ]; then
  die "the Media Foundation encoder does not compile for x86_64-pc-windows-msvc"
fi
echo "check-mediafoundation-msvc: OK (${#files[@]} files)"
