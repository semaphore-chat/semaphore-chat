/**
 * Sealing and opening messages and reactions with AES-256-GCM under a
 * sending key, with the signature of the device that wrote the header.
 */
import { e2ee } from '@semaphore-chat/shared';
import type { SigningDeviceKey, SendingKey } from './keys';
import { signLabeled } from './keys';
import { drawBytes, type RandomSource } from './random';
import { refusedWrite, written, type ReadResult, type WriteResult } from './result';
import {
  aesGcmDecrypt,
  aesGcmEncrypt,
  importAesGcmKey,
  isOperationError,
} from './webcrypto';

export interface OpenedMessage {
  readonly author: e2ee.UserId;
  readonly device: e2ee.DeviceId;
  readonly content: e2ee.MessageContent;
  readonly jsonLength: number;
}

/** Seal a message or reactions under the sending key of `header`. */
export async function sealMessage(
  writer: SigningDeviceKey,
  header: e2ee.Header,
  key: SendingKey,
  message: e2ee.MessageId,
  revision: number,
  content: e2ee.MessageContent,
  random?: RandomSource,
): Promise<WriteResult<Uint8Array>> {
  if (!e2ee.equal(writer.public, header.writer)) {
    return refusedWrite('NotTheWriter');
  }
  if (!e2ee.equal(key.keyId, header.keyId)) return refusedWrite('WrongKey');
  if (content.kind === 'message' && !e2ee.isRandomUuid(message)) {
    return refusedWrite('MessageId');
  }
  if (!e2ee.withinMessageLimits(content)) return refusedWrite('Limits');
  const json = e2ee.encodeMessageContent(content);
  if (json === null) return refusedWrite('TooLong');
  // Read it back: never write what nobody can open.
  if (e2ee.isRefusal(e2ee.decodeMessageJson(content.kind, json))) {
    return refusedWrite('Limits');
  }
  const padded = e2ee.padMessageContent(json);
  if (padded === null) return refusedWrite('TooLong');
  const nonce = drawBytes(random, 12);
  const prefix = e2ee.encodeMessagePrefix({
    kind: content.kind,
    chat: header.chat,
    user: header.user,
    device: header.device,
    message,
    revision,
    keyRef: header.keyRef,
    nonce,
  });
  const ciphertext = await aesGcmEncrypt(
    await importAesGcmKey(key.bytes),
    nonce,
    e2ee.messageBodyAad(prefix),
    padded.padded,
  );
  const signedBody = e2ee.concat(prefix, ciphertext);
  const signature = await signLabeled(writer, 'message', signedBody);
  return written(e2ee.concat(signedBody, signature));
}

/** Read the outer part, check the header and signature, then open the content. */
export async function openMessage(
  bytes: Uint8Array,
  expected: e2ee.Expected,
  header: e2ee.Header,
  key: SendingKey,
): Promise<ReadResult<OpenedMessage>> {
  const outer = e2ee.readMessageOuter(bytes, expected);
  if ('outcome' in outer) return outer;
  const verified = await e2ee.verifyMessageOuter(outer, header, key.keyId);
  if ('outcome' in verified) return verified;
  let padded: Uint8Array;
  try {
    padded = await aesGcmDecrypt(
      await importAesGcmKey(key.bytes),
      outer.bytes.subarray(103, 115),
      e2ee.messageBodyAad(outer.bytes.subarray(0, 115)),
      outer.bytes.subarray(115, outer.bytes.length - 64),
    );
  } catch (error) {
    if (isOperationError(error)) {
      return e2ee.refused('damaged', 6, 'does not open');
    }
    throw error;
  }
  const framed = e2ee.readPaddedMessageContent(padded);
  if ('outcome' in framed) return framed;
  const content = e2ee.decodeMessageJson(outer.kind, framed.jsonBytes);
  if ('outcome' in content) return content;
  return {
    author: outer.author,
    device: outer.device,
    content,
    jsonLength: framed.jsonLength,
  };
}
