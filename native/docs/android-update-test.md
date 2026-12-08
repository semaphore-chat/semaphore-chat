# Testing the Android updater by hand

The updater downloads a signed release APK and installs it through Android's PackageInstaller.
The JVM tests cover the state machine, the size and SHA-256 checks, and the install-failure words;
nothing in them runs an install. This is the end-to-end run to do on a phone (or an emulator) with
a throwaway feed key and the debug signing key, through the same code the release build runs.

An automated emulator run is not wired yet: the instrumented suite
(`native/scripts/android-device-test.sh`) has no update test, and release builds are arm64-only
(`android.sh --release` refuses another `ANDROID_ABIS`), while the emulator image is x86_64. The
steps below use a real phone. The feed's Ed25519 key is throwaway; never point a test feed at the
release key.

## 1. Two versions signed with the same key

Debug builds are signed with the debug keystore kept in the `semaphore-android-home` Docker
volume, so every build from this checkout uses the same key (the one property the update needs).
The debug build also allows cleartext HTTP, which is what lets the test feed sit on loopback. A
debug build checks only when it is built with `SEMAPHORE_UPDATE_CHECKS_IN_DEBUG=1`.

Build 0.0.1 and 0.0.2 with the test feed below compiled in:

```bash
# The test feed's Ed25519 key; the app is given its public half.
openssl genpkey -algorithm ed25519 -out update-test.pem
export SEMAPHORE_UPDATE_PUBLIC_KEY="$(openssl pkey -in update-test.pem -pubout -outform DER | tail -c 32 | base64 -w0)"

export ANDROID_ABIS=arm64-v8a          # x86_64 for an emulator
export SEMAPHORE_UPDATE_CHECKS_IN_DEBUG=1
export SEMAPHORE_UPDATE_FEED_URL=http://127.0.0.1:8000/latest.json

SEMAPHORE_ANDROID_VERSION_NAME=0.0.1 native/scripts/android.sh
cp native/android/out/semaphore-android-debug.apk /tmp/update-test-0.0.1.apk

SEMAPHORE_ANDROID_VERSION_NAME=0.0.2 native/scripts/android.sh
cp native/android/out/semaphore-android-debug.apk /tmp/update-test-0.0.2.apk
```

`android.sh` forwards `SEMAPHORE_UPDATE_FEED_URL`, `SEMAPHORE_UPDATE_PUBLIC_KEY` and
`SEMAPHORE_UPDATE_CHECKS_IN_DEBUG` into the build container, and names the debug build's version.
The public key is base64 of the raw 32 Ed25519 bytes (a PEM works too). Remove the three
`SEMAPHORE_UPDATE_*` variables for a normal build. Never use a real key here.

For a real release build the same override variables exist, and the download must be HTTPS (a
release build keeps Android's cleartext policy, and the feed check itself is already HTTPS-only
outside loopback). The release APK is always arm64-only.

## 2. A feed signed with a throwaway Ed25519 key

```bash
openssl pkey -in update-test.pem -pubout -out update-test.pub.pem
pub="$(openssl pkey -in update-test.pem -pubout -outform DER | tail -c 32 | base64 -w0)"
echo "SEMAPHORE_UPDATE_PUBLIC_KEY=$pub"   # what the app was built with

mkdir -p /tmp/update-feed
cp /tmp/update-test-0.0.2.apk /tmp/update-feed/semaphore-chat-native-0.0.2-android-arm64.apk
sha="$(sha256sum /tmp/update-feed/semaphore-chat-native-0.0.2-android-arm64.apk | cut -d' ' -f1)"
size="$(stat -c%s /tmp/update-feed/semaphore-chat-native-0.0.2-android-arm64.apk)"
cat > /tmp/update-feed/latest.json <<EOF
{
  "version": "0.0.2",
  "notes_url": "https://example.org/releases/tag/v0.0.2",
  "artifacts": [
    {
      "kind": "apk",
      "arch": "arm64",
      "url": "http://127.0.0.1:8000/semaphore-chat-native-0.0.2-android-arm64.apk",
      "sha256": "$sha",
      "size": $size
    }
  ]
}
EOF
native/scripts/manifest-signature.sh sign update-test.pem /tmp/update-feed/latest.json
```

If you built for an emulator, change the artifact's `"arch"` to `"x86_64"` (the URL's file name
does not matter). Serve it and give the device the host's loopback port:

```bash
(cd /tmp/update-feed && python3 -m http.server 8000)
adb reverse tcp:8000 tcp:8000
curl -s http://127.0.0.1:8000/latest.json >/dev/null && echo feed reachable
```

The feed must be signed: the URL is loopback, but a public key is set, so the app requires the
signature (the same policy as the desktop updater). `latest.json.sig` must be next to it.

## 3. Install the old version and watch it update

```bash
adb uninstall app.semaphorechat.android || true
adb install /tmp/update-test-0.0.1.apk
```

Open the app. Within a launch:

1. The signed feed is checked (the controller checks at launch and at most every six hours).
2. "Update available (0.0.2)" appears as a row over the screen; Settings → Updates says the same.
3. Press Update. The first time Android has not granted "install unknown apps", so the app explains
   and opens this app's page in Settings. Turn **Allow from this source** on and come back; the
   download continues by itself.
4. The row shows the download percentage, then "Checking the downloaded update…", then installs.
   On Android 12 and later the session asks for no user action; on Android 8–11 Android shows its
   own confirmation.
5. After the install the app is 0.0.2 (Settings → Updates is back to Idle; the version is in the
   system's App info page). The downloaded file is gone from the app's cache.

Check the failure paths too:

- **Bad signature:** edit a byte in the served `latest.json` (or replace `latest.json.sig` with
  another key's). The row says the feed's signature doesn't match a trusted key; nothing is
  downloaded. Restore the good pair to continue.
- **Bad APK:** put a different file with the old name in `/tmp/update-feed` without changing the
  manifest. The download then fails the size or SHA-256 check, the file is deleted, and the row
  says the downloaded update isn't the file the feed signed.
- **Wrong signing key:** build 0.0.2 after deleting the `semaphore-android-home` volume, so it
  is signed by a new debug key, or install a release APK over the debug one. Android refuses the
  install; the row names the signature mismatch and points at uninstalling and installing from
  the release page.
- **Updates off:** Settings → Updates → "Check for updates automatically" off, then reopen the
  app: no automatic check (Check now still works).

## 4. What only a real release can prove

The release pipeline signs with the committed certificate, publishes `native-latest.json` with
`kind: apk, arch: arm64` to the versioned release, and moves `native-preview-feed` after the
release is published. The steps above use a throwaway key and a hand-served feed. Still to be
observed once with the real key: an installed release APK updating itself from the real
`native-preview-feed` over HTTPS, on a phone whose app has the install permission, and that a
phone with a debug or Obtainium-installed copy does not race it.
