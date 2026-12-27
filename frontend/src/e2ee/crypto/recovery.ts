/**
 * The recovery key's format reading is in the shared half; here are making a
 * new one and deriving its device keys from `r` and the user id.
 */
import { e2ee } from '@semaphore-chat/shared';
import {
  sealingKeyFromSecret,
  signingKeyFromSeed,
  type SealingDeviceKey,
  type SigningDeviceKey,
} from './keys';
import { drawBytes, type RandomSource } from './random';
import { hkdfSha256 } from './webcrypto';

export const readRecoveryKey = e2ee.readRecoveryKey;
export const showRecoveryKey = e2ee.showRecoveryKey;

export interface CreatedRecoveryKey {
  readonly key: e2ee.RecoveryKey;
  readonly text: string;
}

/** A new recovery key: 16 random bytes and what people see. */
export async function createRecoveryKey(
  random?: RandomSource,
): Promise<CreatedRecoveryKey> {
  const bytes = drawBytes(random, 16);
  const key = e2ee.recoveryKeyFromBytes(bytes);
  if (key === null) throw new Error('bad recovery key length');
  return { key, text: await e2ee.showRecoveryKey(key) };
}

/** The 32-byte Ed25519 seed derived from `r` for this user. */
export async function recoverySignSeed(
  key: e2ee.RecoveryKey,
  user: e2ee.UserId,
): Promise<Uint8Array> {
  if (key.length !== 16) throw new RangeError('a recovery key is 16 bytes');
  return hkdfSha256(
    e2ee.copyBytes(key),
    new Uint8Array(0),
    e2ee.concat(e2ee.labelBytes('recovery sign'), user),
    32,
  );
}

/** The 32-byte X25519 secret derived from `r` for this user. */
export async function recoverySealSecret(
  key: e2ee.RecoveryKey,
  user: e2ee.UserId,
): Promise<Uint8Array> {
  if (key.length !== 16) throw new RangeError('a recovery key is 16 bytes');
  return hkdfSha256(
    e2ee.copyBytes(key),
    new Uint8Array(0),
    e2ee.concat(e2ee.labelBytes('recovery seal'), user),
    32,
  );
}

/** The recovery key's Ed25519 device key, non-extractable. */
export async function recoverySigningKey(
  key: e2ee.RecoveryKey,
  user: e2ee.UserId,
): Promise<SigningDeviceKey> {
  return signingKeyFromSeed(await recoverySignSeed(key, user));
}

/** The recovery key's X25519 device key, non-extractable. */
export async function recoverySealingKey(
  key: e2ee.RecoveryKey,
  user: e2ee.UserId,
): Promise<SealingDeviceKey> {
  return sealingKeyFromSecret(await recoverySealSecret(key, user));
}
