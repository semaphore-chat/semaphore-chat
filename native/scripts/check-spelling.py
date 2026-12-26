#!/usr/bin/env python3
"""American spelling in what people read.

Reads the string literals (and JSX text) of the web app, the backend, semaphore-core, the
desktop app and the Android app, the README, the docs site, and the comments of the Helm
values and env samples. Code comments, tests, stories, identifiers and log messages are left
out: a string counts only when it is a phrase, or one capitalized word.

    native/scripts/check-spelling.py

A line that must keep a British spelling (a stored value, another program's text) goes in
ALLOWED. Standard library only.
"""

from __future__ import annotations

import importlib.util
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]

_spec = importlib.util.spec_from_file_location(
    "shared_text", Path(__file__).with_name("check-shared-text.py")
)
shared_text = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(shared_text)

# Stems, matched at the start of a word; any ending is allowed.
BRITISH = re.compile(
    r"(?<![A-Za-z])(?:\w*colour|favour|behaviour|neighbour|honour|humour|flavour"
    r"|cancell(?:ed|ing)|(?:un)?recogni[sz]?s(?:e|ed|es|ing|able)\b|organis(?:e|a|i)"
    r"|(?:un)?synchronis|(?:un)?authoris|initialis|customis|minimis|maximis|optimis(?:e|ed|es|er|ing|ation)\b"
    r"|summaris|prioritis|normalis|categoris|apologis|capitalis|sanitis|anonymis|personalis"
    r"|utilis|analys(?:e|ed|ing)\b|grey|centr(?:e|ed|es|ing)\b|dialogue box|whilst|amongst"
    r"|towards\b|afterwards\b"
    r"|labell(?:ed|ing)|modell(?:ed|ing)|travell(?:ed|ing)|licence|catalogue|artefact"
    r"|judgement|defence|offence|practis(?:e|ed|ing)\b|focuss(?:ed|ing)|learnt\b|spelt\b)"
    r"\w*",
    re.I,
)
# (file, word) pairs that are right as they are.
ALLOWED: set[tuple[str, str]] = set()

SKIPPED = re.compile(
    r"(^|/)(__tests__|test|tests|test-utils|stories|api-client|generated|migrations|node_modules)/"
    r"|\.(spec|test|stories|e2e-spec)\.[tj]sx?$|(^|/|_)(tests|stories)(_\w+)?\.rs$"
    r"|(^|/)(CHANGELOG\.md|LICENSE[^/]*)$"
)
# What is read, by path.
CODE = re.compile(
    r"^(frontend|backend|shared|recorder)/src/.*\.(ts|tsx)$"
    r"|^native/crates/[^/]+/src/.*\.rs$|^native/android/[^/]+/src/main/.*\.(kt|xml)$"
)
PROSE = re.compile(r"^(README\.md|docs-site/docs/.*\.mdx?|helm/[^/]+/README\.md)$")
COMMENTED = re.compile(r"(^|/)(\.env\.sample|env\.sample)$|^helm/[^/]+/values[^/]*(/[^/]+)?\.yaml$")

APP_LOG = re.compile(r"\bAppLog\.[vdiwe]\s*\(")
API_DECORATOR = re.compile(r"@(?:Api\w+|IsRoleColour)\(")
TS_TOKEN = re.compile(
    r"""(?P<comment>(?<![:\\])//[^\n]*|/\*.*?\*/)
      |"(?P<dq>(?:\\.|[^"\\\n])*)"
      |'(?P<sq>(?:\\.|[^'\\\n])*)'
      |`(?P<tpl>(?:\\.|[^`\\])*)`""",
    re.S | re.X,
)
TS_QUIET = re.compile(r"\b(?:logger|console|this\.logger)\.\w+\s*\($|\bimport\b.*\bfrom\s*$")
# Text between a tag and the next tag or `{`.
JSX_TEXT = re.compile(r"(?<![=\-])>([^<>{}();=]+)(?=<|\{)|(?<=\})([^<>{}();=]+)(?=</)")


def is_shown(text: str) -> bool:
    text = text.strip()
    return bool(re.search(r"\s", text) or re.fullmatch(r"[A-Z][a-z]+[.:!?…]?", text))


def code_strings(name: str, text: str) -> list[tuple[str, int]]:
    """(string, offset) for each string a user could read."""
    if name.endswith((".rs", ".kt")):
        kotlin = name.endswith(".kt")
        code, strings = shared_text.lex(text, kotlin)
        skipped = [
            (m.start(), shared_text.closing(code, m.end() - 1, "()"))
            for quiet in (shared_text.QUIET, APP_LOG)
            for m in quiet.finditer(code)
        ]
        if not kotlin:
            for m in shared_text.TEST_ITEM.finditer(code):
                brace, semi = code.find("{", m.end()), code.find(";", m.end())
                if brace >= 0 and (semi < 0 or brace < semi):
                    skipped.append((m.start(), shared_text.closing(code, brace, "{}")))
        return [(s, at) for at, _, s in strings if not any(a <= at < b for a, b in skipped)]
    if name.endswith(".xml"):
        return [(m[1], m.start(1)) for m in re.finditer(r">([^<>]+)<", text)]
    found, code = [], list(text)
    # The API descriptions are generated into the contract files; they change with those.
    api_docs = [
        (m.start(), shared_text.closing(text, m.end() - 1, "()"))
        for m in API_DECORATOR.finditer(text)
    ]
    # semaphore-admin's console is its user interface.
    quiet = None if name.endswith("/semaphore-admin.ts") else TS_QUIET
    for m in TS_TOKEN.finditer(text):
        skipped = any(a <= m.start() < b for a, b in api_docs) and "message:" not in text[m.start() - 12 : m.start()]
        if m.lastgroup != "comment" and not skipped and not (
            quiet and quiet.search(text[max(0, m.start() - 60) : m.start()])
        ):
            body = m[m.lastgroup]
            if m.lastgroup == "tpl":
                body = re.sub(r"\$\{[^{}]*\}", "{}", body)
            found.append((body, m.start()))
        code[m.start() : m.end()] = [c if c == "\n" else " " for c in m[0]]
    if name.endswith(".tsx"):
        rest = "".join(code)
        for m in JSX_TEXT.finditer(rest):
            group = 1 if m[1] is not None else 2
            found.append((m[group], m.start(group)))
    return found


def prose_strings(text: str) -> list[tuple[str, int]]:
    """The whole text, with code, link targets and HTML tags blanked."""

    def blank(m: re.Match) -> str:
        return re.sub(r"[^\n]", " ", m[0])

    text = re.sub(r"^(```|~~~).*?^\1|``?[^`\n]+``?|\]\([^)\s]*\)|https?://\S+|<[^>\n]+>",
                  blank, text, flags=re.S | re.M)
    return [(text, 0)]


def comment_strings(text: str) -> list[tuple[str, int]]:
    return [(m[1], m.start(1)) for m in re.finditer(r"(?:^|\s)#(.*)$", text, re.M)]


def check(name: str, text: str) -> list[str]:
    if SKIPPED.search(name):
        return []
    if CODE.search(name):
        strings = [(s, at) for s, at in code_strings(name, text) if is_shown(s)]
    elif PROSE.search(name):
        strings = prose_strings(text)
    elif COMMENTED.search(name):
        strings = comment_strings(text)
    else:
        return []
    found = []
    for body, at in strings:
        # `quoted` names are identifiers.
        body = re.sub(r"`[^`\n]*`", lambda m: " " * len(m[0]), body) if CODE.search(name) else body
        for m in BRITISH.finditer(body):
            if (name, m[0]) not in ALLOWED:
                line = text.count("\n", 0, at) + 1 + body.count("\n", 0, m.start())
                found.append(f"{name}:{line}: {m[0]}")
    return found


def main() -> int:
    names = subprocess.run(
        ["git", "ls-files", "-z"], cwd=ROOT, check=True, capture_output=True, text=True
    ).stdout.split("\0")
    found, read = [], 0
    for name in filter(None, names):
        if (CODE.search(name) or PROSE.search(name) or COMMENTED.search(name)) and (ROOT / name).is_file():
            read += 1
            found += check(name, (ROOT / name).read_text(encoding="utf-8"))
    if not read:
        print("check-spelling: found no sources to read; has a folder moved?", file=sys.stderr)
        return 1
    if found:
        print("\n".join(found), file=sys.stderr)
        print(f"check-spelling: {len(found)} British spelling(s); use American.", file=sys.stderr)
        return 1
    print(f"check-spelling: {read} files, American spelling")
    return 0


if __name__ == "__main__":
    sys.exit(main())
