#!/usr/bin/env python3
"""The golden vectors, made again without the crate: from the design, with the Python standard
library.

    vectors.py          check vectors.json and the script's own reader, exit 1 on a difference
    vectors.py --write  validate, then write vectors.json
    vectors.py --mutate switch off one reader or comparison check at a time; every check must be
                        noticed by at least one case

`vectors.rs` holds the crate to the same file, and replays every case.
"""

import hashlib
import importlib.util
import json
import pathlib
import sys
import types

########## Ed25519 (RFC 8032), with extended coordinates and fixed-base tables ##########

P = 2**255 - 19
D = (-121665 * pow(121666, P - 2, P)) % P
ORDER = 2**252 + 27742317777372353535851937790883648493
SQRT_M1 = pow(2, (P - 1) // 4, P)
FIELD_PRIME_BYTES = P.to_bytes(32, "little")


def inv(x):
    return pow(x, P - 2, P)


def xrecover(y):
    xx = (y * y - 1) * inv((D * y * y + 1) % P) % P
    x = pow(xx, (P + 3) // 8, P)
    if (x * x - xx) % P != 0:
        x = x * SQRT_M1 % P
    if x & 1:
        x = P - x
    return x


BY = (4 * inv(5)) % P
B = (xrecover(BY), BY)
B_EXT = (B[0], B[1], 1, B[0] * B[1] % P)
IDENTITY = (0, 1, 1, 0)


def ext_add(p, q):
    x1, y1, z1, t1 = p
    x2, y2, z2, t2 = q
    a = (y1 - x1) * (y2 - x2) % P
    b = (y1 + x1) * (y2 + x2) % P
    c = t1 * (2 * D % P) % P * t2 % P
    d = z1 * 2 % P * z2 % P
    e = (b - a) % P
    f = (d - c) % P
    g = (d + c) % P
    h = (b + a) % P
    return (e * f % P, g * h % P, f * g % P, e * h % P)


def ext_double(q):
    x1, y1, z1, _ = q
    a = x1 * x1 % P
    b = y1 * y1 % P
    c = 2 * z1 * z1 % P
    h = (a + b) % P
    e = (h - (x1 + y1) * (x1 + y1)) % P
    g = (a - b) % P
    f = (c + g) % P
    return (e * f % P, g * h % P, f * g % P, e * h % P)


def encode_point(point):
    x, y, z, _ = point
    zi = inv(z)
    x = x * zi % P
    y = y * zi % P
    out = bytearray(y.to_bytes(32, "little"))
    if x & 1:
        out[31] |= 0x80
    return bytes(out)


def ext_eq(p, q):
    x1, y1, z1, _ = p
    x2, y2, z2, _ = q
    return (x1 * z2 - x2 * z1) % P == 0 and (y1 * z2 - y2 * z1) % P == 0


def make_table(point):
    tables = []
    cur = point
    for _ in range(64):
        row = [IDENTITY]
        for _ in range(1, 16):
            row.append(ext_add(row[-1], cur))
        tables.append(row)
        cur = row[1]
        for _ in range(4):
            cur = ext_double(cur)
    return tables


def mul_table(scalar, tables):
    out = IDENTITY
    for i in range(64):
        nibble = (scalar >> (4 * i)) & 15
        if nibble:
            out = ext_add(out, tables[i][nibble])
    return out


BASE_TABLE = make_table(B_EXT)


def scalar_mul_base(scalar):
    return mul_table(scalar, BASE_TABLE)


_point_cache = {}
_table_cache = {}


def decode_point(data):
    if data in _point_cache:
        return _point_cache[data]
    value = int.from_bytes(data, "little")
    sign = (value >> 255) & 1
    y = value & ((1 << 255) - 1)
    point = None
    if y < P:
        yy = y * y % P
        xx = (yy - 1) * inv((D * yy + 1) % P) % P
        x = pow(xx, (P + 3) // 8, P)
        if (x * x - xx) % P != 0:
            x = x * SQRT_M1 % P
        if (x * x - xx) % P == 0 and not (x == 0 and sign):
            if (x & 1) != sign:
                x = P - x
            point = (x, y, 1, x * y % P)
    _point_cache[data] = point
    return point


def point_table(data):
    if data in _table_cache:
        return _table_cache[data]
    point = decode_point(data)
    table = None if point is None else make_table(point)
    _table_cache[data] = table
    return table


_seed_cache = {}


def key_info(seed):
    info = _seed_cache.get(seed)
    if info is None:
        digest = hashlib.sha512(seed).digest()
        scalar = bytearray(digest[:32])
        scalar[0] &= 248
        scalar[31] &= 127
        scalar[31] |= 64
        a = int.from_bytes(scalar, "little")
        public = encode_point(scalar_mul_base(a))
        info = (a, digest[32:], public)
        _seed_cache[seed] = info
    return info


def ed25519_public(seed):
    return key_info(seed)[2]


def ed25519_sign(seed, message):
    a, prefix, public = key_info(seed)
    r = int.from_bytes(hashlib.sha512(prefix + message).digest(), "little") % ORDER
    r_bytes = encode_point(scalar_mul_base(r))
    k = (
        int.from_bytes(
            hashlib.sha512(r_bytes + public + message).digest(), "little"
        )
        % ORDER
    )
    s = (r + k * a) % ORDER
    return r_bytes + s.to_bytes(32, "little")


def scalar_mul_small(point, n):
    out = IDENTITY
    cur = point
    while n:
        if n & 1:
            out = ext_add(out, cur)
        cur = ext_double(cur)
        n >>= 1
    return out


########## Labels, hashes and key rules ##########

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
REFUSED_SIGN_SET = set(REFUSED_SIGN)
REFUSED_SEAL_SET = set(REFUSED_SEAL)


def label(text):
    return b"semaphore e2ee v1 " + text + b"\0"


def h(*parts):
    return hashlib.sha256(b"".join(parts)).digest()


def user_id():
    return bytes(range(0x10, 0x20))


def repeated(byte):
    return bytes([byte]) * 32


def device_id(sign_key):
    return h(label(b"device id"), sign_key)[:16]


def key_id(sending_key):
    return h(label(b"key id"), sending_key)


def unhex(text):
    return bytes.fromhex(text)


def below_prime(key):
    return (int.from_bytes(key, "little") & ((1 << 255) - 1)) < P


def check_sign_key(key, disabled=frozenset()):
    if "sign_key_below_prime" not in disabled and not below_prime(key):
        return "range"
    if "sign_key_refused" not in disabled and key.hex() in REFUSED_SIGN_SET:
        return "refused"
    return "ok"


def check_seal_key(key, disabled=frozenset()):
    if "seal_key_below_prime" not in disabled and not below_prime(key):
        return "range"
    if "seal_key_top_bit" not in disabled and key[31] & 0x80:
        return "top bit"
    if "seal_key_refused" not in disabled and key.hex() in REFUSED_SEAL_SET:
        return "refused"
    return "ok"


########## Entries and lists ##########

SEAL_A = bytes([0x41]) * 32
SEAL_B = bytes([0x42]) * 32
SEAL_C = bytes([0x43]) * 32
SEAL_D = bytes([0x44]) * 32


def seed_n(n):
    return n.to_bytes(2, "big") + bytes([0x5A]) * 30


def seal_n(n):
    return n.to_bytes(2, "big") + bytes([0x21]) * 30


def consent_message(user, identity, role, subject_sign, seal, suite=1):
    return (
        label(b"join")
        + user
        + identity
        + bytes([role, suite])
        + subject_sign
        + seal
    )


class Device:
    def __init__(self, seed, index, public=None, torsion=None):
        self.seed = seed
        self.index = index
        self.scalar, self.prefix, normal = key_info(seed)
        self.public = normal if public is None else public
        self.id = device_id(self.public)
        self.torsion = torsion

    def sign(self, message):
        if self.torsion is None:
            return ed25519_sign(self.seed, message)
        r = int.from_bytes(hashlib.sha512(self.prefix + message).digest(), "little") % ORDER
        r_bytes = encode_point(scalar_mul_base(r))
        k = (
            int.from_bytes(
                hashlib.sha512(r_bytes + self.public + message).digest(), "little"
            )
            % ORDER
        )
        if k % 8 != 0:
            return None
        s = (r + k * self.scalar) % ORDER
        return r_bytes + s.to_bytes(32, "little")


def entry_without_signature(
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
    consent_bytes=None,
    extension=b"",
    declared_length=None,
    declared_extension_len=None,
):
    is_add = kind == 2
    base = 142 + (64 if is_add else 0)
    length = base + 2 + len(extension) + 64
    declared = length if declared_length is None else declared_length
    ext_len = len(extension) if declared_extension_len is None else declared_extension_len
    raw = bytearray()
    raw += declared.to_bytes(2, "big")
    raw += bytes([version, kind, role, suite])
    raw += generation.to_bytes(4, "big") + number.to_bytes(4, "big") + previous
    raw += subject_sign + subject_seal + signer_public
    if is_add:
        raw += bytes(64) if consent_bytes is None else consent_bytes
    raw += ext_len.to_bytes(2, "big") + extension
    return bytes(raw)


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
    signer_seed=None,
    signer_device=None,
    consent_bytes=None,
    extension=b"",
    declared_length=None,
    declared_extension_len=None,
    signature=None,
):
    raw = entry_without_signature(
        user,
        version=version,
        kind=kind,
        role=role,
        suite=suite,
        generation=generation,
        number=number,
        previous=previous,
        subject_sign=subject_sign,
        subject_seal=subject_seal,
        signer_public=signer_public,
        consent_bytes=consent_bytes,
        extension=extension,
        declared_length=declared_length,
        declared_extension_len=declared_extension_len,
    )
    if signature is None:
        signed = label(b"list entry") + user + raw
        if signer_device is not None:
            signature = signer_device.sign(signed)
        else:
            signature = ed25519_sign(signer_seed, signed)
    return raw + signature


class Builder:
    def __init__(self, user, generation, devices):
        self.user = user
        self.generation = generation
        self.devices = devices
        self.bytes = b""
        self.entries = []
        self.hashes = []
        self.identity = None
        self.active = {}

    def head_hash(self):
        return self.hashes[-1] if self.hashes else bytes(32)

    def number(self):
        return len(self.entries)

    def head(self):
        return (
            (0 if self.identity is None else self.generation).to_bytes(4, "big")
            + len(self.entries).to_bytes(4, "big")
            + self.head_hash()
        )

    def hash_at(self, number):
        if number < 1 or number > len(self.hashes):
            return None
        return self.hashes[number - 1]

    def entry(self, number):
        if number < 1 or number > len(self.entries):
            return None
        return self.entries[number - 1]

    def append(self, raw):
        self.bytes += raw
        self.entries.append(raw)
        self.hashes.append(h(label(b"list entry hash"), raw))
        if self.identity is None:
            self.identity = h(label(b"identity"), self.user + raw)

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
            signer_device=device,
            extension=extension,
        )
        self.append(raw)
        self.active[device.index] = (seal, 1)
        return raw

    def add(self, signer, subject, seal, role, extension=b"", consent_bytes=None):
        if consent_bytes is None:
            consent_bytes = ed25519_sign(
                subject.seed,
                consent_message(
                    self.user, self.identity, role, subject.public, seal
                ),
            )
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
            signer_device=signer,
            consent_bytes=consent_bytes,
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
            signer_device=signer,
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
            signer_device=signer,
            extension=extension,
        )
        self.append(raw)
        self.active[signer.index] = (seal, self.active[signer.index][1])
        return raw


def build_from_in(inp, limit=None):
    devices = [Device(unhex(dev["seed"]), i) for i, dev in enumerate(inp["devices"])]
    builder = Builder(unhex(inp["user"]), inp["generation"], devices)
    steps = inp["steps"] if limit is None else inp["steps"][:limit]
    for step in steps:
        ext = unhex(step.get("extension", ""))
        op = step["op"]
        if op == "first":
            builder.first(devices[step["device"]], unhex(step["seal"]), ext)
        elif op == "add":
            builder.add(
                devices[step["signer"]],
                devices[step["subject"]],
                unhex(step["seal"]),
                step["role"],
                ext,
            )
        elif op == "remove":
            builder.remove(devices[step["signer"]], devices[step["subject"]], ext)
        elif op == "new_seal":
            builder.new_seal(devices[step["signer"]], unhex(step["seal"]), ext)
        else:
            raise ValueError(op)
    return builder


########## The reader (2.2), from the design ##########

READER_CHECKS = (
    "empty_list",
    "max_entries",
    "version_is_one",
    "length_min",
    "length_max",
    "length_past_end",
    "kind_known",
    "role_known",
    "suite_is_one",
    "extension_max",
    "length_fits_fields",
    "generation_nonzero",
    "generation_same",
    "number_sequence",
    "previous_hash",
    "kind_matches_number",
    "sign_key_below_prime",
    "sign_key_refused",
    "seal_key_below_prime",
    "seal_key_top_bit",
    "seal_key_refused",
    "signer_active",
    "first_signer_is_subject",
    "first_role_is_app",
    "recovery_add_needs_app_signer",
    "self_signs_subject",
    "kind_role_is_app",
    "self_signer_is_app",
    "add_sign_key_new",
    "add_seal_key_new",
    "add_app_limit",
    "add_recovery_limit",
    "remove_subject_active",
    "remove_seal_matches",
    "remove_role_matches",
    "new_seal_key_new",
    "sig_first_half_check",
    "sig_last_half_order",
    "signature_equation",
    "consent_verifies",
    "room_to_remove",
)


class ReadError(Exception):
    def __init__(self, outcome, step):
        super().__init__(outcome, step)
        self.outcome = outcome
        self.step = step


class ParsedList:
    def __init__(self, user, data, entries, hashes, identity, generation):
        self.user = user
        self.bytes = data
        self.entries = entries
        self.hashes = hashes
        self.identity = identity
        self.generation = generation

    def number(self):
        return len(self.entries)

    def head_hash(self):
        return self.hashes[-1] if self.hashes else bytes(32)

    def head(self):
        return (
            self.generation.to_bytes(4, "big")
            + len(self.entries).to_bytes(4, "big")
            + self.head_hash()
        )

    def hash_at(self, number):
        if number < 1 or number > len(self.hashes):
            return None
        return self.hashes[number - 1]

    def entry(self, number):
        if number < 1 or number > len(self.entries):
            return None
        return self.entries[number - 1]


_verify_cache = {}


def verify_equation(public, r_bytes, s_bytes, message):
    key = (public, r_bytes, s_bytes, message)
    answer = _verify_cache.get(key)
    if answer is not None:
        return answer
    a_point = decode_point(public)
    r_point = decode_point(r_bytes)
    if a_point is None or r_point is None:
        answer = False
    else:
        table = point_table(public)
        if table is None:
            answer = False
        else:
            s = int.from_bytes(s_bytes, "little")
            k = (
                int.from_bytes(
                    hashlib.sha512(r_bytes + public + message).digest(), "little"
                )
                % ORDER
            )
            left = scalar_mul_base(s)
            right = ext_add(r_point, mul_table(k, table))
            answer = ext_eq(left, right)
    _verify_cache[key] = answer
    return answer


def verify_signature(public, signature, message, disabled):
    r_bytes = signature[:32]
    s_bytes = signature[32:]
    if "sig_first_half_check" not in disabled:
        if check_sign_key(r_bytes, disabled) != "ok":
            return False
    if "sig_last_half_order" not in disabled:
        if int.from_bytes(s_bytes, "little") >= ORDER:
            return False
    if "signature_equation" not in disabled:
        return verify_equation(public, r_bytes, s_bytes, message)
    return True


def read_list(user, data, disabled=frozenset()):
    if len(data) == 0:
        if "empty_list" in disabled:
            return ParsedList(user, b"", [], [], bytes(32), 0)
        raise ReadError("damaged", 1)

    entries = []
    hashes = []
    identity = None
    generation = 0
    active = []
    ever_sign = set()
    ever_seal = set()
    ever_device = set()
    pos = 0
    length = 0

    while pos < len(data):
        if "max_entries" not in disabled and len(entries) >= 1024:
            raise ReadError("damaged", 0)
        rest = data[pos:]
        if len(rest) < 3:
            raise ReadError("damaged", 1)
        version = rest[2]
        if "version_is_one" not in disabled and version != 1:
            raise ReadError("too new", 1)
        if len(rest) < 208:
            raise ReadError("damaged", 1)
        length = int.from_bytes(rest[0:2], "big")
        if "length_min" not in disabled and length < 208:
            raise ReadError("damaged", 1)
        if "length_max" not in disabled and length > 2320:
            raise ReadError("damaged", 1)
        if "length_past_end" not in disabled and length > len(rest):
            raise ReadError("damaged", 1)
        raw = rest[:length]

        kind = raw[3]
        role = raw[4]
        suite = raw[5]
        if "kind_known" not in disabled and kind not in (1, 2, 3, 4):
            raise ReadError("too new", 1)
        if "role_known" not in disabled and role not in (1, 2):
            raise ReadError("damaged", 1)
        if "suite_is_one" not in disabled and suite != 1:
            raise ReadError("too new", 1)

        base = 142 + (64 if kind == 2 else 0)
        ext_len = int.from_bytes(raw[base : base + 2], "big")
        if "extension_max" not in disabled and ext_len > 2048:
            raise ReadError("damaged", 2)
        if "length_fits_fields" not in disabled and base + 2 + ext_len + 64 != length:
            raise ReadError("damaged", 2)

        gen = int.from_bytes(raw[6:10], "big")
        number = int.from_bytes(raw[10:14], "big")
        previous = raw[14:46]
        subject_sign = raw[46:78]
        subject_seal = raw[78:110]
        signer = raw[110:142]
        consent = raw[142:206] if kind == 2 else None
        signature = raw[-64:]

        if "generation_nonzero" not in disabled and gen == 0:
            raise ReadError("damaged", 3)
        if entries and "generation_same" not in disabled and gen != generation:
            raise ReadError("damaged", 3)
        if "number_sequence" not in disabled and number != len(entries) + 1:
            raise ReadError("damaged", 3)
        expected_previous = hashes[-1] if hashes else bytes(32)
        if "previous_hash" not in disabled and previous != expected_previous:
            raise ReadError("damaged", 3)

        if "kind_matches_number" not in disabled and (
            (number == 1) != (kind == 1)
        ):
            raise ReadError("damaged", 4)

        if check_sign_key(subject_sign, disabled) != "ok":
            raise ReadError("damaged", 5)
        if check_seal_key(subject_seal, disabled) != "ok":
            raise ReadError("damaged", 5)
        if check_sign_key(signer, disabled) != "ok":
            raise ReadError("damaged", 5)

        if number == 1:
            if "first_signer_is_subject" not in disabled and signer != subject_sign:
                raise ReadError("damaged", 6)
            if "first_role_is_app" not in disabled and role != 1:
                raise ReadError("damaged", 6)
        else:
            act = next((a for a in active if a[0] == signer), None)
            if act is None and "signer_active" not in disabled:
                raise ReadError("damaged", 6)
            if kind in (1, 4):
                if "self_signs_subject" not in disabled and signer != subject_sign:
                    raise ReadError("damaged", 6)
                if "kind_role_is_app" not in disabled and role != 1:
                    raise ReadError("damaged", 6)
                if (
                    "self_signer_is_app" not in disabled
                    and act is not None
                    and act[2] != 1
                ):
                    raise ReadError("damaged", 6)
            elif kind == 2:
                if (
                    role == 2
                    and "recovery_add_needs_app_signer" not in disabled
                    and (act is None or act[2] != 1)
                ):
                    raise ReadError("damaged", 6)

        if kind == 2:
            subject_device_id = device_id(subject_sign)
            if "add_sign_key_new" not in disabled and (
                subject_sign in ever_sign or subject_device_id in ever_device
            ):
                raise ReadError("damaged", 7)
            if "add_seal_key_new" not in disabled and subject_seal in ever_seal:
                raise ReadError("damaged", 7)
            apps = sum(1 for a in active if a[2] == 1) + (1 if role == 1 else 0)
            if "add_app_limit" not in disabled and apps > 10:
                raise ReadError("damaged", 7)
            recovery = sum(1 for a in active if a[2] == 2) + (1 if role == 2 else 0)
            if "add_recovery_limit" not in disabled and recovery > 1:
                raise ReadError("damaged", 7)
        elif kind == 3:
            act = next((a for a in active if a[0] == subject_sign), None)
            if act is None:
                if "remove_subject_active" not in disabled:
                    raise ReadError("damaged", 7)
            else:
                if "remove_seal_matches" not in disabled and act[1] != subject_seal:
                    raise ReadError("damaged", 7)
                if "remove_role_matches" not in disabled and act[2] != role:
                    raise ReadError("damaged", 7)
        elif kind == 4:
            if not any(a[0] == subject_sign for a in active):
                raise ReadError("damaged", 7)
            if "new_seal_key_new" not in disabled and subject_seal in ever_seal:
                raise ReadError("damaged", 7)

        signed = label(b"list entry") + user + raw[:-64]
        if not verify_signature(signer, signature, signed, disabled):
            raise ReadError("damaged", 8)
        if kind == 2:
            if "consent_verifies" not in disabled:
                body = consent_message(
                    user,
                    bytes(32) if identity is None else identity,
                    role,
                    subject_sign,
                    subject_seal,
                    suite,
                )
                if not verify_signature(subject_sign, consent, body, disabled):
                    raise ReadError("damaged", 8)

        if kind in (2, 4):
            active_after = len(active) + (1 if kind == 2 else 0)
            if "room_to_remove" not in disabled and 1024 - number < active_after:
                raise ReadError("damaged", 9)

        entry_hash = h(label(b"list entry hash"), raw)
        if not entries:
            identity = h(label(b"identity"), user + raw)
            generation = gen
        ever_sign.add(subject_sign)
        ever_seal.add(subject_seal)
        ever_device.add(device_id(subject_sign))
        if kind in (1, 2):
            active.append((subject_sign, subject_seal, role))
        elif kind == 3:
            active = [a for a in active if a[0] != subject_sign]
        elif kind == 4:
            active = [
                (a[0], subject_seal, a[2]) if a[0] == subject_sign else a
                for a in active
            ]
        entries.append(raw)
        hashes.append(entry_hash)
        pos += length

    if identity is None:
        raise ReadError("damaged", 1)
    return ParsedList(user, data, entries, hashes, identity, generation)


def check_list(user, data, disabled=frozenset()):
    try:
        return "good", read_list(user, data, disabled)
    except ReadError as err:
        return err.outcome, err.step


########## Comparison (3.1), from the design ##########

COMPARE_CHECKS = (
    "compare_users",
    "compare_generation_higher",
    "compare_generation_lower",
    "compare_same",
    "compare_longer",
    "compare_shorter",
)


def compare_lists(known, server, disabled=frozenset()):
    if "compare_users" not in disabled and known.user != server.user:
        return "DifferentUsers", []
    if "compare_generation_higher" not in disabled and (
        server.generation > known.generation
    ):
        return "StartedOver", []
    if "compare_generation_lower" not in disabled and (
        server.generation < known.generation
    ):
        return "Old", []
    if (
        "compare_same" not in disabled
        and server.number() == known.number()
        and server.head_hash() == known.head_hash()
    ):
        return "Same", []
    if (
        "compare_longer" not in disabled
        and server.number() > known.number()
        and server.hash_at(known.number()) == known.head_hash()
    ):
        return "Longer", []
    if (
        "compare_shorter" not in disabled
        and known.number() > server.number()
        and known.hash_at(server.number()) == server.head_hash()
    ):
        missing = [known.entry(n) for n in range(server.number() + 1, known.number() + 1)]
        return "Shorter", missing
    return "Fork", []


########## Cases ##########

BUILT_RECIPES = {}


def valid_case(devices, user, generation, steps, name):
    recipe = {
        "user": user.hex(),
        "generation": generation,
        "devices": [{"seed": d.seed.hex()} for d in devices],
        "steps": steps,
    }
    return {
        "name": name,
        "in": recipe,
        "bytes": build_from_in(recipe).bytes.hex(),
        "out": {
            "identity": build_from_in(recipe).identity.hex(),
            "head": build_from_in(recipe).head().hex(),
        },
    }


def long_recipe():
    """1,024 entries: first, 9 adds, a remove, add, 501 remove/add cycles, 10 removes."""
    devices = [Device(seed_n(i + 1), i) for i in range(512)]
    seals = [seal_n(i + 1) for i in range(512)]
    steps = [{"op": "first", "device": 0, "seal": seals[0].hex(), "extension": ""}]
    for dev in range(1, 10):
        steps.append(
            {
                "op": "add",
                "signer": 0,
                "subject": dev,
                "seal": seals[dev].hex(),
                "role": 1,
                "extension": "",
            }
        )
    steps.append({"op": "remove", "signer": 0, "subject": 9, "extension": ""})
    filler = 10
    steps.append(
        {
            "op": "add",
            "signer": 0,
            "subject": filler,
            "seal": seals[filler].hex(),
            "role": 1,
            "extension": "",
        }
    )
    for _ in range(501):
        steps.append({"op": "remove", "signer": 0, "subject": filler, "extension": ""})
        filler += 1
        steps.append(
            {
                "op": "add",
                "signer": 0,
                "subject": filler,
                "seal": seals[filler].hex(),
                "role": 1,
                "extension": "",
            }
        )
    # filler is 511 now. Remove it, devices 8..1, then device 0.
    steps.append({"op": "remove", "signer": 0, "subject": filler, "extension": ""})
    for dev in range(8, 0, -1):
        steps.append({"op": "remove", "signer": 0, "subject": dev, "extension": ""})
    steps.append({"op": "remove", "signer": 0, "subject": 0, "extension": ""})
    assert len(steps) == 1024
    return {
        "user": user_id().hex(),
        "generation": 11,
        "devices": [{"seed": d.seed.hex()} for d in devices],
        "steps": steps,
    }


def good_lists(long_value, long_builder):
    cases = []

    user = user_id()
    devices = [Device(repeated(0x11), 0), Device(repeated(0x22), 1), Device(repeated(0x33), 2)]
    steps = [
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
        {"op": "new_seal", "signer": 0, "seal": SEAL_D.hex(), "extension": ""},
        {"op": "remove", "signer": 0, "subject": 2, "extension": ""},
    ]
    cases.append(valid_case(devices, user, 7, steps, "a list with every entry kind"))

    # A 2,048-byte extension, and an add with one (the largest entry, 2,320 bytes).
    ext_devices = [Device(repeated(0x51), 0), Device(repeated(0x52), 1)]
    ext_steps = [
        {"op": "first", "device": 0, "seal": SEAL_A.hex(), "extension": bytes([0xA5] * 2048).hex()},
        {
            "op": "add",
            "signer": 0,
            "subject": 1,
            "seal": SEAL_B.hex(),
            "role": 1,
            "extension": bytes([0x5A] * 2048).hex(),
        },
    ]
    cases.append(valid_case(ext_devices, user, 8, ext_steps, "extensions at 2,048 bytes"))

    # Ten active app devices plus a recovery key.
    many_devices = [Device(seed_n(i + 1), i) for i in range(11)]
    many_steps = [{"op": "first", "device": 0, "seal": seal_n(1).hex(), "extension": ""}]
    for dev in range(1, 10):
        many_steps.append(
            {
                "op": "add",
                "signer": 0,
                "subject": dev,
                "seal": seal_n(dev + 1).hex(),
                "role": 1,
                "extension": "",
            }
        )
    many_steps.append(
        {
            "op": "add",
            "signer": 0,
            "subject": 10,
            "seal": seal_n(11).hex(),
            "role": 2,
            "extension": "",
        }
    )
    cases.append(valid_case(many_devices, user, 9, many_steps, "ten app devices plus a recovery key"))

    # A kind 4 entry (and then remove the device).
    k4_devices = [Device(repeated(0x61), 0)]
    k4_steps = [
        {"op": "first", "device": 0, "seal": SEAL_A.hex(), "extension": ""},
        {"op": "new_seal", "signer": 0, "seal": SEAL_D.hex(), "extension": ""},
    ]
    cases.append(valid_case(k4_devices, user, 10, k4_steps, "a new seal key"))

    # Everything removed.
    removed_devices = [Device(repeated(0x71), 0), Device(repeated(0x72), 1)]
    removed_steps = [
        {"op": "first", "device": 0, "seal": SEAL_A.hex(), "extension": ""},
        {
            "op": "add",
            "signer": 0,
            "subject": 1,
            "seal": SEAL_B.hex(),
            "role": 1,
            "extension": "",
        },
        {"op": "remove", "signer": 0, "subject": 1, "extension": ""},
        {"op": "remove", "signer": 0, "subject": 0, "extension": ""},
    ]
    cases.append(valid_case(removed_devices, user, 12, removed_steps, "everything removed"))

    # Generation at 2^31.
    high_devices = [Device(repeated(0x81), 0)]
    high_steps = [{"op": "first", "device": 0, "seal": SEAL_A.hex(), "extension": ""}]
    cases.append(valid_case(high_devices, user, 2_147_483_648, high_steps, "generation at 2^31"))

    # 1,024 entries, stored as a recipe.
    full = long_builder
    cases.append(
        {
            "name": "1,024 entries",
            "recipe": "long",
            "out": {
                "identity": full.identity.hex(),
                "head": full.head().hex(),
                "number": 1024,
                "length": len(full.bytes),
                "sha256": hashlib.sha256(full.bytes).hexdigest(),
            },
        }
    )

    # A sign key outside the main subgroup: A = [a]B + T with T of order 8.
    torsion_seed = repeated(0x77)
    torsion_point = decode_point(bytes.fromhex(REFUSED_SIGN[6]))
    assert torsion_point is not None
    assert ext_eq(scalar_mul_small(torsion_point, 8), IDENTITY)
    assert not ext_eq(scalar_mul_small(torsion_point, 4), IDENTITY)
    a = key_info(torsion_seed)[0]
    torsion_public = encode_point(ext_add(scalar_mul_base(a), torsion_point))
    assert check_sign_key(torsion_public) == "ok"
    torsion_device = Device(torsion_seed, 0, public=torsion_public, torsion=torsion_point)
    torsion_entry = None
    for candidate in range(256):
        extension = bytes([candidate])
        raw = entry_without_signature(
            user,
            kind=1,
            role=1,
            generation=13,
            number=1,
            previous=bytes(32),
            subject_sign=torsion_public,
            subject_seal=SEAL_A,
            signer_public=torsion_public,
            extension=extension,
        )
        signature = torsion_device.sign(label(b"list entry") + user + raw)
        if signature is not None:
            torsion_entry = raw + signature
            break
    assert torsion_entry is not None
    torsion_head = (
        (13).to_bytes(4, "big")
        + (1).to_bytes(4, "big")
        + h(label(b"list entry hash"), torsion_entry)
    )
    torsion_identity = h(label(b"identity"), user + torsion_entry)
    cases.append(
        {
            "name": "a sign key outside the main subgroup",
            "user": user.hex(),
            "bytes": torsion_entry.hex(),
            "out": {
                "identity": torsion_identity.hex(),
                "head": torsion_head.hex(),
            },
        }
    )
    return cases


def error_case(name, user, raw, outcome, step):
    return {
        "name": name,
        "bytes": raw.hex(),
        "context": {"user": user.hex()},
        "error": outcome,
        "step": step,
    }


def error_cases(long_recipe_value):
    user = user_id()
    d0 = Device(repeated(0x11), 0)
    d1 = Device(repeated(0x22), 1)
    d2 = Device(repeated(0x33), 2)
    d9 = Device(repeated(0x99), 9)
    cases = []

    def first_fields(**changes):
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

    def append(base, raw):
        return base.bytes + raw

    def entry_for(base, **fields):
        defaults = dict(
            user=user,
            kind=3,
            role=1,
            suite=1,
            generation=base.generation,
            number=base.number() + 1,
            previous=base.head_hash(),
        )
        defaults.update(fields)
        return encode_entry(**defaults)

    # Step 0 / 1.
    cases.append(error_case("empty list", user, b"", "damaged", 1))
    cases.append(error_case("fewer than three bytes left", user, b"\x00\xd0", "damaged", 1))
    cases.append(error_case("fewer than 208 bytes left", user, first_fields()[:100], "damaged", 1))
    long_builder = BUILT_RECIPES["long"]
    long_case = {
        "name": "a 1,025th entry",
        "base_recipe": "long",
        "base_steps": 1024,
        "bytes": entry_for(
            long_builder,
            kind=3,
            role=1,
            number=1025,
            previous=long_builder.head_hash(),
            subject_sign=Device(seed_n(1), 0).public,
            subject_seal=seal_n(1),
            signer_public=Device(seed_n(1), 0).public,
            signer_seed=seed_n(1),
        ).hex(),
        "context": {"user": user.hex()},
        "error": "damaged",
        "step": 0,
    }
    cases.append(long_case)
    cases.append(error_case("length 207", user, first_fields(declared_length=207), "damaged", 1))
    # An actual 2,321-byte add: an add with a 2,049-byte extension.
    add_over = encode_entry(
        user,
        kind=2,
        role=1,
        generation=1,
        number=1,
        previous=bytes(32),
        subject_sign=d1.public,
        subject_seal=SEAL_B,
        signer_public=d0.public,
        signer_seed=d0.seed,
        consent_bytes=bytes(64),
        extension=bytes(2049),
    )
    assert len(add_over) == 2321
    cases.append(error_case("length 2,321", user, add_over, "damaged", 1))
    cases.append(
        error_case(
            "length past the end", user, first_fields(declared_length=209), "damaged", 1
        )
    )
    cases.append(
        error_case(
            "version 2 with a normal length",
            user,
            first_fields(version=2),
            "too new",
            1,
        )
    )
    cases.append(
        error_case(
            "version 2 with length 3,000",
            user,
            first_fields(version=2, declared_length=3000),
            "too new",
            1,
        )
    )
    cases.append(
        error_case(
            "unknown kind", user, first_fields(kind=5), "too new", 1
        )
    )
    cases.append(error_case("role 0", user, first_fields(role=0), "damaged", 1))
    cases.append(error_case("role 3", user, first_fields(role=3), "damaged", 1))
    cases.append(
        error_case("suite 2", user, first_fields(suite=2), "too new", 1)
    )

    # Step 2.
    cases.append(
        error_case(
            "extension length 2,049",
            user,
            first_fields(extension=bytes(2049)),
            "damaged",
            2,
        )
    )
    cases.append(
        error_case(
            "length does not fit its fields",
            user,
            first_fields(declared_extension_len=1),
            "damaged",
            2,
        )
    )

    # Step 3.
    cases.append(
        error_case("generation 0", user, first_fields(generation=0), "damaged", 3)
    )
    list5 = Builder(user, 5, [d0])
    list5.first(d0, SEAL_A)
    cases.append(
        error_case(
            "generation changed",
            user,
            append(
                list5,
                entry_for(
                    list5,
                    generation=6,
                    subject_sign=d0.public,
                    subject_seal=SEAL_A,
                    signer_public=d0.public,
                    signer_seed=d0.seed,
                ),
            ),
            "damaged",
            3,
        )
    )
    list1 = Builder(user, 1, [d0])
    list1.first(d0, SEAL_A)
    cases.append(
        error_case(
            "wrong number",
            user,
            append(
                list1,
                entry_for(
                    list1,
                    number=3,
                    subject_sign=d0.public,
                    subject_seal=SEAL_A,
                    signer_public=d0.public,
                    signer_seed=d0.seed,
                ),
            ),
            "damaged",
            3,
        )
    )
    cases.append(
        error_case(
            "wrong previous hash",
            user,
            append(
                list1,
                entry_for(
                    list1,
                    previous=bytes(32),
                    subject_sign=d0.public,
                    subject_seal=SEAL_A,
                    signer_public=d0.public,
                    signer_seed=d0.seed,
                ),
            ),
            "damaged",
            3,
        )
    )

    # Step 4.
    cases.append(
        error_case(
            "entry 1 of another kind",
            user,
            encode_entry(
                user,
                kind=3,
                role=1,
                generation=1,
                number=1,
                previous=bytes(32),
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
            "kind 1 at number 2",
            user,
            append(
                list1,
                entry_for(
                    list1,
                    kind=1,
                    subject_sign=d0.public,
                    subject_seal=SEAL_A,
                    signer_public=d0.public,
                    signer_seed=d0.seed,
                ),
            ),
            "damaged",
            4,
        )
    )

    # Step 5.
    cases.append(
        error_case(
            "refused subject sign key",
            user,
            first_fields(
                subject_sign=bytes.fromhex(REFUSED_SIGN[0]),
                signer_public=d0.public,
                signer_seed=d0.seed,
            ),
            "damaged",
            5,
        )
    )
    cases.append(
        error_case(
            "refused subject seal key",
            user,
            first_fields(subject_seal=bytes(32)),
            "damaged",
            5,
        )
    )
    top_seal = bytearray(SEAL_A)
    top_seal[31] |= 0x80
    cases.append(
        error_case(
            "seal key with its top bit set",
            user,
            first_fields(subject_seal=bytes(top_seal)),
            "damaged",
            5,
        )
    )
    cases.append(
        error_case(
            "subject seal key not below the field prime",
            user,
            first_fields(subject_seal=FIELD_PRIME_BYTES),
            "damaged",
            5,
        )
    )
    cases.append(
        error_case(
            "subject sign key not below the field prime",
            user,
            first_fields(subject_sign=FIELD_PRIME_BYTES, signer_public=d0.public, signer_seed=d0.seed),
            "damaged",
            5,
        )
    )
    cases.append(
        error_case(
            "refused signer key",
            user,
            first_fields(
                signer_public=bytes.fromhex(REFUSED_SIGN[0]),
                signer_seed=d0.seed,
            ),
            "damaged",
            5,
        )
    )
    cases.append(
        error_case(
            "signer key not below the field prime",
            user,
            first_fields(signer_public=FIELD_PRIME_BYTES, signer_seed=d0.seed),
            "damaged",
            5,
        )
    )

    # Step 6.
    cases.append(
        error_case(
            "entry 1 not signed by its subject",
            user,
            first_fields(
                subject_sign=d0.public,
                signer_public=d1.public,
                signer_seed=d1.seed,
            ),
            "damaged",
            6,
        )
    )
    cases.append(
        error_case(
            "entry 1 with role 2",
            user,
            first_fields(role=2),
            "damaged",
            6,
        )
    )
    cases.append(
        error_case(
            "signer never on the list",
            user,
            append(
                list1,
                entry_for(
                    list1,
                    subject_sign=d0.public,
                    subject_seal=SEAL_A,
                    signer_public=d9.public,
                    signer_seed=d9.seed,
                ),
            ),
            "damaged",
            6,
        )
    )
    removed_base = Builder(user, 1, [d0, d1])
    removed_base.first(d0, SEAL_A)
    removed_base.add(d0, d1, SEAL_B, 1)
    removed_base.remove(d0, d1)
    cases.append(
        error_case(
            "signer removed earlier",
            user,
            append(
                removed_base,
                entry_for(
                    removed_base,
                    subject_sign=d0.public,
                    subject_seal=SEAL_A,
                    signer_public=d1.public,
                    signer_seed=d1.seed,
                ),
            ),
            "damaged",
            6,
        )
    )
    rec_base = Builder(user, 1, [d0, d1, d2])
    rec_base.first(d0, SEAL_A)
    rec_base.add(d0, d1, SEAL_B, 2)
    consent_d2 = ed25519_sign(
        d2.seed,
        consent_message(user, rec_base.identity, 2, d2.public, SEAL_C),
    )
    cases.append(
        error_case(
            "recovery key adding a recovery key",
            user,
            append(
                rec_base,
                entry_for(
                    rec_base,
                    kind=2,
                    role=2,
                    subject_sign=d2.public,
                    subject_seal=SEAL_C,
                    signer_public=d1.public,
                    signer_seed=d1.seed,
                    consent_bytes=consent_d2,
                ),
            ),
            "damaged",
            6,
        )
    )
    two_base = Builder(user, 1, [d0, d1])
    two_base.first(d0, SEAL_A)
    two_base.add(d0, d1, SEAL_B, 1)
    cases.append(
        error_case(
            "kind 4 signed by another active device",
            user,
            append(
                two_base,
                entry_for(
                    two_base,
                    kind=4,
                    role=1,
                    subject_sign=d0.public,
                    subject_seal=SEAL_D,
                    signer_public=d1.public,
                    signer_seed=d1.seed,
                ),
            ),
            "damaged",
            6,
        )
    )
    cases.append(
        error_case(
            "kind 4 with role 2",
            user,
            append(
                list1,
                entry_for(
                    list1,
                    kind=4,
                    role=2,
                    subject_sign=d0.public,
                    subject_seal=SEAL_D,
                    signer_public=d0.public,
                    signer_seed=d0.seed,
                ),
            ),
            "damaged",
            6,
        )
    )
    rec_k4 = Builder(user, 1, [d0, d1])
    rec_k4.first(d0, SEAL_A)
    rec_k4.add(d0, d1, SEAL_B, 2)
    cases.append(
        error_case(
            "kind 4 from a recovery key",
            user,
            append(
                rec_k4,
                entry_for(
                    rec_k4,
                    kind=4,
                    role=1,
                    subject_sign=d1.public,
                    subject_seal=SEAL_D,
                    signer_public=d1.public,
                    signer_seed=d1.seed,
                ),
            ),
            "damaged",
            6,
        )
    )

    # Step 7.
    consent_d0 = ed25519_sign(
        d0.seed,
        consent_message(user, list1.identity, 1, d0.public, SEAL_B),
    )
    cases.append(
        error_case(
            "sign key used before",
            user,
            append(
                list1,
                entry_for(
                    list1,
                    kind=2,
                    role=1,
                    subject_sign=d0.public,
                    subject_seal=SEAL_B,
                    signer_public=d0.public,
                    signer_seed=d0.seed,
                    consent_bytes=consent_d0,
                ),
            ),
            "damaged",
            7,
        )
    )
    consent_d1_a = ed25519_sign(
        d1.seed,
        consent_message(user, list1.identity, 1, d1.public, SEAL_A),
    )
    cases.append(
        error_case(
            "seal key used before",
            user,
            append(
                list1,
                entry_for(
                    list1,
                    kind=2,
                    role=1,
                    subject_sign=d1.public,
                    subject_seal=SEAL_A,
                    signer_public=d0.public,
                    signer_seed=d0.seed,
                    consent_bytes=consent_d1_a,
                ),
            ),
            "damaged",
            7,
        )
    )
    ten = Builder(user, 1, [Device(seed_n(i + 1), i) for i in range(11)])
    ten_devices = ten.devices
    ten.first(ten_devices[0], seal_n(1))
    for dev in range(1, 10):
        ten.add(ten_devices[0], ten_devices[dev], seal_n(dev + 1), 1)
    assert len(ten.active) == 10
    extra_device = Device(seed_n(11), 10)
    consent_extra = ed25519_sign(
        extra_device.seed,
        consent_message(user, ten.identity, 1, extra_device.public, seal_n(11)),
    )
    cases.append(
        error_case(
            "an 11th app device",
            user,
            append(
                ten,
                entry_for(
                    ten,
                    kind=2,
                    role=1,
                    subject_sign=extra_device.public,
                    subject_seal=seal_n(11),
                    signer_public=ten_devices[0].public,
                    signer_seed=ten_devices[0].seed,
                    consent_bytes=consent_extra,
                ),
            ),
            "damaged",
            7,
        )
    )
    rec_once = Builder(user, 1, [d0, d1, d2])
    rec_once.first(d0, SEAL_A)
    rec_once.add(d0, d1, SEAL_B, 2)
    consent_d2_rec = ed25519_sign(
        d2.seed,
        consent_message(user, rec_once.identity, 2, d2.public, SEAL_C),
    )
    cases.append(
        error_case(
            "a second recovery key",
            user,
            append(
                rec_once,
                entry_for(
                    rec_once,
                    kind=2,
                    role=2,
                    subject_sign=d2.public,
                    subject_seal=SEAL_C,
                    signer_public=d0.public,
                    signer_seed=d0.seed,
                    consent_bytes=consent_d2_rec,
                ),
            ),
            "damaged",
            7,
        )
    )
    cases.append(
        error_case(
            "removing an inactive device",
            user,
            append(
                list1,
                entry_for(
                    list1,
                    subject_sign=d9.public,
                    subject_seal=SEAL_B,
                    signer_public=d0.public,
                    signer_seed=d0.seed,
                ),
            ),
            "damaged",
            7,
        )
    )
    cases.append(
        error_case(
            "removing with the wrong seal key",
            user,
            append(
                list1,
                entry_for(
                    list1,
                    subject_sign=d0.public,
                    subject_seal=SEAL_B,
                    signer_public=d0.public,
                    signer_seed=d0.seed,
                ),
            ),
            "damaged",
            7,
        )
    )
    cases.append(
        error_case(
            "removing with the wrong role",
            user,
            append(
                list1,
                entry_for(
                    list1,
                    role=2,
                    subject_sign=d0.public,
                    subject_seal=SEAL_A,
                    signer_public=d0.public,
                    signer_seed=d0.seed,
                ),
            ),
            "damaged",
            7,
        )
    )
    cases.append(
        error_case(
            "kind 4 with an old seal key",
            user,
            append(
                list1,
                entry_for(
                    list1,
                    kind=4,
                    role=1,
                    subject_sign=d0.public,
                    subject_seal=SEAL_A,
                    signer_public=d0.public,
                    signer_seed=d0.seed,
                ),
            ),
            "damaged",
            7,
        )
    )

    # Step 8.
    cases.append(
        error_case(
            "bad signature",
            user,
            append(
                list1,
                entry_for(
                    list1,
                    subject_sign=d0.public,
                    subject_seal=SEAL_A,
                    signer_public=d0.public,
                    signer_seed=d1.seed,
                ),
            ),
            "damaged",
            8,
        )
    )
    bad_consent = ed25519_sign(
        d0.seed,
        consent_message(user, list1.identity, 1, d1.public, SEAL_B),
    )
    cases.append(
        error_case(
            "bad consent",
            user,
            append(
                list1,
                entry_for(
                    list1,
                    kind=2,
                    role=1,
                    subject_sign=d1.public,
                    subject_seal=SEAL_B,
                    signer_public=d0.public,
                    signer_seed=d0.seed,
                    consent_bytes=bad_consent,
                ),
            ),
            "damaged",
            8,
        )
    )
    consent_other_identity = ed25519_sign(
        d1.seed,
        consent_message(user, bytes(32), 1, d1.public, SEAL_B),
    )
    cases.append(
        error_case(
            "consent for another identity",
            user,
            append(
                list1,
                entry_for(
                    list1,
                    kind=2,
                    role=1,
                    subject_sign=d1.public,
                    subject_seal=SEAL_B,
                    signer_public=d0.public,
                    signer_seed=d0.seed,
                    consent_bytes=consent_other_identity,
                ),
            ),
            "damaged",
            8,
        )
    )
    consent_other_user = ed25519_sign(
        d1.seed,
        consent_message(bytes(range(0x20, 0x30)), list1.identity, 1, d1.public, SEAL_B),
    )
    cases.append(
        error_case(
            "consent for another user",
            user,
            append(
                list1,
                entry_for(
                    list1,
                    kind=2,
                    role=1,
                    subject_sign=d1.public,
                    subject_seal=SEAL_B,
                    signer_public=d0.public,
                    signer_seed=d0.seed,
                    consent_bytes=consent_other_user,
                ),
            ),
            "damaged",
            8,
        )
    )
    other_user = bytes(range(0x20, 0x30))
    cases.append(
        error_case(
            "a list read for another user",
            other_user,
            list1.bytes,
            "damaged",
            8,
        )
    )

    # Signature checks in 2.1.
    rng_point = encode_point(IDENTITY)
    message = label(b"list entry") + user + first_fields()[:-64]
    k = (
        int.from_bytes(
            hashlib.sha512(rng_point + d0.public + message).digest(), "little"
        )
        % ORDER
    )
    s = (k * key_info(d0.seed)[0]) % ORDER
    identity_sig = rng_point + s.to_bytes(32, "little")
    cases.append(
        error_case(
            "first half is a refused key",
            user,
            first_fields(signature=identity_sig),
            "damaged",
            8,
        )
    )
    valid_sig = ed25519_sign(d0.seed, message)
    cases.append(
        error_case(
            "first half not below the field prime",
            user,
            first_fields(signature=FIELD_PRIME_BYTES + valid_sig[32:]),
            "damaged",
            8,
        )
    )
    s_plus_order = (
        int.from_bytes(valid_sig[32:], "little") + ORDER
    ).to_bytes(32, "little")
    cases.append(
        error_case(
            "last half not below the group order",
            user,
            first_fields(signature=valid_sig[:32] + s_plus_order),
            "damaged",
            8,
        )
    )

    # Reader order: the bad signature in entry 1 is reached before version 2 in entry 2.
    bad_sig_entry = encode_entry(
        user,
        kind=1,
        role=1,
        generation=1,
        number=1,
        previous=bytes(32),
        subject_sign=d0.public,
        subject_seal=SEAL_A,
        signer_public=d0.public,
        signer_seed=d1.seed,
    )
    version2_entry = encode_entry(
        user,
        version=2,
        kind=1,
        role=1,
        generation=1,
        number=2,
        previous=h(label(b"list entry hash"), bad_sig_entry),
        subject_sign=d0.public,
        subject_seal=SEAL_A,
        signer_public=d0.public,
        signer_seed=d0.seed,
    )
    cases.append(
        error_case(
            "bad signature in entry 1 before version 2 in entry 2",
            user,
            bad_sig_entry + version2_entry,
            "damaged",
            8,
        )
    )

    # Step 9: base is the 1,023-entry prefix of the long recipe, ending with device 0 active.
    base = build_from_in(long_recipe_value, 1023)
    assert base.number() == 1023
    assert list(base.active) == [0]
    active_device = base.devices[0]
    active_seal = base.active[0][0]
    new_device = Device(seed_n(600), 600)
    consent_new = ed25519_sign(
        new_device.seed,
        consent_message(user, base.identity, 1, new_device.public, seal_n(601)),
    )
    add_fault = entry_for(
        base,
        kind=2,
        role=1,
        subject_sign=new_device.public,
        subject_seal=seal_n(601),
        signer_public=active_device.public,
        signer_seed=active_device.seed,
        consent_bytes=consent_new,
    )
    cases.append(
        {
            "name": "an add when too few entries are left",
            "base_recipe": "long",
            "base_steps": 1023,
            "bytes": add_fault.hex(),
            "context": {"user": user.hex()},
            "error": "damaged",
            "step": 9,
        }
    )
    seal_fault = entry_for(
        base,
        kind=4,
        role=1,
        subject_sign=active_device.public,
        subject_seal=seal_n(602),
        signer_public=active_device.public,
        signer_seed=active_device.seed,
    )
    cases.append(
        {
            "name": "a new seal key when too few entries are left",
            "base_recipe": "long",
            "base_steps": 1023,
            "bytes": seal_fault.hex(),
            "context": {"user": user.hex()},
            "error": "damaged",
            "step": 9,
        }
    )
    return cases


def compare_cases():
    user = user_id()
    other_user = bytes(range(0x20, 0x30))
    d0 = Device(repeated(0x11), 0)
    d1 = Device(repeated(0x22), 1)
    d2 = Device(repeated(0x33), 2)
    d3 = Device(repeated(0x44), 3)

    base = Builder(user, 100, [d0, d1])
    base.first(d0, SEAL_A)
    base.add(d0, d1, SEAL_B, 1)

    longer = Builder(user, 100, [d0, d1, d2])
    longer.first(d0, SEAL_A)
    longer.add(d0, d1, SEAL_B, 1)
    third = longer.add(d0, d2, SEAL_C, 1)

    fork = Builder(user, 100, [d0, d3])
    fork.first(d0, SEAL_A)
    fork.add(d0, d3, SEAL_D, 1)

    started = Builder(user, 101, [d1])
    started.first(d1, SEAL_B)

    old = Builder(user, 99, [d0])
    old.first(d0, SEAL_A)

    one = Builder(user, 100, [d0])
    one.first(d0, SEAL_A)

    one_fork = Builder(user, 100, [d2])
    one_fork.first(d2, SEAL_C)

    high = Builder(user, 3_000_000_000, [d0, d1])
    high.first(d0, SEAL_A)
    high.add(d0, d1, SEAL_B, 1)
    high_longer = Builder(user, 3_000_000_000, [d0, d1, d2])
    high_longer.first(d0, SEAL_A)
    high_longer.add(d0, d1, SEAL_B, 1)
    high_longer.add(d0, d2, SEAL_C, 1)
    high_started = Builder(user, 3_000_000_001, [d1])
    high_started.first(d1, SEAL_B)
    high_old = Builder(user, 2_999_999_999, [d0])
    high_old.first(d0, SEAL_A)

    other = Builder(other_user, 100, [d0])
    other.first(d0, SEAL_A)

    def case(name, known, server, result, missing=(), server_user=None):
        return {
            "name": name,
            "user": known.user.hex(),
            "server_user": (server.user if server_user is None else server_user).hex(),
            "known": known.bytes.hex(),
            "server": server.bytes.hex(),
            "result": result,
            "missing": [entry.hex() for entry in missing],
        }

    return [
        case("same", base, base, "Same"),
        case("longer", base, longer, "Longer"),
        case("shorter", longer, base, "Shorter", [third]),
        case("fork with equal length", base, fork, "Fork"),
        case("started over", base, started, "StartedOver"),
        case("old", base, old, "Old"),
        case("one-entry same", one, one, "Same"),
        case("one-entry longer", one, base, "Longer"),
        case("one-entry shorter", base, one, "Shorter", [base.entry(2)]),
        case("one-entry fork", one, one_fork, "Fork"),
        case("generations above 2^31, same", high, high, "Same"),
        case("generations above 2^31, longer", high, high_longer, "Longer"),
        case("generations above 2^31, started over", high, high_started, "StartedOver"),
        case("generations above 2^31, old", high, high_old, "Old"),
        case("different users", base, other, "DifferentUsers"),
    ]


def make():
    fixed_device = device_id(repeated(0x11))
    fixed_key = key_id(repeated(0x22))
    assert fixed_device.hex() == "c3a5bea344610f752a911c73bc9eb9e3"
    assert (
        fixed_key.hex()
        == "8c35105be125fe1f8f3acf86a9ea2df9b7a2e5e65be66dd45d1150ad863c9d8e"
    )

    sign_checks = [{"key": repeated(0x11).hex(), "result": "ok"}]
    top = bytearray(repeated(0x11))
    top[31] |= 0x80
    sign_checks.append({"key": bytes(top).hex(), "result": "ok"})
    sign_checks.append({"key": FIELD_PRIME_BYTES.hex(), "result": "range"})
    sign_checks.append({"key": (bytes([0xFF]) * 32).hex(), "result": "range"})
    for text in REFUSED_SIGN:
        sign_checks.append({"key": text, "result": "refused"})

    seal_checks = [{"key": SEAL_A.hex(), "result": "ok"}]
    seal_checks.append({"key": bytes(top).hex(), "result": "top bit"})
    seal_checks.append({"key": FIELD_PRIME_BYTES.hex(), "result": "range"})
    seal_checks.append({"key": (bytes([0xFF]) * 32).hex(), "result": "range"})
    for text in REFUSED_SEAL:
        seal_checks.append({"key": text, "result": "refused"})

    long_recipe_value = long_recipe()
    long_builder = build_from_in(long_recipe_value)
    BUILT_RECIPES["long"] = long_builder

    return {
        "device_id": {"sign_key": repeated(0x11).hex(), "device_id": fixed_device.hex()},
        "key_id": {"sending_key": repeated(0x22).hex(), "key_id": fixed_key.hex()},
        "sign_key_checks": sign_checks,
        "seal_key_checks": seal_checks,
        "recipes": {"long": long_recipe_value},
        "lists": good_lists(long_recipe_value, long_builder),
        "list_errors": error_cases(long_recipe_value),
        "compare": compare_cases(),
    }


########## Checking, writing and mutation testing ##########


def resolve_recipe(vectors, name):
    if name in BUILT_RECIPES:
        return BUILT_RECIPES[name]
    builder = build_from_in(vectors["recipes"][name])
    BUILT_RECIPES[name] = builder
    return builder


def list_user(case, vectors):
    if "in" in case:
        return unhex(case["in"]["user"])
    if "user" in case:
        return unhex(case["user"])
    return unhex(vectors["recipes"][case["recipe"]]["user"])


def list_bytes(case, vectors):
    if "recipe" in case:
        return resolve_recipe(vectors, case["recipe"]).bytes
    return unhex(case["bytes"])


def error_input(case, vectors):
    user = unhex(case["context"]["user"])
    data = unhex(case["bytes"])
    if "base_recipe" in case:
        builder = resolve_recipe(vectors, case["base_recipe"])
        limit = case.get("base_steps", len(builder.entries))
        data = b"".join(builder.entries[:limit]) + data
    return user, data


def validate(vectors):
    fixed = vectors["device_id"]
    assert device_id(unhex(fixed["sign_key"])).hex() == fixed["device_id"]
    fixed_key = vectors["key_id"]
    assert key_id(unhex(fixed_key["sending_key"])).hex() == fixed_key["key_id"]

    for check in vectors["sign_key_checks"]:
        got = check_sign_key(unhex(check["key"]))
        assert got == check["result"], (check["key"], got, check["result"])
    for check in vectors["seal_key_checks"]:
        got = check_seal_key(unhex(check["key"]))
        assert got == check["result"], (check["key"], got, check["result"])

    for case in vectors["lists"]:
        user = list_user(case, vectors)
        data = list_bytes(case, vectors)
        status, parsed = check_list(user, data)
        assert status == "good", (case["name"], status, parsed)
        assert parsed.identity.hex() == case["out"]["identity"], case["name"]
        assert parsed.head().hex() == case["out"]["head"], case["name"]
        if "number" in case["out"]:
            assert parsed.number() == case["out"]["number"], case["name"]
            assert len(data) == case["out"]["length"], case["name"]
            assert (
                hashlib.sha256(data).hexdigest() == case["out"]["sha256"]
            ), case["name"]

    for case in vectors["list_errors"]:
        user, data = error_input(case, vectors)
        status, detail = check_list(user, data)
        assert (status, detail) == (case["error"], case["step"]), (
            case["name"],
            status,
            detail,
            case["error"],
            case["step"],
        )

    for case in vectors["compare"]:
        known_user = unhex(case["user"])
        server_user = unhex(case["server_user"])
        known = read_list(known_user, unhex(case["known"]))
        server = read_list(server_user, unhex(case["server"]))
        result, missing = compare_lists(known, server)
        assert result == case["result"], (case["name"], result, case["result"])
        assert [entry.hex() for entry in missing] == case["missing"], case["name"]


def mutate(vectors):
    failures = []
    resolved_errors = [
        (case, *error_input(case, vectors)) for case in vectors["list_errors"]
    ]
    resolved_lists = [
        (case, list_user(case, vectors), list_bytes(case, vectors))
        for case in vectors["lists"]
    ]
    parsed_compare = [
        (
            case,
            read_list(unhex(case["user"]), unhex(case["known"])),
            read_list(unhex(case["server_user"]), unhex(case["server"])),
        )
        for case in vectors["compare"]
    ]

    for check in READER_CHECKS:
        disabled = {check}
        noticed = False
        for case, user, data in resolved_errors:
            try:
                status, detail = check_list(user, data, disabled)
            except Exception:
                noticed = True
                break
            if (status, detail) != (case["error"], case["step"]):
                noticed = True
                break
        if not noticed:
            for case, user, data in resolved_lists:
                try:
                    status, parsed = check_list(user, data, disabled)
                except Exception:
                    noticed = True
                    break
                if status != "good":
                    noticed = True
                    break
                if (
                    parsed.identity.hex() != case["out"]["identity"]
                    or parsed.head().hex() != case["out"]["head"]
                ):
                    noticed = True
                    break
        if not noticed:
            failures.append(check)

    for check in COMPARE_CHECKS:
        disabled = {check}
        noticed = False
        for case, known, server in parsed_compare:
            try:
                result, missing = compare_lists(known, server, disabled)
            except Exception:
                noticed = True
                break
            if result != case["result"] or [
                entry.hex() for entry in missing
            ] != case["missing"]:
                noticed = True
                break
        if not noticed:
            failures.append(check)

    if failures:
        sys.exit("checks that no case notices: " + ", ".join(failures))


def formats(mode):
    """The formats after the lists (2.3 on), in vectors/formats.py. Loaded by its path, so that
    this works under `python3 -I`."""
    file = pathlib.Path(__file__).with_name("vectors") / "formats.py"
    spec = importlib.util.spec_from_file_location("formats", file)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    failed = module.run(mode, types.SimpleNamespace(**globals()))
    if failed:
        sys.exit(failed)


def main():
    path = pathlib.Path(__file__).with_name("vectors.json")
    if sys.argv[1:] == ["--write"]:
        made = make()
        validate(made)
        path.write_text(json.dumps(made, sort_keys=True, separators=(",", ":")) + "\n")
        print("wrote vectors.json")
        formats("write")
    elif sys.argv[1:] == ["--mutate"]:
        made = make()
        validate(made)
        mutate(made)
        formats("mutate")
        print("every check is noticed by a case")
    elif sys.argv[1:] == []:
        made = make()
        validate(made)
        if json.loads(path.read_text()) != made:
            sys.exit("vectors.json differs from what this script makes")
        formats("check")
        print("all vectors agree")
    else:
        sys.exit("usage: vectors.py [--write | --mutate]")


if __name__ == "__main__":
    main()
