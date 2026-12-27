/**
 * Keys, labels, hashes and signatures for the encrypted DM formats.
 * SHA-256 and Ed25519 use WebCrypto, so these are async.
 */
import { concat, copyBytes, equal, hexToBytes, uuidToBytes } from './bytes';
import type { DeviceId, Hash, SealKey, SignKey, UserId } from './types';

/** Every label; each is used in one place only. */
export type Label =
  | 'device id'
  | 'key id'
  | 'identity'
  | 'list entry hash'
  | 'header hash'
  | 'record hash'
  | 'recovery check'
  | 'list entry'
  | 'join'
  | 'sending key'
  | 'chat change'
  | 'message'
  | 'handover'
  | 'sealed key'
  | 'handover body'
  | 'message body'
  | 'file'
  | 'recovery sign'
  | 'recovery seal'
  | 'session';

const LABEL_PREFIX = 'semaphore e2ee v1 ';

/** `L(x)`: the ASCII prefix, the label and one zero byte. */
export function labelBytes(label: Label): Uint8Array {
  const out = new Uint8Array(LABEL_PREFIX.length + label.length + 1);
  let at = 0;
  for (let i = 0; i < LABEL_PREFIX.length; i++) out[at++] = LABEL_PREFIX.charCodeAt(i);
  for (let i = 0; i < label.length; i++) out[at++] = label.charCodeAt(i);
  return out;
}

interface SubtleLike {
  digest(algorithm: string, data: Uint8Array): Promise<ArrayBuffer>;
  importKey(
    format: string,
    keyData: Uint8Array,
    algorithm: string,
    extractable: boolean,
    keyUsages: readonly string[],
  ): Promise<unknown>;
  verify(
    algorithm: string,
    key: unknown,
    signature: Uint8Array,
    data: Uint8Array,
  ): Promise<boolean>;
}

function isSubtleLike(value: unknown): value is SubtleLike {
  if (typeof value !== 'object' || value === null) return false;
  if (!('digest' in value) || typeof value.digest !== 'function') return false;
  if (!('importKey' in value) || typeof value.importKey !== 'function') return false;
  return 'verify' in value && typeof value.verify === 'function';
}

function subtle(): SubtleLike {
  const globalValue: object = globalThis;
  const cryptoValue: unknown = 'crypto' in globalValue ? globalValue.crypto : undefined;
  if (typeof cryptoValue !== 'object' || cryptoValue === null || !('subtle' in cryptoValue)) {
    throw new Error('WebCrypto is unavailable');
  }
  const subtleValue: unknown = cryptoValue.subtle;
  if (!isSubtleLike(subtleValue)) throw new Error('WebCrypto is unavailable');
  return subtleValue;
}

/** `H(x; a, b, ...)`: SHA-256 of L(x) followed by the parts. */
export async function hash(label: Label, ...parts: readonly Uint8Array[]): Promise<Hash> {
  const prefix = labelBytes(label);
  const input = concat(prefix, ...parts);
  const digest = await subtle().digest('SHA-256', input);
  return new Uint8Array(digest) as Hash;
}

function mustHex(text: string): Uint8Array {
  const bytes = hexToBytes(text);
  if (bytes === null) throw new Error('bad constant hex');
  return bytes;
}

const FIELD_PRIME = mustHex(
  'edffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f',
);
const GROUP_ORDER = mustHex(
  'edd3f55c1a631258d69cf7a2def9de1400000000000000000000000000000010',
);

const REFUSED_SIGN_KEYS: readonly Uint8Array[] = [
  '0100000000000000000000000000000000000000000000000000000000000000',
  '0100000000000000000000000000000000000000000000000000000000000080',
  'ecffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f',
  'ecffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff',
  '0000000000000000000000000000000000000000000000000000000000000000',
  '0000000000000000000000000000000000000000000000000000000000000080',
  '26e8958fc2b227b045c3f489f2ef98f0d5dfac05d3c63339b13802886d53fc05',
  '26e8958fc2b227b045c3f489f2ef98f0d5dfac05d3c63339b13802886d53fc85',
  'c7176a703d4dd84fba3c0b760d10670f2a2053fa2c39ccc64ec7fd7792ac037a',
  'c7176a703d4dd84fba3c0b760d10670f2a2053fa2c39ccc64ec7fd7792ac03fa',
].map(mustHex);

const REFUSED_SEAL_KEYS: readonly Uint8Array[] = [
  '0000000000000000000000000000000000000000000000000000000000000000',
  '0100000000000000000000000000000000000000000000000000000000000000',
  'ecffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f',
  'e0eb7a7c3b41b8ae1656e3faf19fc46ada098deb9c32b1fd866205165f49b800',
  '5f9c95bca3508c24b1d0b1559c83ef5b04445cc4581c8e86d8224eddd09f1157',
].map(mustHex);

function belowFieldPrime(key: Uint8Array): boolean {
  const top = key[31] & 0x7f;
  if (top !== FIELD_PRIME[31]) return top < FIELD_PRIME[31];
  for (let i = 30; i >= 0; i--) {
    if (key[i] !== FIELD_PRIME[i]) return key[i] < FIELD_PRIME[i];
  }
  return false;
}

export type KeyFailure = 'length' | 'range' | 'top bit' | 'refused';

export type SignKeyCheck =
  | { ok: true; key: SignKey }
  | { ok: false; reason: Exclude<KeyFailure, 'top bit'> };

export type SealKeyCheck =
  | { ok: true; key: SealKey }
  | { ok: false; reason: KeyFailure };

/** The rule every sign key must pass. */
export function checkSignKey(key: Uint8Array): SignKeyCheck {
  if (key.length !== 32) return { ok: false, reason: 'length' };
  if (!belowFieldPrime(key)) return { ok: false, reason: 'range' };
  if (REFUSED_SIGN_KEYS.some((refused) => equal(key, refused))) {
    return { ok: false, reason: 'refused' };
  }
  return { ok: true, key: key as SignKey };
}

/** The rule every seal key must pass. */
export function checkSealKey(key: Uint8Array): SealKeyCheck {
  if (key.length !== 32) return { ok: false, reason: 'length' };
  if (!belowFieldPrime(key)) return { ok: false, reason: 'range' };
  if ((key[31] & 0x80) !== 0) return { ok: false, reason: 'top bit' };
  if (REFUSED_SEAL_KEYS.some((refused) => equal(key, refused))) {
    return { ok: false, reason: 'refused' };
  }
  return { ok: true, key: key as SealKey };
}

function scalarInRange(scalar: Uint8Array): boolean {
  for (let i = 31; i >= 0; i--) {
    if (scalar[i] !== GROUP_ORDER[i]) return scalar[i] < GROUP_ORDER[i];
  }
  return false;
}

/** The engine refuses the key itself: its bytes are no point on the curve. */
function isBadKey(error: unknown): boolean {
  return (
    typeof error === 'object' &&
    error !== null &&
    'name' in error &&
    error.name === 'DataError'
  );
}

export type SignatureResult =
  | { ok: true }
  | { ok: false; check: 1 | 2 | 3 | 4; reason: KeyFailure | 'order' | 'verify' };

/**
 * Check a signature in this order: the key, the signature's first half
 * as a sign key, its last half below the group order, then WebCrypto Ed25519
 * over L(label) || message. Throws when WebCrypto is missing or fails by
 * itself: that says nothing about the signature.
 */
export async function verifySignature(
  key: Uint8Array,
  label: Label,
  message: Uint8Array,
  signature: Uint8Array,
): Promise<SignatureResult> {
  // Copied before the first await: what is checked is what was given.
  const keyBytes = copyBytes(key);
  const signatureBytes = copyBytes(signature);
  const signed = concat(labelBytes(label), message);
  const keyCheck = checkSignKey(keyBytes);
  if (!keyCheck.ok) return { ok: false, check: 1, reason: keyCheck.reason };
  const first = checkSignKey(signatureBytes.subarray(0, 32));
  if (!first.ok) return { ok: false, check: 2, reason: first.reason };
  if (signatureBytes.length !== 64) return { ok: false, check: 2, reason: 'length' };
  if (!scalarInRange(signatureBytes.subarray(32, 64))) {
    return { ok: false, check: 3, reason: 'order' };
  }
  const webCrypto = subtle();
  let imported: unknown;
  try {
    imported = await webCrypto.importKey('raw', keyBytes, 'Ed25519', false, ['verify']);
  } catch (error) {
    if (!isBadKey(error)) throw error;
    return { ok: false, check: 4, reason: 'verify' };
  }
  const verified = await webCrypto.verify('Ed25519', imported, signatureBytes, signed);
  return verified ? { ok: true } : { ok: false, check: 4, reason: 'verify' };
}

/** The first 16 bytes of `H("device id"; sign key)`. */
export async function deviceId(key: SignKey): Promise<DeviceId> {
  const digest = await hash('device id', key);
  return digest.slice(0, 16) as DeviceId;
}

/** `H("key id"; sending key)` over the 32-byte sending key. */
export async function keyId(sendingKey: Uint8Array): Promise<Hash> {
  return hash('key id', sendingKey);
}

/**
 * What a device signs with its own sign key, under the label `session`, to
 * register in a session: user id (16) || session id (16) || role (1) ||
 * suite (1) || sign key (32) || seal key (32). Null if the session id is not
 * a UUID in lower case.
 */
export function sessionProofBody(
  user: UserId,
  sessionId: string,
  role: 1 | 2,
  signKey: SignKey,
  sealKey: SealKey,
): Uint8Array | null {
  const session = uuidToBytes(sessionId);
  if (session === null) return null;
  const suite = 1;
  return concat(user, session, new Uint8Array([role, suite]), signKey, sealKey);
}
