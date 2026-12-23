import { TestBed } from '@suites/unit';
import {
  PresenceService,
  computePresenceStatus,
  IDLE_DISPLAY_GRACE_MS,
  STALE_AFTER_MS,
} from './presence.service';
import { REDIS_CLIENT } from '@/redis/redis.constants';
import { DatabaseService } from '@/database/database.service';
import { RoomName } from '@/common/utils/room-name.util';
import { WebsocketService } from '@/websocket/websocket.service';
import { ServerEvents } from '@semaphore-chat/shared';

describe('PresenceService', () => {
  let service: PresenceService;
  let websocketService: { sendToRooms: jest.Mock };
  let mockRedis: Record<string, jest.Mock>;
  let mockDb: {
    membership: { findMany: jest.Mock };
    directMessageGroupMember: { findMany: jest.Mock };
    friendship: { findMany: jest.Mock };
    user: { updateMany: jest.Mock; findUnique: jest.Mock };
  };

  beforeEach(async () => {
    mockRedis = {
      sadd: jest.fn(),
      srem: jest.fn(),
      scard: jest.fn(),
      smembers: jest.fn(),
      expire: jest.fn(),
      get: jest.fn(),
      set: jest.fn(),
      del: jest.fn(),
      hset: jest.fn(),
      hsetnx: jest.fn(),
      hget: jest.fn(),
      hdel: jest.fn(),
      hgetall: jest.fn(),
      hmget: jest.fn(),
      mget: jest.fn(),
      zadd: jest.fn(),
      zrem: jest.fn(),
      zremrangebyscore: jest.fn(),
      zrangebyscore: jest.fn(),
      zcount: jest.fn().mockResolvedValue(0),
      exists: jest.fn().mockResolvedValue(1),
      eval: jest.fn(),
      multi: jest.fn(),
    };

    mockDb = {
      membership: { findMany: jest.fn().mockResolvedValue([]) },
      directMessageGroupMember: { findMany: jest.fn().mockResolvedValue([]) },
      friendship: { findMany: jest.fn().mockResolvedValue([]) },
      user: {
        updateMany: jest.fn().mockResolvedValue({ count: 1 }),
        findUnique: jest.fn(),
      },
    };

    const { unit, unitRef } = await TestBed.solitary(PresenceService)
      .mock(REDIS_CLIENT)
      .final(mockRedis)
      .mock(DatabaseService)
      .final(mockDb)
      .compile();

    service = unit;
    websocketService = unitRef.get(WebsocketService);
  });

  afterEach(() => {
    jest.clearAllMocks();
  });

  it('should be defined', () => {
    expect(service).toBeDefined();
  });

  describe('addConnection', () => {
    it('should return true when adding first connection (user goes online)', async () => {
      const userId = 'user-123';
      const connectionId = 'conn-1';

      mockRedis.sadd.mockResolvedValue(1);
      mockRedis.expire.mockResolvedValue(1);
      mockRedis.scard.mockResolvedValue(1); // First connection
      mockRedis.set.mockResolvedValue('OK');

      const result = await service.addConnection(userId, connectionId);

      expect(result).toBe(true);
      expect(mockRedis.sadd).toHaveBeenCalledWith(
        'presence:connections:user-123',
        'conn-1',
      );
      expect(mockRedis.scard).toHaveBeenCalledWith(
        'presence:connections:user-123',
      );
      expect(mockRedis.sadd).toHaveBeenCalledWith(
        'presence:online-users',
        userId,
      );
      expect(mockRedis.set).toHaveBeenCalledWith(
        'presence:user:user-123',
        '1',
        'EX',
        60,
      );
    });

    it('should return false when adding subsequent connection (user already online)', async () => {
      const userId = 'user-456';
      const connectionId = 'conn-2';

      mockRedis.sadd.mockResolvedValue(1);
      mockRedis.expire.mockResolvedValue(1);
      mockRedis.scard.mockResolvedValue(2); // Second connection
      mockRedis.set.mockResolvedValue('OK');

      const result = await service.addConnection(userId, connectionId);

      expect(result).toBe(false);
      expect(mockRedis.sadd).toHaveBeenCalledWith(
        'presence:connections:user-456',
        'conn-2',
      );
      expect(mockRedis.set).toHaveBeenCalledWith(
        'presence:user:user-456',
        '1',
        'EX',
        60,
      );
    });

    it('should use custom TTL when provided', async () => {
      const userId = 'user-789';
      const connectionId = 'conn-3';
      const customTtl = 120;

      mockRedis.sadd.mockResolvedValue(1);
      mockRedis.expire.mockResolvedValue(1);
      mockRedis.scard.mockResolvedValue(1);
      mockRedis.set.mockResolvedValue('OK');

      await service.addConnection(userId, connectionId, customTtl);

      expect(mockRedis.expire).toHaveBeenCalledWith(
        'presence:connections:user-789',
        120,
      );
      expect(mockRedis.set).toHaveBeenCalledWith(
        'presence:user:user-789',
        '1',
        'EX',
        120,
      );
    });
  });

  describe('removeConnection', () => {
    it('should return true when removing last connection (user goes offline)', async () => {
      const userId = 'user-123';
      const connectionId = 'conn-1';

      mockRedis.srem.mockResolvedValue(1);
      mockRedis.scard.mockResolvedValue(0); // No connections left
      mockRedis.del.mockResolvedValue(1);

      const result = await service.removeConnection(userId, connectionId);

      expect(result).toBe(true);
      expect(mockRedis.srem).toHaveBeenCalledWith(
        'presence:connections:user-123',
        'conn-1',
      );
      expect(mockRedis.srem).toHaveBeenCalledWith(
        'presence:online-users',
        userId,
      );
      expect(mockRedis.del).toHaveBeenCalledWith('presence:user:user-123');
      expect(mockRedis.del).toHaveBeenCalledWith(
        'presence:connections:user-123',
      );
      expect(mockRedis.del).toHaveBeenCalledWith('presence:seen:user-123');
      expect(mockRedis.del).toHaveBeenCalledWith('presence:status:user-123');
      expect(mockRedis.zrem).toHaveBeenCalledWith(
        'presence:seen:user-123',
        'conn-1',
      );
    });

    it('should return false when user still has other connections', async () => {
      const userId = 'user-456';
      const connectionId = 'conn-2';

      mockRedis.srem.mockResolvedValue(1);
      mockRedis.scard.mockResolvedValue(1); // Still has 1 connection

      const result = await service.removeConnection(userId, connectionId);

      expect(result).toBe(false);
      expect(mockRedis.srem).toHaveBeenCalledWith(
        'presence:connections:user-456',
        'conn-2',
      );
      expect(mockRedis.srem).toHaveBeenCalledTimes(1); // Only connection removal
      expect(mockRedis.del).not.toHaveBeenCalled();
    });
  });

  describe('touchLastActive', () => {
    it('writes once for two heartbeats within the Redis window', async () => {
      mockRedis.set.mockResolvedValueOnce('OK').mockResolvedValueOnce(null);

      await service.touchLastActive('user-123');
      await service.touchLastActive('user-123');

      expect(mockRedis.set).toHaveBeenNthCalledWith(
        1,
        'presence:last-active:user-123',
        '1',
        'EX',
        300,
        'NX',
      );
      expect(mockRedis.set).toHaveBeenNthCalledWith(
        2,
        'presence:last-active:user-123',
        '1',
        'EX',
        300,
        'NX',
      );
      expect(mockDb.user.updateMany).toHaveBeenCalledTimes(1);
      expect(mockDb.user.updateMany).toHaveBeenCalledWith({
        where: { id: 'user-123' },
        data: { lastActiveAt: expect.any(Date) },
      });
    });

    it('forces a write and refreshes the Redis key on the last disconnect', async () => {
      mockRedis.set.mockResolvedValue('OK');

      await service.touchLastActive('user-123', true);

      expect(mockRedis.set).toHaveBeenCalledWith(
        'presence:last-active:user-123',
        '1',
        'EX',
        300,
      );
      expect(mockDb.user.updateMany).toHaveBeenCalledTimes(1);
      expect(mockDb.user.updateMany).toHaveBeenCalledWith({
        where: { id: 'user-123' },
        data: { lastActiveAt: expect.any(Date) },
      });
    });

    it('logs the user id and does not throw when the database write fails', async () => {
      mockRedis.set.mockResolvedValue('OK');
      mockDb.user.updateMany.mockRejectedValue(new Error('db down'));
      const loggerSpy = jest
        .spyOn(service['logger'], 'error')
        .mockImplementation(() => undefined);

      await expect(
        service.touchLastActive('user-123'),
      ).resolves.toBeUndefined();

      expect(loggerSpy).toHaveBeenCalledWith(
        expect.stringContaining('user-123'),
        expect.any(String),
      );
    });
  });

  describe('refreshPresence', () => {
    it('should refresh TTL with default value', async () => {
      const userId = 'user-123';

      mockRedis.expire.mockResolvedValue(1);
      mockRedis.set.mockResolvedValue('OK');

      await service.refreshPresence(userId);

      expect(mockRedis.expire).toHaveBeenCalledWith(
        'presence:connections:user-123',
        60,
      );
      expect(mockRedis.set).toHaveBeenCalledWith(
        'presence:user:user-123',
        '1',
        'EX',
        60,
      );
    });

    it('should refresh TTL with custom value', async () => {
      const userId = 'user-456';
      const customTtl = 300;

      mockRedis.expire.mockResolvedValue(1);
      mockRedis.set.mockResolvedValue('OK');

      await service.refreshPresence(userId, customTtl);

      expect(mockRedis.expire).toHaveBeenCalledWith(
        'presence:connections:user-456',
        300,
      );
      expect(mockRedis.set).toHaveBeenCalledWith(
        'presence:user:user-456',
        '1',
        'EX',
        300,
      );
    });
  });

  describe('setOnline (deprecated)', () => {
    it('should mark user as online', async () => {
      const userId = 'user-123';

      mockRedis.sadd.mockResolvedValue(1);
      mockRedis.set.mockResolvedValue('OK');

      await service.setOnline(userId);

      expect(mockRedis.sadd).toHaveBeenCalledWith(
        'presence:online-users',
        userId,
      );
      expect(mockRedis.set).toHaveBeenCalledWith(
        'presence:user:user-123',
        '1',
        'EX',
        60,
      );
    });

    it('should use custom TTL', async () => {
      const userId = 'user-456';
      const customTtl = 180;

      mockRedis.sadd.mockResolvedValue(1);
      mockRedis.set.mockResolvedValue('OK');

      await service.setOnline(userId, customTtl);

      expect(mockRedis.set).toHaveBeenCalledWith(
        'presence:user:user-456',
        '1',
        'EX',
        180,
      );
    });
  });

  describe('setOffline (deprecated)', () => {
    it('should mark user as offline and clean up data', async () => {
      const userId = 'user-123';

      mockRedis.srem.mockResolvedValue(1);
      mockRedis.del.mockResolvedValue(1);

      await service.setOffline(userId);

      expect(mockRedis.srem).toHaveBeenCalledWith(
        'presence:online-users',
        userId,
      );
      expect(mockRedis.del).toHaveBeenCalledWith('presence:user:user-123');
      expect(mockRedis.del).toHaveBeenCalledWith(
        'presence:connections:user-123',
      );
    });
  });

  describe('isOnline', () => {
    it('should return true when user is online', async () => {
      const userId = 'user-123';

      mockRedis.get.mockResolvedValue('1');

      const result = await service.isOnline(userId);

      expect(result).toBe(true);
      expect(mockRedis.get).toHaveBeenCalledWith('presence:user:user-123');
    });

    it('should return false when user is offline', async () => {
      const userId = 'user-456';

      mockRedis.get.mockResolvedValue(null);

      const result = await service.isOnline(userId);

      expect(result).toBe(false);
      expect(mockRedis.get).toHaveBeenCalledWith('presence:user:user-456');
    });

    it('should return false when presence key does not exist', async () => {
      const userId = 'user-789';

      mockRedis.get.mockResolvedValue('');

      const result = await service.isOnline(userId);

      expect(result).toBe(false);
    });
  });

  describe('areOnline', () => {
    it('should return presence for multiple users via mget', async () => {
      mockRedis.mget.mockResolvedValue(['1', null, '1']);

      const result = await service.areOnline(['u1', 'u2', 'u3']);

      expect(result).toEqual({ u1: true, u2: false, u3: true });
      expect(mockRedis.mget).toHaveBeenCalledWith(
        'presence:user:u1',
        'presence:user:u2',
        'presence:user:u3',
      );
    });

    it('should return empty object for empty input', async () => {
      const result = await service.areOnline([]);

      expect(result).toEqual({});
      expect(mockRedis.mget).not.toHaveBeenCalled();
    });
  });

  describe('getOnlineUsers', () => {
    it('should return all online user IDs', async () => {
      const onlineUsers = ['user-1', 'user-2', 'user-3'];

      mockRedis.smembers.mockResolvedValue(onlineUsers);

      const result = await service.getOnlineUsers();

      expect(result).toEqual(onlineUsers);
      expect(mockRedis.smembers).toHaveBeenCalledWith('presence:online-users');
    });

    it('should return empty array when no users online', async () => {
      mockRedis.smembers.mockResolvedValue([]);

      const result = await service.getOnlineUsers();

      expect(result).toEqual([]);
    });
  });

  describe('cleanupExpired', () => {
    beforeEach(() => {
      mockDb.user.findUnique.mockResolvedValue({
        username: 'gone',
        displayName: 'Gone',
        avatarUrl: null,
      });
      mockDb.membership.findMany.mockResolvedValue([{ communityId: 'c1' }]);
    });

    it('expires only the users whose presence key is gone, and says so', async () => {
      mockRedis.smembers.mockResolvedValue(['user-1', 'user-2']);
      mockRedis.get.mockImplementation((key: string) =>
        Promise.resolve(key === 'presence:user:user-1' ? '1' : null),
      );
      mockRedis.eval.mockResolvedValue(1);

      await service.cleanupExpired();

      expect(mockRedis.eval).toHaveBeenCalledTimes(1);
      expect(websocketService.sendToRooms).toHaveBeenCalledWith(
        [RoomName.community('c1')],
        ServerEvents.USER_OFFLINE,
        {
          userId: 'user-2',
          username: 'gone',
          displayName: 'Gone',
          avatarUrl: null,
          status: 'offline',
        },
      );
    });

    it('says nothing when the script kept or another replica removed them', async () => {
      mockRedis.smembers.mockResolvedValue(['user-1']);
      mockRedis.get.mockResolvedValue(null);
      mockRedis.eval.mockResolvedValue(0);

      await service.cleanupExpired();

      expect(websocketService.sendToRooms).not.toHaveBeenCalled();
    });

    it('says nothing when they are back by the time it would', async () => {
      mockRedis.smembers.mockResolvedValue(['user-1']);
      mockRedis.get.mockResolvedValueOnce(null).mockResolvedValue('1');
      mockRedis.eval.mockResolvedValue(1);

      await service.cleanupExpired();

      expect(websocketService.sendToRooms).not.toHaveBeenCalled();
    });

    it('carries on when one announcement fails', async () => {
      mockRedis.smembers.mockResolvedValue(['user-1', 'user-2']);
      mockRedis.get.mockResolvedValue(null);
      mockRedis.eval.mockResolvedValue(1);
      mockDb.user.findUnique.mockRejectedValueOnce(new Error('db'));

      await service.cleanupExpired();

      expect(websocketService.sendToRooms).toHaveBeenCalledTimes(1);
    });

    it('should handle empty online users list', async () => {
      mockRedis.smembers.mockResolvedValue([]);

      await service.cleanupExpired();

      expect(mockRedis.get).not.toHaveBeenCalled();
      expect(mockRedis.eval).not.toHaveBeenCalled();
    });
  });

  describe('setConnectionIdle', () => {
    afterEach(() => {
      jest.restoreAllMocks();
    });

    it('sets the idle start time in Redis with HSETNX when idle is true', async () => {
      jest.spyOn(Date, 'now').mockReturnValue(1_700_000_000_000);
      mockRedis.hsetnx.mockResolvedValue(1);
      mockRedis.expire.mockResolvedValue(1);

      await service.setConnectionIdle('user-1', 'conn-1', true);

      expect(mockRedis.hsetnx).toHaveBeenCalledWith(
        'presence:idle:user-1',
        'conn-1',
        '1700000000000',
      );
      expect(mockRedis.hset).not.toHaveBeenCalled();
      expect(mockRedis.expire).toHaveBeenCalledWith('presence:idle:user-1', 60);
    });

    it('keeps the first idle time across repeated heartbeats', async () => {
      const values = new Map<string, string>();
      mockRedis.hsetnx.mockImplementation(
        (_key: string, field: string, value: string) => {
          if (values.has(field)) return Promise.resolve(0);
          values.set(field, value);
          return Promise.resolve(1);
        },
      );
      mockRedis.hget.mockImplementation((_key: string, field: string) =>
        Promise.resolve(values.get(field) ?? null),
      );
      jest
        .spyOn(Date, 'now')
        .mockReturnValueOnce(1000)
        .mockReturnValueOnce(2000);

      await service.setConnectionIdle('user-1', 'conn-1', true);
      await service.setConnectionIdle('user-1', 'conn-1', true);

      expect(mockRedis.hsetnx).toHaveBeenNthCalledWith(
        1,
        'presence:idle:user-1',
        'conn-1',
        '1000',
      );
      expect(mockRedis.hsetnx).toHaveBeenNthCalledWith(
        2,
        'presence:idle:user-1',
        'conn-1',
        '2000',
      );
      expect(values.get('conn-1')).toBe('1000');
      expect(mockRedis.hset).not.toHaveBeenCalled();
    });

    it('replaces a value from before idle start times once', async () => {
      jest.spyOn(Date, 'now').mockReturnValue(5000);
      mockRedis.hsetnx.mockResolvedValue(0);
      mockRedis.hget.mockResolvedValue('1');

      await service.setConnectionIdle('user-1', 'conn-1', true);

      expect(mockRedis.hset).toHaveBeenCalledWith(
        'presence:idle:user-1',
        'conn-1',
        '5000',
      );
    });

    it('removes the idle entry when idle is false', async () => {
      mockRedis.hdel.mockResolvedValue(1);
      mockRedis.expire.mockResolvedValue(1);

      await service.setConnectionIdle('user-1', 'conn-1', false);

      expect(mockRedis.hdel).toHaveBeenCalledWith(
        'presence:idle:user-1',
        'conn-1',
      );
      expect(mockRedis.expire).toHaveBeenCalledWith('presence:idle:user-1', 60);
    });
  });

  describe('touchSeen', () => {
    it('records the heartbeat, prunes stale entries and refreshes the TTL', async () => {
      mockRedis.zadd.mockResolvedValue(1);
      mockRedis.zremrangebyscore.mockResolvedValue(0);
      mockRedis.expire.mockResolvedValue(1);
      const now = 1_700_000_000_000;

      await service.touchSeen('user-1', 'conn-1', now);

      expect(mockRedis.zadd).toHaveBeenCalledWith(
        'presence:seen:user-1',
        now,
        'conn-1',
      );
      expect(mockRedis.zremrangebyscore).toHaveBeenCalledWith(
        'presence:seen:user-1',
        '-inf',
        now - STALE_AFTER_MS,
      );
      expect(mockRedis.expire).toHaveBeenCalledWith('presence:seen:user-1', 60);
    });
  });

  describe('computePresenceStatus (pure)', () => {
    const now = 1_000_000_000;
    const grace = 300_000;

    it('is offline with no live connections', () => {
      expect(computePresenceStatus([], {}, now, grace)).toBe('offline');
    });

    it('keeps a user online when one live connection is active and another idle', () => {
      expect(
        computePresenceStatus(
          ['active', 'idle'],
          { idle: String(now - grace - 1) },
          now,
          grace,
        ),
      ).toBe('online');
    });

    it('keeps a user online while every idle connection is under the grace', () => {
      expect(
        computePresenceStatus(
          ['conn-1', 'conn-2'],
          {
            'conn-1': String(now - grace - 1),
            'conn-2': String(now - grace + 1),
          },
          now,
          grace,
        ),
      ).toBe('online');
    });

    it('is idle once every idle connection is at or past the grace', () => {
      expect(
        computePresenceStatus(
          ['conn-1', 'conn-2'],
          { 'conn-1': String(now - grace - 1), 'conn-2': String(now - grace) },
          now,
          grace,
        ),
      ).toBe('idle');
    });

    it('uses the latest idle start time', () => {
      const later = now - grace - 1_000;
      expect(
        computePresenceStatus(
          ['old', 'new'],
          { old: String(now - grace * 2), new: String(later) },
          now,
          grace,
        ),
      ).toBe('idle');
    });

    it('treats a legacy "1" idle value as idle since now', () => {
      expect(
        computePresenceStatus(['conn-1'], { 'conn-1': '1' }, now, grace),
      ).toBe('online');
    });

    it('only considers the live connections it is given (a stale one is ignored)', () => {
      expect(
        computePresenceStatus(
          ['live-idle'],
          { 'live-idle': String(now - grace), stale: undefined },
          now,
          grace,
        ),
      ).toBe('idle');
    });
  });

  describe('computeStatus', () => {
    function mockMulti(live: string[], idle: Record<string, string>) {
      const chain = {
        zrangebyscore: jest.fn().mockReturnThis(),
        hgetall: jest.fn().mockReturnThis(),
        exec: jest.fn().mockResolvedValue([
          [null, live],
          [null, idle],
        ]),
      };
      mockRedis.multi.mockReturnValue(chain);
      return chain;
    }

    afterEach(() => {
      delete process.env.PRESENCE_IDLE_GRACE_MS;
    });

    it('reads live connections and idle times in one MULTI round trip', async () => {
      const now = 1_000_000_000;
      const chain = mockMulti(['conn-1'], { 'conn-1': String(now - 1000) });

      const status = await service.computeStatus('user-1', now);

      expect(status).toBe('online');
      expect(mockRedis.multi).toHaveBeenCalledTimes(1);
      expect(chain.zrangebyscore).toHaveBeenCalledWith(
        'presence:seen:user-1',
        now - STALE_AFTER_MS,
        '+inf',
      );
      expect(chain.hgetall).toHaveBeenCalledWith('presence:idle:user-1');
      expect(chain.exec).toHaveBeenCalledTimes(1);
    });

    it('uses PRESENCE_IDLE_GRACE_MS when valid', async () => {
      process.env.PRESENCE_IDLE_GRACE_MS = '1000';
      const now = 1_000_000_000;
      mockMulti(['conn-1'], { 'conn-1': String(now - 1500) });

      await expect(service.computeStatus('user-1', now)).resolves.toBe('idle');
    });

    it('falls back to five minutes for an invalid grace', async () => {
      process.env.PRESENCE_IDLE_GRACE_MS = 'nope';
      const now = 1_000_000_000;
      mockMulti(['conn-1'], {
        'conn-1': String(now - IDLE_DISPLAY_GRACE_MS + 1000),
      });

      await expect(service.computeStatus('user-1', now)).resolves.toBe(
        'online',
      );
    });
  });

  describe('updateStatus', () => {
    afterEach(() => {
      delete process.env.PRESENCE_IDLE_GRACE_MS;
    });

    it('runs the atomic Lua script and reports changed on the first connection', async () => {
      process.env.PRESENCE_IDLE_GRACE_MS = '1000';
      mockRedis.eval.mockResolvedValue(['online', null]);

      const result = await service.updateStatus('user-1', 1_000_000);

      expect(result).toEqual({ changed: true, status: 'online' });
      expect(mockRedis.eval).toHaveBeenCalledWith(
        expect.any(String),
        3,
        'presence:seen:user-1',
        'presence:idle:user-1',
        'presence:status:user-1',
        '1000000',
        String(STALE_AFTER_MS),
        '1000',
        '60',
      );
      expect(mockRedis.multi).not.toHaveBeenCalled();
    });

    it('reports unchanged when the previous status equals the new one', async () => {
      mockRedis.eval.mockResolvedValue(['online', 'online']);

      await expect(service.updateStatus('user-1')).resolves.toEqual({
        changed: false,
        status: 'online',
      });
    });

    it('reports changed when the status flips online -> idle', async () => {
      mockRedis.eval.mockResolvedValue(['idle', 'online']);

      await expect(service.updateStatus('user-1', 2000)).resolves.toEqual({
        changed: true,
        status: 'idle',
      });
    });

    it('deletes the status key in the script when offline and does not broadcast', async () => {
      mockRedis.eval.mockResolvedValue(['offline', null]);

      await expect(service.updateStatus('user-1')).resolves.toEqual({
        changed: false,
        status: 'offline',
      });
      expect(mockRedis.eval).toHaveBeenCalledWith(
        expect.stringContaining('DEL'),
        3,
        'presence:seen:user-1',
        'presence:idle:user-1',
        'presence:status:user-1',
        expect.any(String),
        String(STALE_AFTER_MS),
        String(IDLE_DISPLAY_GRACE_MS),
        '60',
      );
      expect(mockRedis.del).not.toHaveBeenCalled();
      expect(mockRedis.multi).not.toHaveBeenCalled();
    });
  });

  describe('currentStatus', () => {
    it('returns the stored status or null', async () => {
      mockRedis.get.mockResolvedValueOnce('idle');
      await expect(service.currentStatus('user-1')).resolves.toBe('idle');
      expect(mockRedis.get).toHaveBeenCalledWith('presence:status:user-1');

      mockRedis.get.mockResolvedValueOnce(null);
      await expect(service.currentStatus('user-1')).resolves.toBeNull();
    });
  });

  describe('isActive', () => {
    it('should return false when user is offline', async () => {
      mockRedis.get.mockResolvedValue(null);

      const result = await service.isActive('user-1');

      expect(result).toBe(false);
    });

    it('should return false when user is online but has no live connections', async () => {
      mockRedis.get.mockResolvedValue('1');
      mockRedis.zrangebyscore.mockResolvedValue([]);

      const result = await service.isActive('user-1');

      expect(result).toBe(false);
      expect(mockRedis.hmget).not.toHaveBeenCalled();
    });

    it('should return true when user has at least one non-idle live connection', async () => {
      mockRedis.get.mockResolvedValue('1');
      mockRedis.zrangebyscore.mockResolvedValue(['conn-1', 'conn-2']);
      // conn-1 is idle (timestamp), conn-2 is not idle (null)
      mockRedis.hmget.mockResolvedValue(['1000', null]);

      const result = await service.isActive('user-1');

      expect(result).toBe(true);
      expect(mockRedis.zrangebyscore).toHaveBeenCalledWith(
        'presence:seen:user-1',
        expect.any(Number),
        '+inf',
      );
    });

    it('should return false when all live connections are idle', async () => {
      mockRedis.get.mockResolvedValue('1');
      mockRedis.zrangebyscore.mockResolvedValue(['conn-1', 'conn-2']);
      mockRedis.hmget.mockResolvedValue(['1000', '1000']);

      const result = await service.isActive('user-1');

      expect(result).toBe(false);
    });

    it('should ignore stale connections not returned as live', async () => {
      mockRedis.get.mockResolvedValue('1');
      mockRedis.zrangebyscore.mockResolvedValue(['conn-idle']);
      mockRedis.hmget.mockResolvedValue(['1000']);

      await expect(service.isActive('user-1')).resolves.toBe(false);
      expect(mockRedis.hmget).toHaveBeenCalledWith(
        'presence:idle:user-1',
        'conn-idle',
      );
    });

    it('falls back to the connections set when the seen key does not exist', async () => {
      mockRedis.get.mockResolvedValue('1');
      mockRedis.exists.mockResolvedValue(0);
      mockRedis.smembers.mockResolvedValue(['conn-1', 'conn-2']);
      mockRedis.hmget.mockResolvedValue(['1000', null]);

      await expect(service.isActive('user-1')).resolves.toBe(true);
      expect(mockRedis.smembers).toHaveBeenCalledWith(
        'presence:connections:user-1',
      );
      expect(mockRedis.hmget).toHaveBeenCalledWith(
        'presence:idle:user-1',
        'conn-1',
        'conn-2',
      );
      expect(mockRedis.zrangebyscore).not.toHaveBeenCalled();
    });

    it('checks only live seen connections when the seen key exists', async () => {
      mockRedis.get.mockResolvedValue('1');
      mockRedis.exists.mockResolvedValue(1);
      mockRedis.zrangebyscore.mockResolvedValue(['live']);
      mockRedis.hmget.mockResolvedValue(['1000']);

      await expect(service.isActive('user-1')).resolves.toBe(false);
      expect(mockRedis.smembers).not.toHaveBeenCalled();
      expect(mockRedis.hmget).toHaveBeenCalledWith(
        'presence:idle:user-1',
        'live',
      );
    });
  });

  describe('removeConnection (idle cleanup)', () => {
    it('should clean up idle hash entry when removing a connection', async () => {
      mockRedis.srem.mockResolvedValue(1);
      mockRedis.hdel.mockResolvedValue(1);
      mockRedis.scard.mockResolvedValue(1); // Still has connections

      await service.removeConnection('user-1', 'conn-1');

      expect(mockRedis.hdel).toHaveBeenCalledWith(
        'presence:idle:user-1',
        'conn-1',
      );
    });

    it('should delete entire idle hash when last connection removed', async () => {
      mockRedis.srem.mockResolvedValue(1);
      mockRedis.hdel.mockResolvedValue(1);
      mockRedis.scard.mockResolvedValue(0);
      mockRedis.del.mockResolvedValue(1);

      await service.removeConnection('user-1', 'conn-1');

      expect(mockRedis.del).toHaveBeenCalledWith('presence:idle:user-1');
    });
  });

  describe('presenceAudienceRooms', () => {
    it('returns community, DM group and accepted-friend user rooms', async () => {
      mockDb.membership.findMany.mockResolvedValue([{ communityId: 'c1' }]);
      mockDb.directMessageGroupMember.findMany.mockResolvedValue([
        { groupId: 'g1' },
      ]);
      mockDb.friendship.findMany.mockResolvedValue([
        { userAId: 'me', userBId: 'f1' },
        { userAId: 'f2', userBId: 'me' },
      ]);

      const rooms = await service.presenceAudienceRooms('me');

      expect(rooms.sort()).toEqual(
        [
          RoomName.community('c1'),
          RoomName.dmGroup('g1'),
          RoomName.user('f1'),
          RoomName.user('f2'),
        ].sort(),
      );
      expect(mockDb.friendship.findMany).toHaveBeenCalledWith(
        expect.objectContaining({
          where: expect.objectContaining({ status: 'ACCEPTED' }),
        }),
      );
    });

    it('returns an empty list with no communities, friends or DMs', async () => {
      expect(await service.presenceAudienceRooms('loner')).toEqual([]);
    });
  });

  describe('visibleUserIds', () => {
    const viewer = 'viewer';

    it('includes self, shared-community users, accepted friends and DM partners; excludes strangers and pending friends', async () => {
      mockDb.membership.findMany
        .mockResolvedValueOnce([{ communityId: 'c1' }]) // viewer's communities
        .mockResolvedValueOnce([{ userId: 'mate' }]); // targets in them
      mockDb.directMessageGroupMember.findMany
        .mockResolvedValueOnce([{ groupId: 'g1' }])
        .mockResolvedValueOnce([{ userId: 'dm-partner' }]);
      // the where clause filters ACCEPTED in the DB; a pending request is not returned
      mockDb.friendship.findMany.mockResolvedValue([
        { userAId: viewer, userBId: 'friend' },
      ]);

      const visible = await service.visibleUserIds(viewer, [
        viewer,
        'mate',
        'friend',
        'dm-partner',
        'stranger',
        'pending-friend',
      ]);

      expect([...visible].sort()).toEqual(
        [viewer, 'mate', 'friend', 'dm-partner'].sort(),
      );
      expect(mockDb.friendship.findMany).toHaveBeenCalledWith(
        expect.objectContaining({
          where: expect.objectContaining({ status: 'ACCEPTED' }),
        }),
      );
    });

    it('returns only the viewer when nothing is shared', async () => {
      const visible = await service.visibleUserIds(viewer, [viewer, 'x']);
      expect([...visible]).toEqual([viewer]);
    });

    it('does no queries for an empty list', async () => {
      expect((await service.visibleUserIds(viewer, [])).size).toBe(0);
      expect(mockDb.membership.findMany).not.toHaveBeenCalled();
    });
  });

  describe('areIdle', () => {
    it('maps the status keys to idle booleans in one MGET', async () => {
      mockRedis.mget.mockResolvedValue(['idle', 'online', null]);

      await expect(service.areIdle(['u1', 'u2', 'u3'])).resolves.toEqual({
        u1: true,
        u2: false,
        u3: false,
      });
      expect(mockRedis.mget).toHaveBeenCalledWith(
        'presence:status:u1',
        'presence:status:u2',
        'presence:status:u3',
      );
    });

    it('does no Redis call for an empty input', async () => {
      await expect(service.areIdle([])).resolves.toEqual({});
      expect(mockRedis.mget).not.toHaveBeenCalled();
    });
  });

  describe('getUserStatus', () => {
    it('reads presence and status in one MGET and returns idle', async () => {
      mockRedis.mget.mockResolvedValue(['1', 'idle']);

      await expect(service.getUserStatus('u1')).resolves.toBe('idle');
      expect(mockRedis.mget).toHaveBeenCalledWith(
        'presence:user:u1',
        'presence:status:u1',
      );
    });

    it('returns online when presence exists and status is online or missing', async () => {
      mockRedis.mget.mockResolvedValue(['1', null]);
      await expect(service.getUserStatus('u1')).resolves.toBe('online');
      mockRedis.mget.mockResolvedValue(['1', 'online']);
      await expect(service.getUserStatus('u1')).resolves.toBe('online');
    });

    it('returns offline when presence does not exist', async () => {
      mockRedis.mget.mockResolvedValue([null, 'idle']);
      await expect(service.getUserStatus('u1')).resolves.toBe('offline');
    });
  });

  describe('getCommunityPresence', () => {
    const communityId = 'community-1';

    it('returns the community’s online members and its size', async () => {
      mockDb.membership.findMany.mockResolvedValue([
        { userId: 'online-1' },
        { userId: 'offline-1' },
        { userId: 'online-2' },
      ]);
      mockRedis.mget
        .mockResolvedValueOnce(['1', null, '1'])
        .mockResolvedValueOnce(['idle', 'online']);

      const result = await service.getCommunityPresence(communityId);

      expect(result).toEqual({
        onlineUserIds: ['online-1', 'online-2'],
        idleUserIds: ['online-1'],
        onlineCount: 2,
        memberCount: 3,
      });
      expect(mockDb.membership.findMany).toHaveBeenCalledWith({
        where: { communityId },
        select: { userId: true },
      });
      expect(mockRedis.mget).toHaveBeenNthCalledWith(
        1,
        'presence:user:online-1',
        'presence:user:offline-1',
        'presence:user:online-2',
      );
      expect(mockRedis.mget).toHaveBeenNthCalledWith(
        2,
        'presence:status:online-1',
        'presence:status:online-2',
      );
    });

    it('never includes someone online who is not a member', async () => {
      mockDb.membership.findMany.mockResolvedValue([{ userId: 'member-1' }]);
      mockRedis.mget
        .mockResolvedValueOnce(['1'])
        .mockResolvedValueOnce(['online']);

      const result = await service.getCommunityPresence(communityId);

      expect(result.onlineUserIds).toEqual(['member-1']);
      expect(result.idleUserIds).toEqual([]);
      // Only member ids are asked about; an online outsider is never read.
      expect(mockRedis.mget).toHaveBeenNthCalledWith(
        1,
        'presence:user:member-1',
      );
      expect(mockRedis.mget).toHaveBeenNthCalledWith(
        2,
        'presence:status:member-1',
      );
      expect(mockRedis.smembers).not.toHaveBeenCalled();
    });

    it('does no Redis round trip for a community with no members', async () => {
      mockDb.membership.findMany.mockResolvedValue([]);

      const result = await service.getCommunityPresence(communityId);

      expect(result).toEqual({
        onlineUserIds: [],
        idleUserIds: [],
        onlineCount: 0,
        memberCount: 0,
      });
      expect(mockRedis.mget).not.toHaveBeenCalled();
    });

    it('costs one query and fixed Redis round trips however many members there are', async () => {
      mockDb.membership.findMany.mockResolvedValue([
        { userId: 'a' },
        { userId: 'b' },
      ]);
      mockRedis.mget
        .mockResolvedValueOnce(['1', null])
        .mockResolvedValueOnce(['online']);
      await service.getCommunityPresence(communityId);
      expect(mockDb.membership.findMany).toHaveBeenCalledTimes(1);
      expect(mockRedis.mget).toHaveBeenCalledTimes(2);

      jest.clearAllMocks();
      const ids = Array.from({ length: 2000 }, (_, i) => `user-${i}`);
      mockDb.membership.findMany.mockResolvedValue(
        ids.map((userId) => ({ userId })),
      );
      mockRedis.mget.mockResolvedValue(ids.map(() => '1'));

      const result = await service.getCommunityPresence(communityId);

      expect(result.onlineCount).toBe(2000);
      expect(result.memberCount).toBe(2000);
      expect(mockDb.membership.findMany).toHaveBeenCalledTimes(1);
      expect(mockRedis.mget).toHaveBeenCalledTimes(2);
      expect(mockRedis.mget.mock.calls[0]).toHaveLength(2000);
      expect(mockRedis.mget.mock.calls[1]).toHaveLength(2000);
    });
  });
});
