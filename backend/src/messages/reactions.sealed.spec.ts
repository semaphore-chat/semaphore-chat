import { TestBed } from '@suites/unit';
import {
  BadRequestException,
  ForbiddenException,
  NotFoundException,
} from '@nestjs/common';
import { randomBytes } from 'crypto';
import { e2ee, ErrorCode } from '@semaphore-chat/shared';
import { DatabaseService } from '@/database/database.service';
import { createMockDatabase, type MockDatabaseService } from '@/test-utils';
import {
  createDevice,
  createHeader,
  createSealedMessage,
  createSealedReaction,
  TestListBuilder,
  type TestDevice,
  type TestHeader,
  type TestList,
} from '../../test/helpers/e2ee-list';
import { ReactionsService } from './reactions.service';

const ALICE = '11111111-1111-4111-8111-111111111111';
const BOB = '22222222-2222-4222-8222-222222222222';
const CAROL = '33333333-3333-4333-8333-333333333333';
const DM = '44444444-4444-4444-8444-444444444444';
const SESSION = '66666666-6666-4666-8666-666666666666';
const MESSAGE = '77777777-7777-4777-8777-777777777777';

const b64 = (bytes: Uint8Array) => e2ee.bytesToBase64Url(bytes);

describe('ReactionsService sealed reactions', () => {
  let service: ReactionsService;
  let db: MockDatabaseService;
  let aliceDevice: TestDevice;
  let bobDevice: TestDevice;
  let aliceList: TestList;
  let bobList: TestList;
  let keyHeader: TestHeader;
  const state = {
    members: [ALICE, BOB],
    encrypted: true,
    everEncrypted: true,
    dmLocked: true,
    missingUsers: new Set<string>(),
    keyRows: [] as Array<{
      directMessageGroupId: string;
      userId: string;
      deviceId: string;
      header: Uint8Array;
    }>,
    message: {
      directMessageGroupId: DM as string | null,
      deletedAt: null as Date | null,
    },
    stored: null as { sealed: Uint8Array; revision: number } | null,
  };

  const recordHash = new Uint8Array(32).fill(5);

  const reactionBytes = (
    over: {
      revision?: number;
      chat?: string;
      messageId?: string;
      author?: string;
      signer?: TestDevice;
    } = {},
  ) =>
    createSealedReaction({
      messageId: over.messageId ?? MESSAGE,
      dm: over.chat ?? DM,
      user: over.author ?? ALICE,
      writer: aliceDevice,
      ...(over.signer ? { signer: over.signer } : {}),
      header: keyHeader,
      revision: over.revision ?? 0,
      emoji: ['👍', '🎉'],
      nonce: randomBytes(12),
    });

  beforeEach(async () => {
    aliceDevice = createDevice();
    bobDevice = createDevice();
    aliceList = new TestListBuilder(ALICE, 100).first(aliceDevice).build();
    bobList = new TestListBuilder(BOB, 100).first(bobDevice).build();
    keyHeader = createHeader(aliceDevice, {
      dm: DM,
      user: ALICE,
      record: { number: 1, hash: recordHash },
      members: [
        { user: ALICE, head: aliceList.head },
        { user: BOB, head: bobList.head },
      ],
    });
    state.members = [ALICE, BOB];
    state.encrypted = true;
    state.everEncrypted = true;
    state.dmLocked = true;
    state.missingUsers = new Set();
    state.keyRows = [
      {
        directMessageGroupId: DM,
        userId: ALICE,
        deviceId: aliceDevice.id,
        header: keyHeader.bytes,
      },
    ];
    state.message = { directMessageGroupId: DM, deletedAt: null };
    state.stored = null;

    db = createMockDatabase();
    db.message.findUnique.mockImplementation(() =>
      Promise.resolve(state.message),
    );
    db.directMessageGroupMember.findMany.mockImplementation(() =>
      Promise.resolve(state.members.map((userId) => ({ userId }))),
    );
    db.directMessageGroupMember.findUnique.mockResolvedValue({
      id: 'member',
    });
    db.directMessageGroup.findUnique.mockResolvedValue({
      isGroup: false,
      members: state.members.map((userId) => ({ userId })),
    });
    db.userBlock.findFirst.mockResolvedValue(null);
    db.e2eeDevice.findFirst.mockImplementation(
      ({ where }: { where: { id: string } }) =>
        Promise.resolve(
          where.id === aliceDevice.id ? { signKey: aliceDevice.signKey } : null,
        ),
    );
    db.e2eeDevice.count.mockResolvedValue(1);
    db.e2eeDeviceList.findFirst.mockImplementation(
      ({ where }: { where: { userId: string } }) =>
        Promise.resolve(
          where.userId === ALICE
            ? { head: aliceList.head }
            : where.userId === BOB
              ? { head: bobList.head }
              : null,
        ),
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
        return Promise.resolve([{ id: 'row' }]);
      },
    );
    db.messageSealedReaction.findUnique.mockImplementation(() =>
      Promise.resolve(state.stored),
    );
    db.messageSealedReaction.upsert.mockImplementation(
      ({
        create,
        update,
      }: {
        create: Record<string, unknown>;
        update: Record<string, unknown>;
      }) => Promise.resolve({ ...create, ...update }),
    );

    const { unit } = await TestBed.solitary(ReactionsService)
      .mock(DatabaseService)
      .final(db)
      .compile();
    service = unit;
  });

  const put = (
    bytes: Uint8Array,
    over: { user?: string; session?: string | undefined } = {},
  ) =>
    service.setSealedReaction(
      MESSAGE,
      over.user ?? ALICE,
      b64(bytes),
      'session' in over ? over.session : SESSION,
    );

  it('stores a new whole set at revision 0 and its key', async () => {
    const bytes = reactionBytes();
    const result = await put(bytes);
    expect(result).toEqual({
      messageId: MESSAGE,
      directMessageGroupId: DM,
      reaction: { userId: ALICE, sealed: b64(bytes), revision: 0 },
      changed: true,
    });
    expect(db.messageSealedReaction.upsert).toHaveBeenCalledWith({
      where: { messageId_userId: { messageId: MESSAGE, userId: ALICE } },
      create: {
        messageId: MESSAGE,
        userId: ALICE,
        sealed: bytes,
        keyRef: keyHeader.keyRef,
        revision: 0,
      },
      update: {
        sealed: bytes,
        keyRef: keyHeader.keyRef,
        revision: 0,
      },
    });
  });

  it('answers the stored set again for the same bytes without changing it', async () => {
    const bytes = reactionBytes();
    state.stored = { sealed: bytes, revision: 0 };
    const result = await put(bytes);
    expect(result).toMatchObject({
      changed: false,
      reaction: { userId: ALICE, sealed: b64(bytes), revision: 0 },
    });
    expect(db.messageSealedReaction.upsert).not.toHaveBeenCalled();
  });

  it('takes the next revision for a changed or emptied set', async () => {
    const first = reactionBytes();
    state.stored = { sealed: first, revision: 0 };
    const next = reactionBytes({ revision: 1 });
    const result = await put(next);
    expect(result).toMatchObject({
      changed: true,
      reaction: { userId: ALICE, sealed: b64(next), revision: 1 },
    });
  });

  it('answers another revision with the stored set and revision', async () => {
    const stored = reactionBytes();
    state.stored = { sealed: stored, revision: 0 };
    const error = await put(reactionBytes({ revision: 2 })).catch(
      (caught) => caught,
    );
    expect(error.getResponse()).toMatchObject({
      errorCode: ErrorCode.E2EE_REVISION_STALE,
      sealed: b64(stored),
      revision: 0,
    });

    state.stored = null;
    const firstError = await put(reactionBytes({ revision: 1 })).catch(
      (caught) => caught,
    );
    expect(firstError.getResponse()).toMatchObject({
      errorCode: ErrorCode.E2EE_REVISION_STALE,
      sealed: null,
      revision: 0,
    });
  });

  it('refuses a new set in an unencrypted chat, but still changes an existing row', async () => {
    state.encrypted = false;
    await expect(put(reactionBytes())).rejects.toMatchObject({
      response: { errorCode: ErrorCode.CHAT_NOT_ENCRYPTED },
    });

    const stored = reactionBytes();
    state.stored = { sealed: stored, revision: 0 };
    await expect(put(reactionBytes({ revision: 1 }))).resolves.toMatchObject({
      changed: true,
      reaction: { revision: 1 },
    });
  });

  it('refuses a message that is gone, not a DM, or written by no one in the DM', async () => {
    state.message = { directMessageGroupId: DM, deletedAt: new Date() };
    await expect(put(reactionBytes())).rejects.toBeInstanceOf(
      NotFoundException,
    );
    state.message = { directMessageGroupId: null, deletedAt: null };
    await expect(put(reactionBytes())).rejects.toMatchObject({
      response: { errorCode: ErrorCode.CHAT_NOT_ENCRYPTED },
    });
    state.message = { directMessageGroupId: DM, deletedAt: null };
    state.members = [BOB, CAROL];
    await expect(put(reactionBytes())).rejects.toBeInstanceOf(
      ForbiddenException,
    );
    state.members = [ALICE, BOB, CAROL];
    await expect(put(reactionBytes())).rejects.toMatchObject({
      response: { errorCode: ErrorCode.E2EE_PEOPLE_NOT_READY },
    });
    state.members = [ALICE, BOB];
    state.dmLocked = false;
    await expect(put(reactionBytes())).rejects.toBeInstanceOf(
      NotFoundException,
    );
  });

  it('refuses blocked people and a missing other account', async () => {
    db.userBlock.findFirst.mockResolvedValue({ id: 'block-1' });
    await expect(put(reactionBytes())).rejects.toMatchObject({
      response: { errorCode: ErrorCode.DM_BLOCKED },
    });
    db.userBlock.findFirst.mockResolvedValue(null);
    state.missingUsers = new Set([BOB]);
    await expect(put(reactionBytes())).rejects.toMatchObject({
      response: { errorCode: ErrorCode.E2EE_PEOPLE_NOT_READY },
    });
    state.missingUsers = new Set([ALICE]);
    await expect(put(reactionBytes())).rejects.toBeInstanceOf(
      ForbiddenException,
    );
  });

  it('refuses bad bytes, another kind, a bad signer, a stale key and a wrong session', async () => {
    await expect(
      service.setSealedReaction(MESSAGE, ALICE, '***', SESSION),
    ).rejects.toBeInstanceOf(BadRequestException);

    await expect(
      put(
        createSealedMessage({
          id: MESSAGE,
          dm: DM,
          user: ALICE,
          writer: aliceDevice,
          header: keyHeader,
          revision: 0,
          body: { spans: [{ type: 'PLAINTEXT', text: 'x' }] },
        }),
      ),
    ).rejects.toBeInstanceOf(BadRequestException);

    await expect(
      put(reactionBytes({ signer: bobDevice })),
    ).rejects.toBeInstanceOf(BadRequestException);

    state.keyRows = [];
    await expect(put(reactionBytes())).rejects.toMatchObject({
      response: { errorCode: ErrorCode.E2EE_KEY_STALE },
    });
    state.keyRows = [
      {
        directMessageGroupId: DM,
        userId: ALICE,
        deviceId: aliceDevice.id,
        header: keyHeader.bytes,
      },
    ];

    db.e2eeDevice.count.mockResolvedValue(0);
    await expect(put(reactionBytes())).rejects.toBeInstanceOf(
      BadRequestException,
    );
    db.e2eeDevice.count.mockResolvedValue(1);
  });
});
