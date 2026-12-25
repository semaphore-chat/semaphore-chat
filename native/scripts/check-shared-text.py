#!/usr/bin/env python3
"""No new sentence typed out in both native apps.

A rule, a limit or a sentence that both apps need goes into semaphore-core and is exported over
the FFI (native/crates/semaphore-ffi). This reads the string literals of the desktop app
(semaphore-app, semaphore-ui) and of the Android app (src/main), leaving out tests, stories,
comments and log or panic messages, and fails on a sentence of four or more words found in both.

Today's copies are listed in shared-text-allowed.txt. The list may only shrink: a listed
sentence that is no longer in both apps fails too.

    native/scripts/check-shared-text.py            check
    native/scripts/check-shared-text.py --update   drop the list's stale lines (never adds one)

It can't see two differently worded sentences for the same thing. Standard library only.
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
ALLOWED = "native/scripts/shared-text-allowed.txt"
DESKTOP = ("native/crates/semaphore-app/src", "native/crates/semaphore-ui/src")
ANDROID = "native/android"
MIN_WORDS = 4

# One token: a comment, a string, a char literal, or one other character.
RUST_TOKEN = re.compile(
    r"""(?P<comment>//[^\n]*|/\*.*?\*/)
      |(?<![A-Za-z0-9_])b?r(?P<hashes>\#*)"(?P<raw>.*?)"(?P=hashes)
      |"(?P<str>(?:\\.|[^"\\])*)"
      |(?P<char>'(?:\\(?:u\{[0-9a-fA-F]+\}|x[0-9a-fA-F]{2}|.)|[^'\\\n])')
      |(?P<code>.)""",
    re.S | re.X,
)
# Kotlin's strings can't be a regular expression: a template may hold further strings.
KOTLIN_TOKEN = re.compile(
    r"""(?P<comment>//[^\n]*|/\*.*?\*/)
      |\"\"\"(?P<raw>.*?)\"\"\"(?!\")
      |(?P<char>'(?:\\(?:u[0-9a-fA-F]{4}|.)|[^'\\\n])')
      |(?P<quote>")
      |(?P<code>.)""",
    re.S | re.X,
)
# Calls whose strings no user reads.
QUIET = re.compile(
    r"\b(?:Log\.[vdiwe]|(?:tracing::|log::)?(?:trace|debug|info|warn|error)!|panic!|unreachable!"
    r"|(?:debug_)?assert(?:_eq|_ne)?!|\.expect)\s*\("
)
TEST_ITEM = re.compile(r"#\[cfg\((?:test|all\(test\b[^\]]*)\)\]")
PLACEHOLDER = "{}"


def kotlin_string(text: str, start: int, found: list) -> int:
    """Reads the string opening at `start`; returns the index after it."""
    i, parts = start + 1, []
    while i < len(text) and text[i] not in '"\n':
        if text[i] == "\\":
            parts.append(text[i : i + 2])
            i += 2
        elif text.startswith("${", i):
            depth, i = 1, i + 2
            while i < len(text) and depth:
                if text[i] == '"':
                    i = kotlin_string(text, i, found)
                    continue
                depth += {"{": 1, "}": -1}.get(text[i], 0)
                i += 1
            parts.append(PLACEHOLDER)
        elif name := re.compile(r"\$[A-Za-z_]\w*").match(text, i):
            parts.append(PLACEHOLDER)
            i = name.end()
        else:
            parts.append(text[i])
            i += 1
    found.append((start, i + 1, "".join(parts)))
    return i + 1


def lex(text: str, kotlin: bool) -> tuple[str, list]:
    """The code with comments, strings and chars blanked, and (start, end, body) per string."""
    token = KOTLIN_TOKEN if kotlin else RUST_TOKEN
    code, strings, i = list(text), [], 0
    while i < len(text):
        match = token.match(text, i)
        kind, end = match.lastgroup, match.end()
        if kind == "quote":
            end = kotlin_string(text, i, strings)
        elif kind in ("str", "raw"):
            body = match[kind]
            if kind == "str" and not kotlin:
                body = re.sub(r"\\\n\s*", "", body)  # a line continued with `\`
                body = re.sub(r"(?<!\{)(?<!\\u)\{[^{}]*\}(?!\})", PLACEHOLDER, body)
            strings.append((i, end, body))
        if kind != "code":
            code[i:end] = [c if c == "\n" else " " for c in text[i:end]]
        i = end
    return "".join(code), sorted(strings)


def closing(code: str, start: int, pair: str) -> int:
    """The index after the bracket closing the one at `start`."""
    depth = 0
    for i in range(start, len(code)):
        if code[i] == pair[0]:
            depth += 1
        elif code[i] == pair[1]:
            depth -= 1
            if depth == 0:
                return i + 1
    return len(code)


def normalise(body: str) -> str:
    body = re.sub(r"\\u\{?([0-9a-fA-F]{4})\}?", lambda m: chr(int(m[1], 16)), body)
    body = body.replace("\\n", " ").replace("\\t", " ")
    body = re.sub(r"\\(.)", r"\1", body)
    body = body.replace("\u2019", "'").replace("\u2026", "...")
    return " ".join(body.split())


def is_sentence(text: str) -> bool:
    words = text.replace(PLACEHOLDER, " ").split()
    return sum(any(c.isalpha() for c in word) for word in words) >= MIN_WORDS


def sentences(text: str, kotlin: bool) -> list[tuple[str, int]]:
    """(sentence, line) for every user-readable sentence in one source file."""
    code, strings = lex(text, kotlin)
    skipped = []
    for match in QUIET.finditer(code):
        skipped.append((match.start(), closing(code, match.end() - 1, "()")))
    if not kotlin:
        for match in TEST_ITEM.finditer(code):
            brace, semi = code.find("{", match.end()), code.find(";", match.end())
            if brace >= 0 and (semi < 0 or brace < semi):
                skipped.append((match.start(), closing(code, brace, "{}")))
    joined: list[list] = []
    nested: list[tuple] = []  # inside a template; on their own, not part of a `+` chain
    for start, end, body in strings:
        if joined and start < joined[-1][1]:
            nested.append((start, end, body))
        # "one " + "two" is one sentence.
        elif joined and code[joined[-1][1] : start].strip() == "+":
            joined[-1][1] = end
            joined[-1][2] += body
        else:
            joined.append([start, end, body])
    found = []
    for start, _, body in joined + nested:
        if any(a <= start < b for a, b in skipped):
            continue
        sentence = normalise(body)
        if is_sentence(sentence):
            found.append((sentence, text.count("\n", 0, start) + 1))
    return found


def sources(root: Path) -> tuple[list[Path], list[Path]]:
    desktop = [
        path
        for folder in DESKTOP
        for path in (root / folder).rglob("*.rs")
        if not re.search(r"(^|/|_)(tests|stories)(\.rs$|/)", path.relative_to(root).as_posix())
    ]
    android = list((root / ANDROID).glob("*/src/main/**/*.kt"))
    return sorted(desktop), sorted(android)


def collect(root: Path, paths: list[Path]) -> dict[str, str]:
    """sentence -> the first "file:line" it is typed at."""
    found: dict[str, str] = {}
    for path in paths:
        name = path.relative_to(root).as_posix()
        for sentence, line in sentences(path.read_text(encoding="utf-8"), name.endswith(".kt")):
            found.setdefault(sentence, f"{name}:{line}")
    return found


def run(root: Path, update: bool = False) -> int:
    desktop_files, android_files = sources(root)
    if not desktop_files or not android_files:
        print("check-shared-text: found no sources to read; has a folder moved?", file=sys.stderr)
        return 1
    desktop, android = collect(root, desktop_files), collect(root, android_files)
    shared = desktop.keys() & android.keys()
    allowed_path = root / ALLOWED
    lines = allowed_path.read_text(encoding="utf-8").splitlines()
    allowed = {line for line in lines if line and not line.startswith("#")}

    stale = allowed - shared
    if update:
        allowed_path.write_text("".join(f"{x}\n" for x in lines if x not in stale), "utf-8")
        print(f"check-shared-text: removed {len(stale)} stale line(s) from {ALLOWED}")
        stale = set()

    new = sorted(shared - allowed)
    for sentence in new:
        print(
            f'{desktop[sentence]} and {android[sentence]} both type "{sentence}".\n'
            "  Put it in semaphore-core (wording.rs, or beside its rule), export it from "
            "semaphore-ffi, and use that in both apps.",
            file=sys.stderr,
        )
    for sentence in sorted(stale):
        print(
            f'{ALLOWED}: "{sentence}" is no longer typed in both apps. Remove the line '
            "(native/scripts/check-shared-text.py --update).",
            file=sys.stderr,
        )
    if new or stale:
        return 1
    print(f"check-shared-text: no new copies ({len(shared)} old ones listed in {ALLOWED})")
    return 0


if __name__ == "__main__":
    if sys.argv[1:] not in ([], ["--update"]):
        print("usage: check-shared-text.py [--update]", file=sys.stderr)
        sys.exit(2)
    sys.exit(run(ROOT, update=bool(sys.argv[1:])))
