#!/usr/bin/env python3
"""Check a release manifest (latest.json) against the packages it describes.

    scripts/check-manifest.py [--base-url <url>] [--notes-url <url>] <latest.json> <file>...

The same rules the native updater applies (crates/semaphore-platform-desktop/src/update/manifest.rs
and version.rs), so a manifest every client would reject is never published: a semantic version
(no "v", no leading zeros), an https notes URL, at most one artifact of each kind and architecture
with an https URL, a 64-hex SHA-256 and a positive size, and always the three Linux kinds; and
each file's hash, size and name must match, with the files and the manifest naming the same kinds.
An artifact's own "version" and "notes_url", when present, are held to the top-level rules; the
APK must have a version, the one in its file name.

Files are told apart by suffix: .AppImage, .deb, .rpm, .zip (windows-zip), .exe (windows-nsis) and
.apk (apk, arm64).
--base-url requires every artifact URL to be <url>/<file name>, --notes-url the notes link to be
exactly <url> (an artifact's own too): the release workflow passes its tag's download and release-page URLs. Run by
scripts/test-packages.sh (the Linux manifest), the release workflow and
scripts/test-release-assembly.sh (the release's); standard library only.
"""
import hashlib
import json
import os
import re
import sys

# semver.org's grammar, as the updater's `semver` crate parses it.
SEMVER = re.compile(
    r"^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)"
    r"(?:-((?:0|[1-9]\d*|\d*[A-Za-z-][0-9A-Za-z-]*)(?:\.(?:0|[1-9]\d*|\d*[A-Za-z-][0-9A-Za-z-]*))*))?"
    r"(?:\+([0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?$",
    re.ASCII,
)

KINDS = ("appimage", "deb", "rpm", "windows-zip", "windows-nsis", "apk")
REQUIRED = ("appimage", "deb", "rpm")
# The manifest's arch spelling for each kind: everything desktop is x86_64, the APK is arm64.
ARCH = {"apk": "arm64"}
SUFFIXES = {"AppImage": "appimage", "deb": "deb", "rpm": "rpm", "zip": "windows-zip", "exe": "windows-nsis", "apk": "apk"}

arguments = sys.argv[1:]
options = {}
while arguments and arguments[0] in ("--base-url", "--notes-url"):
    if len(arguments) < 2:
        sys.exit(f"{arguments[0]} needs a value")
    options[arguments[0]] = arguments[1]
    arguments = arguments[2:]
if not arguments:
    sys.exit(__doc__)
manifest_path, *paths = arguments
try:
    with open(manifest_path, encoding="utf-8") as handle:
        manifest = json.load(handle)
except OSError as error:
    sys.exit(f"no manifest at {manifest_path} ({error}): run scripts/package-linux.sh")


def fail(problem):
    sys.exit(f"{manifest_path}: {problem}")


def check_version(version, what):
    if not isinstance(version, str) or not SEMVER.fullmatch(version):
        fail(f"{what} {version!r} is not a semantic version the updater accepts")


def check_notes(notes, what):
    if not isinstance(notes, str) or not notes.startswith("https://"):
        fail(f"{what} {notes!r} is not an https URL")
    if "--notes-url" in options and notes != options["--notes-url"]:
        fail(f"{what} {notes!r} is not {options['--notes-url']!r}")


if not isinstance(manifest.get("version"), str) or not manifest["version"]:
    fail("no version")
check_version(manifest["version"], "version")
notes = manifest.get("notes_url")
check_notes(notes, "notes_url")
artifacts = manifest.get("artifacts")
if not isinstance(artifacts, list):
    fail("no artifacts")

by_kind = {}
for artifact in artifacts:
    kind = artifact.get("kind")
    if kind not in KINDS:
        fail(f"unknown kind {kind!r}")
    if kind in by_kind:
        fail(f"two {kind} artifacts")
    expected_arch = ARCH.get(kind, "x86_64")
    if artifact.get("arch") != expected_arch:
        fail(f"{kind} is for {artifact.get('arch')!r}, not {expected_arch!r}")
    if not str(artifact.get("url", "")).startswith("https://"):
        fail(f"{kind} url {artifact.get('url')!r} is not https")
    digest = artifact.get("sha256", "")
    if len(digest) != 64 or any(character not in "0123456789abcdef" for character in digest):
        fail(f"{kind} sha256 is not 64 lowercase hex digits")
    if not isinstance(artifact.get("size"), int) or artifact["size"] <= 0:
        fail(f"{kind} size {artifact.get('size')!r} is not a positive integer")
    # Android decides by this version: one that isn't the APK's would offer the same file for ever.
    if kind == "apk":
        name = f"semaphore-chat-native-{artifact.get('version')}-android-arm64.apk"
        if artifact.get("url", "").rsplit("/", 1)[-1] != name:
            fail(f"apk url {artifact['url']!r} is not the file of its version, {name}")
    # Optional elsewhere; null is the same as absent, as the updater reads it.
    if artifact.get("version") is not None:
        check_version(artifact["version"], f"{kind} version")
    if artifact.get("notes_url") is not None:
        check_notes(artifact["notes_url"], f"{kind} notes_url")
    by_kind[kind] = artifact
missing = [kind for kind in REQUIRED if kind not in by_kind]
if missing:
    fail(f"no {', '.join(missing)} artifact")

kinds = []
for path in paths:
    kind = SUFFIXES.get(path.rsplit(".", 1)[-1])
    if kind is None:
        fail(f"which artifact is {path}?")
    if kind in kinds:
        fail(f"two {kind} files given")
    kinds.append(kind)
    if kind not in by_kind:
        fail(f"{path} is a {kind} file, which the manifest does not list")
    artifact = by_kind[kind]
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 20), b""):
            digest.update(chunk)
    size = os.path.getsize(path)
    if artifact["sha256"] != digest.hexdigest():
        fail(f"{kind} sha256 does not match {path}")
    if artifact["size"] != size:
        fail(f"{kind} size {artifact['size']} is not {path}'s {size}")
    if not artifact["url"].endswith("/" + os.path.basename(path)):
        fail(f"{kind} url does not name {os.path.basename(path)}")
    if "--base-url" in options:
        expected = options["--base-url"].rstrip("/") + "/" + os.path.basename(path)
        if artifact["url"] != expected:
            fail(f"{kind} url {artifact['url']!r} is not {expected!r}")
    print(f"  {kind:<8} {size:>10} bytes  {artifact['sha256'][:16]}...  {artifact['url']}")
if sorted(kinds) != sorted(by_kind):
    fail(f"the manifest and the files disagree: {sorted(by_kind)} against {sorted(kinds)}")
print(f"  version {manifest['version']}, notes {notes}")
