/**
 * Distinct raw-byte types for the encrypted DM formats, so a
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

/** A chat id: a UUID as its 16 raw bytes. */
export type ChatId = Branded<Uint8Array, 'ChatId'>;

/** A message id: a UUID as its 16 raw bytes. */
export type MessageId = Branded<Uint8Array, 'MessageId'>;

/** A file id: a UUID as its 16 raw bytes. */
export type FileId = Branded<Uint8Array, 'FileId'>;

/** A SHA-256 hash, 32 bytes. */
export type Hash = Branded<Uint8Array, 'Hash'>;

/** A file key: 32 random bytes, carried inside a message. */
export type FileKey = Branded<Uint8Array, 'FileKey'>;

/** A recovery key's 16 random bytes. */
export type RecoveryKey = Branded<Uint8Array, 'RecoveryKey'>;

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

/** A file key from its 32 bytes; null for any other length. */
export function fileKeyFromBytes(bytes: Uint8Array): FileKey | null {
  return bytes.length === 32 ? (bytes as FileKey) : null;
}

/** A recovery key from its 16 bytes; null for any other length. */
export function recoveryKeyFromBytes(bytes: Uint8Array): RecoveryKey | null {
  return bytes.length === 16 ? (bytes as RecoveryKey) : null;
}

/** A chat id from its 16 bytes; null for any other length. */
export function chatIdFromBytes(bytes: Uint8Array): ChatId | null {
  return bytes.length === 16 ? (bytes as ChatId) : null;
}

/** A chat id from canonical UUID text; null if malformed. */
export function chatIdFromUuid(text: string): ChatId | null {
  const bytes = uuidToBytes(text);
  return bytes === null ? null : (bytes as ChatId);
}

/** A message id from its 16 bytes; null for any other length. */
export function messageIdFromBytes(bytes: Uint8Array): MessageId | null {
  return bytes.length === 16 ? (bytes as MessageId) : null;
}

/** A message id from canonical UUID text; null if malformed. */
export function messageIdFromUuid(text: string): MessageId | null {
  const bytes = uuidToBytes(text);
  return bytes === null ? null : (bytes as MessageId);
}

/** A file id from its 16 bytes; null for any other length. */
export function fileIdFromBytes(bytes: Uint8Array): FileId | null {
  return bytes.length === 16 ? (bytes as FileId) : null;
}

/** A file id from canonical UUID text; null if malformed. */
export function fileIdFromUuid(text: string): FileId | null {
  const bytes = uuidToBytes(text);
  return bytes === null ? null : (bytes as FileId);
}
