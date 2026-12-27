/**
 * HPKE (RFC 9180) base mode, one shot, suite 1: DHKEM(X25519, HKDF-SHA256),
 * HKDF-SHA256 and AES-256-GCM. The one-time key is drawn from the injected
 * random source; callers never pick it.
 */
import { e2ee } from '@semaphore-chat/shared';
import { drawBytes, type RandomSource } from './random';
import {
  aesGcmDecrypt,
  aesGcmEncrypt,
  hkdfExpand,
  hkdfExtract,
  importAesGcmKey,
  isDataError,
  isOperationError,
  x25519KeyPairFromSecret,
  x25519Shared,
} from './webcrypto';

const KEM_ID = 0x0020;
const KDF_ID = 0x0001;
const AEAD_ID = 0x0002;

const KEM_SUITE = e2ee.concat(
  e2ee.encodeUtf8('KEM'),
  e2ee.writeU16BE(KEM_ID),
);
const HPKE_SUITE = e2ee.concat(
  e2ee.encodeUtf8('HPKE'),
  e2ee.writeU16BE(KEM_ID),
  e2ee.writeU16BE(KDF_ID),
  e2ee.writeU16BE(AEAD_ID),
);

const EMPTY = new Uint8Array(0);

async function labeledExtract(
  suite: Uint8Array,
  salt: Uint8Array,
  label: string,
  ikm: Uint8Array,
): Promise<Uint8Array> {
  const input = e2ee.concat(
    e2ee.encodeUtf8('HPKE-v1'),
    suite,
    e2ee.encodeUtf8(label),
    ikm,
  );
  return hkdfExtract(salt, input);
}

async function labeledExpand(
  suite: Uint8Array,
  prk: Uint8Array,
  label: string,
  info: Uint8Array,
  length: number,
): Promise<Uint8Array> {
  const input = e2ee.concat(
    e2ee.writeU16BE(length),
    e2ee.encodeUtf8('HPKE-v1'),
    suite,
    e2ee.encodeUtf8(label),
    info,
  );
  return hkdfExpand(prk, input, length);
}

async function keySchedule(
  sharedSecret: Uint8Array,
  info: Uint8Array,
): Promise<{ readonly key: Uint8Array; readonly nonce: Uint8Array }> {
  const pskIdHash = await labeledExtract(
    HPKE_SUITE,
    EMPTY,
    'psk_id_hash',
    EMPTY,
  );
  const infoHash = await labeledExtract(HPKE_SUITE, EMPTY, 'info_hash', info);
  const context = e2ee.concat(
    new Uint8Array([0]),
    pskIdHash,
    infoHash,
  );
  const secret = await labeledExtract(
    HPKE_SUITE,
    sharedSecret,
    'secret',
    EMPTY,
  );
  const key = await labeledExpand(HPKE_SUITE, secret, 'key', context, 32);
  const nonce = await labeledExpand(
    HPKE_SUITE,
    secret,
    'base_nonce',
    context,
    12,
  );
  return { key, nonce };
}

async function dhkemShared(
  dh: Uint8Array,
  enc: Uint8Array,
  recipientPublic: Uint8Array,
): Promise<Uint8Array> {
  const eaePrk = await labeledExtract(KEM_SUITE, EMPTY, 'eae_prk', dh);
  const kemContext = e2ee.concat(enc, recipientPublic);
  return labeledExpand(
    KEM_SUITE,
    eaePrk,
    'shared_secret',
    kemContext,
    32,
  );
}

export interface HpkeSealed {
  readonly enc: Uint8Array;
  readonly ciphertext: Uint8Array;
}

/** DHKEM DeriveKeyPair: the one-time private key from the 32 random bytes. */
async function deriveEphemeralSecret(ikm: Uint8Array): Promise<Uint8Array> {
  const prk = await labeledExtract(KEM_SUITE, EMPTY, 'dkp_prk', ikm);
  return labeledExpand(KEM_SUITE, prk, 'sk', EMPTY, 32);
}

/** One-shot base-mode seal to a recipient's X25519 public key. */
export async function hpkeSealSuite1(
  random: RandomSource | undefined,
  recipientPublic: Uint8Array,
  info: Uint8Array,
  aad: Uint8Array,
  plaintext: Uint8Array,
): Promise<HpkeSealed> {
  const ephemeralSecret = await deriveEphemeralSecret(drawBytes(random, 32));
  const ephemeral = await x25519KeyPairFromSecret(ephemeralSecret);
  const dh = await x25519Shared(ephemeral.privateKey, recipientPublic);
  const enc = ephemeral.publicKey;
  const sharedSecret = await dhkemShared(dh, enc, recipientPublic);
  const { key, nonce } = await keySchedule(sharedSecret, info);
  const ciphertext = await aesGcmEncrypt(
    await importAesGcmKey(key),
    nonce,
    aad,
    plaintext,
  );
  return { enc, ciphertext };
}

/** One-shot base-mode open; null when the ciphertext does not open. */
export async function hpkeOpenSuite1(
  recipientPrivate: CryptoKey,
  recipientPublic: Uint8Array,
  enc: Uint8Array,
  info: Uint8Array,
  aad: Uint8Array,
  ciphertext: Uint8Array,
): Promise<Uint8Array | null> {
  let dh: Uint8Array;
  try {
    dh = await x25519Shared(recipientPrivate, enc);
  } catch (error) {
    if (isDataError(error)) return null;
    throw error;
  }
  const sharedSecret = await dhkemShared(dh, enc, recipientPublic);
  const { key, nonce } = await keySchedule(sharedSecret, info);
  try {
    return await aesGcmDecrypt(
      await importAesGcmKey(key),
      nonce,
      aad,
      ciphertext,
    );
  } catch (error) {
    if (isOperationError(error) || isDataError(error)) return null;
    throw error;
  }
}
