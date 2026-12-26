#!/usr/bin/env python3
"""The golden vectors, made again without the crate: from its doc comments, with another
Ed25519 library (`cryptography`).

    vectors.py          compare with vectors.json; exit 1 if they differ
    vectors.py --write  write vectors.json

`vectors.rs` holds the crate to the same file.
"""

import hashlib
import json
import pathlib
import sys

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from cryptography.hazmat.primitives.serialization import Encoding, PublicFormat

SERVER, USER = "https://chat.example", "user-1"
ATTEMPT, RANDOM_NEW, RANDOM_OLD = bytes([0x44]) * 16, bytes([0x55]) * 32, bytes([0x66]) * 32
FIRST, ADD, REMOVE = 1, 2, 3


def h(*parts):
    return hashlib.sha256(b"".join(parts)).digest()


def label(text):
    return b"semaphore e2ee v1 " + text + b"\0"


def u32(n):
    return n.to_bytes(4, "big")


def scope(user):
    return SERVER.encode() + b"\0" + user.encode()


def framed(s):
    return len(s).to_bytes(8, "big") + s


SCOPE = scope(USER)


class Device:
    def __init__(self, byte):
        self.seed = bytes([byte]) * 32
        self.key = Ed25519PrivateKey.from_private_bytes(self.seed)
        self.public = self.key.public_key().public_bytes(Encoding.Raw, PublicFormat.Raw)
        self.id = h(label(b"device id"), self.public)[:16]


def entry(kind, number, previous, subject, signer, extra=b"", version=1, signed_scope=SCOPE):
    body = bytes([version, kind]) + u32(number) + previous + subject.public + signer.public + extra
    body += signer.key.sign(label(b"log entry") + framed(signed_scope) + body)
    return len(body).to_bytes(2, "big") + body


def proof(new, signer, identity, seen, head, attempt=ATTEMPT):
    message = label(b"key proof") + framed(SCOPE) + attempt + identity + u32(seen) + head
    return u32(seen) + attempt + new.key.sign(message + signer.public + new.public)


class Log:
    def __init__(self, first):
        self.entries = [entry(FIRST, 1, bytes(32), first, first)]
        self.identity = h(label(b"identity"), framed(SCOPE), self.entries[0])

    def head(self):
        return h(self.entries[-1])

    def next(self, kind, subject, signer, extra=b"", **changes):
        number = changes.pop("number", len(self.entries) + 1)
        previous = changes.pop("previous", self.head())
        return entry(kind, number, previous, subject, signer, extra, **changes)

    def proof(self, new, signer, **changes):
        return proof(new, signer, self.identity, len(self.entries), self.head(), **changes)

    def add(self, new, signer):
        self.entries.append(self.next(ADD, new, signer, self.proof(new, signer)))

    def remove(self, gone, signer):
        self.entries.append(self.next(REMOVE, gone, signer))

    def bytes(self):
        return b"".join(self.entries)


def make():
    a, n, other = Device(0x11), Device(0x22), Device(0x33)
    log = Log(a)

    # The approval of N by A, on the log of one entry.
    identity, head = log.identity, log.head()
    request = b"\1\1" + ATTEMPT + n.public
    request += h(label(b"approval new device commitment"), ATTEMPT, framed(SCOPE), n.public, RANDOM_NEW)
    told = a.public + identity + u32(1) + head
    reply = b"\1\2" + ATTEMPT + told
    reply += h(label(b"approval old device commitment"), ATTEMPT, framed(SCOPE), request, told, RANDOM_OLD)
    seed = h(label(b"approval digits"), ATTEMPT, framed(SCOPE), n.public, told, RANDOM_NEW, RANDOM_OLD)
    words = (int.from_bytes(seed[i : i + 4], "big") for i in range(0, 32, 4))
    digits = "%06d" % (next(w for w in words if w < 4_294_000_000) % 1_000_000)
    confirmed = b"\1\5" + ATTEMPT + log.proof(n, a)[-64:]
    expected = b"\1\6" + n.public + told

    log.add(n, a)
    log.add(other, n)
    log.remove(a, n)
    code = " ".join("%05d" % (int.from_bytes(identity[i : i + 5], "big") % 100_000) for i in range(0, 30, 5))

    return {
        "server": SERVER,
        "user_id": USER,
        "scope": SCOPE.hex(),
        "devices": [{"seed": d.seed.hex(), "public": d.public.hex(), "id": d.id.hex()} for d in (a, n, other)],
        "entries": [e.hex() for e in log.entries],
        "identity": identity.hex(),
        "identity_code": code,
        "head": log.head().hex(),
        "approval": {
            "attempt": ATTEMPT.hex(),
            "random_new": RANDOM_NEW.hex(),
            "random_old": RANDOM_OLD.hex(),
            "request": request.hex(),
            "reply": reply.hex(),
            "reveal": (b"\1\3" + ATTEMPT + RANDOM_NEW).hex(),
            "opening": (b"\1\4" + ATTEMPT + RANDOM_OLD).hex(),
            "confirmed": confirmed.hex(),
            "expected": expected.hex(),
            "digits": digits,
        },
        "entry_checks": entry_checks(),
        "first_checks": first_checks(),
        "addresses": ADDRESSES,
    }


def small_order_signature(device, message):
    """One that a lax verifier takes: R is the neutral point, and s is k times the secret."""
    order = 2**252 + 27742317777372353535851937790883648493
    secret = bytearray(hashlib.sha512(device.seed).digest()[:32])
    secret[0] &= 248
    secret[31] = secret[31] & 127 | 64
    r = (1).to_bytes(32, "little")
    k = int.from_bytes(hashlib.sha512(r + device.public + message).digest(), "little")
    s = k * int.from_bytes(secret, "little") % order
    return r + s.to_bytes(32, "little")


def entry_checks():
    """What a server must take and refuse: the log it holds, the entry sent, and the verdict."""
    a, b, c, d = Device(0x11), Device(0x22), Device(0x33), Device(0x77)
    checks = []

    def check(name, log, sent, result):
        checks.append({"name": name, "log": log.hex(), "entry": sent.hex(), "result": result})

    log = Log(a)
    check("a first device", b"", log.entries[0], "Ok")
    check("an add as a first entry", b"", entry(ADD, 1, bytes(32), a, a, log.proof(a, a)), "First")
    one = log.bytes()
    add = log.next(ADD, b, a, log.proof(b, a))
    check("an add", one, add, "Ok")
    check("an add signed by a stranger", one, log.next(ADD, b, d, log.proof(b, d)), "SignerNotActive")
    check("a proof for another approver", one, log.next(ADD, b, a, log.proof(b, d)), "Proof")
    swapped = log.proof(b, a)
    swapped = swapped[:4] + bytes(16) + swapped[20:]
    check("a proof for another attempt", one, log.next(ADD, b, a, swapped), "Proof")
    check("the wrong number", one, log.next(ADD, b, a, log.proof(b, a), number=3), "Number")
    check("the wrong previous hash", one, log.next(ADD, b, a, log.proof(b, a), previous=bytes(32)), "PreviousHash")
    check("a second first device", one, log.next(FIRST, a, a), "First")
    check("a signature for another scope", one, log.next(REMOVE, a, a, signed_scope=scope("user-2")), "Signature")
    check("a changed signature", one, add[:-1] + bytes([add[-1] ^ 1]), "Signature")
    check("a newer version", one, log.next(REMOVE, a, a, version=2), "UnknownVersion")
    weak = log.next(REMOVE, a, a)
    body = weak[2:-64]
    weak = weak[:-64] + small_order_signature(a, label(b"log entry") + framed(SCOPE) + body)
    check("a signature with a point of small order", one, weak, "Signature")
    longer = log.next(REMOVE, a, a)[2:] + b"\0"
    check("a byte too many", one, len(longer).to_bytes(2, "big") + longer, "Encoding")

    log.add(b, a)
    log.remove(b, a)
    check("removing a removed device", log.bytes(), log.next(REMOVE, b, a), "NotActive")
    check("adding a removed key", log.bytes(), log.next(ADD, b, a, log.proof(b, a)), "KeyUsedBefore")
    check("an entry signed by a removed device", log.bytes(), log.next(REMOVE, a, b), "SignerNotActive")
    check("the last device leaving", log.bytes(), log.next(REMOVE, a, a), "Ok")

    full = Log(a)
    for i in range(9):
        full.add(Device(0x80 + i), a)
    check("an eleventh device", full.bytes(), full.next(ADD, c, a, full.proof(c, a)), "TooManyDevices")
    return checks


def first_checks():
    """A new first entry in place of a log: that log, the entry, and the verdict."""
    a, b, c = Device(0x11), Device(0x22), Device(0x33)
    old = Log(a)
    old.add(b, a)
    old.remove(b, a)
    checks = []

    def check(name, old_log, sent, result):
        checks.append({"name": name, "old_log": old_log.hex(), "entry": sent.hex(), "result": result})

    check("a new key", old.bytes(), Log(c).entries[0], "Ok")
    check("no old log", b"", Log(a).entries[0], "Ok")
    check("an active key of the old log", old.bytes(), Log(a).entries[0], "KeyUsedBefore")
    check("a removed key of the old log", old.bytes(), Log(b).entries[0], "KeyUsedBefore")
    check("not a first entry", old.bytes(), old.next(REMOVE, a, a), "Number")
    return checks


# An address and its origin, or None if it is refused. Written by hand: no URL parser here.
ADDRESSES = [
    ["https://chat.example", "https://chat.example"],
    ["https://chat.example/", "https://chat.example"],
    ["https://chat.example:443", "https://chat.example"],
    ["https://chat.example:80", "https://chat.example:80"],
    ["http://chat.example:80", "http://chat.example"],
    ["http://chat.example:443", "http://chat.example:443"],
    ["HTTPS://Chat.EXAMPLE", "https://chat.example"],
    ["https://chat.example.", "https://chat.example"],
    ["https://chat.example..", "https://chat.example"],
    ["https://chat.example:", "https://chat.example"],
    ["https://chat.example/a/..", "https://chat.example"],
    ["https:chat.example", "https://chat.example"],
    ["https://b\u00fccher.example", "https://xn--bcher-kva.example"],
    ["https://fa\u00df.de", "https://xn--fa-hia.de"],
    ["https://127.1", "https://127.0.0.1"],
    ["https://0x7f.0.0.1", "https://127.0.0.1"],
    ["https://[0:0::1]:3000", "https://[::1]:3000"],
    ["https://chat.example?", None],
    ["https://chat.example#", None],
    ["https://chat.example/?", None],
    ["https://chat.example?a=1", None],
    ["https://chat.example#a", None],
    ["https://me@chat.example", None],
    ["https://@chat.example", None],
    ["https://:@chat.example", None],
    ["https://chat.example\\", None],
    ["https:\\\\chat.example", None],
    [" https://chat.example", None],
    ["https://chat.example\n", None],
    ["https://chat.\texample", None],
    ["\u0001https://chat.example", None],
    ["https://chat.example\u007f", None],
    ["https://chat.example\u0085", None],
    ["https://chat.example\u00a0", None],
    ["https://chat.example\u3000", None],
    ["https://chat.example/chat", None],
    ["https://chat.example:65536", None],
    ["ftp://chat.example", None],
    ["chat.example", None],
    ["https://.", None],
    ["", None],
]


def main():
    path = pathlib.Path(__file__).with_name("vectors.json")
    made = make()
    if sys.argv[1:] == ["--write"]:
        path.write_text(json.dumps(made, indent=2, sort_keys=True) + "\n")
    elif json.loads(path.read_text()) != made:
        sys.exit("vectors.json differs from what this script makes")
    else:
        print("all vectors agree")


if __name__ == "__main__":
    main()
