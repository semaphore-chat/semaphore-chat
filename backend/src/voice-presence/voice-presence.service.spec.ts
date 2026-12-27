import { TestBed } from '@suites/unit';
import type { Mocked } from '@suites/doubles.jest';
import {
  ConflictException,
  ForbiddenException,
  Logger,
  ServiceUnavailableException,
} from '@nestjs/common';
import { EventEmitter2 } from '@nestjs/event-emitter';
import { VoicePresenceService } from './voice-presence.service';
import { REDIS_CLIENT } from '@/redis/redis.constants';
import { WebsocketService } from '@/websocket/websocket.service';
import { DatabaseService } from '@/database/database.service';
import { ChannelAccessService } from '@/roles/channel-access.service';
import { LivekitService } from '@/livekit/livekit.service';

import { ServerEvents } from '@semaphore-chat/shared';
import { PUBLIC_USER_SELECT } from '@/common/constants/user-select.constant';
import {
  VOICE_USER_JOINED,
  VOICE_USER_LEFT,
} from '@/common/events/voice-presence.events';
import {
  DM_CALL_ANSWERED,
  DM_CALL_DECLINED,
  DM_CALL_ENDED,
  DM_CALL_STARTED,
} from '@/common/events/dm-call.events';

describe('VoicePresenceService', () => {
  let service: VoicePresenceService;
  let websocketService: Mocked<WebsocketService>;
  let eventEmitter: Mocked<EventEmitter2>;
  let channelAccessService: Mocked<ChannelAccessService>;
  let livekitService: Mocked<LivekitService>;
  let mockDatabaseService: any;
  /** Who LiveKit has in the room, in long-running sessions. */
  const inRoom = (...userIds: string[]) =>
    livekitService.roomSessions.mockResolvedValue(
      new Map(userIds.map((id) => [id, { sid: `LK_${id}`, joinedAt: 0 }])),
    );

  const mockPipeline = {
    eval: jest.fn().mockReturnThis(),
    set: jest.fn().mockReturnThis(),
    sadd: jest.fn().mockReturnThis(),
    srem: jest.fn().mockReturnThis(),
    del: jest.fn().mockReturnThis(),
    exec: jest.fn().mockResolvedValue([]),
  };

  // DM joins use MULTI: SET, SADD members, SADD user DMs, SCARD members.
  // DM leaves and expiries use a script (EVAL) that answers
  // [removed, ended, call id, call start].
  const mockMulti = {
    set: jest.fn().mockReturnThis(),
    sadd: jest.fn().mockReturnThis(),
    srem: jest.fn().mockReturnThis(),
    del: jest.fn().mockReturnThis(),
    scard: jest.fn().mockReturnThis(),
    mget: jest.fn().mockReturnThis(),
    exec: jest.fn().mockResolvedValue([
      [null, 'OK'],
      [null, 1],
      [null, 1],
      [null, 1],
    ]),
  };

  const mockRedis = {
    get: jest.fn(),
    set: jest.fn(),
    expire: jest.fn(),
    del: jest.fn(),
    smembers: jest.fn(),
    mget: jest.fn(),
    sadd: jest.fn(),
    srem: jest.fn(),
    eval: jest.fn(),
    sismember: jest.fn(),
    scan: jest.fn(),
    pipeline: jest.fn(() => mockPipeline),
    multi: jest.fn(() => mockMulti),
  };

  beforeEach(async () => {
    mockDatabaseService = {
      directMessageGroup: {
        findFirst: jest.fn(),
        findUnique: jest.fn(),
      },
      directMessageGroupMember: {
        findFirst: jest.fn(),
      },
      user: {
        findUnique: jest.fn(),
      },
      userBlock: {
        findFirst: jest.fn(),
      },
      channel: {
        findUnique: jest.fn().mockResolvedValue({ type: 'VOICE' }),
      },
    };

    const { unit, unitRef } = await TestBed.solitary(VoicePresenceService)
      .mock(REDIS_CLIENT)
      .final(mockRedis)
      .mock(DatabaseService)
      .final(mockDatabaseService)
      .compile();

    service = unit;
    websocketService = unitRef.get(WebsocketService);
    eventEmitter = unitRef.get(EventEmitter2);
    channelAccessService = unitRef.get(ChannelAccessService);
    livekitService = unitRef.get(LivekitService);
    // Default: whoever refreshes is connected to the LiveKit room
    inRoom('user-123', 'user-1');
  });

  afterEach(() => {
    jest.clearAllMocks();
  });

  // Implementations outlive clearAllMocks; a RejectedValue left by an earlier
  // test must not leak into the next one.
  beforeEach(() => {
    mockRedis.expire.mockReset();
    mockRedis.smembers.mockReset().mockResolvedValue([]);
    mockRedis.eval.mockReset().mockResolvedValue([1, 0]);
    mockRedis.sismember.mockReset().mockResolvedValue(1);
  });

  /** Redis holding one presence entry: what is written is read back. */
  const holds = (user: object) => {
    let value = JSON.stringify(user);
    mockRedis.get.mockImplementation((key: string) =>
      Promise.resolve(key.startsWith('voice_replay_') ? null : value),
    );
    mockRedis.set.mockImplementation((key: string, written: string) => {
      if (!key.startsWith('voice_replay_')) value = written;
      return Promise.resolve('OK');
    });
  };

  it('should be defined', () => {
    expect(service).toBeDefined();
  });

  describe('getUserPresence', () => {
    it("reads that user's key in that channel", async () => {
      const user = { id: 'u1', isDeafened: true };
      mockRedis.get.mockResolvedValue(JSON.stringify(user));
      await expect(service.getUserPresence('ch1', 'u1')).resolves.toEqual(user);
      expect(mockRedis.get).toHaveBeenCalledWith('voice_presence:user:ch1:u1');
    });

    it('is null when they are not in the call', async () => {
      mockRedis.get.mockResolvedValue(null);
      await expect(service.getUserPresence('ch1', 'u1')).resolves.toBeNull();
    });
  });

  describe('joinVoiceChannelDirect', () => {
    it('should register new user presence in voice channel', async () => {
      const channelId = 'channel-123';
      const userId = 'user-123';
      const mockUser = {
        id: userId,
        username: 'testuser',
        displayName: 'Test User',
        avatarUrl: 'https://example.com/avatar.png',
      };

      mockRedis.get.mockResolvedValue(null); // No existing presence
      mockDatabaseService.user.findUnique.mockResolvedValue(mockUser);

      await service.joinVoiceChannelDirect(channelId, userId);

      expect(mockDatabaseService.user.findUnique).toHaveBeenCalledWith({
        where: { id: userId },
        select: PUBLIC_USER_SELECT,
      });
      expect(mockRedis.pipeline).toHaveBeenCalled();
      expect(mockPipeline.set).toHaveBeenCalledWith(
        expect.stringContaining(`voice_presence:user:${channelId}:${userId}`),
        expect.any(String),
        'EX',
        90,
      );
      expect(mockPipeline.sadd).toHaveBeenCalledTimes(2);
      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        channelId,
        ServerEvents.VOICE_CHANNEL_USER_JOINED,
        expect.objectContaining({
          channelId,
          user: expect.objectContaining({ id: userId, username: 'testuser' }),
        }),
      );
    });

    it('should refresh TTL if user is already in channel', async () => {
      const channelId = 'channel-123';
      const userId = 'user-123';
      const existingData = JSON.stringify({
        id: userId,
        username: 'testuser',
        joinedAt: new Date(),
        isDeafened: false,
      });

      mockRedis.get.mockResolvedValue(existingData);

      await service.joinVoiceChannelDirect(channelId, userId);

      expect(mockRedis.expire).toHaveBeenCalledWith(
        expect.stringContaining(`voice_presence:user:${channelId}:${userId}`),
        90,
      );
      // Should not create new entry or emit join event
      expect(mockDatabaseService.user.findUnique).not.toHaveBeenCalled();
      expect(websocketService.sendToRoom).not.toHaveBeenCalled();
    });

    it('should not register presence if user is not found in database', async () => {
      const channelId = 'channel-123';
      const userId = 'nonexistent-user';

      mockRedis.get.mockResolvedValue(null);
      mockDatabaseService.user.findUnique.mockResolvedValue(null);

      await service.joinVoiceChannelDirect(channelId, userId);

      expect(mockRedis.pipeline).not.toHaveBeenCalled();
      expect(websocketService.sendToRoom).not.toHaveBeenCalled();
    });

    it('should query user with PUBLIC_USER_SELECT to avoid fetching sensitive fields', async () => {
      const channelId = 'channel-123';
      const userId = 'user-123';
      const mockUser = {
        id: userId,
        username: 'testuser',
        displayName: 'Test User',
        avatarUrl: 'https://example.com/avatar.png',
      };

      mockRedis.get.mockResolvedValue(null);
      mockDatabaseService.user.findUnique.mockResolvedValue(mockUser);

      await service.joinVoiceChannelDirect(channelId, userId);

      expect(mockDatabaseService.user.findUnique).toHaveBeenCalledWith({
        where: { id: userId },
        select: PUBLIC_USER_SELECT,
      });
    });
  });

  describe('joinVoiceChannelDirect: who is listed', () => {
    beforeEach(() => {
      mockRedis.get.mockResolvedValue(null);
      mockDatabaseService.user.findUnique.mockResolvedValue({
        id: 'user-123',
        username: 'testuser',
      });
    });

    it.each([[{ type: 'TEXT' }], [null]])(
      'refuses a channel that is not a voice channel (%j)',
      async (channel) => {
        mockDatabaseService.channel.findUnique.mockResolvedValue(channel);

        await expect(
          service.joinVoiceChannelDirect('channel-123', 'user-123'),
        ).rejects.toThrow('Not a voice channel');

        expect(mockRedis.pipeline).not.toHaveBeenCalled();
      },
    );

    it('does not list someone who is not connected to the call', async () => {
      inRoom('someone-else');

      await service.joinVoiceChannelDirect('channel-123', 'user-123');

      expect(mockRedis.pipeline).not.toHaveBeenCalled();
      expect(websocketService.sendToRoom).not.toHaveBeenCalled();
    });

    it('lists them when LiveKit cannot be asked', async () => {
      livekitService.roomSessions.mockResolvedValue(null);

      await service.joinVoiceChannelDirect('channel-123', 'user-123');

      expect(mockPipeline.set).toHaveBeenCalled();
    });
  });

  describe('leaveVoiceChannel', () => {
    it('should leave voice channel successfully', async () => {
      const channelId = 'channel-123';
      const userId = 'user-123';
      const userData = {
        id: userId,
        username: 'testuser',
        joinedAt: new Date().toISOString(),
        isDeafened: false,
      };

      mockRedis.get.mockResolvedValue(JSON.stringify(userData));

      await service.leaveVoiceChannel(channelId, userId);

      expect(mockRedis.pipeline).toHaveBeenCalled();
      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        channelId,
        ServerEvents.VOICE_CHANNEL_USER_LEFT,
        {
          channelId,
          userId,
          user: userData,
        },
      );
    });

    it('should emit VOICE_USER_LEFT so listeners can clean up (e.g. replay buffer)', async () => {
      const channelId = 'channel-123';
      const userId = 'user-123';
      const userData = {
        id: userId,
        username: 'testuser',
        joinedAt: new Date().toISOString(),
        isDeafened: false,
      };

      mockRedis.get.mockResolvedValue(JSON.stringify(userData));

      await service.leaveVoiceChannel(channelId, userId);

      expect(eventEmitter.emit).toHaveBeenCalledWith(VOICE_USER_LEFT, {
        userId,
        channelId,
      });
    });

    it('should handle user not found gracefully', async () => {
      const channelId = 'channel-123';
      const userId = 'nonexistent-user';

      mockRedis.get.mockResolvedValue(null);

      await service.leaveVoiceChannel(channelId, userId);

      expect(mockRedis.pipeline).not.toHaveBeenCalled();
      expect(websocketService.sendToRoom).not.toHaveBeenCalled();
      expect(eventEmitter.emit).not.toHaveBeenCalled();
    });

    it('should clean up Redis data correctly', async () => {
      const channelId = 'channel-789';
      const userId = 'user-789';
      const userData = {
        id: userId,
        username: 'testuser',
        joinedAt: new Date(),
        isDeafened: false,
      };

      mockRedis.get.mockResolvedValue(JSON.stringify(userData));

      await service.leaveVoiceChannel(channelId, userId);

      expect(mockPipeline.del).toHaveBeenCalledWith(
        expect.stringContaining(`voice_presence:user:${channelId}:${userId}`),
      );
      expect(mockPipeline.srem).toHaveBeenCalledTimes(2);
      expect(mockPipeline.exec).toHaveBeenCalled();
    });
  });

  describe('getChannelPresence', () => {
    it('should return all users in voice channel', async () => {
      const channelId = 'channel-123';
      const userIds = ['user-1', 'user-2'];
      const user1Data = {
        id: 'user-1',
        username: 'user1',
        joinedAt: new Date('2024-01-01T10:00:00Z'),
        isDeafened: false,
      };
      const user2Data = {
        id: 'user-2',
        username: 'user2',
        joinedAt: new Date('2024-01-01T10:05:00Z'),
        isDeafened: false,
      };

      mockRedis.smembers.mockResolvedValue(userIds);
      mockRedis.mget.mockResolvedValue([
        JSON.stringify(user1Data),
        JSON.stringify(user2Data),
      ]);

      const result = await service.getChannelPresence(channelId);

      expect(mockRedis.smembers).toHaveBeenCalledWith(
        expect.stringContaining(`voice_presence:channel:${channelId}:members`),
      );
      expect(mockRedis.mget).toHaveBeenCalled();
      expect(result).toHaveLength(2);
      expect(result[0].id).toBe('user-1');
      expect(result[1].id).toBe('user-2');
    });

    it('should strip sid and send joinedAt as an ISO string like the socket payload', async () => {
      const channelId = 'channel-wire';

      mockRedis.smembers.mockResolvedValue(['user-1']);
      mockRedis.mget.mockResolvedValue([
        JSON.stringify({
          id: 'user-1',
          username: 'user1',
          joinedAt: '2024-01-01T10:00:00.000Z',
          isDeafened: false,
          isServerMuted: false,
          sid: 'LK_internal',
        }),
      ]);

      const result = await service.getChannelPresence(channelId);

      expect(result[0]).not.toHaveProperty('sid');
      expect(result[0].joinedAt).toBe('2024-01-01T10:00:00.000Z');
    });

    it('should return empty array when no users in channel', async () => {
      const channelId = 'empty-channel';

      mockRedis.smembers.mockResolvedValue([]);

      const result = await service.getChannelPresence(channelId);

      expect(result).toEqual([]);
      expect(mockRedis.mget).not.toHaveBeenCalled();
    });

    it('leaves expired users out without waiting for LiveKit', async () => {
      mockRedis.smembers.mockResolvedValue(['user-1', 'user-2']);
      mockRedis.mget.mockResolvedValue([
        JSON.stringify({ id: 'user-1', username: 'user1', joinedAt: 0 }),
        null, // User 2 data expired
      ]);
      livekitService.roomSessions.mockReturnValue(new Promise(() => {}));

      const channel = await service.getChannelPresence('room');
      const dm = await service.getDmPresence('room');

      expect(channel.map((user) => user.id)).toEqual(['user-1']);
      expect(dm.map((user) => user.id)).toEqual(['user-1']);
      expect(livekitService.roomSessions).not.toHaveBeenCalled();
      expect(mockRedis.eval).not.toHaveBeenCalled();
    });

    it('should sort users by join time', async () => {
      const channelId = 'channel-789';
      const userIds = ['user-1', 'user-2', 'user-3'];
      const laterTime = new Date('2024-01-01T12:00:00Z');
      const earlierTime = new Date('2024-01-01T10:00:00Z');
      const middleTime = new Date('2024-01-01T11:00:00Z');

      mockRedis.smembers.mockResolvedValue(userIds);
      mockRedis.mget.mockResolvedValue([
        JSON.stringify({
          id: 'user-1',
          username: 'user1',
          joinedAt: laterTime,
          isDeafened: false,
        }),
        JSON.stringify({
          id: 'user-2',
          username: 'user2',
          joinedAt: earlierTime,
          isDeafened: false,
        }),
        JSON.stringify({
          id: 'user-3',
          username: 'user3',
          joinedAt: middleTime,
          isDeafened: false,
        }),
      ]);

      const result = await service.getChannelPresence(channelId);

      expect(result[0].id).toBe('user-2'); // Earliest
      expect(result[1].id).toBe('user-3'); // Middle
      expect(result[2].id).toBe('user-1'); // Latest
    });
  });

  describe('getChannelPresenceForViewer', () => {
    it('marks the users this caller may moderate, never the caller', async () => {
      const channelId = 'channel-123';
      const viewer = { id: 'mod', role: 'USER' };
      mockRedis.smembers.mockResolvedValue(['mod', 'member', 'admin']);
      mockRedis.mget.mockResolvedValue([
        JSON.stringify({
          id: 'mod',
          username: 'mod',
          joinedAt: '2024-01-01T10:00:00.000Z',
          isDeafened: false,
          isServerMuted: false,
        }),
        JSON.stringify({
          id: 'member',
          username: 'member',
          joinedAt: '2024-01-01T10:01:00.000Z',
          isDeafened: false,
          isServerMuted: false,
        }),
        JSON.stringify({
          id: 'admin',
          username: 'admin',
          joinedAt: '2024-01-01T10:02:00.000Z',
          isDeafened: false,
          isServerMuted: false,
        }),
      ]);
      channelAccessService.moderatableParticipantIds.mockResolvedValue(
        new Set(['member']),
      );

      const result = await service.getChannelPresenceForViewer(
        channelId,
        viewer,
      );

      expect(
        channelAccessService.moderatableParticipantIds,
      ).toHaveBeenCalledWith(viewer, channelId, ['mod', 'member', 'admin']);
      expect(result.map((user) => [user.id, user.canModerate])).toEqual([
        ['mod', false],
        ['member', true],
        ['admin', false],
      ]);
    });

    it('leaves the socket-shaped presence read without canModerate', async () => {
      mockRedis.smembers.mockResolvedValue(['user-1']);
      mockRedis.mget.mockResolvedValue([
        JSON.stringify({
          id: 'user-1',
          username: 'user1',
          joinedAt: '2024-01-01T10:00:00.000Z',
          isDeafened: false,
          isServerMuted: false,
        }),
      ]);

      const [user] = await service.getChannelPresence('channel-123');

      expect(user).not.toHaveProperty('canModerate');
      expect(
        channelAccessService.moderatableParticipantIds,
      ).not.toHaveBeenCalled();
    });
  });

  describe('refreshPresence', () => {
    it('should extend TTL when key still exists', async () => {
      const channelId = 'channel-123';
      const userId = 'user-123';

      mockRedis.expire.mockResolvedValue(1);

      await service.refreshPresence(channelId, userId);

      expect(mockRedis.expire).toHaveBeenCalledWith(
        expect.stringContaining(`voice_presence:user:${channelId}:${userId}`),
        90,
      );
      // Should NOT re-register
      expect(mockDatabaseService.user.findUnique).not.toHaveBeenCalled();
    });

    it('should re-register user when key has expired', async () => {
      const channelId = 'channel-123';
      const userId = 'user-123';
      const mockUser = {
        id: userId,
        username: 'testuser',
        displayName: 'Test User',
        avatarUrl: 'https://example.com/avatar.png',
      };

      // expire returns 0 = key does not exist
      mockRedis.expire.mockResolvedValue(0);
      // No existing data (expired)
      mockRedis.get.mockResolvedValue(null);
      mockDatabaseService.user.findUnique.mockResolvedValue(mockUser);

      await service.refreshPresence(channelId, userId);

      // Should have called handleWebhookChannelParticipantJoined internally
      expect(mockDatabaseService.user.findUnique).toHaveBeenCalledWith({
        where: { id: userId },
        select: PUBLIC_USER_SELECT,
      });
      expect(mockRedis.pipeline).toHaveBeenCalled();
      expect(mockPipeline.set).toHaveBeenCalledWith(
        expect.stringContaining(`voice_presence:user:${channelId}:${userId}`),
        expect.any(String),
        'EX',
        90,
      );
      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        channelId,
        ServerEvents.VOICE_CHANNEL_USER_JOINED,
        expect.objectContaining({
          channelId,
          user: expect.objectContaining({ id: userId }),
        }),
      );
    });

    it('should not throw error on failure', async () => {
      const channelId = 'channel-123';
      const userId = 'user-123';

      mockRedis.expire.mockRejectedValue(new Error('Redis error'));

      await expect(
        service.refreshPresence(channelId, userId),
      ).resolves.not.toThrow();
    });
  });

  describe('refreshDmPresence', () => {
    it('should extend TTL when key still exists', async () => {
      const dmGroupId = 'dm-group-123';
      const userId = 'user-123';

      mockRedis.expire.mockResolvedValue(1);

      await service.refreshDmPresence(dmGroupId, userId);

      expect(mockRedis.expire).toHaveBeenCalledWith(
        expect.stringContaining(
          `dm_voice_presence:user:${dmGroupId}:${userId}`,
        ),
        90,
      );
      // Should NOT re-register
      expect(mockDatabaseService.user.findUnique).not.toHaveBeenCalled();
    });

    it('should re-register user when key has expired and user is a DM member', async () => {
      const dmGroupId = 'dm-group-123';
      const userId = 'user-123';
      const mockUser = {
        id: userId,
        username: 'testuser',
        displayName: 'Test User',
        avatarUrl: 'https://example.com/avatar.png',
      };

      // expire returns 0 = key does not exist
      mockRedis.expire.mockResolvedValue(0);
      // Membership check passes
      mockDatabaseService.directMessageGroupMember.findFirst.mockResolvedValue({
        groupId: dmGroupId,
        userId,
      });
      // No existing data (expired)
      mockRedis.get.mockResolvedValue(null);
      mockDatabaseService.user.findUnique.mockResolvedValue(mockUser);
      mockRedis.smembers.mockResolvedValue([]);

      await service.refreshDmPresence(dmGroupId, userId);

      // Should verify membership first
      expect(
        mockDatabaseService.directMessageGroupMember.findFirst,
      ).toHaveBeenCalledWith({
        where: { groupId: dmGroupId, userId },
        select: { id: true },
      });
      // Should have called handleWebhookDmParticipantJoined internally
      expect(mockDatabaseService.user.findUnique).toHaveBeenCalledWith({
        where: { id: userId },
        select: PUBLIC_USER_SELECT,
      });
      expect(mockRedis.multi).toHaveBeenCalled();
      expect(mockMulti.set).toHaveBeenCalledWith(
        expect.stringContaining(
          `dm_voice_presence:user:${dmGroupId}:${userId}`,
        ),
        expect.any(String),
        'EX',
        90,
        'NX',
      );
    });

    it('refuses a non-member with 403 when the key has expired (#672)', async () => {
      const dmGroupId = 'dm-group-123';
      const userId = 'user-123';

      // expire returns 0 = key does not exist
      mockRedis.expire.mockResolvedValue(0);
      // Membership check fails
      mockDatabaseService.directMessageGroupMember.findFirst.mockResolvedValue(
        null,
      );

      await expect(
        service.refreshDmPresence(dmGroupId, userId),
      ).rejects.toBeInstanceOf(ForbiddenException);

      // Should not re-register
      expect(mockDatabaseService.user.findUnique).not.toHaveBeenCalled();
      expect(mockRedis.pipeline).not.toHaveBeenCalled();
    });

    it('refuses the blocked side of a 1:1 DM and rings nobody', async () => {
      const dmGroupId = 'dm-group-123';
      const userId = 'user-123';

      mockRedis.expire.mockResolvedValue(0);
      mockDatabaseService.directMessageGroupMember.findFirst.mockResolvedValue({
        id: 'member-1',
      });
      mockDatabaseService.directMessageGroup.findUnique.mockResolvedValue({
        isGroup: false,
        members: [{ userId }, { userId: 'blocker-1' }],
      });
      mockDatabaseService.userBlock.findFirst.mockResolvedValue({
        id: 'block-1',
      });

      await expect(
        service.refreshDmPresence(dmGroupId, userId),
      ).rejects.toBeInstanceOf(ForbiddenException);

      expect(mockDatabaseService.user.findUnique).not.toHaveBeenCalled();
      expect(websocketService.sendToRoom).not.toHaveBeenCalled();
    });

    it("refuses with 409 to re-register a user who isn't in the LiveKit room", async () => {
      const dmGroupId = 'dm-group-123';
      const userId = 'user-123';

      mockRedis.expire.mockResolvedValue(0);
      mockDatabaseService.directMessageGroupMember.findFirst.mockResolvedValue({
        id: 'member-1',
      });
      inRoom();

      await expect(
        service.refreshDmPresence(dmGroupId, userId),
      ).rejects.toBeInstanceOf(ConflictException);

      expect(livekitService.roomSessions).toHaveBeenCalledWith(dmGroupId);
      expect(mockDatabaseService.user.findUnique).not.toHaveBeenCalled();
      expect(websocketService.sendToRoom).not.toHaveBeenCalled();
    });

    it("re-registers when LiveKit can't be asked (fails open)", async () => {
      const dmGroupId = 'dm-group-123';
      const userId = 'user-123';

      mockRedis.expire.mockResolvedValue(0);
      mockDatabaseService.directMessageGroupMember.findFirst.mockResolvedValue({
        id: 'member-1',
      });
      livekitService.roomSessions.mockResolvedValue(null);
      mockRedis.get.mockResolvedValue(null);
      mockDatabaseService.user.findUnique.mockResolvedValue({
        id: userId,
        username: 'u',
        displayName: null,
        avatarUrl: null,
      });
      mockRedis.smembers.mockResolvedValue([]);

      await service.refreshDmPresence(dmGroupId, userId);

      expect(mockDatabaseService.user.findUnique).toHaveBeenCalled();
    });

    it('surfaces a Redis failure instead of reporting success (#672)', async () => {
      const dmGroupId = 'dm-group-123';
      const userId = 'user-123';
      const errorLog = jest
        .spyOn(Logger.prototype, 'error')
        .mockImplementation(() => undefined);

      mockRedis.expire.mockRejectedValue(new Error('Redis error'));

      await expect(
        service.refreshDmPresence(dmGroupId, userId),
      ).rejects.toThrow('Redis error');
      expect(errorLog).toHaveBeenCalledWith(
        expect.stringContaining('Failed to refresh DM presence'),
        expect.any(Error),
      );
      errorLog.mockRestore();
    });
  });

  describe('presence that expired', () => {
    beforeEach(() => {
      mockRedis.smembers.mockResolvedValue(['user-1']);
      mockRedis.mget.mockResolvedValue([null]);
      mockRedis.eval.mockReset().mockResolvedValue(1);
    });

    /** The reconcile, with one channel to look at. */
    const scan = () => {
      mockRedis.scan.mockResolvedValue([
        '0',
        ['voice_presence:channel:ch:members'],
      ]);
      return service.reconcileExpiredPresence();
    };

    it('asks LiveKit once for all the expired members of a room', async () => {
      mockRedis.smembers.mockResolvedValue(['user-1', 'user-2', 'user-3']);
      mockRedis.mget.mockResolvedValue([null, null, null]);
      inRoom('user-2');

      await scan();

      expect(livekitService.roomSessions.mock.calls).toEqual([['ch']]);
      expect(left().map(([, , payload]) => payload)).toEqual([
        expect.objectContaining({ userId: 'user-1' }),
        expect.objectContaining({ userId: 'user-3' }),
      ]);
    });

    it('does not start a scan while one is running', async () => {
      let answer!: (value: null) => void;
      livekitService.roomSessions.mockReturnValue(
        new Promise((resolve) => (answer = resolve)),
      );
      mockRedis.scan.mockClear();

      const first = scan();
      await scan();
      expect(mockRedis.scan).toHaveBeenCalledTimes(1);

      answer(null);
      await first;
      await scan();
      expect(mockRedis.scan).toHaveBeenCalledTimes(2);
    });

    const left = () =>
      websocketService.sendToRoom.mock.calls.filter(
        ([, event]) => event === ServerEvents.VOICE_CHANNEL_USER_LEFT,
      );

    it.each([
      ['has them in the room', () => inRoom('user-1')],
      [
        'cannot be asked',
        () => livekitService.roomSessions.mockResolvedValue(null),
      ],
    ])('keeps a member when LiveKit %s', async (_, answer) => {
      answer();

      await scan();

      expect(mockRedis.eval).not.toHaveBeenCalled();
      expect(left()).toHaveLength(0);
    });

    it('says nothing when another replica or a rejoin got there first', async () => {
      inRoom();
      mockRedis.eval.mockResolvedValue(0);

      await scan();

      expect(left()).toHaveLength(0);
      expect(eventEmitter.emit).not.toHaveBeenCalled();
    });

    it('is removed and announced by a leave, without asking LiveKit', async () => {
      mockRedis.get.mockResolvedValue(null);

      await service.leaveVoiceChannel('ch', 'user-1');

      expect(livekitService.roomSessions).not.toHaveBeenCalled();
      expect(left()).toHaveLength(1);
    });

    it('is not restored by a heartbeat once LiveKit says they left', async () => {
      mockRedis.expire.mockResolvedValue(0);
      inRoom();

      await service.refreshPresence('ch', 'user-1');

      expect(mockRedis.pipeline).not.toHaveBeenCalled();
      expect(left()).toHaveLength(1);
    });

    it('is restored by a heartbeat when LiveKit cannot be asked', async () => {
      mockRedis.expire.mockResolvedValue(0);
      mockRedis.get.mockResolvedValue(null);
      mockDatabaseService.user.findUnique.mockResolvedValue({
        id: 'user-1',
        username: 'u',
      });
      livekitService.roomSessions.mockResolvedValue(null);

      await service.refreshPresence('ch', 'user-1');

      expect(mockPipeline.sadd).toHaveBeenCalledWith(
        'voice_presence:channel:ch:members',
        'user-1',
      );
    });

    it.each([
      ['rings for a new session even if LiveKit has the caller', false],
      ['keeps the entry a heartbeat is restoring', true],
    ])('on a DM join: %s', async (_, restoring) => {
      mockRedis.smembers.mockResolvedValue(['user-1']);
      mockRedis.mget.mockResolvedValue([null]);
      mockRedis.get.mockResolvedValue(null);
      mockRedis.expire.mockResolvedValue(0);
      mockDatabaseService.directMessageGroupMember.findFirst.mockResolvedValue({
        id: 'm',
      });
      mockDatabaseService.directMessageGroup.findUnique.mockResolvedValue({
        id: 'd',
        isGroup: false,
        members: [],
      });
      mockDatabaseService.userBlock.findFirst.mockResolvedValue(null);
      mockDatabaseService.user.findUnique.mockResolvedValue({
        id: 'user-1',
        username: 'u',
      });

      if (restoring) await service.refreshDmPresence('d', 'user-1');
      else await service.handleWebhookParticipantJoined('d', 'user-1');

      // Removal scripts only (the one-key script forgets an old recording mark)
      const removals = mockRedis.eval.mock.calls.filter(([, keys]) => keys > 1);
      expect(removals).toHaveLength(restoring ? 0 : 1);
    });

    it('is found by the reconcile in channels and DM calls', async () => {
      mockRedis.scan
        .mockResolvedValueOnce(['7', ['voice_presence:channel:ch:members']])
        .mockResolvedValueOnce(['0', ['dm_voice_presence:dm:d:members']]);
      mockRedis.smembers.mockResolvedValue([]);

      await service.reconcileExpiredPresence();

      expect(mockRedis.smembers.mock.calls).toEqual([
        ['voice_presence:channel:ch:members'],
        ['dm_voice_presence:dm:d:members'],
      ]);
    });
  });

  describe('getUserDmVoiceCalls', () => {
    it('returns the DM groups whose call the user is in', async () => {
      mockRedis.smembers.mockResolvedValue(['dm-1', 'dm-2']);

      const result = await service.getUserDmVoiceCalls('user-123');

      expect(mockRedis.smembers).toHaveBeenCalledWith(
        'dm_voice_presence:user_dms:user-123',
      );
      expect(result).toEqual(['dm-1', 'dm-2']);
    });

    it('returns an empty array on error', async () => {
      mockRedis.smembers.mockRejectedValue(new Error('Redis error'));

      await expect(service.getUserDmVoiceCalls('user-123')).resolves.toEqual(
        [],
      );
    });
  });

  describe('getUserVoiceChannels', () => {
    it('should return all channels user is in', async () => {
      const userId = 'user-123';
      const channelIds = ['channel-1', 'channel-2', 'channel-3'];

      mockRedis.smembers.mockResolvedValue(channelIds);

      const result = await service.getUserVoiceChannels(userId);

      expect(mockRedis.smembers).toHaveBeenCalledWith(
        expect.stringContaining(`voice_presence:user_channels:${userId}`),
      );
      expect(result).toEqual(channelIds);
    });

    it('should return empty array when user not in any channels', async () => {
      const userId = 'user-456';

      mockRedis.smembers.mockResolvedValue([]);

      const result = await service.getUserVoiceChannels(userId);

      expect(result).toEqual([]);
    });

    it('should return empty array on error', async () => {
      const userId = 'user-789';

      mockRedis.smembers.mockRejectedValue(new Error('Redis error'));

      const result = await service.getUserVoiceChannels(userId);

      expect(result).toEqual([]);
    });
  });

  describe('updateDeafenState', () => {
    it('should update deafen state in Redis and broadcast', async () => {
      const channelId = 'channel-123';
      const userId = 'user-123';
      const userData = {
        id: userId,
        username: 'testuser',
        joinedAt: new Date().toISOString(),
        isDeafened: false,
      };

      holds(userData);

      await service.updateDeafenState(channelId, userId, true);

      expect(mockRedis.get).toHaveBeenCalledWith(
        expect.stringContaining(`voice_presence:user:${channelId}:${userId}`),
      );
      expect(mockRedis.set).toHaveBeenCalledWith(
        expect.stringContaining(`voice_presence:user:${channelId}:${userId}`),
        expect.stringContaining('"isDeafened":true'),
        'EX',
        90,
      );
      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        channelId,
        ServerEvents.VOICE_CHANNEL_USER_UPDATED,
        expect.objectContaining({
          channelId,
          userId,
          user: expect.objectContaining({ id: userId, isDeafened: true }),
        }),
      );
    });

    it('should handle undeafening', async () => {
      const channelId = 'channel-123';
      const userId = 'user-123';
      const userData = {
        id: userId,
        username: 'testuser',
        joinedAt: new Date().toISOString(),
        isDeafened: true,
      };

      holds(userData);

      await service.updateDeafenState(channelId, userId, false);

      expect(mockRedis.set).toHaveBeenCalledWith(
        expect.stringContaining(`voice_presence:user:${channelId}:${userId}`),
        expect.stringContaining('"isDeafened":false'),
        'EX',
        90,
      );
      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        channelId,
        ServerEvents.VOICE_CHANNEL_USER_UPDATED,
        expect.objectContaining({
          user: expect.objectContaining({ isDeafened: false }),
        }),
      );
    });

    it('should not update presence if user not found in channel', async () => {
      const channelId = 'channel-123';
      const userId = 'nonexistent-user';

      mockRedis.get.mockResolvedValue(null);

      await service.updateDeafenState(channelId, userId, true);

      expect(mockRedis.set).not.toHaveBeenCalled();
      expect(websocketService.sendToRoom).not.toHaveBeenCalled();
    });

    it('sets the LiveKit deafen metadata, even when the presence entry is gone', async () => {
      mockRedis.get.mockResolvedValue(null);

      await service.updateDeafenState('channel-123', 'user-123', true);

      // Only a participant of the room gets it: LiveKit 404s anyone else
      expect(livekitService.setDeafenMetadata).toHaveBeenCalledWith(
        'channel-123',
        'user-123',
        true,
      );
    });
  });

  describe('updateDmDeafenState', () => {
    it("checks membership, then sets the caller's deafen metadata in the call", async () => {
      mockDatabaseService.directMessageGroupMember.findFirst.mockResolvedValue({
        id: 'member-1',
      });

      await service.updateDmDeafenState('dm-1', 'user-1', true);

      expect(
        mockDatabaseService.directMessageGroupMember.findFirst,
      ).toHaveBeenCalledWith({
        where: { groupId: 'dm-1', userId: 'user-1' },
        select: { id: true },
      });
      expect(livekitService.setDeafenMetadata).toHaveBeenCalledWith(
        'dm-1',
        'user-1',
        true,
      );
    });

    it('refuses a non-member', async () => {
      mockDatabaseService.directMessageGroupMember.findFirst.mockResolvedValue(
        null,
      );

      await expect(
        service.updateDmDeafenState('dm-1', 'user-1', true),
      ).rejects.toBeInstanceOf(ForbiddenException);
      expect(livekitService.setDeafenMetadata).not.toHaveBeenCalled();
    });
  });

  describe('updateServerMuteState', () => {
    it('should update server mute state in Redis and broadcast', async () => {
      const channelId = 'channel-123';
      const userId = 'user-123';
      const userData = {
        id: userId,
        username: 'testuser',
        joinedAt: new Date().toISOString(),
        isDeafened: false,
        isServerMuted: false,
      };

      holds(userData);

      await service.updateServerMuteState(channelId, userId, true);

      expect(mockRedis.get).toHaveBeenCalledWith(
        expect.stringContaining(`voice_presence:user:${channelId}:${userId}`),
      );
      expect(mockRedis.set).toHaveBeenCalledWith(
        expect.stringContaining(`voice_presence:user:${channelId}:${userId}`),
        expect.stringContaining('"isServerMuted":true'),
        'EX',
        90,
      );
      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        channelId,
        ServerEvents.VOICE_CHANNEL_USER_UPDATED,
        expect.objectContaining({
          channelId,
          userId,
          user: expect.objectContaining({ id: userId, isServerMuted: true }),
        }),
      );
    });

    it('should handle server unmuting', async () => {
      const channelId = 'channel-123';
      const userId = 'user-123';
      const userData = {
        id: userId,
        username: 'testuser',
        joinedAt: new Date().toISOString(),
        isDeafened: false,
        isServerMuted: true,
      };

      holds(userData);

      await service.updateServerMuteState(channelId, userId, false);

      expect(mockRedis.set).toHaveBeenCalledWith(
        expect.stringContaining(`voice_presence:user:${channelId}:${userId}`),
        expect.stringContaining('"isServerMuted":false'),
        'EX',
        90,
      );
      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        channelId,
        ServerEvents.VOICE_CHANNEL_USER_UPDATED,
        expect.objectContaining({
          user: expect.objectContaining({ isServerMuted: false }),
        }),
      );
    });

    it('should not update if user not found in channel', async () => {
      const channelId = 'channel-123';
      const userId = 'nonexistent-user';

      mockRedis.get.mockResolvedValue(null);

      await service.updateServerMuteState(channelId, userId, true);

      expect(mockRedis.set).not.toHaveBeenCalled();
      expect(websocketService.sendToRoom).not.toHaveBeenCalled();
    });
  });

  describe('leaveDmVoice', () => {
    it('should leave DM voice successfully', async () => {
      const dmGroupId = 'dm-group-123';
      const userId = 'user-123';
      const userData = {
        id: userId,
        username: 'testuser',
        joinedAt: new Date().toISOString(),
        isDeafened: false,
      };

      mockRedis.get.mockResolvedValue(JSON.stringify(userData));

      await service.leaveDmVoice(dmGroupId, userId);

      expect(mockRedis.eval).toHaveBeenCalledWith(
        expect.any(String),
        9,
        `dm_voice_presence:user:${dmGroupId}:${userId}`,
        `dm_voice_presence:dm:${dmGroupId}:members`,
        `dm_voice_presence:user_dms:${userId}`,
        `dm_voice_presence:call_id:${dmGroupId}`,
        `dm_voice_presence:call_start:${dmGroupId}`,
        `dm_voice_presence:declines:${dmGroupId}`,
        `voice_replay_recording:${dmGroupId}:${userId}`,
        `voice_replay_notice:${dmGroupId}:${userId}`,
        `voice_replay_told:${dmGroupId}:${userId}`,
        userId,
        dmGroupId,
        JSON.stringify(userData),
        '0',
        '',
      );
      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        `dm:${dmGroupId}`,
        ServerEvents.DM_VOICE_USER_LEFT,
        {
          dmGroupId,
          userId,
          user: userData,
        },
      );
      // Someone else is still in the call (the script's default answer)
      expect(websocketService.sendToRoom).not.toHaveBeenCalledWith(
        `dm:${dmGroupId}`,
        ServerEvents.DM_VOICE_CALL_ENDED,
        expect.anything(),
      );
    });

    it('should handle user not found gracefully', async () => {
      const dmGroupId = 'dm-group-456';
      const userId = 'nonexistent-user';

      mockRedis.get.mockResolvedValue(null);

      await service.leaveDmVoice(dmGroupId, userId);

      expect(mockRedis.eval).not.toHaveBeenCalled();
      expect(websocketService.sendToRoom).not.toHaveBeenCalled();
    });

    it('announces the call ended when the last participant leaves', async () => {
      const dmGroupId = 'dm-last';
      const userId = 'user-123';
      mockRedis.get.mockResolvedValue(
        JSON.stringify({
          id: userId,
          username: 'testuser',
          joinedAt: new Date().toISOString(),
          isDeafened: false,
        }),
      );
      mockRedis.eval.mockResolvedValueOnce([1, 1, null, null]);

      await service.leaveDmVoice(dmGroupId, userId);

      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        `dm:${dmGroupId}`,
        ServerEvents.DM_VOICE_CALL_ENDED,
        { dmGroupId },
      );
      expect(eventEmitter.emit).toHaveBeenCalledWith(DM_CALL_ENDED, {
        dmGroupId,
      });
    });

    it('says which call ended, as the removal read it', async () => {
      const dmGroupId = 'dm-which';
      const userId = 'user-123';
      mockRedis.get.mockResolvedValueOnce(
        JSON.stringify({
          id: userId,
          username: 'testuser',
          joinedAt: new Date().toISOString(),
          isDeafened: false,
        }),
      );
      mockRedis.eval.mockResolvedValueOnce([
        1,
        1,
        'call-1',
        'call-1:1700000000000',
      ]);

      await service.leaveDmVoice(dmGroupId, userId);

      expect(eventEmitter.emit).toHaveBeenCalledWith(DM_CALL_ENDED, {
        dmGroupId,
        startedAt: 1_700_000_000_000,
      });
    });

    it('announces the call ended once, not on every later leave', async () => {
      const dmGroupId = 'dm-once';
      const userId = 'user-123';
      mockRedis.get.mockResolvedValueOnce(
        JSON.stringify({
          id: userId,
          username: 'testuser',
          joinedAt: new Date().toISOString(),
          isDeafened: false,
        }),
      );
      mockRedis.eval.mockResolvedValueOnce([1, 1, null, null]);

      await service.leaveDmVoice(dmGroupId, userId);
      // A second participant_left for someone already gone changes nothing
      mockRedis.get.mockResolvedValueOnce(null);
      await service.leaveDmVoice(dmGroupId, 'someone-else');

      const ended = websocketService.sendToRoom.mock.calls.filter(
        ([, event]) => event === ServerEvents.DM_VOICE_CALL_ENDED,
      );
      expect(ended).toHaveLength(1);
    });
  });

  describe('declineDmVoiceCall', () => {
    const dmGroupId = 'dm-decline';
    const caller = 'caller';
    const guest = 'guest';
    const otherGuest = 'other-guest';
    const outsider = 'outsider';

    const presence = (id: string) => ({
      id,
      username: id,
      joinedAt: new Date().toISOString(),
      isDeafened: false,
      isServerMuted: false,
    });

    function inCall(...userIds: string[]) {
      mockRedis.smembers.mockResolvedValue(userIds);
      mockRedis.mget.mockResolvedValue(
        userIds.map((id) => JSON.stringify(presence(id))),
      );
    }

    function memberOfDm() {
      mockDatabaseService.directMessageGroupMember.findFirst.mockResolvedValue({
        id: 'membership-1',
        groupId: dmGroupId,
        userId: caller,
      });
    }

    const declinedEvents = () =>
      websocketService.sendToRoom.mock.calls.filter(
        ([, event]) => event === ServerEvents.DM_VOICE_CALL_DECLINED,
      );

    it('refuses a non-member with 403 and announces nothing', async () => {
      mockDatabaseService.directMessageGroupMember.findFirst.mockResolvedValue(
        null,
      );
      inCall(caller);

      await expect(
        service.declineDmVoiceCall(dmGroupId, outsider),
      ).rejects.toBeInstanceOf(ForbiddenException);

      expect(mockRedis.sadd).not.toHaveBeenCalled();
      expect(websocketService.sendToRoom).not.toHaveBeenCalled();
    });

    it('refuses when no call is active in the DM', async () => {
      memberOfDm();
      inCall();

      await expect(
        service.declineDmVoiceCall(dmGroupId, guest),
      ).rejects.toBeInstanceOf(ConflictException);

      expect(mockRedis.sadd).not.toHaveBeenCalled();
      expect(websocketService.sendToRoom).not.toHaveBeenCalled();
    });

    it('refuses when the decliner is already in the call', async () => {
      memberOfDm();
      inCall(caller, guest);

      await expect(
        service.declineDmVoiceCall(dmGroupId, guest),
      ).rejects.toBeInstanceOf(ConflictException);

      expect(mockRedis.sadd).not.toHaveBeenCalled();
      expect(websocketService.sendToRoom).not.toHaveBeenCalled();
    });

    it('tells every member of the DM and remembers the decline for this call', async () => {
      memberOfDm();
      inCall(caller);
      mockRedis.sadd.mockResolvedValue(1);
      const presenceRead = mockRedis.mget.getMockImplementation();
      mockRedis.mget.mockImplementation((keys: string[]) =>
        keys[1] === `dm_voice_presence:call_start:${dmGroupId}`
          ? Promise.resolve(['call-1', 'call-1:1700000000000'])
          : presenceRead!(keys),
      );
      mockDatabaseService.directMessageGroup.findUnique.mockResolvedValue({
        isGroup: false,
      });

      await service.declineDmVoiceCall(dmGroupId, guest);

      expect(mockRedis.sadd).toHaveBeenCalledWith(
        `dm_voice_presence:declines:${dmGroupId}`,
        guest,
      );
      expect(mockRedis.expire).toHaveBeenCalledWith(
        `dm_voice_presence:declines:${dmGroupId}`,
        90,
      );
      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        `dm:${dmGroupId}`,
        ServerEvents.DM_VOICE_CALL_DECLINED,
        { dmGroupId, userId: guest, isGroup: false },
      );
      expect(eventEmitter.emit).toHaveBeenCalledWith(DM_CALL_DECLINED, {
        dmGroupId,
        userId: guest,
        startedAt: 1_700_000_000_000,
      });
    });

    it.each([
      ['a 1:1 DM', { isGroup: false }, false],
      ['a group DM', { isGroup: true }, true],
      ['a DM that cannot be read (treated as a group)', null, true],
    ])(
      'says whether the DM is a group in the payload: %s',
      async (_label, row, expected) => {
        memberOfDm();
        inCall(caller);
        mockRedis.sadd.mockResolvedValue(1);
        mockDatabaseService.directMessageGroup.findUnique.mockResolvedValue(
          row,
        );

        await service.declineDmVoiceCall(dmGroupId, guest);

        expect(
          mockDatabaseService.directMessageGroup.findUnique,
        ).toHaveBeenCalledWith({
          where: { id: dmGroupId },
          select: { isGroup: true },
        });
        expect(websocketService.sendToRoom).toHaveBeenCalledWith(
          `dm:${dmGroupId}`,
          ServerEvents.DM_VOICE_CALL_DECLINED,
          { dmGroupId, userId: guest, isGroup: expected },
        );
      },
    );

    it('is idempotent: a repeated decline announces nothing', async () => {
      memberOfDm();
      inCall(caller);
      mockRedis.sadd.mockResolvedValueOnce(1).mockResolvedValueOnce(0);

      await service.declineDmVoiceCall(dmGroupId, guest);
      await service.declineDmVoiceCall(dmGroupId, guest);

      expect(declinedEvents()).toHaveLength(1);
    });

    it.each([
      ['a 1:1 DM', [guest]],
      ['a group DM', [guest, otherGuest]],
    ])(
      'a decline in %s ends nothing on the server and removes nobody',
      async (_label, decliners) => {
        memberOfDm();
        inCall(caller);
        mockRedis.sadd.mockResolvedValue(1);

        for (const decliner of decliners) {
          await service.declineDmVoiceCall(dmGroupId, decliner);
        }

        expect(declinedEvents()).toHaveLength(decliners.length);
        expect(websocketService.sendToRoom).not.toHaveBeenCalledWith(
          `dm:${dmGroupId}`,
          ServerEvents.DM_VOICE_CALL_ENDED,
          expect.anything(),
        );
        // The caller stays in the call: no presence is touched
        expect(mockRedis.multi).not.toHaveBeenCalled();
        expect(mockRedis.srem).not.toHaveBeenCalled();
      },
    );
  });

  /**
   * Ghost-listener guarantee: the LiveKit webhook path is the authoritative
   * source of presence. A participant_joined for a user who NEVER called the
   * app's join/refresh endpoints must still create a presence entry in the
   * exact store the REST read path (getChannelPresence/getDmPresence)
   * returns — so nobody can lurk in a room invisibly. participant_left must
   * remove that entry again.
   */
  describe('webhook presence (ghost-listener guarantee)', () => {
    const mockUser = {
      id: 'ghost-user',
      username: 'ghostuser',
      displayName: 'Ghost User',
      avatarUrl: null,
    };

    it('participant_joined for a channel room creates a presence entry visible via getChannelPresence', async () => {
      const channelId = 'channel-ghost';

      // Room is not a DM group -> treated as a channel
      mockDatabaseService.directMessageGroup.findUnique.mockResolvedValue(null);
      // User has no existing presence entry (never called join/refresh)
      mockRedis.get.mockResolvedValue(null);
      mockDatabaseService.user.findUnique.mockResolvedValue(mockUser);

      await service.handleWebhookParticipantJoined(channelId, mockUser.id);

      // Entry written under the exact keys the REST read path consumes
      expect(mockPipeline.set).toHaveBeenCalledWith(
        `voice_presence:user:${channelId}:${mockUser.id}`,
        expect.any(String),
        'EX',
        90,
      );
      expect(mockPipeline.sadd).toHaveBeenCalledWith(
        `voice_presence:channel:${channelId}:members`,
        mockUser.id,
      );
      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        channelId,
        ServerEvents.VOICE_CHANNEL_USER_JOINED,
        expect.objectContaining({
          channelId,
          user: expect.objectContaining({ id: mockUser.id }),
        }),
      );

      // Round-trip: feed the written payload back through the read path
      const writtenJson = mockPipeline.set.mock.calls[0][1] as string;
      mockRedis.smembers.mockResolvedValue([mockUser.id]);
      mockRedis.mget.mockResolvedValue([writtenJson]);

      const presence = await service.getChannelPresence(channelId);

      expect(presence).toHaveLength(1);
      expect(presence[0]).toMatchObject({
        id: mockUser.id,
        username: mockUser.username,
      });
    });

    it('participant_left for a channel room removes the presence entry', async () => {
      const channelId = 'channel-ghost';
      const userData = {
        id: mockUser.id,
        username: mockUser.username,
        joinedAt: new Date().toISOString(),
        isDeafened: false,
        isServerMuted: false,
      };

      mockDatabaseService.directMessageGroup.findUnique.mockResolvedValue(null);
      mockRedis.get.mockResolvedValue(JSON.stringify(userData));

      await service.handleWebhookParticipantLeft(channelId, mockUser.id);

      expect(mockPipeline.del).toHaveBeenCalledWith(
        `voice_presence:user:${channelId}:${mockUser.id}`,
      );
      expect(mockPipeline.srem).toHaveBeenCalledWith(
        `voice_presence:channel:${channelId}:members`,
        mockUser.id,
      );
      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        channelId,
        ServerEvents.VOICE_CHANNEL_USER_LEFT,
        expect.objectContaining({ channelId, userId: mockUser.id }),
      );

      // Read path now sees an empty channel
      mockRedis.smembers.mockResolvedValue([]);
      const presence = await service.getChannelPresence(channelId);
      expect(presence).toEqual([]);
    });

    it('participant_joined for a DM room creates a presence entry visible via getDmPresence', async () => {
      const dmGroupId = 'dm-ghost';

      // Room IS a DM group
      mockDatabaseService.directMessageGroup.findUnique.mockResolvedValue({
        id: dmGroupId,
      });
      // User has no existing presence entry
      mockRedis.get.mockResolvedValue(null);
      mockDatabaseService.user.findUnique.mockResolvedValue(mockUser);

      await service.handleWebhookParticipantJoined(dmGroupId, mockUser.id);

      expect(mockMulti.set).toHaveBeenCalledWith(
        `dm_voice_presence:user:${dmGroupId}:${mockUser.id}`,
        expect.any(String),
        'EX',
        90,
      );
      expect(mockMulti.sadd).toHaveBeenCalledWith(
        `dm_voice_presence:dm:${dmGroupId}:members`,
        mockUser.id,
      );
      // First user joining announces the call start
      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        `dm:${dmGroupId}`,
        ServerEvents.DM_VOICE_CALL_STARTED,
        expect.objectContaining({ dmGroupId, startedBy: mockUser.id }),
      );

      // Round-trip: feed the written payload back through the read path
      const writtenJson = mockMulti.set.mock.calls[0][1] as string;
      mockRedis.smembers.mockResolvedValue([mockUser.id]);
      mockRedis.mget.mockResolvedValue([writtenJson]);

      const presence = await service.getDmPresence(dmGroupId);

      expect(presence).toHaveLength(1);
      expect(presence[0]).toMatchObject({
        id: mockUser.id,
        username: mockUser.username,
      });
    });

    it('gives a new DM call an id and tells the push side it started', async () => {
      const dmGroupId = 'dm-push';
      mockDatabaseService.directMessageGroup.findUnique.mockResolvedValue({
        id: dmGroupId,
      });
      mockRedis.get.mockResolvedValue(null);
      mockDatabaseService.user.findUnique.mockResolvedValue(mockUser);

      await service.handleWebhookParticipantJoined(dmGroupId, mockUser.id);

      const idWrite = mockMulti.set.mock.calls.find(
        ([key]) => key === `dm_voice_presence:call_id:${dmGroupId}`,
      );
      expect(idWrite).toEqual([
        `dm_voice_presence:call_id:${dmGroupId}`,
        expect.any(String),
        'EX',
        120,
      ]);
      expect(mockMulti.del).toHaveBeenCalledWith(
        `dm_voice_presence:declines:${dmGroupId}`,
      );
      expect(eventEmitter.emit).toHaveBeenCalledWith(DM_CALL_STARTED, {
        dmGroupId,
        callId: idWrite![1],
        startedAt: expect.any(Number),
        starter: {
          id: mockUser.id,
          username: mockUser.username,
          displayName: mockUser.displayName,
        },
      });
      const startedAt = eventEmitter.emit.mock.calls.find(
        ([event]) => event === DM_CALL_STARTED,
      )?.[1].startedAt;
      expect(mockMulti.set).toHaveBeenCalledWith(
        `dm_voice_presence:call_start:${dmGroupId}`,
        `${idWrite![1]}:${startedAt}`,
        'EX',
        86_400,
      );
      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        `dm:${dmGroupId}`,
        ServerEvents.DM_VOICE_CALL_STARTED,
        expect.objectContaining({
          dmGroupId,
          startedBy: mockUser.id,
          startedAt,
        }),
      );
      expect(eventEmitter.emit).not.toHaveBeenCalledWith(
        DM_CALL_ANSWERED,
        expect.anything(),
      );
    });

    it('tells the push side which call a second member joined', async () => {
      const dmGroupId = 'dm-push';
      mockDatabaseService.directMessageGroup.findUnique.mockResolvedValue({
        id: dmGroupId,
      });
      mockRedis.mget
        .mockResolvedValueOnce([null]) // who records voices
        .mockResolvedValueOnce([null]) // and again, after the event
        .mockResolvedValueOnce(['call-1', 'call-1:1700000000000']);
      mockDatabaseService.user.findUnique.mockResolvedValue(mockUser);
      mockMulti.exec.mockResolvedValueOnce([
        [null, 'OK'],
        [null, 1],
        [null, 1],
        [null, 2],
      ]);

      await service.handleWebhookParticipantJoined(dmGroupId, mockUser.id);

      expect(eventEmitter.emit).toHaveBeenCalledWith(DM_CALL_ANSWERED, {
        dmGroupId,
        userId: mockUser.id,
        startedAt: 1_700_000_000_000,
      });
      mockRedis.get.mockReset();
    });

    it('tells the push side when a second member joins the DM call', async () => {
      const dmGroupId = 'dm-push';
      mockDatabaseService.directMessageGroup.findUnique.mockResolvedValue({
        id: dmGroupId,
      });
      mockRedis.get.mockResolvedValue(null);
      mockDatabaseService.user.findUnique.mockResolvedValue(mockUser);
      // SET, SADD members (added), SADD user DMs, SCARD -> two in the call
      mockMulti.exec.mockResolvedValueOnce([
        [null, 'OK'],
        [null, 1],
        [null, 1],
        [null, 2],
      ]);

      await service.handleWebhookParticipantJoined(dmGroupId, mockUser.id);

      expect(eventEmitter.emit).toHaveBeenCalledWith(DM_CALL_ANSWERED, {
        dmGroupId,
        userId: mockUser.id,
      });
      expect(eventEmitter.emit).not.toHaveBeenCalledWith(
        DM_CALL_STARTED,
        expect.anything(),
      );
    });

    it('reads the ringing call id back', async () => {
      mockRedis.get.mockResolvedValue('call-7');

      await expect(service.getDmCallId('dm-push')).resolves.toBe('call-7');
      expect(mockRedis.get).toHaveBeenCalledWith(
        'dm_voice_presence:call_id:dm-push',
      );
    });

    it('announces the DM call only once when two users join at the same time', async () => {
      const dmGroupId = 'dm-race';
      const users: Record<string, typeof mockUser> = {
        'ghost-a': { ...mockUser, id: 'ghost-a', username: 'ghosta' },
        'ghost-b': { ...mockUser, id: 'ghost-b', username: 'ghostb' },
      };
      mockDatabaseService.directMessageGroup.findUnique.mockResolvedValue({
        id: dmGroupId,
      });
      mockRedis.get.mockResolvedValue(null);
      // Pre-fix code decided "first" from a separate SMEMBERS read, so both
      // joins would see this empty set.
      mockRedis.smembers.mockResolvedValue([]);
      mockDatabaseService.user.findUnique.mockImplementation(
        ({ where }: { where: { id: string } }) =>
          Promise.resolve(users[where.id]),
      );

      // A real transaction: each join's SADD reply and SCARD run together,
      // so the second join sees the first one's member.
      const members = new Set<string>();
      mockRedis.multi.mockImplementation(() => {
        let ops: Array<() => [null, unknown]> = [];
        const chain = {
          eval: jest.fn(),
          set: jest.fn(),
          sadd: jest.fn(),
          srem: jest.fn(),
          del: jest.fn(),
          scard: jest.fn(),
          mget: jest.fn().mockReturnThis(),
          get: jest.fn(),
          exec: jest.fn(),
        };
        chain.set.mockImplementation(() => {
          ops.push(() => [null, 'OK']);
          return chain;
        });
        chain.sadd.mockImplementation((key: string, member: string) => {
          ops.push(() => {
            // Only the members set is counted; the user-to-DMs set is not.
            if (!key.endsWith(':members')) return [null, 1];
            const added = members.has(member) ? 0 : 1;
            members.add(member);
            return [null, added];
          });
          return chain;
        });
        chain.scard.mockImplementation(() => {
          ops.push(() => [null, members.size]);
          return chain;
        });
        // A new call clears its declines and stores its id
        chain.del.mockImplementation(() => {
          ops.push(() => [null, 0]);
          return chain;
        });
        chain.exec.mockImplementation(() => {
          const results = ops.map((op) => op());
          ops = [];
          return Promise.resolve(results);
        });
        return chain;
      });

      await Promise.all([
        service.handleWebhookParticipantJoined(dmGroupId, 'ghost-a'),
        service.handleWebhookParticipantJoined(dmGroupId, 'ghost-b'),
      ]);

      const started = websocketService.sendToRoom.mock.calls.filter(
        ([, event]) => event === ServerEvents.DM_VOICE_CALL_STARTED,
      );
      const joined = websocketService.sendToRoom.mock.calls.filter(
        ([, event]) => event === ServerEvents.DM_VOICE_USER_JOINED,
      );
      expect(started).toHaveLength(1);
      expect(joined).toHaveLength(1);

      mockRedis.multi.mockImplementation(() => mockMulti);
    });

    it('announces nothing when a write inside the DM join transaction fails', async () => {
      const dmGroupId = 'dm-write-fails';
      mockDatabaseService.directMessageGroup.findUnique.mockResolvedValue({
        id: dmGroupId,
      });
      mockRedis.get.mockResolvedValue(null);
      mockDatabaseService.user.findUnique.mockResolvedValue(mockUser);
      // EXEC resolves, but one command inside it reports an error.
      mockMulti.exec.mockResolvedValueOnce([
        [null, 'OK'],
        [new Error('WRONGTYPE'), null],
        [null, 1],
        [null, 1],
      ]);
      websocketService.sendToRoom.mockClear();

      await service.handleWebhookParticipantJoined(dmGroupId, mockUser.id);

      const announced = websocketService.sendToRoom.mock.calls.filter(
        ([, event]) =>
          event === ServerEvents.DM_VOICE_CALL_STARTED ||
          event === ServerEvents.DM_VOICE_USER_JOINED,
      );
      expect(announced).toHaveLength(0);
    });

    it('participant_left for a DM room removes the presence entry', async () => {
      const dmGroupId = 'dm-ghost';
      const userData = {
        id: mockUser.id,
        username: mockUser.username,
        joinedAt: new Date().toISOString(),
        isDeafened: false,
        isServerMuted: false,
      };

      mockDatabaseService.directMessageGroup.findUnique.mockResolvedValue({
        id: dmGroupId,
      });
      mockRedis.get.mockResolvedValue(JSON.stringify(userData));

      await service.handleWebhookParticipantLeft(dmGroupId, mockUser.id);

      expect(mockRedis.eval).toHaveBeenCalledTimes(1);
      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        `dm:${dmGroupId}`,
        ServerEvents.DM_VOICE_USER_LEFT,
        expect.objectContaining({ dmGroupId, userId: mockUser.id }),
      );

      // Read path now sees an empty call
      mockRedis.smembers.mockResolvedValue([]);
      const presence = await service.getDmPresence(dmGroupId);
      expect(presence).toEqual([]);
    });
  });

  /**
   * A user who rejoins (new LiveKit participant session, same identity) can
   * have the old session's participant_left delivered *after* the new join.
   * The stored sid lets presence tell the two apart.
   */
  describe('stale participant_left after a rejoin', () => {
    const channelId = 'channel-rejoin';
    const userId = 'user-rejoin';

    const storedPresence = (sid?: string) =>
      JSON.stringify({
        id: userId,
        username: 'rejoiner',
        joinedAt: new Date().toISOString(),
        isDeafened: false,
        isServerMuted: false,
        ...(sid ? { sid } : {}),
      });

    it('keeps the new session and emits no VOICE_USER_LEFT when the old left arrives late', async () => {
      mockDatabaseService.directMessageGroup.findUnique.mockResolvedValue(null);
      // The presence record currently belongs to the old session
      mockRedis.get.mockResolvedValue(storedPresence('LK_old'));

      // New session joins (same identity, new sid) before the old leave
      await service.handleWebhookParticipantJoined(
        channelId,
        userId,
        undefined,
        'LK_new',
      );

      // The stored record now carries the new session's sid
      expect(mockRedis.set).toHaveBeenCalledWith(
        `voice_presence:user:${channelId}:${userId}`,
        expect.stringContaining('"sid":"LK_new"'),
        'EX',
        90,
      );

      // The old session's participant_left arrives out of order
      const updatedRecord = mockRedis.set.mock.calls[0][1] as string;
      mockRedis.get.mockResolvedValue(updatedRecord);
      mockPipeline.del.mockClear();

      await service.handleWebhookParticipantLeft(channelId, userId, 'LK_old');

      // Presence is untouched: no delete, no broadcast, no replay teardown
      expect(mockPipeline.del).not.toHaveBeenCalled();
      expect(mockPipeline.srem).not.toHaveBeenCalled();
      expect(websocketService.sendToRoom).not.toHaveBeenCalled();
      expect(eventEmitter.emit).not.toHaveBeenCalledWith(
        VOICE_USER_LEFT,
        expect.anything(),
      );

      // Round-trip: the rejoin is still visible through the read path
      mockRedis.smembers.mockResolvedValue([userId]);
      mockRedis.mget.mockResolvedValue([updatedRecord]);
      const presence = await service.getChannelPresence(channelId);
      expect(presence).toHaveLength(1);
    });

    it('removes presence when the departing sid matches the stored one', async () => {
      mockDatabaseService.directMessageGroup.findUnique.mockResolvedValue(null);
      mockRedis.get.mockResolvedValue(storedPresence('LK_same'));

      await service.handleWebhookParticipantLeft(channelId, userId, 'LK_same');

      expect(mockPipeline.del).toHaveBeenCalledWith(
        `voice_presence:user:${channelId}:${userId}`,
      );
      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        channelId,
        ServerEvents.VOICE_CHANNEL_USER_LEFT,
        expect.objectContaining({ channelId, userId }),
      );
      expect(eventEmitter.emit).toHaveBeenCalledWith(VOICE_USER_LEFT, {
        userId,
        channelId,
      });
    });

    it('asks LiveKit when no sid is stored (REST-only presence)', async () => {
      inRoom();
      mockDatabaseService.directMessageGroup.findUnique.mockResolvedValue(null);
      mockRedis.get.mockResolvedValue(storedPresence());

      await service.handleWebhookParticipantLeft(channelId, userId, 'LK_any');

      expect(mockPipeline.del).toHaveBeenCalledWith(
        `voice_presence:user:${channelId}:${userId}`,
      );
      expect(eventEmitter.emit).toHaveBeenCalledWith(VOICE_USER_LEFT, {
        userId,
        channelId,
      });
    });

    it('REST join never clears a sid stored by the webhook', async () => {
      mockRedis.get.mockResolvedValue(storedPresence('LK_1'));
      mockRedis.expire.mockResolvedValue(1);

      inRoom(userId);
      await service.joinVoiceChannelDirect(channelId, userId);

      // TTL refreshed, record not rewritten (so the sid survives)
      expect(mockRedis.expire).toHaveBeenCalledWith(
        `voice_presence:user:${channelId}:${userId}`,
        90,
      );
      expect(mockRedis.set).not.toHaveBeenCalled();
      expect(websocketService.sendToRoom).not.toHaveBeenCalled();
    });

    it('ignores a stale DM participant_left too', async () => {
      const dmGroupId = 'dm-rejoin';
      mockDatabaseService.directMessageGroup.findUnique.mockResolvedValue({
        id: dmGroupId,
      });
      mockRedis.get.mockResolvedValue(storedPresence('LK_new'));

      await service.handleWebhookParticipantLeft(dmGroupId, userId, 'LK_old');

      expect(mockRedis.eval).not.toHaveBeenCalled();
      expect(websocketService.sendToRoom).not.toHaveBeenCalled();
    });

    it('stores a DM rejoin sid so the old session left is ignored', async () => {
      const dmGroupId = 'dm-rejoin';
      mockDatabaseService.directMessageGroup.findUnique.mockResolvedValue({
        id: dmGroupId,
      });
      mockRedis.get.mockResolvedValue(storedPresence('LK_old'));

      await service.handleWebhookParticipantJoined(
        dmGroupId,
        userId,
        undefined,
        'LK_new',
      );

      expect(mockRedis.set).toHaveBeenCalledWith(
        `dm_voice_presence:user:${dmGroupId}:${userId}`,
        expect.stringContaining('"sid":"LK_new"'),
        'EX',
        90,
      );

      const updatedRecord = mockRedis.set.mock.calls[0][1] as string;
      mockRedis.get.mockResolvedValue(updatedRecord);
      mockPipeline.del.mockClear();
      mockRedis.eval.mockClear();

      await service.handleWebhookParticipantLeft(dmGroupId, userId, 'LK_old');

      expect(mockRedis.eval).not.toHaveBeenCalled();
      expect(websocketService.sendToRoom).not.toHaveBeenCalled();
    });
  });

  describe('voice joins and entrance marks', () => {
    const channelId = 'channel-join';
    const userId = 'user-join';
    const mockUser = { id: userId, username: 'joiner' };
    const userKey = `voice_presence:user:${channelId}:${userId}`;
    const leftKey = (channel: string, user: string) =>
      `voice_presence:left:${channel}:${user}`;
    const joined = () =>
      eventEmitter.emit.mock.calls.filter(
        ([event]) => event === VOICE_USER_JOINED,
      );

    /** Joins go to Redis and read back what the pipeline set. */
    const statefulJoin = () => {
      let stored: string | null = null;
      let listed = false;
      mockDatabaseService.directMessageGroup.findUnique.mockResolvedValue(null);
      mockDatabaseService.user.findUnique.mockResolvedValue(mockUser);
      mockRedis.get.mockImplementation((key: string) =>
        Promise.resolve(key === userKey ? stored : null),
      );
      mockPipeline.set.mockImplementation((key: string, value: string) => {
        if (key === userKey) stored = value;
        return mockPipeline;
      });
      mockPipeline.exec.mockImplementation(() => {
        const added = listed ? 0 : 1;
        listed = true;
        return Promise.resolve([
          [null, 'OK'],
          [null, added],
          [null, 1],
        ]);
      });
      return {
        stored: () => stored,
        setStored: (value: string | null) => {
          stored = value;
        },
      };
    };

    afterEach(() => {
      mockPipeline.set.mockReset().mockReturnThis();
      mockPipeline.exec.mockReset().mockResolvedValue([]);
      mockRedis.get.mockReset();
      mockRedis.set.mockReset();
    });

    it.each(['webhook then REST', 'REST then webhook'])(
      'emits one VOICE_USER_JOINED for %s',
      async (order) => {
        statefulJoin();
        inRoom(userId);
        const webhook = () =>
          service.handleWebhookParticipantJoined(channelId, userId);
        const rest = () => service.joinVoiceChannelDirect(channelId, userId);
        const [first, second] = order.startsWith('webhook')
          ? [webhook, rest]
          : [rest, webhook];

        await first();
        await second();

        expect(joined()).toEqual([[VOICE_USER_JOINED, { userId, channelId }]]);
      },
    );

    it('emits one when a webhook and the REST join race on SADD', async () => {
      statefulJoin();
      let reached = 0;
      let release!: () => void;
      const both = new Promise<void>((resolve) => (release = resolve));
      mockPipeline.exec.mockImplementation(() => {
        const order = ++reached;
        if (order === 2) release();
        return both.then(() => [
          [null, 'OK'],
          [null, order === 1 ? 1 : 0],
          [null, 1],
        ]);
      });

      await Promise.all([
        service.handleWebhookParticipantJoined(channelId, userId),
        service.handleWebhookParticipantJoined(channelId, userId),
      ]);

      expect(joined()).toHaveLength(1);
    });

    it('emits one when the same webhook arrives twice', async () => {
      statefulJoin();

      await service.handleWebhookParticipantJoined(channelId, userId);
      await service.handleWebhookParticipantJoined(channelId, userId);

      expect(joined()).toHaveLength(1);
    });

    it('emits none for a new sid while listed, and a late old leave keeps them', async () => {
      const old = JSON.stringify({
        id: userId,
        username: mockUser.username,
        joinedAt: new Date().toISOString(),
        isDeafened: false,
        isServerMuted: false,
        sid: 'old',
      });
      const state = statefulJoin();
      state.setStored(old);
      mockRedis.set.mockImplementation((key: string, value: string) => {
        if (key === userKey) state.setStored(value);
        return Promise.resolve('OK');
      });
      inRoom(userId);

      await service.handleWebhookParticipantJoined(
        channelId,
        userId,
        undefined,
        'new',
      );
      expect(joined()).toHaveLength(0);
      expect(state.stored()).toContain('"sid":"new"');

      await service.handleWebhookParticipantLeft(channelId, userId, 'old');

      expect(joined()).toHaveLength(0);
      expect(mockPipeline.del).not.toHaveBeenCalled();
      expect(mockPipeline.srem).not.toHaveBeenCalled();
      expect(mockPipeline.set).not.toHaveBeenCalledWith(
        leftKey(channelId, userId),
        '1',
        'EX',
        330,
      );
    });

    it.each([
      ['still in the set', 0],
      ['gone from it', 1],
    ])(
      'a heartbeat restoring a lapsed key emits none (%s)',
      async (_, saddResult) => {
        mockDatabaseService.directMessageGroup.findUnique.mockResolvedValue(
          null,
        );
        mockDatabaseService.user.findUnique.mockResolvedValue(mockUser);
        mockRedis.expire.mockResolvedValue(0);
        mockRedis.get.mockImplementation((key: string) =>
          Promise.resolve(key === userKey ? null : null),
        );
        mockPipeline.exec.mockResolvedValue([
          [null, 'OK'],
          [null, saddResult],
          [null, 1],
        ]);
        inRoom(userId);

        await service.refreshPresence(channelId, userId);

        expect(joined()).toHaveLength(0);
      },
    );

    it('a heartbeat with a young LiveKit session announces the join once', async () => {
      statefulJoin();
      livekitService.roomSessions.mockResolvedValue(
        new Map([[userId, { sid: 'LK_young', joinedAt: Date.now() }]]),
      );
      mockRedis.expire.mockResolvedValue(0);

      await service.refreshPresence(channelId, userId);

      expect(joined()).toEqual([[VOICE_USER_JOINED, { userId, channelId }]]);
    });

    it('a heartbeat with a young session then the REST join announces it once in all', async () => {
      statefulJoin();
      livekitService.roomSessions.mockResolvedValue(
        new Map([[userId, { sid: 'LK_young', joinedAt: Date.now() }]]),
      );
      mockRedis.expire.mockResolvedValue(0);

      await service.refreshPresence(channelId, userId);
      await service.joinVoiceChannelDirect(channelId, userId);

      expect(joined()).toHaveLength(1);
    });

    it('a heartbeat with an old LiveKit session announces nothing', async () => {
      statefulJoin();
      livekitService.roomSessions.mockResolvedValue(
        new Map([[userId, { sid: 'LK_old', joinedAt: 0 }]]),
      );
      mockRedis.expire.mockResolvedValue(0);

      await service.refreshPresence(channelId, userId);

      expect(joined()).toHaveLength(0);
    });

    it('a heartbeat LiveKit cannot answer announces nothing', async () => {
      statefulJoin();
      livekitService.roomSessions.mockResolvedValue(null);
      mockRedis.expire.mockResolvedValue(0);

      await service.refreshPresence(channelId, userId);

      expect(joined()).toHaveLength(0);
    });

    it('a REST join LiveKit could not confirm emits none, and neither does its webhook after', async () => {
      const state = statefulJoin();
      inRoom(userId);
      livekitService.roomSessions.mockResolvedValue(null);

      await service.joinVoiceChannelDirect(channelId, userId);
      expect(joined()).toHaveLength(0);
      expect(state.stored()).not.toBeNull();

      await service.handleWebhookParticipantJoined(channelId, userId);
      expect(joined()).toHaveLength(0);
    });

    it('a REST leave sets the leave mark', async () => {
      const presence = JSON.stringify({ id: userId, joinedAt: new Date() });
      mockRedis.get.mockResolvedValue(presence);

      await service.leaveVoiceChannel(channelId, userId);

      expect(mockPipeline.set).toHaveBeenCalledWith(
        leftKey(channelId, userId),
        '1',
        'EX',
        330,
      );
    });

    it('a webhook leave sets the leave mark', async () => {
      const presence = JSON.stringify({ id: userId, joinedAt: new Date() });
      mockDatabaseService.directMessageGroup.findUnique.mockResolvedValue(null);
      mockRedis.get.mockResolvedValue(presence);

      await service.handleWebhookParticipantLeft(channelId, userId);

      expect(mockPipeline.set).toHaveBeenCalledWith(
        leftKey(channelId, userId),
        '1',
        'EX',
        330,
      );
    });

    it('an expiry sets the leave mark', async () => {
      mockRedis.scan.mockResolvedValue([
        '0',
        ['voice_presence:channel:ch:members'],
      ]);
      mockRedis.smembers.mockResolvedValue(['user-1']);
      mockRedis.mget.mockResolvedValue([null]);
      mockRedis.eval.mockResolvedValue(1);
      inRoom();

      await service.reconcileExpiredPresence();

      expect(mockRedis.set).toHaveBeenCalledWith(
        leftKey('ch', 'user-1'),
        '1',
        'EX',
        330,
      );
    });

    it('an expiry sets the mark before the removal script runs', async () => {
      const order: string[] = [];
      mockRedis.scan.mockResolvedValue([
        '0',
        ['voice_presence:channel:ch:members'],
      ]);
      mockRedis.smembers.mockResolvedValue(['user-1']);
      mockRedis.mget.mockResolvedValue([null]);
      mockRedis.set.mockImplementation((key: string) => {
        if (key === leftKey('ch', 'user-1')) order.push('set');
        return Promise.resolve('OK');
      });
      mockRedis.eval.mockImplementation(() => {
        order.push('eval');
        return Promise.resolve(1);
      });
      inRoom();

      await service.reconcileExpiredPresence();

      expect(order.indexOf('set')).toBeGreaterThanOrEqual(0);
      expect(order.indexOf('set')).toBeLessThan(order.indexOf('eval'));
    });

    it('recentlyLeft reads the leave mark', async () => {
      mockRedis.get.mockResolvedValueOnce('1').mockResolvedValueOnce(null);

      await expect(service.recentlyLeft('ch', 'user-1')).resolves.toBe(true);
      await expect(service.recentlyLeft('ch', 'user-1')).resolves.toBe(false);
      expect(mockRedis.get).toHaveBeenCalledWith(leftKey('ch', 'user-1'));
    });
  });

  describe('getDmPresence', () => {
    it('should return all users in DM voice call', async () => {
      const dmGroupId = 'dm-group-123';
      const userIds = ['user-1', 'user-2'];
      const user1Data = {
        id: 'user-1',
        username: 'user1',
        joinedAt: new Date('2024-01-01T10:00:00Z'),
        isDeafened: false,
      };
      const user2Data = {
        id: 'user-2',
        username: 'user2',
        joinedAt: new Date('2024-01-01T10:05:00Z'),
        isDeafened: false,
      };

      mockRedis.smembers.mockResolvedValue(userIds);
      mockRedis.mget.mockResolvedValue([
        JSON.stringify(user1Data),
        JSON.stringify(user2Data),
      ]);

      const result = await service.getDmPresence(dmGroupId);

      expect(mockRedis.smembers).toHaveBeenCalledWith(
        expect.stringContaining(`dm_voice_presence:dm:${dmGroupId}:members`),
      );
      expect(result).toHaveLength(2);
      expect(result[0].id).toBe('user-1');
      expect(result[1].id).toBe('user-2');
    });

    it('should strip sid and send joinedAt as an ISO string like the socket payload', async () => {
      const dmGroupId = 'dm-wire';

      mockRedis.smembers.mockResolvedValue(['user-1']);
      mockRedis.mget.mockResolvedValue([
        JSON.stringify({
          id: 'user-1',
          username: 'user1',
          joinedAt: '2024-01-01T10:00:00.000Z',
          isDeafened: false,
          isServerMuted: false,
          sid: 'LK_internal',
        }),
      ]);

      const result = await service.getDmPresence(dmGroupId);

      expect(result[0]).not.toHaveProperty('sid');
      expect(result[0].joinedAt).toBe('2024-01-01T10:00:00.000Z');
    });

    it('should return empty array when no users in DM call', async () => {
      const dmGroupId = 'empty-dm';

      mockRedis.smembers.mockResolvedValue([]);

      const result = await service.getDmPresence(dmGroupId);

      expect(result).toEqual([]);
      expect(mockRedis.mget).not.toHaveBeenCalled();
    });

    it.each([
      // An old backend started this call: it wrote the id, not the start
      ['another call', ['call-2', 'call-1:1700000000000'], {}],
      // The id expires first, long before a long call ends
      [
        'an expired id',
        [null, 'call-1:1700000000000'],
        { startedAt: 1_700_000_000_000 },
      ],
      ['no start', ['call-1', null], {}],
    ])('names the ended call with %s stored', async (_, stored, named) => {
      const dmGroupId = 'dm-stored';

      mockRedis.scan.mockResolvedValueOnce([
        '0',
        [`dm_voice_presence:dm:${dmGroupId}:members`],
      ]);
      inRoom();
      mockRedis.smembers.mockResolvedValue(['user-1']);
      mockRedis.mget.mockResolvedValueOnce([null]);
      mockRedis.eval.mockResolvedValueOnce([1, 1, ...stored]);

      await service.reconcileExpiredPresence();

      expect(eventEmitter.emit).toHaveBeenCalledWith(DM_CALL_ENDED, {
        dmGroupId,
        ...named,
      });
    });
  });

  describe('replay voices', () => {
    let keptOut: jest.Mock;
    /** The replay keys as Redis holds them. */
    let keys: Map<string, string>;
    const MARK = 'voice_replay_recording:ch:user-1';
    const NOTICE = 'voice_replay_notice:ch:user-1';
    const entry = (extra: object = {}) =>
      JSON.stringify({
        id: 'user-1',
        username: 'u',
        joinedAt: 0,
        isDeafened: false,
        isServerMuted: false,
        sid: 'LK_1',
        ...extra,
      });
    const stored = (extra: object = {}) =>
      mockRedis.get.mockImplementation((key: string) =>
        Promise.resolve(
          key.startsWith('voice_replay_')
            ? (keys.get(key) ?? null)
            : entry(extra),
        ),
      );
    /** Their app shows the notice. */
    const noticed = () => keys.set(NOTICE, 'LK_1');
    const sentUsers = () =>
      websocketService.sendToRoom.mock.calls.map(([room, event, payload]) => ({
        room,
        event,
        user: (payload as { user: Record<string, unknown> }).user,
      }));

    beforeEach(() => {
      keptOut = jest.fn().mockResolvedValue([]);
      mockDatabaseService.userAppearanceSettings = { findMany: keptOut };
      keys = new Map();
      mockRedis.mget
        .mockReset()
        .mockImplementation((wanted: string[]) =>
          Promise.resolve(wanted.map((key) => keys.get(key) ?? null)),
        );
      mockRedis.set.mockImplementation((key: string, value: string) => {
        keys.set(key, value);
        return Promise.resolve('OK');
      });
      mockRedis.del.mockImplementation((key: string) => {
        keys.delete(key);
        return Promise.resolve(1);
      });
      websocketService.sendToRoom.mockReturnValue(true);
    });

    afterEach(() => {
      mockRedis.get.mockReset();
      mockRedis.mget.mockReset();
      mockRedis.set.mockReset();
      mockRedis.del.mockReset();
    });

    const channelUser = async () => {
      mockRedis.smembers.mockResolvedValue(['user-1']);
      mockRedis.mget.mockResolvedValueOnce([entry()]);
      noticed();
      const [user] = await service.getChannelPresence('ch');
      return user;
    };

    it('lists someone whose app shows the notice and who has not opted out', async () => {
      await expect(channelUser()).resolves.toMatchObject({
        voiceInReplays: true,
        recordsVoices: false,
      });
      expect(keptOut).toHaveBeenCalledWith({
        where: { userId: { in: ['user-1'] }, keepVoiceOutOfReplays: true },
        select: { userId: true },
      });
    });

    it('leaves out someone who opted out', async () => {
      keptOut.mockResolvedValue([{ userId: 'user-1' }]);
      await expect(channelUser()).resolves.toMatchObject({
        voiceInReplays: false,
      });
    });

    it('leaves out someone when the setting cannot be read', async () => {
      keptOut.mockRejectedValue(new Error('db down'));
      await expect(channelUser()).resolves.toMatchObject({
        voiceInReplays: false,
      });
    });

    it('leaves out an app that cannot show the notice, whatever the setting', async () => {
      mockRedis.smembers.mockResolvedValue(['user-1']);
      mockRedis.mget.mockResolvedValueOnce([entry()]);
      const [user] = await service.getChannelPresence('ch');
      expect(user.voiceInReplays).toBe(false);
      expect(keptOut).not.toHaveBeenCalled();
    });

    it('refuses the notice of someone who is not in the call', async () => {
      mockRedis.get.mockResolvedValue(null);
      await expect(
        service.setRecordsVoices('channel', 'ch', 'user-1', true),
      ).rejects.toThrow(ConflictException);
      expect(keys.size).toBe(0);
    });

    it('refuses the notice when LiveKit does not have them', async () => {
      stored();
      inRoom();
      await expect(
        service.setRecordsVoices('channel', 'ch', 'user-1', true),
      ).rejects.toThrow(ConflictException);
    });

    it.each([
      ['channel', 'ch', ServerEvents.VOICE_CHANNEL_USER_UPDATED],
      ['dm', 'dm:ch', ServerEvents.DM_VOICE_USER_UPDATED],
    ] as const)('tells a %s call who records', async (kind, room, event) => {
      stored();
      await service.setRecordsVoices(kind, 'ch', 'user-1', true);

      expect(keys.get(MARK)).toBe('LK_user-1');
      expect(sentUsers()).toEqual([
        {
          room,
          event,
          user: expect.objectContaining({ recordsVoices: true }),
        },
      ]);

      websocketService.sendToRoom.mockClear();
      await service.setRecordsVoices(kind, 'ch', 'user-1', false);
      expect(keys.has(MARK)).toBe(false);
      expect(sentUsers()[0].user).toMatchObject({ recordsVoices: false });
    });

    it('sends a correction when the setting changed while an event went out', async () => {
      stored();
      noticed();
      keptOut
        .mockResolvedValueOnce([])
        .mockResolvedValueOnce([{ userId: 'user-1' }]);

      await service.updateServerMuteState('ch', 'user-1', true);

      expect(sentUsers().map((s) => s.user.voiceInReplays)).toEqual([
        true,
        false,
      ]);
    });

    it('tells every call of a user whose setting changed', async () => {
      stored();
      noticed();
      keys.set('voice_replay_notice:d:user-1', 'LK_1');
      keptOut.mockResolvedValue([{ userId: 'user-1' }]);
      mockRedis.smembers.mockImplementation((key: string) =>
        Promise.resolve(
          key === 'voice_presence:user_channels:user-1' ? ['ch'] : ['d'],
        ),
      );

      await service.onReplayVoiceSettingChanged({ userId: 'user-1' });

      expect(sentUsers()).toEqual([
        expect.objectContaining({
          room: 'ch',
          event: ServerEvents.VOICE_CHANNEL_USER_UPDATED,
          user: expect.objectContaining({ voiceInReplays: false }),
        }),
        expect.objectContaining({
          room: 'dm:d',
          event: ServerEvents.DM_VOICE_USER_UPDATED,
          user: expect.objectContaining({ voiceInReplays: false }),
        }),
      ]);
    });

    it('updates an entry registered before the webhook told what the app can do', async () => {
      stored();
      mockDatabaseService.directMessageGroup.findUnique.mockResolvedValue(null);

      await service.handleWebhookParticipantJoined(
        'ch',
        'user-1',
        undefined,
        'LK_1',
        true,
      );

      expect(keys.get(NOTICE)).toBe('LK_1');
      expect(sentUsers()).toEqual([
        expect.objectContaining({
          event: ServerEvents.VOICE_CHANNEL_USER_UPDATED,
        }),
      ]);
    });

    it('keeps the recording mark and the notice alive on a heartbeat', async () => {
      stored();
      mockRedis.expire.mockResolvedValue(1);
      await service.refreshPresence('ch', 'user-1');
      expect(mockRedis.expire).toHaveBeenCalledWith(MARK, 86_400);
      expect(mockRedis.expire).toHaveBeenCalledWith(NOTICE, 86_400);
    });

    it('takes a notice of another session as none', async () => {
      mockRedis.smembers.mockResolvedValue(['user-1']);
      mockRedis.mget.mockResolvedValueOnce([entry({ sid: 'LK_2' })]);
      noticed();
      const [user] = await service.getChannelPresence('ch');
      expect(user.voiceInReplays).toBe(false);
    });

    it('stores no session with the mark while LiveKit can’t be asked', async () => {
      stored();
      livekitService.roomSessions.mockResolvedValue(null);
      await service.setRecordsVoices('channel', 'ch', 'user-1', true);
      expect(keys.get(MARK)).toBe('');
    });

    it.each(['channel', 'dm'] as const)(
      'fails a %s notice that could not be sent',
      async (kind) => {
        stored();
        websocketService.sendToRoom.mockReturnValue(false);
        for (const recording of [true, false]) {
          await expect(
            service.setRecordsVoices(kind, 'ch', 'user-1', recording),
          ).rejects.toThrow(ServiceUnavailableException);
        }
      },
    );

    it('fails a start whose mark is gone before the call is told', async () => {
      stored();
      mockRedis.set.mockResolvedValue('OK');
      await expect(
        service.setRecordsVoices('channel', 'ch', 'user-1', true),
      ).rejects.toThrow(ServiceUnavailableException);
      expect(websocketService.sendToRoom).not.toHaveBeenCalled();
    });

    it('sends on a heartbeat what the call was not told, once', async () => {
      stored();
      noticed();
      keys.set('voice_replay_told:ch:user-1', '10');
      keptOut.mockResolvedValue([{ userId: 'user-1' }]);
      mockRedis.expire.mockResolvedValue(1);

      await service.refreshPresence('ch', 'user-1');
      await service.refreshPresence('ch', 'user-1');

      expect(sentUsers()).toEqual([
        expect.objectContaining({
          event: ServerEvents.VOICE_CHANNEL_USER_UPDATED,
          user: expect.objectContaining({ voiceInReplays: false }),
        }),
      ]);
    });
  });
});
