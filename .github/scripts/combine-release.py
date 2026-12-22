#!/usr/bin/env python3
"""Combine the Electron and native builds into the asset set of one vX.Y.Z GitHub release.

    .github/scripts/combine-release.py --version 0.12.0 --electron <dir> [--native <dir>] \\
        [--require-signature] --out <dir>

<dir> for --electron holds the electron-build.yml artifacts; --native holds the native release
folder native-build-release.yml assembled (its six packages, latest.json, SHA256SUMS and, from a
signing run, latest.json.sig). Without --native the release ships Electron only
(release.yml's include_native=false).

<out> receives exactly the release's assets:
  - Electron's seven files, unchanged: the Windows installer, its .blockmap, latest.yml, the
    AppImage, .deb, .rpm and latest-linux.yml. electron-updater reads only latest.yml /
    latest-linux.yml and the files those name;
  - native's six packages, unchanged, and its manifest renamed to native-latest.json (and
    native-latest.json.sig): next to latest.yml a bare "latest.json" reads as Electron's. The
    signature covers the bytes, not the name, and release.yml copies the pair to the feed release
    under the names the client fetches (latest.json, latest.json.sig);
  - with --native, a second copy of five native packages under a name without a version
    (STABLE_COPIES), so releases/latest/download/<name> always serves the newest one. The web
    app's "Get the app" offers and the docs link these; no updater reads them;
  - one SHA256SUMS over every other asset, Electron's included (native's own is checked, then
    dropped).

Refuses: a missing or extra file in either set, a file built as another version, an Electron
update manifest for another version, a native SHA256SUMS that doesn't match, two files with the
same name, an Electron file whose name looks native or a native file whose name doesn't, and a
missing signature with --require-signature. Standard library only; tested by
.github/scripts/test-combine-release.sh.
"""
import argparse
import fnmatch
import hashlib
import os
import re
import shutil
import sys

VERSION = re.compile(r"^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(-[0-9A-Za-z.-]+)?$", re.ASCII)

ELECTRON = (
    "Semaphore-Chat-Setup-{v}.exe",
    "Semaphore-Chat-Setup-{v}.exe.blockmap",
    "latest.yml",
    "Semaphore-Chat-{v}.AppImage",
    "semaphore-chat_{v}_amd64.deb",
    "semaphore-chat-{v}.x86_64.rpm",
    "latest-linux.yml",
)
ELECTRON_MANIFESTS = ("latest.yml", "latest-linux.yml")
NATIVE_PACKAGES = (
    "Semaphore-Chat-Native-{v}-x86_64.AppImage",
    "semaphore-chat-native_{v}_amd64.deb",
    "semaphore-chat-native-{v}-1.x86_64.rpm",
    "semaphore-chat-native-{v}-windows-x86_64.zip",
    "Semaphore-Chat-Native-Setup-{v}-x64.exe",
    "semaphore-chat-native-{v}-android-arm64.apk",
)
# native package -> the name of its copy without a version. The web app and the docs link these
# (frontend/src/utils/nativeApps.ts): never rename one. None may match Obtainium's documented APK
# filter (android-arm64\\.apk$), or it would be offered two APKs.
STABLE_COPIES = {
    "Semaphore-Chat-Native-Setup-{v}-x64.exe": "Semaphore-Chat-Windows.exe",
    "Semaphore-Chat-Native-{v}-x86_64.AppImage": "Semaphore-Chat-Linux.AppImage",
    "semaphore-chat-native_{v}_amd64.deb": "Semaphore-Chat-Linux.deb",
    "semaphore-chat-native-{v}-1.x86_64.rpm": "Semaphore-Chat-Linux.rpm",
    "semaphore-chat-native-{v}-android-arm64.apk": "Semaphore-Chat-Android.apk",
}
# native file in its folder -> its name on the release
NATIVE_RENAMES = {"latest.json": "native-latest.json", "latest.json.sig": "native-latest.json.sig"}
# What electron-updater may fetch from a release: its manifests, by name.
ELECTRON_UPDATER_READS = "latest*.yml"


def fail(message):
    sys.exit(f"combine-release: {message}")


def sha256(path):
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def files_in(directory):
    """Every regular file under directory, by base name (artifacts may nest one level)."""
    found = {}
    for root, _, names in os.walk(directory):
        for name in names:
            if name in found:
                fail(f"two files called {name} under {directory}")
            found[name] = os.path.join(root, name)
    return found


def looks_native(name):
    return "native" in name.lower()


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--version", required=True)
    parser.add_argument("--electron", required=True)
    parser.add_argument("--native")
    parser.add_argument("--require-signature", action="store_true")
    parser.add_argument("--out", required=True)
    args = parser.parse_args()

    version = args.version
    if not VERSION.match(version):
        fail(f"version {version!r} is not a plain semantic version (no 'v')")

    plan = {}  # name on the release -> source path

    electron = files_in(args.electron)
    expected = {pattern.format(v=version) for pattern in ELECTRON}
    if set(electron) != expected:
        missing = sorted(expected - set(electron))
        extra = sorted(set(electron) - expected)
        fail(f"the Electron files are not the release's set: missing {missing}, unexpected {extra}")
    for name in ELECTRON_MANIFESTS:
        with open(electron[name], encoding="utf-8") as handle:
            if f"version: {version}\n" not in handle.read():
                fail(f"{name} is not the update manifest of {version}")
    for name, path in electron.items():
        if looks_native(name):
            fail(f"the Electron file {name} is named like a native one")
        if os.path.getsize(path) == 0:
            fail(f"{name} is empty")
        plan[name] = path

    if args.native:
        native = files_in(args.native)
        native.pop("notes.md", None)  # the notes ride in the same artifact
        packages = {pattern.format(v=version) for pattern in NATIVE_PACKAGES}
        allowed = packages | {"latest.json", "SHA256SUMS", "latest.json.sig"}
        required = packages | {"latest.json", "SHA256SUMS"}
        if args.require_signature:
            required.add("latest.json.sig")
        if not required <= set(native) <= allowed:
            missing = sorted(required - set(native))
            extra = sorted(set(native) - allowed)
            fail(f"the native files are not the release's set: missing {missing}, unexpected {extra}")
        # Native's own sums: every package, as assembled and validated.
        listed = {}
        with open(native["SHA256SUMS"], encoding="utf-8") as handle:
            for line in handle:
                digest, _, name = line.rstrip("\n").partition("  ")
                listed[name] = digest
        if set(listed) != packages:
            fail(f"native SHA256SUMS lists {sorted(listed)}, not the six packages")
        for name in packages:
            if sha256(native[name]) != listed[name]:
                fail(f"{name} doesn't match native SHA256SUMS")
        for name, path in native.items():
            if name == "SHA256SUMS":
                continue
            target = NATIVE_RENAMES.get(name, name)
            if not looks_native(target):
                fail(f"the native file {target} isn't named as native")
            if fnmatch.fnmatchcase(target, ELECTRON_UPDATER_READS):
                fail(f"{target} would be read by the Electron updater")
            if target in plan:
                fail(f"{target} is both an Electron and a native file")
            plan[target] = path
        for pattern, copy in STABLE_COPIES.items():
            if copy in plan:
                fail(f"{copy} is both a build's file and a stable copy")
            plan[copy] = native[pattern.format(v=version)]

    os.makedirs(args.out, exist_ok=True)
    if os.listdir(args.out):
        fail(f"{args.out} is not empty")
    sums = []
    for name in sorted(plan):
        target = os.path.join(args.out, name)
        shutil.copyfile(plan[name], target)
        sums.append(f"{sha256(target)}  {name}\n")
        print(f"  {os.path.getsize(target):>11} bytes  {name}")
    with open(os.path.join(args.out, "SHA256SUMS"), "w", encoding="utf-8", newline="\n") as handle:
        handle.writelines(sums)
    print(f"  SHA256SUMS over {len(sums)} files in {args.out}")


main()
