/**
 * Distinct raw-byte types for the encrypted DM formats (design 2.0, 2.1), so a
 * user id, device id, hash, sign key and seal key cannot be passed for each
 * other.
 */
import { uuidToBytes } from './bytes';

declare const brand: unique symbol;

export type Branded<T, Name extends string> = T & { readonly [brand]: Name };

/** A user id: a UUID as its 16 raw bytes. */
export type UserId = Branded<Uint8Array, 'UserId'>;

/** A device id: the first 16 bytes of H("device id"; sign key). */
export type DeviceId = Branded<Uint8Array, 'DeviceId'>;

/** A SHA-256 hash, 32 bytes. */
export type Hash = Branded<Uint8Array, 'Hash'>;

/** A validated Ed25519 sign public key, 32 bytes. */
export type SignKey = Branded<Uint8Array, 'SignKey'>;

/** A validated X25519 seal public key, 32 bytes. */
export type SealKey = Branded<Uint8Array, 'SealKey'>;

/** A user id from its 16 bytes; null for any other length. */
export function userIdFromBytes(bytes: Uint8Array): UserId | null {
  return bytes.length === 16 ? (bytes as UserId) : null;
}

/** A user id from canonical UUID text; null if malformed. */
export function userIdFromUuid(text: string): UserId | null {
  const bytes = uuidToBytes(text);
  return bytes === null ? null : (bytes as UserId);
}

/** A hash from its 32 bytes; null for any other length. */
export function hashFromBytes(bytes: Uint8Array): Hash | null {
  return bytes.length === 32 ? (bytes as Hash) : null;
}
