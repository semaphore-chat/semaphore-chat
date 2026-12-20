import { TestBed } from '@suites/unit';
import { PresenceService } from './presence.service';
import { REDIS_CLIENT } from '@/redis/redis.constants';
import { DatabaseService } from '@/database/database.service';
import { RoomName } from '@/common/utils/room-name.util';

describe('PresenceService', () => {
  let service: PresenceService;
  let mockRedis: Record<string, jest.Mock>;
  let mockDb: {
    membership: { findMany: jest.Mock };
    directMessageGroupMember: { findMany: jest.Mock };
    friendship: { findMany: jest.Mock };
    user: { updateMany: jest.Mock };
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
      hdel: jest.fn(),
      hmget: jest.fn(),
      mget: jest.fn(),
    };

    mockDb = {
      membership: { findMany: jest.fn().mockResolvedValue([]) },
      directMessageGroupMember: { findMany: jest.fn().mockResolvedValue([]) },
      friendship: { findMany: jest.fn().mockResolvedValue([]) },
      user: { updateMany: jest.fn().mockResolvedValue({ count: 1 }) },
    };

    const { unit } = await TestBed.solitary(PresenceService)
      .mock(REDIS_CLIENT)
      .final(mockRedis)
      .mock(DatabaseService)
      .final(mockDb)
      .compile();

    service = unit;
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
    it('should remove users with expired presence keys', async () => {
      const onlineUsers = ['user-1', 'user-2', 'user-3'];

      mockRedis.smembers.mockResolvedValue(onlineUsers);
      mockRedis.get
        .mockResolvedValueOnce('1') // user-1 still has presence
        .mockResolvedValueOnce(null) // user-2 expired
        .mockResolvedValueOnce('1'); // user-3 still has presence

      mockRedis.srem.mockResolvedValue(1);
      mockRedis.del.mockResolvedValue(1);

      await service.cleanupExpired();

      // Should only remove user-2
      expect(mockRedis.srem).toHaveBeenCalledWith(
        'presence:online-users',
        'user-2',
      );
      expect(mockRedis.del).toHaveBeenCalledWith('presence:connections:user-2');
      expect(mockRedis.srem).toHaveBeenCalledTimes(1);
    });

    it('should not remove any users when all have valid presence', async () => {
      const onlineUsers = ['user-1', 'user-2'];

      mockRedis.smembers.mockResolvedValue(onlineUsers);
      mockRedis.get.mockResolvedValueOnce('1').mockResolvedValueOnce('1');

      await service.cleanupExpired();

      expect(mockRedis.srem).not.toHaveBeenCalled();
      expect(mockRedis.del).not.toHaveBeenCalled();
    });

    it('should handle empty online users list', async () => {
      mockRedis.smembers.mockResolvedValue([]);

      await service.cleanupExpired();

      expect(mockRedis.get).not.toHaveBeenCalled();
      expect(mockRedis.srem).not.toHaveBeenCalled();
    });
  });

  describe('setConnectionIdle', () => {
    it('should set idle flag in Redis hash when idle is true', async () => {
      mockRedis.hset.mockResolvedValue(1);
      mockRedis.expire.mockResolvedValue(1);

      await service.setConnectionIdle('user-1', 'conn-1', true);

      expect(mockRedis.hset).toHaveBeenCalledWith(
        'presence:idle:user-1',
        'conn-1',
        '1',
      );
      expect(mockRedis.expire).toHaveBeenCalledWith('presence:idle:user-1', 60);
    });

    it('should remove idle flag from Redis hash when idle is false', async () => {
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

  describe('isActive', () => {
    it('should return false when user is offline', async () => {
      mockRedis.get.mockResolvedValue(null);

      const result = await service.isActive('user-1');

      expect(result).toBe(false);
    });

    it('should return false when user is online but has no connections', async () => {
      mockRedis.get.mockResolvedValue('1');
      mockRedis.smembers.mockResolvedValue([]);

      const result = await service.isActive('user-1');

      expect(result).toBe(false);
    });

    it('should return true when user has at least one non-idle connection', async () => {
      mockRedis.get.mockResolvedValue('1');
      mockRedis.smembers.mockResolvedValue(['conn-1', 'conn-2']);
      // conn-1 is idle ('1'), conn-2 is not idle (null)
      mockRedis.hmget.mockResolvedValue(['1', null]);

      const result = await service.isActive('user-1');

      expect(result).toBe(true);
    });

    it('should return false when all connections are idle', async () => {
      mockRedis.get.mockResolvedValue('1');
      mockRedis.smembers.mockResolvedValue(['conn-1', 'conn-2']);
      // Both connections are idle
      mockRedis.hmget.mockResolvedValue(['1', '1']);

      const result = await service.isActive('user-1');

      expect(result).toBe(false);
    });

    it('should return true when user has a single non-idle connection', async () => {
      mockRedis.get.mockResolvedValue('1');
      mockRedis.smembers.mockResolvedValue(['conn-1']);
      mockRedis.hmget.mockResolvedValue([null]);

      const result = await service.isActive('user-1');

      expect(result).toBe(true);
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

  describe('getCommunityPresence', () => {
    const communityId = 'community-1';

    it('returns the community’s online members and its size', async () => {
      mockDb.membership.findMany.mockResolvedValue([
        { userId: 'online-1' },
        { userId: 'offline-1' },
        { userId: 'online-2' },
      ]);
      mockRedis.mget.mockResolvedValue(['1', null, '1']);

      const result = await service.getCommunityPresence(communityId);

      expect(result).toEqual({
        onlineUserIds: ['online-1', 'online-2'],
        onlineCount: 2,
        memberCount: 3,
      });
      expect(mockDb.membership.findMany).toHaveBeenCalledWith({
        where: { communityId },
        select: { userId: true },
      });
      expect(mockRedis.mget).toHaveBeenCalledWith(
        'presence:user:online-1',
        'presence:user:offline-1',
        'presence:user:online-2',
      );
    });

    it('never includes someone online who is not a member', async () => {
      mockDb.membership.findMany.mockResolvedValue([{ userId: 'member-1' }]);
      mockRedis.mget.mockResolvedValue(['1']);

      const result = await service.getCommunityPresence(communityId);

      expect(result.onlineUserIds).toEqual(['member-1']);
      // Only member ids are asked about; an online outsider is never read.
      expect(mockRedis.mget).toHaveBeenCalledWith('presence:user:member-1');
      expect(mockRedis.smembers).not.toHaveBeenCalled();
    });

    it('does no Redis round trip for a community with no members', async () => {
      mockDb.membership.findMany.mockResolvedValue([]);

      const result = await service.getCommunityPresence(communityId);

      expect(result).toEqual({
        onlineUserIds: [],
        onlineCount: 0,
        memberCount: 0,
      });
      expect(mockRedis.mget).not.toHaveBeenCalled();
    });

    it('costs one query and one Redis round trip however many members there are', async () => {
      mockDb.membership.findMany.mockResolvedValue([
        { userId: 'a' },
        { userId: 'b' },
      ]);
      mockRedis.mget.mockResolvedValue(['1', null]);
      await service.getCommunityPresence(communityId);
      expect(mockDb.membership.findMany).toHaveBeenCalledTimes(1);
      expect(mockRedis.mget).toHaveBeenCalledTimes(1);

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
      expect(mockRedis.mget).toHaveBeenCalledTimes(1);
      expect(mockRedis.mget.mock.calls[0]).toHaveLength(2000);
    });
  });
});
