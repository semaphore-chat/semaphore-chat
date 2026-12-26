"""The vectors of sections 2.3 to 2.10, one JSON file each, made from the design with the Python
standard library. `vectors.py` loads this file and calls `run`.

A case is good, `{"name", "in", "bytes", "out"}`, or refused,
`{"name", "bytes", "context", "error", "step"}`. A file holds the device lists and headers its
cases name, so it can be read alone. `"bytes": {"head": hex, "zeros": n}` is `head` with n zero
bytes after it.
"""

import base64
import hashlib
import hmac
import json
import pathlib

HERE = pathlib.Path(__file__).resolve().parent
base = None  # vectors.py's own names: lists, Ed25519, hashes and key rules


########## X25519 (RFC 7748) ##########

P = 2**255 - 19


def x25519(secret, public):
    k = int.from_bytes(secret, "little")
    k &= (1 << 254) - 8
    k |= 1 << 254
    x1 = int.from_bytes(public, "little") & ((1 << 255) - 1)
    x2, z2, x3, z3, swap = 1, 0, x1, 1, 0
    for t in range(254, -1, -1):
        bit = (k >> t) & 1
        if swap ^ bit:
            x2, x3, z2, z3 = x3, x2, z3, z2
        swap = bit
        a = x2 + z2
        aa = a * a % P
        b = x2 - z2
        bb = b * b % P
        e = aa - bb
        da = (x3 - z3) * a % P
        cb = (x3 + z3) * b % P
        x3 = (da + cb) ** 2 % P
        z3 = x1 * (da - cb) ** 2 % P
        x2 = aa * bb % P
        z2 = e * (aa + 121665 * e) % P
    if swap:
        x2, z2 = x3, z3
    return (x2 * pow(z2, P - 2, P) % P).to_bytes(32, "little")


def x25519_public(secret):
    return x25519(secret, (9).to_bytes(32, "little"))


########## AES-GCM (FIPS 197, SP 800-38D) ##########


def _xtime(a):
    return ((a << 1) ^ (0x1B if a & 0x80 else 0)) & 0xFF


def _sbox():
    exp, log = [0] * 256, [0] * 256
    x = 1
    for i in range(255):
        exp[i], log[x] = x, i
        x ^= _xtime(x)
    box = []
    for v in range(256):
        inv = exp[(255 - log[v]) % 255] if v else 0
        out = 0x63
        for shift in range(5):
            out ^= ((inv << shift) | (inv >> (8 - shift))) & 0xFF
        box.append(out)
    return box


SBOX = _sbox()
T0 = [(_xtime(s) << 24) | (s << 16) | (s << 8) | (_xtime(s) ^ s) for s in SBOX]
T1 = [((t >> 8) | (t << 24)) & 0xFFFFFFFF for t in T0]
T2 = [((t >> 16) | (t << 16)) & 0xFFFFFFFF for t in T0]
T3 = [((t >> 24) | (t << 8)) & 0xFFFFFFFF for t in T0]


def _sub_word(w):
    return (
        (SBOX[w >> 24] << 24)
        | (SBOX[(w >> 16) & 255] << 16)
        | (SBOX[(w >> 8) & 255] << 8)
        | SBOX[w & 255]
    )


def aes_schedule(key):
    n = len(key) // 4
    rounds = n + 6
    words = [int.from_bytes(key[4 * i : 4 * i + 4], "big") for i in range(n)]
    rcon = 1
    for i in range(n, 4 * (rounds + 1)):
        temp = words[i - 1]
        if i % n == 0:
            temp = _sub_word(((temp << 8) | (temp >> 24)) & 0xFFFFFFFF) ^ (rcon << 24)
            rcon = _xtime(rcon)
        elif n > 6 and i % n == 4:
            temp = _sub_word(temp)
        words.append(words[i - n] ^ temp)
    return words


def aes_blocks(words, prefix, first, count):
    """The keystream of `count` counter blocks `prefix ‖ u32`, from `first`."""
    rounds = len(words) // 4 - 1
    w0, w1, w2 = (int.from_bytes(prefix[i : i + 4], "big") ^ words[i // 4] for i in (0, 4, 8))
    out = bytearray()
    for counter in range(first, first + count):
        s0, s1, s2, s3 = w0, w1, w2, counter ^ words[3]
        for r in range(4, 4 * rounds, 4):
            s0, s1, s2, s3 = (
                T0[s0 >> 24] ^ T1[(s1 >> 16) & 255] ^ T2[(s2 >> 8) & 255] ^ T3[s3 & 255] ^ words[r],
                T0[s1 >> 24] ^ T1[(s2 >> 16) & 255] ^ T2[(s3 >> 8) & 255] ^ T3[s0 & 255] ^ words[r + 1],
                T0[s2 >> 24] ^ T1[(s3 >> 16) & 255] ^ T2[(s0 >> 8) & 255] ^ T3[s1 & 255] ^ words[r + 2],
                T0[s3 >> 24] ^ T1[(s0 >> 16) & 255] ^ T2[(s1 >> 8) & 255] ^ T3[s2 & 255] ^ words[r + 3],
            )
        r = 4 * rounds
        for i, (a, b, c, d) in enumerate(
            ((s0, s1, s2, s3), (s1, s2, s3, s0), (s2, s3, s0, s1), (s3, s0, s1, s2))
        ):
            word = (
                (SBOX[a >> 24] << 24)
                | (SBOX[(b >> 16) & 255] << 16)
                | (SBOX[(c >> 8) & 255] << 8)
                | SBOX[d & 255]
            )
            out += (word ^ words[r + i]).to_bytes(4, "big")
    return bytes(out)


def ghash_table(h):
    powers = []
    v = h
    for _ in range(128):
        powers.append(v)
        v = (v >> 1) ^ (0xE1 << 120 if v & 1 else 0)
    table = []
    for i in range(16):
        row = [0] * 256
        for b in range(1, 256):
            low = b & -b
            row[b] = row[b ^ low] ^ powers[8 * i + 8 - low.bit_length()]
        table.append(row)
    return table


def ghash(table, data):
    y = 0
    for at in range(0, len(data), 16):
        x = (y ^ int.from_bytes(data[at : at + 16], "big")).to_bytes(16, "big")
        y = 0
        for row, byte in zip(table, x):
            y ^= row[byte]
    return y


_gcm_cache = {}


def _gcm(key, nonce, aad, data, opening):
    """(output, tag) over `data`; the tag is always over the ciphertext."""
    memo = (key, nonce, aad, hashlib.sha256(data).digest(), opening)
    if memo not in _gcm_cache:
        words = aes_schedule(key)
        stream = aes_blocks(words, nonce, 2, (len(data) + 15) // 16)[: len(data)]
        out = (int.from_bytes(data, "big") ^ int.from_bytes(stream, "big")).to_bytes(len(data), "big")
        ciphertext = data if opening else out
        h = int.from_bytes(aes_blocks(words, bytes(12), 0, 1), "big")
        pad = lambda b: b + bytes(-len(b) % 16)
        lengths = (8 * len(aad)).to_bytes(8, "big") + (8 * len(ciphertext)).to_bytes(8, "big")
        digest = ghash(ghash_table(h), pad(aad) + pad(ciphertext) + lengths)
        mask = int.from_bytes(aes_blocks(words, nonce, 1, 1), "big")
        _gcm_cache[memo] = (out, (digest ^ mask).to_bytes(16, "big"))
    return _gcm_cache[memo]


def gcm_seal(key, nonce, aad, plain):
    out, tag = _gcm(key, nonce, aad, plain, False)
    return out + tag


def gcm_open(key, nonce, aad, sealed):
    """The plain bytes, or None."""
    if len(sealed) < 16:
        return None
    out, tag = _gcm(key, nonce, aad, sealed[:-16], True)
    return out if hmac.compare_digest(tag, sealed[-16:]) else None


########## HKDF (RFC 5869) and HPKE (RFC 9180), base mode, one shot ##########


def extract(salt, ikm):
    return hmac.new(salt or bytes(32), ikm, hashlib.sha256).digest()


def expand(prk, info, length):
    out, block = b"", b""
    for i in range(1, (length + 31) // 32 + 1):
        block = hmac.new(prk, block + info + bytes([i]), hashlib.sha256).digest()
        out += block
    return out[:length]


KEM_ID = b"KEM" + (0x20).to_bytes(2, "big")


def labeled_extract(suite, salt, name, ikm):
    return extract(salt, b"HPKE-v1" + suite + name + ikm)


def labeled_expand(suite, prk, name, info, length):
    return expand(prk, length.to_bytes(2, "big") + b"HPKE-v1" + suite + name + info, length)


def derive_private(ikm):
    prk = labeled_extract(KEM_ID, b"", b"dkp_prk", ikm)
    return labeled_expand(KEM_ID, prk, b"sk", b"", 32)


def _shared_secret(dh, enc, public):
    prk = labeled_extract(KEM_ID, b"", b"eae_prk", dh)
    return labeled_expand(KEM_ID, prk, b"shared_secret", enc + public, 32)


def _schedule(shared, info, aead):
    suite = b"HPKE" + (0x20).to_bytes(2, "big") + (1).to_bytes(2, "big") + aead.to_bytes(2, "big")
    context = (
        b"\0"
        + labeled_extract(suite, b"", b"psk_id_hash", b"")
        + labeled_extract(suite, b"", b"info_hash", info)
    )
    secret = labeled_extract(suite, shared, b"secret", b"")
    size = 16 if aead == 1 else 32
    return (
        labeled_expand(suite, secret, b"key", context, size),
        labeled_expand(suite, secret, b"base_nonce", context, 12),
    )


def hpke_seal(ikm, public, info, aad, plain, aead=2):
    """`ikm` is the 32 random bytes the one-time key is derived from. Returns enc ‖ ciphertext."""
    secret = derive_private(ikm)
    enc = x25519_public(secret)
    shared = _shared_secret(x25519(secret, public), enc, public)
    key, nonce = _schedule(shared, info, aead)
    return enc + gcm_seal(key, nonce, aad, plain)


def hpke_open(secret, enc, info, aad, sealed, aead=2):
    dh = x25519(secret, enc)
    if dh == bytes(32):
        return None
    shared = _shared_secret(dh, enc, x25519_public(secret))
    key, nonce = _schedule(shared, info, aead)
    return gcm_open(key, nonce, aad, sealed)


def primitives_self_test():
    """Published examples: FIPS 197 C.3, RFC 7748 5.2, and RFC 9180 A.1 (the KEM and KDF of
    suite 1; the RFC prints no example with AES-256-GCM and X25519)."""
    words = aes_schedule(bytes(range(32)))
    block = bytes.fromhex("00112233445566778899aabbccddeeff")
    got = aes_blocks(words, block[:12], int.from_bytes(block[12:], "big"), 1)
    assert got.hex() == "8ea2b7ca516745bfeafc49904b496089"
    u = bytes.fromhex
    assert x25519(
        u("a546e36bf0527c9d3b16154b82465edd62144c0ac1fc5a18506a2244ba449ac4"),
        u("e6db6867583030db3594c1a424b15f7c726624ec26b3353b10a903a6d0ab1c4c"),
    ) == u("c3da55379de9c6908e94ea4df28d084f32eccf03491c71f754b4075577a28552")
    sealed = hpke_seal(u(RFC_A1["ikm_e"]), u(RFC_A1["public_r"]), u(RFC_A1["info"]), u(RFC_A1["aad"]), u(RFC_A1["plain"]), aead=1)
    assert sealed.hex() == RFC_A1["enc"] + RFC_A1["sealed"]


RFC_A1 = {
    "info": "4f6465206f6e2061204772656369616e2055726e",
    "ikm_e": "7268600d403fce431561aef583ee1613527cff655c1343f29812e66706df3234",
    "secret_r": "4612c550263fc8ad58375df3f557aac531d26850903e55a9f23f21d8534e8ac8",
    "public_r": "3948cfe0ad1ddb695d780e59077195da6c56506b027329794ab02bca80815c4d",
    "enc": "37fda3567bdbd628e88668c3c8d7e97d1d1253b6d4ea6d44c150f741f1bf4431",
    "aad": "436f756e742d30",
    "plain": "4265617574792069732074727574682c20747275746820626561757479",
    "sealed": "f938558b5d72f1a23810b4be2ab4f84331acc02fc97babc53a52ae8218a355a96d8770ac83d07bea87e13c512a",
}


########## Shared by the formats ##########


class Refused(Exception):
    def __init__(self, outcome, step):
        super().__init__(outcome, step)
        self.outcome = outcome
        self.step = step


class Reader:
    """`need` is one check; `--mutate` switches them off one at a time."""

    seen = set()

    def __init__(self, off):
        self.off = off

    def need(self, name, ok, step, outcome="damaged"):
        Reader.seen.add(name)
        if not ok and name not in self.off:
            raise Refused(outcome, step)

    def place(self, name, place, step):
        self.need(name + ".place_reserved", place not in (2, 3), step, "too new")
        self.need(name + ".place", place in (1, 2, 3), step)

    def signature(self, name, public, data, text, step):
        ok = base.verify_signature(public, data[-64:], base.label(text) + data[:-64], frozenset())
        self.need(name, ok, step)


def number(data, at, size=4):
    return int.from_bytes(data[at : at + size], "big")


def u16(n):
    return n.to_bytes(2, "big")


def u32(n):
    return n.to_bytes(4, "big")


def fill(byte, n=32):
    return bytes([byte]) * n


def flip(data, at):
    out = bytearray(data)
    out[at] ^= 1
    return bytes(out)


def put(data, at, value):
    return data[:at] + value + data[at + len(value) :]


def b64(data):
    return base64.urlsafe_b64encode(data).rstrip(b"=").decode()


def raw(value):
    if isinstance(value, str):
        return bytes.fromhex(value)
    return bytes.fromhex(value["head"]) + bytes(value["zeros"])


########## The people ##########

ANNA = fill(0xA1, 16)
BOB = fill(0xB2, 16)
CAROL = fill(0xC3, 16)
CHAT = fill(0xC4, 16)
ANNA_SECRETS = [fill(0x61 + i) for i in range(4)]
BOB_SECRET = fill(0x71)


class World:
    """Anna: a phone, a laptop added and later removed, a recovery key, and a tablet added after
    her head. Bob: one device. Anna also had a list of an earlier generation."""

    def __init__(self):
        seeds = [fill(0x11), fill(0x12), fill(0x13), fill(0x14), fill(0x21), fill(0x31)]
        self.seeds = seeds
        devices = [base.Device(seed, i) for i, seed in enumerate(seeds)]
        self.phone, self.laptop, self.recovery, self.tablet, self.bob, self.carol = devices
        anna = base.Builder(ANNA, 2000, devices)
        anna.first(self.phone, x25519_public(ANNA_SECRETS[0]))
        anna.add(self.phone, self.laptop, x25519_public(ANNA_SECRETS[1]), 1)
        anna.add(self.phone, self.recovery, x25519_public(ANNA_SECRETS[2]), 2)
        anna.remove(self.phone, self.laptop)
        self.anna_head = anna.head()
        anna.add(self.phone, self.tablet, x25519_public(ANNA_SECRETS[3]), 1)
        self.anna = anna
        old = base.Builder(ANNA, 1000, devices)
        old.first(self.laptop, x25519_public(fill(0x65)))
        self.anna_old = old
        bob = base.Builder(BOB, 3000, devices)
        bob.first(self.bob, x25519_public(BOB_SECRET))
        self.bob_list = bob

    def lists(self):
        return {
            name: {"user": builder.user.hex(), "bytes": builder.bytes.hex()}
            for name, builder in (("anna", self.anna), ("anna_old", self.anna_old), ("bob", self.bob_list))
        }


def parsed_lists(doc, names):
    out = []
    for name in names:
        one = doc["lists"][name]
        out.append(base.read_list(bytes.fromhex(one["user"]), bytes.fromhex(one["bytes"])))
    return out


def device_at(parsed, number_of_entries, device):
    """(sign key, role) of the device if it was active after that many entries."""
    found = None
    for entry in parsed.entries[:number_of_entries]:
        if base.device_id(entry[46:78]) == device:
            found = None if entry[3] == 3 else (entry[46:78], entry[4])
    return found


########## 2.3 Header ##########


def build_header(
    world,
    *,
    version=1,
    place=1,
    chat=CHAT,
    user=ANNA,
    device=None,
    signer=None,
    key=fill(0x22),
    key_id=None,
    record=(1, fill(0x33)),
    members=None,
    extension=b"",
):
    device = device or world.phone
    signer = signer or device
    if members is None:
        members = [(ANNA, world.anna_head), (BOB, world.bob_list.head())]
    data = bytes([version, place]) + chat + user + device.id
    data += base.key_id(key) if key_id is None else key_id
    data += u32(record[0]) + record[1] + u16(len(members))
    data += b"".join(who + head for who, head in members)
    data += u16(len(extension)) + extension
    return data + signer.sign(base.label(b"sending key") + data)


def key_ref(header):
    return base.h(base.label(b"header hash"), header)


def read_header(data, context, lists, off):
    r = Reader(off)
    r.need("header.empty", len(data) > 0, 1)
    r.need("header.version", data[0] == 1, 1, "too new")
    r.need("header.size_min", len(data) >= 186, 1)
    r.place("header", data[1], 1)
    count = number(data, 118, 2)
    at = 120 + 56 * count
    extension = number(data, at, 2)
    r.need("header.extension", extension <= 2048, 1)
    r.need("header.size", len(data) == at + 66 + extension, 1)
    members = [(data[m : m + 16], data[m + 16 : m + 56]) for m in range(120, at, 56)]
    r.need("header.sorted", all(a[0] < b[0] for a, b in zip(members, members[1:])), 1)
    r.need("header.record_zero", number(data, 82) >= 1, 1)
    r.need("header.key_ref", key_ref(data).hex() == context["key_ref"], 2)
    r.need("header.chat", data[2:18].hex() == context["chat"], 3)
    people = [bytes.fromhex(p) for p in context["people"]]
    me = bytes.fromhex(context["me"])
    ids = [m[0] for m in members]
    r.need("header.two_members", len(members) == 2, 3)
    r.need("header.people", all(i in people for i in ids), 3)
    r.need("header.reader_member", me in ids, 3)
    user = data[18:34]
    own = [head for who, head in members if who == user]
    r.need("header.writer_member", bool(own), 4)
    head = own[0]
    found = None
    for one in lists:
        if one.user == user and one.generation == number(head, 0) and one.hash_at(number(head, 4)) == head[8:]:
            found = one
            break
    r.need("header.head", found is not None, 5, "waiting")
    device = device_at(found, number(head, 4), data[34:50])
    r.need("header.device", device is not None, 6)
    r.need("header.app_role", device[1] == 1, 6)
    r.signature("header.signature", device[0], data, b"sending key", 7)
    return {
        "chat": data[2:18],
        "user": user,
        "device": data[34:50],
        "writer": device[0],
        "key_id": data[50:82],
        "key_ref": key_ref(data),
    }


def header_context(data, lists=("anna", "anna_old", "bob"), me=BOB, people=(ANNA, BOB), chat=CHAT, ref=None):
    return {
        "key_ref": (ref or key_ref(data)).hex(),
        "chat": chat.hex(),
        "people": [p.hex() for p in people],
        "me": me.hex(),
        "lists": list(lists),
    }


def judge_header(doc, case, off):
    context = case["context"]
    return read_header(raw(case["bytes"]), context, parsed_lists(doc, context["lists"]), off)


def make_header(world):
    good = []

    def ok(name, **fields):
        data = build_header(world, **fields)
        head_of = dict(fields.get("members") or [(ANNA, world.anna_head), (BOB, world.bob_list.head())])
        extension = fields.get("extension", b"")
        record = fields.get("record", (1, fill(0x33)))
        user = fields.get("user", ANNA)
        device = fields.get("device") or world.phone
        good.append(
            {
                "name": name,
                "in": {
                    "writer": device.seed.hex(),
                    "user": user.hex(),
                    "chat": CHAT.hex(),
                    "record": {"number": record[0], "hash": record[1].hex()},
                    "members": [{"user": who.hex(), "head": head.hex()} for who, head in head_of.items()],
                    "extension": extension.hex(),
                    "sending_key": fill(0x22).hex(),
                },
                "bytes": data.hex(),
                "context": header_context(data),
                "out": {"key_ref": key_ref(data).hex(), "key_id": base.key_id(fill(0x22)).hex()},
            }
        )
        return data

    plain = ok("anna's phone writes")
    ok("bob writes", user=BOB, device=world.bob)
    ok("with an extension, a later record", extension=b"later", record=(7, fill(0x44)))
    laptop_head = world.anna.hash_at(2)
    ok(
        "a device that was removed after the named head",
        device=world.laptop,
        members=[(ANNA, u32(2000) + u32(2) + laptop_head), (BOB, world.bob_list.head())],
    )
    ok("a head of an earlier generation", device=world.laptop, members=[(ANNA, world.anna_old.head()), (BOB, world.bob_list.head())])

    bad = []

    def no(name, data, step, error="damaged", **context):
        bad.append({"name": name, "bytes": data.hex(), "context": header_context(data, **context), "error": error, "step": step})

    b = lambda **fields: build_header(world, **fields)
    heads = [(ANNA, world.anna_head), (BOB, world.bob_list.head())]
    no("empty", b"", 1)
    no("version 2", b(version=2), 1, "too new")
    no("only a version byte", plain[:1], 1)
    no("cut short", plain[:100], 1)
    no("place 2", b(place=2), 1, "too new")
    no("place 3", b(place=3), 1, "too new")
    no("place 9", b(place=9), 1)
    no("more members counted than there are", put(plain, 118, u16(9)), 1)
    no("a byte too many", plain + b"\0", 1)
    no("extension over the limit", b(extension=bytes(2049)), 1)
    no("members out of order", b(members=heads[::-1]), 1)
    no("a member twice", b(members=[heads[0], heads[0]]), 1)
    no("record number zero", b(record=(0, fill(0x33))), 1)
    no("not the header asked for", plain, 2, ref=fill(0))
    no("another chat", plain, 3, chat=fill(0xCC, 16))
    no("one member", b(members=heads[:1]), 3, me=ANNA)
    no("three members", b(members=heads + [(CAROL, fill(9, 40))]), 3, people=(ANNA, BOB))
    no("a member who is not in the chat", b(members=[heads[0], (CAROL, fill(9, 40))]), 3, me=ANNA)
    no("the reader is not a member", plain, 3, me=CAROL)
    no("the writer is not a member", b(user=CAROL), 4)
    no("no list for the writer", plain, 5, "waiting", lists=("bob",))
    no("a head hash on no list", b(members=[(ANNA, put(world.anna_head, 8, fill(5))), heads[1]]), 5, "waiting")
    no("a head of another generation", b(members=[(ANNA, put(world.anna_head, 0, u32(1999))), heads[1]]), 5, "waiting")
    no("a head number past the list", b(members=[(ANNA, put(world.anna_head, 4, u32(9))), heads[1]]), 5, "waiting")
    no("a device removed before the head", b(device=world.laptop), 6)
    no("a device added after the head", b(device=world.tablet), 6)
    no("the recovery key writes", b(device=world.recovery), 6)
    no("signature changed", flip(plain, len(plain) - 40), 7)
    no("signed by another device", b(signer=world.tablet), 7)
    return {"lists": world.lists(), "good": good, "bad": bad}


########## 2.4 Sealed key ##########

SENDING = fill(0x22)


def seal(world, ikm, header, key, sign, secret):
    aad = key_ref(header) + base.device_id(sign)
    return b"\x01" + hpke_seal(ikm, x25519_public(secret), base.label(b"sealed key"), aad, key)


def read_seal(data, header, device, secret, off):
    r = Reader(off)
    r.need("seal.empty", len(data) > 0, 1)
    r.need("seal.suite", data[0] == 1, 1, "too new")
    r.need("seal.size", len(data) == 81, 1)
    enc = data[1:33]
    r.need("seal.enc", base.check_seal_key(enc) == "ok", 2)
    content = hpke_open(secret, enc, base.label(b"sealed key"), header["key_ref"] + device, data[33:])
    r.need("seal.open", content is not None, 3)
    r.need("seal.key_id", len(content) == 32 and base.key_id(content) == header["key_id"], 4)
    return content


def judge_seal(doc, case, off):
    context = case["context"]
    header = judge_header(doc, doc["headers"][context["header"]], frozenset())
    return read_seal(raw(case["bytes"]), header, bytes.fromhex(context["device"]), bytes.fromhex(context["secret"]), off)


def stored_headers(world, **headers):
    out = {}
    for name, fields in headers.items():
        data = build_header(world, **fields)
        out[name] = {"bytes": data.hex(), "context": header_context(data)}
    return out


def make_seal(world):
    headers = stored_headers(
        world,
        plain={},
        other_chat_record={"record": (2, fill(0x55))},
    )
    headers["other_chat"] = {"bytes": build_header(world, chat=fill(0xCC, 16)).hex()}
    headers["other_chat"]["context"] = header_context(raw(headers["other_chat"]["bytes"]), chat=fill(0xCC, 16))
    plain = raw(headers["plain"]["bytes"])
    good, bad = [], []
    for name, device, secret, ikm in (
        ("to bob's device", world.bob, BOB_SECRET, fill(0x81)),
        ("to anna's own phone", world.phone, ANNA_SECRETS[0], fill(0x82)),
        ("to the recovery key", world.recovery, ANNA_SECRETS[2], fill(0x83)),
    ):
        data = seal(world, ikm, plain, SENDING, device.public, secret)
        good.append(
            {
                "name": name,
                "in": {"header": "plain", "sending_key": SENDING.hex(), "sign": device.public.hex(), "secret": secret.hex(), "ikm": ikm.hex()},
                "bytes": data.hex(),
                "context": {"header": "plain", "device": device.id.hex(), "secret": secret.hex()},
                "out": {},
            }
        )
    first = raw(good[0]["bytes"])

    def no(name, data, step, error="damaged", header="plain", device=None, secret=BOB_SECRET):
        context = {"header": header, "device": (device or world.bob.id).hex(), "secret": secret.hex()}
        bad.append({"name": name, "bytes": data.hex(), "context": context, "error": error, "step": step})

    no("empty", b"", 1)
    no("suite 2", put(first, 0, b"\x02"), 1, "too new")
    no("cut short", first[:80], 1)
    no("a byte too many", first + b"\0", 1)
    no("one-time key of low order", put(first, 1, bytes(32)), 2)
    no("one-time key with its top bit set", put(first, 1, first[1:32] + bytes([first[32] | 0x80])), 2)
    no("moved to another header", first, 3, header="other_chat_record")
    no("moved to another chat", first, 3, header="other_chat")
    no("moved to another device", first, 3, device=world.phone.id)
    no("opened with another key", first, 3, secret=ANNA_SECRETS[0])
    no("ciphertext changed", flip(first, 50), 3)
    wrong = seal(world, fill(0x84), plain, fill(0x23), world.bob.public, BOB_SECRET)
    no("not the key the header names", wrong, 4)
    return {"lists": world.lists(), "headers": headers, "good": good, "bad": bad}


########## 2.5 Message and reactions ##########

MESSAGE_ID = bytes.fromhex("0f1e2d3c4b5a49788796a5b4c3d2e1f0")
NONCE = fill(0x9A, 12)
MAX_JSON = 48892


def pad(json_bytes, extra=0, filler=0):
    content = u32(len(json_bytes)) + json_bytes
    return content + bytes([filler]) * (-len(content) % 256) + bytes(extra)


def build_message(
    world,
    header,
    *,
    content,
    version=1,
    kind=1,
    place=1,
    chat=CHAT,
    user=ANNA,
    device=None,
    message=MESSAGE_ID,
    revision=0,
    ref=None,
    key=SENDING,
    signer=None,
):
    device = device or world.phone
    data = bytes([version, kind, place]) + chat + user + device.id + message + u32(revision)
    data += (ref or key_ref(header)) + NONCE
    data += gcm_seal(key, NONCE, base.label(b"message body") + data, content)
    return data + (signer or device).sign(base.label(b"message") + data)


def text_length(spans):
    total = 0
    for span in spans:
        text = span.get("text") or ""
        kind = span["type"]
        by_id = {"USER_MENTION": "userId", "COMMUNITY_MENTION": "communityId", "ALIAS_MENTION": "aliasId"}
        if kind in by_id:
            ident = span.get(by_id[kind])
            total += len(text) if text or not ident else 1 + len(ident)
        elif kind == "SPECIAL_MENTION":
            drawn = "@" + (span.get("specialKind") or "")
            units = lambda s: len(s.encode("utf-16-le"))
            total += len(text) if units(text) > units(drawn) else len(drawn)
        elif kind == "CHANNEL_MENTION":
            total += len("#unknown-channel")
        else:
            total += len(text)
    return total


SPAN_FIELDS = {"type": str, "text": str, "userId": str, "specialKind": str, "communityId": str, "channelId": str, "aliasId": str, "emojiId": str, "bold": bool, "italic": bool, "strikethrough": bool, "code": bool}


def is_id(value):
    if not isinstance(value, str) or len(value) != 36 or value != value.lower():
        return False
    try:
        return len(bytes.fromhex(value.replace("-", ""))) == 16 and [i for i, c in enumerate(value) if c == "-"] == [8, 13, 18, 23]
    except ValueError:
        return False


def is_key(value):
    if not isinstance(value, str) or len(value) != 43:
        return False
    try:
        return b64(base64.urlsafe_b64decode(value + "=")) == value
    except ValueError:
        return False


def is_number(value, limit):
    return type(value) is int and 0 <= value <= limit


def file_shape(file):
    if not isinstance(file, dict):
        return False
    thumb = file.get("thumb")
    if thumb is not None and not (isinstance(thumb, dict) and is_id(thumb.get("id")) and is_key(thumb.get("key")) and is_number(thumb.get("size"), 2**64 - 1)):
        return False
    return (
        is_id(file.get("id"))
        and is_key(file.get("key"))
        and isinstance(file.get("name"), str)
        and isinstance(file.get("mime"), str)
        and is_number(file.get("size"), 2**64 - 1)
        and all(file.get(k) is None or is_number(file[k], 2**32 - 1) for k in ("width", "height"))
    )


def body_shape(body):
    spans, files = body.get("spans"), body.get("files")
    files = [] if files is None else files
    return (
        isinstance(spans, list)
        and all(
            isinstance(s, dict)
            and isinstance(s.get("type"), str)
            and all(s.get(k) is None or type(s[k]) is t for k, t in SPAN_FIELDS.items())
            for s in spans
        )
        and (body.get("replyTo") is None or is_id(body["replyTo"]))
        and isinstance(files, list)
        and all(file_shape(f) for f in files)
    )


def check_body(r, body):
    r.need("body.shape", body_shape(body), 8)
    spans, files = body["spans"], body.get("files") or []
    r.need("body.spans", len(spans) <= 1000, 8)
    r.need("body.text", text_length(spans) <= 4000, 8)
    r.need("body.files", len(files) <= 10, 8)
    r.need("body.empty", bool(spans) or bool(files), 8)
    r.need("body.name", all(len(f["name"]) <= 255 for f in files), 8)
    r.need("body.size", all(f["size"] < 2**53 for f in files), 8)
    r.need("body.thumb_size", all(f["thumb"]["size"] < 2**53 for f in files if f.get("thumb")), 8)


def check_reactions(r, body):
    emoji = body.get("emoji")
    r.need("reactions.shape", isinstance(emoji, list) and all(isinstance(e, str) for e in emoji), 8)
    r.need("reactions.count", len(emoji) <= 20, 8)
    r.need("reactions.empty", all(emoji), 8)
    r.need("reactions.length", all(len(e) <= 64 for e in emoji), 8)
    r.need("reactions.repeat", len(set(emoji)) == len(emoji), 8)


def read_message(data, expected, header, key, off):
    r = Reader(off)
    r.need("message.empty", len(data) > 0, 1)
    r.need("message.version", data[0] == 1, 1, "too new")
    r.need("message.size_min", len(data) >= 451, 1)
    r.need("message.size_max", len(data) <= 49091, 1)
    r.need("message.size_blocks", (len(data) - 195) % 256 == 0, 1)
    kind = data[1]
    r.need("message.kind_known", kind in (1, 2), 1, "too new")
    r.need("message.kind_expected", kind == expected["kind"], 1)
    r.place("message", data[2], 1)
    r.need("message.chat", data[3:19].hex() == expected["chat"], 2)
    r.need("message.id", data[51:67].hex() == expected["message"], 2)
    r.need("message.revision", number(data, 67) == expected["revision"], 2)
    author = data[19:35]
    r.need("message.row_author", expected["row_author"] in (None, author.hex()), 2)
    r.need("message.shown_author", expected["shown_author"] in (None, author.hex()), 2)
    r.need("message.header_ref", header["key_ref"] == data[71:103], 3)
    r.need("message.header_chat", header["chat"] == data[3:19], 3)
    r.need("message.header_user", header["user"] == author, 3)
    r.need("message.header_device", header["device"] == data[35:51], 3)
    r.signature("message.signature", header["writer"], data, b"message", 4)
    r.need("message.key_id", base.key_id(key) == header["key_id"], 5)
    content = gcm_open(key, data[103:115], base.label(b"message body") + data[:115], data[115:-64])
    r.need("message.open", content is not None, 6)
    length = number(content, 0)
    r.need("message.padding_size", (4 + length + 255) // 256 * 256 == len(content), 6)
    r.need("message.padding_zero", not any(content[4 + length :]), 6)
    try:
        body = json.loads(content[4 : 4 + length].decode("utf-8"))
    except ValueError:
        body = None
    r.need("message.json", body is not None, 6)
    v = body.get("v") if isinstance(body, dict) else None
    r.need("message.v", type(v) is int and v == 1, 7, "too new")
    (check_body if kind == 1 else check_reactions)(r, body)
    return body


def judge_message(doc, case, off):
    context = case["context"]
    header = judge_header(doc, doc["headers"][context["header"]], frozenset())
    return read_message(raw(case["bytes"]), context["expected"], header, bytes.fromhex(context["key"]), off)


def compact(value):
    return json.dumps(value, ensure_ascii=False, separators=(",", ":"))


def span(text, kind="PLAINTEXT", **more):
    return {"type": kind, "text": text, **more}


def file_ref(**more):
    return {"id": "11111111-2222-4333-8444-555555555555", "key": b64(fill(0x66)), "name": "a.png", "mime": "image/png", "size": 3, **more}


def make_message(world):
    headers = stored_headers(world, plain={}, other={"record": (2, fill(0x55))}, bob={"user": BOB, "device": world.bob})
    plain = raw(headers["plain"]["bytes"])
    good, bad = [], []

    def expected(kind=1, **more):
        return {"kind": kind, "chat": CHAT.hex(), "message": MESSAGE_ID.hex(), "revision": 0, "row_author": ANNA.hex(), "shown_author": None, **more}

    def ok(name, template, kind=1, revision=0, repeat=0):
        text = template.replace("@PAD@", "a" * repeat)
        data = build_message(world, plain, content=pad(text.encode()), kind=kind, revision=revision)
        case = {
            "name": name,
            "in": {"header": "plain", "writer": world.phone.seed.hex(), "sending_key": SENDING.hex(), "message": MESSAGE_ID.hex(), "revision": revision, "nonce": NONCE.hex(), "kind": kind, "body": template, "repeat": repeat},
            "context": {"header": "plain", "expected": expected(kind, revision=revision), "key": SENDING.hex()},
            "out": {"json_length": len(text.encode())},
        }
        if repeat:
            case["sha256"] = hashlib.sha256(data).hexdigest()
        else:
            case["bytes"] = data.hex()
        good.append(case)
        return data

    first = ok("one line", compact({"v": 1, "spans": [span("Hello")]}))
    ok(
        "every field",
        compact(
            {
                "v": 1,
                "spans": [span("héllo 👍", bold=True, italic=False, strikethrough=True, code=False), {"type": "USER_MENTION", "text": "@bob", "userId": "u1"}, {"type": "SPECIAL_MENTION", "specialKind": "here"}, {"type": "CHANNEL_MENTION", "communityId": "c1", "channelId": "h1"}, {"type": "ALIAS_MENTION", "aliasId": "a1"}, {"type": "EMOJI", "text": ":x:", "emojiId": "e1"}, {"type": "SOMETHING_NEW", "text": "shown as text"}],
                "replyTo": "0f1e2d3c-4b5a-4978-8796-a5b4c3d2e1f1",
                "files": [file_ref(width=4, height=5, thumb={"id": "22222222-2222-4333-8444-555555555555", "key": b64(fill(0x67)), "size": 2})],
            }
        ),
        revision=3,
    )
    ok("files and no text", compact({"v": 1, "spans": [], "files": [file_ref()]}))
    ok("exactly 4,000 characters", compact({"v": 1, "spans": [span("é" * 4000)]}))
    frame = compact({"v": 1, "spans": [span("x")], "files": [file_ref(mime="@PAD@")]})
    ok("the longest JSON", frame, repeat=MAX_JSON - len(frame.encode()) + len("@PAD@"))
    ok("reactions", compact({"v": 1, "emoji": ["👍", "🎉"]}), kind=2)
    ok("no reactions", compact({"v": 1, "emoji": []}), kind=2)

    def reads(name, value, **out):
        """A body another writer could send: read, and not written this way by this one."""
        data = build_message(world, plain, content=pad(compact(value).encode()))
        context = {"header": "plain", "expected": expected(), "key": SENDING.hex()}
        good.append({"name": name, "bytes": data.hex(), "context": context, "out": out})

    reads("nulls and fields from the future", {"v": 1, "later": [1], "spans": [{"type": "PLAINTEXT", "text": "x", "userId": None, "bold": None, "later": 2}], "replyTo": None, "files": None})
    reads("a name with a path and control characters", {"v": 1, "spans": [], "files": [file_ref(name="..\\up/dir\\a\u0007b\n.png"), file_ref(name="a/..")]}, names=["ab.png", ""])

    def no(name, step, data=None, error="damaged", header="plain", key=SENDING, expect=None, **fields):
        if data is None:
            fields.setdefault("content", pad(compact({"v": 1, "spans": [span("x")]}).encode()))
            data = build_message(world, plain, **fields)
        context = {"header": header, "expected": expect or expected(), "key": key.hex()}
        bad.append({"name": name, "bytes": data.hex(), "context": context, "error": error, "step": step})

    def body(name, step, value, kind=1, error="damaged"):
        text = value if isinstance(value, bytes) else compact(value).encode()
        no(name, step, error=error, content=pad(text), kind=kind, expect=expected(kind))

    no("empty", 1, b"")
    no("version 2", 1, error="too new", version=2)
    no("shorter than the shortest", 1, first[:195])
    bad.append({"name": "longer than the longest", "bytes": {"head": first[:115].hex(), "zeros": 195 + 49152 - 115}, "context": {"header": "plain", "expected": expected(), "key": SENDING.hex()}, "error": "damaged", "step": 1})
    no("not a multiple of 256", 1, first + b"\0")
    no("kind 3", 1, error="too new", kind=3)
    no("reactions where a message is expected", 1, kind=2)
    no("place 2", 1, error="too new", place=2)
    no("place 9", 1, place=9)
    no("another chat", 2, first, expect=expected(chat=fill(0xCC, 16).hex()))
    no("another row", 2, first, expect=expected(message=fill(1, 16).hex()))
    no("another revision", 2, first, expect=expected(revision=1))
    no("another row author", 2, first, expect=expected(row_author=BOB.hex()))
    no("an id shown under another author", 2, first, expect=expected(row_author=None, shown_author=BOB.hex()))
    no("another header given", 3, first, header="other")
    no("says another chat than its header", 3, chat=fill(0xCC, 16), expect=expected(chat=fill(0xCC, 16).hex()))
    no("says another author than its header", 3, user=BOB, expect=expected(row_author=BOB.hex()))
    no("says another device than its header", 3, device=world.tablet, signer=world.phone)
    no("signature changed", 4, flip(first, len(first) - 40))
    no("signed by another device", 4, signer=world.tablet)
    no("another sending key", 5, first, key=fill(0x23))
    no("sealed with another key", 6, key=SENDING, content=None, data=build_message(world, plain, content=pad(compact({"v": 1, "spans": [span("x")]}).encode()), key=fill(0x23)))
    text = compact({"v": 1, "spans": [span("x")]}).encode()
    no("length past the end", 6, content=put(pad(text), 0, u32(300)))
    no("a whole block of padding too many", 6, content=pad(text, extra=256))
    no("padding that is not zero", 6, content=pad(text, filler=1))
    body("not JSON", 6, b"{")
    body("not UTF-8", 6, b'{"v":1,"spans":[{"type":"PLAINTEXT","text":"\xff"}]}')
    body("v 2", 7, {"v": 2, "spans": "something else"}, error="too new")
    body("no v", 7, {"spans": [span("x")]}, error="too new")
    body("v as text", 7, {"v": "1", "spans": [span("x")]}, error="too new")
    body("no spans", 8, {"v": 1})
    body("a span that is a list", 8, {"v": 1, "spans": [["PLAINTEXT"]]})
    body("a span without a type", 8, {"v": 1, "spans": [{"text": "x"}]})
    body("bold as a number", 8, {"v": 1, "spans": [span("x", bold=1)]})
    body("reply to something that is not an id", 8, {"v": 1, "spans": [span("x")], "replyTo": "0F1E2D3C-4B5A-4978-8796-A5B4C3D2E1F1"})
    body("a padded file key", 8, {"v": 1, "spans": [], "files": [file_ref(key=b64(fill(0x66)) + "=")]})
    body("a file key with bits left over", 8, {"v": 1, "spans": [], "files": [file_ref(key="A" * 42 + "B")]})
    body("1,001 spans", 8, {"v": 1, "spans": [{"type": "PLAINTEXT"}] * 1001})
    body("4,001 characters", 8, {"v": 1, "spans": [span("é" * 4001)]})
    body("channel mentions over 4,000", 8, {"v": 1, "spans": [{"type": "CHANNEL_MENTION"}] * 251})
    body("11 files", 8, {"v": 1, "spans": [], "files": [file_ref()] * 11})
    body("nothing at all", 8, {"v": 1, "spans": []})
    body("a name of 256 characters", 8, {"v": 1, "spans": [], "files": [file_ref(name="n" * 256)]})
    body("a size no reader holds exactly", 8, {"v": 1, "spans": [], "files": [file_ref(size=2**53)]})
    body("a thumbnail size no reader holds exactly", 8, {"v": 1, "spans": [], "files": [file_ref(thumb={"id": file_ref()["id"], "key": b64(fill(1)), "size": 2**53})]})
    body("reactions that are not text", 8, {"v": 1, "emoji": [1]}, kind=2)
    body("21 reactions", 8, {"v": 1, "emoji": [chr(0x4E00 + i) for i in range(21)]}, kind=2)
    body("an empty reaction", 8, {"v": 1, "emoji": [""]}, kind=2)
    body("a reaction of 65 characters", 8, {"v": 1, "emoji": ["e" * 65]}, kind=2)
    body("a reaction twice", 8, {"v": 1, "emoji": ["👍", "👍"]}, kind=2)
    return {"lists": world.lists(), "headers": headers, "good": good, "bad": bad}


########## Making, checking and mutating ##########

FORMATS = {
    "header": (make_header, judge_header),
    "seal": (make_seal, judge_seal),
    "message": (make_message, judge_message),
}


def outcome(judge, doc, case, off=frozenset()):
    try:
        judge(doc, case, off)
    except Refused as refused:
        return (refused.outcome, refused.step)
    return ("good", 0)


def expected_outcome(case):
    return (case.get("error", "good"), case.get("step", 0))


def validate(name, doc, judge):
    for case in doc["good"]:
        if "bytes" not in case:
            continue
        assert outcome(judge, doc, case) == ("good", 0), (name, case["name"], outcome(judge, doc, case))
    for case in doc["bad"]:
        got = outcome(judge, doc, case)
        assert got == expected_outcome(case), (name, case["name"], got, expected_outcome(case))


def mutate(name, doc, judge, checks):
    own = ("body.", "reactions.") if name == "message" else ()
    checks = [c for c in checks if c.startswith((name + ".",) + own)]
    missed = []
    cases = [c for c in doc["bad"] + doc["good"] if "bytes" in c]
    for check in sorted(checks):
        off = frozenset([check])
        for case in cases:
            try:
                if outcome(judge, doc, case, off) != expected_outcome(case):
                    break
            except Exception:  # without the check, the reader falls over
                break
        else:
            missed.append(check)
    return missed


def run(mode, names):
    """`mode` is "check", "write" or "mutate"; returns what failed, or None."""
    global base
    base = names
    primitives_self_test()
    world = World()
    failed = []
    for name, (make, judge) in FORMATS.items():
        Reader.seen = set()
        doc = make(world)
        validate(name, doc, judge)
        path = HERE / (name + ".json")
        if mode == "write":
            text = json.dumps(doc, ensure_ascii=False, separators=(",", ":")) + "\n"
            path.write_text(text, encoding="utf-8")
            print(f"wrote vectors/{name}.json ({len(text.encode()) // 1024} KB)")
        elif json.loads(path.read_text(encoding="utf-8")) != doc:
            failed.append(f"vectors/{name}.json differs from what this script makes")
        elif mode == "mutate":
            failed += [f"no case notices the check {check}" for check in mutate(name, doc, judge, Reader.seen)]
    return "\n".join(failed) or None
