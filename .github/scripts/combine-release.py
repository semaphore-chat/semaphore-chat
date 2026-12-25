#!/usr/bin/env python3
"""Turn the native build into the asset set of one vX.Y.Z GitHub release.

    .github/scripts/combine-release.py --version 0.17.0 --native <dir> [--require-signature] \\
        --out <dir> [--parts desktop|android --carried <dir>]

<dir> for --native holds the native release folder native-build-release.yml assembled (its six
packages, latest.json, SHA256SUMS and, from a signing run, latest.json.sig).

<out> receives exactly the release's assets:
  - native's six packages, unchanged, and its manifest renamed to native-latest.json (and
    native-latest.json.sig). The signature covers the bytes, not the name, and release.yml copies
    the pair to the feed release under the names the client fetches (latest.json,
    latest.json.sig);
  - a second copy of five native packages under a name without a version (STABLE_COPIES), so
    releases/latest/download/<name> always serves the newest one. The web app's "Get the app"
    offers and the docs link these; no updater reads them;
  - one SHA256SUMS over every other asset (native's own is checked, then dropped).

A release of one app (--parts) has only that app's packages in --native. --carried holds the other
app's packages that have a fixed name, downloaded from the releases latest.json names; each is
checked against its entry's size and SHA-256 and goes out under the fixed name only. All five fixed
names are always there, and SHA256SUMS covers every asset.

Refuses: a file named latest*.yml (ELECTRON_UPDATER_READS), a missing or extra file, a file built
as another version, an empty file, a native SHA256SUMS that doesn't match, two files with the same
name, a native file whose name doesn't look native, and a missing signature with
--require-signature. Standard library only; tested by .github/scripts/test-combine-release.sh.
"""
import argparse
import fnmatch
import hashlib
import json
import os
import re
import shutil
import sys

VERSION = re.compile(r"^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$", re.ASCII)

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
# The old Electron app (last built for 0.16.1) reads its update manifests, latest*.yml, from the
# repository's Latest release. No release carries one, so its update check finds nothing to
# download or install (electron-updater reports the missing file as an error). Never add one.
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


def part_of(pattern):
    return "android" if pattern.endswith(".apk") else "desktop"


def carried_over(manifest_path, directory, left_out):
    """{fixed name: path} of the left-out packages, each checked against the manifest's entry."""
    with open(manifest_path, encoding="utf-8") as handle:
        artifacts = json.load(handle)["artifacts"]
    files = files_in(directory)
    copies = {}
    for pattern in left_out:
        if pattern not in STABLE_COPIES:
            continue
        named = re.compile(re.escape(pattern).replace(re.escape("{v}"), r"\d+\.\d+\.\d+"), re.ASCII)
        entries = [a for a in artifacts if named.fullmatch(a["url"].rsplit("/", 1)[-1])]
        if len(entries) != 1:
            fail(f"latest.json has {len(entries)} entries for {STABLE_COPIES[pattern]}")
        name = entries[0]["url"].rsplit("/", 1)[-1]
        path = files.pop(name, None)
        if path is None:
            fail(f"the carried file {name} is missing from {directory}")
        if os.path.getsize(path) != entries[0]["size"]:
            fail(f"the carried file {name} is not the size latest.json says")
        if sha256(path) != entries[0]["sha256"]:
            fail(f"the carried file {name} doesn't match latest.json's SHA-256")
        copies[STABLE_COPIES[pattern]] = path
    if files:
        fail(f"unexpected carried files {sorted(files)}")
    return copies


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--version", required=True)
    parser.add_argument("--native", required=True)
    parser.add_argument("--require-signature", action="store_true")
    parser.add_argument("--out", required=True)
    parser.add_argument("--parts", default="desktop,android")
    parser.add_argument("--carried")
    args = parser.parse_args()

    version = args.version
    if not VERSION.match(version):
        fail(f"version {version!r} is not a plain semantic version (no 'v')")

    parts = args.parts.split(",")
    if not set(parts) <= {"desktop", "android"}:
        fail(f"--parts {args.parts!r} is not desktop, android or both")
    shipped = [pattern for pattern in NATIVE_PACKAGES if part_of(pattern) in parts]
    left_out = [pattern for pattern in NATIVE_PACKAGES if pattern not in shipped]
    if bool(left_out) != bool(args.carried):
        fail("--carried is for a release that leaves an app out, and such a release needs it")

    plan = {}  # name on the release -> source path

    native = files_in(args.native)
    for name in sorted(native):
        if fnmatch.fnmatchcase(name.lower(), ELECTRON_UPDATER_READS):
            fail(f"{name} would be read by the old Electron app's updater")
    native.pop("notes.md", None)  # the notes ride in the same artifact
    packages = {pattern.format(v=version) for pattern in shipped}
    allowed = packages | {"latest.json", "SHA256SUMS", "latest.json.sig"}
    required = packages | {"latest.json", "SHA256SUMS"}
    if args.require_signature:
        required.add("latest.json.sig")
    if not required <= set(native) <= allowed:
        missing = sorted(required - set(native))
        extra = sorted(set(native) - allowed)
        fail(f"the native files are not the release's set: missing {missing}, unexpected {extra}")
    for name, path in native.items():
        if os.path.getsize(path) == 0:
            fail(f"{name} is empty")
    # Native's own sums: every package, as assembled and validated.
    listed = {}
    with open(native["SHA256SUMS"], encoding="utf-8") as handle:
        for line in handle:
            digest, _, name = line.rstrip("\n").partition("  ")
            listed[name] = digest
    if set(listed) != packages:
        fail(f"native SHA256SUMS lists {sorted(listed)}, not the {len(packages)} packages")
    for name in packages:
        if sha256(native[name]) != listed[name]:
            fail(f"{name} doesn't match native SHA256SUMS")
    for name, path in native.items():
        if name == "SHA256SUMS":
            continue
        target = NATIVE_RENAMES.get(name, name)
        if not looks_native(target):
            fail(f"the native file {target} isn't named as native")
        plan[target] = path
    copies = {copy: native[p.format(v=version)] for p, copy in STABLE_COPIES.items() if p in shipped}
    if left_out:
        copies.update(carried_over(native["latest.json"], args.carried, left_out))
    for copy, source in copies.items():
        if copy in plan:
            fail(f"{copy} is both a build's file and a stable copy")
        plan[copy] = source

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
