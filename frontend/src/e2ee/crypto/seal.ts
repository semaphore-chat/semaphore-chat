/**
 * Sending keys and their seals: making a header, sealing the key to one
 * active device, and opening a seal with the device's own key.
 */
import { e2ee } from '@semaphore-chat/shared';
import { hpkeOpenSuite1, hpkeSealSuite1 } from './hpke';
import {
  sendingKeyFromBytes,
  signLabeled,
  type SendingKey,
  type SealingDeviceKey,
  type SigningDeviceKey,
} from './keys';
import { drawBytes, type RandomSource } from './random';
import { refusedWrite, written, type ReadResult, type WriteResult } from './result';

export interface HeaderInput {
  readonly user: e2ee.UserId;
  readonly chat: e2ee.ChatId;
  readonly record: e2ee.HeaderRecord;
  readonly members: readonly e2ee.Member[];
  readonly extension: Uint8Array;
}

export interface CreatedHeader {
  readonly key: SendingKey;
  readonly header: Uint8Array;
}

/** Make a new sending key and its header, sorted by member id. */
export async function createHeader(
  writer: SigningDeviceKey,
  input: HeaderInput,
  random?: RandomSource,
): Promise<WriteResult<CreatedHeader>> {
  if (input.members.length !== 2) return refusedWrite('Members');
  // Every input is copied before the first await.
  const extension = e2ee.copyBytes(input.extension);
  const user = e2ee.copyBytes(input.user) as e2ee.UserId;
  const chat = e2ee.copyBytes(input.chat) as e2ee.ChatId;
  const record = {
    number: input.record.number,
    hash: e2ee.copyBytes(input.record.hash) as e2ee.Hash,
  };
  const device = e2ee.copyBytes(writer.deviceId) as e2ee.DeviceId;
  const members = [...input.members]
    .map((member) => ({
      user: e2ee.copyBytes(member.user) as e2ee.UserId,
      head: {
        generation: member.head.generation,
        number: member.head.number,
        hash: e2ee.copyBytes(member.head.hash) as e2ee.Hash,
      },
    }))
    .sort((a, b) => e2ee.compareBytes(a.user, b.user));
  if (
    e2ee.equal(members[0].user, members[1].user) ||
    !members.some((member) => e2ee.equal(member.user, user))
  ) {
    return refusedWrite('Members');
  }
  if (record.number === 0) return refusedWrite('RecordNumber');
  if (extension.length > e2ee.MAX_EXTENSION) return refusedWrite('Extension');
  const key = await sendingKeyFromBytes(drawBytes(random, 32));
  const body = e2ee.encodeHeaderBody({
    chat,
    user,
    device,
    keyId: key.keyId,
    record,
    members,
    extension,
  });
  const signature = await signLabeled(writer, 'sending key', body);
  return written({ key, header: e2ee.concat(body, signature) });
}

/** Seal the sending key of `header` to an active device of a member's list. */
export async function sealKey(
  header: e2ee.HeaderOuter,
  key: SendingKey,
  list: e2ee.DeviceList,
  device: e2ee.DeviceId,
  random?: RandomSource,
): Promise<WriteResult<Uint8Array>> {
  if (!e2ee.equal(key.keyId, header.keyId)) return refusedWrite('WrongKey');
  if (
    !header.members.some((member) => e2ee.equal(member.user, list.user))
  ) {
    return refusedWrite('NotAMember');
  }
  // Every input is copied before the first await.
  const wanted = e2ee.copyBytes(device);
  const aad = e2ee.concat(header.keyRef, wanted);
  const keyBytes = key.bytes;
  const candidates = list.active.map((one) => ({
    sign: e2ee.copyBytes(one.sign) as e2ee.SignKey,
    seal: e2ee.copyBytes(one.seal) as e2ee.SealKey,
  }));
  let sealKeyBytes: e2ee.SealKey | null = null;
  for (const candidate of candidates) {
    if (e2ee.equal(await e2ee.deviceId(candidate.sign), wanted)) {
      sealKeyBytes = candidate.seal;
      break;
    }
  }
  if (sealKeyBytes === null) return refusedWrite('NotActive');
  const sealed = await hpkeSealSuite1(
    random,
    sealKeyBytes,
    e2ee.labelBytes('sealed key'),
    aad,
    keyBytes,
  );
  return written(e2ee.encodeSeal(sealed.enc, sealed.ciphertext));
}

/** Open the sending key sealed to `device`. Anything refused is a bad seal. */
export async function openSeal(
  sealed: Uint8Array,
  header: e2ee.HeaderOuter,
  device: e2ee.DeviceId,
  secret: SealingDeviceKey,
): Promise<ReadResult<SendingKey>> {
  const outer = e2ee.readSealOuter(sealed);
  if ('outcome' in outer) return outer;
  const aad = e2ee.concat(header.keyRef, device);
  const content = await hpkeOpenSuite1(
    secret.key,
    secret.public,
    outer.enc,
    e2ee.labelBytes('sealed key'),
    aad,
    outer.ciphertext,
  );
  if (content === null) return e2ee.refused('damaged', 3, 'does not open');
  if (content.length !== 32) {
    return e2ee.refused('damaged', 4, 'content length is wrong');
  }
  const key = await sendingKeyFromBytes(content);
  if (!e2ee.equal(key.keyId, header.keyId)) {
    return e2ee.refused('damaged', 4, 'not the key the header names');
  }
  return key;
}
