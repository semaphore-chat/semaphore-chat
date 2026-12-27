import { BadRequestException } from '@nestjs/common';
import { Prisma } from '@prisma/client';
import { randomBytes, randomUUID } from 'crypto';
import { e2ee, ErrorCode } from '@semaphore-chat/shared';
import { createMockDatabase, type MockDatabaseService } from '@/test-utils';
import {
  createDevice,
  createHeader,
  TestListBuilder,
  type TestDevice,
  type TestHeader,
  type TestList,
} from '../../../test/helpers/e2ee-list';
import {
  assertSealedKeyCurrent,
  isSealedSignatureGood,
  readSealedEdit,
  readSealedId,
  readSealedMessage,
  sealedIdTaken,
} from './sealed-content';

const ALICE = '11111111-1111-4111-8111-111111111111';
const BOB = '22222222-2222-4222-8222-222222222222';
const DM = '44444444-4444-4444-8444-444444444444';
const SESSION = '66666666-6666-4666-8666-666666666666';

interface MessageOver {
  chat?: string;
  author?: string;
  messageId?: string;
  revision?: number;
  keyRef?: Uint8Array;
  signed?: boolean;
}

function makeMessageBytes(
  device: TestDevice,
  over: MessageOver = {},
): { id: string; bytes: Uint8Array; unopened: e2ee.Unopened } {
  const id = over.messageId ?? randomUUID();
  const chatBytes = e2ee.uuidToBytes(over.chat ?? DM) as e2ee.ChatId;
  const authorBytes = e2ee.userIdFromUuid(over.author ?? ALICE)!;
  const keyRef = e2ee.hashFromBytes(over.keyRef ?? new Uint8Array(32).fill(4))!;
  const prefix = e2ee.encodeMessagePrefix({
    kind: 'message',
    chat: chatBytes,
    user: authorBytes,
    device: e2ee.uuidToBytes(device.id) as e2ee.DeviceId,
    message: e2ee.uuidToBytes(id) as e2ee.MessageId,
    revision: over.revision ?? 0,
    keyRef,
    nonce: randomBytes(12),
  });
  const body = e2ee.concat(prefix, new Uint8Array(256 + 16));
  const bytes =
    over.signed === false
      ? e2ee.concat(body, new Uint8Array(64))
      : e2ee.concat(body, device.signLabeled('message', body));
  const read = e2ee.readMessageOuter(bytes, {
    kind: 'message',
    chat: chatBytes,
    message: e2ee.uuidToBytes(id) as e2ee.MessageId,
    revision: over.revision ?? 0,
    rowAuthor: authorBytes,
    shownAuthor: null,
  });
  if ('outcome' in read) throw new Error('test message did not read');
  return { id, bytes, unopened: read };
}

describe('sealed content checks', () => {
  let aliceDevice: TestDevice;
  let bobDevice: TestDevice;
  let aliceList: TestList;
  let bobList: TestList;
  let tx: MockDatabaseService;
  let keyHeader: TestHeader;
  let recordHash: Uint8Array;

  beforeEach(() => {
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

    tx = createMockDatabase();
    tx.e2eeDeviceList.findFirst.mockImplementation(
      ({ where }: { where: { userId: string } }) => {
        if (where.userId === ALICE)
          return Promise.resolve({ head: aliceList.head });
        if (where.userId === BOB)
          return Promise.resolve({ head: bobList.head });
        return Promise.resolve(null);
      },
    );
    tx.dmEncryptionChange.findFirst.mockImplementation(
      ({
        where,
        select,
      }: {
        where: { kind?: number };
        select?: { hash?: boolean };
      }) => {
        if (where.kind === 1) return Promise.resolve({ number: 1n });
        if (select?.hash) {
          return Promise.resolve({ number: 1n, hash: recordHash });
        }
        return Promise.resolve(null);
      },
    );
    tx.e2eeDevice.count.mockResolvedValue(1);
    tx.$queryRaw.mockImplementation((sql: TemplateStringsArray) => {
      const text = sql.join('?');
      if (text.includes('"E2eeSendingKey"')) {
        return Promise.resolve([
          {
            directMessageGroupId: DM,
            userId: ALICE,
            deviceId: aliceDevice.id,
            header: keyHeader.bytes,
          },
        ]);
      }
      return Promise.resolve([]);
    });
  });

  const unopenedFor = (over: MessageOver = {}) =>
    makeMessageBytes(aliceDevice, {
      keyRef: keyHeader.keyRef,
      ...over,
    }).unopened;

  const assertCurrent = (
    message: e2ee.Unopened,
    over: {
      memberIds?: string[];
      authorId?: string;
      sessionId?: string | undefined;
      signatureGood?: boolean;
    } = {},
  ) =>
    assertSealedKeyCurrent(tx as unknown as Prisma.TransactionClient, {
      dmId: DM,
      memberIds: over.memberIds ?? [ALICE, BOB],
      authorId: over.authorId ?? ALICE,
      sessionId: 'sessionId' in over ? over.sessionId : SESSION,
      message,
      signatureGood: over.signatureGood ?? true,
    });

  it('reads the random message id it carries', () => {
    const id = randomUUID();
    const bytes = new Uint8Array(451);
    bytes.set(e2ee.uuidToBytes(id)!, 51);
    expect(readSealedId(bytes)).toEqual({ bytes, id });

    const notRandom = Uint8Array.from(bytes);
    notRandom.fill(0, 51, 67);
    expect(() => readSealedId(notRandom)).toThrow(
      'This encrypted message is damaged',
    );
  });

  it('reads a message outer header for its chat and author', () => {
    const made = makeMessageBytes(aliceDevice);
    const read = readSealedMessage(
      { bytes: made.bytes, id: made.id },
      DM,
      ALICE,
    );
    expect(read).toMatchObject({
      chat: e2ee.uuidToBytes(DM),
      revision: 0,
    });

    const tooNew = Uint8Array.from(made.bytes);
    tooNew[0] = 2;
    expect(() =>
      readSealedMessage({ bytes: tooNew, id: made.id }, DM, ALICE),
    ).toThrow('This message uses a newer version of the format');

    const otherChat = makeMessageBytes(aliceDevice, {
      chat: '55555555-5555-4555-8555-555555555555',
    });
    expect(() =>
      readSealedMessage(
        { bytes: otherChat.bytes, id: otherChat.id },
        DM,
        ALICE,
      ),
    ).toThrow('This encrypted message is damaged');
  });

  it('reads a sealed edit for its row and revision, and refuses other bytes', () => {
    const made = makeMessageBytes(aliceDevice, { revision: 2 });
    const read = readSealedEdit(made.bytes, {
      dmId: DM,
      messageId: made.id,
      authorId: ALICE,
      revision: 2,
    });
    expect(read).toMatchObject({
      kind: 'ok',
      message: { revision: 2, chat: e2ee.uuidToBytes(DM) },
    });

    const expected = {
      dmId: DM,
      messageId: made.id,
      authorId: ALICE,
      revision: 2,
    };
    for (const revision of [0, 1, 3]) {
      const other = makeMessageBytes(aliceDevice, {
        revision,
        messageId: made.id,
      });
      expect(readSealedEdit(other.bytes, expected)).toEqual({ kind: 'stale' });
    }
    const elsewhere = [
      makeMessageBytes(aliceDevice, { revision: 2, messageId: randomUUID() }),
      makeMessageBytes(aliceDevice, {
        revision: 2,
        messageId: made.id,
        chat: '55555555-5555-4555-8555-555555555555',
      }),
      makeMessageBytes(aliceDevice, {
        revision: 2,
        messageId: made.id,
        author: BOB,
      }),
    ];
    for (const other of elsewhere) {
      expect(() => readSealedEdit(other.bytes, expected)).toThrow(
        'This encrypted message is damaged',
      );
    }
    expect(() => readSealedEdit(new Uint8Array([1, 1]), expected)).toThrow(
      'This encrypted message is damaged',
    );

    const tooNew = Uint8Array.from(made.bytes);
    tooNew[0] = 2;
    expect(() =>
      readSealedEdit(tooNew, {
        dmId: DM,
        messageId: made.id,
        authorId: ALICE,
        revision: 2,
      }),
    ).toThrow('This message uses a newer version of the format');
    expect(() =>
      readSealedEdit(made.bytes.subarray(1), {
        dmId: DM,
        messageId: made.id,
        authorId: ALICE,
        revision: 2,
      }),
    ).toThrow('This encrypted message is damaged');
  });

  it('checks the signature with the author device key', async () => {
    const db = createMockDatabase();
    const good = makeMessageBytes(aliceDevice);
    db.e2eeDevice.findFirst.mockResolvedValue({
      signKey: aliceDevice.signKey,
    });

    await expect(
      isSealedSignatureGood(
        db as unknown as Prisma.TransactionClient,
        ALICE,
        good.unopened,
      ),
    ).resolves.toBe(true);
    expect(db.e2eeDevice.findFirst).toHaveBeenCalledWith({
      where: {
        userId: ALICE,
        id: aliceDevice.id,
        role: 1,
        status: 'LISTED',
      },
      select: { signKey: true },
    });

    const tampered = Uint8Array.from(good.bytes);
    tampered[tampered.length - 1] ^= 1;
    await expect(
      isSealedSignatureGood(db as unknown as Prisma.TransactionClient, ALICE, {
        ...good.unopened,
        bytes: tampered,
      }),
    ).resolves.toBe(false);

    db.e2eeDevice.findFirst.mockResolvedValue(null);
    await expect(
      isSealedSignatureGood(
        db as unknown as Prisma.TransactionClient,
        ALICE,
        good.unopened,
      ),
    ).resolves.toBe(false);

    db.e2eeDevice.findFirst.mockResolvedValue({
      signKey: new Uint8Array(32),
    });
    await expect(
      isSealedSignatureGood(
        db as unknown as Prisma.TransactionClient,
        ALICE,
        good.unopened,
      ),
    ).resolves.toBe(false);

    // A device id that is not 16 bytes cannot be looked up.
    const shortDevice = {
      ...good.unopened,
      device: new Uint8Array(15),
    } as unknown as e2ee.Unopened;
    db.e2eeDevice.findFirst.mockClear();
    await expect(
      isSealedSignatureGood(
        db as unknown as Prisma.TransactionClient,
        ALICE,
        shortDevice,
      ),
    ).resolves.toBe(false);
    expect(db.e2eeDevice.findFirst).not.toHaveBeenCalled();
  });

  it('accepts a current key of the author on the session device', async () => {
    const message = unopenedFor();
    await expect(assertCurrent(message)).resolves.toBeUndefined();
  });

  it('refuses a chat that is not two people or was never encrypted', async () => {
    const message = unopenedFor();
    await expect(
      assertCurrent(message, { memberIds: [ALICE] }),
    ).rejects.toMatchObject({
      response: { errorCode: ErrorCode.E2EE_PEOPLE_NOT_READY, userIds: [] },
    });

    tx.dmEncryptionChange.findFirst.mockImplementation(
      ({
        where,
        select,
      }: {
        where: { kind?: number };
        select?: { hash?: boolean };
      }) => {
        if (where.kind === 1) return Promise.resolve(null);
        if (select?.hash)
          return Promise.resolve({ number: 1n, hash: recordHash });
        return Promise.resolve(null);
      },
    );
    await expect(assertCurrent(message)).rejects.toMatchObject({
      response: { errorCode: ErrorCode.CHAT_NOT_ENCRYPTED },
    });
  });

  it('answers stale when the key is missing or belongs elsewhere', async () => {
    const message = unopenedFor();
    const expectStale = (error: unknown) => {
      expect(
        (error as { getResponse: () => unknown }).getResponse(),
      ).toMatchObject({
        errorCode: ErrorCode.E2EE_KEY_STALE,
        recordNumber: 1,
        heads: [
          { userId: ALICE, head: e2ee.bytesToBase64Url(aliceList.head) },
          { userId: BOB, head: e2ee.bytesToBase64Url(bobList.head) },
        ],
      });
    };

    tx.$queryRaw.mockImplementation((sql: TemplateStringsArray) =>
      Promise.resolve(sql.join('?').includes('"E2eeSendingKey"') ? [] : []),
    );
    expectStale(await assertCurrent(message).catch((caught) => caught));

    const wrongRows = [
      {
        directMessageGroupId: '55555555-5555-4555-8555-555555555555',
        userId: ALICE,
        deviceId: aliceDevice.id,
        header: keyHeader.bytes,
      },
      {
        directMessageGroupId: DM,
        userId: BOB,
        deviceId: aliceDevice.id,
        header: keyHeader.bytes,
      },
      {
        directMessageGroupId: DM,
        userId: ALICE,
        deviceId: bobDevice.id,
        header: keyHeader.bytes,
      },
    ];
    for (const row of wrongRows) {
      tx.$queryRaw.mockImplementation((sql: TemplateStringsArray) =>
        Promise.resolve(
          sql.join('?').includes('"E2eeSendingKey"') ? [row] : [],
        ),
      );
      expectStale(await assertCurrent(message).catch((caught) => caught));
    }
  });

  it('answers stale when the header names other heads than the lists', async () => {
    const otherHead = e2ee.concat(
      e2ee.writeU32BE(999),
      e2ee.writeU32BE(1),
      new Uint8Array(32).fill(7),
    );
    const oldHeader = createHeader(aliceDevice, {
      dm: DM,
      user: ALICE,
      record: { number: 1, hash: recordHash },
      members: [
        { user: ALICE, head: otherHead },
        { user: BOB, head: bobList.head },
      ],
    });
    tx.$queryRaw.mockImplementation((sql: TemplateStringsArray) =>
      Promise.resolve(
        sql.join('?').includes('"E2eeSendingKey"')
          ? [
              {
                directMessageGroupId: DM,
                userId: ALICE,
                deviceId: aliceDevice.id,
                header: oldHeader.bytes,
              },
            ]
          : [],
      ),
    );
    const message = unopenedFor({ keyRef: oldHeader.keyRef });
    await expect(assertCurrent(message)).rejects.toMatchObject({
      response: { errorCode: ErrorCode.E2EE_KEY_STALE },
    });

    // A member with no stored head is not as named either.
    tx.e2eeDeviceList.findFirst.mockImplementation(
      ({ where }: { where: { userId: string } }) =>
        Promise.resolve(
          where.userId === ALICE ? { head: aliceList.head } : null,
        ),
    );
    tx.$queryRaw.mockImplementation((sql: TemplateStringsArray) =>
      Promise.resolve(
        sql.join('?').includes('"E2eeSendingKey"')
          ? [
              {
                directMessageGroupId: DM,
                userId: ALICE,
                deviceId: aliceDevice.id,
                header: keyHeader.bytes,
              },
            ]
          : [],
      ),
    );
    await expect(assertCurrent(unopenedFor())).rejects.toMatchObject({
      response: { errorCode: ErrorCode.E2EE_KEY_STALE },
    });
  });

  it('answers stale when the newest record is missing or differs', async () => {
    const message = unopenedFor();
    const newest = (row: { number: bigint; hash: Uint8Array } | null) =>
      tx.dmEncryptionChange.findFirst.mockImplementation(
        ({
          where,
          select,
        }: {
          where: { kind?: number };
          select?: { hash?: boolean };
        }) => {
          if (where.kind === 1) return Promise.resolve({ number: 1n });
          if (select?.hash) return Promise.resolve(row);
          return Promise.resolve(null);
        },
      );

    newest(null);
    await expect(assertCurrent(message)).rejects.toMatchObject({
      response: { errorCode: ErrorCode.E2EE_KEY_STALE, recordNumber: 0 },
    });

    newest({ number: 2n, hash: recordHash });
    await expect(assertCurrent(message)).rejects.toMatchObject({
      response: { errorCode: ErrorCode.E2EE_KEY_STALE, recordNumber: 2 },
    });

    newest({ number: 1n, hash: new Uint8Array(32).fill(9) });
    await expect(assertCurrent(message)).rejects.toMatchObject({
      response: { errorCode: ErrorCode.E2EE_KEY_STALE, recordNumber: 1 },
    });
  });

  it('refuses a session that is not on the key device and a bad signature', async () => {
    const message = unopenedFor();
    await expect(
      assertCurrent(message, { sessionId: undefined }),
    ).rejects.toMatchObject({
      message: 'The session does not stand on a device of the caller list',
    });

    tx.e2eeDevice.count.mockResolvedValue(0);
    await expect(assertCurrent(message)).rejects.toMatchObject({
      message: 'The session does not stand on a device of the caller list',
    });

    tx.e2eeDevice.count.mockResolvedValue(1);
    await expect(
      assertCurrent(message, { signatureGood: false }),
    ).rejects.toBeInstanceOf(BadRequestException);
  });

  it('answers a taken message id with a nonce conflict', () => {
    const error = sealedIdTaken();
    expect(error.getResponse()).toMatchObject({
      errorCode: ErrorCode.NONCE_CONFLICT,
    });
  });
});
