#!/usr/bin/env bash
# Build the Android debug APK, and test its bindings on the JVM, in the Android image, on the
# shared semaphore-test network.
#
#   native/scripts/android.sh
#
# Produces native/android/out/semaphore-android-debug.apk: the Jetpack Compose app over
# libsemaphore_mobile.so, which carries semaphore-core's UniFFI surface (crates/semaphore-ffi) and
# the real transports behind it (crates/semaphore-mobile, over crates/semaphore-net). Steps, all
# inside the container:
#
#   cargo ndk -t <each ABI> --platform 26 build -p semaphore-mobile --release
#   uniffi-bindgen generate --library --language kotlin <libsemaphore_mobile.so>
#   ./gradlew assembleDebug  (native/android)
#   the JVM tests: the same Kotlin bindings over a host build of libsemaphore_mobile.so, against
#   semaphore-fake-server on loopback, and the kit's tests and stories (./gradlew testDebugUnitTest)
#
# - On the shared semaphore-test network only. It creates and removes no network.
# - The image tag hashes the base tag, the Dockerfile and the uid, so a change rebuilds it and an
#   unchanged one never does.
# - The cargo registry, the per-checkout target directory, Gradle's caches and HOME are named
#   volumes (NATIVE_CARGO_CACHE and NATIVE_GRADLE_CACHE: another volume, or a host path, which CI
#   caches). HOME carries ~/.android/debug.keystore, so every build signs the APK with the same
#   debug key and a sideloaded update is not rejected for a changed signature.
# - The repo is mounted at its own path, so paths in output work on the host too.
# - ANDROID_ABIS is a comma-separated list of ABIs, arm64-v8a by default. The x86_64 emulator
#   needs `ANDROID_ABIS=x86_64` (native/scripts/android-device-test.sh asks for it), and the image
#   carries both Rust targets.
# - SEMAPHORE_LIVEKIT_PATCH=off builds the debug APK and runs the JVM tests without the LiveKit
#   patch (native/android/README.md, "LiveKit patch"), where its tests fail.
# - SEMAPHORE_SKIP_JVM_TESTS=1 builds the debug APK and fake-server without the JVM tests (no
#   testDebugUnitTest, no host libsemaphore_mobile.so). Off by default. For CI's emulator job
#   (native-android.yml), whose APK job runs them in the same workflow.
# - SEMAPHORE_STORY_CACHE_ONLY=1 keeps the kit's and the screens' test results, and no other
#   task's, in Gradle's build cache (caches/build-cache-1), so that they are FROM-CACHE while
#   nothing they read changes. (Converted libraries, artifact transforms, still go there too.) For CI's APK job, which saves that cache on main and restores it on pull requests.
#   The story PNGs under build/outputs are not restored.
#
# The release APK (native/docs/packaging.md, "Android release APK"):
#
#   native/scripts/android.sh --release <X.Y.Z> [--throwaway-key] [--expect-cert <file>]
#
# builds native/android/out/semaphore-chat-native-<X.Y.Z>-android-arm64.apk with
# ./gradlew assembleRelease, arm64-v8a only, versionName X.Y.Z and the versionCode
# scripts/android-version-code.sh derives. It skips the JVM tests (the debug build and its CI run
# them). Two containers:
#
#   1. the build (cargo, uniffi-bindgen, Gradle), as for the debug APK, makes the APK UNSIGNED and
#      never sees a key or a password: no ANDROID_* variable is passed into it;
#   2. the signing step, a fresh container with --network none that runs only the SDK's zipalign
#      (if needed), apksigner sign, apksigner verify --print-certs and aapt2 dump badging. The key
#      is ANDROID_KEYSTORE_BASE64 (a keystore, base64), ANDROID_KEYSTORE_PASSWORD,
#      ANDROID_KEY_ALIAS and ANDROID_KEY_PASSWORD, passed by name; the keystore is decoded into
#      that container's own tmpfs (/keys), never under the checkout, and deleted after signing.
#
# Without the key it stops, unless --throwaway-key asks for a key made in the signing container
# for this run and thrown away (a dry run, through the same signing step: the APK can't update a
# real install). --expect-cert also requires the signing certificate's SHA-256 to be the one in
# <file> (native/packaging/android-release-cert.sha256 for a real release).
set -euo pipefail

NATIVE_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ROOT="$(cd "$NATIVE_DIR/.." && pwd)"
HOST_UID="$(id -u)"
HOST_GID="$(id -g)"

if [ "${1:-}" != --inner ] && [ "${1:-}" != --sign ]; then
  # The base's name only: it is pulled or built below only if this image has to be built.
  base="$("$NATIVE_DIR/scripts/in-image.sh" --print-name)"
  # Everything the image is built from: the Dockerfile, the base, the ids it chowns to, and the
  # uniffi version it installs uniffi-bindgen at (read from Cargo.lock, as the Dockerfile does).
  # The whole lockfile isn't hashed: any other dependency change would rebuild the image for nothing.
  uniffi_version="$(sed -n '/^name = "uniffi"$/{n;s/^version = "\(.*\)"$/\1/p;q}' "$NATIVE_DIR/Cargo.lock")"
  tag="$( { cat "$NATIVE_DIR/docker/Dockerfile.android"; echo "$base"; echo "$HOST_UID";
            echo "$HOST_GID"; echo "uniffi=$uniffi_version"; } | sha256sum | cut -c1-12)"
  image="semaphore-native-android:$tag"

  # Prints the tag without pulling or building, for images layered on this one
  # (native/scripts/android-device-test.sh adds the emulator).
  if [ "${1:-}" = --print-name ]; then echo "$image"; exit 0; fi

  # shellcheck source=image-cache.sh
  . "$NATIVE_DIR/scripts/image-cache.sh"
  if ! native_image_fetch "$image"; then
    "$NATIVE_DIR/scripts/in-image.sh" --print-image >/dev/null
    echo "android: building $image (first use of this toolchain: JDK, SDK, NDK, Gradle) ..." >&2
    native_image_build "$image" -f "$NATIVE_DIR/docker/Dockerfile.android" \
      --build-arg "BASE=$base" \
      --build-arg "HOST_UID=$HOST_UID" \
      --build-arg "HOST_GID=$HOST_GID" \
      "$NATIVE_DIR"
  fi

  # Prints the image it would run, pulled or built first.
  if [ "${1:-}" = --print-image ]; then echo "$image"; exit 0; fi

  # A release build: check the arguments and the key before starting a container.
  release_env=()
  if [ "${1:-}" = --release ]; then
    "$NATIVE_DIR/scripts/android-version-code.sh" "${2:-}" >/dev/null
    release_version_outer="$2"
    throwaway=0
    args=("$1" "$2")
    rest=("${@:3}")
    while [ ${#rest[@]} -gt 0 ]; do
      case "${rest[0]}" in
        --throwaway-key) throwaway=1; args+=(--throwaway-key); rest=("${rest[@]:1}") ;;
        # Read here, where the file is (the container mounts only the checkout): comment lines
        # skipped, colons, spaces and case ignored, as keytool -list prints it.
        --expect-cert)
          [ -f "${rest[1]:-}" ] || { echo "android.sh: no expected-certificate file '${rest[1]:-}'" >&2; exit 1; }
          expected="$( { grep -v '^[[:space:]]*#' "${rest[1]}" || true; } | tr -d ' \t:\r\n' | tr 'A-F' 'a-f')"
          [[ "$expected" =~ ^[0-9a-f]{64}$ ]] \
            || { echo "android.sh: ${rest[1]} holds no SHA-256 certificate fingerprint (64 hex digits)" >&2; exit 1; }
          args+=(--expect-cert-sha256 "$expected"); rest=("${rest[@]:2}") ;;
        *) echo "android.sh: unknown release option ${rest[0]}" >&2; exit 1 ;;
      esac
    done
    set -- "${args[@]}"
    if [ "$throwaway" = 0 ]; then
      for name in ANDROID_KEYSTORE_BASE64 ANDROID_KEYSTORE_PASSWORD ANDROID_KEY_ALIAS ANDROID_KEY_PASSWORD; do
        [ -n "${!name:-}" ] || { echo "android.sh: --release needs $name set (or --throwaway-key for a dry run)" >&2; exit 1; }
      done
      # -e NAME without a value: Docker copies it from this environment, so no secret is on a
      # command line. Only the signing container gets them.
      release_env=(-e ANDROID_KEYSTORE_BASE64 -e ANDROID_KEYSTORE_PASSWORD -e ANDROID_KEY_ALIAS -e ANDROID_KEY_PASSWORD)
    fi
  elif [ -n "${1:-}" ]; then
    echo "android.sh: unknown argument $1 (usage: $0 [--release <X.Y.Z> [--throwaway-key] [--expect-cert <file>]])" >&2
    exit 1
  fi

  "$ROOT/scripts/test-net.sh" >/dev/null

  checkout="$(printf '%s' "$ROOT" | sha256sum | cut -c1-8)"
  build_args=("$@")
  # A release: the build container gets only --release <version>; the key options are the signing
  # step's.
  [ "${1:-}" = --release ] && build_args=(--release "$2")
  build() {
  docker run --rm --init \
    --name "native-android-build-$$" \
    --network semaphore-test \
    --user "$HOST_UID:$HOST_GID" \
    -v "$ROOT:$ROOT" \
    -v "$(native_cache_mount "${NATIVE_CARGO_CACHE:-semaphore-native-cargo}" /cache/cargo)" \
    -v "semaphore-native-target-android-$checkout:/cache/target" \
    -v "$(native_cache_mount "${NATIVE_GRADLE_CACHE:-semaphore-android-gradle}" /cache/gradle)" \
    -v semaphore-android-home:/cache/home \
    -e "CARGO_INCREMENTAL=${CARGO_INCREMENTAL:-0}" \
    -e "CI=${CI:-false}" \
    -e "ANDROID_ABIS=${ANDROID_ABIS:-arm64-v8a}" \
    -e "SEMAPHORE_UPDATE_FEED_URL=${SEMAPHORE_UPDATE_FEED_URL:-}" \
    -e "SEMAPHORE_UPDATE_PUBLIC_KEY=${SEMAPHORE_UPDATE_PUBLIC_KEY:-}" \
    -e "SEMAPHORE_UPDATE_CHECKS_IN_DEBUG=${SEMAPHORE_UPDATE_CHECKS_IN_DEBUG:-}" \
    -e "SEMAPHORE_LIVEKIT_PATCH=${SEMAPHORE_LIVEKIT_PATCH:-}" \
    -e "SEMAPHORE_SKIP_JVM_TESTS=${SEMAPHORE_SKIP_JVM_TESTS:-}" \
    -e "SEMAPHORE_STORY_CACHE_ONLY=${SEMAPHORE_STORY_CACHE_ONLY:-}" \
    -w "$NATIVE_DIR" \
    "$image" bash scripts/android.sh --inner "${build_args[@]}"
  }
  if [ "${1:-}" != --release ]; then
    build
    exit
  fi
  build
  # The signing step: no network, the checkout read-only apart from out/, and the key only in a
  # tmpfs owned by this user that disappears with the container.
  shift 2
  docker run --rm --init \
    --name "native-android-sign-$$" \
    --network none \
    --user "$HOST_UID:$HOST_GID" \
    --tmpfs "/keys:rw,noexec,nosuid,size=4m,mode=0700,uid=$HOST_UID,gid=$HOST_GID" \
    -e HOME=/keys \
    -v "$ROOT:$ROOT:ro" \
    -v "$NATIVE_DIR/android/out:$NATIVE_DIR/android/out" \
    "${release_env[@]}" \
    -w "$NATIVE_DIR" \
    "$image" bash scripts/android.sh --sign "$release_version_outer" "$@"
  exit
fi

# ----- inside the image -------------------------------------------------------

ANDROID_DIR="$NATIVE_DIR/android"
APP="$ANDROID_DIR/app"

# A test feed for the Android updater (native/docs/android-update-test.md): the URL, the test key
# (base64 of the raw 32 bytes) and whether a debug build may check. Empty means the release feed.
update_gradle_args=()
[ -n "${SEMAPHORE_UPDATE_FEED_URL:-}" ] && update_gradle_args+=("-Psemaphore.updateFeedUrl=$SEMAPHORE_UPDATE_FEED_URL")
[ -n "${SEMAPHORE_UPDATE_PUBLIC_KEY:-}" ] && update_gradle_args+=("-Psemaphore.updatePublicKey=$SEMAPHORE_UPDATE_PUBLIC_KEY")
[ "${SEMAPHORE_UPDATE_CHECKS_IN_DEBUG:-}" = 1 ] && update_gradle_args+=("-Psemaphore.updateChecksInDebug=true")

# A debug build with a version of its own, for the two-version update test
# (native/docs/android-update-test.md). The release path always names the release's version.
debug_version_args=()
if [ -z "${release_version:-}" ] && [ -n "${SEMAPHORE_ANDROID_VERSION_NAME:-}" ]; then
  debug_version_args+=("-Psemaphore.versionName=$SEMAPHORE_ANDROID_VERSION_NAME" \
    "-Psemaphore.versionCode=$("$NATIVE_DIR/scripts/android-version-code.sh" "$SEMAPHORE_ANDROID_VERSION_NAME")")
fi

# ----- the signing step (its own container, --network none) -------------------
if [ "${1:-}" = --sign ]; then
  release_version="$2"
  shift 2
  throwaway_key=0
  expected_cert=""
  while [ $# -gt 0 ]; do
    case "$1" in
      --throwaway-key) throwaway_key=1; shift ;;
      --expect-cert-sha256) expected_cert="$2"; shift 2 ;;
      *) echo "android.sh: unknown signing option $1" >&2; exit 1 ;;
    esac
  done
  version_code="$("$NATIVE_DIR/scripts/android-version-code.sh" "$release_version")"
  build_tools="$ANDROID_HOME/build-tools/35.0.0"
  unsigned="$ANDROID_DIR/out/semaphore-chat-native-$release_version-android-arm64-unsigned.apk"
  apk="$ANDROID_DIR/out/semaphore-chat-native-$release_version-android-arm64.apk"
  [ -f "$unsigned" ] || { echo "android.sh: no unsigned APK at $unsigned" >&2; exit 1; }
  keystore=/keys/release.keystore
  trap 'rm -f "$keystore" "$ANDROID_DIR/out/.aligned-$$.apk"' EXIT
  if [ "$throwaway_key" = 1 ]; then
    echo "=== throwaway signing key (a dry run: this APK can't update a real install)"
    ANDROID_KEYSTORE_PASSWORD="$(head -c 24 /dev/urandom | base64 | tr -d '/+=')"
    ANDROID_KEY_PASSWORD="$ANDROID_KEYSTORE_PASSWORD"
    ANDROID_KEY_ALIAS=throwaway
    export ANDROID_KEYSTORE_PASSWORD ANDROID_KEY_PASSWORD ANDROID_KEY_ALIAS
    keytool -genkeypair -noprompt -storetype PKCS12 -keystore "$keystore" \
      -alias "$ANDROID_KEY_ALIAS" -keyalg RSA -keysize 2048 -validity 2 \
      -dname "CN=Semaphore Chat throwaway release key" \
      -storepass:env ANDROID_KEYSTORE_PASSWORD -keypass:env ANDROID_KEY_PASSWORD 2>/dev/null
  else
    for name in ANDROID_KEYSTORE_BASE64 ANDROID_KEYSTORE_PASSWORD ANDROID_KEY_ALIAS ANDROID_KEY_PASSWORD; do
      [ -n "${!name:-}" ] || { echo "android.sh: $name is not set" >&2; exit 1; }
    done
    # printf is a builtin: the key never appears on a command line.
    printf '%s' "$ANDROID_KEYSTORE_BASE64" | base64 -d >"$keystore" \
      || { echo "android.sh: ANDROID_KEYSTORE_BASE64 is not base64" >&2; exit 1; }
    unset ANDROID_KEYSTORE_BASE64
  fi

  echo "=== zipalign"
  # Next to the APK (the /keys tmpfs is for the key alone and too small for an APK).
  aligned="$ANDROID_DIR/out/.aligned-$$.apk"
  if "$build_tools/zipalign" -c -P 16 4 "$unsigned" >/dev/null 2>&1; then
    echo "already aligned (4, native libraries on 16 KiB pages)"
    cp "$unsigned" "$aligned"
  else
    "$build_tools/zipalign" -f -P 16 4 "$unsigned" "$aligned"
    echo "aligned (4, native libraries on 16 KiB pages)"
  fi

  echo "=== apksigner sign"
  rm -f "$apk" "$apk.idsig"
  "$build_tools/apksigner" sign --ks "$keystore" --ks-key-alias "$ANDROID_KEY_ALIAS" \
    --ks-pass env:ANDROID_KEYSTORE_PASSWORD --key-pass env:ANDROID_KEY_PASSWORD \
    --v4-signing-enabled false --out "$apk" "$aligned"
  rm -f "$keystore" "$aligned" "$unsigned"
  unset ANDROID_KEYSTORE_PASSWORD ANDROID_KEY_PASSWORD
  echo "signed: $apk"

  echo "=== apksigner verify --print-certs"
  certs="$("$build_tools/apksigner" verify --verbose --print-certs "$apk")"
  printf '%s\n' "$certs" | grep -E '^Verified using|^Signer #1 certificate (DN|SHA-256)|^Number of signers'
  grep -qx 'Number of signers: 1' <<<"$certs" || { echo "android.sh: not exactly one signer" >&2; exit 1; }
  grep -qx 'Verified using v2 scheme (APK Signature Scheme v2): true' <<<"$certs" \
    || { echo "android.sh: no v2 signature" >&2; exit 1; }
  digest="$(sed -n 's/^Signer #1 certificate SHA-256 digest: \([0-9a-f]\{64\}\)$/\1/p' <<<"$certs")"
  [ -n "$digest" ] || { echo "android.sh: apksigner printed no certificate digest" >&2; exit 1; }
  if [ -n "$expected_cert" ]; then
    [ "$digest" = "$expected_cert" ] || {
      rm -f "$apk"
      echo "android.sh: signed by certificate $digest, not the expected release certificate $expected_cert" >&2
      exit 1
    }
    echo "certificate: the expected release certificate ($expected_cert)"
  fi

  echo "=== aapt2 dump badging"
  badging="$("$build_tools/aapt2" dump badging "$apk")"
  head -1 <<<"$badging"
  grep -E "^(native-code|minSdkVersion|targetSdkVersion):" <<<"$badging"
  grep -q "^package: name='app.semaphorechat.android' versionCode='$version_code' versionName='$release_version' " <<<"$badging" \
    || { echo "android.sh: the APK is not app.semaphorechat.android $release_version ($version_code)" >&2; exit 1; }
  grep -qx "native-code: 'arm64-v8a'" <<<"$badging" \
    || { echo "android.sh: the APK's native code is not arm64-v8a alone" >&2; exit 1; }
  if grep -q "^application-debuggable" <<<"$badging"; then
    echo "android.sh: the release APK is debuggable" >&2; exit 1
  fi
  echo "versionName $release_version, versionCode $version_code: as expected; not debuggable"
  echo
  echo "release APK: $apk"
  exit 0
fi

shift # --inner
release_version=""
if [ "${1:-}" = --release ]; then
  release_version="$2"
  shift 2
  [ $# -eq 0 ] || { echo "android.sh: the build takes no key options ($*): the signing step does" >&2; exit 1; }
  version_code="$("$NATIVE_DIR/scripts/android-version-code.sh" "$release_version")"
  # The phone build only: the APK is named for arm64.
  [ "${ANDROID_ABIS:-arm64-v8a}" = arm64-v8a ] \
    || { echo "android.sh: a release build is arm64-v8a only (ANDROID_ABIS=$ANDROID_ABIS)" >&2; exit 1; }
  echo "android.sh: release $release_version (versionCode $version_code)"
fi

# The ABIs to build, named as cargo-ndk names them: arm64-v8a is a phone, x86_64 the emulator
# (native/scripts/android-device-test.sh). Each has its Rust target in the image.
ANDROID_ABIS="${ANDROID_ABIS:-arm64-v8a}"
abis=()
triples=()
targets=()
for abi in ${ANDROID_ABIS//,/ }; do
  case "$abi" in
    arm64-v8a) triple=aarch64-linux-android ;;
    x86_64) triple=x86_64-linux-android ;;
    *) echo "android.sh: no Rust target for ABI $abi" >&2; exit 1 ;;
  esac
  abis+=("$abi")
  triples+=("$triple")
  targets+=(-t "$abi")
done
# uniffi-bindgen reads one built library's metadata; every ABI carries the same crates.
TARGET="${triples[0]}"
LIB="/cache/target/$TARGET/release/libsemaphore_mobile.so"

echo "=== cargo ndk build (${abis[*]}, release)"
# The workspace's release profile strips symbols (Cargo.toml), and uniffi-bindgen reads the FFI
# metadata out of the library's static symbol table, so this build keeps it: only debug
# information is stripped. The copy that ships is stripped to its dynamic symbols below.
export CARGO_PROFILE_RELEASE_STRIP=debuginfo
# The emulator test build (android-device-test.sh sets SEMAPHORE_MOBILE_TEST_SUPPORT=1) adds the
# tests' switch (`test-support`: allowPrivateMediaForTests); the APK that ships never has it.
mobile_features=()
if [ "${SEMAPHORE_MOBILE_TEST_SUPPORT:-}" = 1 ]; then
  mobile_features=(--features test-support)
  echo "android.sh: a test build (test-support), not for shipping"
fi
# Cleared first: a library left by a run for another ABI would otherwise ship in this APK too.
rm -rf "$APP/build/rustJniLibs"
cargo ndk "${targets[@]}" --platform 26 \
  -o "$APP/build/rustJniLibs" \
  build --locked -p semaphore-mobile --release "${mobile_features[@]}"

rm -rf "$APP/build/generated/uniffi"
echo "=== uniffi-bindgen (Kotlin)"
# Library mode writes every UniFFI crate in the library: uniffi.semaphore (semaphore-ffi) and
# uniffi.semaphore_mobile, both loading libsemaphore_mobile.so.
uniffi-bindgen generate --no-format --language kotlin \
  --out-dir "$APP/build/generated/uniffi" \
  --metadata-no-deps "$LIB"

if [ "${SEMAPHORE_MOBILE_TEST_SUPPORT:-}" != 1 ]; then
  echo "=== the tests' switch is not in the shipped library"
  if grep -rq 'allowPrivateMediaForTests\|allow_private_media_for_tests' "$APP/build/generated/uniffi"; then
    echo "android.sh: the shipped bindings name allowPrivateMediaForTests (test-support is on)" >&2
    exit 1
  fi
  echo "allowPrivateMediaForTests: absent from the bindings"
fi

# What the app loads needs nothing beyond the exported dynamic symbols.
ndk_bin="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin"
for abi in "${abis[@]}"; do
  shipped="$APP/build/rustJniLibs/$abi/libsemaphore_mobile.so"
  [ -f "$shipped" ] || { echo "android.sh: cargo ndk wrote no $abi library" >&2; exit 1; }
  # cargo ndk also copies semaphore-ffi's own cdylib. Its code is already inside
  # libsemaphore_mobile.so, and nothing loads it, so it must not ship: it is a second copy of core.
  rm -f "$APP/build/rustJniLibs/$abi/libsemaphore_ffi.so"
  "$ndk_bin/llvm-strip" --strip-unneeded "$shipped"

  echo "=== exported symbols ($abi)"
  # Both crates' UniFFI exports, and the JNI entry point NativeLib calls, in the one library.
  symbols="$("$ndk_bin/llvm-nm" -D --defined-only "$shipped")"
  for prefix in uniffi_semaphore_ffi_fn_ uniffi_semaphore_mobile_fn_; do
    count="$(printf '%s\n' "$symbols" | grep -c " T ${prefix}" || true)"
    echo "$prefix*: $count"
    [ "$count" -gt 0 ] || { echo "android.sh: no $prefix symbols in $shipped" >&2; exit 1; }
  done
  # Here-strings, not pipes: grep -q exits at the first match, and the writer's SIGPIPE would fail
  # the pipeline under pipefail.
  grep -q ' T Java_app_semaphorechat_android_NativeLib_nativeInit$' <<<"$symbols" \
    || { echo "android.sh: the JNI entry point is missing from $shipped" >&2; exit 1; }
  echo "Java_app_semaphorechat_android_NativeLib_nativeInit: present"
  if [ "${SEMAPHORE_MOBILE_TEST_SUPPORT:-}" != 1 ]; then
    ! grep -q 'allow_private_media_for_tests' <<<"$symbols" \
      || { echo "android.sh: $shipped exports the tests' switch" >&2; exit 1; }
    echo "allow_private_media_for_tests: not exported"
  fi
  # Every `external fun` the Kotlin bindings declare resolves in the shipped library.
  missing=0
  for name in $(grep -rhoE 'external fun [A-Za-z0-9_]+' "$APP/build/generated/uniffi" \
    | awk '{print $3}' | sort -u); do
    grep -q " T ${name}\$" <<<"$symbols" || { echo "missing: $name" >&2; missing=1; }
  done
  [ "$missing" = 0 ] || { echo "android.sh: bindings name symbols the library lacks" >&2; exit 1; }
  echo "every external fun in the bindings is exported: $(grep -rhoE 'external fun [A-Za-z0-9_]+' \
    "$APP/build/generated/uniffi" | sort -u | wc -l) symbols"
done

# What every APK must carry: the Rust library for each ABI (and not semaphore-ffi's second copy of
# core), the fonts and the licence notices.
check_apk() {
  echo
  echo "=== APK"
  ls -l "$apk"
  # One listing: grepping it twice from a pipe would end in SIGPIPE under pipefail.
  listing="$(unzip -l "$apk")"
  printf '%s\n' "$listing" | grep -E 'lib/.*\.so|classes'
  # The design system's fonts, and the notices they and the icons must ship with.
  local shipped resources file font
  if [ -z "$release_version" ]; then
    for shipped in res/font/figtree_wght.ttf res/font/figtree_italic_wght.ttf \
      res/font/bricolage_grotesque_wght.ttf; do
      grep -q " $shipped\$" <<<"$listing" || { echo "android.sh: $shipped is not in $apk" >&2; exit 1; }
      echo "$shipped: present"
    done
  else
    # A release build shortens resource paths (res/font/figtree_wght.ttf becomes res/y2.ttf), so
    # each font is found by its resource name in the resource table, then its file in the APK.
    resources="$("$ANDROID_HOME/build-tools/35.0.0/aapt2" dump resources "$apk")"
    for font in figtree_wght figtree_italic_wght bricolage_grotesque_wght; do
      file="$( { grep -A1 " font/$font\$" <<<"$resources" || true; } | sed -n 's/.*(file) \(res\/[^ ]*\.ttf\).*/\1/p')"
      [ -n "$file" ] && grep -q " $file\$" <<<"$listing" \
        || { echo "android.sh: font/$font is not in $apk" >&2; exit 1; }
      echo "font/$font: present ($file)"
    done
  fi
  grep -q " assets/open_source_licences.txt\$" <<<"$listing" \
    || { echo "android.sh: assets/open_source_licences.txt is not in $apk" >&2; exit 1; }
  echo "assets/open_source_licences.txt: present"
  for abi in "${abis[@]}"; do
    printf '%s\n' "$listing" | grep -q "lib/$abi/libsemaphore_mobile\.so" \
      || { echo "android.sh: lib/$abi/libsemaphore_mobile.so is not in $apk" >&2; exit 1; }
    if printf '%s\n' "$listing" | grep -q "lib/$abi/libsemaphore_ffi\.so"; then
      echo "android.sh: $apk ships lib/$abi/libsemaphore_ffi.so, a second copy of core" >&2
      exit 1
    fi
  done
}

# The release APK, unsigned: assembleRelease with no key in sight (the signing step is its own
# container; see the top of the file), then the contents checked.
release_build() {
  local apk_out
  cd "$ANDROID_DIR"
  echo "=== fonts"
  "$ROOT/design/fonts/fetch.sh" --check

  echo "=== gradle assembleRelease ($release_version, versionCode $version_code, unsigned)"
  ./gradlew --no-daemon --console=plain assembleRelease \
    -Psemaphore.abis="$ANDROID_ABIS" \
    -Psemaphore.versionName="$release_version" \
    -Psemaphore.versionCode="$version_code" \
    "${update_gradle_args[@]}"

  apk_out="$APP/build/outputs/apk/release/app-release-unsigned.apk"
  [ -f "$apk_out" ] || { echo "android.sh: no $apk_out" >&2; exit 1; }
  mkdir -p "$ANDROID_DIR/out"
  apk="$ANDROID_DIR/out/semaphore-chat-native-$release_version-android-arm64-unsigned.apk"
  rm -f "$ANDROID_DIR"/out/semaphore-chat-native-*-android-arm64*.apk*
  cp "$apk_out" "$apk"
  check_apk
}

if [ -n "$release_version" ]; then
  release_build
  exit 0
fi

# The fake server: for the JVM tests, and for android-device-test.sh's device.
# Its own build: `--bin` would also limit semaphore-mobile to binaries, of which it has none.
echo "=== semaphore-fake-server"
cargo build --locked -p semaphore-fake-server --bin fake-server

# SEMAPHORE_LIVEKIT_PATCH=off: the debug APK and the JVM tests on the SDK without the LiveKit patch
# (native/android/README.md, "LiveKit patch"), to see its tests fail without it.
livekit_patch_args=()
[ "${SEMAPHORE_LIVEKIT_PATCH:-}" = off ] && livekit_patch_args+=(-Psemaphore.livekitPatch=off)

if [ "${SEMAPHORE_SKIP_JVM_TESTS:-}" = 1 ]; then
  cd "$ANDROID_DIR"
  echo "=== fonts"
  "$ROOT/design/fonts/fetch.sh" --check

  echo "=== gradle assembleDebug (SEMAPHORE_SKIP_JVM_TESTS=1: the JVM tests do not run)"
  ./gradlew --no-daemon --console=plain assembleDebug \
    -Psemaphore.abis="$ANDROID_ABIS" \
    "${update_gradle_args[@]}" "${debug_version_args[@]}" "${livekit_patch_args[@]}"
else
  echo "=== host build for the JVM test"
  # The same library for this machine, to talk to the fake server built above.
  # With the tests' switch: the JVM tests call it straight through JNA,
  # since the bindings, made from the shipped library above, don't name it.
  cargo build --locked -p semaphore-mobile --lib --features test-support
  [ -f /cache/target/debug/libsemaphore_mobile.so ] \
    || { echo "android.sh: no host libsemaphore_mobile.so" >&2; exit 1; }
  HOST_LIB_DIR=/cache/target/debug
  FAKE_LOG="$(mktemp)"
  /cache/target/debug/fake-server --scenario showcase --port 0 >"$FAKE_LOG" 2>&1 &
  fake_pid=$!
  trap 'kill "$fake_pid" 2>/dev/null || true; rm -f "$FAKE_LOG"' EXIT
  fake_url=""
  for _ in $(seq 1 300); do
    fake_url="$(grep -oE 'listening on http://[0-9.:]+' "$FAKE_LOG" | awk '{print $3}' || true)"
    [ -n "$fake_url" ] && break
    kill -0 "$fake_pid" 2>/dev/null || { cat "$FAKE_LOG" >&2; echo "android.sh: fake-server exited" >&2; exit 1; }
    sleep 0.1
  done
  [ -n "$fake_url" ] || { cat "$FAKE_LOG" >&2; echo "android.sh: fake-server never listened" >&2; exit 1; }
  echo "fake-server: $fake_url"
  # The scenario's ids as the fake server serves them (semaphore-fake-server's entity_uuid).
  entity() {
    python3 -c 'import sys, uuid; print(uuid.uuid5(uuid.UUID(int=0x5e3a9b0e000040008000656e74697479), sys.argv[1]))' "$1"
  }

  cd "$ANDROID_DIR"
  echo "=== fonts"
  "$ROOT/design/fonts/fetch.sh" --check

  # Every other task (and the app's tests, which load a library Gradle doesn't see as an input)
  # stays out of the build cache.
  story_cache_args=()
  if [ "${SEMAPHORE_STORY_CACHE_ONLY:-}" = 1 ]; then
    story_cache_init="$(mktemp --suffix=.gradle)"
    cat >"$story_cache_init" <<'GRADLE'
allprojects {
    tasks.configureEach { task ->
        if (!(task.path in [':kit:testDebugUnitTest', ':screens:testDebugUnitTest'])) {
            task.outputs.doNotCacheIf('only the story tests are cached') { true }
        }
    }
}
GRADLE
    story_cache_args=(--init-script "$story_cache_init")
  fi

  echo "=== gradle assembleDebug testDebugUnitTest"
  ./gradlew --no-daemon --console=plain assembleDebug testDebugUnitTest "${story_cache_args[@]}" \
    -Psemaphore.abis="$ANDROID_ABIS" \
    -Psemaphore.hostLibDir="$HOST_LIB_DIR" \
    -Psemaphore.fakeServer="$fake_url" \
    -Psemaphore.channelId="$(entity cc-general)" \
    -Psemaphore.authorId="$(entity u-priya)" \
    "${update_gradle_args[@]}" "${debug_version_args[@]}" "${livekit_patch_args[@]}"

  # The app's JVM tests (the bindings, the palette through the FFI, the app flow on the fake server),
  # the kit's and the screens' (their unit tests and every screenshot story, under Robolectric).
  python3 - "$APP/build/test-results/testDebugUnitTest" "$ANDROID_DIR/kit/build/test-results/testDebugUnitTest" \
    "$ANDROID_DIR/screens/build/test-results/testDebugUnitTest" <<'PY'
import glob, sys, xml.etree.ElementTree as ET
tests = failures = skipped = 0
for path in [p for d in sys.argv[1:] for p in glob.glob(d + "/*.xml")]:
    suite = ET.parse(path).getroot()
    tests += int(suite.get("tests")); skipped += int(suite.get("skipped"))
    failures += int(suite.get("failures")) + int(suite.get("errors"))
print(f"JVM tests: {tests} run, {failures} failed, {skipped} skipped")
sys.exit(1 if failures or skipped or not tests else 0)
PY
fi

mkdir -p "$ANDROID_DIR/out"
# The default ABI set is the sideloadable APK (a phone is arm64-v8a); any other set gets the ABIs in
# its name, so the emulator's x86_64-only build never replaces the one for a phone.
if [ "$ANDROID_ABIS" = arm64-v8a ]; then
  apk="$ANDROID_DIR/out/semaphore-android-debug.apk"
else
  apk="$ANDROID_DIR/out/semaphore-android-debug-${ANDROID_ABIS//,/-}.apk"
fi
cp "$APP/build/outputs/apk/debug/app-debug.apk" "$apk"

check_apk
