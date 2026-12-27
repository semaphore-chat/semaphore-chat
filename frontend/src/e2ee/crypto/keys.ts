/**
 * Ed25519 signing and X25519 sealing device keys. Private keys are
 * non-extractable CryptoKeys; public keys are the raw 32 bytes.
 */
import { e2ee } from '@semaphore-chat/shared';
import {
  ed25519Sign,
  generateSigningKeyPair,
  generateX25519KeyPair,
  signingCryptoKeyFromSeed,
  x25519KeyPairFromSecret,
} from './webcrypto';

export interface SigningDeviceKey {
  readonly key: CryptoKey;
  readonly public: e2ee.SignKey;
  readonly deviceId: e2ee.DeviceId;
}

export interface SealingDeviceKey {
  readonly key: CryptoKey;
  readonly public: e2ee.SealKey;
}

export interface DeviceKeys {
  readonly sign: SigningDeviceKey;
  readonly seal: SealingDeviceKey;
}

/**
 * A sending key: 32 random bytes for AES-256-GCM and their key id. The class is
 * not exported, so a key only comes from here, with the id of its own bytes.
 */
class SendingKey {
  readonly #bytes: Uint8Array;
  readonly keyId: e2ee.Hash;

  constructor(bytes: Uint8Array, keyId: e2ee.Hash) {
    this.#bytes = bytes;
    this.keyId = keyId;
  }

  /** A copy of the 32 bytes. */
  get bytes(): Uint8Array {
    return e2ee.copyBytes(this.#bytes);
  }
}

export type { SendingKey };

/** A device's Ed25519 key, generated inside the engine. */
export async function generateSigningDeviceKey(): Promise<SigningDeviceKey> {
  const { key, publicKey } = await generateSigningKeyPair();
  const checked = e2ee.checkSignKey(publicKey);
  if (!checked.ok) throw new Error(`bad Ed25519 public key: ${checked.reason}`);
  return { key, public: checked.key, deviceId: await e2ee.deviceId(checked.key) };
}

/**
 * A device's X25519 key, generated inside the engine. `extractable` is only for
 * wrapping it: the key that is used must not be extractable.
 */
export async function generateSealingDeviceKey(
  extractable: boolean,
): Promise<SealingDeviceKey> {
  const pair = await generateX25519KeyPair(extractable);
  const checked = e2ee.checkSealKey(pair.publicKey);
  if (!checked.ok) throw new Error(`bad X25519 public key: ${checked.reason}`);
  return { key: pair.privateKey, public: checked.key };
}

/** Build signing and sealing keys from a fixed seed and secret. */
export async function deviceKeysFromSecrets(
  seed: Uint8Array,
  sealSecret: Uint8Array,
): Promise<DeviceKeys> {
  const ownSecret = e2ee.copyBytes(sealSecret);
  return {
    sign: await signingKeyFromSeed(seed),
    seal: await sealingKeyFromSecret(ownSecret),
  };
}

/** The device's Ed25519 key from its 32-byte seed. */
export async function signingKeyFromSeed(
  seed: Uint8Array,
): Promise<SigningDeviceKey> {
  const { key, publicKey } = await signingCryptoKeyFromSeed(seed);
  return { key, public: publicKey, deviceId: await e2ee.deviceId(publicKey) };
}

/** The device's X25519 key from its 32-byte secret. */
export async function sealingKeyFromSecret(
  secret: Uint8Array,
): Promise<SealingDeviceKey> {
  const pair = await x25519KeyPairFromSecret(secret);
  const checked = e2ee.checkSealKey(pair.publicKey);
  if (!checked.ok) throw new Error(`bad X25519 public key: ${checked.reason}`);
  return { key: pair.privateKey, public: checked.key };
}

/** A sending key of chosen bytes, for reading a header or a seal. */
export async function sendingKeyFromBytes(
  bytes: Uint8Array,
): Promise<SendingKey> {
  if (bytes.length !== 32) throw new RangeError('a sending key is 32 bytes');
  const owned = e2ee.copyBytes(bytes);
  return new SendingKey(owned, await e2ee.keyId(owned));
}

/** A sending key the web app stored earlier; its key id is worked out again. */
export async function loadSendingKey(stored: Uint8Array): Promise<SendingKey> {
  return sendingKeyFromBytes(stored);
}

/** `Sign(label; message)` by the device key. */
export async function signLabeled(
  signing: SigningDeviceKey,
  label: e2ee.Label,
  message: Uint8Array,
): Promise<Uint8Array> {
  const signed = e2ee.concat(e2ee.labelBytes(label), message);
  const signature = await ed25519Sign(signing.key, signed);
  if (signature.length !== 64) throw new Error('Ed25519 signature is not 64 bytes');
  return signature;
}
