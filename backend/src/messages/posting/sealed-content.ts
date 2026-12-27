import { BadRequestException, ConflictException } from '@nestjs/common';
import { Prisma } from '@prisma/client';
import { e2ee, ErrorCode } from '@semaphore-chat/shared';
import {
  chatNotEncryptedException,
  peopleNotReadyException,
} from '@/e2ee/e2ee-chat.errors';
import { newestRecord, wasDmEverEncrypted } from '@/e2ee/e2ee-dm.util';
import { lockNewestE2eeListsShared } from '@/e2ee/e2ee-lock.util';
import { keyStaleException } from '@/e2ee/e2ee.errors';

/** Where the fields start in a sealed message and in a sending key's header. */
const MESSAGE_ID_AT = 51;
const HEADER_RECORD_AT = 82;
const HEADER_MEMBERS_AT = 120;
const HEADER_MEMBER_BYTES = 56;
const USER_BYTES = 16;

/** What a sealed message says about itself, outside its encryption. */
export interface SealedMessage {
  bytes: Uint8Array;
  /** The row's id, and the send's clientNonce. */
  id: string;
}

type Db = Prisma.TransactionClient;

const damaged = (message = 'This encrypted message is damaged') =>
  new BadRequestException(message);

/** The id a sealed message carries. Its other fields are checked later. */
export function readSealedId(bytes: Uint8Array): SealedMessage {
  const id = bytes.subarray(MESSAGE_ID_AT, MESSAGE_ID_AT + 16);
  const uuid = e2ee.isRandomUuid(id) ? e2ee.bytesToUuid(id) : null;
  if (uuid === null) throw damaged();
  return { bytes, id: uuid };
}

/**
 * The outer checks of a new sealed message: size, version, kind, place, and
 * that it is this chat's and this author's, at revision 0.
 */
export function readSealedMessage(
  { bytes, id }: SealedMessage,
  dmId: string,
  authorId: string,
): e2ee.Unopened {
  const read = e2ee.readMessageOuter(bytes, {
    kind: 'message',
    chat: e2ee.uuidToBytes(dmId) as e2ee.ChatId,
    message: e2ee.uuidToBytes(id) as e2ee.MessageId,
    revision: 0,
    rowAuthor: e2ee.userIdFromUuid(authorId),
    shownAuthor: null,
  });
  if ('outcome' in read) {
    throw damaged(
      read.outcome === 'tooNew'
        ? 'This message uses a newer version of the format'
        : undefined,
    );
  }
  return read;
}

/**
 * Whether the message is signed by the device it names, with that device's key
 * from the author's newest signed list; false too if the list doesn't have the
 * device. Done before the transaction: it takes no lock, and the list being
 * the newest is checked under one.
 */
export async function isSealedSignatureGood(
  db: Db,
  authorId: string,
  message: e2ee.Unopened,
): Promise<boolean> {
  const row = await db.e2eeDeviceList.findFirst({
    where: { userId: authorId },
    orderBy: { generation: 'desc' },
    select: { entries: true },
  });
  if (!row) return false;
  const list = await e2ee.readList(e2ee.userIdFromUuid(authorId)!, row.entries);
  if ('outcome' in list) return false;
  for (const active of list.active) {
    if (!e2ee.equal(await e2ee.deviceId(active.sign), message.device)) continue;
    const signed = message.bytes.subarray(0, -e2ee.MESSAGE_SIGNATURE);
    const signature = message.bytes.subarray(-e2ee.MESSAGE_SIGNATURE);
    const check = await e2ee.verifySignature(
      active.sign,
      'message',
      signed,
      signature,
    );
    return active.role === 'app' && check.ok;
  }
  return false;
}

/**
 * What a sealed message needs of the server, under the post's locks (the DM
 * row is held): both people's lists stay as they are, the chat has been
 * encrypted, and the key it names is this chat's, this device's, and names
 * the newest heads and record.
 */
export async function assertSealedKeyCurrent(
  tx: Db,
  {
    dmId,
    memberIds,
    authorId,
    message,
    signatureGood,
  }: {
    dmId: string;
    memberIds: string[];
    authorId: string;
    message: e2ee.Unopened;
    signatureGood: boolean;
  },
): Promise<void> {
  if (memberIds.length !== 2) throw peopleNotReadyException([]);
  await lockNewestE2eeListsShared(tx, memberIds);
  if (!(await wasDmEverEncrypted(tx, dmId))) throw chatNotEncryptedException();

  // Read after the locks: a list stored while they were taken shows here
  const heads = new Map<string, e2ee.Head>();
  for (const userId of memberIds) {
    const row = await tx.e2eeDeviceList.findFirst({
      where: { userId },
      orderBy: { generation: 'desc' },
      select: { head: true },
    });
    const head = row ? e2ee.readHead(row.head) : null;
    if (head) heads.set(userId, head);
  }
  const record = await newestRecord(tx, dmId);
  const stale = () =>
    keyStaleException(
      [...heads].map(([userId, head]) => ({ userId, head })),
      record?.number ?? 0,
    );

  // Held until the message is stored: the daily clean-up passes it over
  const keys = await tx.$queryRaw<
    {
      directMessageGroupId: string;
      userId: string;
      deviceId: string;
      header: Uint8Array;
    }[]
  >`
    SELECT "directMessageGroupId", "userId", "deviceId", "header"
    FROM "E2eeSendingKey"
    WHERE "keyRef" = ${Buffer.from(message.keyRef)}
    FOR KEY SHARE`;
  const key = keys.at(0);
  if (
    !key ||
    key.directMessageGroupId !== dmId ||
    key.userId !== authorId ||
    key.deviceId !== e2ee.bytesToUuid(message.device)
  ) {
    throw stale();
  }
  const header = key.header;
  const headsAsNamed = [0, 1].every((index) => {
    const at = HEADER_MEMBERS_AT + index * HEADER_MEMBER_BYTES;
    const userId = e2ee.bytesToUuid(header.subarray(at, at + USER_BYTES));
    const head = userId === null ? undefined : heads.get(userId);
    return (
      head !== undefined &&
      e2ee.equal(
        header.subarray(at + USER_BYTES, at + HEADER_MEMBER_BYTES),
        e2ee.headBytes(head),
      )
    );
  });
  const recordAsNamed =
    record !== null &&
    e2ee.readU32BE(header, HEADER_RECORD_AT) === record.number &&
    e2ee.equal(
      header.subarray(HEADER_RECORD_AT + 4, HEADER_RECORD_AT + 36),
      record.hash,
    );
  if (!headsAsNamed || !recordAsNamed) throw stale();
  if (!signatureGood) throw damaged();
}

/** Another message has this id already. */
export const sealedIdTaken = () =>
  new ConflictException('This message id was already used', {
    description: 'Conflict',
    errorCode: ErrorCode.NONCE_CONFLICT,
  });
