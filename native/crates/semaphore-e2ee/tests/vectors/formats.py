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


_streams = {}
_digests = {}


def _gcm(key, nonce, aad, data, opening):
    """(output, tag) over `data`; the tag is always over the ciphertext."""
    words = aes_schedule(key)
    at = (key, nonce, len(data))
    if at not in _streams:
        _streams[at] = aes_blocks(words, nonce, 2, (len(data) + 15) // 16)[: len(data)]
    out = (int.from_bytes(data, "big") ^ int.from_bytes(_streams[at], "big")).to_bytes(len(data), "big")
    ciphertext = data if opening else out
    memo = (key, nonce, aad, hashlib.sha256(ciphertext).digest())
    if memo not in _digests:
        h = int.from_bytes(aes_blocks(words, bytes(12), 0, 1), "big")
        pad = lambda b: b + bytes(-len(b) % 16)
        lengths = (8 * len(aad)).to_bytes(8, "big") + (8 * len(ciphertext)).to_bytes(8, "big")
        digest = ghash(ghash_table(h), pad(aad) + pad(ciphertext) + lengths)
        mask = int.from_bytes(aes_blocks(words, nonce, 1, 1), "big")
        _digests[memo] = (digest ^ mask).to_bytes(16, "big")
    return out, _digests[memo]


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


########## JSON bodies of messages and notes ##########

MAX_DEPTH = 32
MAX_WHOLE = 2**53 - 1


def depth(text):
    """How many arrays and objects stand one inside another, the outermost included."""
    level = most = 0
    inside = escaped = False
    for c in text:
        if inside:
            if escaped:
                escaped = False
            elif c == "\\":
                escaped = True
            elif c == '"':
                inside = False
        elif c == '"':
            inside = True
        elif c in "[{":
            level += 1
            most = max(most, level)
        elif c in "]}":
            level -= 1
    return most


def parse_body(r, name, data, step):
    """The body as an object. The rules hold for every value in the text, also one that a later
    field of the same name replaces."""
    try:
        text = data.decode("utf-8")
    except UnicodeDecodeError:
        text = None
    r.need(name + ".json", text is not None, step)
    marked = text.startswith("\ufeff")
    r.need("json.bom", not marked, step)
    text = text[1:] if marked else text
    r.need("json.depth", depth(text) <= MAX_DEPTH, step)
    seen = {"surrogate": False, "infinite": False}

    def see(value):
        if isinstance(value, str):
            seen["surrogate"] |= any("\ud800" <= c <= "\udfff" for c in value)
        elif isinstance(value, list):
            for one in value:
                see(one)

    def pairs(found):
        for key, value in found:
            see(key)
            see(value)
        return dict(found)

    def real(written):
        value = float(written)
        seen["infinite"] |= value in (float("inf"), float("-inf"))
        Reader.seen.add("json.by_value")
        if "json.by_value" not in r.off and value.is_integer() and abs(value) <= MAX_WHOLE:
            return int(value)
        return value

    def whole(written):
        seen["infinite"] |= float(written) in (float("inf"), float("-inf"))
        return int(written)

    def constant(written):
        seen["infinite"] = True
        return float(written)

    broken = object()
    try:
        body = json.loads(text, object_pairs_hook=pairs, parse_float=real, parse_int=whole, parse_constant=constant)
    except ValueError:
        body = broken
    r.need(name + ".json", body is not broken, step)
    see(body)
    r.need("json.surrogate", not seen["surrogate"], step)
    r.need("json.finite", not seen["infinite"], step)
    r.need("json.object", isinstance(body, dict), step)
    return body


def clean_name(name):
    last = name.replace("\\", "/").rsplit("/", 1)[-1]
    clean = "".join(c for c in last if not (c < " " or "\x7f" <= c <= "\x9f"))
    return "" if clean in (".", "..") else clean


def known(value, fields):
    """Only the fields a reader knows; `null` counts as absent."""
    return {k: value[k] for k in fields if value.get(k) is not None}


def message_content(kind, body):
    """What a reader gets out of a good body."""
    if kind == 2:
        return {"emoji": body["emoji"]}
    out = {"spans": [known(s, SPAN_FIELDS) for s in body["spans"]], **known(body, ("replyTo",))}
    files = []
    for one in body.get("files") or []:
        file = known(one, ("id", "key", "hash", "name", "mime", "size", "width", "height", "thumb"))
        file["name"] = clean_name(file["name"])
        if "thumb" in file:
            file["thumb"] = known(file["thumb"], ("id", "key", "hash", "size"))
        files.append(file)
    if files:
        out["files"] = files
    return out


def note_content(body):
    return {
        "chats": [known(c, ("chat", "place", "number", "hash")) for c in body["chats"]],
        "people": [
            {"user": p["user"], "lists": [known(x, ("generation", "number", "hash")) for x in p["lists"]]}
            for p in body["people"]
        ],
        "left_out": body["left_out"],
    }


def nested(levels):
    """An unknown field that makes the body this deep."""
    return ',"later":' + "[" * (levels - 1) + "]" * (levels - 1)


# Each row: name, what is put in front of the body's own fields, what is put behind them, and
# the outcome ("good", "damaged" or "too new"). `v` comes from `front` when it names one.
JSON_RULES = [
    ("v written as 1.0", '"v":1.0', "", "good"),
    ("v written as 1e0", '"v":1e0', "", "good"),
    ("v with more digits than a number holds", '"v":0.99999999999999999', "", "good"),
    ("v written as 2.0", '"v":2.0', "", "too new"),
    ("v of one and a half", '"v":1.5', "", "too new"),
    ("v given twice, the last one good", '"v":2', ',"v":1', "good"),
    ("v given twice, the last one too new", '"v":1', ',"v":2', "too new"),
    ("a lone surrogate in an unknown field", '"v":1', ',"later":"\\ud800"', "damaged"),
    ("a lone low surrogate", '"v":1', ',"later":["\\udc00"]', "damaged"),
    ("a lone surrogate in a field name", '"v":1', ',"\\ud800":1', "damaged"),
    ("a lone surrogate in a field given again", '"v":1', ',"later":"\\ud800","later":1', "damaged"),
    ("a pair of surrogates", '"v":1', ',"later":"\\ud83d\\udc4d"', "good"),
    ("a number that is not finite", '"v":1', ',"later":1e999', "damaged"),
    ("a number of 400 digits", '"v":1', ',"later":1' + "0" * 400, "damaged"),
    ("NaN", '"v":1', ',"later":NaN', "damaged"),
    ("a large finite number", '"v":1', ',"later":[1e300,9007199254740993,-1.5]', "good"),
    ("32 deep", '"v":1', nested(32), "good"),
    ("33 deep", '"v":1', nested(33), "damaged"),
    ("200 deep", '"v":1', nested(200), "damaged"),
    ("brackets in a string", '"v":1', ',"later":"\\"' + "[{" * 40 + '"', "good"),
]
# Whole bodies that are not an object or start wrong.
JSON_BODIES = [
    ("null as the body", b"null"),
    ("a list as the body", b"[1]"),
    ("a string as the body", b'"v"'),
    ("a number as the body", b"1"),
]
BOM = b"\xef\xbb\xbf"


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
                "in": {"header": "plain", "sending_key": SENDING.hex(), "list": "bob" if device is world.bob else "anna", "device": device.id.hex(), "sign": device.public.hex(), "secret": secret.hex(), "ikm": ikm.hex()},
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
    if thumb is not None and not (isinstance(thumb, dict) and is_id(thumb.get("id")) and is_key(thumb.get("key")) and is_hash(thumb.get("hash")) and is_number(thumb.get("size"), 2**64 - 1)):
        return False
    return (
        is_id(file.get("id"))
        and is_key(file.get("key"))
        and is_hash(file.get("hash"))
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
    body = parse_body(r, "message", content[4 : 4 + length], 6)
    v = body.get("v")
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
    return {"id": "11111111-2222-4333-8444-555555555555", "key": b64(fill(0x66)), "hash": b64(fill(0x68)), "name": "a.png", "mime": "image/png", "size": 3, **more}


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
        if not repeat:
            case["out"]["content"] = message_content(kind, json.loads(text))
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
                "files": [file_ref(width=4, height=5, thumb={"id": "22222222-2222-4333-8444-555555555555", "key": b64(fill(0x67)), "hash": b64(fill(0x69)), "size": 2})],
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

    ok("exactly 4,000 emoji", compact({"v": 1, "spans": [span("\U0001f44d" * 4000)]}))
    ok("a name of 255 emoji", compact({"v": 1, "spans": [], "files": [file_ref(name="\U0001f44d" * 255)]}))
    ok("a reaction of 64 emoji", compact({"v": 1, "emoji": ["\U0001f44d" * 64]}), kind=2)

    def reads(name, value, content):
        """A body another writer could send: read, and not written this way by this one."""
        text = value if isinstance(value, bytes) else compact(value).encode()
        data = build_message(world, plain, content=pad(text))
        context = {"header": "plain", "expected": expected(), "key": SENDING.hex()}
        good.append({"name": name, "bytes": data.hex(), "context": context, "out": {"content": content}})

    x = {"spans": [{"type": "PLAINTEXT", "text": "x"}]}
    reads("nulls and fields from the future", {"v": 1, "later": [1], "spans": [{"type": "PLAINTEXT", "text": "x", "userId": None, "bold": None, "later": 2}], "replyTo": None, "files": None}, x)
    reads(
        "a name with a path and control characters",
        {"v": 1, "spans": [], "files": [file_ref(name="..\\up/dir\\a\u0007b\n.png"), file_ref(name="a/..")]},
        {"spans": [], "files": [file_ref(name="ab.png"), file_ref(name="")]},
    )
    spans = '"spans":[{"type":"PLAINTEXT","text":"x"}]'
    for name, front, back, result in JSON_RULES:
        text = ("{" + front + "," + spans + back + "}").encode()
        if result == "good":
            reads(name, text, x)
    for name, size in (("a size written as 5.0", "5.0"), ("a size of -0", "-0"), ("the largest size, written with a fraction", "9007199254740991.0")):
        written = compact({"v": 1, "spans": [], "files": [file_ref(size=12345)]}).replace("12345", size).encode()
        reads(name, written, {"spans": [], "files": [file_ref(size=int(float(size)))]})
    reads("a field given twice, the last one counts", b'{"v":1,"spans":[{"type":"PLAINTEXT","text":"first"}],"spans":[{"type":"PLAINTEXT","text":"x"}]}', x)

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
    body("a span that is a list of every field", 8, {"v": 1, "spans": [["PLAINTEXT", "x"] + [None] * 10]})
    body("a file that is a list", 8, {"v": 1, "spans": [], "files": [[file_ref()["id"], b64(fill(1)), "n", "m", 1, None, None, None]]})
    body("a thumbnail that is a list", 8, {"v": 1, "spans": [], "files": [file_ref(thumb=[file_ref()["id"], b64(fill(1)), 1])]})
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
    body("a thumbnail size no reader holds exactly", 8, {"v": 1, "spans": [], "files": [file_ref(thumb={"id": file_ref()["id"], "key": b64(fill(1)), "hash": b64(fill(2)), "size": 2**53})]})
    spans = '"spans":[{"type":"PLAINTEXT","text":"x"}]'
    for name, front, back, result in JSON_RULES:
        if result != "good":
            text = ("{" + front + "," + spans + back + "}").encode()
            body(name, 7 if result == "too new" else 6, text, error=result)
    for name, text in JSON_BODIES:
        body(name, 6, text)
    body("a byte order mark first", 6, BOM + compact({"v": 1, "spans": [span("x")]}).encode())
    body("a size with a fraction", 8, {"v": 1, "spans": [], "files": [file_ref(size=5.5)]})
    body("a file without a hash", 8, {"v": 1, "spans": [], "files": [{k: v for k, v in file_ref().items() if k != "hash"}]})
    body("a thumbnail without a hash", 8, {"v": 1, "spans": [], "files": [file_ref(thumb={"id": file_ref()["id"], "key": b64(fill(1)), "size": 1})]})
    body("a hash of 31 bytes", 8, {"v": 1, "spans": [], "files": [file_ref(hash=b64(bytes(31)))]})
    body("reactions that are not text", 8, {"v": 1, "emoji": [1]}, kind=2)
    body("21 reactions", 8, {"v": 1, "emoji": [chr(0x4E00 + i) for i in range(21)]}, kind=2)
    body("an empty reaction", 8, {"v": 1, "emoji": [""]}, kind=2)
    body("a reaction of 65 characters", 8, {"v": 1, "emoji": ["e" * 65]}, kind=2)
    body("a reaction twice", 8, {"v": 1, "emoji": ["👍", "👍"]}, kind=2)
    return {"lists": world.lists(), "headers": headers, "good": good, "bad": bad}


########## 2.6 File ##########

CHUNK = 1 << 20
FILE_KEY = fill(0x66)
SALT = fill(0x5A, 16)
PATTERN = bytes(range(251))


def content_of(size):
    """The content of a file case: the bytes 0 to 250 over and over."""
    return (PATTERN * (size // 251 + 1))[:size]


def chunk_count(size):
    return max(1, (size + CHUNK - 1) // CHUNK)


def seal_file(key, salt, content):
    chunk_key = expand(extract(salt, key), base.label(b"file"), 32)
    count = chunk_count(len(content))
    out = salt
    for i in range(count):
        nonce = bytes(7) + u32(i) + bytes([i == count - 1])
        out += gcm_seal(chunk_key, nonce, b"", content[i * CHUNK : (i + 1) * CHUNK])
    return out


def read_file(key, size, digest, stored, off):
    r = Reader(off)
    r.need("file.size", len(stored) == 16 + size + 16 * chunk_count(size), 1)
    chunk_key = expand(extract(stored[:16], key), base.label(b"file"), 32)
    count = chunk_count(size)
    out = b""
    for i in range(count):
        sealed = stored[16 + i * (CHUNK + 16) : 16 + (i + 1) * (CHUNK + 16)]
        nonce = bytes(7) + u32(i) + bytes([i == count - 1])
        plain = gcm_open(chunk_key, nonce, b"", sealed)
        r.need("file.open", plain is not None, 2)
        out += plain or b""
    r.need("file.hash", hashlib.sha256(stored).digest() == digest, 4)
    return out


def changed(stored, ops):
    """A refused file is a good one changed: `["cut", n]` keeps n bytes, `["zeros", n]` adds them,
    `["flip", at]`, `["swap"]` exchanges the first two chunks."""
    for op in ops:
        if op[0] == "cut":
            stored = stored[: op[1]]
        elif op[0] == "zeros":
            stored = stored + bytes(op[1])
        elif op[0] == "flip":
            stored = flip(stored, op[1])
        else:
            one, two = stored[16 : 32 + CHUNK], stored[32 + CHUNK : 48 + 2 * CHUNK]
            stored = stored[:16] + two + one + stored[48 + 2 * CHUNK :]
    return stored


_files = {}


def stored_file(size):
    if size not in _files:
        _files[size] = seal_file(FILE_KEY, SALT, content_of(size))
    return _files[size]


def judge_file(doc, case, off):
    context = case["context"]
    stored = raw(case["bytes"]) if "bytes" in case and "error" in case else changed(stored_file(context["of"]), context["ops"])
    return read_file(bytes.fromhex(context["key"]), context["size"], bytes.fromhex(context["hash"]), stored, off)


def make_file(world):
    good, bad = [], []
    for size in (0, 1, CHUNK - 1, CHUNK, CHUNK + 1, 2 * CHUNK + 1):
        stored = stored_file(size)
        case = {
            "name": f"{size} bytes",
            "in": {"key": FILE_KEY.hex(), "salt": SALT.hex(), "size": size},
            "out": {"stored": len(stored), "sha256": hashlib.sha256(stored).hexdigest()},
            "context": {"of": size, "ops": [], "key": FILE_KEY.hex(), "size": size, "hash": hashlib.sha256(stored).hexdigest()},
        }
        if size <= 1:
            case["bytes"] = stored.hex()
        good.append(case)
    good[1]["bytes"] = stored_file(1).hex()

    def no(name, of, step, ops=(), size=None, key=FILE_KEY, digest=None, stored=None):
        digest = digest or hashlib.sha256(stored_file(of)).digest()
        context = {"of": of, "ops": [list(op) for op in ops], "key": key.hex(), "size": of if size is None else size, "hash": digest.hex()}
        case = {"name": name, "context": context, "error": "damaged", "step": step}
        if stored is not None:
            case["bytes"] = stored.hex()
        bad.append(case)

    no("shorter than a salt", 1, 1, [["cut", 10]])
    no("a byte missing", 1, 1, [["cut", 32]])
    no("a byte too many", 1, 1, [["zeros", 1]])
    no("the last chunk cut off", CHUNK + 1, 1, [["cut", 32 + CHUNK]])
    no("another size named", 1, 1, size=2)
    no("salt changed", 1, 2, [["flip", 0]])
    no("tag changed", 1, 2, [["flip", 32]])
    no("another key", 1, 2, key=fill(0x67))
    no("chunks swapped", 2 * CHUNK + 1, 2, [["swap"]])
    no("cut after the first chunk, and said to be that long", CHUNK + 1, 2, [["cut", 32 + CHUNK]], size=CHUNK)
    no("a last chunk read as one with more after it", CHUNK, 2, [["zeros", 17]], size=CHUNK + 1)
    no("right key and size, other content", 1, 4, stored=seal_file(FILE_KEY, SALT, b"\x07"))
    no("another hash named", 2 * CHUNK + 1, 4, digest=fill(0))
    return {"good": good, "bad": bad}


########## 2.7 Record ##########


def build_record(
    world,
    *,
    version=1,
    kind=1,
    place=1,
    chat=CHAT,
    number_=1,
    previous=bytes(32),
    user=ANNA,
    device=None,
    signer=None,
    members=(ANNA, BOB),
    extension=b"",
):
    device = device or world.phone
    data = bytes([version, kind, place]) + chat + u32(number_) + previous + user + device.id
    data += u16(len(members)) + b"".join(members) + u16(len(extension)) + extension
    return data + (signer or device).sign(base.label(b"chat change") + data)


def record_hash(data):
    return base.h(base.label(b"record hash"), data)


def read_record(data, context, lists, previous, off):
    """`previous` is the record before, already read, or None."""
    r = Reader(off)
    r.need("record.empty", len(data) > 0, 1)
    r.need("record.version", data[0] == 1, 1, "too new")
    r.need("record.size_min", len(data) >= 155, 1)
    r.place("record", data[2], 1)
    count = number(data, 87, 2)
    at = 89 + 16 * count
    extension = number(data, at, 2)
    r.need("record.extension", extension <= 2048, 1)
    r.need("record.size", len(data) == at + 66 + extension, 1)
    members = [data[m : m + 16] for m in range(89, at, 16)]
    r.need("record.sorted", all(a < b for a, b in zip(members, members[1:])), 1)
    r.need("record.chat", data[3:19].hex() == context["chat"], 2)
    r.need("record.number", number(data, 19) == (previous["number"] + 1 if previous else 1), 2)
    r.need("record.previous", data[23:55] == (previous["hash"] if previous else bytes(32)), 2)
    people = [bytes.fromhex(p) for p in context["people"]]
    user = data[55:71]
    r.need("record.signer", user in people, 3)
    kind = data[1]
    if kind == 1:
        r.need("record.on_members", members == sorted(people), 3)
    if kind == 2:
        r.need("record.off_members", not members, 3)
    found = None
    known_device = False
    for one in lists:
        for entry in one.entries:
            if one.user == user and base.device_id(entry[46:78]) == data[71:87]:
                known_device = True
                if entry[4] == 1:
                    found = entry[46:78]
    # A device the lists name in another role: nothing to wait for.
    r.need("record.app_role", found is not None or not known_device, 4)
    if found is None and known_device:  # only with that check off
        found = next(e[46:78] for one in lists for e in one.entries if base.device_id(e[46:78]) == data[71:87])
    r.need("record.device", found is not None, 4, "waiting")
    r.signature("record.signature", found, data, b"chat change", 5)
    return {"kind": kind, "number": number(data, 19), "hash": record_hash(data), "user": user, "device": data[71:87]}


def switch(record, newest):
    if record["kind"] == 1:
        return "on"
    if record["kind"] == 2 and newest.user == record["user"]:
        active = device_at(newest, len(newest.entries), record["device"])
        if active and active[1] == 1:
            return "off"
    return None


def judge_record(doc, case, off):
    context = case["context"]
    lists = parsed_lists(doc, context["lists"])
    previous = None
    if context["previous"]:
        before = next(c for c in doc["good"] if c["name"] == context["previous"])
        previous = judge_record(doc, before, frozenset())
    return read_record(raw(case["bytes"]), context, lists, previous, off)


def record_context(previous=None, lists=("anna", "anna_old", "bob"), chat=CHAT):
    return {"chat": chat.hex(), "people": [ANNA.hex(), BOB.hex()], "previous": previous, "lists": list(lists)}


def make_record(world):
    good, bad = [], []
    chain = {}

    def ok(name, after=None, newest="anna", switches="on", **fields):
        device = fields.get("device") or world.phone
        before = chain.get(after)
        if before:
            fields.update(number_=number(before, 19) + 1, previous=record_hash(before))
        data = build_record(world, **fields)
        chain[name] = data
        good.append(
            {
                "name": name,
                "in": {
                    "writer": device.seed.hex(),
                    "user": fields.get("user", ANNA).hex(),
                    "chat": CHAT.hex(),
                    "kind": fields.get("kind", 1),
                    "people": [m.hex() for m in (ANNA, BOB)],
                    "extension": fields.get("extension", b"").hex(),
                },
                "bytes": data.hex(),
                "context": record_context(after),
                "out": {"hash": record_hash(data).hex(), "newest": newest, "switch": switches},
            }
        )
        return data

    one = ok("on")
    two = ok("off by the other", after="on", newest="bob", switches="off", kind=2, members=(), user=BOB, device=world.bob)
    ok("on again", after="off by the other", newest="bob", user=BOB, device=world.bob)
    ok("off by a device removed since", after="on", switches=None, kind=2, members=(), device=world.laptop)
    ok("off seen without the signer's list", after="on", newest="bob", switches=None, kind=2, members=())
    ok("on by a device removed since", device=world.laptop)
    ok("on by a device of an earlier list only", device=world.laptop, newest="anna_old")
    ok("a timer, not built yet", after="on", switches=None, kind=4, members=(), extension=u32(3600))
    ok("a kind nobody has thought of", after="on", switches=None, kind=200, members=(CAROL,))

    def no(name, step, data=None, error="damaged", after=None, lists=("anna", "anna_old", "bob"), chat=CHAT, **fields):
        data = build_record(world, **fields) if data is None else data
        bad.append({"name": name, "bytes": data.hex(), "context": record_context(after, lists, chat), "error": error, "step": step})

    b = lambda **f: dict(number_=2, previous=record_hash(one), **f)
    no("empty", 1, b"")
    no("version 2", 1, version=2, error="too new")
    no("only a version byte", 1, one[:1])
    no("cut short", 1, one[:100])
    no("place 2", 1, place=2, error="too new")
    no("place 9", 1, place=9)
    no("extension over the limit", 1, extension=bytes(2049))
    no("a byte too many", 1, one + b"\0")
    no("more members counted than there are", 1, put(one, 87, u16(9)))
    no("members out of order", 1, members=(BOB, ANNA))
    no("another chat", 2, one, chat=fill(0xCC, 16))
    no("number 2 first", 2, number_=2)
    no("number skipped", 2, after="on", number_=3, previous=record_hash(one))
    no("record 1 names a record before", 2, previous=fill(1))
    no("another record before", 2, after="on", number_=2, previous=fill(1))
    no("signed by a stranger", 3, user=CAROL, device=world.carol)
    no("on with one member", 3, members=(ANNA,))
    no("on with a stranger", 3, members=(ANNA, CAROL))
    no("off with members", 3, kind=2)
    no("no list for the signer", 4, one, error="waiting", lists=("bob",))
    no("a device on no list", 4, error="waiting", device=world.carol)
    no("the recovery key signs", 4, device=world.recovery)
    no("signature changed", 5, flip(one, len(one) - 40))
    no("signed by another device", 5, signer=world.tablet)
    return {"lists": world.lists(), "good": good, "bad": bad}


########## 2.8 Handover note ##########


def note_json(chats, people, left_out=0, reserve=2**32 - 1):
    """Chats first, then people in the order given, until 60,000 bytes are full. `left_out` counts
    the chats that did not fit, on top of those given."""
    head, middle = '{"v":1,"chats":[', '],"people":['

    def end(count):
        return '],"left_out":%d}' % count

    room = 60000 - len(head + middle + end(reserve))
    kept = []
    full = False
    for items in (chats, people):
        out = []
        for item in items:
            text = compact(item)
            need = len(text.encode()) + bool(out)
            if full or need > room:
                full = True
                break
            room -= need
            out.append(text)
        kept.append(out)
    total = min(left_out + len(chats) - len(kept[0]), 2**32 - 1)
    text = head + ",".join(kept[0]) + middle + ",".join(kept[1]) + end(total)
    return text, len(kept[0]), len(kept[1])


def build_note(world, content, *, version=1, user=ANNA, receiver=None, signing=None, entry=None, suite=1, signer=None, ikm=fill(0x85), secret=ANNA_SECRETS[3]):
    receiver = receiver or world.tablet
    signing = signing or world.phone
    entry = entry or world.anna.hash_at(5)
    data = bytes([version]) + user + receiver.id + signing.id + entry + bytes([suite])
    data += hpke_seal(ikm, x25519_public(secret), base.label(b"handover body"), data, content)
    return data + (signer or signing).sign(base.label(b"handover") + data)


def is_u32(value):
    return is_number(value, 2**32 - 1)


def is_hash(value):
    return is_key(value)


def read_note(data, context, lists, off):
    r = Reader(off)
    r.need("note.empty", len(data) > 0, 1)
    r.need("note.version", data[0] == 1, 1, "too new")
    r.need("note.size_min", len(data) >= 194, 1)
    r.need("note.size_max", len(data) <= 60194, 1)
    r.need("note.suite", data[81] == 1, 1, "too new")
    own_list = lists[0]
    secret = bytes.fromhex(context["secret"])
    own = bytes.fromhex(context["own"])
    r.need("note.user", data[1:17].hex() == context["user"], 2)
    r.need("note.own_list", own_list.user == data[1:17], 2)
    r.need("note.receiver", data[17:33] == base.device_id(own), 2)
    add = next((e for e in own_list.entries if base.h(base.label(b"list entry hash"), e) == data[49:81]), None)
    r.need("note.entry", add is not None, 3)
    r.need("note.entry_add", add[3] == 2, 3)
    r.need("note.entry_sign", add[46:78] == own, 3)
    r.need("note.entry_seal", add[78:110] == x25519_public(secret), 3)
    signer = add[110:142]
    r.need("note.signing_device", data[33:49] == base.device_id(signer), 4)
    r.signature("note.signature", signer, data, b"handover", 5)
    enc = data[82:114]
    r.need("note.enc", base.check_seal_key(enc) == "ok", 6)
    content = hpke_open(secret, enc, base.label(b"handover body"), data[:82], data[114:-64])
    r.need("note.open", content is not None, 7)
    body = parse_body(r, "note", content, 8)
    v = body.get("v")
    r.need("note.v", type(v) is int and v == 1, 9, "too new")

    def objects(value):
        r.need("note.shape", isinstance(value, list) and all(isinstance(x, dict) for x in value), 10)
        return value

    for chat in objects(body.get("chats")):
        r.need("note.chat_shape", is_id(chat.get("chat")) and is_u32(chat.get("number")) and is_hash(chat.get("hash")) and is_number(chat.get("place"), 255), 10)
        r.need("note.place_reserved", chat["place"] not in (2, 3), 10, "too new")
        r.need("note.place", chat["place"] in (1, 2, 3), 10)
    for person in objects(body.get("people")):
        lists_ = objects(person.get("lists"))
        r.need(
            "note.person_shape",
            is_id(person.get("user")) and all(is_u32(x.get("generation")) and is_u32(x.get("number")) and is_hash(x.get("hash")) for x in lists_),
            10,
        )
    r.need("note.left_out", is_u32(body.get("left_out")), 10)
    return body


def judge_note(doc, case, off):
    context = case["context"]
    return read_note(raw(case["bytes"]), context, parsed_lists(doc, context["lists"]), off)


def id_text(data):
    h = data.hex()
    return f"{h[:8]}-{h[8:12]}-{h[12:16]}-{h[16:20]}-{h[20:]}"


def note_chat(i, **more):
    return {"chat": id_text(u32(i) * 4), "place": 1, "number": i + 1, "hash": b64(hashlib.sha256(u32(i)).digest()), **more}


def note_person(world):
    lists = [
        {"generation": builder.generation, "number": builder.number(), "hash": b64(builder.head_hash())}
        for builder in (world.anna, world.anna_old)
    ]
    return {"user": id_text(ANNA), "lists": lists}


def make_note(world):
    good, bad = [], []

    def context(user=ANNA, own=None, secret=ANNA_SECRETS[3], lists=("anna",)):
        return {"user": user.hex(), "own": (own or world.tablet).public.hex(), "secret": secret.hex(), "lists": list(lists)}

    def ok(name, chats, people, repeat=0, left_out=0):
        """`repeat` more chats are made by rule: chat i is i four times, number i + 1, hash of i."""
        all_chats = chats + [note_chat(i) for i in range(repeat)]
        text, kept_chats, kept_people = note_json(all_chats, people, left_out)
        data = build_note(world, text.encode())
        case = {
            "name": name,
            "in": {"writer": world.phone.seed.hex(), "list": "anna", "receiver": world.tablet.id.hex(), "ikm": fill(0x85).hex(), "chats": chats, "people": people, "repeat": repeat, "left_out": left_out},
            "context": context(),
            "out": {"chats": kept_chats, "people": kept_people, "json_length": len(text.encode())},
        }
        if repeat:
            case["sha256"] = hashlib.sha256(data).hexdigest()
        else:
            case["bytes"] = data.hex()
        if kept_people < 10 and kept_chats < 10:
            case["out"]["note"] = note_content(json.loads(text))
        good.append(case)
        return data

    one = ok("two chats and a person", [note_chat(1), note_chat(2)], [note_person(world)])
    ok("nothing to tell", [], [])
    ok("more chats than fit", [], [note_person(world)], repeat=600)
    ok("more people than fit", [], [note_person(world)] * 200)
    ok("left out before", [note_chat(1)], [note_person(world)], left_out=3)
    ok("left out before and cut again", [], [note_person(world)], repeat=600, left_out=3)
    ok("left out to the largest number", [], [], repeat=600, left_out=2**32 - 2)

    # A chat that fits only if no room were kept for the longest count.
    def padded(extra):
        digits = [min(9, max(0, extra - 9 * i)) for i in range(16)]
        return [note_chat(1000 + i, number=10**d) for i, d in enumerate(digits)]

    def tight(extra):
        chats = padded(extra) + [note_chat(i) for i in range(600)]
        return note_json(chats, [])[1] != note_json(chats, [], reserve=0)[1]

    ok("room is kept for the longest count", padded(next(n for n in range(145) if tight(n))), [], repeat=600)
    future = {"v": 1, "later": 1, "chats": [note_chat(1, later=2)], "people": [], "left_out": 0}
    def reads(name, text, note):
        out = {"chats": len(note["chats"]), "people": len(note["people"]), "note": note}
        good.append({"name": name, "bytes": build_note(world, text).hex(), "context": context(), "out": out})

    reads("fields from the future", compact(future).encode(), {"chats": [note_chat(1)], "people": [], "left_out": 0})
    nothing = {"chats": [], "people": [], "left_out": 0}
    lists = '"chats":[],"people":[],"left_out":0'
    for name, front, back, result in JSON_RULES:
        if result == "good":
            reads(name, ("{" + front + "," + lists + back + "}").encode(), nothing)
    for name, written in (("a number written as 5.0", "5.0"), ("a number of -0", "-0")):
        text = compact({"v": 1, "chats": [note_chat(1, number=12345)], "people": [], "left_out": 0}).replace("12345", written)
        reads(name, text.encode(), {"chats": [note_chat(1, number=int(float(written)))], "people": [], "left_out": 0})
    text = compact({"v": 1, "chats": [note_chat(1)], "people": [], "left_out": 0}).replace('"place":1', '"place":1.0')
    reads("a place written as 1.0", text.encode(), {"chats": [note_chat(1)], "people": [], "left_out": 0})
    reads("a field given twice, the last one counts", b'{"v":1,"chats":7,"chats":[],"people":[],"left_out":0}', nothing)
    old = {
        "user": id_text(ANNA),
        "lists": [
            {"generation": builder.generation, "identity": b64(builder.identity), "number": builder.number(), "hash": b64(builder.head_hash())}
            for builder in (world.anna, world.anna_old)
        ],
    }
    reads("a list with its identity", compact({"v": 1, "chats": [], "people": [old], "left_out": 0}).encode(), note_content({"chats": [], "people": [old], "left_out": 0}))

    empty = note_json([], [])[0].encode()

    def no(name, step, data=None, error="damaged", ctx=None, content=None, **fields):
        data = build_note(world, content or empty, **fields) if data is None else data
        bad.append({"name": name, "bytes": data.hex(), "context": ctx or context(), "error": error, "step": step})

    def body(name, step, value, error="damaged"):
        no(name, step, content=value if isinstance(value, bytes) else compact(value).encode(), error=error)

    no("empty", 1, b"")
    no("version 2", 1, version=2, error="too new")
    no("only a version byte", 1, one[:1])
    bad.append({"name": "longer than the longest", "bytes": {"head": one[:114].hex(), "zeros": 60195 - 114}, "context": context(), "error": "damaged", "step": 1})
    no("suite 2", 1, suite=2, error="too new")
    no("for another user", 2, one, ctx=context(user=BOB))
    no("another user's list", 2, one, ctx=context(lists=("bob",)))
    no("says another user than its list", 2, user=BOB)
    no("for another device", 2, receiver=world.laptop)
    no("an entry that is not on the list", 3, entry=fill(5))
    no("the first entry", 3, entry=world.anna.hash_at(1), ctx=context(own=world.phone, secret=ANNA_SECRETS[0]), receiver=world.phone, secret=ANNA_SECRETS[0])
    no("the add entry of another device", 3, entry=world.anna.hash_at(2))
    no("an entry with its seal key and another sign key", 3, entry=world.anna.hash_at(2), ctx=context(secret=ANNA_SECRETS[1]), secret=ANNA_SECRETS[1])
    no("an entry with another seal key", 3, one, ctx=context(secret=fill(0x6F)))
    no("written by another than who added it", 4, signing=world.laptop)
    no("signature changed", 5, flip(one, len(one) - 40))
    no("signed by another device", 5, signer=world.laptop)
    zero = put(one, 82, bytes(32))[:-64]
    no("one-time key of low order", 6, zero + world.phone.sign(base.label(b"handover") + zero))
    turned = flip(one, 120)[:-64]
    no("ciphertext changed", 7, turned + world.phone.sign(base.label(b"handover") + turned))
    body("not JSON", 8, b"{")
    body("not UTF-8", 8, b'{"v":1,"chats":[],"people":[],"later":"\xff"}')
    lists = '"chats":[],"people":[],"left_out":0'
    for name, front, back, result in JSON_RULES:
        if result != "good":
            text = ("{" + front + "," + lists + back + "}").encode()
            body(name, 9 if result == "too new" else 8, text, error=result)
    for name, text in JSON_BODIES:
        body(name, 8, text)
    body("a byte order mark first", 8, BOM + empty)
    body("v 2", 9, {"v": 2}, error="too new")
    body("no chats", 10, {"v": 1, "people": [], "left_out": 0})
    body("a chat that is a list", 10, {"v": 1, "chats": [[note_chat(1)["chat"], 1, 1, note_chat(1)["hash"]]], "people": [], "left_out": 0})
    body("a chat with a short hash", 10, {"v": 1, "chats": [note_chat(1, hash=b64(bytes(31)))], "people": [], "left_out": 0})
    body("a chat of place 2", 10, {"v": 1, "chats": [note_chat(1, place=2)], "people": [], "left_out": 0}, error="too new")
    body("a chat of place 9", 10, {"v": 1, "chats": [note_chat(1, place=9)], "people": [], "left_out": 0})
    body("a person without an id", 10, {"v": 1, "chats": [], "people": [{"lists": []}], "left_out": 0})
    body("no left_out", 10, {"v": 1, "chats": [], "people": []})
    body("left_out that is text", 10, {"v": 1, "chats": [], "people": [], "left_out": "0"})
    body("left_out below zero", 10, {"v": 1, "chats": [], "people": [], "left_out": -1})
    body("left_out past the largest number", 10, {"v": 1, "chats": [], "people": [], "left_out": 2**32})
    return {"lists": world.lists(), "good": good, "bad": bad}


########## 2.9 Scan note ##########


def read_scan(data, off):
    r = Reader(off)
    r.need("scan.empty", len(data) > 0, 1)
    r.need("scan.version", data[0] == 1, 1, "too new")
    r.need("scan.size", len(data) == 66, 1)
    r.need("scan.suite", data[1] == 1, 1, "too new")
    r.need("scan.sign", base.check_sign_key(data[2:34]) == "ok", 2)
    r.need("scan.seal", base.check_seal_key(data[34:66]) == "ok", 2)
    return data


def judge_scan(doc, case, off):
    if "text" in case:
        text = case["text"]
        try:
            data = base64.urlsafe_b64decode(text + "=" * (-len(text) % 4))
        except ValueError:
            data = None
        r = Reader(off)
        r.need("scan.text", data is not None and b64(data) == text, 1)
        return read_scan(data, off)
    return read_scan(raw(case["bytes"]), off)


def make_scan(world):
    note = b"\x01\x01" + world.tablet.public + x25519_public(ANNA_SECRETS[3])
    good = [{"name": "a phone", "in": {"sign": note[2:34].hex(), "seal": note[34:].hex()}, "bytes": note.hex(), "out": {"text": b64(note)}}]
    bad = []

    def no(name, step, data, error="damaged"):
        bad.append({"name": name, "bytes": data.hex(), "context": {}, "error": error, "step": step})

    no("empty", 1, b"")
    no("version 2", 1, put(note, 0, b"\x02"), "too new")
    no("cut short", 1, note[:65])
    no("a byte too many", 1, note + b"\0")
    no("suite 2", 1, put(note, 1, b"\x02"), "too new")
    no("a refused sign key", 2, put(note, 2, bytes(32)))
    no("a seal key with its top bit set", 2, put(note, 65, bytes([note[65] | 0x80])))
    for name, text in (("padded", b64(note) + "="), ("another alphabet", "+" + b64(note)[1:])):
        bad.append({"name": name, "text": text, "context": {}, "error": "damaged", "step": 1})
    return {"good": good, "bad": bad}


########## 2.10 Recovery key ##########

CROCKFORD = "0123456789ABCDEFGHJKMNPQRSTVWXYZ"


def shown(r):
    value = int.from_bytes(r + base.h(base.label(b"recovery check"), r)[:4], "big")
    text = "".join(CROCKFORD[(value >> (5 * i)) & 31] for i in range(31, -1, -1))
    return "-".join(text[i : i + 4] for i in range(0, 32, 4))


def read_recovery(typed, off):
    r = Reader(off)
    text = typed.replace(" ", "").replace("-", "").upper().translate(str.maketrans("OIL", "011"))
    r.need("recovery.alphabet", all(c in CROCKFORD for c in text), 1)
    r.need("recovery.length", len(text) == 32, 1)
    value = 0
    for c in text:
        value = value * 32 + CROCKFORD.find(c)
    data = (value % 2**160).to_bytes(20, "big")
    r.need("recovery.check", base.h(base.label(b"recovery check"), data[:16])[:4] == data[16:], 2)
    return data[:16]


def judge_recovery(doc, case, off):
    return read_recovery(case["text"], off)


def make_recovery(world):
    good, bad = [], []
    fixed = bytes(range(16))
    assert base.h(base.label(b"recovery check"), fixed)[:4].hex() == "6144cf03"
    assert shown(fixed) == "000G-40R4-0M30-E209-185G-R38E-1XGM-9KR3"
    for name, r in (("the fixed example", fixed), ("all ones", fill(0xFF, 16))):
        seed = expand(extract(b"", r), base.label(b"recovery sign") + ANNA, 32)
        secret = expand(extract(b"", r), base.label(b"recovery seal") + ANNA, 32)
        public = base.ed25519_public(seed)
        good.append(
            {
                "name": name,
                "in": {"r": r.hex(), "user": ANNA.hex()},
                "text": shown(r),
                "out": {"check": base.h(base.label(b"recovery check"), r)[:4].hex(), "sign_seed": seed.hex(), "sign": public.hex(), "device": base.device_id(public).hex(), "seal_secret": secret.hex(), "seal": x25519_public(secret).hex()},
            }
        )
    text = shown(fixed)
    typed = text.replace("-", " ").lower().replace("0", "o").replace("1", "l")
    good.append({"name": "typed by hand", "text": " " + typed.replace("l", "I", 1), "out": {"r": fixed.hex()}})

    def no(name, step, text):
        bad.append({"name": name, "text": text, "context": {}, "error": "damaged", "step": step})

    no("empty", 1, "")
    no("a character short", 1, text[:-1])
    no("a character too many", 1, "0" + text)
    no("far too long", 1, text + text)
    no("a U", 1, "U" + text[1:])
    no("a line break", 1, text + "\n")
    no("a typo", 2, text[:-1] + "4")
    return {"good": good, "bad": bad}


########## The session a device registers in ##########

SESSION = bytes.fromhex("5e551000000040008000000000000001")


def session_body(user, session, role, sign, seal):
    return user + session + bytes([role, 1]) + sign + seal


def read_session(proof, body, sign, off):
    r = Reader(off)
    r.need("session.size", len(proof) == 64, 1)
    ok = base.verify_signature(sign, proof[:64], base.label(b"session") + body, frozenset())
    r.need("session.signature", ok, 1)
    return body


def judge_session(doc, case, off):
    context = case["context"]
    user, session, sign, seal = (bytes.fromhex(context[k]) for k in ("user", "session", "sign", "seal"))
    body = session_body(user, session, context["role"], sign, seal)
    return read_session(raw(case["bytes"]), body, sign, off)


def make_session(world):
    good, bad = [], []
    seal = x25519_public(ANNA_SECRETS[0])

    def context(user=ANNA, session=SESSION, role=1, sign=world.phone.public, seal=seal):
        return {"user": user.hex(), "session": session.hex(), "role": role, "sign": sign.hex(), "seal": seal.hex()}

    def signed(device, label=b"session", role=1):
        return device.sign(base.label(label) + session_body(ANNA, SESSION, role, device.public, seal))

    for name, device, role in (("a phone", world.phone, 1), ("a recovery key", world.recovery, 2)):
        body = session_body(ANNA, SESSION, role, device.public, seal)
        good.append(
            {
                "name": name,
                "in": {"writer": device.seed.hex(), "user": ANNA.hex(), "session": id_text(SESSION), "role": role, "seal": seal.hex()},
                "bytes": signed(device, role=role).hex(),
                "context": context(role=role, sign=device.public),
                "out": {"body": body.hex()},
            }
        )
    proof = signed(world.phone)

    def no(name, data=proof, **changes):
        bad.append({"name": name, "bytes": data.hex(), "context": context(**changes), "error": "damaged", "step": 1})

    no("empty", b"")
    no("cut short", proof[:63])
    no("a byte too many", proof + b"\0")
    no("another user", user=BOB)
    no("another session", session=fill(9, 16))
    no("another role", role=2)
    no("another seal key", seal=x25519_public(ANNA_SECRETS[1]))
    no("another sign key", sign=world.tablet.public)
    no("signed by another device", world.tablet.sign(base.label(b"session") + session_body(ANNA, SESSION, 1, world.phone.public, seal)))
    no("signed under another label", signed(world.phone, label=b"join"))
    no("signature changed", flip(proof, 40))
    return {"good": good, "bad": bad}


########## Making, checking and mutating ##########

FORMATS = {
    "header": (make_header, judge_header),
    "seal": (make_seal, judge_seal),
    "message": (make_message, judge_message),
    "file": (make_file, judge_file),
    "record": (make_record, judge_record),
    "note": (make_note, judge_note),
    "scan": (make_scan, judge_scan),
    "recovery": (make_recovery, judge_recovery),
    "session": (make_session, judge_session),
}


def outcome(judge, doc, case, off=frozenset()):
    try:
        judge(doc, case, off)
    except Refused as refused:
        return (refused.outcome, refused.step)
    return ("good", 0)


def expected_outcome(case):
    return (case.get("error", "good"), case.get("step", 0))


def readable(case):
    """Whether the case can be read here: the long good ones are only hashes."""
    return "sha256" not in case and not (case.get("out", {}).keys() >= {"stored", "sha256"})


def validate(name, doc, judge):
    for case in doc["good"]:
        if not readable(case):
            continue
        assert outcome(judge, doc, case) == ("good", 0), (name, case["name"], outcome(judge, doc, case))
        out = case.get("out", {})
        if "content" in out:
            got = message_content(case["context"]["expected"]["kind"], judge(doc, case, frozenset()))
            assert got == out["content"], (name, case["name"])
        if "note" in out:
            assert note_content(judge(doc, case, frozenset())) == out["note"], (name, case["name"])
    for case in doc["bad"]:
        got = outcome(judge, doc, case)
        assert got == expected_outcome(case), (name, case["name"], got, expected_outcome(case))


def mutate(name, doc, judge, checks):
    own = {"message": ("body.", "reactions.", "json."), "note": ("json.",)}.get(name, ())
    checks = [c for c in checks if c.startswith((name + ".",) + own)]
    missed = []
    cases = doc["bad"] + [c for c in doc["good"] if readable(c)]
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
