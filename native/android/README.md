# Semaphore Chat for Android

The native Android client (epic #848): a Jetpack Compose app over the client core in
`native/crates/semaphore-core`. The app loads one native library, `libsemaphore_mobile.so`
(`native/crates/semaphore-mobile`), which carries the core's UniFFI surface
(`native/crates/semaphore-ffi`) and the real transports behind it (`native/crates/semaphore-net`).
It connects to a server, signs in (and restores the session next start), shows the communities
and their channels, reads and writes in a text channel (attachments, mentions, live messages,
the typing line and "Jump to latest"), notifies (UnifiedPush, or a connection service), joins voice
with video, shows other people's screen shares, and has the inbox: direct messages and group conversations beside the
mentions (All / Messages / Mentions), each conversation a chat over the inbox (D10 PR 1).

The app is licensed AGPL-3.0-only, like the rest of the workspace: see `LICENSE.md` at the
repository root.

## Build

```
native/scripts/android.sh
```

Everything runs in Docker; nothing is installed on the host. The script builds (or reuses) the
Android image from `native/docker/Dockerfile.android`, layered on the pinned native build image,
and inside it:

1. `cargo ndk -t <each ABI> --platform 26 build --locked -p semaphore-mobile --release`, for
   `arm64-v8a` alone unless `ANDROID_ABIS` names others (`ANDROID_ABIS=arm64-v8a,x86_64`, or
   `ANDROID_ABIS=x86_64` for the emulator; the image has the Rust targets for both)
2. `uniffi-bindgen generate --language kotlin` over the resulting `libsemaphore_mobile.so`, in
   library mode, which writes both crates' Kotlin: `uniffi.semaphore` (the core) and
   `uniffi.semaphore_mobile` (`start`, `MobileHost`, `SecretStore`)
3. a symbol check, per ABI: both crates' exports, the JNI entry point and every `external fun`
   the bindings declare are in the shipped library
4. the JVM test (`app/src/test`): a host build of `libsemaphore_mobile.so` and the generated
   bindings, against `semaphore-fake-server` on loopback, signing in, hearing a live message,
   going through suspend, resume and a network loss, and restoring the session on a second start
5. `./gradlew assembleDebug testDebugUnitTest` in this directory

Both the generated Kotlin and the `.so` files are written under `app/build/`, which is not source:
`app/build/generated/uniffi` and `app/build/rustJniLibs` are source directories of the `app`
module (see `app/build.gradle.kts`).

Caches are Docker volumes, so a rebuild is fast and none of it lands in the checkout:

|Volume|What it holds|
|---|---|
|`semaphore-native-cargo`|the cargo registry|
|`semaphore-native-target-android-<checkout>`|cargo's target directory for this checkout|
|`semaphore-android-gradle`|Gradle's distribution and dependency caches|
|`semaphore-android-home`|`HOME`, and with it `~/.android/debug.keystore`|

The debug keystore lives in that last volume on purpose: a keystore regenerated per build signs
every APK with a different key, and Android then refuses to install an update over an installed
copy (`INSTALL_FAILED_UPDATE_INCOMPATIBLE`). Remove the volumes to start from scratch:

```
docker volume rm semaphore-android-gradle semaphore-android-home
```

`NATIVE_CARGO_CACHE` and `NATIVE_GRADLE_CACHE` replace the first and third with another volume or
a host path. CI points them at directories it restores with `actions/cache`, and pulls the images
from GHCR by their content-hash tag (`native/scripts/image-cache.sh`, #887) before building any.

## TLS

`semaphore-net` builds its TLS client with rustls-platform-verifier, which on Android reads the
system trust store through the JVM. That needs two pieces outside Rust, both in place already:

- the crate's Kotlin component, `org.rustls:rustls-platform-verifier`, from the Maven
  repository named in its README (`settings.gradle.kts`); `app/build.gradle.kts` reads its
  version from `../Cargo.lock` so it can never disagree with the Rust crate;
- an initialisation call carrying the JVM and an application `Context`. `SemaphoreApp` (the
  `Application`, so any process start) calls `NativeLib.init` (idempotent), which loads `libsemaphore_mobile.so` and calls its JNI entry point, which calls
  `semaphore_net::init_android`, before the core is built.

On the device, `DeviceCoreTest` (`app/src/androidTest`) proves both halves of that:

- `NativeLib.init` runs: the library loads, the JNI entry point is there, and
  `rustls-platform-verifier` accepts the JVM and `Context` it is given;
- a self-signed certificate is refused: the core signs in to an HTTPS server the script starts
  with a locally generated certificate (its name, `IP:10.0.2.2`, matches, so trust is the only
  reason left to refuse it), and the request fails as a transport error. The script then checks
  the test's saved logcat for the verifier's `UnknownIssuer`. The test
  reads that same certificate over JSSE first (trusting everything), and compares its SHA-256
  with the fingerprint the script computed, so a plain connection failure cannot pass for a
  refused one;
- a certificate the platform store trusts is accepted: the core signs in to `https://dl.google.com`
  (a host the run's own downloads need), the TLS handshake completes and the request comes back
  as something other than a transport error, or a failure before any handshake (TLS not
  initialised, trust store unreadable). Nothing is asserted about the host's body. The JSSE
  pre-check is retried three times. That needs outbound HTTPS from the emulator container.

Not proven: that a *locally installed* CA (a self-hoster's private CA in the device's trust
store) is trusted, since the test does not write to the emulator's trust store; and the
certificate is checked against the platform's store only, as the app configures no network
security config.

Cleartext `http://` servers work too: Android's cleartext policy governs the platform's HTTP
stacks, and the core's requests go through rustls and reqwest in Rust.

## The core on Android

- `SemaphoreHost` starts the core once per process (`semaphore_mobile::start`) on
  `Dispatchers.Default`, with an `AppModel` over it that restores the session on the server
  signed in to last (semaphore-mobile remembers it in `data_dir`).
- Core events go into an unbounded channel (`EventPipe`) and nothing else: they arrive on whatever
  thread changed core state. `CoreStore` drains each burst on a background coroutine and re-reads
  core's views into `StateFlow`s of the screens' models (`screens/.../Models.kt`).
- `AppModel` holds the screen stack (`Navigator`, hand-rolled: the session replaces it, taps push,
  Back pops; an open sheet takes Back first), the connect and sign-in forms, and the last community
  per server (`last-community` in `noBackupFilesDir`).
- Await uniffi's `suspend` functions on a dispatcher that dispatches (Default, IO, Main), never one
  that resumes inline: the resumption comes through a JNA callback on a Tokio worker, and running
  the next poll inside it makes JNA's detach abort the process.
- Lifecycle: `MainActivity.onStop` (not for a rotation) suspends the core, then waits up to
  300 ms for the secret store to finish its queued writes, while Android still counts the app as
  visible; `onStart` resumes it and re-reads the core's views. Both are recorded before the core
  exists, so a core that finishes starting in the background starts suspended. A default-network
  callback maps onto `network_changed`.
- `NativeLib.init` installs the shared Rust logger over `<filesDir>/logs`: rotating, redacted
  `semaphore.log`/`voice.log` files plus logcat (tag `semaphore`) for the library's records and
  panics. Kotlin's `AppLog` mirrors `android.util.Log` to logcat and forwards to that logger under
  `semaphore_android::<Tag>`. Settings > About has the 24-hour "Debug logging" switch and "Export
  logs", which writes one zip under `cache/logs-export` and shares it read-only through the
  FileProvider; logs never leave the device unless the person shares them. A secret store that
  fails is logged at error level once, and `MobileHost.secretStoreFailure()` says so: the session
  then won't survive a restart.
- `KeystoreSecretStore` keeps secrets as AES-256-GCM files under `noBackupFilesDir`, sealed with
  a non-exportable Android Keystore key; `save` is durable when it returns (temp file, fsync,
  rename, fsync of the directory), because a rotated refresh token lost to a crash ends the
  session. A temporary Android Keystore error no longer signs you out.
  It needs a device, so the JVM test uses an in-memory store and `DeviceCoreTest` takes
  the Keystore store through its paces: round trip, a new instance over the same directory,
  delete, and a file renamed to another key must not decrypt.
- Permissions: `INTERNET` and `ACCESS_NETWORK_STATE`, both granted at install.

Once a minified release build type exists (R8 is off today), it needs the keep rule upstream's
README asks for, or the verifier's Kotlin classes are stripped:
`-keep, includedescriptorclasses class org.rustls.platformverifier.** { *; }`

## Design tokens and icons

`kit/src/main/java/app/semaphorechat/android/design/Tokens.kt` and `Icons.kt` are generated for
this client the same way as the web and desktop clients' files: `python3
design/gen/gen_tokens.py` renders them from `design/tokens.json`, `design/colour.json` and
`design/icons/`. Do not edit them by hand; change the source or the generator and re-run it. CI
runs the generator's `--check` and fails when a copy is stale.

## The Compose kit

`kit/` is a library module with the design system for Compose: `SemaphoreTheme`, the touch
density, the fonts and the components (Text, Button, IconButton, TextField, ListRow, Avatar,
Spinner, Alert, Island, Card, Icon), with the web kit's names and options. It never sees the Rust
core: the app derives the palette through the FFI (`derivePalette`, `CoreTheme.kt`) and hands the
kit a `KitPalette`.

- **Fonts:** Figtree and Bricolage Grotesque from `design/fonts/` (pinned and hash-checked there),
  copied into the kit's font resources at build time. Their licence and the icons' ship in the
  APK as `assets/open_source_licences.txt`.
- **Chat pieces:** `kit/.../kit/chat/` has the web chat kit's read side: `MessageText` (drawn
  from pre-cut pieces), `MessageRow`, `MessageQuote`, `DayDivider`, `TypingLine` and
  `JumpToLatest`. Their rules come from Rust through the FFI, not a Kotlin copy:
  `message_pieces` cuts a message's text at core's UTF-8 byte offsets and checks each link with
  `semaphore_core::links::check_link` (a link draws its checked label, a lookalike host as
  punycode; a refused one is plain text), and `typing_text` and `jump_text` are
  `semaphore_design::chat`'s. `LinkOpener` opens only the address `check_link` returns.
- **Screens:** `screens/` is a library module with the app's screens (connect, sign-in, start,
  the phone Lounge with the dock and the "All communities" sheet, a channel's chat), fed plain
  Kotlin models, so they render without the core. Their stories (`ScreenStories.kt`,
  `ChatStories.kt`, `screen-*`) render like the kit's.
- **Live chat:** `CoreStore` hands core's `MessagesChanged` list changes, in order, to one
  `ConversationStore` per conversation, which applies them to its rows and publishes one
  `ChatModel` per burst. The list is a reversed `LazyColumn` keyed by core's row `seq`, so a page
  of older rows lands above what is read without moving it; its scroll state lives in the store,
  so it survives leaving the channel and a rotation. Core re-syncs the open conversation after a
  reconnect or a resume and sends the changes like any others.
- **Stories:** `kit/src/test/.../stories/KitStories.kt`. `KitStoryShotsTest` renders every story
  under Robolectric (native graphics, SDK 34) at two phone sizes in four themes (light and dark,
  violet and amber, palettes from `design/vectors/colour.json`). `native/scripts/android.sh` runs
  them with the other JVM tests; `native/scripts/android-ui-review.sh` renders them on a base and
  on the working tree and reports what changed.

## Where the APK lands

`native/android/out/semaphore-android-debug.apk` (gitignored) for the default ABI set, arm64-v8a:
the one to sideload. Any other `ANDROID_ABIS` writes `semaphore-android-debug-<abis>.apk` beside
it (`ANDROID_ABIS=x86_64` gives `semaphore-android-debug-x86_64.apk`, the emulator's, which a phone
refuses), so the device test never replaces the sideloadable file. To see what is in it:

```
unzip -l native/android/out/semaphore-android-debug.apk | grep -E 'lib/.*\.so|classes'
```

It contains `lib/arm64-v8a/libsemaphore_mobile.so` (the core and its transports),
`lib/arm64-v8a/libjnidispatch.so` (JNA), `lib/arm64-v8a/liblivekit_ffi.so` and
`lib/arm64-v8a/liblkjingle_peerconnection_so.so` (the LiveKit SDK and its WebRTC), plus the app's
`classes*.dex`.

`native/scripts/android.sh` builds arm64-v8a alone by default. `rust-toolchain.toml` installs
`aarch64-linux-android` because the shared base image is also every other native tool; the Android
image adds `x86_64-linux-android` itself (`Dockerfile.android`), and `ANDROID_ABIS` picks which
ABIs cargo-ndk builds and `abiFilters` ships. The emulator's test passes `x86_64`
(`native/scripts/android-device-test.sh`, below).

## Push (UnifiedPush)

Notifications arrive through any UnifiedPush distributor the user installed (ntfy or another),
with no Play Services, no Firebase and no central service: the distributor gives the app a Web Push
endpoint, the app registers it with the server through core's `push_subscribe`, and the server
encrypts each notification to the connector's P-256 key (`aes128gcm`, RFC 8291).

- `PushMode.decide` is pure: push only when signed in, notifications allowed, the server has a
  VAPID key, a distributor is installed, the saved one is still installed, and the server accepted
  the subscription. Anything else keeps `ConnectionService` (the socket) as delivery, so there is
  no stretch with neither. With several distributors and none saved, `MainActivity` asks the
  connector to use the current or default one; the registrar saves a distributor on its own only
  when the device has exactly one.
- `PushRegistrar` registers idempotently on each foreground, subscribes endpoints (a cold
  process's endpoint waits in SharedPreferences until the next start), replaces a changed endpoint
  and unsubscribes the old one, and on sign-out unsubscribes before the session ends and then
  unregisters from the distributor. It also keeps the accepted endpoint's keys and posts it again
  on every foreground: the server forgets subscriptions (its own cleanup, a sign-out elsewhere, a
  revocation), and its upsert re-assigns the endpoint to the signed-in user. A 4xx reply clears
  the accepted endpoint so `PushMode` falls back to the socket; a network error keeps it for the
  next foreground. Endpoints are logged by host only.
- Push is delivered only while a signed-in session owns it: `PrefsPushStore` records the server
  origin and user when `SignedIn` is seen, and `SemaphorePushService` drops a payload when there
  is no owner. A real session end (not the signed-out read at a cold start) clears the owner, the
  stored subscription and the connector's registration.
- While the user is active on another connection, the server suppresses pushes (backend
  presence), exactly as it does for the web PWA: push is the delivery for when no other client is
  present, not a duplicate notification on every device.
- `SemaphorePushService` uses the connector's decrypted bytes through `from_push_payload` and posts
  the same `NotificationPlan` as the socket (channel, lock-screen privacy, tap). It needs no core
  and no network. The payload cannot carry the user's settings, so `CoreStore` caches
  `notification_settings().play_sound` whenever it loads, and a sound-off user gets the push
  silently.
- `onUnregistered` and `onRegistrationFailed` clear the accepted endpoint; in the foreground
  `PushController` re-evaluates delivery at once (which starts `ConnectionService`), and from the
  background the socket starts at the next foreground. A failed registration keeps the saved
  distributor (`NETWORK`, `INTERNAL_ERROR`, and `ACTION_REQUIRED`, where the person has something
  to do in that app), except for `VAPID_REQUIRED`: we always send the key, so that app can't take
  our request. Nothing is registered in answer to a failure; the next try is the connection coming
  up while the background connection stands in, or the app being opened.
- Settings > Notifications says how notifications arrive, in Element X's shape: "Push notifications
  are on (via ntfy)", "Using a background connection" and why (no distributor, no push key on the
  server, several distributors and none chosen, setup not finished), or "Notifications are off for
  this app". All of it comes from `PushFacts` (`PushDiagnostics.kt`), whose mode is
  `PushMode.decide`'s, so the words can never disagree with the delivery.
- "Set up push notifications" is a guide: get ntfy (an installed F-Droid client, else any app store,
  else F-Droid's web page), open it once, come back. It re-reads on every resume and every 2 s while
  registration runs, and shows done by itself. With several distributors it lists them to pick from;
  picking one unregisters the old one and registers again.
- "Troubleshoot notifications" runs the checks in order (permission, message channels, battery
  optimisation for the background connection only, a distributor installed and chosen, the server's
  VAPID key, the server accepted this phone), each with a Fix where one exists. Battery optimisation
  is a warning, never a failure; its fix is the system's exemption dialog
  (`REQUEST_IGNORE_BATTERY_OPTIMIZATIONS`: the app ships through GitHub releases, with no store
  listing to object). "Send test" calls core's `push_test` (`POST /api/push/test`) and waits up to
  30 s for the push to come back through the distributor (`PushTestProbe`, set by
  `SemaphorePushService` for a `PushPayload::Test`); the backend sends it to every subscription the
  user has, so their other devices get it too. On the background connection the server cannot send
  a test over the socket, so the app posts a local notification on the same channel instead and
  says so.
- A sign-out is `core.signOut()`: the server drops the session's subscriptions, and the ended
  session (`PushController.sessionEnded`) unregisters from the distributor and clears the store.

## Uploads after leaving the app

While something you sent is unfinished, core stays connected, push mode included (`UploadWatch`
over core's `outgoing()`, `HostLifecycle.sending`). Files also start `UploadService`, a `dataSync`
foreground service, as the app leaves the screen; its "Uploads" notification shows the total
progress and a Cancel. It ends when nothing is on its way. A send with no file keeps the socket for
at most 15 s and shows nothing. A send the composer is still preparing (it may first be reading the
newest messages) counts too, for at most 2 minutes, and if it fails after you left, a notification
says so and the draft is back in the composer. Cancel drops the files the notification counts; one
that had already failed stays on its message for Retry.

A file that can't be sent leaves a notification that opens its conversation: at once when the
server refuses it, after 10 s for an error core would call retryable (the network's loss is reported
after the socket's error), and after 10 minutes with no network. Android 15 gives `dataSync`
services 6 hours a day; past that, or when Android refuses to start the service (Android 12+, with
the app in the background), the notification says "Upload paused" until the app is opened.
If Android ends the process (or Stop is pressed in its active apps panel), the upload is lost.

## The instrumented test, on the emulator

```
native/scripts/android-device-test.sh
```

Docker-only as well, and on the same `semaphore-test` network. It builds
`semaphore-native-android-emulator` from `native/docker/Dockerfile.android-emulator` — the Android
image plus the pinned emulator and Android 14's AOSP (`default`, no Google APIs, no Play Store)
x86_64 system image — and runs one container on it, as the host user, with `--device /dev/kvm`:

1. `ANDROID_ABIS=x86_64 android.sh --inner`: the x86_64 libraries, the bindings, the debug APK and
   the JVM test, as usual (the connected task then builds the instrumented test APK itself);
2. an AVD, and the emulator headless (`-no-window -no-audio -gpu swiftshader_indirect`), started
   before the build so the boot overlaps it;
3. `semaphore-fake-server` on `127.0.0.1:18080` and a self-signed HTTPS server on
   `127.0.0.1:18443`, both in the same container as the emulator;
4. `adb wait-for-device`, then `sys.boot_completed`, then `./gradlew connectedDebugAndroidTest`,
   with the addresses and the certificate's fingerprint as instrumentation arguments
   (`-Pandroid.testInstrumentationRunnerArguments.*`);
5. the results, one line per test, and a count that fails the script on any failure, any skip or
   no tests at all.

**What a pull request runs.** Every test except the `@StressTest` loops and, with
`SEMAPHORE_PR_DEVICE_TESTS=1` (CI sets it on pull requests), the `@MainOnly` ones: tests whose
behaviour a JVM test covers too, named beside each mark. A new test is unmarked, so it runs on pull
requests; mark it only if a JVM test covers the whole of what it checks. Pushes to main and manual
runs of the workflow run them all. So does a pull request that changes `androidTest`,
`android-device-test.sh` or `native-android.yml`, or one with the `e2e-full` label (read when a run
starts: push again after adding it). A failed run on main opens or comments on the issue "Native
Android checks fail on main".

`DeviceLargeUploadTest` shares and then attaches a 300 MB video from MediaStore, sends both and
checks that the fake server got every byte while the Java and native heaps each grew under
100 MB. It does not prove a slow or broken network, or a send with the app in the background.
`DeviceBackgroundUploadTest` holds an upload at the fake server, presses Home in push mode and
checks that `UploadService` runs until the file arrives, that Cancel stops it, and the same under
forced Doze. It does not prove that Android would have frozen the process without the service.
`DeviceFileDownloadTest` reads a 96 MB file from the fake server in each piece size (logged under
`SemaphoreTiming`), saves it through a 429 and a 503 part way and stages it for opening, checking
the bytes. It also leaves the app while a download is held at the fake server and checks that
`UploadService` runs until the file arrives and says "Downloaded, tap to open". It does not prove a
dropped or stalled connection on a real network, or that Android would have frozen the process.

The container is named per checkout (`native-android-device-<8 hex>`), removed on exit (`EXIT`,
`INT`, `TERM`; a TERM removes it within seconds), labelled so `scripts/test-stack.sh ls` lists a
leftover from a killed run, and removed again at the next run's start. The AVD lives under the
container's `/tmp`, so it goes with it. With the container go the emulator and both
servers; no network is created or removed and no other container is touched.

**Why 10.0.2.2.** Inside an emulator, `10.0.2.2` is QEMU's user-mode network's alias for the
*emulator process's* loopback, so it reaches a server listening on `127.0.0.1` in the emulator's
own container. A server in a second container would be a different host, reachable from the guest
only as that container's bridge address, routed through the emulator's NAT: possible, but it needs
address discovery and the guest's DNS. In one container it is one address, and the app dials it
without knowing anything about Docker.

`DeviceCoreTest` covers:

- `NativeLib.init` (and that a second call is a no-op);
- `KeystoreSecretStore`: round trip of a long non-ASCII value, a new instance over the same
  directory, delete, and a file renamed to another key refused (the key is the GCM's associated
  data);
- the core against the fake server: sign in, communities, a message posted from another member
  arriving live, suspend, resume, a network loss and recovery, then shutdown; the refresh token is
  in Keystore-sealed files, and a second start with the same directory and a new store restores
  the session;
- the two TLS checks described under [TLS](#tls).

`DeviceDmTest` covers the inbox through the real activity and screens: the dock's Inbox with its
count, a live DM landing in the list, its row opening the conversation, a reply from its composer,
Back to the inbox with the conversation read, and, sent home, a DM posted to the shade whose tap
opens that conversation over the inbox.

`DeviceLinkSignInTest` signs in with a code, with the test driving the fake server as the
signed-in computer: typed ("Type the code", the letters, the digits kept over a recreation and a
trip away, approval), and from a real `VIEW` intent for `app.semaphorechat.android://link` with the
app closed, which asks first and which Back ends.

`DeviceFriendsTest` covers friends over the fake server's friends routes: the inbox's Friends
entry with the scenario's incoming request on its badge, Accept on Pending, Add friend by
username, and Block (confirmed) then Unblock on a friend's profile. The other side of each request
is the scenario's: the fake server serves one signed-in user, not a second live client.

`DevicePictureInPictureTest` leaves the app from a call with a watched share: the window draws it,
its Mute and Leave reach the server, coming back shows the large or fullscreen share, closing the
window or leaving with no picture stays in the call, and a ring in the window is a notification.

`DeviceUnfoldTest` unfolds and folds the phone with `wm size` (800 dp, back, 1250 dp, back) (the window is always reset, also on failure): MainActivity handles the size change itself, so the activity stays the same
instance, and a channel's composer and a settings page's field keep their typed text and their focus.

`DeviceCallTeardownTest` joins the LiveKit stack's room 12 times (`teardownRuns=<n>` in
`ANDROID_TEST_ARGS` for more) and closes the room from another thread at the first ICE candidate
after the server's answer or offer, with 0 to 1.5 ms of jitter, then leaves through core: a call
that ends while LiveKit is still applying a description must not take the app down (#1258, see
[LiveKit patch](#livekit-patch)). The window is a few milliseconds wide, so it is a regression
loop rather than a sure reproduction; the `SemaphoreTeardown` log line says how many closes landed.

`DeviceDmCallTest` covers DM calls, with push through the fake distributor: a socket ring in the
DM's prompt and its Decline reaching the server; the DM header's call button joining the DM's room
in the real LiveKit and opening the call screen; in the background, a ring push posted as the
call-style notification (ringing channel, full-screen intent) whose Answer joins; an Answer on the
lock screen's ring, with the screen off again before the server says the call is still on, joined
under its call service; with no core
running, the ring posted from the payload alone and its Decline reaching the server with the
push's decline token; a cancel for an ended call leaving "Missed call"; and, with
`USE_FULL_SCREEN_INTENT` denied by appops, the ring still posting (the `SemaphoreDmCall` log line
says whether it kept the call style). It runs in the app's process, so "not running" is a shut-down
core, not a killed process; the ring's sound, a secured lock screen and a real distributor stay manual.

What it does not cover: a real device (the emulator has no hardware-backed Keystore, so the key is
software-backed there), screen behaviour, and a privately installed CA.

Two dependencies outside the checkout: the emulator needs `/dev/kvm` on the host, and the
trusted-certificate test needs outbound HTTPS from the container (`https://dl.google.com`).
`Dockerfile.android-emulator` pins the emulator (build 16970787, 37.3.10) and the system image
(`x86_64-34_r04.zip`) by their build-numbered URLs and a sha256 each, like cmdline-tools and
Gradle, so the runtime cannot change behind a `docker build`.

## LiveKit patch

The app ships fixes for two native crashes in livekit-android 2.31.0, for an offer it can leave
unsent, for one fault in how it reconnects and for a paused video that could stay blank, as patches
of three of its source files.

**Don't move to livekit-android 2.32.0 without the `PeerConnectionTransport` fix for #1303**
(livekit/client-sdk-android#1097, below). 2.32.0 does not have it, and it defaults to a single peer
connection, where the same unsent offer also stops the user receiving everyone else.

**`PeerConnectionTransport` (#1258).** A native SIGSEGV in `PeerConnection.addIceCandidate` on
`LK_RTC_THREAD_1`. `PeerConnectionTransport` applies a remote description inside
`launchRTCIfNotClosed`, which checks `isClosed()` only before its block, and the block waits for
libwebrtc's answer with the RTC thread free. A close in that wait (`Room.disconnect()`, a hang-up
during connect, or the SDK's own full reconnect) disposes the PeerConnection; when the wait ends,
the block adds the ICE candidates it queued meanwhile to the freed connection. An ICE restart's
rollback has the same gap and creates an offer on it. Upstream: issue
[livekit/client-sdk-android#1090](https://github.com/livekit/client-sdk-android/issues/1090), fix
[livekit/client-sdk-android#1091](https://github.com/livekit/client-sdk-android/pull/1091) (open,
not in 2.32.0; checked 2026-12-12).

**`PeerConnectionTransport` (#1303).** A call where nothing the phone publishes (mic, camera, screen
share) reaches anyone, with no error. `negotiate` waits 20 ms, then creates an offer, sets it as
the local description and sends it, and a newer request cancels the older one's job even when that
job is past the wait. A cancel between "set" and "send" leaves the connection in
`have-local-offer` with an offer the server never got, so every later negotiation waits for an
answer that can't come. A join makes two requests (the data channels, then the join itself), so it
happens when the second lands after the wait but before the offer is sent, and again possibly after a full reconnect or with
two publishes close together. Upstream: issue
[livekit/client-sdk-android#1088](https://github.com/livekit/client-sdk-android/issues/1088), fix
[livekit/client-sdk-android#1097](https://github.com/livekit/client-sdk-android/pull/1097) (merged
2026-12-15, in no release; 2.32.0 does not have it; checked 2026-12-23). Its
`PeerConnectionTransport` part is applied: the offer is made and sent in
`withContext(NonCancellable)`, and not sent if the transport closed meanwhile. The rest of #1097
(`publishData` in single peer connection mode) is not: we use two connections.

**`LocalParticipant` (#1296).** A native SIGSEGV in `MediaStreamTrack.nativeGetId` (fault address
0) when a room closes during the mic publish right after a join. `publishTrackImpl` checks
`track.isDisposed` once, then calls `track.rtcTrack.id()` on the caller's thread, outside
`withRTCTrack`; `MediaStreamTrack.id()` itself checks the native pointer, then reads it again for
the native call. `Room.disconnect()` (or the SDK's own disconnect: a server leave, a room closed
by the server, a failed reconnect) disposes the track on the RTC thread with no ordering against
that read, so a dispose between the checks and the read hands the native call a null or freed
track. `publishTracksInfo()` (the published tracks a resume reports) and the backup-codec publish
read the id the same way. The fix reads the id with `withRTCTrack(null) { id() }`, on the RTC
thread after an `isDisposed` check there, as `publishVideoTrack` already does: a disposed track
fails the publish (`LocalTrackPublicationFailed`) or is left out of the report. Still in 2.32.0
and upstream main (checked 2026-12-12); no upstream issue yet.

**`LocalParticipant` (#1426).** A full reconnect takes our publications down, and
`republishTracks()` puts them back later, from a copy it saved; `Reconnected` is posted before
that, and nothing public says when it is over. A mic or camera changed in between went wrong: one
never published was added before the new connection existed (a track the server lists with no
sound), an unmute that got through was torn down again by the republish, and a camera or screen
share turned off had no publication to act on, so it came back live. Now `setTrackEnabled`, for a
source with no publication:

- **on** waits until `republishTracks()` returns. It gives way to an off that came after it (a
  screen share that never started returns false), and returns false, starting nothing, if the room
  is cleaned up first;
- **off** marks the saved publication muted at once, so the republish skips it, and ends the
  camera's or the share's capture. It waits only if that publication is being republished at that
  moment: nothing more is sent on it, and it ends muted, or for a share unpublished.

A share the system ends (the projection's `onStop`, on the capture's thread) is dropped the same way,
before and after its unpublish. Captures are only ever stopped with `republishLock` released: a stop
waits for the capture's thread, which may be waiting for the lock.

`cleanup()` marks the participant closed until the next connect and takes the saved list before it
disposes any track, so an off can't touch a disposed one; it opens the gate last, so an on that was
waiting finds the room closed. It also ends the tracks the reconnect had not republished yet. Not
covered here: a first publish cut off by a quick (resume) reconnect, which the SDK tells nobody
about. The publish fails when the socket closes, or after 20 s if only its request or answer was
lost. The engine (`syncMic` and `retryMic`, #1481) makes a failed mic publish again until the
connection has been up for 14 s without it, then leaves the room and joins it again for the mic,
once, and if that fails too shows the mic off. Time spent reconnecting does not count: a quick
reconnect may take 10 s for its socket and 20 s more for ICE, with the room still `CONNECTED`.
Only the SDK's engine knows of it, so `LiveKitConnection.java` reads its `connectionState`, which is
internal to the SDK; a LiveKit bump that moves it fails the build. While nobody else is in the
room it does not leave (that would end a DM call and ring again): it waits for someone to join.
It joins again rather than publish a new track in the same session: a server that has the first
request queues every later one for that track id without an answer, and it gives audio of a track
it doesn't know to any open mic request (`getPendingTrack`, livekit-server v1.13.7).

Muting silences the mic at once, also while it is being published again: the engine closes it in our
own audio path (`RoomGateway.setMicOpen`, `MicProcessor.setOpen`) the moment a mute, deafen or
leave is asked for, and opens it only while the newest state wants the mic. After a leave only the
next call opens it.

**`RemoteTrackPublication` (a video that stays blank).** When a video leaves the screen, or before its
view has a size, the SDK tells the server to pause it, and also stops the track in libwebrtc
(`VideoTrack.setShouldReceive(false)`). A packet still on its way then belongs to no running stream:
libwebrtc tries to make a default stream for it, fails because the stream exists ("Could not create
default receive stream"), and still replaces the stream's sink with none. Frames are decoded again
after the pause, but nothing draws them ("VideoReceiveStreamInterface not connected to a VideoSink")
until the track is subscribed anew: a blank picture, and a call window that never takes the picture's
shape. The patch leaves the pause to the server. A paused track keeps its decoder.

How the patch is built:

- `livekit-patch/` compiles the three files against the SDK they patch, each under a modification
  notice:
  - `PeerConnectionTransport.kt` from the `v2.31.0` tag with #1091's three `isClosed()` re-checks
    applied (`livekit-pr-1091.patch` is that diff), then #1097's change to `negotiate` and
    `createAndSendOffer` (`livekit-pr-1097.patch`, against the file with #1091 applied);
  - `participant/LocalParticipant.kt` from the `v2.31.0` tag, trimmed to the `LocalParticipant`
    class and the file's top-level functions, values and typealias (its top-level classes, the
    publish options, `ParticipantTrackPermission`, `RpcInvocationData` and so on, are not
    recompiled and stay the SDK's own), with the three id reads moved onto the RTC thread and the
    republish gate (`republishGate`, #1426) added
    (`livekit-local-participant.patch` is that diff, against the trimmed file);
  - `track/RemoteTrackPublication.kt` from the `v2.31.0` tag without the `setShouldReceive` call
    (`livekit-remote-track-publication.patch`).

  The module sees the SDK's `internal` declarations (Kotlin friend paths) and compiles under the
  SDK's module name (`livekit-android-sdk`, to which the plugin appends `_release`), so the
  classes' internal members keep the JVM names the rest of the SDK calls
  (`getPeerConnection$livekit_android_sdk_release`). Nothing depends on the module as a library.
- `app/build.gradle.kts` registers an artifact transform (`LiveKitPatch`, its `FILES` list the
  three files) on every configuration the app resolves: in livekit-android's AAR, the classes the module
  compiled replace the SDK's own from each file (the class, its nested classes and lambdas, and the
  `Kt` facade; Dagger's generated `_Factory` classes stay). The APK, the JVM tests and the
  instrumented tests all run the patched classes. The transform fails the build when:
  - a field or method of a replaced named class, other than a private or synthetic one, is
    missing from the patched one (a call from the rest of the SDK would not link; an anonymous
    class, a lambda, is reached only from its own file, and its captures shape its constructor);
  - a named class of a patched file (not a lambda, an anonymous or a synthetic class) has no
    patched counterpart, such as `LocalParticipant$PublishListener$DefaultImpls`, which other SDK
    classes call (a compiler that stopped generating `DefaultImpls` would drop it);
  - a named class the name rule takes for a patched file's was compiled from another source
    file, or the module compiles a class of no patched file;
  - anything in the rebuilt jar uses a class, field or method of a patched file that is not there,
    `$default` methods and inline functions' anonymous objects included (`LiveKitReferences`, which
    names each one; `./gradlew :app:testLiveKitReferenceCheck` tests it and runs with every build).
- `app/src/test/.../io/livekit/android/room/LiveKitPatchTest.kt`, ported from #1091's
  `PeerConnectionTransportCloseRaceTest`, closes a transport while a held remote description is
  being applied, on the SDK class the build ships. Without the patch each of those cases fails (1,
  2 and 2 candidates reach the disposed connection, and the rollback creates 1 offer on it). One
  #1303 case makes a second negotiation request while libwebrtc's answer to "set local
  description" is held, and checks the first offer is still sent and the second only after its
  answer; without the patch no offer is sent. Three more cases are controls that pass either way:
  two requests inside the 20 ms wait send one offer, and a transport closed while an offer is being
  set sends nothing and sets nothing more, whether libwebrtc then accepts or refuses it.
- `app/src/test/.../io/livekit/android/room/participant/LocalParticipantPatchTest.kt` builds a
  real `Room` over the SDK's own test harness (`io.livekit:livekit-android-test`, test-only) with
  a real single RTC thread, holds a fake track's `id()` open during a publish and during
  `publishTracksInfo()`, disposes the track meanwhile as a disconnect does, and checks the dispose
  waited for the read; and disposes a track just after the publish's early checks, which must
  fail the publish (`LocalTrackPublicationFailed`) without reading its id. Without the patch the
  dispose lands inside the read in both held cases, the late-disposed track's id is read, and a
  disposed published track makes `publishTracksInfo()` throw.
- `app/src/test/.../io/livekit/android/room/participant/ReconnectPublishTest.kt` runs full
  reconnects over the same harness and changes the mic, camera and screen share during them,
  watching which tracks the client asks the server to add. Without the patch every case fails but
  two: `aScreenShareLeftOnIsRepublished` guards what already worked, and
  `aCameraTurnedOffWhileTheRoomClosesIsNotTouchedOnceDisposed` guards the patch's own code.
  `DeviceVoiceTest.anUnmuteDuringAFullReconnectIsHeard` does one case against a real LiveKit
  server, which it makes forget us (`NODE_FAILURE`): the open-source server ignores the SDK's
  `SERVER_LEAVE_FULL_RECONNECT` scenario; `aCameraOnThroughAFullReconnectStaysOnAndTurnsOffWithOnePress`
  does the same with the camera on.
- `app/src/test/.../io/livekit/android/room/track/RemoteTrackPublicationPatchTest.kt` pauses a
  subscribed video and checks that the server is told and the track is never stopped in libwebrtc.
- They run without the patch with:

  ```
  ./gradlew :app:testDebugUnitTest --tests '*LiveKitPatchTest' --tests '*LocalParticipantPatchTest' --tests '*ReconnectPublishTest' --tests '*RemoteTrackPublicationPatchTest' -Psemaphore.livekitPatch=off
  ```

  or the whole JVM suite with `SEMAPHORE_LIVEKIT_PATCH=off native/scripts/android.sh`.
- `DeviceCallTeardownTest` is the emulator's loop for a close mid-join, which can hit either race
  (`SEMAPHORE_LIVEKIT_PATCH=off native/scripts/android-device-test.sh` installs an APK with no
  patched file; its JVM stage still runs on the patched SDK).
  The windows are too narrow for it to reproduce either crash reliably; the JVM tests are the proof.

`-Psemaphore.livekitPatch=off` turns all three files off together. It is for debug and test builds
only: release configurations always take the patch, and a build that asks for a release task with
the switch off fails.

Three guards in `gradle.properties` tie the patch to the SDK it was taken from, whatever the switch:

- `semaphore.livekitPatchedVersion`: `checkLiveKitPatchVersion` (before every build) and the
  transform fail on any other livekit-android ("livekit-android is X, but
  native/android/livekit-patch patches 2.31.0 ...");
- `semaphore.livekitPatchedClassSha256`, `semaphore.livekitPatchedLocalParticipantSha256` and
  `semaphore.livekitPatchedRemoteTrackPublicationSha256`: the sha256 of that version's own
  `PeerConnectionTransport.class`, `LocalParticipant.class` and `RemoteTrackPublication.class` (the
  SDK publishes no sources jar). The transform compares each with the class it replaces, so a bump
  that only changes the version property fails too.

On a LiveKit bump, for each file:

- if the new release has the fix (for `PeerConnectionTransport`, both #1091 or another fix for
  #1090, and #1097 or another fix for #1088: drop only the `.patch` of the one it has;
  for `LocalParticipant`, every `rtcTrack.id()` in the file read inside `withRTCTrack`, and a
  change made during a full reconnect held until the republish, an off never republished;
  for `RemoteTrackPublication`, no `setShouldReceive(false)`, or a libwebrtc whose
  `MaybeCreateDefaultReceiveStream` leaves an existing stream's sink alone): delete the
  file and its `.patch`, its entry in `LiveKitPatch.FILES` and its sha256 property, and check that
  its test passes on the plain SDK (keep the test). With all three files gone, delete `livekit-patch/`,
  its `include` in `settings.gradle.kts`, the transform section of `app/build.gradle.kts` and the
  version property;
- if not, port it:
  - `PeerConnectionTransport.kt`: take the new tag's file and apply `livekit-pr-1091.patch`, then
    `livekit-pr-1097.patch` (or port them by hand);
  - `LocalParticipant.kt`: take the new tag's
    `livekit-android-sdk/src/main/java/io/livekit/android/room/participant/LocalParticipant.kt`,
    delete its top-level classes, interfaces and enums (keep the `LocalParticipant` class and every
    top-level `fun`, `val` and `typealias`), then apply `livekit-local-participant.patch` (or port
    it by hand: every `rtcTrack.id()` read through `withRTCTrack(null) { id() }`, a null id
    failing the publish; the republish gate around `setTrackEnabled`, `prepareForFullReconnect`,
    `republishTracks` and `cleanup`), and `grep -n 'rtcTrack.id()'` it for new reads;
  - `RemoteTrackPublication.kt`: take the new tag's file and apply
    `livekit-remote-track-publication.patch`;
  - then update the module's `compileOnly` versions from the SDK's POM, the version property and
    the file's sha256 property (from the new AAR's `classes.jar`), the `livekit-android-test`
    version in `app/build.gradle.kts`, and run the four tests with and without the patch.

## LiveKit mic prewarm is off

`LiveKitRoomGateway` builds its room with `AudioOptions(disableAudioPrewarming = true)`
(`liveKitAudioOptions`). With LiveKit's default prewarm, enabling the mic starts WebRTC's
`AudioRecordJavaThread` before native `InitRecording`. In webrtc-sdk 150.7871.x
(`WebRtcAudioRecord`), that thread starts handing buffers to native code once the Java
`initRecording` has begun, but `AudioRecordJni` only stores `frames_per_buffer_` after that call
returns. On a new audio device module, where it is still 0, a buffer delivered in between is
empty, and WebRTC aborts the app on the `AudioRecordJava` thread (`span:521 ... index out of
range`, #1044, #1262). Loaded emulators hit it often. Without prewarm, the thread starts in native
`StartRecording`, after `InitRecording` has finished. The only cost is a little mic start-up time
at publish: frames recorded before `InitRecording` were thrown away anyway. `LiveKitAudioOptionsTest`
checks that prewarm stays off. `DeviceAudioInitRaceTest` is a stress loop for the race. On a
4-core local emulator it did not crash in 60 rounds with prewarm on, so it proves nothing there.
It is a `@StressTest`, which `android-device-test.sh` leaves out of its default run (a skipped test
fails that run). Run it by naming it, or add `stress=true` to `ANDROID_TEST_ARGS` for a full run
with it:

```
ANDROID_TEST_CLASS=app.semaphorechat.android.DeviceAudioInitRaceTest native/scripts/android-device-test.sh
```

**A call whose publisher never negotiates (#1303).** In CI, a call sometimes published nothing:
the sending (publisher) connection stayed in `have-local-offer` for the whole call. The phone had
set its offer and never sent it (livekit/client-sdk-android#1088; "LiveKit patch" above). What
records such a call:

- debug builds turn on the LiveKit SDK's log (`SemaphoreApp`), so a refused or stale answer is in
  the per-test logcat;
- `android-device-test.sh` runs the test LiveKit server at debug level and saves its whole log as
  `app/build/outputs/androidTest-results/livekit-server.log` (CI uploads it with the results): it
  shows each offer the server received and each answer it sent;
- `DeviceVoiceTest` fails, not skips, when the mic or camera does not arrive, and its message gives
  each open peer connection's state (`PeerConnectionLog`, read from libwebrtc's logcat lines). It
  skips only on a device that says it has no microphone (`FEATURE_MICROPHONE`) or no camera
  (`CameraManager` lists none).

`DevicePublishLoopTest` (a `@StressTest`) joins the room 100 times on one session, every other
join with busy threads loading the CPU, and checks each join's mic reaches LiveKit, logging which
connection changed state first. It did not reproduce the hang on a local emulator before the fix
either (two runs, 200 joins), so a clean run is a regression check; `LiveKitPatchTest` is the proof:

```
ANDROID_TEST_CLASS=app.semaphorechat.android.DevicePublishLoopTest native/scripts/android-device-test.sh
```

## Screen shares

The phone watches other people's screen shares and does not share its own: there is no button,
capture code, `mediaProjection` permission or service (the manifest removes the ones the LiveKit
SDK's manifest asks for). A share under your own name, from another device, gets no tile.

- **In a call**, share tiles come first in the grid, and a sharer's person tile there says **Live**: a tap
  of either watches the share and opens it large. Under the large share, the other shares lead the
  strip, so a tap moves between them; the one you leave is no longer watched. A share's Fullscreen button shows it alone in landscape.
- **Noticing one.** The line under the call's name and on the call bar says "Live: Sam" (or how
  many are), in words TalkBack announces; nothing is covered.
- **From elsewhere**, the call bar opens the call. The community home's card of the room you are
  in lists who is live; a tap opens the call with that share large. The server does not say who is
  sharing in a room you are not in, so that card only says who is there; join, then watch.

`DeviceVoiceTest.watchingAnotherParticipantsShareOpensItLarge` publishes a share from a second
room in the test itself and watches it from the app.

## The call's window (picture-in-picture)

Leaving the app from the call page while a picture is showing shrinks the call into Android's own
floating window. `MainActivity` itself is the window (`supportsPictureInPicture`, on no other
activity); no second activity, library, permission or setting of ours (Android has a switch per
app, and a refusal is harmless).

- **When.** The call page is the top route, the call is connected or reconnecting and not on hold,
  and a picture is already playing (`windowPicture`: the large one, a watched share, the last
  speaker's watched camera, any watched camera, your own). It never starts a Watch. Android 12+
  enters by itself from the parameters (`setAutoEnterEnabled`); 8 to 11 from `onUserLeaveHint`,
  held off while a permission dialog is opened.
- **What is drawn.** The app stays composed at its old size and is not drawn (`FrozenWhile`), so
  coming back shows the page, sheets, scroll and fullscreen as left. `CallWindowTile` is drawn
  instead. The page's renderers stay 3 s after the window opens, and the window's 3 s after it
  closes: LiveKit looks at a view's size only 2 s after a layout change. A new or resized picture
  doesn't wait for that: `LiveKitVideoSurface` has it look at once, or a stream opened just before
  leaving could stay paused, with no picture and the window left at 16:9.
- **Buttons** are `PendingIntent`s to `CallService`, the notification's own (`CallIntents`). Push
  to talk and listen-only calls have no mic button; a mic Android refused is a disabled one, so
  nothing in the window can open it.
- **Not on screen.** In the window the app is visible but not readable
  (`SemaphoreHost.readable`): a DM ring and a friend request are notifications, a held talk button
  is released, and an answered call joins once the app is full size again.
- **Closing** the window keeps the call, as leaving the app does. A call that ends while in it
  finishes the activity a second later.

`DevicePictureInPictureTest` covers it on the emulator (Android 14). The way in of Android 8 to 11
is proved by `CallWindowRobolectricTest` alone.

### Voice & video settings

Settings > Voice & video holds what applies on a phone, each change applied at once (Discord's
mobile voice settings). Push to talk and device pickers are not here: Android routes audio, and
the call's output button picks the speaker. The settings are a device preference, like desktop's
`settings.json`: the `voice_settings` preferences file (`VoiceSettingsStore.kt`), kept across
sign-outs and accounts, never sent to the server.

| Setting | Reaches the engine through | Applies |
|---|---|---|
| Noise suppression, echo cancellation, auto gain | the SDK's `audioTrackCaptureDefaults`, and `LocalAudioTrack.applyOptions` on the published mic (WebRTC's `setAudioProcessingOptions`); on a native failure that is not a `REJECTED_*` result, the mic is unpublished and the engine publishes it again through its mute rules | live |
| Input sensitivity (0..100), input volume (0..200%) | `MicProcessor`, the SDK's capture post-processor: the gain, the web's voice level and gate (desktop's `audio/vad.rs`, ported). The gate opens again at each call; the meter shows its state | live |
| Output volume (0..200%) | `LiveKitMediaEngine` multiplies it into every remote track's volume | live |
| Microphone quality | `audioTrackPublishDefaults` (48 kbps DTX, 96 kbps DTX, 128 kbps) | next join |
| Data saver on metered connections | `videoTrackCaptureDefaults` and `videoTrackPublishDefaults`: 360p, 15 fps, one layer of 400 kbps on a metered network (mobile data, hotspots) | when the camera turns on, and mid-call when the network turns metered or unmetered (a default-network callback; the engine sizes the camera again) |

**DM calls (the phone's call system, #1008).** The switch "Use the phone's call system"
sits in its own group after the input mode, and is off unless turned on (`TelecomSwitch.DEFAULT`)
until it has been tried on real phones. The app registers with Telecom at its start whatever the
switch says, so it can be turned on without a restart; on a phone that refuses, no row shows. It
is stored by `TelecomSwitch` (the `telecom` preferences file), not in `MediaSettings`. The switch is
read live by the feed, so a change counts from the next ring or call, and a call already in Telecom
goes on. Off, no ring or call reaches Telecom. While a cellular
call holds a DM call, the call bar and the call screen say "On hold" and offer Resume where Mute is
(`VoiceStore.resumeHeld()`).

Incoming video is not capped by data saver: adaptive stream already asks for the layer each
tile's size needs. `DeviceVoiceTest.processingSwitchesReachTheMicLive` turns noise suppression
and auto gain off in a call and checks LiveKit lists the same `MICROPHONE` track without them.

### Watch / Stop watching (opt-in streams)

Streams are opt-in, as on Discord, the web and the desktop (#1125): joining receives every mic and
the soundboard, and someone's camera, screen share and share audio download nothing until Watch.
A camera tile shows the avatar and a Watch button (an action on the tile for TalkBack); a share
tile says Watch stream, and a tap of it watches it and opens it large. Stop watching is in the
person's options sheet (Watch camera / Stop watching camera, Watch stream / Stop watching stream),
beside the large share's Fullscreen button and in the fullscreen overlay.

`VoiceStore` holds the watched set (`app/voice/CallWatches.kt`, by LiveKit identity and kind, the
desktop's rules: a new room or the end of the call forgets it, a stream that goes away between two
connected views stops being watched, a rejoin keeps it, and an activity recreation keeps it). The
store hands it to core's `set_watched_streams`, which reaches `LiveKitMediaEngine.setWatchedStreams`.
The engine asks core's `track_reception` (`app/voice/SubscriptionPolicy.kt`) what each track gets:
Receive subscribes, Drop unsubscribes, and Pause (a watched picture no tile shows) keeps it
subscribed while the SDK's adaptive stream pauses it at the server, since the tile's renderer
detached. The call view demands only watched tiles, because core receives whatever a tile
demands. `DeviceVoiceTest.joinsRealRoomPublishesAndSubscribes` checks the demo's camera stays
unsubscribed until Watch, is subscribed after it, and is unsubscribed by Stop watching.

### Someone's options in a call

A tap of a person's tile, or a long press of any tile (a share too; a tap of a share still shows
it large), opens their sheet (`screens/ParticipantSheet.kt`): Mute for me, User volume and Stream
volume (0 to 200%, while their share carries audio), View profile, and for a moderator Server
mute and Remove from call (after a confirm; the call only, core's `remove_from_call`). When the
server refuses either, the sheet shows its reason ("You can only remove someone you outrank":
core passes it on as `CoreException.Refused`), or a plain "Couldn't..." line. The volumes
are a device preference like desktop's (`app/ParticipantVolumes.kt`, file `participant_volumes`),
kept per signed-in account (the server and our user id), so another account on the phone does
not inherit them: a slider is heard while it moves and kept when it is let go, and `VoiceStore`
pushes the account's kept ones into core before every join. Per-user volumes are saved per account, and `LiveKitMediaEngine.sessionEnded()` clears the engine's live volumes at sign-out so the next account starts from its own. `DeviceVoiceTest.participantSheetKeepsAVolumeAndSendsModeratorActions`
sets a volume on the LiveKit demo from its tile, checks a fresh core plays them at it again, and
checks the fake server got the mute and the removal.

## Sideload

```
adb install -r native/android/out/semaphore-android-debug.apk
```

`-r` re-installs over an existing copy, which works because the debug key comes from the volume
above.

## Updates

Release installs update themselves from the signed release feed, like Signal's website APK: no
Play Store, no Obtainium needed.

- **Check.** At launch, and then at most every six hours while the process is alive,
  `UpdateController` asks `semaphore-update` (through `checkForUpdate` in `semaphore-mobile`) for
  the `apk` artifact on the `native-preview-feed` feed. The feed's Ed25519 signature is verified
  with the same trusted keys and policy as the desktop updater, before the manifest is parsed.
  The result is `UpdateState`: Idle, Checking, UpToDate, Available, Downloading, Verifying,
  Installing, NeedsPermission or Failed. Nothing in the check is fatal; a failure is a state.
- **Show.** A non-blocking `UpdateBanner` row ("Update available (X.Y.Z)") sits over every screen
  except Settings → Updates, which has the same controls. Settings → Updates has "Check for
  updates automatically" (on by default) and "Check now". A debug build checks only when built
  with `-Psemaphore.updateChecksInDebug=true` (`SEMAPHORE_UPDATE_CHECKS_IN_DEBUG=1` through
  `android.sh`), so a development install never tries to replace itself. `android.sh` also
  forwards `SEMAPHORE_UPDATE_FEED_URL` and `SEMAPHORE_UPDATE_PUBLIC_KEY` for a test feed
  (`native/docs/android-update-test.md`).
- **Install.** Pressing Update downloads the APK to `cacheDir/updates`, checks the exact size and
  SHA-256 against the signed manifest (`UpdateFiles`), and hands it to `UpdateInstaller`, which
  uses `PackageInstaller` with `USER_ACTION_NOT_REQUIRED` on API 31+. The status broadcast is
  handled: a confirmation intent on API 30 and older, success, or a clear failure — a signature
  mismatch is named as such. The file is deleted once the session has it.
- **Permission.** `REQUEST_INSTALL_PACKAGES` is in the manifest; Android still grants "install
  unknown apps" per app. Without it the app explains, opens
  `Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES` for its package, and continues the waiting
  download when the user returns (`MainActivity.onStart`). This is the one-time step.
- **Key.** Android only installs an update signed by the same certificate as the installed app.
  Every release APK is signed with the release keystore (`docs/packaging.md`, "Android release
  APK"); a debug or throwaway-signed build cannot update a release install. The app says so when
  Android refuses it.

The JVM tests cover the state machine (`screens/src/test/.../UpdateMachineTest.kt`), the hash and
size checks, and the install failure words (`app/src/test/.../UpdateFilesRobolectricTest.kt`).
The end-to-end run on the emulator is not automated yet: `native/docs/android-update-test.md` has
the manual steps (two test-signed versions and a test-signed feed).

## CI

`.github/workflows/native-android.yml` runs the same script on pull requests that touch
`native/**`, the JVM test included, and uploads the APK as an artifact. A second job in the same
workflow runs `native/scripts/android-device-test.sh`: GitHub's `ubuntu-latest` runners expose
`/dev/kvm`, once the runner's udev rule makes it usable by the build user (see
`ReactiveCircus/android-emulator-runner`'s README, "Running hardware accelerated emulators on
Linux runners", which is also where the rule comes from). On a pull request it leaves out the
`@MainOnly` tests (see [the instrumented test](#the-instrumented-test-on-the-emulator)). As in the other `native-*.yml`
workflows, the build's caches are the Docker volumes inside the run; there is no separate
`actions/cache` step.
