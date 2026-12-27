import {
  BadRequestException,
  HttpException,
  NotFoundException,
} from '@nestjs/common';
import { E2eeDeviceStatus } from '@prisma/client';
import { randomBytes } from 'crypto';
import { e2ee, ErrorCode, ServerEvents } from '@semaphore-chat/shared';
import { RoomName } from '@/common/utils/room-name.util';
import { DatabaseService } from '@/database/database.service';
import { createMockDatabase, type MockDatabaseService } from '@/test-utils';
import {
  b64,
  createDevice,
  createRecord,
  TestListBuilder,
  type TestDevice,
  type TestList,
} from '../../test/helpers/e2ee-list';
import { E2eeRecordsService } from './e2ee-records.service';
import { E2EE_MAX_RECORDS } from './e2ee.constants';

const ALICE = '11111111-1111-4111-8111-111111111111';
const BOB = '22222222-2222-4222-8222-222222222222';
const CAROL = '33333333-3333-4333-8333-333333333333';
const DM = '44444444-4444-4444-8444-444444444444';
const SESSION = '66666666-6666-4666-8666-666666666666';
const DAY_MS = 24 * 60 * 60 * 1000;

interface DeviceRow {
  id: string;
  userId: string;
  sessionId: string;
  role: number;
  status: E2eeDeviceStatus;
  lastUsedAt: Date | null;
  signKey: Uint8Array;
}

interface ListRow {
  id: string;
  userId: string;
  generation: bigint;
  entries: Uint8Array;
  number: bigint;
  head: Uint8Array;
  identity: Uint8Array;
}

interface ChangeRow {
  id: string;
  directMessageGroupId: string;
  number: bigint;
  kind: number;
  userId: string;
  encrypted: boolean;
  bytes: Uint8Array;
  hash: Uint8Array;
  createdAt: Date;
}

interface RecordValue {
  number: number;
  bytes: Uint8Array;
  hash: Uint8Array;
}

function listRow(list: TestList): ListRow {
  return {
    id: `list-${list.userId}-${list.generation}`,
    userId: list.userId,
    generation: BigInt(list.generation),
    entries: Uint8Array.from(list.bytes),
    number: BigInt(list.number),
    head: Uint8Array.from(list.head),
    identity: Uint8Array.from(list.identity),
  };
}

function headOf(seed: number): Uint8Array {
  return e2ee.concat(
    e2ee.writeU32BE(100),
    e2ee.writeU32BE(1),
    new Uint8Array(32).fill(seed),
  );
}

function errorCodeOf(error: unknown): string | undefined {
  return (error as { response?: { errorCode?: string } }).response?.errorCode;
}

describe('E2eeRecordsService', () => {
  let db: MockDatabaseService;
  let service: E2eeRecordsService;
  let aliceDevice: TestDevice;
  let bobDevice: TestDevice;
  let bobList: TestList;
  let websocket: { sendToRooms: jest.Mock };
  let settings: { getSettings: jest.Mock };
  const state = {
    members: [ALICE, BOB] as string[],
    isGroup: false,
    dmExists: true,
    dmLockExists: true,
    encryptedDms: true,
    usersMissing: new Set<string>(),
    block: null as { id: string } | null,
    devices: [] as DeviceRow[],
    lists: [] as ListRow[],
    rows: [] as ChangeRow[],
  };

  const addDevice = (
    userId: string,
    device: TestDevice,
    over: Partial<DeviceRow> = {},
  ) => {
    const row: DeviceRow = {
      id: device.id,
      userId,
      sessionId: SESSION,
      role: 1,
      status: E2eeDeviceStatus.LISTED,
      lastUsedAt: new Date(),
      signKey: device.signKey,
      ...over,
    };
    state.devices.push(row);
    return row;
  };

  const addList = (list: TestList) => {
    state.lists.push(listRow(list));
    return list;
  };

  const record = (
    device: TestDevice,
    userId: string,
    kind: 1 | 2,
    number: number,
    previousHash: Uint8Array,
  ): RecordValue => {
    const made = createRecord(device, {
      dm: DM,
      user: userId,
      number,
      previousHash,
      kind,
      members: kind === 1 ? [ALICE, BOB] : [],
    });
    return { number, bytes: made.bytes, hash: made.hash };
  };

  const nextRecord = (
    device: TestDevice,
    userId: string,
    kind: 1 | 2,
    over: { number?: number; previousHash?: Uint8Array } = {},
  ): RecordValue => {
    const last = state.rows.at(-1);
    return record(
      device,
      userId,
      kind,
      over.number ?? (last ? Number(last.number) + 1 : 1),
      over.previousHash ??
        (last ? Uint8Array.from(last.hash) : new Uint8Array(32)),
    );
  };

  const post = (
    callerId: string,
    records: RecordValue[],
    over: { sessionId?: string; dmId?: string } = {},
  ) =>
    service.postRecords(
      callerId,
      over.sessionId ?? SESSION,
      over.dmId ?? DM,
      records.map((item) => b64(item.bytes)),
    );

  const filler = (from: number, to: number) => {
    for (let number = from; number <= to; number++) {
      state.rows.push({
        id: `filler-${number}`,
        directMessageGroupId: DM,
        number: BigInt(number),
        kind: 1,
        userId: ALICE,
        encrypted: true,
        bytes: Uint8Array.from(randomBytes(187)),
        hash: Uint8Array.from(randomBytes(32)),
        createdAt: new Date(Date.now() - 2 * DAY_MS),
      });
    }
  };

  /** The answer that carries `records`, stored as the first rows. */
  const log = (records: string[]) => ({
    records,
    times: state.rows
      .slice(0, records.length)
      .map((row) => row.createdAt.toISOString()),
  });

  beforeEach(() => {
    const dbMock = createMockDatabase();
    db = dbMock;
    state.members = [ALICE, BOB];
    state.isGroup = false;
    state.dmExists = true;
    state.dmLockExists = true;
    state.encryptedDms = true;
    state.usersMissing = new Set();
    state.block = null;
    state.devices = [];
    state.lists = [];
    state.rows = [];

    aliceDevice = createDevice();
    bobDevice = createDevice();
    addList(new TestListBuilder(ALICE, 100).first(aliceDevice).build());
    bobList = addList(new TestListBuilder(BOB, 100).first(bobDevice).build());
    addDevice(ALICE, aliceDevice);
    addDevice(BOB, bobDevice);

    db.directMessageGroup.findUnique.mockImplementation(
      ({ where }: { where: { id: string } }) => {
        if (!state.dmExists || where.id !== DM) {
          return Promise.resolve(null);
        }
        return Promise.resolve({
          isGroup: state.isGroup,
          members: state.members.map((userId) => ({ userId })),
        });
      },
    );
    db.dmEncryptionChange.findMany.mockImplementation(() =>
      Promise.resolve(
        [...state.rows].sort((a, b) => Number(a.number) - Number(b.number)),
      ),
    );
    db.dmEncryptionChange.count.mockImplementation(
      ({
        where,
      }: {
        where: {
          directMessageGroupId: string;
          userId?: string;
          createdAt?: { gt?: Date };
        };
      }) => {
        const count = state.rows.filter(
          (row) =>
            row.directMessageGroupId === where.directMessageGroupId &&
            (where.userId === undefined || row.userId === where.userId) &&
            (where.createdAt?.gt === undefined ||
              row.createdAt > where.createdAt.gt),
        ).length;
        return Promise.resolve(count);
      },
    );
    db.dmEncryptionChange.create.mockImplementation(
      ({
        data,
      }: {
        data: {
          directMessageGroupId: string;
          number: bigint;
          kind: number;
          userId: string;
          encrypted: boolean;
          bytes: Uint8Array;
          hash: Uint8Array;
          createdAt?: Date;
        };
      }) => {
        const row: ChangeRow = {
          id: `change-${state.rows.length + 1}`,
          directMessageGroupId: data.directMessageGroupId,
          number: BigInt(data.number),
          kind: data.kind,
          userId: data.userId,
          encrypted: data.encrypted,
          bytes: Uint8Array.from(data.bytes),
          hash: Uint8Array.from(data.hash),
          createdAt: data.createdAt ?? new Date(),
        };
        state.rows.push(row);
        return Promise.resolve(row);
      },
    );
    db.e2eeDeviceList.findMany.mockImplementation(
      ({ where }: { where?: { userId?: { in?: string[] } } }) => {
        let rows = [...state.lists];
        const ids = where?.userId?.in;
        if (ids) {
          rows = rows.filter((row) => ids.includes(row.userId));
        }
        rows.sort(
          (a, b) =>
            a.userId.localeCompare(b.userId) ||
            Number(a.generation - b.generation),
        );
        return Promise.resolve(rows.map((row) => ({ ...row })));
      },
    );
    db.e2eeDevice.findFirst.mockImplementation(
      ({
        where,
      }: {
        where: {
          userId: string;
          sessionId: string;
          role?: number;
          status?: E2eeDeviceStatus;
        };
      }) => {
        const found = state.devices.find(
          (row) =>
            row.userId === where.userId &&
            row.sessionId === where.sessionId &&
            (where.role === undefined || row.role === where.role) &&
            (where.status === undefined || row.status === where.status),
        );
        return Promise.resolve(found ? { id: found.id } : null);
      },
    );
    db.e2eeDevice.count.mockImplementation(
      ({
        where,
      }: {
        where: {
          userId: string;
          role?: number;
          status?: E2eeDeviceStatus;
          lastUsedAt?: { gt: Date };
        };
      }) => {
        const count = state.devices.filter(
          (row) =>
            row.userId === where.userId &&
            (where.role === undefined || row.role === where.role) &&
            (where.status === undefined || row.status === where.status) &&
            (where.lastUsedAt?.gt === undefined ||
              (row.lastUsedAt !== null &&
                row.lastUsedAt > where.lastUsedAt.gt)),
        ).length;
        return Promise.resolve(count);
      },
    );
    db.userBlock.findFirst.mockImplementation(() =>
      Promise.resolve(state.block),
    );
    db.$queryRaw.mockImplementation(
      (sql: TemplateStringsArray, ...values: unknown[]) => {
        const text = sql.join('?');
        if (text.includes('"DirectMessageGroup"')) {
          return Promise.resolve(
            state.dmExists && state.dmLockExists ? [{ id: DM }] : [],
          );
        }
        if (text.includes('FROM "User"')) {
          const id = values[0] as string;
          return Promise.resolve(state.usersMissing.has(id) ? [] : [{ id }]);
        }
        if (text.includes('"E2eeDeviceList"')) {
          const id = values[0] as string;
          const rows = state.lists
            .filter((row) => row.userId === id)
            .sort((a, b) => Number(b.generation - a.generation));
          return Promise.resolve(rows[0] ? [{ ...rows[0] }] : []);
        }
        return Promise.resolve([]);
      },
    );

    websocket = { sendToRooms: jest.fn() };
    settings = {
      getSettings: jest.fn(() =>
        Promise.resolve({ encryptedDms: state.encryptedDms }),
      ),
    };
    service = new E2eeRecordsService(
      db as unknown as DatabaseService,
      settings as never,
      websocket as never,
    );
  });

  it('turns a chat on, off and on again, telling both people each time', async () => {
    expect(await service.getRecords(BOB, DM)).toEqual(log([]));

    const on = nextRecord(aliceDevice, ALICE, 1);
    expect(await post(ALICE, [on])).toEqual(log([b64(on.bytes)]));
    expect(db.dmEncryptionChange.create).toHaveBeenCalledWith({
      data: {
        number: 1n,
        kind: 1,
        bytes: expect.any(Uint8Array),
        hash: expect.any(Uint8Array),
        encrypted: true,
        directMessageGroupId: DM,
        userId: ALICE,
      },
      select: { createdAt: true },
    });
    expect(websocket.sendToRooms).toHaveBeenCalledWith(
      [RoomName.user(ALICE), RoomName.user(BOB)],
      ServerEvents.DM_ENCRYPTION_CHANGED,
      { directMessageGroupId: DM },
    );

    const off = nextRecord(aliceDevice, ALICE, 2);
    expect(await post(ALICE, [off])).toEqual(
      log([b64(on.bytes), b64(off.bytes)]),
    );
    expect(state.rows.at(-1)).toMatchObject({ kind: 2, encrypted: false });

    const onAgain = nextRecord(aliceDevice, ALICE, 1);
    expect(await post(ALICE, [onAgain])).toEqual(
      log([b64(on.bytes), b64(off.bytes), b64(onAgain.bytes)]),
    );
    expect(state.rows).toHaveLength(3);
    expect(state.rows.at(-1)).toMatchObject({ kind: 1, encrypted: true });
    expect(websocket.sendToRooms).toHaveBeenCalledTimes(3);
    expect(await service.getRecords(BOB, DM)).toEqual(
      log([b64(on.bytes), b64(off.bytes), b64(onAgain.bytes)]),
    );
  });

  it('gives when each record was stored, in the order of the records', async () => {
    const stored = [
      new Date('2026-01-02T03:04:05.006Z'),
      new Date('2026-02-03T04:05:06.007Z'),
    ];
    await post(ALICE, [nextRecord(aliceDevice, ALICE, 1)]);
    await post(ALICE, [nextRecord(aliceDevice, ALICE, 2)]);
    state.rows.forEach((row, i) => (row.createdAt = stored[i]));
    const times = stored.map((time) => time.toISOString());

    await expect(service.getRecords(BOB, DM)).resolves.toMatchObject({ times });
    const stale = nextRecord(bobDevice, BOB, 1, { number: 1 });
    const error = await post(BOB, [stale]).catch((caught) => caught);
    expect(error.getResponse()).toMatchObject({ times });
  });

  it('accepts a repeated record without storing it again or telling anyone', async () => {
    const on = nextRecord(aliceDevice, ALICE, 1);
    await post(ALICE, [on]);
    websocket.sendToRooms.mockClear();
    db.dmEncryptionChange.create.mockClear();

    expect(await post(ALICE, [on])).toEqual(log([b64(on.bytes)]));
    expect(db.dmEncryptionChange.create).not.toHaveBeenCalled();
    expect(websocket.sendToRooms).not.toHaveBeenCalled();
    expect(state.rows).toHaveLength(1);
  });

  it('returns all records for a stale record, a gap or another record with the same number', async () => {
    const on = nextRecord(aliceDevice, ALICE, 1);
    await post(ALICE, [on]);
    websocket.sendToRooms.mockClear();

    const wrongHash = nextRecord(bobDevice, BOB, 1, {
      number: 2,
      previousHash: new Uint8Array(32).fill(9),
    });
    const gap = nextRecord(bobDevice, BOB, 1, { number: 3 });
    const differentAtOne = nextRecord(bobDevice, BOB, 1, {
      number: 1,
      previousHash: new Uint8Array(32),
    });
    for (const stale of [wrongHash, gap, differentAtOne]) {
      const error = await post(BOB, [stale]).catch((caught) => caught);
      expect(error).toBeInstanceOf(HttpException);
      expect(errorCodeOf(error)).toBe(ErrorCode.E2EE_CHANGE_STALE);
      expect(error.getResponse()).toMatchObject({
        ...log([b64(on.bytes)]),
      });
    }
    expect(state.rows).toHaveLength(1);
    expect(websocket.sendToRooms).not.toHaveBeenCalled();
  });

  it('refuses an unknown signer with the records it has', async () => {
    const on = nextRecord(aliceDevice, ALICE, 1);
    await post(ALICE, [on]);
    const unknown = nextRecord(createDevice(), ALICE, 1, { number: 2 });
    const error = await post(ALICE, [unknown]).catch((caught) => caught);
    expect(error.getResponse()).toMatchObject({
      errorCode: ErrorCode.E2EE_SIGNER_UNKNOWN,
      ...log([b64(on.bytes)]),
    });
    expect(state.rows).toHaveLength(1);
  });

  it('refuses damaged, too-new and unsupported records', async () => {
    const short = service.postRecords(ALICE, SESSION, DM, ['AAAA']);
    await expect(short).rejects.toThrow('This record is damaged');
    await expect(
      service.postRecords(ALICE, SESSION, DM, ['***']),
    ).rejects.toThrow('This record is damaged');

    const good = nextRecord(aliceDevice, ALICE, 1);
    const broken = Uint8Array.from(good.bytes);
    broken[broken.length - 1] ^= 1;
    const damaged = await post(ALICE, [{ ...good, bytes: broken }]).catch(
      (caught) => caught,
    );
    expect(damaged).toBeInstanceOf(BadRequestException);
    expect(damaged.message).toBe('This record is damaged');

    const tooNew = Uint8Array.from(good.bytes);
    tooNew[0] = 2;
    const newer = await post(ALICE, [{ ...good, bytes: tooNew }]).catch(
      (caught) => caught,
    );
    expect(newer.message).toBe(
      'This record uses a newer version of the format',
    );

    const otherKind = createRecord(aliceDevice, {
      dm: DM,
      user: ALICE,
      number: 1,
      previousHash: new Uint8Array(32),
      kind: 3 as 1,
    });
    const unsupported = await post(ALICE, [
      { number: 1, bytes: otherKind.bytes, hash: otherKind.hash },
    ]).catch((caught) => caught);
    expect(unsupported.message).toBe(
      'This kind of record is not supported yet',
    );
    expect(db.dmEncryptionChange.create).not.toHaveBeenCalled();
  });

  it('refuses strangers, a missing chat and a missing DM row at lock time', async () => {
    const on = nextRecord(aliceDevice, ALICE, 1);
    await expect(service.getRecords(CAROL, DM)).rejects.toMatchObject({
      response: { errorCode: ErrorCode.FORBIDDEN },
    });
    await expect(post(CAROL, [on])).rejects.toMatchObject({
      response: { errorCode: ErrorCode.FORBIDDEN },
    });

    state.dmExists = false;
    await expect(service.getRecords(ALICE, DM)).rejects.toMatchObject({
      response: { errorCode: ErrorCode.FORBIDDEN },
    });
    expect(db.dmEncryptionChange.create).not.toHaveBeenCalled();

    state.dmExists = true;
    state.dmLockExists = false;
    await expect(post(ALICE, [on])).rejects.toBeInstanceOf(NotFoundException);
  });

  it('refuses a session that does not stand on an active device', async () => {
    const on = nextRecord(aliceDevice, ALICE, 1);
    state.devices = state.devices.filter((row) => row.userId !== ALICE);
    await expect(post(ALICE, [on])).rejects.toMatchObject({
      message: 'The session does not stand on a device of the caller list',
      response: { errorCode: ErrorCode.E2EE_SESSION_NOT_ON_DEVICE },
    });
    expect(db.dmEncryptionChange.create).not.toHaveBeenCalled();
  });

  it('refuses groups and chats with more than two people', async () => {
    const on = nextRecord(aliceDevice, ALICE, 1);
    state.isGroup = true;
    await expect(post(ALICE, [on])).rejects.toMatchObject({
      response: {
        errorCode: ErrorCode.E2EE_PEOPLE_NOT_READY,
        userIds: [],
      },
    });

    state.isGroup = false;
    state.members = [ALICE, BOB, CAROL];
    await expect(post(ALICE, [on])).rejects.toMatchObject({
      response: {
        errorCode: ErrorCode.E2EE_PEOPLE_NOT_READY,
        userIds: [],
      },
    });
    expect(db.dmEncryptionChange.create).not.toHaveBeenCalled();
  });

  it('refuses a record when an account row is gone', async () => {
    const on = nextRecord(aliceDevice, ALICE, 1);
    state.usersMissing.add(BOB);
    await expect(post(ALICE, [on])).rejects.toMatchObject({
      message: 'User not found',
    });
    expect(db.dmEncryptionChange.create).not.toHaveBeenCalled();
  });

  it('refuses records between blocked people', async () => {
    const on = nextRecord(aliceDevice, ALICE, 1);
    await post(ALICE, [on]);
    const off = nextRecord(aliceDevice, ALICE, 2);
    state.block = { id: 'block-1' };

    await expect(post(ALICE, [off])).rejects.toMatchObject({
      response: { errorCode: ErrorCode.DM_BLOCKED },
    });
    expect(state.rows).toHaveLength(1);

    state.block = null;
    await post(ALICE, [off]);
    expect(state.rows).toHaveLength(2);
    expect(state.rows.at(-1)).toMatchObject({ encrypted: false });
  });

  it('refuses a first "on" while the server setting is off, but takes off and later on records', async () => {
    state.encryptedDms = false;
    const first = nextRecord(aliceDevice, ALICE, 1);
    await expect(post(ALICE, [first])).rejects.toMatchObject({
      response: { errorCode: ErrorCode.E2EE_OFF },
    });
    expect(state.rows).toHaveLength(0);

    state.encryptedDms = true;
    await post(ALICE, [first]);
    state.encryptedDms = false;
    const off = nextRecord(aliceDevice, ALICE, 2);
    await post(ALICE, [off]);
    const onAgain = nextRecord(aliceDevice, ALICE, 1);
    await post(ALICE, [onAgain]);
    expect(state.rows.map((row) => [row.kind, row.encrypted])).toEqual([
      [1, true],
      [2, false],
      [1, true],
    ]);
  });

  it('requires a ready device of each person on the first "on"', async () => {
    const bobRow = state.devices.find((row) => row.userId === BOB)!;
    bobRow.lastUsedAt = new Date(Date.now() - 15 * DAY_MS);
    const first = nextRecord(aliceDevice, ALICE, 1);
    await expect(post(ALICE, [first])).rejects.toMatchObject({
      response: {
        errorCode: ErrorCode.E2EE_PEOPLE_NOT_READY,
        userIds: [BOB],
      },
    });
    expect(state.rows).toHaveLength(0);

    bobRow.lastUsedAt = new Date();
    await post(ALICE, [first]);
    const off = nextRecord(aliceDevice, ALICE, 2);
    await post(ALICE, [off]);

    // A later "on" needs an active device, however long ago it was used
    bobRow.lastUsedAt = new Date(Date.now() - 100 * DAY_MS);
    const onAgain = nextRecord(aliceDevice, ALICE, 1);
    await post(ALICE, [onAgain]);
    expect(state.rows.at(-1)).toMatchObject({ kind: 1, encrypted: true });

    // Without a list, the other person is not ready and no device is counted
    state.lists = state.lists.filter((row) => row.userId !== BOB);
    const offAgain = nextRecord(aliceDevice, ALICE, 2);
    await post(ALICE, [offAgain]);
    db.e2eeDevice.count.mockClear();
    const last = nextRecord(aliceDevice, ALICE, 1);
    await expect(post(ALICE, [last])).rejects.toMatchObject({
      response: {
        errorCode: ErrorCode.E2EE_PEOPLE_NOT_READY,
        userIds: [BOB],
      },
    });
    expect(
      db.e2eeDevice.count.mock.calls.some(([arg]) => arg.where.userId === BOB),
    ).toBe(false);
  });

  it('asks only for active devices when the first "on" comes from another device of the caller', async () => {
    const second = createDevice();
    addDevice(ALICE, second);
    state.lists = state.lists.filter((row) => row.userId !== ALICE);
    addList(new TestListBuilder(ALICE, 100).first(aliceDevice).build());
    addList(
      new TestListBuilder(ALICE, 101)
        .first(aliceDevice)
        .add(aliceDevice, second)
        .build(),
    );
    const on = nextRecord(second, ALICE, 1);
    await post(ALICE, [on]);
    expect(state.rows.at(-1)).toMatchObject({ kind: 1, encrypted: true });
    const aliceCount = db.e2eeDevice.count.mock.calls.find(
      ([arg]) => arg.where.userId === ALICE,
    );
    expect(aliceCount?.[0].where).not.toHaveProperty('lastUsedAt');
  });

  it('takes at most 20 records a day that one person signed', async () => {
    const chain: RecordValue[] = [];
    let previousHash: Uint8Array = new Uint8Array(32);
    for (let number = 1; number <= 21; number++) {
      const item = record(
        aliceDevice,
        ALICE,
        number % 2 === 1 ? 1 : 2,
        number,
        previousHash,
      );
      chain.push(item);
      previousHash = item.hash;
    }
    const error = await post(ALICE, chain).catch((caught) => caught);
    expect(error).toBeInstanceOf(HttpException);
    expect(error.getStatus()).toBe(429);
    expect(state.rows).toHaveLength(20);
    expect(db.e2eeDevice.count).toHaveBeenCalled();
    expect(db.dmEncryptionChange.count).toHaveBeenCalledTimes(1);

    const next = nextRecord(aliceDevice, ALICE, 1);
    await expect(post(ALICE, [next])).rejects.toMatchObject({
      status: 429,
      response: { errorCode: ErrorCode.E2EE_CHANGE_LIMIT },
    });
    expect(state.rows).toHaveLength(20);

    // Yesterday's do not count
    for (const row of state.rows) {
      row.createdAt = new Date(Date.now() - DAY_MS - 1000);
    }
    await post(ALICE, [next]);
    expect(state.rows).toHaveLength(21);
  });

  it('does not count the other person’s records against the caller', async () => {
    const chain: RecordValue[] = [];
    let previousHash: Uint8Array = new Uint8Array(32);
    for (let number = 1; number <= 20; number++) {
      const item = record(
        aliceDevice,
        ALICE,
        number % 2 === 1 ? 1 : 2,
        number,
        previousHash,
      );
      chain.push(item);
      previousHash = item.hash;
    }
    chain.push(record(bobDevice, BOB, 1, 21, previousHash));
    db.dmEncryptionChange.count.mockClear();

    expect(await post(BOB, chain)).toEqual(
      log(chain.map((item) => b64(item.bytes))),
    );
    expect(state.rows).toHaveLength(21);
    expect(db.dmEncryptionChange.count).toHaveBeenCalled();
    expect(
      db.dmEncryptionChange.count.mock.calls.every(
        ([arg]) => arg.where.userId === BOB,
      ),
    ).toBe(true);
  });

  it('refuses an "off" past 900 records, and anything past 1,000', async () => {
    filler(1, 899);
    const off900 = nextRecord(aliceDevice, ALICE, 2);
    await post(ALICE, [off900]);
    expect(state.rows).toHaveLength(900);
    expect(state.rows.at(-1)).toMatchObject({ kind: 2, encrypted: false });

    const off901 = nextRecord(aliceDevice, ALICE, 2);
    await expect(post(ALICE, [off901])).rejects.toMatchObject({
      response: { errorCode: ErrorCode.E2EE_CHANGES_FULL },
    });
    const on901 = nextRecord(bobDevice, BOB, 1);
    await post(BOB, [on901]);
    expect(state.rows).toHaveLength(901);

    filler(902, 998);
    const on999 = nextRecord(aliceDevice, ALICE, 1, {
      number: 999,
    });
    await post(ALICE, [on999]);
    const on1000 = nextRecord(bobDevice, BOB, 1, { number: 1000 });
    await post(BOB, [on1000]);
    const on1001 = nextRecord(aliceDevice, ALICE, 1, { number: 1001 });
    await expect(post(ALICE, [on1001])).rejects.toMatchObject({
      response: { errorCode: ErrorCode.E2EE_CHANGES_FULL },
    });
    expect(state.rows).toHaveLength(E2EE_MAX_RECORDS);
  });

  it('reads a changed list again once, then answers a conflict', async () => {
    const head1 = headOf(1);
    const head2 = headOf(2);
    const head3 = headOf(3);
    const base = state.lists.find((row) => row.userId === ALICE)!;
    let listReads = 0;
    let changedReads = 0;
    db.e2eeDeviceList.findMany.mockImplementation(
      ({ select }: { select?: { entries?: boolean } }) => {
        if (select?.entries) {
          listReads++;
          return Promise.resolve([
            { ...base, head: listReads === 1 ? head1 : head2 },
            { ...state.lists.find((row) => row.userId === BOB)! },
          ]);
        }
        changedReads++;
        return Promise.resolve([
          {
            userId: ALICE,
            generation: 100n,
            head: changedReads === 1 ? head2 : head3,
          },
          { userId: BOB, generation: 100n, head: bobList.head },
        ]);
      },
    );
    const on = nextRecord(aliceDevice, ALICE, 1);

    const error = await post(ALICE, [on]).catch((caught) => caught);
    expect(error.getResponse()).toMatchObject({
      errorCode: ErrorCode.CONFLICT,
      userId: ALICE,
      generation: 100,
      number: 1,
      head: b64(head3),
    });
    expect(listReads).toBe(2);
    expect(changedReads).toBe(2);
    expect(db.dmEncryptionChange.create).not.toHaveBeenCalled();
  });

  it.each([
    [
      'the user is another',
      { userId: BOB, generation: 100n, head: null },
      { userId: BOB, generation: 100, number: 1 },
    ],
    [
      'the generation changed',
      { userId: ALICE, generation: 101n, head: null },
      { userId: ALICE, generation: 101, number: 1 },
    ],
  ])('sees a changed list when %s', async (_name, changedRow, expected) => {
    const base = state.lists.find((row) => row.userId === ALICE)!;
    db.e2eeDeviceList.findMany.mockImplementation(
      ({ select }: { select?: { entries?: boolean } }) => {
        if (select?.entries) {
          return Promise.resolve(state.lists.map((row) => ({ ...row })));
        }
        return Promise.resolve([
          {
            ...changedRow,
            head: changedRow.head ?? base.head,
          },
        ]);
      },
    );
    const on = nextRecord(aliceDevice, ALICE, 1);
    const error = await post(ALICE, [on]).catch((caught) => caught);
    expect(error.getResponse()).toMatchObject({
      errorCode: ErrorCode.CONFLICT,
      ...expected,
    });
  });

  it('stores records up to the first refusal and tells once', async () => {
    const on = nextRecord(aliceDevice, ALICE, 1);
    await post(ALICE, [on]);
    websocket.sendToRooms.mockClear();

    const off = nextRecord(aliceDevice, ALICE, 2);
    const stale = nextRecord(bobDevice, BOB, 1, { number: 4 });
    const error = await post(ALICE, [off, stale]).catch((caught) => caught);
    expect(error.getResponse()).toMatchObject({
      errorCode: ErrorCode.E2EE_CHANGE_STALE,
      records: [b64(on.bytes), b64(off.bytes)],
    });
    expect(state.rows).toHaveLength(2);
    expect(websocket.sendToRooms).toHaveBeenCalledTimes(1);
  });

  it('keeps a chat on for an "off" from a device removed from the newest list', async () => {
    const on = nextRecord(aliceDevice, ALICE, 1);
    await post(ALICE, [on]);

    const second = createDevice();
    addDevice(BOB, second);
    state.lists = state.lists.filter((row) => row.userId !== BOB);
    addList(
      new TestListBuilder(BOB, 100)
        .first(bobDevice)
        .add(bobDevice, second)
        .remove(bobDevice, second)
        .build(),
    );
    const off = nextRecord(second, BOB, 2);
    await post(BOB, [off]);
    expect(state.rows.at(-1)).toMatchObject({ kind: 2, encrypted: true });
  });

  it('takes an "off" from a removed device as not encrypted when nothing was on', async () => {
    const second = createDevice();
    addDevice(BOB, second);
    state.lists = state.lists.filter((row) => row.userId !== BOB);
    addList(
      new TestListBuilder(BOB, 100)
        .first(bobDevice)
        .add(bobDevice, second)
        .remove(bobDevice, second)
        .build(),
    );
    const off = nextRecord(second, BOB, 2, { number: 1 });
    await post(BOB, [off]);
    expect(state.rows.at(-1)).toMatchObject({ kind: 2, encrypted: false });
  });

  it('refuses a stored list that is damaged', async () => {
    state.lists[0].entries = new Uint8Array([1, 2, 3]);
    const on = nextRecord(aliceDevice, ALICE, 1);
    await expect(post(ALICE, [on])).rejects.toThrow(
      'Stored device list is damaged',
    );
    expect(await service.getRecords(ALICE, DM)).toEqual(log([]));
  });
});
