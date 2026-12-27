/**
 * Ed25519 signing and X25519 sealing device keys. Private keys are
 * non-extractable CryptoKeys; public keys are the raw 32 bytes.
 */
import { e2ee } from '@semaphore-chat/shared';
import { drawBytes, type RandomSource } from './random';
import {
  ed25519Sign,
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

/** A sending key: 32 random bytes for AES-256-GCM and their key id. */
export interface SendingKey {
  readonly bytes: Uint8Array;
  readonly keyId: e2ee.Hash;
}

/** Build signing and sealing keys from a fixed seed and secret. */
export async function deviceKeysFromSecrets(
  seed: Uint8Array,
  sealSecret: Uint8Array,
): Promise<DeviceKeys> {
  return {
    sign: await signingKeyFromSeed(seed),
    seal: await sealingKeyFromSecret(sealSecret),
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

/** Draw a new device's Ed25519 seed and X25519 secret. */
export async function generateDeviceKeys(
  random?: RandomSource,
): Promise<DeviceKeys> {
  const seed = drawBytes(random, 32);
  const sealSecret = drawBytes(random, 32);
  return {
    sign: await signingKeyFromSeed(seed),
    seal: await sealingKeyFromSecret(sealSecret),
  };
}

/** A sending key of chosen bytes, for reading a header or a seal. */
export async function sendingKeyFromBytes(
  bytes: Uint8Array,
): Promise<SendingKey> {
  if (bytes.length !== 32) throw new RangeError('a sending key is 32 bytes');
  const owned = e2ee.copyBytes(bytes);
  return { bytes: owned, keyId: await e2ee.keyId(owned) };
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
