import {
  BadRequestException,
  ConflictException,
  ForbiddenException,
} from '@nestjs/common';
import { e2ee, ErrorCode, ServerEvents } from '@semaphore-chat/shared';
import { DatabaseService } from '@/database/database.service';
import { InstanceService } from '@/instance/instance.service';
import { AuthService } from '@/auth/auth.service';
import { SessionRevocationService } from '@/auth/session-revocation.service';
import { OidcApprovalService } from '@/oidc/oidc-approval.service';
import { WebsocketService } from '@/websocket/websocket.service';
import { RoomName } from '@/common/utils/room-name.util';
import { createMockDatabase, type MockDatabaseService } from '@/test-utils';
import {
  b64,
  createDevice,
  TestListBuilder,
} from '../../test/helpers/e2ee-list';
import { E2eeService } from './e2ee.service';

const USER_ID = '11111111-1111-4111-8111-111111111111';
const SESSION_ID = '22222222-2222-4222-8222-222222222222';

describe('E2eeService', () => {
  let db: MockDatabaseService;
  let tx: {
    $queryRaw: jest.Mock;
    e2eeDeviceList: MockDatabaseService['e2eeDeviceList'];
    e2eeDevice: MockDatabaseService['e2eeDevice'];
  };
  let instanceService: { getSettings: jest.Mock };
  let authService: {
    revokeSessionInTransaction: jest.Mock;
    revokeAllOtherSessionsInTransaction: jest.Mock;
  };
  let sessionRevocationService: { revokeSessions: jest.Mock };
  let oidcApprovalService: object;
  let websocketService: { sendToRoom: jest.Mock; sendToRooms: jest.Mock };
  let service: E2eeService;

  const listRow = (list: {
    generation: number;
    bytes: Uint8Array;
    number: number;
    head: Uint8Array;
    identity: Uint8Array;
  }) => ({
    id: 'list-1',
    userId: USER_ID,
    generation: BigInt(list.generation),
    entries: Uint8Array.from(list.bytes),
    number: BigInt(list.number),
    head: Uint8Array.from(list.head),
    identity: Uint8Array.from(list.identity),
  });

  beforeEach(() => {
    db = createMockDatabase();
    tx = {
      $queryRaw: jest.fn(),
      e2eeDeviceList: db.e2eeDeviceList,
      e2eeDevice: db.e2eeDevice,
    };
    db.$transaction.mockImplementation(
      (callback: (client: typeof tx) => unknown) => callback(tx),
    );
    instanceService = {
      getSettings: jest.fn().mockResolvedValue({ encryptedDms: true }),
    };
    authService = {
      revokeSessionInTransaction: jest.fn(),
      revokeAllOtherSessionsInTransaction: jest.fn(),
    };
    sessionRevocationService = { revokeSessions: jest.fn() };
    oidcApprovalService = {};
    websocketService = { sendToRoom: jest.fn(), sendToRooms: jest.fn() };
    service = new E2eeService(
      db as unknown as DatabaseService,
      instanceService as unknown as InstanceService,
      authService as unknown as AuthService,
      oidcApprovalService as OidcApprovalService,
      websocketService as unknown as WebsocketService,
      sessionRevocationService as unknown as SessionRevocationService,
    );
  });

  describe('assertAvailable', () => {
    const refusalCode = async () => {
      try {
        await service.assertAvailable(USER_ID);
      } catch (error) {
        expect(error).toBeInstanceOf(ForbiddenException);
        const response = (error as ForbiddenException).getResponse() as {
          errorCode?: string;
        };
        return response.errorCode;
      }
      return null;
    };

    it('passes when it is on', async () => {
      await expect(refusalCode()).resolves.toBeNull();
    });

    it('refuses with E2EE_OFF while off, to someone with no list', async () => {
      instanceService.getSettings.mockResolvedValue({ encryptedDms: false });
      db.e2eeDeviceList.findFirst.mockResolvedValue(null);
      await expect(refusalCode()).resolves.toBe(ErrorCode.E2EE_OFF);
    });

    it('passes while off for someone with a list', async () => {
      instanceService.getSettings.mockResolvedValue({ encryptedDms: false });
      db.e2eeDeviceList.findFirst.mockResolvedValue({ id: 'list-1' });
      await expect(refusalCode()).resolves.toBeNull();
    });
  });

  describe('getMe', () => {
    it('maps own lists and devices, updates the session’s last use, and keeps exact numbers', async () => {
      const generation = 2 ** 31;
      const entries = new Uint8Array([1, 2, 3]);
      const head = new Uint8Array(40).fill(4);
      const identity = new Uint8Array(32).fill(5);
      db.e2eeDeviceList.findMany.mockResolvedValue([
        {
          id: 'list-1',
          userId: USER_ID,
          generation: BigInt(generation),
          number: BigInt(2),
          entries,
          head,
          identity,
        },
      ]);
      const createdAt = new Date('2026-01-01T00:00:00.000Z');
      db.e2eeDevice.findMany.mockResolvedValue([
        {
          id: 'device-1',
          userId: USER_ID,
          role: 1,
          signKey: new Uint8Array(32).fill(1),
          sealKey: new Uint8Array(32).fill(2),
          consent: new Uint8Array(64).fill(3),
          status: 'LISTED',
          sessionId: 'session-1',
          lastUsedAt: createdAt,
          createdAt,
        },
      ]);
      db.e2eeDevice.updateMany.mockResolvedValue({ count: 1 });
      db.e2eeSealedKey.findFirst.mockResolvedValue(null);

      const me = await service.getMe(USER_ID, 'session-1');

      expect(me.lists).toEqual([
        {
          userId: USER_ID,
          generation,
          number: 2,
          entries: e2ee.bytesToBase64Url(entries),
          head: e2ee.bytesToBase64Url(head),
          identity: e2ee.bytesToBase64Url(identity),
        },
      ]);
      expect(me.devices).toHaveLength(1);
      expect(me.devices[0]).toMatchObject({
        id: 'device-1',
        status: 'listed',
        sessionId: 'session-1',
      });
      expect(me.devices[0].consent).toBe(
        e2ee.bytesToBase64Url(new Uint8Array(64).fill(3)),
      );
      expect(me.sealed).toBe(false);
      expect(me.now).toBeLessThanOrEqual(Math.floor(Date.now() / 1000));
      expect(db.e2eeDevice.updateMany).toHaveBeenCalledWith({
        where: { userId: USER_ID, sessionId: 'session-1' },
        data: { lastUsedAt: expect.any(Date) },
      });
    });
  });

  describe('getMe: whether anything is sealed', () => {
    const rows = (...statuses: string[]) =>
      statuses.map((status, index) => ({
        id: `device-${index}`,
        userId: USER_ID,
        role: 1,
        signKey: new Uint8Array(32).fill(1),
        sealKey: new Uint8Array(32).fill(2),
        consent: null,
        status,
        sessionId: null,
        lastUsedAt: null,
        createdAt: new Date(),
      }));

    beforeEach(() => db.e2eeDeviceList.findMany.mockResolvedValue([]));

    it.each([
      [{ keyRef: new Uint8Array(32) }, true],
      [null, false],
    ])('asks about the listed devices only: %j', async (found, sealed) => {
      db.e2eeDevice.findMany.mockResolvedValue(
        rows('LISTED', 'REMOVED', 'WAITING', 'LISTED'),
      );
      db.e2eeSealedKey.findFirst.mockResolvedValue(found);

      expect((await service.getMe(USER_ID)).sealed).toBe(sealed);
      expect(db.e2eeSealedKey.findFirst).toHaveBeenCalledWith({
        where: {
          userId: USER_ID,
          deviceId: { in: ['device-0', 'device-3'] },
        },
        select: { keyRef: true },
      });
    });

    it('is false with no listed device, without asking', async () => {
      db.e2eeDevice.findMany.mockResolvedValue(rows('REMOVED', 'WAITING'));

      expect((await service.getMe(USER_ID)).sealed).toBe(false);
      expect(db.e2eeSealedKey.findFirst).not.toHaveBeenCalled();
    });
  });

  describe('getMe without a consent', () => {
    it('gives null for a device that never consented', async () => {
      db.e2eeDeviceList.findMany.mockResolvedValue([]);
      db.e2eeDevice.findMany.mockResolvedValue([
        {
          id: 'device-1',
          userId: USER_ID,
          role: 1,
          signKey: new Uint8Array(32).fill(1),
          sealKey: new Uint8Array(32).fill(2),
          consent: null,
          status: 'WAITING',
          sessionId: null,
          lastUsedAt: null,
          createdAt: new Date(),
        },
      ]);

      const me = await service.getMe(USER_ID);

      expect(me.devices[0].consent).toBeNull();
    });
  });

  describe('getLists', () => {
    it('returns only the caller’s and DM-sharing people’s lists', async () => {
      db.directMessageGroupMember.findMany
        .mockResolvedValueOnce([{ groupId: 'dm-1' }])
        .mockResolvedValueOnce([{ userId: 'friend' }]);
      db.e2eeDeviceList.findMany.mockResolvedValue([]);
      // The stranger's account exists, so nothing of theirs is looked up
      db.user.findMany.mockResolvedValue([{ id: 'stranger' }]);

      await service.getLists('caller', ['friend', 'stranger', 'caller']);

      expect(db.e2eeDeviceList.findMany).toHaveBeenCalledWith({
        where: { userId: { in: expect.arrayContaining(['friend', 'caller']) } },
        orderBy: [{ userId: 'asc' }, { generation: 'asc' }],
      });
      const where = db.e2eeDeviceList.findMany.mock.calls[0][0] as {
        where: { userId: { in: string[] } };
      };
      expect(where.where.userId.in.sort()).toEqual(['caller', 'friend']);
    });
  });

  describe('registerDevice', () => {
    it('refuses a malformed key without a transaction', async () => {
      await expect(
        service.registerDevice(USER_ID, SESSION_ID, {
          signKey: 'short',
          sealKey: b64(new Uint8Array(32).fill(1)),
          proof: b64(new Uint8Array(64)),
        }),
      ).rejects.toBeInstanceOf(BadRequestException);
      expect(db.$transaction).not.toHaveBeenCalled();
    });

    it('checks consent against the current list and stores a waiting device', async () => {
      const deviceA = createDevice();
      const deviceB = createDevice();
      const list = new TestListBuilder(USER_ID, 100).first(deviceA).build();
      tx.$queryRaw
        .mockResolvedValueOnce([{ id: USER_ID }])
        .mockResolvedValueOnce([listRow(list)]);
      tx.e2eeDevice.findUnique.mockResolvedValue(null);
      const now = new Date();
      tx.e2eeDevice.create.mockImplementation(({ data }: { data: object }) =>
        Promise.resolve({ ...data, createdAt: now }),
      );
      const consent = deviceB.consentFor(USER_ID, list.identity, 1);

      db.e2eeDeviceList.findFirst.mockResolvedValue(listRow(list));

      const result = await service.registerDevice(USER_ID, SESSION_ID, {
        signKey: deviceB.signKeyB64,
        sealKey: deviceB.sealKeyB64,
        proof: b64(deviceB.proofFor(USER_ID, SESSION_ID)),
        consent: b64(consent),
      });

      expect(result).toMatchObject({
        id: deviceB.id,
        status: 'waiting',
        sessionId: SESSION_ID,
      });
      // The caller's own consent comes back to it
      expect(result.consent).toEqual(expect.any(String));
      const created = tx.e2eeDevice.create.mock.calls[0][0] as {
        data: { consent: Uint8Array; status: string };
      };
      expect(created.data.status).toBe('WAITING');
      expect(Array.from(created.data.consent)).toEqual(Array.from(consent));
      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        RoomName.user(USER_ID),
        ServerEvents.E2EE_DEVICE_WAITING,
        { deviceId: deviceB.id },
      );
    });

    it('refuses consent made for another list before storing it', async () => {
      const deviceA = createDevice();
      const deviceB = createDevice();
      const list = new TestListBuilder(USER_ID, 100).first(deviceA).build();
      tx.$queryRaw
        .mockResolvedValueOnce([{ id: USER_ID }])
        .mockResolvedValueOnce([listRow(list)]);
      tx.e2eeDevice.findUnique.mockResolvedValue(null);
      const wrong = deviceB.consentFor(USER_ID, new Uint8Array(32).fill(9), 1);

      await expect(
        service.registerDevice(USER_ID, SESSION_ID, {
          signKey: deviceB.signKeyB64,
          sealKey: deviceB.sealKeyB64,
          proof: b64(deviceB.proofFor(USER_ID, SESSION_ID)),
          consent: b64(wrong),
        }),
      ).rejects.toBeInstanceOf(BadRequestException);
      expect(tx.e2eeDevice.create).not.toHaveBeenCalled();
      expect(websocketService.sendToRoom).not.toHaveBeenCalled();
    });
  });

  describe('createList', () => {
    it('stores a first list and tells the person’s DM friends (ids only)', async () => {
      const device = createDevice();
      const list = new TestListBuilder(USER_ID, 100).first(device).build();
      db.e2eeDeviceList.findFirst.mockResolvedValue(null);
      tx.$queryRaw
        .mockResolvedValueOnce([{ id: USER_ID }])
        .mockResolvedValueOnce([]);
      tx.e2eeDeviceList.create.mockResolvedValue({ id: 'list-1' });
      tx.e2eeDevice.findMany.mockResolvedValue([]);
      db.directMessageGroupMember.findMany
        .mockResolvedValueOnce([{ groupId: 'dm-1' }])
        .mockResolvedValueOnce([{ userId: 'friend' }]);

      const head = await service.createList(USER_ID, 'session-1', {
        entries: b64(list.bytes),
      });

      expect(head).toEqual({
        userId: USER_ID,
        generation: 100,
        number: 1,
        head: b64(list.head),
        sessionUnknown: [],
      });
      expect(tx.e2eeDevice.createMany).toHaveBeenCalledWith({
        data: [expect.objectContaining({ id: device.id, status: 'LISTED' })],
      });
      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        RoomName.user(USER_ID),
        ServerEvents.E2EE_DEVICE_ADDED,
        { deviceId: device.id },
      );
      expect(websocketService.sendToRooms).toHaveBeenCalledWith(
        [RoomName.user(USER_ID), RoomName.user('friend')],
        ServerEvents.E2EE_LIST_CHANGED,
        { userId: USER_ID },
      );
      const payload = JSON.stringify(
        websocketService.sendToRoom.mock.calls.map((call) => call[2]),
      );
      expect(payload).not.toContain(device.signKeyB64);
    });

    it('refuses a higher generation without proof before touching the database', async () => {
      const device = createDevice();
      const list = new TestListBuilder(USER_ID, 101).first(device).build();
      const stored = new TestListBuilder(USER_ID, 100).first(device).build();
      db.e2eeDeviceList.findFirst.mockResolvedValue(listRow(stored));

      await expect(
        service.createList(USER_ID, 'session-1', { entries: b64(list.bytes) }),
      ).rejects.toBeInstanceOf(BadRequestException);
      expect(db.$transaction).not.toHaveBeenCalled();
    });

    it('stores an older generation while changing no device, session, note or event', async () => {
      const newest = new TestListBuilder(USER_ID, 100)
        .first(createDevice())
        .build();
      const oldDevice = createDevice();
      const older = new TestListBuilder(USER_ID, 99)
        .first(oldDevice)
        .add(oldDevice, createDevice())
        .build();
      db.e2eeDeviceList.findFirst.mockResolvedValue(listRow(newest));
      tx.e2eeDevice.findFirst.mockResolvedValue({ id: 'device-1' });
      tx.$queryRaw
        .mockResolvedValueOnce([{ id: USER_ID }])
        .mockResolvedValueOnce([listRow(newest)])
        .mockResolvedValueOnce([{ total: 100n }]);
      tx.e2eeDeviceList.findUnique.mockResolvedValue(null);
      tx.e2eeDeviceList.count.mockResolvedValue(1);
      tx.e2eeDeviceList.create.mockResolvedValue({ id: 'list-old' });

      const head = await service.createList(USER_ID, 'session-1', {
        entries: b64(older.bytes),
      });

      expect(head).toEqual({
        userId: USER_ID,
        generation: 100,
        number: 1,
        head: b64(newest.head),
        sessionUnknown: [],
      });
      expect(tx.e2eeDeviceList.findUnique).toHaveBeenCalledWith({
        where: {
          userId_generation: { userId: USER_ID, generation: 99n },
        },
      });
      expect(tx.e2eeDeviceList.create).toHaveBeenCalledWith({
        data: {
          userId: USER_ID,
          generation: 99n,
          entries: Uint8Array.from(older.bytes),
          number: 2n,
          head: Uint8Array.from(older.head),
          identity: Uint8Array.from(older.identity),
        },
      });
      expect(tx.e2eeDevice.findMany).not.toHaveBeenCalled();
      expect(tx.e2eeDevice.createMany).not.toHaveBeenCalled();
      expect(tx.e2eeDevice.update).not.toHaveBeenCalled();
      expect(authService.revokeSessionInTransaction).not.toHaveBeenCalled();
      expect(
        authService.revokeAllOtherSessionsInTransaction,
      ).not.toHaveBeenCalled();
      expect(websocketService.sendToRoom).not.toHaveBeenCalled();
      expect(websocketService.sendToRooms).not.toHaveBeenCalled();
    });

    it('answers an older repeat or beginning with the newest head and writes nothing', async () => {
      const newest = new TestListBuilder(USER_ID, 100)
        .first(createDevice())
        .build();
      const oldDevice = createDevice();
      const stored = new TestListBuilder(USER_ID, 99)
        .first(oldDevice)
        .add(oldDevice, createDevice())
        .build();
      const beginning = new TestListBuilder(USER_ID, 99)
        .first(oldDevice)
        .build();
      db.e2eeDeviceList.findFirst.mockResolvedValue(listRow(newest));
      tx.e2eeDevice.findFirst.mockResolvedValue({ id: 'device-1' });
      tx.$queryRaw
        .mockResolvedValueOnce([{ id: USER_ID }])
        .mockResolvedValueOnce([listRow(newest)])
        .mockResolvedValueOnce([{ id: USER_ID }])
        .mockResolvedValueOnce([listRow(newest)]);
      tx.e2eeDeviceList.findUnique.mockResolvedValue({
        ...listRow(stored),
        id: 'list-old',
      });
      const expected = {
        userId: USER_ID,
        generation: 100,
        number: 1,
        head: b64(newest.head),
        sessionUnknown: [],
      };

      await expect(
        service.createList(USER_ID, 'session-1', {
          entries: b64(stored.bytes),
        }),
      ).resolves.toEqual(expected);
      await expect(
        service.createList(USER_ID, 'session-1', {
          entries: b64(beginning.bytes),
        }),
      ).resolves.toEqual(expected);
      expect(tx.e2eeDeviceList.update).not.toHaveBeenCalled();
      expect(tx.e2eeDeviceList.create).not.toHaveBeenCalled();
      expect(tx.e2eeDevice.findMany).not.toHaveBeenCalled();
      expect(websocketService.sendToRoom).not.toHaveBeenCalled();
      expect(websocketService.sendToRooms).not.toHaveBeenCalled();
    });

    it('extends an older row that starts with the stored one and still answers the newest head', async () => {
      const newest = new TestListBuilder(USER_ID, 100)
        .first(createDevice())
        .build();
      const oldDevice = createDevice();
      const stored = new TestListBuilder(USER_ID, 99).first(oldDevice).build();
      const longer = new TestListBuilder(USER_ID, 99)
        .first(oldDevice)
        .add(oldDevice, createDevice())
        .build();
      db.e2eeDeviceList.findFirst.mockResolvedValue(listRow(newest));
      tx.e2eeDevice.findFirst.mockResolvedValue({ id: 'device-1' });
      tx.$queryRaw
        .mockResolvedValueOnce([{ id: USER_ID }])
        .mockResolvedValueOnce([listRow(newest)])
        .mockResolvedValueOnce([{ total: 100n }]);
      tx.e2eeDeviceList.findUnique.mockResolvedValue({
        ...listRow(stored),
        id: 'list-old',
      });

      const head = await service.createList(USER_ID, 'session-1', {
        entries: b64(longer.bytes),
      });

      expect(head).toEqual({
        userId: USER_ID,
        generation: 100,
        number: 1,
        head: b64(newest.head),
        sessionUnknown: [],
      });
      expect(tx.e2eeDeviceList.update).toHaveBeenCalledWith({
        where: { id: 'list-old' },
        data: {
          entries: Uint8Array.from(longer.bytes),
          number: 2n,
          head: Uint8Array.from(longer.head),
        },
      });
      expect(tx.e2eeDeviceList.create).not.toHaveBeenCalled();
      expect(tx.e2eeDevice.findMany).not.toHaveBeenCalled();
      expect(websocketService.sendToRooms).not.toHaveBeenCalled();
    });

    it('refuses a fork of an older row with that row’s head', async () => {
      const newest = new TestListBuilder(USER_ID, 100)
        .first(createDevice())
        .build();
      const oldDevice = createDevice();
      const stored = new TestListBuilder(USER_ID, 99)
        .first(oldDevice)
        .add(oldDevice, createDevice())
        .build();
      const forked = new TestListBuilder(USER_ID, 99)
        .first(oldDevice)
        .add(oldDevice, createDevice())
        .build();
      db.e2eeDeviceList.findFirst.mockResolvedValue(listRow(newest));
      tx.e2eeDevice.findFirst.mockResolvedValue({ id: 'device-1' });
      tx.$queryRaw
        .mockResolvedValueOnce([{ id: USER_ID }])
        .mockResolvedValueOnce([listRow(newest)]);
      tx.e2eeDeviceList.findUnique.mockResolvedValue({
        ...listRow(stored),
        id: 'list-old',
      });

      let error: unknown;
      try {
        await service.createList(USER_ID, 'session-1', {
          entries: b64(forked.bytes),
        });
      } catch (caught) {
        error = caught;
      }

      expect(error).toBeInstanceOf(ConflictException);
      expect((error as ConflictException).getResponse()).toMatchObject({
        statusCode: 409,
        errorCode: ErrorCode.CONFLICT,
        generation: 99,
        number: 2,
        head: b64(stored.head),
      });
      expect(tx.e2eeDeviceList.update).not.toHaveBeenCalled();
      expect(tx.e2eeDeviceList.create).not.toHaveBeenCalled();
    });

    it('refuses an older list from a session without a listed app device, with the newest head', async () => {
      const newest = new TestListBuilder(USER_ID, 100)
        .first(createDevice())
        .build();
      const older = new TestListBuilder(USER_ID, 99)
        .first(createDevice())
        .build();
      db.e2eeDeviceList.findFirst.mockResolvedValue(listRow(newest));
      tx.e2eeDevice.findFirst.mockResolvedValue(null);
      tx.$queryRaw
        .mockResolvedValueOnce([{ id: USER_ID }])
        .mockResolvedValueOnce([listRow(newest)]);

      await expect(
        service.createList(USER_ID, 'session-1', {
          entries: b64(older.bytes),
        }),
      ).rejects.toMatchObject({
        response: {
          errorCode: ErrorCode.CONFLICT,
          generation: 100,
          head: b64(newest.head),
        },
      });
      expect(tx.e2eeDevice.findFirst).toHaveBeenCalledWith({
        where: {
          userId: USER_ID,
          sessionId: 'session-1',
          role: 1,
          status: 'LISTED',
        },
        select: { id: true },
      });
      expect(tx.e2eeDeviceList.create).not.toHaveBeenCalled();
    });

    it('refuses a new older list when the person already has fifty', async () => {
      const newest = new TestListBuilder(USER_ID, 100)
        .first(createDevice())
        .build();
      const older = new TestListBuilder(USER_ID, 99)
        .first(createDevice())
        .build();
      db.e2eeDeviceList.findFirst.mockResolvedValue(listRow(newest));
      tx.e2eeDevice.findFirst.mockResolvedValue({ id: 'device-1' });
      tx.$queryRaw
        .mockResolvedValueOnce([{ id: USER_ID }])
        .mockResolvedValueOnce([listRow(newest)]);
      tx.e2eeDeviceList.findUnique.mockResolvedValue(null);
      tx.e2eeDeviceList.count.mockResolvedValue(50);

      let error: unknown;
      try {
        await service.createList(USER_ID, 'session-1', {
          entries: b64(older.bytes),
        });
      } catch (caught) {
        error = caught;
      }

      expect(error).toBeInstanceOf(ConflictException);
      expect((error as ConflictException).getResponse()).toMatchObject({
        statusCode: 409,
        errorCode: ErrorCode.E2EE_LISTS_FULL,
      });
      expect(tx.e2eeDeviceList.create).not.toHaveBeenCalled();
    });
  });

  describe('cleanWaitingDevices', () => {
    it('drops old waiting devices with no live session', async () => {
      db.e2eeDevice.findMany.mockResolvedValue([
        { id: 'live', userId: 'u1', sessionId: 's1' },
        { id: 'gone', userId: 'u1', sessionId: 's2' },
        { id: 'no-session', userId: 'u1', sessionId: null },
      ]);
      db.refreshToken.findMany.mockResolvedValue([
        { userId: 'u1', familyId: 's1' },
      ]);
      db.e2eeDevice.deleteMany.mockResolvedValue({ count: 2 });

      await expect(service.cleanWaitingDevices()).resolves.toBe(2);

      // With the age condition again, for a device registered meanwhile
      expect(db.e2eeDevice.deleteMany).toHaveBeenCalledWith({
        where: {
          AND: [
            {
              status: 'WAITING',
              OR: [
                { lastUsedAt: null },
                { lastUsedAt: { lt: expect.any(Date) } },
              ],
            },
            {
              OR: [
                { userId: 'u1', id: 'gone' },
                { userId: 'u1', id: 'no-session' },
              ],
            },
          ],
        },
      });
    });
  });

  it('announces a handover note to the user only, and never throws', () => {
    service.announceHandover('user-1', 'device-1');
    expect(websocketService.sendToRoom).toHaveBeenCalledWith(
      'user:user-1',
      ServerEvents.E2EE_DEVICE_ADDED,
      { deviceId: 'device-1' },
    );
    websocketService.sendToRoom.mockImplementation(() => {
      throw new Error('no sockets');
    });
    expect(() => service.announceHandover('user-1', 'device-1')).not.toThrow();
  });
});
