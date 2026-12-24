#!/usr/bin/env python3
"""Assemble a native release: the files to publish, latest.json and SHA256SUMS.

    scripts/assemble-release.py --version 0.12.0 --tag v0.12.0 \\
        --repo semaphore-chat/semaphore-chat --out <dir> <file>...

The tag is v<version> for a full release (the native files go up next to Electron's, see
.github/workflows/release.yml). A native-v<version> tag (the retired native-only path) is refused.

The files are the packages the release builds: one each of the AppImage, .deb, .rpm (from
scripts/package-linux.sh), the Windows portable zip and the NSIS installer (from
.github/workflows/native-package.yml and scripts/package-windows.sh), and the Android release APK
(scripts/android.sh --release). Each is copied into <dir>, whose contents are then exactly the
release's assets apart from the signature:

  - latest.json: the update manifest (the format in docs/packaging.md, "Auto-update"), with
    every URL pointing at this tag's release assets and notes_url at its release page. It lists
    the desktop artifacts (`arch: x86_64`) and the Android APK (`kind: apk`, `arch: arm64`): the
    desktop updater ignores kinds and architectures it doesn't install, and the Android client
    picks the APK for its ABI;
  - SHA256SUMS: sha256sum lines for every file.

Refuses a version that isn't X.Y.Z, a tag that isn't v<version>, a file whose name
doesn't carry the version (so a package built from another version can't slip in), and a set
that isn't exactly one file of each kind. Run scripts/check-manifest.py on the result.

A release of one app (`--parts desktop` or `--parts android`) takes only that app's files and
needs `--previous <latest.json>`, the manifest of the newest release that shipped the other app (verified
by scripts/previous-manifest.sh). The other app's entries are copied from it unchanged, so
latest.json still lists all six packages; SHA256SUMS lists only the files. The top-level version
and notes_url are the desktop's, so an Android-only release keeps the previous ones; a desktop-only
one gives the copied APK entry the previous top-level pair if it has none of its own.
Standard library only.
"""
import argparse
import hashlib
import json
import os
import re
import shutil
import sys

# What a native release may be called. Plain X.Y.Z: the Windows package step only accepts
# [0-9A-Za-z.] in a version, and every native release is already a GitHub pre-release.
VERSION = re.compile(r"^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$", re.ASCII)

# kind -> (file name pattern with {v} for the version, what it is, the manifest's arch)
KINDS = {
    "appimage": ("Semaphore-Chat-Native-{v}-x86_64.AppImage", "AppImage", "x86_64"),
    "deb": ("semaphore-chat-native_{v}_amd64.deb", ".deb", "x86_64"),
    "rpm": ("semaphore-chat-native-{v}-1.x86_64.rpm", ".rpm", "x86_64"),
    "windows-zip": ("semaphore-chat-native-{v}-windows-x86_64.zip", "Windows zip", "x86_64"),
    "windows-nsis": ("Semaphore-Chat-Native-Setup-{v}-x64.exe", "Windows installer", "x86_64"),
    "apk": ("semaphore-chat-native-{v}-android-arm64.apk", "Android APK", "arm64"),
}
# Which kind a file is, by its suffix.
SUFFIXES = {
    ".AppImage": "appimage",
    ".deb": "deb",
    ".rpm": "rpm",
    ".zip": "windows-zip",
    ".exe": "windows-nsis",
    ".apk": "apk",
}


PARTS = ("desktop", "android")


def part_of(kind):
    return "android" if kind == "apk" else "desktop"


def fail(message):
    sys.exit(f"assemble-release: {message}")


def sha256(path):
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def kind_of(path):
    for suffix, kind in SUFFIXES.items():
        if path.endswith(suffix):
            return kind
    fail(f"which artifact is {path}? (expected one of {', '.join(SUFFIXES)})")


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--version", required=True)
    parser.add_argument("--tag", required=True)
    parser.add_argument("--repo", required=True, help="owner/name on github.com")
    parser.add_argument("--out", required=True)
    parser.add_argument("--parts", default=",".join(PARTS), help="the apps this release ships")
    parser.add_argument("--previous", help="the previous release's latest.json, when an app is left out")
    parser.add_argument("files", nargs="+")
    args = parser.parse_args()

    version = args.version
    if not VERSION.match(version):
        fail(f"version {version!r} is not X.Y.Z (no 'v', no pre-release or build suffix)")
    if args.tag != f"v{version}":
        fail(
            f"tag {args.tag!r} does not name version {version} "
            f"(expected v{version})"
        )
    if not re.match(r"^[A-Za-z0-9-]+/[A-Za-z0-9._-]+$", args.repo):
        fail(f"repository {args.repo!r} is not owner/name")

    parts = args.parts.split(",")
    if not set(parts) <= set(PARTS) or len(parts) != len(set(parts)):
        fail(f"--parts {args.parts!r} is not desktop, android or both")
    left_out = [kind for kind in KINDS if part_of(kind) not in parts]
    if bool(left_out) != bool(args.previous):
        fail("--previous is for a release that leaves an app out, and such a release needs it")
    previous = {}
    carried = {}
    if args.previous:
        with open(args.previous, encoding="utf-8") as handle:
            previous = json.load(handle)
        for entry in previous["artifacts"]:
            if entry.get("kind") in left_out:
                carried[entry["kind"]] = dict(entry)
        absent = [KINDS[kind][1] for kind in left_out if kind not in carried]
        if absent:
            fail(f"the previous manifest has no {', '.join(absent)} to carry over")

    by_kind = {}
    for path in args.files:
        if not os.path.isfile(path):
            fail(f"no file at {path}")
        kind = kind_of(path)
        if kind in left_out:
            fail(f"{path}: this release leaves {part_of(kind)} out")
        if kind in by_kind:
            fail(f"two {KINDS[kind][1]} files: {by_kind[kind]} and {path}")
        expected = KINDS[kind][0].format(v=version)
        if os.path.basename(path) != expected:
            fail(
                f"{path} is not {expected}: the {KINDS[kind][1]} must be built as version "
                f"{version} (a tag whose version doesn't match the build fails here)"
            )
        if os.path.getsize(path) == 0:
            fail(f"{path} is empty")
        by_kind[kind] = path
    missing = [KINDS[kind][1] for kind in KINDS if kind not in by_kind and kind not in left_out]
    if missing:
        fail(f"no {', '.join(missing)} among the files")

    os.makedirs(args.out, exist_ok=True)
    if os.listdir(args.out):
        fail(f"{args.out} is not empty")
    base = f"https://github.com/{args.repo}/releases/download/{args.tag}"
    notes_url = f"https://github.com/{args.repo}/releases/tag/{args.tag}"
    artifacts = []
    sums = []
    for kind in KINDS:
        if kind in carried:
            entry = carried[kind]
            # An APK entry from before it had its own version: the top level was its.
            if kind == "apk" and entry.get("version") is None:
                entry["version"] = previous["version"]
                if previous.get("notes_url") is not None:
                    entry["notes_url"] = previous["notes_url"]
            artifacts.append(entry)
            print(f"  {kind:<13} carried over: {entry['url']}")
            continue
        source = by_kind[kind]
        name = os.path.basename(source)
        target = os.path.join(args.out, name)
        shutil.copyfile(source, target)
        digest = sha256(target)
        size = os.path.getsize(target)
        sums.append(f"{digest}  {name}\n")
        print(f"  {kind:<13} {size:>10} bytes  {digest[:16]}...  {name}")
        artifact = {"kind": kind, "arch": KINDS[kind][2], "url": f"{base}/{name}", "sha256": digest, "size": size}
        # The top-level version is the desktop's; Android reads the APK entry's own.
        if kind == "apk":
            artifact["version"] = version
            artifact["notes_url"] = notes_url
        artifacts.append(artifact)

    top = {"version": version, "notes_url": notes_url}
    if "desktop" not in parts:
        top = {key: previous[key] for key in ("version", "notes_url") if previous.get(key) is not None}
    manifest = {**top, "artifacts": artifacts}
    # These bytes are what gets signed: written once, never reformatted afterwards.
    with open(os.path.join(args.out, "latest.json"), "w", encoding="utf-8", newline="\n") as handle:
        handle.write(json.dumps(manifest, indent=2) + "\n")
    with open(os.path.join(args.out, "SHA256SUMS"), "w", encoding="utf-8", newline="\n") as handle:
        handle.writelines(sums)
    print(f"  latest.json and SHA256SUMS for {args.tag} in {args.out}")


main()
