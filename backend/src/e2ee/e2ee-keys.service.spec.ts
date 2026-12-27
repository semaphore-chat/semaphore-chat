import { BadRequestException, ForbiddenException } from '@nestjs/common';
import { e2ee } from '@semaphore-chat/shared';
import { DatabaseService } from '@/database/database.service';
import { createMockDatabase, type MockDatabaseService } from '@/test-utils';
import { createDevice, TestListBuilder } from '../../test/helpers/e2ee-list';
import { E2eeKeysService } from './e2ee-keys.service';
import { E2eeService } from './e2ee.service';

const USER_ID = '11111111-1111-4111-8111-111111111111';
const SESSION_ID = '22222222-2222-4222-8222-222222222222';

function listRow(list: {
  userId: string;
  generation: number;
  bytes: Uint8Array;
  number: number;
  head: Uint8Array;
  identity: Uint8Array;
}) {
  return {
    id: 'list-1',
    userId: list.userId,
    generation: BigInt(list.generation),
    entries: Uint8Array.from(list.bytes),
    number: BigInt(list.number),
    head: Uint8Array.from(list.head),
    identity: Uint8Array.from(list.identity),
  };
}

describe('E2eeKeysService', () => {
  let db: MockDatabaseService;
  let e2eeService: { cleanWaitingDevices: jest.Mock };
  let service: E2eeKeysService;

  beforeEach(() => {
    db = createMockDatabase();
    e2eeService = { cleanWaitingDevices: jest.fn().mockResolvedValue(1) };
    service = new E2eeKeysService(
      db as unknown as DatabaseService,
      e2eeService as unknown as E2eeService,
    );
  });

  it('returns only keys of the caller DMs and only their own seals', async () => {
    const allowedRef = new Uint8Array(32).fill(1);
    const forbiddenRef = new Uint8Array(32).fill(2);
    const header = new Uint8Array([1, 2, 3]);
    const sealed = new Uint8Array(81).fill(4);
    db.e2eeSendingKey.findMany.mockResolvedValue([
      {
        keyRef: allowedRef,
        directMessageGroupId: 'dm-1',
        header,
      },
      {
        keyRef: forbiddenRef,
        directMessageGroupId: 'dm-2',
        header: new Uint8Array([9]),
      },
    ]);
    db.directMessageGroupMember.findMany.mockResolvedValue([
      { groupId: 'dm-1' },
    ]);
    db.e2eeSealedKey.findMany.mockResolvedValue([
      { keyRef: allowedRef, deviceId: 'device-a', sealed },
    ]);

    const rows = await service.getKeys(USER_ID, [
      e2ee.bytesToBase64Url(allowedRef),
      e2ee.bytesToBase64Url(forbiddenRef),
      e2ee.bytesToBase64Url(new Uint8Array(32).fill(3)),
    ]);

    expect(rows).toEqual([
      {
        ref: e2ee.bytesToBase64Url(allowedRef),
        header: e2ee.bytesToBase64Url(header),
        seals: [
          {
            device: 'device-a',
            sealed: e2ee.bytesToBase64Url(sealed),
          },
        ],
      },
    ]);
    expect(db.e2eeSealedKey.findMany).toHaveBeenCalledWith({
      where: {
        keyRef: { in: [Uint8Array.from(allowedRef)] },
        userId: USER_ID,
      },
      orderBy: { deviceId: 'asc' },
    });
  });

  it('requires the missing-seal device to be active on the caller list', async () => {
    const device = createDevice();
    const list = new TestListBuilder(USER_ID, 100).first(device).build();
    db.e2eeDeviceList.findFirst.mockResolvedValue(listRow(list));
    await expect(
      service.getMissingKeys(USER_ID, {
        device: createDevice().id,
      }),
    ).rejects.toBeInstanceOf(BadRequestException);
    expect(db.$queryRaw).not.toHaveBeenCalled();
  });

  it('deletes the seal only of the current session device', async () => {
    const ref = new Uint8Array(32).fill(5);
    db.$queryRaw
      .mockResolvedValueOnce([{ id: USER_ID }])
      .mockResolvedValueOnce([]);
    db.e2eeDevice.findFirst.mockResolvedValue({
      id: 'device-a',
      userId: USER_ID,
      sessionId: SESSION_ID,
    });
    db.e2eeSealedKey.deleteMany.mockResolvedValue({ count: 1 });

    await expect(
      service.deleteSeal(
        USER_ID,
        SESSION_ID,
        e2ee.bytesToBase64Url(ref),
        createDevice().id,
      ),
    ).rejects.toBeInstanceOf(ForbiddenException);
    expect(db.e2eeSealedKey.deleteMany).not.toHaveBeenCalled();

    db.$queryRaw
      .mockResolvedValueOnce([{ id: USER_ID }])
      .mockResolvedValueOnce([]);
    await service.deleteSeal(USER_ID, SESSION_ID, e2ee.bytesToBase64Url(ref));
    expect(db.e2eeSealedKey.deleteMany).toHaveBeenCalledWith({
      where: {
        keyRef: Uint8Array.from(ref),
        userId: USER_ID,
        deviceId: 'device-a',
      },
    });
  });

  it('reads a handover note only for the current session device', async () => {
    const createdAt = new Date('2026-01-01T00:00:00.000Z');
    const ownDevice = '55555555-5555-4555-8555-555555555555';
    const otherDevice = '44444444-4444-4444-8444-444444444444';
    const note = new Uint8Array([1, 2, 3]);
    db.e2eeDevice.findFirst.mockResolvedValue({
      id: ownDevice,
      userId: USER_ID,
      sessionId: SESSION_ID,
    });
    db.e2eeHandover.findUnique.mockResolvedValue({
      userId: USER_ID,
      deviceId: ownDevice,
      note,
      createdAt,
    });

    await expect(
      service.getHandover(USER_ID, SESSION_ID, otherDevice),
    ).rejects.toBeInstanceOf(ForbiddenException);
    const dto = await service.getHandover(USER_ID, SESSION_ID, ownDevice);
    expect(dto).toEqual({
      deviceId: ownDevice,
      note: e2ee.bytesToBase64Url(note),
      createdAt: createdAt.toISOString(),
    });
  });

  // The delete checks again, for a reaction stored after the select looked
  it('daily cleanup counts a key named by a reaction as used, in the select and the delete', async () => {
    db.e2eeDeviceList.findMany.mockResolvedValue([]);
    const sql: string[] = [];
    const record = (strings: TemplateStringsArray) => {
      sql.push(strings.join('?'));
    };
    db.$queryRaw.mockImplementation(((strings: TemplateStringsArray) => {
      record(strings);
      const first = sql.filter((q) => q.includes('SKIP LOCKED')).length === 1;
      return Promise.resolve(
        strings.join('').includes('SKIP LOCKED') && first
          ? [{ keyRef: new Uint8Array(32) }]
          : [],
      );
    }) as never);
    db.$executeRaw.mockImplementation(((strings: TemplateStringsArray) => {
      record(strings);
      return Promise.resolve(1);
    }) as never);

    await service.cleanupE2ee();

    const picked = sql.filter((q) => q.includes('SKIP LOCKED'))[0];
    const removal = sql.find((q) =>
      q.includes('DELETE FROM "E2eeSendingKey"'),
    );
    for (const query of [picked, removal]) {
      expect(query).toMatch(
        /NOT EXISTS \(\s*SELECT 1 FROM "MessageSealedReaction"/,
      );
    }
  });

  it('daily cleanup drops seals of devices removed on any list unless active on the newest', async () => {
    const a1 = createDevice();
    const a2 = createDevice();
    const old = createDevice();
    const back = createDevice();
    const kept = createDevice();
    const newest = new TestListBuilder(USER_ID, 101)
      .first(a1)
      .add(a1, a2)
      .remove(a1, a2)
      .add(a1, back);
    const older = new TestListBuilder(USER_ID, 100)
      .first(a1)
      .add(a1, old)
      .remove(a1, old)
      .add(a1, back)
      .remove(a1, back)
      .add(a1, kept)
      .build();
    db.e2eeDeviceList.findMany
      .mockResolvedValueOnce([{ userId: USER_ID }])
      .mockResolvedValueOnce([
        { userId: USER_ID, generation: 101n, entries: newest.build().bytes },
        { userId: USER_ID, generation: 100n, entries: older.bytes },
      ]);
    db.e2eeSealedKey.deleteMany.mockResolvedValue({ count: 1 });

    await service.cleanupE2ee();

    expect(e2eeService.cleanWaitingDevices).toHaveBeenCalledTimes(1);
    expect(db.e2eeSealedKey.deleteMany.mock.calls).toEqual([
      [{ where: { userId: USER_ID, deviceId: { in: [a2.id, old.id] } } }],
    ]);
    expect(db.e2eeHandover.deleteMany).not.toHaveBeenCalled();
    expect(db.e2eeSendingKey.deleteMany).not.toHaveBeenCalled();
  });
});
