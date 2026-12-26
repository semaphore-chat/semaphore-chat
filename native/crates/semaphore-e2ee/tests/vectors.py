#!/usr/bin/env python3
"""The golden vectors, made again without the crate: from the design, with the Python standard
library.

    vectors.py          compare with vectors.json; exit 1 if they differ
    vectors.py --write  write vectors.json

`vectors.rs` holds the crate to the same file.
"""

import hashlib
import json
import pathlib
import sys

# Ed25519 (RFC 8032), written out so this script needs no third-party library.
P = 2**255 - 19
D = (-121665 * pow(121666, P - 2, P)) % P
ORDER = 2**252 + 27742317777372353535851937790883648493
BY = (4 * pow(5, P - 2, P)) % P


def xrecover(y):
    xx = (y * y - 1) * pow((D * y * y + 1) % P, P - 2, P) % P
    x = pow(xx, (P + 3) // 8, P)
    if (x * x - xx) % P != 0:
        x = x * pow(2, (P - 1) // 4, P) % P
    if x & 1:
        x = P - x
    return x


B = (xrecover(BY), BY)


def add(p, q):
    x1, y1 = p
    x2, y2 = q
    x1x2 = x1 * x2 % P
    y1y2 = y1 * y2 % P
    d = D * x1x2 % P * y1y2 % P
    x3 = (x1 * y2 + x2 * y1) * pow((1 + d) % P, P - 2, P) % P
    y3 = (y1y2 + x1x2) * pow((1 - d) % P, P - 2, P) % P
    return (x3, y3)


def mul(n, point):
    out = (0, 1)
    while n:
        if n & 1:
            out = add(out, point)
        point = add(point, point)
        n >>= 1
    return out


def encode_point(point):
    x, y = point
    out = bytearray(y.to_bytes(32, "little"))
    if x & 1:
        out[31] |= 0x80
    return bytes(out)


def ed25519_public(seed):
    digest = hashlib.sha512(seed).digest()
    scalar = bytearray(digest[:32])
    scalar[0] &= 248
    scalar[31] &= 127
    scalar[31] |= 64
    return encode_point(mul(int.from_bytes(scalar, "little"), B))


def ed25519_sign(seed, message):
    digest = hashlib.sha512(seed).digest()
    scalar = bytearray(digest[:32])
    scalar[0] &= 248
    scalar[31] &= 127
    scalar[31] |= 64
    a = int.from_bytes(scalar, "little")
    public = ed25519_public(seed)
    nonce = int.from_bytes(
        hashlib.sha512(digest[32:] + message).digest(), "little"
    ) % ORDER
    r = encode_point(mul(nonce, B))
    k = int.from_bytes(
        hashlib.sha512(r + public + message).digest(), "little"
    ) % ORDER
    s = (nonce + k * a) % ORDER
    return r + s.to_bytes(32, "little")


def label(text):
    return b"semaphore e2ee v1 " + text + b"\0"


def h(*parts):
    return hashlib.sha256(b"".join(parts)).digest()


def user_id():
    return bytes(range(0x10, 0x20))


class Device:
    def __init__(self, seed, index):
        self.seed = seed
        self.public = ed25519_public(self.seed)
        self.id = device_id(self.public)
        self.index = index


def repeated(byte):
    return bytes([byte]) * 32


def device_id(sign_key):
    return h(label(b"device id"), sign_key)[:16]


def key_id(sending_key):
    return h(label(b"key id"), sending_key)


def unhex(text):
    return bytes.fromhex(text)


REFUSED_SIGN = [
    "0100000000000000000000000000000000000000000000000000000000000000",
    "0100000000000000000000000000000000000000000000000000000000000080",
    "ecffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f",
    "ecffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff",
    "0000000000000000000000000000000000000000000000000000000000000000",
    "0000000000000000000000000000000000000000000000000000000000000080",
    "26e8958fc2b227b045c3f489f2ef98f0d5dfac05d3c63339b13802886d53fc05",
    "26e8958fc2b227b045c3f489f2ef98f0d5dfac05d3c63339b13802886d53fc85",
    "c7176a703d4dd84fba3c0b760d10670f2a2053fa2c39ccc64ec7fd7792ac037a",
    "c7176a703d4dd84fba3c0b760d10670f2a2053fa2c39ccc64ec7fd7792ac03fa",
]
REFUSED_SEAL = [
    "0000000000000000000000000000000000000000000000000000000000000000",
    "0100000000000000000000000000000000000000000000000000000000000000",
    "ecffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f",
    "e0eb7a7c3b41b8ae1656e3faf19fc46ada098deb9c32b1fd866205165f49b800",
    "5f9c95bca3508c24b1d0b1559c83ef5b04445cc4581c8e86d8224eddd09f1157",
]


def below_prime(key):
    return (int.from_bytes(key, "little") & ((1 << 255) - 1)) < P


def sign_key_result(key):
    if not below_prime(key):
        return "range"
    if key.hex() in REFUSED_SIGN:
        return "refused"
    return "ok"


def seal_key_result(key):
    if not below_prime(key):
        return "range"
    if key[31] & 0x80:
        return "top bit"
    if key.hex() in REFUSED_SEAL:
        return "refused"
    return "ok"


def consent(user, identity, role, subject, seal):
    message = (
        label(b"join")
        + user
        + identity
        + bytes([role, 1])
        + subject.public
        + seal
    )
    return ed25519_sign(subject.seed, message)


def encode_entry(
    user,
    *,
    version=1,
    kind,
    role,
    suite=1,
    generation,
    number,
    previous,
    subject_sign,
    subject_seal,
    signer_public,
    signer_seed,
    consent_bytes=None,
    extension=b"",
):
    is_add = kind == 2
    base = 142 + (64 if is_add else 0)
    length = base + 2 + len(extension) + 64
    raw = bytearray()
    raw += length.to_bytes(2, "big")
    raw += bytes([version, kind, role, suite])
    raw += generation.to_bytes(4, "big") + number.to_bytes(4, "big") + previous
    raw += subject_sign + subject_seal + signer_public
    if is_add:
        raw += consent_bytes if consent_bytes is not None else bytes(64)
    raw += len(extension).to_bytes(2, "big") + extension
    signed = label(b"list entry") + user + bytes(raw)
    raw += ed25519_sign(signer_seed, signed)
    return bytes(raw)


class Builder:
    def __init__(self, user, generation):
        self.user = user
        self.generation = generation
        self.bytes = b""
        self.entries = []
        self.hashes = []
        self.identity = None
        self.active = {}

    def head_hash(self):
        return self.hashes[-1] if self.hashes else bytes(32)

    def append(self, raw):
        self.bytes += raw
        self.entries.append(raw)
        self.hashes.append(h(label(b"list entry hash"), raw))
        if self.identity is None:
            self.identity = h(label(b"identity"), self.user + raw)

    def head(self):
        return (
            self.generation.to_bytes(4, "big")
            + len(self.entries).to_bytes(4, "big")
            + self.hashes[-1]
        )

    def first(self, device, seal, extension=b""):
        raw = encode_entry(
            self.user,
            kind=1,
            role=1,
            generation=self.generation,
            number=1,
            previous=bytes(32),
            subject_sign=device.public,
            subject_seal=seal,
            signer_public=device.public,
            signer_seed=device.seed,
            extension=extension,
        )
        self.append(raw)
        self.active[device.index] = (seal, 1)
        return raw

    def add(self, signer, subject, seal, role, extension=b""):
        c = consent(self.user, self.identity, role, subject, seal)
        raw = encode_entry(
            self.user,
            kind=2,
            role=role,
            generation=self.generation,
            number=len(self.entries) + 1,
            previous=self.head_hash(),
            subject_sign=subject.public,
            subject_seal=seal,
            signer_public=signer.public,
            signer_seed=signer.seed,
            consent_bytes=c,
            extension=extension,
        )
        self.append(raw)
        self.active[subject.index] = (seal, role)
        return raw

    def remove(self, signer, subject, extension=b""):
        seal, role = self.active[subject.index]
        raw = encode_entry(
            self.user,
            kind=3,
            role=role,
            generation=self.generation,
            number=len(self.entries) + 1,
            previous=self.head_hash(),
            subject_sign=subject.public,
            subject_seal=seal,
            signer_public=signer.public,
            signer_seed=signer.seed,
            extension=extension,
        )
        self.append(raw)
        del self.active[subject.index]
        return raw

    def new_seal(self, signer, seal, extension=b""):
        raw = encode_entry(
            self.user,
            kind=4,
            role=1,
            generation=self.generation,
            number=len(self.entries) + 1,
            previous=self.head_hash(),
            subject_sign=signer.public,
            subject_seal=seal,
            signer_public=signer.public,
            signer_seed=signer.seed,
            extension=extension,
        )
        self.append(raw)
        self.active[signer.index] = (seal, self.active[signer.index][1])
        return raw


def build_from_in(inp):
    devices = [Device(unhex(dev["seed"]), i) for i, dev in enumerate(inp["devices"])]
    builder = Builder(unhex(inp["user"]), inp["generation"])
    for step in inp["steps"]:
        ext = unhex(step.get("extension", ""))
        if step["op"] == "first":
            builder.first(devices[step["device"]], unhex(step["seal"]), ext)
        elif step["op"] == "add":
            builder.add(
                devices[step["signer"]],
                devices[step["subject"]],
                unhex(step["seal"]),
                step["role"],
                ext,
            )
        elif step["op"] == "remove":
            builder.remove(devices[step["signer"]], devices[step["subject"]], ext)
        elif step["op"] == "new_seal":
            builder.new_seal(devices[step["signer"]], unhex(step["seal"]), ext)
        else:
            raise ValueError(step["op"])
    return builder


SEAL_A = bytes([0x41]) * 32
SEAL_B = bytes([0x42]) * 32
SEAL_C = bytes([0x43]) * 32
SEAL_NEW = bytes([0x44]) * 32


def valid_case():
    user = user_id()
    devices = [Device(repeated(0x11), 0), Device(repeated(0x22), 1), Device(repeated(0x33), 2)]
    inp = {
        "user": user.hex(),
        "generation": 7,
        "devices": [{"seed": d.seed.hex()} for d in devices],
        "steps": [
            {"op": "first", "device": 0, "seal": SEAL_A.hex(), "extension": ""},
            {
                "op": "add",
                "signer": 0,
                "subject": 1,
                "seal": SEAL_B.hex(),
                "role": 1,
                "extension": "0102030405",
            },
            {
                "op": "add",
                "signer": 0,
                "subject": 2,
                "seal": SEAL_C.hex(),
                "role": 2,
                "extension": "",
            },
            {"op": "remove", "signer": 2, "subject": 1, "extension": ""},
            {"op": "new_seal", "signer": 0, "seal": SEAL_NEW.hex(), "extension": ""},
            {"op": "remove", "signer": 0, "subject": 2, "extension": ""},
        ],
    }
    built = build_from_in(inp)
    return {
        "name": "a list with every entry kind",
        "in": inp,
        "bytes": built.bytes.hex(),
        "out": {
            "identity": built.identity.hex(),
            "head": built.head().hex(),
        },
    }


def error_case(name, user, raw, error, step):
    return {
        "name": name,
        "bytes": raw.hex(),
        "context": {"user": user.hex()},
        "error": error,
        "step": step,
    }


def error_cases():
    user = user_id()
    d0, d1, d2, d9 = (
        Device(repeated(0x11), 0),
        Device(repeated(0x22), 1),
        Device(repeated(0x33), 2),
        Device(repeated(0x99), 9),
    )
    cases = []

    def first_raw(**changes):
        fields = dict(
            user=user,
            kind=1,
            role=1,
            generation=1,
            number=1,
            previous=bytes(32),
            subject_sign=d0.public,
            subject_seal=SEAL_A,
            signer_public=d0.public,
            signer_seed=d0.seed,
            extension=b"",
        )
        fields.update(changes)
        return encode_entry(**fields)

    cases.append(
        error_case("step 1 unknown version", user, first_raw(version=2), "too new", 1)
    )
    cases.append(
        error_case("step 1 unknown kind", user, first_raw(kind=5), "too new", 1)
    )
    cases.append(
        error_case("step 1 unknown suite", user, first_raw(suite=2), "too new", 1)
    )
    cases.append(
        error_case("step 1 unknown role", user, first_raw(role=3), "damaged", 1)
    )
    cases.append(
        error_case(
            "step 2 extension too long",
            user,
            first_raw(extension=bytes(1025)),
            "damaged",
            2,
        )
    )
    wrong_length = bytearray(first_raw())
    wrong_length[142:144] = (1).to_bytes(2, "big")
    cases.append(
        error_case("step 2 length does not fit", user, bytes(wrong_length), "damaged", 2)
    )
    cases.append(
        error_case(
            "step 3 generation zero",
            user,
            first_raw(generation=0),
            "damaged",
            3,
        )
    )

    list5 = Builder(user, 5)
    list5.first(d0, SEAL_A)
    cases.append(
        error_case(
            "step 3 generation changed",
            user,
            list5.bytes
            + encode_entry(
                user,
                kind=3,
                role=1,
                generation=6,
                number=2,
                previous=list5.head_hash(),
                subject_sign=d0.public,
                subject_seal=SEAL_A,
                signer_public=d0.public,
                signer_seed=d0.seed,
            ),
            "damaged",
            3,
        )
    )

    list1 = Builder(user, 1)
    list1.first(d0, SEAL_A)
    cases.append(
        error_case(
            "step 4 first entry at number 2",
            user,
            list1.bytes
            + encode_entry(
                user,
                kind=1,
                role=1,
                generation=1,
                number=2,
                previous=list1.head_hash(),
                subject_sign=d0.public,
                subject_seal=SEAL_A,
                signer_public=d0.public,
                signer_seed=d0.seed,
            ),
            "damaged",
            4,
        )
    )
    cases.append(
        error_case(
            "step 5 refused seal key",
            user,
            first_raw(subject_seal=bytes(32)),
            "damaged",
            5,
        )
    )
    cases.append(
        error_case(
            "step 6 signer not active",
            user,
            list1.bytes
            + encode_entry(
                user,
                kind=3,
                role=1,
                generation=1,
                number=2,
                previous=list1.head_hash(),
                subject_sign=d0.public,
                subject_seal=SEAL_A,
                signer_public=d9.public,
                signer_seed=d9.seed,
            ),
            "damaged",
            6,
        )
    )
    consent_d1 = consent(user, list1.identity, 1, d1, SEAL_A)
    cases.append(
        error_case(
            "step 7 reused seal key",
            user,
            list1.bytes
            + encode_entry(
                user,
                kind=2,
                role=1,
                generation=1,
                number=2,
                previous=list1.head_hash(),
                subject_sign=d1.public,
                subject_seal=SEAL_A,
                signer_public=d0.public,
                signer_seed=d0.seed,
                consent_bytes=consent_d1,
            ),
            "damaged",
            7,
        )
    )
    cases.append(
        error_case(
            "step 8 bad entry signature",
            user,
            list1.bytes
            + encode_entry(
                user,
                kind=3,
                role=1,
                generation=1,
                number=2,
                previous=list1.head_hash(),
                subject_sign=d0.public,
                subject_seal=SEAL_A,
                signer_public=d0.public,
                signer_seed=d1.seed,
            ),
            "damaged",
            8,
        )
    )
    consent_other_list = consent(user, b"\x99" * 32, 1, d1, SEAL_B)
    cases.append(
        error_case(
            "step 8 consent for another list",
            user,
            list1.bytes
            + encode_entry(
                user,
                kind=2,
                role=1,
                generation=1,
                number=2,
                previous=list1.head_hash(),
                subject_sign=d1.public,
                subject_seal=SEAL_B,
                signer_public=d0.public,
                signer_seed=d0.seed,
                consent_bytes=consent_other_list,
            ),
            "damaged",
            8,
        )
    )
    return cases


def compare_cases():
    user = user_id()
    d0, d1, d2, d3 = (
        Device(repeated(0x11), 0),
        Device(repeated(0x22), 1),
        Device(repeated(0x33), 2),
        Device(repeated(0x44), 3),
    )
    base = Builder(user, 100)
    base.first(d0, SEAL_A)
    base.add(d0, d1, SEAL_B, 1)
    longer = Builder(user, 100)
    longer.first(d0, SEAL_A)
    longer.add(d0, d1, SEAL_B, 1)
    third = longer.add(d0, d2, SEAL_C, 1)
    fork = Builder(user, 100)
    fork.first(d0, SEAL_A)
    fork.add(d0, d3, bytes([0x45]) * 32, 1)
    started = Builder(user, 101)
    started.first(d1, SEAL_B)
    old = Builder(user, 99)
    old.first(d0, SEAL_A)

    def case(name, known, server, result, missing=()):
        return {
            "name": name,
            "user": user.hex(),
            "known": known.bytes.hex(),
            "server": server.bytes.hex(),
            "result": result,
            "missing": [entry.hex() for entry in missing],
        }

    return [
        case("same", base, base, "Same"),
        case("longer", base, longer, "Longer"),
        case("shorter", longer, base, "Shorter", [third]),
        case("fork", base, fork, "Fork"),
        case("started over", base, started, "StartedOver"),
        case("old", base, old, "Old"),
    ]


def make():
    fixed_device = device_id(repeated(0x11))
    fixed_key = key_id(repeated(0x22))
    assert fixed_device.hex() == "c3a5bea344610f752a911c73bc9eb9e3"
    assert (
        fixed_key.hex()
        == "8c35105be125fe1f8f3acf86a9ea2df9b7a2e5e65be66dd45d1150ad863c9d8e"
    )

    sign_checks = [{"key": repeated(0x11).hex(), "result": sign_key_result(repeated(0x11))}]
    top = bytearray(repeated(0x11))
    top[31] |= 0x80
    sign_checks.append({"key": bytes(top).hex(), "result": sign_key_result(bytes(top))})
    prime = P.to_bytes(32, "little")
    sign_checks.append({"key": prime.hex(), "result": sign_key_result(prime)})
    sign_checks.append(
        {"key": (bytes([0xFF]) * 32).hex(), "result": sign_key_result(bytes([0xFF]) * 32)}
    )
    for text in REFUSED_SIGN:
        sign_checks.append({"key": text, "result": sign_key_result(bytes.fromhex(text))})

    seal_checks = [
        {"key": SEAL_A.hex(), "result": seal_key_result(SEAL_A)}
    ]
    seal_checks.append({"key": bytes(top).hex(), "result": seal_key_result(bytes(top))})
    seal_checks.append({"key": prime.hex(), "result": seal_key_result(prime)})
    for text in REFUSED_SEAL:
        seal_checks.append({"key": text, "result": seal_key_result(bytes.fromhex(text))})

    return {
        "device_id": {"sign_key": repeated(0x11).hex(), "device_id": fixed_device.hex()},
        "key_id": {"sending_key": repeated(0x22).hex(), "key_id": fixed_key.hex()},
        "sign_key_checks": sign_checks,
        "seal_key_checks": seal_checks,
        "lists": [valid_case()],
        "list_errors": error_cases(),
        "compare": compare_cases(),
    }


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
