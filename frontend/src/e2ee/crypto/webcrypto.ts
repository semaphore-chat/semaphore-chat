/**
 * WebCrypto primitives used by the encrypted DM formats: AES-256-GCM, HMAC
 * and HKDF-SHA256, X25519 and Ed25519. Engine failures throw; bad input is
 * reported by the caller.
 */
import { e2ee } from '@semaphore-chat/shared';

const ZERO32 = new Uint8Array(32);

type Algorithm = string | object;

interface SubtleLike {
  importKey(
    format: string,
    keyData: Uint8Array,
    algorithm: Algorithm,
    extractable: boolean,
    usages: readonly string[],
  ): Promise<CryptoKey>;
  exportKey(format: string, key: CryptoKey): Promise<unknown>;
  generateKey(
    algorithm: Algorithm,
    extractable: boolean,
    usages: readonly string[],
  ): Promise<unknown>;
  wrapKey(
    format: string,
    key: CryptoKey,
    wrappingKey: CryptoKey,
    algorithm: object,
  ): Promise<ArrayBuffer>;
  unwrapKey(
    format: string,
    wrappedKey: Uint8Array,
    unwrappingKey: CryptoKey,
    unwrapAlgorithm: object,
    unwrappedAlgorithm: Algorithm,
    extractable: boolean,
    usages: readonly string[],
  ): Promise<CryptoKey>;
  encrypt(algorithm: object, key: CryptoKey, data: Uint8Array): Promise<ArrayBuffer>;
  decrypt(algorithm: object, key: CryptoKey, data: Uint8Array): Promise<ArrayBuffer>;
  sign(algorithm: Algorithm, key: CryptoKey, data: Uint8Array): Promise<ArrayBuffer>;
  deriveBits(
    algorithm: object,
    baseKey: CryptoKey,
    length: number,
  ): Promise<ArrayBuffer>;
}

function subtleCrypto(): SubtleLike {
  const cryptoValue = globalThis.crypto;
  if (
    typeof cryptoValue !== 'object' ||
    cryptoValue === null ||
    !cryptoValue.subtle
  ) {
    throw new Error('WebCrypto is unavailable');
  }
  // WebCrypto's own object, checked above; the narrow interface keeps raw
  // Uint8Array parameters instead of the DOM's ArrayBuffer-only ones.
  const subtle = cryptoValue.subtle as unknown as SubtleLike;
  return subtle;
}

export function errorName(error: unknown): string | null {
  if (
    typeof error === 'object' &&
    error !== null &&
    'name' in error &&
    typeof error.name === 'string'
  ) {
    return error.name;
  }
  return null;
}

export function isDataError(error: unknown): boolean {
  return errorName(error) === 'DataError';
}

export function isOperationError(error: unknown): boolean {
  return errorName(error) === 'OperationError';
}

function requireHex(text: string): Uint8Array {
  const bytes = e2ee.hexToBytes(text);
  if (bytes === null) throw new Error('bad key prefix');
  return bytes;
}

const SIGN_PREFIX = requireHex('302e020100300506032b657004220420');
const SEAL_PREFIX = requireHex('302e020100300506032b656e04220420');

/** Import 32 raw bytes as a non-extractable AES-256-GCM key. */
export async function importAesGcmKey(raw: Uint8Array): Promise<CryptoKey> {
  if (raw.length !== 32) throw new RangeError('an AES-256 key is 32 bytes');
  return subtleCrypto().importKey('raw', raw, { name: 'AES-GCM' }, false, [
    'encrypt',
    'decrypt',
  ]);
}

export async function aesGcmEncrypt(
  key: CryptoKey,
  nonce: Uint8Array,
  aad: Uint8Array,
  plaintext: Uint8Array,
): Promise<Uint8Array> {
  const parameters = {
    name: 'AES-GCM',
    iv: nonce,
    additionalData: aad,
    tagLength: 128,
  };
  const ciphertext = await subtleCrypto().encrypt(parameters, key, plaintext);
  return new Uint8Array(ciphertext);
}

export async function aesGcmDecrypt(
  key: CryptoKey,
  nonce: Uint8Array,
  aad: Uint8Array,
  ciphertext: Uint8Array,
): Promise<Uint8Array> {
  const parameters = {
    name: 'AES-GCM',
    iv: nonce,
    additionalData: aad,
    tagLength: 128,
  };
  const plaintext = await subtleCrypto().decrypt(
    parameters,
    key,
    ciphertext,
  );
  return new Uint8Array(plaintext);
}

async function hmacKey(raw: Uint8Array): Promise<CryptoKey> {
  return subtleCrypto().importKey(
    'raw',
    raw,
    { name: 'HMAC', hash: 'SHA-256' },
    false,
    ['sign'],
  );
}

async function hmacSha256(key: CryptoKey, data: Uint8Array): Promise<Uint8Array> {
  return new Uint8Array(await subtleCrypto().sign('HMAC', key, data));
}

/** RFC 5869 HKDF-Extract with SHA-256; an empty salt means 32 zero bytes. */
export async function hkdfExtract(
  salt: Uint8Array,
  ikm: Uint8Array,
): Promise<Uint8Array> {
  const keyBytes = salt.length === 0 ? ZERO32 : salt;
  const key = await hmacKey(keyBytes);
  return hmacSha256(key, ikm);
}

/** RFC 5869 HKDF-Expand with SHA-256. */
export async function hkdfExpand(
  prk: Uint8Array,
  info: Uint8Array,
  length: number,
): Promise<Uint8Array> {
  if (length < 0 || length > 255 * 32) {
    throw new RangeError('HKDF output length is out of range');
  }
  const key = await hmacKey(prk);
  const blocks: Uint8Array[] = [];
  let previous = new Uint8Array(0);
  let produced = 0;
  let counter = 1;
  while (produced < length) {
    const input = e2ee.concat(previous, info, new Uint8Array([counter]));
    const block = await hmacSha256(key, input);
    blocks.push(block);
    previous = new Uint8Array(block);
    produced += block.length;
    counter++;
  }
  const joined = e2ee.concat(...blocks);
  return new Uint8Array(joined.subarray(0, length));
}

export async function hkdfSha256(
  secret: Uint8Array,
  salt: Uint8Array,
  info: Uint8Array,
  length: number,
): Promise<Uint8Array> {
  return hkdfExpand(await hkdfExtract(salt, secret), info, length);
}

async function importX25519Private(
  secret: Uint8Array,
  extractable: boolean,
): Promise<CryptoKey> {
  if (secret.length !== 32) throw new RangeError('an X25519 key is 32 bytes');
  return subtleCrypto().importKey(
    'pkcs8',
    e2ee.concat(SEAL_PREFIX, secret),
    'X25519',
    extractable,
    ['deriveBits'],
  );
}

async function importX25519Public(publicKey: Uint8Array): Promise<CryptoKey> {
  if (publicKey.length !== 32) throw new RangeError('an X25519 key is 32 bytes');
  return subtleCrypto().importKey('raw', publicKey, 'X25519', false, []);
}

export async function x25519DeriveBits(
  privateKey: CryptoKey,
  publicKey: CryptoKey,
): Promise<Uint8Array> {
  const bits = await subtleCrypto().deriveBits(
    { name: 'X25519', public: publicKey },
    privateKey,
    256,
  );
  return new Uint8Array(bits);
}

/** A non-extractable X25519 private key and its 32-byte public key. */
export interface X25519KeyPair {
  readonly privateKey: CryptoKey;
  readonly publicKey: Uint8Array;
}

export async function x25519KeyPairFromSecret(
  secret: Uint8Array,
  extractable = false,
): Promise<X25519KeyPair> {
  const privateKey = await importX25519Private(secret, extractable);
  const basepoint = new Uint8Array(32);
  basepoint[0] = 9;
  const baseKey = await importX25519Public(basepoint);
  const publicKey = await x25519DeriveBits(privateKey, baseKey);
  return { privateKey, publicKey };
}

/** X25519 Diffie-Hellman from a non-extractable private key and raw public key. */
export async function x25519Shared(
  privateKey: CryptoKey,
  publicKey: Uint8Array,
): Promise<Uint8Array> {
  const imported = await importX25519Public(publicKey);
  return x25519DeriveBits(privateKey, imported);
}

/** Import 32 raw bytes as a non-extractable Ed25519 signing key. */
export async function signingCryptoKeyFromSeed(
  seed: Uint8Array,
): Promise<{ readonly key: CryptoKey; readonly publicKey: e2ee.SignKey }> {
  if (seed.length !== 32) throw new RangeError('an Ed25519 seed is 32 bytes');
  const pkcs8 = e2ee.concat(SIGN_PREFIX, seed);
  const extractable = await subtleCrypto().importKey(
    'pkcs8',
    pkcs8,
    'Ed25519',
    true,
    ['sign'],
  );
  const jwk = await subtleCrypto().exportKey('jwk', extractable);
  if (
    typeof jwk !== 'object' ||
    jwk === null ||
    !('x' in jwk) ||
    typeof jwk.x !== 'string'
  ) {
    throw new Error('Ed25519 key has no public x');
  }
  const publicBytes = e2ee.base64UrlToBytes(jwk.x);
  if (publicBytes === null) throw new Error('bad Ed25519 public key');
  const checked = e2ee.checkSignKey(publicBytes);
  if (!checked.ok) throw new Error(`bad Ed25519 public key: ${checked.reason}`);
  const key = await subtleCrypto().importKey(
    'pkcs8',
    pkcs8,
    'Ed25519',
    false,
    ['sign'],
  );
  return { key, publicKey: checked.key };
}

export async function ed25519Sign(
  key: CryptoKey,
  data: Uint8Array,
): Promise<Uint8Array> {
  return new Uint8Array(await subtleCrypto().sign('Ed25519', key, data));
}

async function generatePair(
  algorithm: 'Ed25519' | 'X25519',
  extractable: boolean,
  usages: readonly string[],
): Promise<{ readonly privateKey: CryptoKey; readonly publicKey: Uint8Array }> {
  const pair = (await subtleCrypto().generateKey(
    algorithm,
    extractable,
    usages,
  )) as CryptoKeyPair;
  const raw = (await subtleCrypto().exportKey('raw', pair.publicKey)) as ArrayBuffer;
  return { privateKey: pair.privateKey, publicKey: new Uint8Array(raw) };
}

/** A new non-extractable Ed25519 key, made inside the engine. */
export async function generateSigningKeyPair(): Promise<{
  readonly key: CryptoKey;
  readonly publicKey: Uint8Array;
}> {
  const pair = await generatePair('Ed25519', false, ['sign', 'verify']);
  return { key: pair.privateKey, publicKey: pair.publicKey };
}

/** A new X25519 key, made inside the engine. */
export async function generateX25519KeyPair(
  extractable: boolean,
): Promise<X25519KeyPair> {
  return generatePair('X25519', extractable, ['deriveBits']);
}

/** A non-extractable AES-256-GCM key that only wraps and unwraps. */
export async function generateWrappingKey(): Promise<CryptoKey> {
  return (await subtleCrypto().generateKey(
    { name: 'AES-GCM', length: 256 },
    false,
    ['wrapKey', 'unwrapKey'],
  )) as CryptoKey;
}

/** The extractable private key, encrypted without passing through JavaScript. */
export async function wrapPrivateKey(
  key: CryptoKey,
  wrapper: CryptoKey,
  iv: Uint8Array,
): Promise<Uint8Array> {
  const wrapped = await subtleCrypto().wrapKey('pkcs8', key, wrapper, {
    name: 'AES-GCM',
    iv,
  });
  return new Uint8Array(wrapped);
}

/** Unwrap an X25519 private key as non-extractable. */
export async function unwrapX25519Private(
  wrapped: Uint8Array,
  wrapper: CryptoKey,
  iv: Uint8Array,
): Promise<CryptoKey> {
  return subtleCrypto().unwrapKey(
    'pkcs8',
    wrapped,
    wrapper,
    { name: 'AES-GCM', iv },
    'X25519',
    false,
    ['deriveBits'],
  );
}
