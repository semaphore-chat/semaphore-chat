import { TestBed } from '@suites/unit';
import {
  BadRequestException,
  ForbiddenException,
  NotFoundException,
} from '@nestjs/common';
import { randomBytes, randomUUID } from 'crypto';
import { e2ee, ErrorCode } from '@semaphore-chat/shared';
import { DatabaseService } from '@/database/database.service';
import { createMockDatabase, type MockDatabaseService } from '@/test-utils';
import {
  createDevice,
  createHeader,
  TestListBuilder,
  type TestDevice,
  type TestHeader,
  type TestList,
} from '../../test/helpers/e2ee-list';
import { MessagesService } from './messages.service';

const ALICE = '11111111-1111-4111-8111-111111111111';
const BOB = '22222222-2222-4222-8222-222222222222';
const DM = '44444444-4444-4444-8444-444444444444';
const SESSION = '66666666-6666-4666-8666-666666666666';
const MESSAGE = '77777777-7777-4777-8777-777777777777';

function messageRow(over: Record<string, unknown> = {}) {
  return {
    id: MESSAGE,
    channelId: null,
    directMessageGroupId: DM,
    authorId: ALICE,
    parentMessageId: null,
    replyToId: null,
    replyToMessage: null,
    webhookId: null,
    webhook: null,
    clientNonce: MESSAGE,
    spans: [],
    reactions: [],
    attachments: [],
    pendingAttachments: 0,
    linkPreviews: null,
    replyCount: 0,
    lastReplyAt: null,
    pinned: false,
    pinnedAt: null,
    pinnedBy: null,
    sentAt: new Date(),
    editedAt: null,
    deletedAt: null,
    deletedBy: null,
    deletedByReason: null,
    searchText: null,
    sealed: Uint8Array.from([1, 2, 3]),
    sealedKeyRef: Uint8Array.from(new Array(32).fill(1)),
    sealedRevision: 0,
    ...over,
  };
}

describe('MessagesService sealed edits', () => {
  let service: MessagesService;
  let db: MockDatabaseService;
  let aliceDevice: TestDevice;
  let bobDevice: TestDevice;
  let aliceList: TestList;
  let bobList: TestList;
  let keyHeader: TestHeader;
  let recordHash: Uint8Array;
  const state = {
    keyRows: [] as Array<{
      directMessageGroupId: string;
      userId: string;
      deviceId: string;
      header: Uint8Array;
    }>,
    missingUsers: new Set<string>(),
    dmLocked: true,
    members: [ALICE, BOB],
    everEncrypted: true,
    encrypted: false,
  };

  const makeSealed = (
    over: {
      revision?: number;
      id?: string;
      chat?: string;
      author?: string;
      signer?: TestDevice;
      size?: number;
    } = {},
  ) => {
    const id = over.id ?? MESSAGE;
    const prefix = e2ee.encodeMessagePrefix({
      kind: 'message',
      chat: e2ee.uuidToBytes(over.chat ?? DM) as e2ee.ChatId,
      user: e2ee.userIdFromUuid(over.author ?? ALICE)!,
      device: e2ee.uuidToBytes(aliceDevice.id) as e2ee.DeviceId,
      message: e2ee.uuidToBytes(id) as e2ee.MessageId,
      revision: over.revision ?? 1,
      keyRef: e2ee.hashFromBytes(keyHeader.keyRef)!,
      nonce: randomBytes(12),
    });
    const body = e2ee.concat(prefix, new Uint8Array(over.size ?? 256 + 16));
    const signer = over.signer ?? aliceDevice;
    return e2ee.concat(body, signer.signLabeled('message', body));
  };

  const b64 = (bytes: Uint8Array) => e2ee.bytesToBase64Url(bytes);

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
    state.keyRows = [
      {
        directMessageGroupId: DM,
        userId: ALICE,
        deviceId: aliceDevice.id,
        header: keyHeader.bytes,
      },
    ];
    state.missingUsers = new Set();
    state.dmLocked = true;
    state.members = [ALICE, BOB];
    state.everEncrypted = true;
    state.encrypted = false;

    db = createMockDatabase();
    db.message.findUnique.mockResolvedValue(messageRow());
    db.message.findUniqueOrThrow.mockResolvedValue(
      messageRow({ sealed: makeSealed(), sealedRevision: 1 }),
    );
    db.message.update.mockImplementation(
      ({ data }: { data: Record<string, unknown> }) =>
        Promise.resolve(
          messageRow({
            ...data,
            editedAt: data.editedAt ?? null,
          }),
        ),
    );
    db.directMessageGroupMember.findMany.mockImplementation(() =>
      Promise.resolve(state.members.map((userId) => ({ userId }))),
    );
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
          return Promise.resolve({ encrypted: state.encrypted });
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
          return Promise.resolve(state.dmLocked ? [{ id: DM }] : []);
        }
        if (text.includes('FROM "User"')) {
          const id = values[0] as string;
          return Promise.resolve(state.missingUsers.has(id) ? [] : [{ id }]);
        }
        if (text.includes('"E2eeSendingKey"')) {
          return Promise.resolve(state.keyRows);
        }
        return Promise.resolve([]);
      },
    );

    const { unit } = await TestBed.solitary(MessagesService)
      .mock(DatabaseService)
      .final(db)
      .compile();
    service = unit;
  });

  const edit = (
    sealed: Uint8Array | string,
    over: { editor?: string; session?: string } = {},
  ) =>
    service
      .updateSealed(
        MESSAGE,
        { sealed: typeof sealed === 'string' ? sealed : b64(sealed) },
        'session' in over ? over.session : SESSION,
        over.editor ?? ALICE,
      )
      .then((result) => result.message);

  it('takes the DM row first, writes only the sealed fields, and answers the new revision', async () => {
    const stored = messageRow();
    db.message.findUnique.mockResolvedValue(stored);
    const bytes = makeSealed({ revision: 1 });

    const dto = await edit(bytes);

    expect(dto).toMatchObject({
      id: MESSAGE,
      sealed: b64(bytes),
      revision: 1,
    });
    expect(dto.editedAt).toEqual(expect.any(String));
    const { data } = db.message.update.mock.calls[0][0];
    expect(Object.keys(data).sort()).toEqual([
      'editedAt',
      'sealed',
      'sealedKeyRef',
      'sealedRevision',
    ]);
    expect(data.sealedRevision).toBe(1);
    expect(db.messageSpan.createMany).not.toHaveBeenCalled();
    const calls = db.$queryRaw.mock.calls.map((args) =>
      (args[0] as TemplateStringsArray).join('?'),
    );
    const dmLock = calls.findIndex((text) =>
      text.includes('"DirectMessageGroup"'),
    );
    const messageLock = calls.findIndex((text) =>
      text.includes('FROM "Message"'),
    );
    expect(dmLock).toBeGreaterThanOrEqual(0);
    expect(messageLock).toBeGreaterThan(dmLock);
  });

  it('returns the stored message for a repeated identical edit', async () => {
    const bytes = makeSealed({ revision: 1 });
    const stored = messageRow({ sealed: bytes, sealedRevision: 1 });
    db.message.findUnique.mockResolvedValue(stored);
    db.message.findUniqueOrThrow.mockResolvedValue(stored);

    const dto = await edit(bytes);

    expect(dto).toMatchObject({ sealed: b64(bytes), revision: 1 });
    expect(db.message.update).not.toHaveBeenCalled();
  });

  it('says whether an edit changed anything', async () => {
    const bytes = makeSealed({ revision: 1 });
    const run = () =>
      service.updateSealed(MESSAGE, { sealed: b64(bytes) }, SESSION, ALICE);
    await expect(run()).resolves.toMatchObject({ changed: true });

    const stored = messageRow({ sealed: bytes, sealedRevision: 1 });
    db.message.findUnique.mockResolvedValue(stored);
    db.message.findUniqueOrThrow.mockResolvedValue(stored);
    await expect(run()).resolves.toMatchObject({ changed: false });
  });

  it('refuses bytes of another message, chat or author as damaged', async () => {
    db.message.findUnique.mockResolvedValue(messageRow());
    const candidates = [
      makeSealed({ revision: 1, id: randomUUID() }),
      makeSealed({ revision: 1, chat: randomUUID() }),
      makeSealed({ revision: 1, author: BOB }),
      makeSealed({ revision: 2, id: randomUUID() }),
    ];
    for (const bytes of candidates) {
      await expect(edit(bytes)).rejects.toBeInstanceOf(BadRequestException);
    }
    expect(db.message.update).not.toHaveBeenCalled();
  });

  it('answers E2EE_REVISION_STALE with the stored message for another revision', async () => {
    const stored = messageRow();
    db.message.findUnique.mockResolvedValue(stored);
    const candidates = [
      makeSealed({ revision: 2 }),
      makeSealed({ revision: 0 }),
    ];
    for (const bytes of candidates) {
      const error = await edit(bytes).catch((caught) => caught);
      expect(error).toBeInstanceOf(Error);
      expect(error.getResponse()).toMatchObject({
        errorCode: ErrorCode.E2EE_REVISION_STALE,
        sealed: b64(stored.sealed),
        revision: 0,
      });
    }
    expect(db.message.update).not.toHaveBeenCalled();
  });

  it('refuses damaged, too-new and wrongly signed bytes', async () => {
    db.message.findUnique.mockResolvedValue(messageRow());
    const valid = makeSealed({ revision: 1 });
    const tooNew = Uint8Array.from(valid);
    tooNew[0] = 2;
    await expect(edit(tooNew)).rejects.toMatchObject({
      message: 'This message uses a newer version of the format',
    });
    await expect(
      edit(makeSealed({ revision: 1, size: 300 })),
    ).rejects.toBeInstanceOf(BadRequestException);
    await expect(
      edit(makeSealed({ revision: 1, signer: bobDevice })),
    ).rejects.toBeInstanceOf(BadRequestException);
    await expect(edit('***')).rejects.toBeInstanceOf(BadRequestException);
    expect(db.message.update).not.toHaveBeenCalled();
  });

  it('refuses a key that is missing, stale or on another device', async () => {
    db.message.findUnique.mockResolvedValue(messageRow());
    const bytes = makeSealed({ revision: 1 });

    state.keyRows = [];
    await expect(edit(bytes)).rejects.toMatchObject({
      response: { errorCode: ErrorCode.E2EE_KEY_STALE },
    });

    state.keyRows = [
      {
        directMessageGroupId: '55555555-5555-4555-8555-555555555555',
        userId: ALICE,
        deviceId: aliceDevice.id,
        header: keyHeader.bytes,
      },
    ];
    await expect(edit(bytes)).rejects.toMatchObject({
      response: { errorCode: ErrorCode.E2EE_KEY_STALE },
    });

    state.keyRows = [
      {
        directMessageGroupId: DM,
        userId: BOB,
        deviceId: aliceDevice.id,
        header: keyHeader.bytes,
      },
    ];
    await expect(edit(bytes)).rejects.toMatchObject({
      response: { errorCode: ErrorCode.E2EE_KEY_STALE },
    });

    state.keyRows = [
      {
        directMessageGroupId: DM,
        userId: ALICE,
        deviceId: bobDevice.id,
        header: keyHeader.bytes,
      },
    ];
    await expect(edit(bytes)).rejects.toMatchObject({
      response: { errorCode: ErrorCode.E2EE_KEY_STALE },
    });
    expect(db.message.update).not.toHaveBeenCalled();
  });

  it('refuses a key whose heads or record moved, and a session on another device', async () => {
    db.message.findUnique.mockResolvedValue(messageRow());
    const bytes = makeSealed({ revision: 1 });
    db.dmEncryptionChange.findFirst.mockImplementation(
      ({
        where,
        select,
      }: {
        where: { kind?: number };
        select?: { hash?: boolean; encrypted?: boolean };
      }) => {
        if (where.kind === 1) return Promise.resolve({ number: 1n });
        if (select?.hash) {
          return Promise.resolve({ number: 2n, hash: recordHash });
        }
        return Promise.resolve(null);
      },
    );
    await expect(edit(bytes)).rejects.toMatchObject({
      response: { errorCode: ErrorCode.E2EE_KEY_STALE },
    });

    db.dmEncryptionChange.findFirst.mockImplementation(
      ({
        where,
        select,
      }: {
        where: { kind?: number };
        select?: { hash?: boolean; encrypted?: boolean };
      }) => {
        if (where.kind === 1) return Promise.resolve({ number: 1n });
        if (select?.hash) {
          return Promise.resolve({ number: 1n, hash: recordHash });
        }
        return Promise.resolve(null);
      },
    );
    db.e2eeDevice.count.mockResolvedValueOnce(0);
    await expect(edit(bytes)).rejects.toMatchObject({
      message: 'The session does not stand on a device of the caller list',
    });
  });

  it('refuses a chat never encrypted, not two people, or with a gone account', async () => {
    db.message.findUnique.mockResolvedValue(messageRow());
    const bytes = makeSealed({ revision: 1 });

    state.everEncrypted = false;
    await expect(edit(bytes)).rejects.toMatchObject({
      response: { errorCode: ErrorCode.CHAT_NOT_ENCRYPTED },
    });
    state.everEncrypted = true;

    state.members = [ALICE];
    await expect(edit(bytes)).rejects.toMatchObject({
      response: { errorCode: ErrorCode.E2EE_PEOPLE_NOT_READY },
    });
    state.members = [ALICE, BOB];

    state.missingUsers = new Set([BOB]);
    await expect(edit(bytes)).rejects.toMatchObject({
      response: { errorCode: ErrorCode.E2EE_PEOPLE_NOT_READY },
    });
    state.missingUsers = new Set([ALICE]);
    await expect(edit(bytes)).rejects.toBeInstanceOf(ForbiddenException);
    state.missingUsers = new Set();
    expect(db.message.update).not.toHaveBeenCalled();
  });

  it('refuses a sealed edit of a readable message, and readable fields beside it', async () => {
    db.message.findUnique.mockResolvedValue(
      messageRow({ sealed: null, sealedKeyRef: null, sealedRevision: null }),
    );
    await expect(edit(makeSealed({ revision: 1 }))).rejects.toMatchObject({
      response: { errorCode: ErrorCode.CHAT_NOT_ENCRYPTED },
    });

    await expect(
      service.updateSealed(
        MESSAGE,
        {
          sealed: b64(makeSealed({ revision: 1 })),
          spans: [{ type: 'PLAINTEXT', text: 'x' }],
        },
        SESSION,
        ALICE,
      ),
    ).rejects.toMatchObject({
      response: { errorCode: ErrorCode.VALIDATION_FAILED },
    });
    await expect(
      service.updateSealed(
        MESSAGE,
        { sealed: b64(makeSealed({ revision: 1 })), pendingAttachments: 1 },
        SESSION,
        ALICE,
      ),
    ).rejects.toMatchObject({
      response: { errorCode: ErrorCode.VALIDATION_FAILED },
    });
  });

  it('refuses another editor, a row that changed under the lock, or a missing row', async () => {
    db.message.findUnique.mockResolvedValue(messageRow());
    await expect(
      edit(makeSealed({ revision: 1 }), { editor: BOB }),
    ).rejects.toBeInstanceOf(ForbiddenException);

    db.message.findUnique
      .mockResolvedValueOnce(messageRow())
      .mockResolvedValueOnce(null);
    await expect(edit(makeSealed({ revision: 1 }))).rejects.toBeInstanceOf(
      NotFoundException,
    );

    db.message.findUnique
      .mockResolvedValueOnce(messageRow())
      .mockResolvedValueOnce(
        messageRow({ sealed: null, sealedKeyRef: null, sealedRevision: null }),
      );
    await expect(edit(makeSealed({ revision: 1 }))).rejects.toMatchObject({
      response: { errorCode: ErrorCode.CHAT_NOT_ENCRYPTED },
    });

    db.message.findUnique
      .mockResolvedValueOnce(messageRow())
      .mockResolvedValueOnce(messageRow({ authorId: null }));
    await expect(edit(makeSealed({ revision: 1 }))).rejects.toMatchObject({
      response: { errorCode: ErrorCode.CHAT_NOT_ENCRYPTED },
    });

    db.message.findUnique
      .mockResolvedValueOnce(messageRow())
      .mockResolvedValueOnce(messageRow({ authorId: BOB }));
    await expect(edit(makeSealed({ revision: 1 }))).rejects.toBeInstanceOf(
      ForbiddenException,
    );

    state.dmLocked = false;
    db.message.findUnique.mockResolvedValue(messageRow());
    await expect(edit(makeSealed({ revision: 1 }))).rejects.toBeInstanceOf(
      NotFoundException,
    );
  });

  it('refuses a sealed edit after the chat was turned off only on key checks', async () => {
    db.message.findUnique.mockResolvedValue(messageRow());
    state.encrypted = false;
    const bytes = makeSealed({ revision: 1 });
    await expect(edit(bytes)).resolves.toMatchObject({
      sealed: b64(bytes),
      revision: 1,
    });
  });

  describe('sealed edits with attachments', () => {
    const editWithAttachments = (bytes: Uint8Array, attachments?: unknown) =>
      service.updateSealed(
        MESSAGE,
        {
          sealed: b64(bytes),
          ...(attachments === undefined
            ? {}
            : { attachments: attachments as string[] }),
        },
        SESSION,
        ALICE,
      );

    it('keeps files when the list is left out', async () => {
      db.message.findUnique.mockResolvedValue(messageRow());
      await expect(
        editWithAttachments(makeSealed({ revision: 1 })),
      ).resolves.toMatchObject({ changed: true });
      expect(db.messageAttachment.findMany).not.toHaveBeenCalled();
      expect(db.messageAttachment.deleteMany).not.toHaveBeenCalled();
    });

    it('releases the files a subset leaves out', async () => {
      db.message.findUnique.mockResolvedValue(messageRow());
      db.messageAttachment.findMany.mockResolvedValue([
        { fileId: 'f1' },
        { fileId: 'f2' },
      ]);
      db.message.update.mockResolvedValue(messageRow({ sealedRevision: 1 }));
      await expect(
        editWithAttachments(makeSealed({ revision: 1 }), ['f1']),
      ).resolves.toMatchObject({ changed: true });
      expect(db.messageAttachment.deleteMany).toHaveBeenCalledWith({
        where: { messageId: MESSAGE, fileId: { in: ['f2'] } },
      });
      const locked = db.$queryRaw.mock.calls
        .map((args) => (args[0] as TemplateStringsArray).join('?'))
        .some((text) => text.includes('"File"'));
      expect(locked).toBe(true);
    });

    it('adds no file, takes no non-list and releases nothing on a stale revision', async () => {
      db.message.findUnique.mockResolvedValue(messageRow());
      db.messageAttachment.findMany.mockResolvedValue([{ fileId: 'f1' }]);

      await expect(
        editWithAttachments(makeSealed({ revision: 1 }), ['f1', 'f2']),
      ).rejects.toMatchObject({
        response: { errorCode: ErrorCode.FILE_NOT_OWNED },
      });
      await expect(
        editWithAttachments(makeSealed({ revision: 1 }), 'f1'),
      ).rejects.toBeInstanceOf(BadRequestException);
      await expect(
        editWithAttachments(makeSealed({ revision: 2 }), []),
      ).rejects.toMatchObject({
        response: { errorCode: ErrorCode.E2EE_REVISION_STALE },
      });
      expect(db.messageAttachment.deleteMany).not.toHaveBeenCalled();
      expect(db.message.update).not.toHaveBeenCalled();
    });

    it('applies a list on a repeated identical edit without announcing it', async () => {
      const bytes = makeSealed({ revision: 1 });
      const stored = messageRow({ sealed: bytes, sealedRevision: 1 });
      db.message.findUnique.mockResolvedValue(stored);
      db.message.findUniqueOrThrow.mockResolvedValue(stored);
      db.messageAttachment.findMany.mockResolvedValue([
        { fileId: 'f1' },
        { fileId: 'f2' },
      ]);

      await expect(editWithAttachments(bytes, ['f1'])).resolves.toMatchObject({
        changed: false,
      });
      expect(db.messageAttachment.deleteMany).toHaveBeenCalledWith({
        where: { messageId: MESSAGE, fileId: { in: ['f2'] } },
      });
      expect(db.message.update).not.toHaveBeenCalled();
    });
  });

  describe('readable edits in DMs', () => {
    beforeEach(() => {
      db.message.findUnique.mockResolvedValue(
        messageRow({
          sealed: null,
          sealedKeyRef: null,
          sealedRevision: null,
          spans: [
            {
              id: 's1',
              messageId: MESSAGE,
              position: 0,
              type: 'PLAINTEXT',
              text: 'old',
              userId: null,
              specialKind: null,
              communityId: null,
              channelId: null,
              aliasId: null,
              emojiId: null,
              bold: null,
              italic: null,
              strikethrough: null,
              code: null,
            },
          ],
        }),
      );
      db.message.update.mockResolvedValue(
        messageRow({ sealed: null, sealedKeyRef: null, sealedRevision: null }),
      );
      db.messageAttachment.findMany.mockResolvedValue([]);
      db.messageAttachment.deleteMany.mockResolvedValue({ count: 0 });
    });

    it('locks the DM row before the message row and writes the edit', async () => {
      await expect(
        service.update(MESSAGE, { attachments: [] }),
      ).resolves.toBeDefined();
      const calls = db.$queryRaw.mock.calls.map((args) =>
        (args[0] as TemplateStringsArray).join('?'),
      );
      const dmLock = calls.findIndex((text) =>
        text.includes('"DirectMessageGroup"'),
      );
      const messageLock = calls.findIndex((text) =>
        text.includes('FROM "Message"'),
      );
      expect(dmLock).toBeGreaterThanOrEqual(0);
      expect(messageLock).toBeGreaterThan(dmLock);
      expect(db.message.update).toHaveBeenCalled();
    });

    it('refuses a readable edit once the DM is encrypted', async () => {
      state.encrypted = true;
      await expect(
        service.update(MESSAGE, { spans: [{ type: 'PLAINTEXT', text: 'x' }] }),
      ).rejects.toMatchObject({
        response: { errorCode: ErrorCode.CHAT_ENCRYPTED },
      });
      expect(db.message.update).not.toHaveBeenCalled();
    });

    it('refuses a readable edit of a sealed message under its own text', async () => {
      const sealedRow = messageRow();
      db.message.findUnique.mockResolvedValue(sealedRow);
      await expect(
        service.update(MESSAGE, { attachments: [] }),
      ).rejects.toMatchObject({
        response: {
          errorCode: ErrorCode.CHAT_ENCRYPTED,
          message: "Encrypted messages can't be edited.",
        },
      });
    });

    it('answers 404 when the row or DM is gone after the locks', async () => {
      db.message.findUnique
        .mockResolvedValueOnce(
          messageRow({
            sealed: null,
            sealedKeyRef: null,
            sealedRevision: null,
          }),
        )
        .mockResolvedValueOnce(null);
      await expect(
        service.update(MESSAGE, { attachments: [] }),
      ).rejects.toBeInstanceOf(NotFoundException);

      state.dmLocked = false;
      await expect(
        service.update(MESSAGE, { attachments: [] }),
      ).rejects.toBeInstanceOf(NotFoundException);
    });
  });

  describe('attachments to a DM message', () => {
    const attachmentRow = (over: Record<string, unknown> = {}) =>
      messageRow({
        sealed: null,
        sealedKeyRef: null,
        sealedRevision: null,
        pendingAttachments: 1,
        ...over,
      });

    it('refuses a file once the DM is encrypted or the message is sealed', async () => {
      db.message.findUnique.mockResolvedValue(attachmentRow());
      state.encrypted = true;
      await expect(
        service.addAttachment(MESSAGE, 'file-1'),
      ).rejects.toMatchObject({
        response: { errorCode: ErrorCode.CHAT_ENCRYPTED },
      });
      state.encrypted = false;
      db.message.findUnique
        .mockResolvedValueOnce(attachmentRow())
        .mockResolvedValueOnce(messageRow());
      await expect(
        service.addAttachment(MESSAGE, 'file-1'),
      ).rejects.toMatchObject({
        response: {
          errorCode: ErrorCode.CHAT_ENCRYPTED,
          message: "Encrypted messages can't be edited.",
        },
      });
    });

    it('answers 404 when the row or DM is gone', async () => {
      db.message.findUnique
        .mockResolvedValueOnce(attachmentRow())
        .mockResolvedValueOnce(null);
      await expect(
        service.addAttachment(MESSAGE, 'file-1'),
      ).rejects.toBeInstanceOf(NotFoundException);
      state.dmLocked = false;
      db.message.findUnique.mockResolvedValue(attachmentRow());
      await expect(
        service.addAttachment(MESSAGE, 'file-1'),
      ).rejects.toBeInstanceOf(NotFoundException);
    });
  });
});
