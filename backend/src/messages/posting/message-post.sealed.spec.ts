import { TestBed } from '@suites/unit';
import type { Mocked } from '@suites/doubles.jest';
import {
  BadRequestException,
  ForbiddenException,
  NotFoundException,
} from '@nestjs/common';
import { Prisma } from '@prisma/client';
import { randomBytes, randomUUID } from 'crypto';
import { e2ee, ErrorCode, ServerEvents } from '@semaphore-chat/shared';
import { DatabaseService } from '@/database/database.service';
import { ModerationService } from '@/moderation/moderation.service';
import { ReadReceiptsService } from '@/read-receipts/read-receipts.service';
import { PermissionsService } from '@/roles/permissions.service';
import { createMockDatabase, type MockDatabaseService } from '@/test-utils';
import {
  createDevice,
  createHeader,
  TestListBuilder,
  type TestDevice,
  type TestHeader,
  type TestList,
} from '../../../test/helpers/e2ee-list';
import { MessageDispatchService } from '../message-dispatch.service';
import { MessagePostService } from './message-post.service';
import type { MessagePost } from './post.types';

const ALICE = '11111111-1111-4111-8111-111111111111';
const BOB = '22222222-2222-4222-8222-222222222222';
const DM = '44444444-4444-4444-8444-444444444444';
const SESSION = '66666666-6666-4666-8666-666666666666';

type Db = MockDatabaseService & {
  messageNonceTombstone: { findUnique: jest.Mock };
};

const prismaError = (
  code: string,
  meta?: Record<string, unknown>,
): Prisma.PrismaClientKnownRequestError =>
  new Prisma.PrismaClientKnownRequestError(code, {
    code,
    clientVersion: 'test',
    meta,
  });

function rowFrom(data: Record<string, unknown>) {
  return {
    id: data.id ?? 'msg-1',
    channelId: data.channelId ?? null,
    directMessageGroupId: data.directMessageGroupId ?? null,
    parentMessageId: data.parentMessageId ?? null,
    authorId: data.authorId ?? null,
    webhookId: data.webhookId ?? null,
    clientNonce: data.clientNonce ?? null,
    spans: [],
    reactions: [],
    attachments: [],
    pendingAttachments: null,
    linkPreviews: null,
    replyCount: 0,
    lastReplyAt: null,
    pinned: false,
    pinnedAt: null,
    pinnedBy: null,
    sentAt: new Date(),
    editedAt: null,
    deletedAt: null,
    replyToId: null,
    replyToMessage: null,
    webhook: null,
    deletedBy: null,
    deletedByReason: null,
    sealed: data.sealed ?? null,
    sealedRevision: data.sealedRevision ?? null,
  };
}

describe('MessagePostService sealed messages', () => {
  let service: MessagePostService;
  let db: Db;
  let readReceipts: Mocked<ReadReceiptsService>;
  let dispatch: Mocked<MessageDispatchService>;
  let aliceDevice: TestDevice;
  let bobDevice: TestDevice;
  let aliceList: TestList;
  let bobList: TestList;
  let keyHeader: TestHeader;
  let messageId: string;
  let recordHash: Uint8Array;
  const state = {
    keyRows: [] as Array<{
      directMessageGroupId: string;
      userId: string;
      deviceId: string;
      header: Uint8Array;
    }>,
    missingUsers: new Set<string>(),
    dmExists: true,
    members: [ALICE, BOB],
    dmEncrypted: false,
    everEncrypted: true,
  };

  const makeSealed = (
    over: { signer?: TestDevice; chat?: string; id?: string } = {},
  ) => {
    const id = over.id ?? messageId;
    const chat = over.chat ?? DM;
    const prefix = e2ee.encodeMessagePrefix({
      kind: 'message',
      chat: e2ee.uuidToBytes(chat) as e2ee.ChatId,
      user: e2ee.userIdFromUuid(ALICE)!,
      device: e2ee.uuidToBytes(aliceDevice.id) as e2ee.DeviceId,
      message: e2ee.uuidToBytes(id) as e2ee.MessageId,
      revision: 0,
      keyRef: e2ee.hashFromBytes(keyHeader.keyRef)!,
      nonce: randomBytes(12),
    });
    const body = e2ee.concat(prefix, new Uint8Array(256 + 16));
    const signer = over.signer ?? aliceDevice;
    return {
      id,
      bytes: e2ee.concat(body, signer.signLabeled('message', body)),
    };
  };

  const sealedPost = (
    over: {
      bytes?: Uint8Array;
      to?: MessagePost['to'];
      by?: MessagePost['by'];
      clientNonce?: string;
    } = {},
  ): MessagePost => ({
    to: over.to ?? { directMessageGroupId: DM },
    by: over.by ?? { userId: ALICE, sessionId: SESSION },
    content: {
      kind: 'sealed',
      bytes: over.bytes ?? makeSealed().bytes,
      attachments: [],
    },
    clientNonce: over.clientNonce,
  });

  const flush = () => new Promise((resolve) => setImmediate(resolve));

  beforeEach(async () => {
    aliceDevice = createDevice();
    bobDevice = createDevice();
    aliceList = new TestListBuilder(ALICE, 100).first(aliceDevice).build();
    bobList = new TestListBuilder(BOB, 100).first(bobDevice).build();
    recordHash = new Uint8Array(32).fill(5);
    keyHeader = createHeader(aliceDevice, {
      dm: DM,
      user: ALICE,
      record: { number: 1, hash: recordHash },
      members: [
        { user: ALICE, head: aliceList.head },
        { user: BOB, head: bobList.head },
      ],
    });
    messageId = randomUUID();
    state.keyRows = [
      {
        directMessageGroupId: DM,
        userId: ALICE,
        deviceId: aliceDevice.id,
        header: keyHeader.bytes,
      },
    ];
    state.missingUsers = new Set();
    state.dmExists = true;
    state.members = [ALICE, BOB];
    state.dmEncrypted = false;
    state.everEncrypted = true;

    db = createMockDatabase() as Db;
    db.messageNonceTombstone = {
      findUnique: jest.fn().mockResolvedValue(null),
    };
    db.message.create.mockImplementation(
      ({ data }: { data: Record<string, unknown> }) =>
        Promise.resolve(rowFrom(data)),
    );
    db.message.findUnique.mockResolvedValue(null);
    db.directMessageGroupMember.findFirst.mockResolvedValue({ id: 'member' });
    db.directMessageGroupMember.findMany.mockImplementation(() =>
      Promise.resolve(state.members.map((userId) => ({ userId }))),
    );
    db.directMessageGroup.findUnique.mockImplementation(
      ({ select }: { select?: { id?: boolean } }) => {
        if (select?.id) {
          return Promise.resolve(state.dmExists ? { id: DM } : null);
        }
        return Promise.resolve({
          isGroup: false,
          members: state.members.map((userId) => ({ userId })),
        });
      },
    );
    db.userBlock.findFirst.mockResolvedValue(null);
    db.e2eeDevice.findFirst.mockResolvedValue({
      signKey: aliceDevice.signKey,
    });
    db.e2eeDevice.count.mockResolvedValue(1);
    db.e2eeDeviceList.findFirst.mockImplementation(
      ({ where }: { where: { userId: string } }) => {
        if (where.userId === ALICE) {
          return Promise.resolve({ head: aliceList.head });
        }
        if (where.userId === BOB) {
          return Promise.resolve({ head: bobList.head });
        }
        return Promise.resolve(null);
      },
    );
    db.dmEncryptionChange.findFirst.mockImplementation(
      ({
        where,
        select,
      }: {
        where: { kind?: number };
        select?: { hash?: boolean; encrypted?: boolean };
      }) => {
        if (select?.encrypted) {
          return Promise.resolve({ encrypted: state.dmEncrypted });
        }
        if (where.kind === 1) {
          return Promise.resolve(state.everEncrypted ? { number: 1n } : null);
        }
        if (select?.hash) {
          return Promise.resolve({ number: 1n, hash: recordHash });
        }
        return Promise.resolve(null);
      },
    );
    db.$queryRaw.mockImplementation(
      (sql: TemplateStringsArray, ...values: unknown[]) => {
        const text = sql.join('?');
        if (text.includes('"DirectMessageGroup"')) {
          return Promise.resolve([{ id: DM }]);
        }
        if (text.includes('FROM "User"')) {
          const id = values[0] as string;
          return Promise.resolve(state.missingUsers.has(id) ? [] : [{ id }]);
        }
        if (text.includes('"E2eeSendingKey"')) {
          return Promise.resolve(state.keyRows);
        }
        return Promise.resolve([{ id: 'row' }]);
      },
    );
    db.channel.findUnique.mockResolvedValue({ slowmodeSeconds: 0 });
    db.file.count.mockResolvedValue(0);

    const { unit, unitRef } = await TestBed.solitary(MessagePostService)
      .mock(DatabaseService)
      .final(db)
      .compile();
    service = unit;
    readReceipts = unitRef.get(ReadReceiptsService);
    dispatch = unitRef.get(MessageDispatchService);
    unitRef
      .get(PermissionsService)
      .userHasChannelActions.mockResolvedValue(true);
    unitRef.get(ModerationService).isUserTimedOut.mockResolvedValue({
      isTimedOut: false,
    });
    unitRef
      .get(ModerationService)
      .getCommunityIdFromChannel.mockResolvedValue('c1');
    dispatch.dispatch.mockResolvedValue(undefined);
    readReceipts.markAsRead.mockResolvedValue({
      channelId: null,
      directMessageGroupId: DM,
      lastReadMessageId: messageId,
      lastReadAt: new Date(),
    } as never);
  });

  afterEach(() => {
    jest.restoreAllMocks();
    jest.clearAllMocks();
  });

  it('stores a sealed DM message and announces it without link previews', async () => {
    const message = makeSealed();
    const post = sealedPost({ bytes: message.bytes });

    const dto = await service.post(post);
    await flush();

    expect(dto).toMatchObject({
      id: messageId,
      clientNonce: messageId,
      sealed: e2ee.bytesToBase64Url(message.bytes),
      spans: [{ text: 'Update Semaphore Chat to read this' }],
    });
    expect(db.message.create).toHaveBeenCalledWith(
      expect.objectContaining({
        data: expect.objectContaining({
          id: messageId,
          clientNonce: messageId,
          directMessageGroupId: DM,
          authorId: ALICE,
          sealed: expect.any(Uint8Array),
          sealedKeyRef: expect.any(Uint8Array),
          sealedRevision: 0,
          spans: { create: [] },
        }),
      }),
    );
    const created = db.message.create.mock.calls[0][0].data;
    expect(Buffer.from(created.sealed as Uint8Array)).toEqual(
      Buffer.from(message.bytes),
    );
    expect(Buffer.from(created.sealedKeyRef as Uint8Array)).toEqual(
      Buffer.from(keyHeader.keyRef),
    );
    expect(dispatch.dispatch).toHaveBeenCalledWith(
      expect.objectContaining({ id: messageId }),
      {
        room: 'dm:' + DM,
        event: ServerEvents.NEW_DM,
        notifications: true,
        linkPreviews: false,
      },
    );
    expect(readReceipts.markAsRead).toHaveBeenCalledWith(ALICE, {
      lastReadMessageId: messageId,
      directMessageGroupId: DM,
    });
  });

  it('accepts a matching clientNonce and refuses one that differs', async () => {
    const message = makeSealed();
    await expect(
      service.post(
        sealedPost({ bytes: message.bytes, clientNonce: messageId }),
      ),
    ).resolves.toMatchObject({ id: messageId });

    const error = await service
      .post(
        sealedPost({
          bytes: message.bytes,
          clientNonce: randomUUID(),
        }),
      )
      .catch((caught) => caught);
    expect(error).toBeInstanceOf(BadRequestException);
    expect(error.getResponse()).toMatchObject({
      errorCode: ErrorCode.VALIDATION_FAILED,
    });
    expect(db.message.create).toHaveBeenCalledTimes(1);
  });

  it('refuses a sealed message without a user or a DM, and a damaged outer message', async () => {
    await expect(
      service.post(
        sealedPost({
          by: { webhookId: 'hook-1' },
          to: { directMessageGroupId: DM },
        }),
      ),
    ).rejects.toMatchObject({
      response: { errorCode: ErrorCode.CHAT_NOT_ENCRYPTED },
    });

    await expect(
      service.post(
        sealedPost({
          to: { channelId: 'channel-1' },
        }),
      ),
    ).rejects.toMatchObject({
      response: { errorCode: ErrorCode.CHAT_NOT_ENCRYPTED },
    });

    const notRandomId = '00000000-0000-1000-8000-000000000000';
    const bytes = new Uint8Array(makeSealed().bytes);
    const uuid = e2ee.uuidToBytes(notRandomId)!;
    bytes.set(uuid, 51);
    await expect(service.post(sealedPost({ bytes }))).rejects.toBeInstanceOf(
      BadRequestException,
    );

    const otherChat = makeSealed({
      chat: '55555555-5555-4555-8555-555555555555',
    });
    await expect(
      service.post(sealedPost({ bytes: otherChat.bytes })),
    ).rejects.toThrow('This encrypted message is damaged');
    expect(db.message.create).not.toHaveBeenCalled();
  });

  it('refuses a sealed message whose signature or key is not good', async () => {
    const badlySigned = makeSealed({ signer: bobDevice });
    await expect(
      service.post(sealedPost({ bytes: badlySigned.bytes })),
    ).rejects.toThrow('This encrypted message is damaged');
    expect(db.message.create).not.toHaveBeenCalled();

    state.keyRows = [];
    await expect(service.post(sealedPost())).rejects.toMatchObject({
      response: { errorCode: ErrorCode.E2EE_KEY_STALE },
    });
  });

  it('refuses a sealed message when the author or another member is gone', async () => {
    state.missingUsers = new Set([ALICE]);
    await expect(service.post(sealedPost())).rejects.toBeInstanceOf(
      ForbiddenException,
    );

    state.missingUsers = new Set([BOB]);
    await expect(service.post(sealedPost())).rejects.toMatchObject({
      response: {
        errorCode: ErrorCode.E2EE_PEOPLE_NOT_READY,
        userIds: [],
      },
    });
    expect(db.message.create).not.toHaveBeenCalled();
  });

  it('refuses readable content in an encrypted DM', async () => {
    state.dmEncrypted = true;
    await expect(
      service.post({
        to: { directMessageGroupId: DM },
        by: { userId: ALICE, sessionId: SESSION },
        content: {
          kind: 'readable',
          spans: [{ type: 'PLAINTEXT', text: 'hello' }],
          attachments: [],
        },
      }),
    ).rejects.toMatchObject({
      response: { errorCode: ErrorCode.CHAT_ENCRYPTED },
    });
    expect(db.message.create).not.toHaveBeenCalled();
  });

  it('answers a taken message id with a nonce conflict', async () => {
    db.message.create.mockRejectedValueOnce(
      prismaError('P2002', { modelName: 'Message', target: ['id'] }),
    );
    const error = await service.post(sealedPost()).catch((caught) => caught);
    expect(error.getResponse()).toMatchObject({
      errorCode: ErrorCode.NONCE_CONFLICT,
    });
    expect(db.message.create).toHaveBeenCalledTimes(1);
  });

  it('checks the targets when a sealed insert loses a foreign key', async () => {
    const failure = prismaError('P2003');
    db.message.create.mockRejectedValueOnce(failure);
    await expect(service.post(sealedPost())).rejects.toBe(failure);

    db.message.create.mockRejectedValueOnce(failure);
    state.dmExists = false;
    await expect(service.post(sealedPost())).rejects.toBeInstanceOf(
      NotFoundException,
    );
  });
});
