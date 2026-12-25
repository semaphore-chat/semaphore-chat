# Packaging the native client

Linux packages are built by `native/scripts/package-linux.sh` and installed, checked and started
by `native/scripts/test-packages.sh`. The Windows installer is built by
`native/scripts/package-windows.sh` and compiled and checked on Linux by
`native/scripts/test-package-windows.sh`. CI (`.github/workflows/native-package.yml`) runs all
of them and uploads the artifacts; it never publishes a release or a repository.

The Electron app is no longer built (0.16.1 was its last version; its source paths named in this
file are on the `electron-classic` branch). It remains the reference for names and desktop integration: `Semaphore Chat`, the
`semaphore://` scheme, `Network;InstantMessaging;AudioVideo;` and the same user-facing
description. The native client has its own stable application id,
`app.semaphorechat.semaphore`, because its runtime registers and detects that id (see
`semaphore-platform-desktop/src/links.rs`); the Electron app's package id is `semaphore-chat`.

## Build

```bash
native/scripts/package-linux.sh
```

This writes, under `native/dist-packages/` (gitignored; `SEMAPHORE_PACKAGES_DIR` overrides):

| File | What |
|---|---|
| `Semaphore-Chat-Native-<version>-x86_64.AppImage` | AppImage with `AppRun`, the same tree as the packages, and a top-level `.desktop` and icon |
| `semaphore-chat-native_<version>_amd64.deb` | Debian package |
| `semaphore-chat-native-<version>-1.x86_64.rpm` | RPM package |
| `latest.json` | The release manifest the updater reads (below) |
| `SHA256SUMS` | Checksums of the three and the manifest |

The version is the `semaphore-app` crate's version in `native/crates/semaphore-app/Cargo.toml`
(today `0.0.0`), or `SEMAPHORE_VERSION` for CI. It must use digits, letters and dots only, so the
same string is valid in dpkg and RPM.

### Why a separate package image

The development image (`docker/Dockerfile.build`, Arch) links against glibc 2.44. Debian 13 has
2.41, Ubuntu 24.04 2.39 and Debian 12 2.36, so a binary built there does not start on any of them
(`docs/size.md`, "Release build environment"). `docker/Dockerfile.package` is a pinned Debian 12
image (glibc 2.36) with clang 22, rustup 1.99.1, `dpkg-deb`, `rpmbuild`, `appimagetool` 1.9.1 and
the native headers. package-linux.sh builds and runs only in that image; development, `fmt`,
`clippy`, tests and `cargo deny` keep using the Arch image.

The image is pinned by its base digest and by the rustup and appimagetool versions and hashes.
Debian's archive and apt.llvm.org are not snapshotted, so a rebuild months later may pick up a
newer package (not a different ABI). The output is reproducible on one host, and
`SOURCE_DATE_EPOCH` is the checkout's commit time.

## Test

```bash
native/scripts/test-packages.sh
```

Each check is a `--rm` container on the shared `semaphore-test` network. Nothing is installed on
the host and nothing opens a window:

| Package | Image | How |
|---|---|---|
| `.deb` | `debian:13-slim` and `ubuntu:24.04` | `apt-get install ./package.deb` resolves the declared dependencies, then the checks below |
| `.rpm` | `fedora:45` | `dnf install ./package.rpm`, then the checks below |
| AppImage | `debian:13-slim`, no FUSE | `--appimage-extract` to inspect the tree, `ldd`, then `--appimage-extract-and-run --version` |

The checks:

- the package manager lists `/usr/bin/semaphore-app`, the `.desktop` entry, the metainfo file and
  the licence files, and an icon at 16, 24, 32, 48, 64, 128, 256 and 512 px;
- `desktop-file-validate` accepts the entry;
- `ldd` reports no missing library;
- `semaphore-app --version` exits 0 and prints the same version as the package metadata.

`--version` is the start-up proof. It runs after the ELF loader has resolved every `NEEDED`
library and before the app opens a window, touches the keyring, starts a socket or reads the
data directory. The app has no offscreen window mode of its own; the headless screenshot and
slice rigs (`native/rigs/shot`, `native/rigs/slice`) link the app as a library and use GPUI's
test platform, so they cannot be used to test an installed binary. A separate process launch
under Xvfb/weston would need more libraries in the test container and would not prove more
about packaging.

The script prints each package's size and a `du -sh` of the installed files.

## What is in a package

All three carry the same tree:

```
/usr/bin/semaphore-app
/usr/share/applications/app.semaphorechat.semaphore.desktop
/usr/share/icons/hicolor/{16x16,24x24,32x32,48x48,64x64,128x128,256x256,512x512}/apps/app.semaphorechat.semaphore.png
/usr/share/metainfo/app.semaphorechat.semaphore.metainfo.xml
/usr/share/doc/semaphore-chat-native/LICENSE.md
/usr/share/doc/semaphore-chat-native/copyright
/usr/share/doc/semaphore-chat-native/THIRD-PARTY-LICENCES.txt
```

The AppImage adds `AppRun`, a top-level `app.semaphorechat.semaphore.desktop` and a top-level
`app.semaphorechat.semaphore.png`, and uses `Exec=semaphore-app %u` instead of the absolute path.

The `.desktop` entry has `MimeType=x-scheme-handler/semaphore;` and
`StartupWMClass=app.semaphorechat.semaphore`; the `Categories`, `Keywords`, `Name`, `GenericName`
and `Comment` values match the Electron entry. There is no `postinst`/`post` script: nothing
writes to the network or to a user's home during installation. The app writes `settings.json`
and its single-instance lock under the user's data directory at run time, as before.

The installed entry is what claims `semaphore://`. The app changes one thing about it at run time:
if the user's `mimeapps.list` still names the Electron app's `semaphore-chat.desktop` as the
default, a start (with "Open semaphore:// links" on) puts its own id there and keeps the rest of the
file. Any other choice is left alone, as are per-desktop lists (`<desktop>-mimeapps.list`).

## Logs, voice events and crash reports

Everything is written under the log folder inside the app's data directory
(`semaphore-app/src/logging.rs`):

| Platform | Log folder |
|---|---|
| Linux | `~/.local/share/semaphore/logs` (`$XDG_DATA_HOME/semaphore/logs`) |
| Windows | `%APPDATA%\semaphorechat\semaphore\data\logs` |

The data directory is the one `settings.json` and `last-server` already live in
(`DesktopPaths`, `directories`'s `ProjectDirs`). The settings' Desktop App tab has an "Open log
folder" button in its About section.

| File | What |
|---|---|
| `semaphore.log` | the app's log, at `SEMAPHORE_LOG` |
| `semaphore.1.log` … `semaphore.4.log` | the four previous files, newest first |
| `voice.log` | voice events (`target: "voice"`), the counterpart of Electron's `voiceLog.ts` |
| `voice.1.log`, `voice.2.log` | the two previous voice files |
| `crash-<YYYYMMDD>-<HHMMSS>-<ms>-<pid>.txt` | panic reports, the newest 10 kept |

`SEMAPHORE_LOG` takes `error`, `warn`, `info`, `debug` or `trace`. A packaged build defaults to
`info`; a build from a checkout defaults to `warn`, as before. stderr gets exactly the same lines
in the same format it always had; the files add a UTC timestamp and a level, one line per record.
Rotation is by hand and by size: an app file is capped at 2 MiB (five kept, 10 MiB in all) and a
voice file at 512 KiB (three kept). A line is never split; a line larger than a whole file goes in
alone and the next write rotates. Writers in one process share a lock, so two threads' lines never
interleave.

Nothing secret reaches a file. Every line goes through `semaphore_core::redact`: an access or
refresh token (`token=`, `"access_token":"…"`, `Bearer …`), a password, a `secret`, an invite code
in `semaphore://join/<code>`, and any URL query string are replaced by `<redacted>` (the whole
query, because a report never needs it). The app never logs message text, a token or a server
address with a query in the first place; the redaction is the second line of defence, and the test
`seeded_secrets_never_reach_a_file` writes representative lines through the real sink and greps the
files for them. A directory that can't be written (read-only, a full disk, a missing permission)
turns the files off, says so once on stderr and leaves the app running.

Voice events are the native equivalent of Electron's `voiceLog.ts` (which validates a renderer
entry and writes it with `electron-log`). They go to `voice.log` and stderr, not to
`semaphore.log`, and carry no channel, DM or user ids:

| Event | Fields |
|---|---|
| `join` | `target` (`channel` or `dm`), `muted`, `deafened` |
| `joined` | `target`, `duration_ms` |
| `join-failed` | `target`, `error_class` (`media_unreachable`, `server_unreachable`, `permission`, `not_found`, `session`, `server_error`, `unknown`, or `call_ended`), `duration_ms`, `message` (redacted, 500 characters) |
| `join-superseded` | `target`, `error_class`, `message` |
| `leave` | `target` |
| `call-ended` | `target`, `from` (the status it left), `message` |
| `reconnecting` | `target`, `attempt` |
| `reconnected` | `target`, `attempts` |
| `device-changed` | `which` (`input`, `output` or `camera`), `device` (`system-default` or the id) |
| `system-resume` | none: the OS woke the machine, as Electron's `system-resume` |

A panic writes a report next to the logs and keeps the default hook's stderr output: the hook runs
the previous hook first, then the report inside `catch_unwind`, so it never panics itself. The
report is plain text:

```text
Semaphore Chat crash report
time: 2026-11-13T12:34:56.789Z
version: 0.10.0
platform: linux x86_64
thread: tokio-runtime-worker
panic: called `Option::unwrap()` on a `None` value
location: crates/semaphore-app/src/voice.rs:123:45
backtrace:
   0: ...
```

No environment dump and no user data; the panic message goes through the same redaction. The
oldest reports are removed so ten stay, and the next start only logs that a report exists (no
dialog, nothing is sent anywhere). Remote reporting is not built: the Electron app has no
`crashReporter` either.

## Importing the Electron app's settings

The app reads the Electron app's `userData/settings.json`: `closeToTray`, and a `native` block the
Electron app (last built for 0.16.1) wrote at each start. The Electron folder is
`~/.config/Semaphore Chat` on Linux, `%APPDATA%\Semaphore Chat` on Windows and
`~/Library/Application Support/Semaphore Chat` on macOS. The file is only read
(`semaphore-app/src/electron_import.rs`); `shared/fixtures/electron-handover.json` is an example
that both apps' tests use.

| Field | Native | When it is read |
|---|---|---|
| `closeToTray` | `close_to_tray` | first run only (no native `settings.json` yet) |
| `native.userVolumes`, `native.screenShareVolumes` | volume per person and per share | first run only |
| `native.voice` | echo cancellation, noise suppression, automatic gain, input mode, sensitivity, push-to-talk key, microphone quality (`standard`, `high`, `music`) | first run only |
| `native.server` (`url`, `name`) | filled into the address and name fields; the person presses Connect | while there is no `last-server` and no `--server` |

An existing native `settings.json` is never touched. The file is size-capped at 64 KiB; a top-level
or block `version` this build doesn't know imports nothing from it, and every other bad field is
dropped on its own. An address must be `http` or `https` with no user name or path. A push-to-talk
key with no native name (a modifier, the number pad) stays unset.

Not carried over: the sign-in (the refresh token in `userData/secure-tokens` is never read: two apps
sharing one would sign each other out), device ids (Chromium's mean nothing outside it), and
unsent drafts. Appearance and notification settings are on the server already.

## Auto-update

The native client has its own updater. It reads one JSON document from the release host, compares
its version with the one this build reports (`semaphore-app --version`), downloads the artifact for
the way this copy was installed, checks its SHA-256, and installs it where that is possible. The
Electron app's electron-updater is the reference for the states, the wording and the schedule; see
"Per format" below for where native deliberately stops short of what Electron does.

### The release manifest

The release workflow assembles it from every platform's packages (`scripts/assemble-release.py`;
see "Releasing" below), and `scripts/package-linux.sh` writes a Linux-only one
next to the packages it built, which `scripts/test-packages.sh` checks:

```json
{
  "version": "1.4.0",
  "notes_url": "https://github.com/semaphore-chat/semaphore-chat/releases/tag/v1.4.0",
  "artifacts": [
    { "kind": "appimage", "arch": "x86_64",
      "url": "https://github.com/semaphore-chat/semaphore-chat/releases/download/v1.4.0/Semaphore-Chat-Native-1.4.0-x86_64.AppImage",
      "sha256": "0369a40525e0beb9e9a2aa81a9470a1e4aac203da286b7cefabf2f7c5df1d8a6",
      "size": 30345720 }
  ]
}
```

- `version` is a bare semantic version (`1.4.0`, `2.0.0-rc.1`): no `v`, and pre-releases order
  before their release. Newer means semver precedence: build metadata (`+ci.5`) never makes a
  version newer. **A stable build ignores pre-release versions** in the feed; a pre-release build
  (`2.0.0-beta.1`) accepts them.
- `notes_url` is optional; the update card links it when it is there.
- **The top-level `version` and `notes_url` are the desktop's.** An artifact may have its own
  `version` and `notes_url`, under the same rules (a bad one rejects the whole manifest), and the
  release writes both on the `apk` entry. Android compares that version, takes its notes link only from there, and
  uses the top-level pair only when the entry has no `version`. Desktop ignores them. After a
  release of one app (below, "Releasing one app") the two versions differ.
- `kind` is `appimage`, `deb`, `rpm`, `windows-zip`, `windows-nsis` (the installer, which an
  installer-installed copy downloads and runs; the portable zip is only announced) or `apk` (the
  Android release APK, `arch: arm64`). A kind this build doesn't know, or another
  `arch` (`x86_64`, `aarch64`, `arm64`), is ignored, so a future macOS artifact or the Android
  APK doesn't stop today's desktop client. Two artifacts for the same kind and architecture are
  refused. The Android client reads the same manifest and picks `kind: apk` for its ABI.
- Every artifact must have `url`, `sha256` (64 hex digits) and `size` (1 byte to 512 MiB).
- `url` and `notes_url` must be `https`; plain `http` is accepted only for a loopback address,
  which is how the end-to-end rig serves a feed. A URL with a user name or password is refused.

The URLs are where the artifacts *will* be published, not where they are built: `SEMAPHORE_UPDATE_BASE_URL`
sets that prefix (default: the tagged GitHub release download URL), and `SEMAPHORE_RELEASE_NOTES_URL`
overrides the notes link. The build writes it right after `SHA256SUMS` (`finish_artifacts` in the
script) and refuses a `version` that isn't a semantic version the updater would accept.
`scripts/test-packages.sh` checks the generated manifest against the built files without building
them again, with `scripts/check-manifest.py`: semver version, kinds, https URLs, and each artifact's
SHA-256 and size against the file on disk. To test just that step on any three files:
`SEMAPHORE_PACKAGES_DIR=<dir> scripts/package-linux.sh --finish-artifacts <deb> <rpm> <AppImage> <version>`
then `scripts/check-manifest.py <dir>/latest.json <deb> <rpm> <AppImage>` (no build, no image).

### Trust: the signed feed

The manifest is signed. A release publishes `latest.json` and next to it `latest.json.sig`: one
line of base64 (no newline), the detached **Ed25519** signature of the manifest's exact bytes, as
`openssl pkeyutl -sign -inkey <key> -rawin -in latest.json | base64 -w0` writes it
(`scripts/manifest-signature.sh`, which CI and the local test both run). The updater fetches the
manifest, then the signature from the same URL with `.sig` appended, under the same redirect,
https, timeout (one 30 s deadline for both) and size rules (the signature is capped at 1 KiB),
and verifies before `ReleaseManifest::parse` reads a single field. A missing (404/410),
malformed or wrong signature is a failure without Retry ("The update was refused: ... Nothing
was downloaded."), and nothing is downloaded; the next hourly check reads the feed again. A
signature host answering 5xx is a network fault like the manifest's, and retryable. Then, as
before, the artifact must hash to the SHA-256 the signed manifest names.

**Which keys.** `TRUSTED_UPDATE_KEYS` in `crates/semaphore-app/src/update.rs` lists the public keys
a build accepts (base64 of the raw 32 bytes); any one verifying is enough, which is what makes
rotation possible. The first key's PEM is committed as `packaging/update-signing-key.pub.pem`
(CI verifies with it, and a test checks it is in the list). The private key is the repository
secret `NATIVE_UPDATE_SIGNING_KEY` and exists nowhere else in the repository.

**When a signature is required** (`signature_policy` in
`crates/semaphore-platform-desktop/src/update/signature.rs`, every cell unit-tested):

| Feed | `SEMAPHORE_UPDATE_PUBLIC_KEY` | Check |
|---|---|---|
| the build's own (`SEMAPHORE_UPDATE_MANIFEST_URL`) | ignored | required, against `TRUSTED_UPDATE_KEYS` |
| `SEMAPHORE_UPDATE_URL`, https | not set | required, against `TRUSTED_UPDATE_KEYS` |
| `SEMAPHORE_UPDATE_URL`, https | set | required, against that key only |
| `SEMAPHORE_UPDATE_URL`, loopback | not set | none: transport plus hash (the w13 rig, tests) |
| `SEMAPHORE_UPDATE_URL`, loopback | set | required, against that key only |
| `SEMAPHORE_UPDATE_URL`, either | set, not a key | updates off ("The update signing key this build was given isn't one.") |

`SEMAPHORE_UPDATE_PUBLIC_KEY` takes a PEM `PUBLIC KEY` block, the base64 of its DER, or the base64
of the raw 32 bytes. So a remote feed is never unchecked; only a loopback one without a key is.

**Where the maths is.** The Ed25519 check is ring's (`semaphore_net::ed25519::verify`), already in
the graph through rustls; the policy and the fetch are in `semaphore-platform-desktop`, which is
handed the function (`update::Ed25519Verify`) because ring needs MSVC headers that crate's
Windows check in the build image doesn't have. Its tests use a SHA-256 stand-in for the plumbing;
`semaphore-net`'s tests verify a signature OpenSSL made (`fixtures/update-signature/`: a manifest,
its signature and the throwaway key's public half only).

**Redirects.** The updater has its own HTTP client (the app's TLS trust, its own rules): every
redirect hop is checked before it is followed, and must be `https` without a user name or password.
Plain `http` is followed only to a loopback address *and* only when the request itself started at
a loopback address (the rig, the tests); an https release host can never send the client to
`http://127.0.0.1:…`. At most 10 hops. Where the response finally came from is checked again by
the same rule. A refused redirect is a refusal (not retried as a network fault).

### Where the feed comes from

The app checks only when it was built with a feed and this copy can update:

- the build-time constant `SEMAPHORE_UPDATE_MANIFEST_URL`, which only `native-build-release.yml` sets
  (for `release.yml`),
  to `https://github.com/semaphore-chat/semaphore-chat/releases/download/native-preview-feed/latest.json`
  (the feed release, below). Local and `native-package.yml` builds of their own leave it empty,
  so they have nothing to check and their settings say so;
- `SEMAPHORE_UPDATE_URL` overrides it at run time and is held to the same rule (HTTPS, or loopback
  for a test), so an override cannot point the app at a plain-HTTP feed; its signature check is
  the table above;
- if this build's version isn't a semantic version, or its architecture isn't `x86_64`/`aarch64`,
  the updater stays off.

`InstallEnv::current()` (`crates/semaphore-platform-desktop/src/update/install.rs`) decides what
this copy is, without writing anything:

| Copy | Detected by | An update |
|---|---|---|
| AppImage | `$APPIMAGE` names a regular file, the running executable is inside `$APPDIR` (the image's mount: so this process runs from that image), and the file's folder is the user's own (owned by them, not writable by group or others, so not `/tmp`) and writable | replaces that file, then restarts |
| `.deb` | the executable is under `/usr` or `/opt`, is not writable, and `/etc/os-release` is Debian-like | downloads the package; the app shows how to install it |
| `.rpm` | the same, on a Fedora-like (`dnf`) or SUSE-like (`zypper`) distribution | the same, with that manager's command |
| Windows installer copy | the running `semaphore-app.exe` sits directly in the folder the installer registered (`InstallLocation` under `HKCU\Software\app.semaphorechat.semaphore`), and that folder is the user's own: owned by them, not a link, and its access list lets nobody but them, `SYSTEM` and Administrators change it (`update/acl.rs`) | downloads the installer; "Restart to update" runs it silently and it starts the app again |
| Windows portable zip | any other Windows build: no registration, an executable elsewhere (a zip unpacked beside an installed copy), or a registered folder others can write | announces the release; opens the release page, downloads nothing |
| anything else | a checkout, a sandbox, a package in a directory the user owns, a distribution it doesn't recognise, an AppImage in a shared folder | never updates |

`APPIMAGE`/`APPDIR` alone prove nothing: an AppImage runtime exports them to everything it starts,
so a `.deb` build or a checkout started from an AppImage-packaged terminal inherits the terminal's.
Without the executable inside `$APPDIR` they are ignored and the copy is judged like any other
executable. An AppImage whose folder others can write is not updated at all: the temporary and
backup names beside it couldn't be trusted.

The Windows registration is the same kind of hint: it says where *an* installed copy lives, not
that this process is it. A portable zip run on a machine that also has the installed app would
otherwise download the installer and upgrade the other copy, so only an executable directly in
the registered folder counts (not a subfolder, not a folder whose name merely starts the same).
The registry is read once, in `InstallEnv::current()`; `InstallEnv::detect()` stays a pure
function of the fields, which is what the tests build on Linux.

Checks run three seconds after the app starts and then hourly, as Electron's do
(`electron/main.ts`'s `setupAutoUpdater`), and "Check for updates" in Settings > Desktop app runs
one at once. **One check or download runs at a time**: a check started while another (or a
download) is running does nothing. A newer release found while an update is downloaded replaces
it; a failed check, a feed with the same or an older version, or a newer release whose download
fails leaves the downloaded update "Ready". A release whose artifact didn't match its hash (or
was larger than it said) isn't fetched again by the hourly check, only by "Check for updates" or
Retry. The manifest fetch must finish within 30 s; a download that moves less than 64 KiB in a
minute is given up.

### Per format

| Format | Native | Electron (electron-updater 6.8.3) |
|---|---|---|
| AppImage | downloads beside the running file (`<file>.part`, created new, 0600, no symlink followed), reads it back and checks its size and SHA-256, gives it the replaced file's permission bits, keeps the old file as `<file>.old`, renames the new one into place, and offers "Restart to update" (see "Restarting" below) | `AppImageUpdater.doInstall` deletes the running file (`unlinkSync`) and moves the download into its place, then starts it |
| `.deb` | downloads to `<cache>/updates/`, then shows the folder and `sudo apt install '<path>'` (apt, not `dpkg -i`, so a release with a new dependency installs). It does not elevate or install | `DebUpdater` runs `dpkg -i` (and `apt-get -f -y` on failure) through `pkexec`/`sudo` |
| `.rpm` | the same, with `sudo dnf install '<path>'` or `sudo zypper install '<path>'` | `RpmUpdater` runs `dnf`/`zypper` through `pkexec`/`sudo` |
| Windows installer copy | downloads the `windows-nsis` artifact to `<cache>/updates/` (a folder the access-list check accepts; created new, never through a link) under the same size, https, redirect and SHA-256 rules, removes older installers, and offers "Restart to update" (see "Restarting" below). Nothing runs until the user restarts | `NsisUpdater` downloads the installer and runs it with `--updated /S` on quit or `quitAndInstall` (elevating through `elevate.exe` for a per-machine install) |
| Windows portable zip | announces the version; the card's Release page link is the manifest's `notes_url`, the versioned release's page with both Windows files; nothing is downloaded | n/a (electron-builder ships NSIS/MSI) |

Native never asks for elevated rights: installing a package is left to the user's package manager.
The update card and Settings > Desktop app show the command, with "Copy command" to put it on the
clipboard. A path that no command can name (not UTF-8) gets no command and no button, only the folder.
That is a deliberate difference from Electron, which installed `.deb`/`.rpm` under `pkexec`.

A Windows installer left in `<cache>/updates/` is removed on the next start: either it ran (this
is the new build) or the user never restarted, and the check downloads the current one again, so
an old installer is never run. Right after an update the installer that started the new build
may still be running, and Windows won't delete it; the sweep removes everything else and the
start after that removes the installer.

The old AppImage's `.old` copy is removed on the next start, which proves the new file runs. An
update that fails (a dropped transfer, a wrong hash, a full disk), or an app that quits mid-download,
leaves the running file alone and the partial download deleted; a `.part` left by a killed process
is removed at the next start. A completed package download removes older packages from
`<cache>/updates/`. A package path that isn't UTF-8 gets no command (a lossy one would name another
file); the card points at the folder instead.

**No automatic rollback.** If the new AppImage doesn't start, nothing switches back on its own:
until the next successful start removes it, the previous build is `<file>.old` beside it, and the
user can rename it back.

### Restarting

"Restart to update" is refused during a call (restarting would end it): the card says to leave
the call first, and Retry brings the restart back. Otherwise the app starts the new AppImage
*before* quitting, with `--after-update`, the launch's `--server` if it had one, and the
environment without the old image's traces (`APPIMAGE`, `APPDIR`, `ARGV0`, `OWD` dropped, entries
inside the old mount removed from `PATH`-like lists), in the folder the user launched from. If it
can't be started, the app keeps running and the card says why. If it starts, the app quits; after
its shutdown it stops the single-instance listener, removes the socket and unlocks, in that order
(`ServingInstance::release`). The new build, meanwhile, waits on the lock itself
(`instance::acquire_after_update`) instead of handing its launch to the running app as a second
launch would, so it becomes the primary exactly when the old one lets go, however long shutting
down takes (if the old process dies instead, the kernel frees the lock with the same result). A
new build that waited 60 s without getting the lock exits and leaves the old app running.

For the Windows installer copy, "Restart to update" (also refused during a call) runs the
installer instead, and quits. Before starting it, `update::installer::launch` checks again that
its folder is still the user's own and that the file, opened through a handle that shares it for
reading only (so it can't be changed or deleted until the process has started), still hashes to
the SHA-256 the signed manifest named; a file that doesn't is never run. The command line is the
installer's path and the two fixed flags `/S /RELAUNCH`, nothing else: no path, server address or
other text from the user or the feed. It starts detached, in the cache folder. The installer
(`/S /RELAUNCH`, see "Silent switches") checks up to 30 times, half a second apart, for the app
to quit (15 s or more: each check also runs `tasklist`), closes it if it hasn't, upgrades in
place, and starts the installed `semaphore-app.exe` again as the same user.

Unlike the AppImage restart, the relaunch drops a `--server <url>` the app was started with: the
relaunched app opens the server signed in to last (`last-server`), which is the same one unless
`--server` named a server never signed in to. Carrying it would put a user-supplied URL on the
installer's command line (and NSIS would have to validate it); the command line stays the two
fixed flags instead.

If the installer can't be started (missing, changed, unreadable, a folder others can now write, a
refused `CreateProcess`), the app keeps running and the card shows why, with Release page (the
manifest's `notes_url`) and Retry. The app also forgets that installer and deletes it, so Retry
downloads the release again rather than offering the same file.

If the silent install itself fails (for example the previous version can't be removed), the
installer's `.onInstFailed` starts whatever copy is still installed and leaves an
`install-failed` marker in its own folder (`<cache>/updates`). The next start reads and removes
it, and when the check has the installer ready again the card says "The update to version X
didn't install." with Release page and Retry (Retry offers "Restart to update" again). If the
failure removed the installed copy, nothing starts and the marker waits for the next start.

Quitting without restarting installs nothing: unlike
electron-updater, which runs the installer on quit, the AppImage flow this follows only applies
an update when the user restarts into it.

### What the user sees

A card in the shell's bottom-left notice corner, above the connection chip, with Electron's
states and wording: "Version 1.4.0 is available." (with Release notes), "Downloading update...
40%" and a progress bar, "Update downloaded! Version 1.4.0 is ready to install." with "Restart to
update", the download's install command for a package, and a failure with "Retry" when asking
again could work. The card can be dismissed per version (saved in `settings.json` as
`dismissed_update`), and a dismissed failure stays away until the next attempt. Settings > Desktop
app carries the same status and the manual check, the running version in its About section, and,
when updates are off, why (no feed, or an install that can't update).

## Sizes

The `dist` binary and the three packages built from it (version 0.10.0, 2026-11-12). The
installed tree is the same in all three; the AppImage adds its runtime (about 0.9 MB).

| What | Bytes | MiB |
|---|---:|---:|
| `semaphore-app` (stripped, `dist`) | 76,747,016 | 73.2 |
| `semaphore-chat-native_0.10.0_amd64.deb` | 22,755,076 | 21.7 |
| `semaphore-chat-native-0.10.0-1.x86_64.rpm` | 24,432,568 | 23.3 |
| `Semaphore-Chat-Native-0.10.0-x86_64.AppImage` | 30,345,720 | 28.9 |
| installed tree (binary + desktop files + licences) | about 77.6 MB | about 74 |

The RPM payload is zstd (`_binary_payload w19.zstdio`, matching Fedora), the .deb is xz -6, and
the AppImage is a squashfs with appimagetool's block compression.


### Runtime assets

Nothing is read from the installation prefix at run time. Everything the app draws or plays is
compiled in:

| Asset | Where |
|---|---|
| Notification and call sounds (9 WAV files) | `crates/semaphore-app/assets/sounds`, `include_bytes!` in `sounds.rs` |
| Figtree 400/400 italic/500/600, Bricolage Grotesque 600/700 | `crates/semaphore-ui/assets/fonts`, `include_bytes!` in `theme/mod.rs` |
| Emoji names and categories | `crates/semaphore-core/assets/emoji/emoji.json`, `include_str!` in `emoji/mod.rs` |
| The design system's Lucide icons (`design/icons/icons.json`) | `crates/semaphore-design/assets/lucide`, `include_bytes!` in `lounge_icons.rs` |
| gpui-kit's Lucide icons | `gpui-kit-assets`, RustEmbed in the crate |
| Tray/window icon | `crates/semaphore-platform-desktop/assets/icon.png`, `include_bytes!` in `icon.rs` (rendered from `branding/`, see `branding/README.md`) |
| Windows exe icon and version | `packaging/windows/semaphore-chat.ico` and VERSIONINFO, embedded by `crates/semaphore-app/build.rs` (rc.exe, Windows builds only) |

The only files the running app reads are the user's: `settings.json`, `last-server`,
`servers.json` (one that doesn't read is kept as `servers.json.corrupt`), the single-instance
lock/socket, attachments the user picks, and downloads the user chooses. The
package's own icon and `.desktop` file are for the desktop environment, not for the binary. This
was confirmed by running `--version` in a container with no `/usr/share/semaphore` tree and by
reading the asset loaders (`semaphore-ui/src/kit/assets.rs` falls back to gpui-kit's embedded
`Assets`; `semaphore-app/src/files.rs` serves in-memory files under `semaphore-file/`).

## Runtime libraries and the bundle decision

Measured with `readelf -d`, `objdump -T` and `ldd` on the `dist` binary. It needs at most
`GLIBC_2.35` (the Debian 12 build image has 2.36), so the packages declare `>= 2.35`: Debian 12,
Ubuntu 22.04 and newer, and Fedora 45 satisfy it.

### `NEEDED`: declared, never bundled

These are in the package's `Depends` (.deb) / `Requires` (.rpm). All of them are part of a
normal Linux desktop and have a stable ABI. Bundling them would duplicate the system's copies and
make security updates harder.

| Library | Debian/Ubuntu | Fedora | Why |
|---|---|---|---|
| `libc.so.6`, `ld-linux-x86-64.so.2`, `libm.so.6` | `libc6 (>= 2.35)` | `glibc >= 2.35` | the C library; never bundled |
| `libgcc_s.so.1` | `libgcc-s1` | `libgcc` | unwinding for Rust and C++ |
| `libglib-2.0.so.0`, `libgobject-2.0.so.0`, `libgio-2.0.so.0` | `libglib2.0-0` | `glib2` | libwebrtc's Wayland/portal glue and GPUI's D-Bus integration |
| `libpipewire-0.3.so.0` | `libpipewire-0.3-0` | `pipewire-libs` | screen capture and camera access through PipeWire |
| `libasound.so.2` | `libasound2` | `alsa-lib` | ALSA device enumeration/fallback through `cpal` |
| `libxcb.so.1` | `libxcb1` | `libxcb` | X11 connection |
| `libxkbcommon.so.0`, `libxkbcommon-x11.so.0` | `libxkbcommon0`, `libxkbcommon-x11-0` | `libxkbcommon`, `libxkbcommon-x11` | keyboard layout and X11 key handling |

The transitive libraries `ldd` also shows (`libgmodule-2.0`, `libmount`, `libffi`, `libpcre2-8`,
`libz`, `libXau`, `libXdmcp`, `libxcb-xkb`, `libblkid`, `libsystemd`) are dependencies of glib and
PipeWire and are pulled in by their packages. They are not separate package dependencies because
the sonames are implementation details of those packages.

### Opened with `dlopen`: recommended, not required

Missing ones disable a feature rather than stopping the app, so they are `Recommends` (.deb) or
`Recommends` (.rpm):

| Library | Debian/Ubuntu | Fedora | Feature |
|---|---|---|---|
| `libvulkan.so.1` | `libvulkan1` (+ `mesa-vulkan-drivers`) | `vulkan-loader` (+ `mesa-vulkan-drivers`) | the wgpu renderer; without it GPUI can fall back to GL |
| `libEGL.so.1`, `libGL.so.1` | `libegl1`, `libgl1` | `mesa-libEGL`, `mesa-libGL` | the GL fallback |
| `libpulse.so.0` | `libpulse0` | `pulseaudio-libs` | PulseAudio devices through `cpal` |
| `libwayland-client.so.0`, `libwayland-egl.so.1` | `libwayland-client0`, `libwayland-egl1` | `wayland-libs-client`, `wayland-libs-egl` | Wayland windows and capture |
| `libX11.so.6`, `libXext`, `libXfixes`, `libXdamage`, `libXcomposite`, `libXrandr` | `libx11-6`, `libxext6`, `libxfixes3`, `libxdamage1`, `libxcomposite1`, `libxrandr2` | `libX11`, `libXext`, `libXfixes`, `libXdamage`, `libXcomposite`, `libXrandr` | X11 windows and capture |
| `libva.so.2`, `libva-drm.so.2` | `libva2`, `libva-drm2` | `libva` | the VA-API H.264 encoder for screen shares (x86, Intel or AMD GPU, with the GPU's VA driver: `intel-media-va-driver`/`mesa-va-drivers`); dlopened when a share starts, never linked |
| `libdrm.so.2`, `libgbm.so.1` | `libdrm2`, `libgbm1` | `libdrm`, `mesa-libgbm` | DMA-BUF video frames |
| colour emoji font | `fonts-noto-color-emoji` | `google-noto-color-emoji-fonts` | colour emoji (text falls back to the system's fonts otherwise) |
| `xdg-open` | `xdg-utils` | `xdg-utils` | opening links in the browser |
| Secret Service | `gnome-keyring` or `kwallet` | `gnome-keyring` or `kwallet` | the refresh token; the app uses the OS keyring through D-Bus, not libsecret |

### Downloaded at runtime: Cisco's OpenH264

No package contains an H.264 encoder library. Cisco's patent licence covers only Cisco's own
OpenH264 binary, downloaded separately from the app, so where a build has no H.264 encoder of its
own (macOS has VideoToolbox; x86 Linux with an Intel or AMD GPU and its VA driver has VA-API;
everywhere else, Windows included, it needs Cisco's) the app downloads it, without asking, into
`<data dir>/codecs/openh264/` and loads it from there. Settings → Voice & video has the switch (on
by default), a status line and, always, the credit Cisco's licence requires where the user controls
the binary ("OpenH264 Video Codec provided by Cisco Systems, Inc.", condition 3); About shows it too
while the switch is on. Condition 4 (Cisco's licence text in full where licences are shown) is met
by `THIRD-PARTY-LICENCES.txt`, which reproduces `packaging/openh264/BINARY_LICENSE.txt`, a
byte-for-byte copy of <https://www.openh264.org/BINARY_LICENSE.txt>. The version, the URLs' file
names, both SHA-256s (the `.bz2` and the library) and the `.bz2` size are pinned in
`crates/semaphore-media-livekit/openh264.pin`; the steps (private folder, `O_EXCL` temporary
files checked through their descriptors, atomic rename, a load that hashes the very file it
loads) are in `crates/semaphore-app/src/openh264.rs`. The release build checks that the copy
compiled into the prebuilt libwebrtc is never linked (`scripts/check-no-static-openh264.sh`).

### AppImage

The AppImage does **not** bundle glibc, glib, PipeWire, ALSA, xcb, xkbcommon, Vulkan, GL or the
X11 libraries. AppImage's convention is to use the host's system libraries, and bundling these
would either conflict with the user's desktop (glib, PipeWire, systemd) or add LGPL code with
relinking obligations for no benefit: a machine that can show a Window and play a call already
has them. The AppImage test container therefore installs the same declared libraries as the
`.deb` before running it. A fully self-contained AppImage is possible later by copying the
closure into `usr/lib` and setting `LD_LIBRARY_PATH` in `AppRun`, but that is a separate decision.

## Third-party licences

`cargo deny check` remains the CI gate: `native/deny.toml` allows licences by name, so a GPL,
LGPL or AGPL crate fails unless it is one of our own AGPL crates. The package contains no
GPL-licensed code.

`THIRD-PARTY-LICENCES.txt` is generated at package time from:

- `cargo metadata` and `cargo tree` for every normal dependency of `semaphore-app` on Linux
  (name, version, SPDX licence, source);
- `third_party/vendor/webrtc-sys/NOTICE.md` (the vendored notices, including the Apache-2.0 and
  MIT texts);
- a component table for the statically linked libwebrtc;
- Cisco's OpenH264 binary licence in full (`packaging/openh264/BINARY_LICENSE.txt`), with a link
  to its source: the app downloads Cisco's binary at runtime, and condition 4 of that licence
  requires the text wherever licences are shown (the Windows zip and installer get the same
  section from `native-package.yml`);
- the Figtree and Bricolage Grotesque (SIL OFL-1.1), and Lucide (ISC) licence texts (the Windows
  file gets them from `native-package.yml` too).

libwebrtc is statically linked. Its components are permissive except FFmpeg, which WebRTC builds
with `ffmpeg_branding = "Chrome"` and without GPL code: the H.264 decoder, a little libavutil and
— since the player is part of every package (`--features player`) — the demuxers and audio
decoders it uses (AAC included, AAC-LC only; docs/player.md) are LGPL-2.1-or-later. That is not
GPL, and `cargo deny` has nothing to say about a C++ archive, but distributing a statically linked
LGPL component carries relinking terms. The file names the
upstream sources and the LiveKit prebuilt; a release that ships these packages should add the
LGPL written offer (or ship the relinkable objects) and have that reviewed. This is listed under
"Known gaps" below.

## Windows installer

`native/scripts/package-windows.sh` compiles `native/packaging/windows/installer.nsi` into
`Semaphore-Chat-Native-Setup-<version>-x64.exe` and writes the matching
`...x64.exe.sha256` (`sha256sum` format: `<hash>  <name>`). The Windows job of
`native-package.yml` runs it on the runner image's NSIS (3.10, installed with Chocolatey and on
`PATH`; see `actions/runner-images`, `images/windows/scripts/build/Install-NSIS.ps1`) after the
dist exe is built, and uploads the installer and its hash next to the portable zip. The version
comes from `PACKAGE_VERSION`; `--version` / `SEMAPHORE_VERSION` override it. The four-part
file-version resource is derived from it (`1.2.3-rc.1` becomes `1.2.3.0`).

The reference is the Electron installer, `frontend/electron-builder.yml` lines 54-66
(`oneClick: false`, `allowToChangeInstallationDirectory: true`, `createDesktopShortcut`,
`createStartMenuShortcut`, `shortcutName: Semaphore Chat`, `installerIcon`/`uninstallerIcon:
build/icon.ico`) and electron-builder's NSIS templates; its behaviour is summarised below.

| | Electron (electron-builder) | Native |
|---|---|---|
| Mode | assisted; per-user by default, an all-users option elevates through UAC | assisted; **per-user only**, `RequestExecutionLevel user`, never elevates |
| Install directory | `%LOCALAPPDATA%\Programs\Semaphore Chat`, changeable on the directory page | `%LOCALAPPDATA%\Programs\Semaphore`, changeable (see "Beside the Electron app") |
| Shortcuts | Start menu (`%APPDATA%\Microsoft\Windows\Start Menu\Programs\Semaphore Chat.lnk`) and desktop (`%USERPROFILE%\Desktop\Semaphore Chat.lnk`) | the same names; `Semaphore.lnk` where the name already starts something else |
| Add/Remove Programs | `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\<GUID>`: DisplayName `Semaphore Chat <version>`, DisplayVersion, Publisher, DisplayIcon, UninstallString, QuietUninstallString, EstimatedSize, NoModify/NoRepair | `HKCU\...\Uninstall\app.semaphorechat.semaphore` with the same value set |
| `semaphore://` | `HKCU\Software\Classes\semaphore`: `URL Protocol`, `DefaultIcon`, `shell\open\command` = `"<exe>" -- "%1"` (the `--` ends the app's options, so a link can't add one) | the same values the app writes itself (`semaphore-platform-desktop/src/links.rs::registry_values`), so its own status check recognises the registration. The uninstaller also removes the older `"<exe>" "%1"` form, which the app rewrites on its next start |
| Run after finish | finish-page "Run" checkbox | the same |
| Upgrade | closes the running app, runs the previous version's uninstaller silently, then installs | closes the app, installs, then deletes the previous copy's files by name; runs no uninstaller |
| Compression | electron-builder's default (7z/LZMA) | solid LZMA (`SetCompressor /SOLID lzma`) |
| Icon | `frontend/build/icon.ico` | the same file as `native/packaging/windows/semaphore-chat.ico`: both are rendered from `branding/` by `scripts/brand-assets.sh`. The exe embeds it as icon 1, so the shortcuts, `DisplayIcon` and `DefaultIcon` point at the exe |
| App id | `com.semaphorechat.app` | `app.semaphorechat.semaphore`, the native client's own id, so both apps can be installed side by side |

The installer also:

- closes the running `semaphore-app.exe` of the current user before touching its files: an
  interactive install asks first and aborts with exit code 2 on Cancel; `/S` closes it without
  asking; a graceful `taskkill` is retried, then a forced one, then it refuses with a message;
- upgrades without running any uninstaller: the new exe is written beside the old one and
  swapped in, and only after the registry names the new copy are the previous one's files deleted,
  so a failed install leaves a copy that starts;
- deletes the `semaphore://` key on uninstall **only** when it points at the installed exe, so
  uninstalling the native client does not break an Electron install that owns the scheme;
- never deletes the user's data directory (settings, session): Electron's
  `deleteAppDataOnUninstall` defaults to false and this installer has no switch for it;
- adds no services, scheduled tasks, firewall rules or `%PATH%` entries.

### Beside the Electron app

Electron (electron-builder, `productName: Semaphore Chat`) owns
`%LOCALAPPDATA%\Programs\Semaphore Chat`, `Uninstall Semaphore Chat.exe`, `Semaphore Chat.exe`
and the `Semaphore Chat.lnk` shortcuts, and its uninstaller deletes its whole folder. Native
0.10 to 0.14 used the same folder, uninstaller and shortcut names, so installing or updating one
could remove the other. Since then:

- the native folder is `Programs\Semaphore` and its uninstaller `Uninstall Semaphore.exe`;
- an upgrade of a copy recorded in the old default folder, or in any folder that also holds
  `Semaphore Chat.exe`, moves to the new default. `/D=` into a folder holding Electron is
  redirected the same way. Any other chosen folder stays;
- the old `Uninstall Semaphore Chat.exe` is deleted only if its version resource's
  `FileDescription` is `Semaphore Chat installer` (every native installer's). Left in Electron's
  folder it would read native's new `InstallLocation`, and Electron's next update runs it. It is
  never run, and Electron's (another description) is left alone;
- a `Semaphore Chat.lnk` that starts something other than `semaphore-app.exe` is left alone, and
  native's shortcut is named `Semaphore.lnk`. The uninstaller deletes only shortcuts that start
  its own exe.

Not covered: a pin to the taskbar made on the old folder's exe points at a file that is gone
after the move, and has to be pinned again. Electron's own installer and uninstaller still
replace or delete `Semaphore Chat.lnk` even when it is native's; the next native update creates
it again.

### Silent switches

| Switch | Effect |
|---|---|
| `/S` | Silent install or uninstall (no pages, no prompts; a running app is closed without asking) |
| `/D=<dir>` | Install directory (NSIS convention: last argument, unquoted, absolute) |
| `/RELAUNCH` | With `/S` only (read with `GetOptions`): check up to 30 times, half a second apart, for the running app to quit before closing it; start the installed `semaphore-app.exe` once the install succeeded, as the installing user (the installer is per-user, never elevated); on a failed install, start whatever copy is still installed and write `install-failed` beside the installer for the app to report. The updater's "Restart to update" runs `/S /RELAUNCH` |
| `/currentuser` | Ignored (unknown switches are ignored); there is no all-users mode |
| `Uninstall Semaphore.exe /S` | Silent uninstall (`QuietUninstallString` points here) |

There is no license page, matching the commented-out `license` option in
`frontend/electron-builder.yml`; the third-party licences are installed as
`THIRD-PARTY-LICENCES.txt` next to the exe, with the project's licence as `SEMAPHORE-LICENSE.md`
(a distinct name, so a `LICENSE.md` already in the chosen folder is left alone). The zip carries both
under the same names; the Linux packages have the licence as `LICENSE.md`.

### Not done

- **Signing.** The installer and the exe are unsigned, so SmartScreen warns and no auto-updater
  can trust them. One clearly marked placeholder step in the workflow shows where `signtool`
  goes (on the exe before packaging and on the installer after).
- **Auto-update hook.** The updater runs the installer with `/S /RELAUNCH` (see "Auto-update",
  "Restarting"); there is no `--updated` handling as electron-builder's has, because nothing in
  the native app needs to know it was just updated.
- **MSI.** Not built. NSIS is what the Electron app ships, and WiX would need a second toolchain
  for no user-visible gain.
- **Per-machine install, AUMI, components page.** Electron's installer offers an all-users mode
  by elevating; the native one is per-user only. electron-builder sets the AppUserModelID on the
  shortcuts with the third-party `WinShell` plug-in; this installer uses stock NSIS only, so the
  app stamps the ID on the Start menu shortcut itself at start-up
  (`semaphore-platform-desktop/src/identity.rs`, only when the shortcut starts that exe), which
  keeps a pinned shortcut and the running window on one taskbar button. That holds for pins made
  after the first start of a build with this step: a taskbar or Start pin made on an earlier
  version keeps the ID it had then, and may need unpinning and pinning again. The same start-up step
  gives toasts the app icon (`IconUri` under `HKCU\Software\Classes\AppUserModelId\<id>`, a
  PNG in the data directory). There is no components page (Electron has none either without custom NSIS code).

### Licences of the installer itself

NSIS is zlib-licensed (`COPYING` in the NSIS distribution; Debian's `nsis` 3.08-3+deb12u1
lists `Zlib` as its main licence). The script uses only the compiler's stock headers and
plug-ins: `MUI2`, `LogicLib`, `x64`, `FileFunc`, `System.dll` and `nsExec.dll`, plus NSIS's own
wizard bitmap. The solid-LZMA compressor is the LZMA SDK, covered by the package's
`lzma-cpl-exception` stanza (the package also lists bzip2, Expat, NTP and wxWindows for other
bundled pieces). These are compiler/runtime terms and add nothing to the installer or to the
application it installs. No third-party NSIS plug-in (`nsProcess`, `WinShell`, `StdUtils`,
`SpiderBanner`, ...) is used, so nothing else adds terms.
`native/scripts/test-package-windows.sh` fails if one appears. The icon is the repository's own
(`frontend/build/icon.ico`, the Electron installer's), not a new asset.

### Verifying it on Linux

`native/scripts/test-package-windows.sh` runs in `native/docker/Dockerfile.nsis` (Debian 12,
stock NSIS 3.08, `7z`) with no network:

- compiles the script with `-WX` (warnings are errors) for `0.10.0` and a prerelease
  `1.2.3-rc.1`;
- checks the artifact name, the `.sha256` content and `sha256sum -c`;
- lists the installer with `7z` and requires the exe, `THIRD-PARTY-LICENCES.txt`,
  `SEMAPHORE-LICENSE.md` and `Uninstall Semaphore.exe` inside, solid LZMA and NSIS-3 Unicode;
- from the script text: every registry key written by the install section is deleted by the
  uninstall section (directly or through a parent key), every shortcut that can be created is
  removed, and only when it starts this copy, each installed file has its own `Delete` and the directory is removed only if empty, `%APPDATA%` is never touched,
  `semaphore://` has `-- "%1"`, and the Add/Remove Programs values exist;
- the rules under "Beside the Electron app": the names, when a copy moves, no uninstaller run;
- the updater's run: `/RELAUNCH` is read with `GetOptions` only when silent, the install waits
  for the app before closing it, the installed exe is started with a plain `Exec` (no `runas`,
  no elevation) from `.onInstSuccess`, and from `.onInstFailed` the registered copy if it still exists, which
  also writes the `install-failed` marker the app reads; the flags match `INSTALLER_ARGS` in
  `update/installer.rs`.

The updater's Windows-only code runs on a real Windows runner in the `windows-link` job of
`native.yml` ("Windows-only updater tests", the `windows_only_*` tests): the owner and
access-list check on a new `%LOCALAPPDATA%` folder (plain and `\\?\` canonical paths) and its
refusal of `C:\ProgramData` and `C:\Windows\Temp`; the installer lock (writing, renaming and
deleting the checked file fail while its handle is held, and `CreateProcess` on it succeeds);
and reading a value from a temporary HKCU key.

This proves the installer compiles and describes what it will do; it cannot install, start or
uninstall it. That needs Windows.

### After merge: check on the Windows runner

The workflow uploads `native-windows-installer`; run these against a Windows machine (or a
disposable VM) with the artifact from the *next* `native-package` run:

1. Run `Semaphore-Chat-Native-Setup-<version>-x64.exe` interactively. The directory page shows
   `%LOCALAPPDATA%\Programs\Semaphore`; no UAC prompt; the finish-page Run box starts the
   app; both shortcuts exist.
2. Sign in, then open `semaphore://join/<code>` from `Start > Run`: the running app (or a fresh
   one) receives the link. `reg query HKCU\Software\Classes\semaphore\shell\open\command`
   shows `"<install dir>\semaphore-app.exe" -- "%1"`.
3. Settings > Apps lists `Semaphore Chat <version>` with the icon, publisher and a non-zero
   estimated size.
4. Upgrade: install an older build, start it, then run the newer installer. The app closes
   (after the OK prompt when interactive), the upgrade completes, there is still exactly one
   entry in Settings > Apps, and the shortcuts still work.
5. Silent: `Semaphore-Chat-Native-Setup-<version>-x64.exe /S /D=C:\Temp\sc-test`, exit code 0,
   no window; then `"C:\Temp\sc-test\Uninstall Semaphore.exe" /S`, exit code 0; the
   directory, shortcuts, ARP entry and `HKCU\Software\app.semaphorechat.semaphore` are gone and
   the app's data directory is still there.
6. Update (epic #848 A7): install 0.1.0 with the installer, publish 0.1.1 to the feed, start
   0.1.0. The card shows "Update downloaded!" with Restart to update; restarting closes the app,
   shows no UAC prompt (note any SmartScreen or antivirus prompt: the installer is unsigned and
   runs silently), and 0.1.1 starts on its own; Settings > Apps shows 0.1.1 once. A portable zip
   of 0.1.0 on the same machine only announces 0.1.1.
7. If the Electron app is installed too: note which app opens `semaphore://` after each install,
   then uninstall the native client and confirm the Electron registration still works.
8. The shared folder (native 0.14.0 and the Electron installer, each order, then the new native
   installer; take a VM snapshot first). In each case Settings > Apps must still uninstall
   Electron without removing native, and the reverse.
   - **Native 0.14.0 only.** Update it through the app. It restarts from `Programs\Semaphore`,
     `Programs\Semaphore Chat` is gone, one Settings entry, both shortcuts start the new exe,
     `semaphore://` opens it. A later update stays in `Programs\Semaphore`.
   - **Electron, then native 0.14.0, then new.** Native moves; `Semaphore Chat.exe` stays and
     starts; `Uninstall Semaphore Chat.exe` is gone (Settings cannot uninstall Electron until
     Electron's next update or reinstall writes it again: check that reinstalling does, and that
     native survives it).
   - **Native 0.14.0, then Electron, then new.** Native moves; `Semaphore Chat.exe`, its
     uninstaller and its `Semaphore Chat.lnk` shortcuts are unchanged; native's shortcuts are
     `Semaphore.lnk`. Uninstall native: Electron still starts. Repeat, uninstalling Electron
     instead: native still starts.
   - A custom folder without Electron stays where it was chosen, with other files in it kept.

### Known limits

`windows-latest` currently runs two image generations (Windows Server 2022 and 2025), both
listing NSIS 3.10; the job asserts `makensis -VERSION` before building. Debian's NSIS is 3.08,
older than the runner's; the script uses only long-standing NSIS 3 features, and the `-WX`
compile on both versions is the guard.

## CI

`.github/workflows/native-package.yml` has two jobs:

- **linux-packages** (`ubuntu-latest`, 120 min): checkout, `scripts/package-linux.sh`,
  `scripts/test-packages.sh`, upload `native/dist-packages/*` as `native-linux-packages`.
- **windows-portable** (`windows-latest`, 120 min): rustup from `rust-toolchain.toml`, the same
  `fxc.exe` and vendored-renderer checks as `native.yml`, `cargo build --locked --profile
  dist -p semaphore-app --features player` with `SEMAPHORE_PACKAGED=1`, `dumpbin /dependents` (fails if a
  non-system DLL is needed), and a zip with the exe, both licence files, the generated
  third-party list and a README, uploaded as `native-windows-portable`. Then it asserts
  `makensis -VERSION`, runs `scripts/package-windows.sh` (the installer and its `.sha256`) and
  uploads them as `native-windows-installer`. Signing is a clearly marked placeholder step, not
  a build step (see "Windows installer", "Not done").

`native-build-release.yml` calls it (`workflow_call`, inputs `version`, `update_feed_url`, `release`):
that is the only build that compiles a feed in, and with `release` the Windows job also checks
`semaphore-app.exe --version` prints the release version. Next to it, `native-build-release.yml`'s own
`android` job builds the signed release APK (`scripts/android.sh --release`; see "Android release
APK") and hands it to the `assemble` job. **The desktop release waits on it**: `assemble` needs
`android`, so a failed Android build, a missing `ANDROID_*` secret or a certificate that isn't the
pinned one also stops the Linux and Windows packages from being published. `native-android.yml`
runs the same release path with a throwaway key on every pull request that touches `native/`, so
such a break shows before a tag. See "Releasing".

Triggers: `workflow_dispatch` (optional `version` input) and pull requests whose paths match the
packaging scripts, the package Dockerfiles, the NSIS script and its icon, the app
crate, the workspace manifests, the app's `semaphore://` registration or the workflow itself.
There is no `push`/tag trigger. Workflow permissions are `contents: read`, and the jobs only
upload artifacts: no release, tag, registry push or publish step. Actions are pinned to full
commit SHAs (`actions/checkout` v7 and `actions/upload-artifact` v7).

## Releasing

From 0.12.0 on, the native clients ship in **the** release: a `vX.Y.Z` tag builds them, and `.github/workflows/release.yml` publishes everything in one GitHub release
`vX.Y.Z`, titled `Semaphore Chat X.Y.Z`. Native's version is the release's (0.1.1 jumped to
0.12.0; the updater compares semantic versions and has no channels, and the Android versionCode
goes 1001 → 12000). Docker images and the Helm chart come from the same tag through
`docker-publish.yml` and `helm-publish.yml`, which never touch the GitHub release.

A patch release can leave out the server or the apps, with a `Parts:` line in its `CHANGELOG.md`
section (CLAUDE.md, "Cutting a release"; `.github/scripts/release-parts.sh`), and can ship only one
of the apps (below). Without the server, the native release is made as below and no
images or chart are published. With `Parts: Server`, nothing native is built: the release is
`Server X.Y.Z` with notes only, it is not "Latest" (so the stable links keep working) and the feed
doesn't move. A version the apps skipped is never built for them later.

### Releasing one app

An Android-only or desktop-only hotfix is the normal hotfix (CLAUDE.md, "Cutting a release"), with
`Parts: Android` or `Parts: Desktop` in the version's changelog section. The last Android app
released must be 0.17.0 or later: an older one reads only the feed's top-level version.

1. Fix it on `main`, then `git fetch origin --tags && git switch -c hotfix/X.Y.Z <newest v* tag>`
   and cherry-pick the fix. A change to the shared core changes both apps: ship both.
2. Add the changelog section with its `Parts:` line, commit and push the branch.
3. Dry run: `gh workflow run release.yml --ref hotfix/X.Y.Z -f version=X.Y.Z`. In the artifact
   `release-X.Y.Z`: the new files of that app only, the five fixed names, and in
   `native-latest.json` two different versions (top level: desktop; the `apk` entry: Android).
4. Tag it on the hotfix branch (step 3 of "Procedure", below), then check the feed, that the
   released app offers the update and that the other says it is up to date. Copy the changelog
   section to `main`.

What the workflows do: only that app is built. `previous_tag`, the newest earlier release that
published the left-out app, gives its `native-latest.json`, which `scripts/previous-manifest.sh` checks
against the committed public key (no secret, so dry runs do it too). The new manifest copies the
other app's entries from it unchanged, so it still lists all six packages; a desktop-only one
keeps the APK entry, and an Android-only one keeps the top-level version and notes link. The other
app's fixed-name downloads are fetched from the releases those entries name, checked by size and
SHA-256, and put on the new release, which is "Latest". It is titled `Semaphore Chat X.Y.Z` with a
new APK, else `Desktop X.Y.Z` (so Obtainium's title filter passes it over). `SHA256SUMS` covers
every asset. The feed compares both versions and doesn't move if either would go back.

If the update signing key was replaced since the previous release, its manifest doesn't verify:
ship both apps.

### How the release is built

`release.yml`, on a `v*.*.*` tag that ships the apps:

1. `prepare` resolves the version (plain `X.Y.Z`), reads which parts ship, refuses a version that
   a retired `native-v*` tag already used (the old `native-v0.1.0` and `native-v0.1.1`
   pre-releases still exist), and finds the previous `v*` tag (named explicitly for GitHub's
   generated notes, which could otherwise pick one of those pre-releases).
2. `native` calls `native-build-release.yml`: the packages (`native-package.yml`), the APK and
   the `assemble` job, which signs `latest.json` with `NATIVE_UPDATE_SIGNING_KEY` (read-only
   token; the key in a mode-600 file, removed in an `always()` step) and verifies it with
   `packaging/update-signing-key.pub.pem`. **A native failure fails the release.**
3. `assemble` (read-only) runs `.github/scripts/combine-release.py`: exactly native's packages
   (all six; see "Releasing one app"), its manifest renamed `native-latest.json` (+ `.sig`), five copies of packages under
   stable names (below), and one `SHA256SUMS` over every asset. It refuses a missing, extra or
   wrongly versioned file, two files of one name, and any `latest*.yml`: the old Electron app
   (last built for 0.16.1) reads those from the Latest release. The body is
   `.github/scripts/release-notes.sh`: the version's `CHANGELOG.md` section (or GitHub's
   generated notes), "Desktop and Android apps" (`scripts/release-notes.sh --section`), and the
   images and chart.
4. `publish`, the only job that writes the release (and never sees a key), creates it as a
   **draft** with every asset, checks the assets, and publishes it as **Latest** (what the stable
   download links follow). Only then does the `feed` job move the feed
   (`scripts/update-feed.sh`). Nobody, human or updater, sees a release with half its files.
   Both jobs are re-runnable on their own (below, "If a release run fails").

A dispatch is always a dry run, and runs from a branch only.

**Tags are plain `vX.Y.Z`.** A pre-release tag such as `v1.0.0-rc.1` still starts the three
workflows, and each refuses it: nothing is published. Don't push one; dry-run instead.

### Stable download links

Five native packages are on each release a second time, under a name without a version, so
`https://github.com/semaphore-chat/semaphore-chat/releases/latest/download/<name>` always serves
the newest: `Semaphore-Chat-Windows.exe` (the installer), `Semaphore-Chat-Linux.AppImage`, `.deb`,
`.rpm` and `Semaphore-Chat-Android.apk`. The web app's "Get the app" offers
(`frontend/src/utils/nativeApps.ts`) and the docs link these names, so never rename one. No updater
reads them (native reads the feed, which names the versioned files), and they don't match the Obtainium APK filter. They are in
`SHA256SUMS`. The links 404 while "Latest" is a release without them (one made before they existed).

### The update feed

**`native-preview-feed`** (title "Native update feed") is a fixed pre-release whose only assets
are `latest.json` and `latest.json.sig`, copied from the release's `native-latest.json` pair
**after** the release is published. Installed copies read
`.../releases/download/native-preview-feed/latest.json`; the artifact URLs inside point at the
versioned release. The tag keeps its name: every installed copy has that URL compiled in.

**Why not `releases/latest/download/latest.json`.** "Latest" can be any release,
including one without native files (every installed copy would show an update error), it loses the never-backwards rule, and the manifest and its signature are
fetched separately, so "Latest" could move between the two. The feed release has none of these.
The feed never moves backwards, for either app: it compares the top-level (desktop) version and the
APK entry's separately, so re-running an older release leaves a newer feed alone.
`update-feed.sh` never leaves a half-written feed: it uploads the pair under temporary names
(`latest.json.new`, `latest.json.sig.new`), so a failed upload leaves the live pair untouched,
then swaps them in, the signature first (delete the live file, rename the new one), then
downloads both and compares them byte for byte with what it meant to publish. A client that reads
during the swap (seconds) fails that check without retry and succeeds an hour later. A feed that
already serves the pair is left alone, so the script is safe to re-run.

**Manual feed recovery.** If the feed is wrong (a failed swap, a hand edit, a bad release to back
out), download the `release-X.Y.Z` artifact of the release you want the feed at (or that
release's `native-latest.json` and `native-latest.json.sig` assets), check the signature, and run
the script with a token that can write releases:

```bash
gh release download vX.Y.Z --pattern 'native-latest.json*' --dir feed
native/scripts/manifest-signature.sh verify native/packaging/update-signing-key.pub.pem feed/native-latest.json
GH_REPO=semaphore-chat/semaphore-chat native/scripts/update-feed.sh \
  feed/native-latest.json feed/native-latest.json.sig "$(git rev-parse vX.Y.Z)"
```

To move the feed *back* to an older release, the never-backwards rule refuses; delete the feed's
`latest.json` asset first (`gh release delete-asset native-preview-feed latest.json`), then run
the script. The feed is broken for the minute in between. The next release must then ship the app
you backed out: a release that leaves it out carries its entries from the newest **published**
release, not from the feed, and would offer the bad build again.

Versions are plain `X.Y.Z` (the Windows package step takes no `-rc.1`), validated before anything
builds; the packages are built as that version, assembly refuses a file whose name carries
another one, `test-packages.sh` checks each Linux binary's `--version` against its package, and
the Windows job checks the exe's.

### Procedure (owner)

The release steps are the repository's (CLAUDE.md, "Cutting a release"); for native:

1. **Dry run first**, from the commit you mean to release: Actions > Release > Run workflow,
   `version` = `X.Y.Z` (CLI: `gh workflow run release.yml -f version=X.Y.Z`). It builds
   every native package with the feed URL compiled in, signs with throwaway keys, uses no
   secret, creates no tag or release, writes the notes into the run summary and uploads the
   whole release (`assets/` and `notes.md`) as the artifact `release-X.Y.Z`. A pull request that
   touches the release plumbing runs a dry run for the next minor version, of what it can affect
   only: one that changes one app's packaging just builds that app, so the full check is this one.
2. Check the artifact: install a package, `semaphore-app --version`, read `notes.md`.
3. **Publish** by pushing the tag, on the commit you dry-ran: `git tag -a vX.Y.Z -m "vX.Y.Z" &&
   git push origin vX.Y.Z`. A full release is tagged on `main`; a hotfix on its `hotfix/X.Y.Z`
   branch, not on `main` (`git switch hotfix/X.Y.Z && git pull --ff-only` first). Before tagging a hotfix that ships
   the server, run `gh workflow run docker-publish.yml --ref hotfix/X.Y.Z` **without** a version
   and wait for it: it builds and scans the images, and pushes them under the branch name and
   `sha-` tags only (never `latest`, `main` or a version).
   (Dispatch never publishes: a tag created by the workflow's token would not start
   `docker-publish.yml` and `helm-publish.yml`.)
4. Verify: `gh release view vX.Y.Z` lists the native files, `native-latest.json`,
   `native-latest.json.sig` and `SHA256SUMS`, and
   `curl -sL https://github.com/semaphore-chat/semaphore-chat/releases/download/native-preview-feed/latest.json`
   shows the new version; an installed older native copy offers the update within an hour (or
   at once from Settings > Desktop app > Check for updates). A release with `Parts: Server` has
   none of the native files and leaves the feed at the previous version.

### If a release run fails

A failed run publishes nothing it shouldn't: before `publish` nothing is written, the release is a
draft until all its assets are uploaded and checked, and the feed moves last. **Re-run the failed
jobs; never delete a published release.**

- `publish` failed: re-run it. It looks at what the earlier attempt left: no release (create the
  draft), a draft (upload every asset again with `--clobber` and refresh the notes), or a
  published release (only check it holds exactly the expected assets). Then it publishes if that
  hasn't happened.
- `feed` failed, or shows *cancelled*: re-run it alone. GitHub keeps one running and one pending
  job per concurrency group (`native-release-feed`); a third
  arrival cancels the pending one before it starts. Nothing is half-written; it only needs a
  re-run. If re-running isn't possible, use "Manual feed recovery" above.
- `feed` failed with "one app is newer and the other would go back": an earlier release published
  after this one was built, so this one carries the older build of the other app. The feed is
  unchanged. Release the next version of this release's app: it carries the newer build.
- A build job failed: a re-run fixes a passing fault. For a code fault, fix it on `main` and tag
  the **next** version (release tags can't be moved or deleted); for a failed hotfix, cherry-pick
  the fix onto its branch and tag the next version there. If the failed version had a
  `Parts:` line or was a full release, list in the next one every part
  that isn't published yet: CI asks what was published, and a failed tag doesn't count for what
  it didn't publish.

If a published native build turns out bad, stop further uptake by moving the feed back to the
previous release (above; copies already updated don't go back), and fix forward with a patch
release (Android can't take a lower versionCode).

### Key rotation

1. Generate the new pair offline: `openssl genpkey -algorithm ed25519 -out new.pem` and
   `openssl pkey -in new.pem -pubout`.
2. Add the new public key (base64 of the raw 32 bytes: the last 32 bytes of the PEM's DER,
   `openssl pkey -pubin -in new.pub.pem -outform DER | tail -c 32 | base64`) to
   `TRUSTED_UPDATE_KEYS`, keep the old one, and release that build **signed with the old key**:
   every installed copy trusts only the old key.
3. Once that release is out, replace `NATIVE_UPDATE_SIGNING_KEY` with the new private key and
   `packaging/update-signing-key.pub.pem` with the new public key (the test requires it to be
   listed), and sign from then on with the new key.
4. Remove the old key from the list after the copies that only know it are no longer expected to
   update (they keep working until then).

### If the key is lost or leaks

- **Lost** (the secret deleted, no copy): installed copies can never verify another release, so
  they never update again. Ship a release with a new key in `TRUSTED_UPDATE_KEYS` and tell preview
  users to install it by hand from the release page; from then on rotate as above. Keep an offline
  copy of the private key to avoid this.
- **Leaked**: anyone with it can sign a feed that installed copies accept, but the artifact still
  has to come from an https URL and match the hash in that manifest. Rotate at once: a release
  that adds the new key and *removes* the leaked one, signed with the leaked key one last time
  (that is the only key the installed copies have), then the new secret and PEM. Copies that
  never take that release remain exposed; say so in the release notes.

## Android release APK

Each release that ships native (`vX.Y.Z`) also
ships `semaphore-chat-native-X.Y.Z-android-arm64.apk`, a signed release build for phones
(arm64-v8a only, Android 8.0 / API 26 and up), built by the `android` job of
`native-build-release.yml` with `scripts/android.sh --release X.Y.Z`. People install it directly
or track it with Obtainium. There is no Play Store or F-Droid listing, and there won't be one.

**Version code.** `versionName` is the release version; `versionCode` is
`major * 1_000_000 + minor * 1_000 + patch` (`0.1.1` is 1001, `1.2.3` is 1002003), so it grows
with every plain `X.Y.Z` release and Android accepts each one as an update.
`scripts/android-version-code.sh` is the only implementation: it refuses anything but `X.Y.Z`,
minor or patch over 999, major over 2099 (Android's limit is 2,100,000,000) and `0.0.0`.
`scripts/test-release-assembly.sh` tests it. The debug build keeps `versionCode 1` and `0.0.0`.

**Build.** `scripts/android.sh --release X.Y.Z [--throwaway-key] [--expect-cert <file>]` builds
the library and bindings as the debug build does, skips the JVM tests (the debug build and its
CI run them) and runs `./gradlew assembleRelease`, **unsigned**: the build container (cargo, its
build scripts and proc macros, Gradle and its plugins, with network access) never gets a key or a
password. Signing is a second container (below). The release build type has R8 and resource
shrinking **off**: JNA, the UniFFI bindings and LiveKit find classes by reflection, and keep rules
for all of them would be a project of their own. It is not debuggable. The script checks the
unsigned APK's contents (as for the debug APK) and, after signing, runs `apksigner verify --print-certs` (one signer, a v2
signature, the certificate's SHA-256 printed) and `aapt2 dump badging` (package
`app.semaphorechat.android`, the expected `versionName` and `versionCode`, `arm64-v8a` alone).

**Signing.** From four environment variables, which the workflow fills from repository secrets
of the same names:

| Secret | What |
|---|---|
| `ANDROID_KEYSTORE_BASE64` | The keystore (PKCS12), base64 on one line (`base64 -w0 release.p12`) |
| `ANDROID_KEYSTORE_PASSWORD` | The keystore's password |
| `ANDROID_KEY_ALIAS` | The key's alias in it: `semaphore-android-release` |
| `ANDROID_KEY_PASSWORD` | The key's password (for PKCS12, the same as the keystore's) |

Only the signing step sees them: a fresh container of the same image, started with
`--network none`, the checkout mounted read-only apart from `android/out/`, and a tmpfs at
`/keys` owned by the user. The variables go in by name only (`docker run -e NAME`, no value on a
command line); the keystore is decoded into `/keys` (never under the checkout) and deleted right
after `apksigner sign --ks <keystore> --ks-pass env:ANDROID_KEYSTORE_PASSWORD --key-pass
env:ANDROID_KEY_PASSWORD`. That container runs nothing but the SDK's `keytool`, `zipalign` (only
if the APK isn't aligned already), `apksigner` and `aapt2`. Without the variables the script
stops, unless `--throwaway-key` asks for a key generated in the signing container for that run
and thrown away: dry runs of the workflow, and every pull request's `native-android.yml` run
(`--release 0.0.1 --throwaway-key`), go through the same signing step that way (as the desktop
dry run does with a throwaway Ed25519 key). A publishing run fails if any of the
four secrets is missing, and passes `--expect-cert packaging/android-release-cert.sha256`, so the
APK must be signed by exactly the certificate whose SHA-256 is committed there.

**Never lose or change the key.** Android installs an update only if it is signed by the same
certificate as the installed app. With a lost or changed key, every user would have to uninstall
(losing the app's local data, sign-in included) and install again. Keep an offline backup of the
keystore and its passwords. Making the key (owner, once):

```bash
keytool -genkeypair -storetype PKCS12 -keystore release.p12 -alias semaphore-android-release \
  -keyalg RSA -keysize 4096 -validity 36500 -dname "CN=Semaphore Chat"
keytool -list -v -keystore release.p12 -alias semaphore-android-release | grep 'SHA256:'
```

Put the SHA-256 (64 hex digits; colons are fine) in `packaging/android-release-cert.sha256`, and
the four secrets in the repository's Actions secrets.

**Debug and release can't be installed side by side.** Both are `app.semaphorechat.android`,
signed by different keys (the debug key lives in the build image's home volume), so Android
refuses to install one over the other: uninstall a debug build before installing a release APK,
and the other way round. One package name keeps push registration, deep links and the
instrumented tests on one identity.

**Updates.** The APK updates itself from the same signed feed as the desktop clients. On launch,
and then at most every six hours while the app is running, it reads `latest.json` and
`latest.json.sig` from `native-preview-feed`, verifies the Ed25519 signature before parsing (the
same trusted keys and policy as the desktop updater), picks the `apk` artifact for `arm64`, and
compares versions. A newer release shows a non-blocking "Update available (X.Y.Z)" row; pressing
Update downloads the APK to the app's cache, checks its exact size and SHA-256 against the signed
manifest, and installs it through Android's `PackageInstaller`. The file is deleted once the
install session has it. On API 31 and later the session asks for no user action, so after the
one-time grant below, later updates install without a tap; older releases show Android's
confirmation.

**The one-time permission.** Android installs an APK only if the app may "install unknown apps".
The first Update explains this and opens this app's page in Settings
(`ACTION_MANAGE_UNKNOWN_APP_SOURCES`); the download waits and continues when the user returns. The
app never asks for it at install time, and the setting can be revoked later.

**The same signing key is mandatory.** Android refuses an APK signed by a different certificate
than the installed app (`INSTALL_FAILED_UPDATE_INCOMPATIBLE`). Every release APK is signed with
the keystore above, so updates work; a build signed with another key (a debug build, a throwaway
signing key, or a future release key) cannot update the installed app. The app says so plainly
and points at the release page, where uninstalling and installing again is the only way over it.
A debug build does not check for updates unless it was built with
`-Psemaphore.updateChecksInDebug=true`, so a development install never tries to replace itself.
Settings → Updates has "Check for updates automatically" (on by default) and "Check now". The
two-version run with throwaway keys, and the failure paths to look at, are in
`native/docs/android-update-test.md`.

**Obtainium, as an alternative.** Obtainium needs no permission of its own and can also update
the app: add the repository URL (`https://github.com/semaphore-chat/semaphore-chat`) with the
GitHub source, set **Filter release titles by regular expression** to `^Semaphore Chat` (releases
are titled `Semaphore Chat X.Y.Z`; the older Electron releases, titled `vX.Y.Z`, carry no APK),
and the APK filter to `android-arm64\.apk$`. A setup made for the 0.1.x previews with the title
filter `^Semaphore Chat native` never sees 0.12.0 or later: change the filter to `^Semaphore
Chat`. **Include prereleases** is no longer needed: the native-only pre-releases are retired and
every APK is on a full release. Do not run both updaters at once: two installs in flight race for
the same package.

## Known gaps

- **Code signing.** Linux packages and the AppImage are unsigned; there is no apt/rpm repository
  or signed AppImage. The Windows exe and the NSIS installer are unsigned, so SmartScreen will
  warn; the RPM test installs with `--nogpgcheck` for the same reason. The update feed itself is
  signed (Ed25519, above), so auto-update trusts the signed manifest's SHA-256, not just HTTPS.
- **Auto-update.** Implemented against `latest.json` (above): AppImage replaces itself and
  restarts; `.deb`/`.rpm` are downloaded and the user installs them; a Windows installer copy
  downloads the installer and runs it silently on "Restart to update"; the portable zip is
  announced only. The feed is signed by `native-build-release.yml` and published by `release.yml` (above). Still
  missing: a first real release proving it end to end, including on Windows the silent run of an
  unsigned installer (SmartScreen, antivirus) and the relaunch, which CI cannot show.
- **macOS.** Not built. GPUI's macOS support exists, but our vendored video-surface patches are
  Linux and Windows only.
- **Flatpak.** Not built. It would need a manifest, the PipeWire and screen-capture portal
  permissions, and a keyring path that works inside the sandbox.
- **Windows installer signing, MSI and update hook.** The NSIS installer is built and checked,
  but it is unsigned (SmartScreen may warn; the updater trusts it through the signed feed's
  SHA-256, not a signature), and there is no MSI. It is per-user only: there is no elevated all-users mode,
  and the installer sets no AppUserModelID on the shortcuts (the app stamps the Start menu one
  at start-up; the desktop shortcut keeps none). See "Windows installer", "Not done".
- **Distribution.** GitHub Releases: the native files ride on every `vX.Y.Z` release (above).
  There is no apt or dnf repository.
- **Coexistence with Electron.** Both applications register `semaphore://` and install a
  `.desktop` entry on Linux; whichever desktop environment chooses last wins. The native
  package's entry is detected as packaged, so the app does not overwrite it in
  `~/.local/share`. The packages use different ids, so both can be installed at once. On
  Windows the native installer writes the same `HKCU\Software\Classes\semaphore` values the
  app does, and its uninstaller removes that key only when it points at the native exe, so
  uninstalling the native client leaves an Electron-owned registration intact.
- **Older distributions.** The highest symbol version is `GLIBC_2.35`, so Ubuntu 22.04 (2.35)
  should work but is not in the test matrix; Ubuntu 20.04 and Debian 11 (2.31) are not
  supported. Supporting them needs an older build image (or a zig/musl build, which libwebrtc's
  prebuilt archive does not allow).
- **AppImage is not self-contained.** See above: it uses the host's desktop libraries.
- **Reproducibility.** The base image digest and Rust/LLVM/appimagetool versions are pinned, but
  Debian's archive and apt.llvm.org are not snapshotted.
- **LGPL relinking.** The FFmpeg part of libwebrtc is LGPL-2.1-or-later, and the packages ship
  its use: the H.264 and AAC decoders, and the player's demuxers. A public release should add the
  written offer or relinkable object files (see the licence section).

## Debug logging: what the lines cover

With "Debug logging" on (24 h) or `SEMAPHORE_LOG=debug`, the native client adds short
`log::debug!` lines through the module logger (default target; `semaphore.log`). They cover state
changes and lifecycle events only — never one line per message, frame, audio packet or render.
The existing `target: "voice"` info lines in `voice.log` are unchanged.

- **Connection and lifecycle:** socket connecting/connected/disconnected with the reason,
  reconnect attempts and backoff delay, token/session refresh attempts and outcomes (failures
  also at info), socket errors and resume/suspend, resync start and result counts, query retry
  decisions (attempt, delay, reason), app focus and suspend/resume, and network changes.
- **REST:** one line per completed request with method, the operation id (generated calls) or a
  fixed path with ids only (hand-written ones), status code and duration in ms; never a path
  value a user typed or a query string. The query retry policy logs its decision in `retry.rs`.
- **Voice and media:** room connect/disconnect and rejoin attempts, LiveKit connection state and
  connection-quality changes, track published/unpublished/subscribed/unsubscribed/muted with
  kind/source, sid and participant id,
  audio/video device selection and changes (kind, default flag; ids hashed where the voice log
  already hashes them), screen share start/stop, and system-audio capture start/stop.
- **App and platform:** window shown/hidden, tray actions, received `semaphore://` link kind
  only, notification shown/clicked ids, and update check start/result.
- **Store and cache:** query fetch start/ok/fail and invalidation with the query key's first
  segment (operation name) and counts; cache misses and retry-due refetches per fetch.

Privacy rule: log identifiers only (channel, community, user, message, track/participant ids).
Never log message text, usernames or display names, emails, avatars or filenames, server URLs or
hostnames, IP addresses, invite codes, tokens, passwords, cookies, headers, request/response
bodies, query strings or device serials. Every line still goes through `semaphore_core::redact`
and address redaction, but the debug lines must be clean on their own.
