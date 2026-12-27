import { BadRequestException, ConflictException } from '@nestjs/common';
import { E2eeDeviceStatus, Prisma } from '@prisma/client';
import { e2ee, ErrorCode } from '@semaphore-chat/shared';
import {
  chatNotEncryptedException,
  peopleNotReadyException,
  sessionNotOnDeviceException,
} from '@/e2ee/e2ee-chat.errors';
import { E2EE_APP_ROLE } from '@/e2ee/e2ee.constants';
import { newestRecord, wasDmEverEncrypted } from '@/e2ee/e2ee-dm.util';
import { lockNewestE2eeListsShared } from '@/e2ee/e2ee-lock.util';
import { keyStaleException } from '@/e2ee/e2ee.errors';
import { MAX_SEALED_REACTION_BYTES } from '../sealed.constants';

/** Where the fields start in a sealed message and in a sending key's header. */
const MESSAGE_ID_AT = 51;
const REVISION_AT = 67;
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
 * The outer checks of a sealed edit: size, version, kind, place, and that it
 * is this message's, this chat's and this author's, as for a post. Only one
 * that passes all of that and names another revision than `revision` is
 * stale.
 */
export function readSealedEdit(
  bytes: Uint8Array,
  {
    dmId,
    messageId,
    authorId,
    revision,
  }: {
    dmId: string;
    messageId: string;
    authorId: string;
    revision: number;
  },
): { kind: 'ok'; message: e2ee.Unopened } | { kind: 'stale' } {
  const read = e2ee.readMessageOuter(bytes, {
    kind: 'message',
    chat: e2ee.uuidToBytes(dmId) as e2ee.ChatId,
    message: e2ee.uuidToBytes(messageId) as e2ee.MessageId,
    // The revision it names, compared below. Too short to name one is
    // refused for its size.
    revision:
      bytes.length >= REVISION_AT + 4
        ? e2ee.readU32BE(bytes, REVISION_AT)
        : revision,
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
  if (read.revision !== revision) return { kind: 'stale' };
  return { kind: 'ok', message: read };
}

/**
 * The outer checks of a sealed reaction set: size (content at most 8,192
 * bytes), version, kind (reactions), place, and that it is this chat's, this
 * message's and this author's. Only one that passes all of that and names
 * another revision than `revision` is stale.
 */
export function readSealedReaction(
  bytes: Uint8Array,
  {
    dmId,
    messageId,
    authorId,
    revision,
  }: {
    dmId: string;
    messageId: string;
    authorId: string;
    revision: number;
  },
): { kind: 'ok'; reaction: e2ee.Unopened } | { kind: 'stale' } {
  if (bytes.length > MAX_SEALED_REACTION_BYTES) throw damaged();
  const read = e2ee.readMessageOuter(bytes, {
    kind: 'reactions',
    chat: e2ee.uuidToBytes(dmId) as e2ee.ChatId,
    message: e2ee.uuidToBytes(messageId) as e2ee.MessageId,
    revision:
      bytes.length >= REVISION_AT + 4
        ? e2ee.readU32BE(bytes, REVISION_AT)
        : revision,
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
  if (read.revision !== revision) return { kind: 'stale' };
  return { kind: 'ok', reaction: read };
}

/**
 * Whether the message is signed by the device it names, with that device's key;
 * false too if the author's list doesn't have it as an app device. The row
 * follows the list: it was written with it, from entries checked then. It
 * takes no lock: a post checks before its transaction, an edit inside its own.
 * Whether the key the message names is current is checked under a lock.
 */
export async function isSealedSignatureGood(
  db: Db,
  authorId: string,
  message: e2ee.Unopened,
): Promise<boolean> {
  const id = e2ee.bytesToUuid(message.device);
  if (id === null) return false;
  const device = await db.e2eeDevice.findFirst({
    where: {
      userId: authorId,
      id,
      role: E2EE_APP_ROLE,
      status: E2eeDeviceStatus.LISTED,
    },
    select: { signKey: true },
  });
  const key = device && e2ee.checkSignKey(device.signKey);
  if (!key?.ok) return false;
  const check = await e2ee.verifySignature(
    key.key,
    'message',
    message.bytes.subarray(0, -e2ee.MESSAGE_SIGNATURE),
    message.bytes.subarray(-e2ee.MESSAGE_SIGNATURE),
  );
  return check.ok;
}

/**
 * What a sealed message needs of the server, under the post's locks (the DM
 * row is held): both people's lists stay as they are, the chat has been
 * encrypted, the key it names is this chat's, this device's, and names the
 * newest heads and record, and the session stands on that device.
 */
export async function assertSealedKeyCurrent(
  tx: Db,
  {
    dmId,
    memberIds,
    authorId,
    sessionId,
    message,
    signatureGood,
  }: {
    dmId: string;
    memberIds: string[];
    authorId: string;
    sessionId: string | undefined;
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
  const onDevice =
    sessionId !== undefined &&
    (await tx.e2eeDevice.count({
      where: {
        userId: authorId,
        id: key.deviceId,
        sessionId,
        status: E2eeDeviceStatus.LISTED,
      },
    })) > 0;
  if (!onDevice) throw sessionNotOnDeviceException();
  if (!signatureGood) throw damaged();
}

/** Another message has this id already. */
export const sealedIdTaken = () =>
  new ConflictException('This message id was already used', {
    description: 'Conflict',
    errorCode: ErrorCode.NONCE_CONFLICT,
  });
