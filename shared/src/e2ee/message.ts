/**
 * A sealed message or set of reactions: the outer part every reader can
 * check (size, row, header and signature) and the padded content framing.
 * Decryption and the JSON steps live in the crypto half and content.ts.
 */
import {
  concat,
  copyBytes,
  equal,
  readU32BE,
  writeU32BE,
} from './bytes';
import { checkPlace, type Header } from './header';
import { labelBytes, verifySignature } from './keys';
import { refused, ReadResult } from './refusal';
import { MAX_MESSAGE_JSON, type SealedKind } from './content';
import type {
  ChatId,
  DeviceId,
  Hash,
  MessageId,
  SignKey,
  UserId,
} from './types';

export const MESSAGE_VERSION = 1;
export const MESSAGE_HEAD = 115;
export const MESSAGE_TAG = 16;
export const MESSAGE_SIGNATURE = 64;
export const MESSAGE_BLOCK = 256;
export const MAX_MESSAGE_CONTENT = 48896;
const OVERHEAD = MESSAGE_HEAD + MESSAGE_TAG + MESSAGE_SIGNATURE;
const MIN_MESSAGE = OVERHEAD + MESSAGE_BLOCK;
const MAX_MESSAGE = OVERHEAD + MAX_MESSAGE_CONTENT;
const NONCE_LEN = 12;

/** Where a sealed row came from. */
export interface Expected {
  readonly kind: SealedKind;
  readonly chat: ChatId;
  readonly message: MessageId;
  readonly revision: number;
  readonly rowAuthor: UserId | null;
  readonly shownAuthor: UserId | null;
}

/** A sealed row that passed steps 1 and 2. */
export interface Unopened {
  readonly bytes: Uint8Array;
  readonly kind: SealedKind;
  readonly chat: ChatId;
  readonly author: UserId;
  readonly device: DeviceId;
  readonly message: MessageId;
  readonly revision: number;
  readonly keyRef: Hash;
}

export interface MessagePrefixInput {
  readonly kind: SealedKind;
  readonly chat: ChatId;
  readonly user: UserId;
  readonly device: DeviceId;
  readonly message: MessageId;
  readonly revision: number;
  readonly keyRef: Hash;
  readonly nonce: Uint8Array;
}

export interface PaddedMessageContent {
  readonly padded: Uint8Array;
  readonly jsonLength: number;
}

/** Whether a message id is a random (version 4) UUID with the variant bits. */
export function isRandomUuid(id: Uint8Array): boolean {
  return (
    id.length === 16 &&
    (id[6] >> 4) === 4 &&
    ((id[8] >> 6) & 0x3) === 2
  );
}

/** The first two reader steps. Never throws on bad bytes. */
export function readMessageOuter(
  bytes: Uint8Array,
  expected: Expected,
): ReadResult<Unopened> {
  const data = copyBytes(bytes);

  // Step 1: version, size, content length, kind, place.
  if (data.length === 0) return refused('damaged', 1, 'empty');
  if (data[0] !== MESSAGE_VERSION) {
    return refused('tooNew', 1, `unknown version ${data[0]}`);
  }
  if (
    data.length < MIN_MESSAGE ||
    data.length > MAX_MESSAGE ||
    (data.length - OVERHEAD) % MESSAGE_BLOCK !== 0
  ) {
    return refused('damaged', 1, 'wrong size');
  }
  let kind: SealedKind;
  if (data[1] === 1) kind = 'message';
  else if (data[1] === 2) kind = 'reactions';
  else return refused('tooNew', 1, `unknown kind ${data[1]}`);
  if (kind !== expected.kind) {
    return refused('damaged', 1, 'not the kind expected here');
  }
  const placeRefusal = checkPlace(1, data[2]);
  if (placeRefusal !== null) return placeRefusal;

  // Step 2: the row it came in.
  const chat = copyBytes(data.subarray(3, 19)) as ChatId;
  if (!equal(chat, expected.chat)) {
    return refused('damaged', 2, 'another chat');
  }
  const message = copyBytes(data.subarray(51, 67)) as MessageId;
  const revision = readU32BE(data, 67);
  if (!equal(message, expected.message) || revision !== expected.revision) {
    return refused('damaged', 2, 'message id or revision differs from the row');
  }
  const authorBytes = data.subarray(19, 35);
  if (
    (expected.rowAuthor !== null &&
      !equal(expected.rowAuthor, authorBytes)) ||
    (expected.shownAuthor !== null &&
      !equal(expected.shownAuthor, authorBytes))
  ) {
    return refused('damaged', 2, 'author differs');
  }
  return {
    bytes: data,
    kind,
    chat,
    author: copyBytes(authorBytes) as UserId,
    device: copyBytes(data.subarray(35, 51)) as DeviceId,
    message,
    revision,
    keyRef: copyBytes(data.subarray(71, 103)) as Hash,
  };
}

/** The header, the signature and the key id checks. */
export async function verifyMessageOuter(
  unopened: Unopened,
  header: Header,
  keyId: Hash,
): Promise<ReadResult<{ readonly ok: true }>> {
  const bytes = unopened.bytes;

  // Step 3: it is this row's header.
  if (
    !equal(header.keyRef, unopened.keyRef) ||
    !equal(header.chat, unopened.chat) ||
    !equal(header.user, unopened.author) ||
    !equal(header.device, unopened.device)
  ) {
    return refused('damaged', 3, 'does not fit its header');
  }

  // Step 4: the signature of the device that wrote the header.
  const signed = bytes.subarray(0, bytes.length - MESSAGE_SIGNATURE);
  const signature = bytes.subarray(bytes.length - MESSAGE_SIGNATURE);
  const check = await verifySignature(
    header.writer as SignKey,
    'message',
    signed,
    signature,
  );
  if (!check.ok) {
    return refused('damaged', 4, `signature: ${check.reason}`);
  }

  // Step 5: the sending key.
  if (!equal(keyId, header.keyId)) {
    return refused('damaged', 5, 'not the key the header names');
  }
  return { ok: true };
}

/** The bytes 0 to 114 of a message or reaction, before encryption. */
export function encodeMessagePrefix(input: MessagePrefixInput): Uint8Array {
  const nonce = copyBytes(input.nonce);
  if (nonce.length !== NONCE_LEN) {
    throw new RangeError('a nonce is 12 bytes');
  }
  return concat(
    new Uint8Array([MESSAGE_VERSION, input.kind === 'message' ? 1 : 2, 1]),
    input.chat,
    input.user,
    input.device,
    input.message,
    writeU32BE(input.revision),
    input.keyRef,
    nonce,
  );
}

/** The AES-GCM associated data: `L(message body)` then bytes 0 to 114. */
export function messageBodyAad(prefix: Uint8Array): Uint8Array {
  return concat(labelBytes('message body'), prefix);
}

/** `u32` length of the JSON || JSON || zeros up to the next multiple of 256. */
export function padMessageContent(
  jsonBytes: Uint8Array,
): PaddedMessageContent | null {
  if (jsonBytes.length > MAX_MESSAGE_JSON) return null;
  const jsonLength = jsonBytes.length;
  const total = Math.ceil((4 + jsonLength) / MESSAGE_BLOCK) * MESSAGE_BLOCK;
  const padded = new Uint8Array(total);
  padded.set(writeU32BE(jsonLength), 0);
  padded.set(jsonBytes, 4);
  return { padded, jsonLength };
}

/** Step 6a: the length fits and the padding is zero. */
export function readPaddedMessageContent(
  padded: Uint8Array,
): ReadResult<{ readonly jsonBytes: Uint8Array; readonly jsonLength: number }> {
  if (padded.length < 4) {
    return refused('damaged', 6, 'content length or padding is wrong');
  }
  const length = readU32BE(padded, 0);
  if (
    length > MAX_MESSAGE_JSON ||
    Math.ceil((4 + length) / MESSAGE_BLOCK) * MESSAGE_BLOCK !== padded.length
  ) {
    return refused('damaged', 6, 'content length or padding is wrong');
  }
  for (let i = 4 + length; i < padded.length; i++) {
    if (padded[i] !== 0) {
      return refused('damaged', 6, 'padding is not zero');
    }
  }
  return {
    jsonBytes: copyBytes(padded.subarray(4, 4 + length)),
    jsonLength: length,
  };
}

