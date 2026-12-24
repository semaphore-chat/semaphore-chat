import { MESSAGE_INCLUDE_WITH_REPLY } from '@/messages/message.mapper';
import { TestBed } from '@suites/unit';
import type { Mocked } from '@suites/doubles.jest';
import { EventEmitter2 } from '@nestjs/event-emitter';
import { getQueueToken } from '@nestjs/bullmq';
import type { Queue } from 'bullmq';
import { TIMEOUT_EXPIRY_QUEUE } from '@/jobs/jobs.constants';
import { ModerationService } from './moderation.service';
import { DatabaseService } from '@/database/database.service';
import { CommunityRolesService } from '@/roles/community-roles.service';
import { MembershipService } from '@/membership/membership.service';
import { WebsocketService } from '@/websocket/websocket.service';
import { PermissionsCacheService } from '@/roles/permissions-cache.service';
import { PermissionsService } from '@/roles/permissions.service';
import {
  ForbiddenException,
  NotFoundException,
  ConflictException,
} from '@nestjs/common';
import {
  createMockDatabase,
  ChannelFactory,
  MessageFactory,
} from '@/test-utils';
import { InstanceRole, ModerationAction } from '@prisma/client';
import { RoomEvents } from '@/rooms/room-subscription.events';
import { RoomName } from '@/common/utils/room-name.util';
import { ServerEvents } from '@semaphore-chat/shared';

describe('ModerationService', () => {
  let service: ModerationService;
  let mockDatabase: ReturnType<typeof createMockDatabase>;
  let communityRolesService: Mocked<CommunityRolesService>;
  let membershipService: Mocked<MembershipService>;
  let websocketService: Mocked<WebsocketService>;
  let eventEmitter: Mocked<EventEmitter2>;
  let permissionsCacheService: Mocked<PermissionsCacheService>;
  let permissionsService: Mocked<PermissionsService>;
  let timeoutExpiryQueue: Mocked<Queue>;

  const moderatorId = 'moderator-123';
  const userId = 'user-456';
  const communityId = 'community-789';
  const channelId = 'channel-321';
  const messageId = 'message-654';

  beforeEach(async () => {
    mockDatabase = createMockDatabase();
    // The row locks find their rows
    mockDatabase.$queryRaw.mockResolvedValue([{ id: 'row-1' }]);

    const { unit, unitRef } = await TestBed.solitary(ModerationService)
      .mock(DatabaseService)
      .final(mockDatabase)
      .compile();

    service = unit;
    communityRolesService = unitRef.get(CommunityRolesService);
    membershipService = unitRef.get(MembershipService);
    websocketService = unitRef.get(WebsocketService);
    eventEmitter = unitRef.get(EventEmitter2);
    permissionsCacheService = unitRef.get(PermissionsCacheService);
    timeoutExpiryQueue = unitRef.get(getQueueToken(TIMEOUT_EXPIRY_QUEUE));

    // Default: user lookups return empty (enrichment queries)
    mockDatabase.user.findMany.mockResolvedValue([]);
    // Default: no target is the instance owner
    permissionsService = unitRef.get(PermissionsService);
    permissionsService.instanceOwnerIds.mockResolvedValue(new Set());
  });

  afterEach(() => {
    jest.clearAllMocks();
  });

  /** The payload of the `event` sent to `room`, if any. */
  const sentTo = (room: string, event: ServerEvents) =>
    websocketService.sendToRoom.mock.calls.find(
      ([r, e]) => r === room && e === event,
    )?.[2];

  // Position-based role mocks: lower position = higher rank (Community Admin=10, Moderator=20, Member=100)
  const mockAdminRole = {
    id: '1',
    name: 'Community Admin',
    actions: [] as any[],
    createdAt: new Date(),
    isDefault: true,
    position: 10,
    colour: null,
    hoist: false,
  };
  const mockModeratorRole = {
    id: '2',
    name: 'Moderator',
    actions: [] as any[],
    createdAt: new Date(),
    isDefault: true,
    position: 20,
    colour: null,
    hoist: false,
  };
  const mockMemberRole = {
    id: '3',
    name: 'Member',
    actions: [] as any[],
    createdAt: new Date(),
    isDefault: true,
    position: 100,
    colour: null,
    hoist: false,
  };

  const createMockUserRoles = (roles: (typeof mockAdminRole)[]) => ({
    userId: 'test-user',
    resourceId: communityId,
    resourceType: 'COMMUNITY' as const,
    roles,
  });

  /** The transaction kick and ban run their membership removal in. */
  const mockRemovalTransaction = () => {
    const mockTx = {
      $queryRaw: jest.fn().mockResolvedValue([{ id: 'membership-1' }]),
      threadSubscriber: {
        deleteMany: jest.fn().mockResolvedValue({ count: 0 }),
      },
      communityBan: {
        findUnique: jest.fn().mockResolvedValue(null),
        upsert: jest.fn().mockResolvedValue({}),
      },
      channelMembership: {
        deleteMany: jest.fn().mockResolvedValue({ count: 0 }),
      },
      aliasGroupMember: {
        deleteMany: jest.fn().mockResolvedValue({ count: 0 }),
      },
      readReceipt: { deleteMany: jest.fn().mockResolvedValue({ count: 0 }) },
      notification: { deleteMany: jest.fn().mockResolvedValue({ count: 0 }) },
      channelNotificationOverride: {
        deleteMany: jest.fn().mockResolvedValue({ count: 0 }),
      },
      userRoles: { deleteMany: jest.fn().mockResolvedValue({ count: 0 }) },
      membership: {
        findUnique: jest.fn().mockResolvedValue({ id: 'membership-1' }),
        delete: jest.fn().mockResolvedValue({}),
      },
      moderationLog: { create: jest.fn().mockResolvedValue({}) },
    };
    mockDatabase.$transaction.mockImplementation(
      (callback: (tx: typeof mockTx) => unknown) => callback(mockTx),
    );
    return mockTx;
  };

  // =========================================
  // POSITION-BASED HIERARCHY TESTS
  // =========================================
  describe('role hierarchy (position-based)', () => {
    const setupBanScaffold = (moderatorRoles: any[], targetRoles: any[]) => {
      communityRolesService.getUserRolesForCommunity
        .mockResolvedValueOnce(createMockUserRoles(moderatorRoles))
        .mockResolvedValueOnce(createMockUserRoles(targetRoles));
      mockDatabase.user.findUnique.mockResolvedValue({ id: userId } as any);
      membershipService.isMember.mockResolvedValue(true);
      mockDatabase.communityBan.findUnique.mockResolvedValue(null);
      const mockTx = {
        $queryRaw: jest.fn().mockResolvedValue([{ id: 'membership-1' }]),
        threadSubscriber: {
          deleteMany: jest.fn().mockResolvedValue({ count: 0 }),
        },
        communityBan: {
          findUnique: jest.fn().mockResolvedValue(null),
          upsert: jest.fn().mockResolvedValue({}),
        },
        channelMembership: {
          deleteMany: jest.fn().mockResolvedValue({ count: 0 }),
        },
        aliasGroupMember: {
          deleteMany: jest.fn().mockResolvedValue({ count: 0 }),
        },
        readReceipt: {
          deleteMany: jest.fn().mockResolvedValue({ count: 0 }),
        },
        notification: {
          deleteMany: jest.fn().mockResolvedValue({ count: 0 }),
        },
        channelNotificationOverride: {
          deleteMany: jest.fn().mockResolvedValue({ count: 0 }),
        },
        userRoles: { deleteMany: jest.fn().mockResolvedValue({ count: 0 }) },
        membership: {
          findUnique: jest.fn().mockResolvedValue({ id: 'membership-1' }),
          delete: jest.fn().mockResolvedValue({}),
        },
        moderationLog: { create: jest.fn().mockResolvedValue({}) },
      };
      mockDatabase.$transaction.mockImplementation((callback: any) =>
        callback(mockTx),
      );
    };

    it('user with roles at positions [20, 100] has effective rank 20 (best/lowest wins)', async () => {
      // Moderator has both Moderator (20) and Member (100) roles → effective rank = 20
      // Target has only Member (100) → effective rank = 100
      // 20 < 100 → can moderate → ban succeeds
      setupBanScaffold([mockModeratorRole, mockMemberRole], [mockMemberRole]);

      await expect(
        service.banUser(communityId, userId, moderatorId),
      ).resolves.not.toThrow();
    });

    it('canModerate is true when moderator best position (10) < target best position (20)', async () => {
      // Admin (10) vs Moderator (20) → 10 < 20 → can moderate
      setupBanScaffold([mockAdminRole], [mockModeratorRole]);

      await expect(
        service.banUser(communityId, userId, moderatorId),
      ).resolves.not.toThrow();
    });

    it('canModerate is false when positions are equal (20 vs 20)', async () => {
      // Both have Moderator (20) → equal → strictly-lower required → cannot moderate
      communityRolesService.getUserRolesForCommunity
        .mockResolvedValueOnce(createMockUserRoles([mockModeratorRole]))
        .mockResolvedValueOnce(createMockUserRoles([mockModeratorRole]));

      await expect(
        service.banUser(communityId, userId, moderatorId),
      ).rejects.toThrow(ForbiddenException);
    });

    it('user with zero roles can never moderate anyone', async () => {
      // Moderator has no roles → cannot moderate even a Member
      communityRolesService.getUserRolesForCommunity
        .mockResolvedValueOnce(createMockUserRoles([])) // moderator: no roles
        .mockResolvedValueOnce(createMockUserRoles([mockMemberRole])); // target: Member

      await expect(
        service.banUser(communityId, userId, moderatorId),
      ).rejects.toThrow(ForbiddenException);
    });

    it('anyone with a role can moderate a zero-role user', async () => {
      // Moderator has Member role (100) → target has no roles (MAX_SAFE_INTEGER)
      // 100 < MAX_SAFE_INTEGER → can moderate
      setupBanScaffold([mockMemberRole], []);

      await expect(
        service.banUser(communityId, userId, moderatorId),
      ).resolves.not.toThrow();
    });

    it('role named "Janitor" at position 10 outranks "Community Admin" at position 50 — names are irrelevant', async () => {
      // Custom "Janitor" role at position 10 beats "Community Admin" at position 50
      const janitorRole = {
        id: '99',
        name: 'Janitor',
        actions: [] as any[],
        createdAt: new Date(),
        isDefault: false,
        position: 10,
        colour: null,
        hoist: false,
      };
      const renamedAdminRole = {
        id: '1',
        name: 'Community Admin',
        actions: [] as any[],
        createdAt: new Date(),
        isDefault: true,
        position: 50,
        colour: null,
        hoist: false,
      };
      // Moderator has "Janitor" (10), target has "Community Admin" (50) → 10 < 50 → can moderate
      setupBanScaffold([janitorRole], [renamedAdminRole]);

      await expect(
        service.banUser(communityId, userId, moderatorId),
      ).resolves.not.toThrow();
    });

    it('role named "Community Admin" at position 50 cannot moderate "Janitor" at position 10', async () => {
      // Names are irrelevant: if "Community Admin" has position 50, it can't beat position 10
      const janitorRole = {
        id: '99',
        name: 'Janitor',
        actions: [] as any[],
        createdAt: new Date(),
        isDefault: false,
        position: 10,
        colour: null,
        hoist: false,
      };
      const renamedAdminRole = {
        id: '1',
        name: 'Community Admin',
        actions: [] as any[],
        createdAt: new Date(),
        isDefault: true,
        position: 50,
        colour: null,
        hoist: false,
      };
      // Moderator has "Community Admin" (50), target has "Janitor" (10) → 50 > 10 → cannot moderate
      communityRolesService.getUserRolesForCommunity
        .mockResolvedValueOnce(createMockUserRoles([renamedAdminRole]))
        .mockResolvedValueOnce(createMockUserRoles([janitorRole]));

      await expect(
        service.banUser(communityId, userId, moderatorId),
      ).rejects.toThrow(ForbiddenException);
    });
  });

  // AUTHZ-3: the instance owner is never a moderation target for a
  // community moderator, whether they hold a community role or not
  describe('instance owner as the target', () => {
    beforeEach(() => {
      permissionsService.instanceOwnerIds.mockResolvedValue(new Set([userId]));
      membershipService.isMember.mockResolvedValue(true);
      mockDatabase.communityBan.findUnique.mockResolvedValue(null);
      mockDatabase.communityTimeout.findUnique.mockResolvedValue(null);
      mockDatabase.communityTimeout.upsert.mockResolvedValue({});
      mockDatabase.moderationLog.create.mockResolvedValue({});
      mockRemovalTransaction();
    });

    describe.each([
      ['with no community role', [] as (typeof mockAdminRole)[]],
      ['with Member only', [mockMemberRole]],
    ])('%s', (_label, ownerRoles) => {
      beforeEach(() => {
        communityRolesService.getUserRolesForCommunity.mockImplementation(
          (id: string) =>
            Promise.resolve(
              createMockUserRoles(
                id === moderatorId ? [mockModeratorRole] : ownerRoles,
              ),
            ),
        );
      });

      it('refuses a timeout', async () => {
        await expect(
          service.timeoutUser(communityId, userId, moderatorId, 2419200),
        ).rejects.toThrow(ForbiddenException);
        expect(mockDatabase.communityTimeout.upsert).not.toHaveBeenCalled();
      });

      it('refuses a kick', async () => {
        await expect(
          service.kickUser(communityId, userId, moderatorId),
        ).rejects.toThrow(ForbiddenException);
      });

      it('refuses a ban', async () => {
        await expect(
          service.banUser(communityId, userId, moderatorId),
        ).rejects.toThrow(ForbiddenException);
      });
    });

    it('another instance owner can still act on them', async () => {
      communityRolesService.getUserRolesForCommunity.mockResolvedValue(
        createMockUserRoles([]),
      );
      await service.timeoutUser(
        communityId,
        userId,
        moderatorId,
        600,
        undefined,
        InstanceRole.OWNER,
      );
      expect(mockDatabase.communityTimeout.upsert).toHaveBeenCalled();
    });
  });

  describe('instance owner bypass (#679)', () => {
    beforeEach(() => {
      // The owner holds no community role at all: rank alone would refuse all three
      communityRolesService.getUserRolesForCommunity.mockResolvedValue(
        createMockUserRoles([]),
      );
      mockDatabase.user.findUnique.mockResolvedValue({ id: userId } as any);
      membershipService.isMember.mockResolvedValue(true);
      mockDatabase.communityBan.findUnique.mockResolvedValue(null);
      mockDatabase.communityTimeout.findUnique.mockResolvedValue(null);
      mockDatabase.communityTimeout.upsert.mockResolvedValue({});
      mockDatabase.moderationLog.create.mockResolvedValue({});
    });

    it('bans someone without holding a community role', async () => {
      const mockTx = mockRemovalTransaction();

      await service.banUser(
        communityId,
        userId,
        moderatorId,
        'owns the instance',
        undefined,
        InstanceRole.OWNER,
      );

      expect(mockTx.communityBan.upsert).toHaveBeenCalledWith(
        expect.objectContaining({
          create: expect.objectContaining({ userId, moderatorId }),
        }),
      );
    });

    it('kicks someone without holding a community role', async () => {
      const mockTx = mockRemovalTransaction();

      await service.kickUser(
        communityId,
        userId,
        moderatorId,
        'owns the instance',
        InstanceRole.OWNER,
      );

      expect(mockTx.membership.delete).toHaveBeenCalledWith({
        where: { userId_communityId: { userId, communityId } },
      });
    });

    it('times someone out without holding a community role', async () => {
      await service.timeoutUser(
        communityId,
        userId,
        moderatorId,
        600,
        'owns the instance',
        InstanceRole.OWNER,
      );

      expect(mockDatabase.communityTimeout.upsert).toHaveBeenCalledWith(
        expect.objectContaining({
          create: expect.objectContaining({ userId, moderatorId }),
        }),
      );
    });

    it('still refuses to ban themselves', async () => {
      await expect(
        service.banUser(
          communityId,
          moderatorId,
          moderatorId,
          'self',
          undefined,
          InstanceRole.OWNER,
        ),
      ).rejects.toThrow(ForbiddenException);
    });

    it('still refuses to kick themselves', async () => {
      await expect(
        service.kickUser(
          communityId,
          moderatorId,
          moderatorId,
          'self',
          InstanceRole.OWNER,
        ),
      ).rejects.toThrow(ForbiddenException);
    });

    it('still refuses to time themselves out', async () => {
      await expect(
        service.timeoutUser(
          communityId,
          moderatorId,
          moderatorId,
          600,
          'self',
          InstanceRole.OWNER,
        ),
      ).rejects.toThrow(ForbiddenException);
    });

    it('does not bypass for a non-owner without a community role', async () => {
      await expect(
        service.kickUser(
          communityId,
          userId,
          moderatorId,
          'not the owner',
          InstanceRole.USER,
        ),
      ).rejects.toThrow(ForbiddenException);
    });
  });

  describe('banUser', () => {
    beforeEach(() => {
      // Setup default mock for role hierarchy (moderator position 10 < target position 100)
      communityRolesService.getUserRolesForCommunity
        .mockResolvedValueOnce(createMockUserRoles([mockAdminRole])) // moderator (position 10)
        .mockResolvedValueOnce(createMockUserRoles([mockMemberRole])); // user (position 100)
      mockDatabase.user.findUnique.mockResolvedValue({ id: userId } as any);
      mockDatabase.communityBan.findUnique.mockResolvedValue(null);
      mockDatabase.moderationLog.create.mockResolvedValue({} as any);
    });

    it('should ban a user successfully', async () => {
      const mockTx = {
        $queryRaw: jest.fn().mockResolvedValue([{ id: 'membership-1' }]),
        threadSubscriber: {
          deleteMany: jest.fn().mockResolvedValue({ count: 0 }),
        },
        communityBan: {
          findUnique: jest.fn().mockResolvedValue(null),
          upsert: jest.fn().mockResolvedValue({}),
        },
        channelMembership: {
          deleteMany: jest.fn().mockResolvedValue({ count: 0 }),
        },
        aliasGroupMember: {
          deleteMany: jest.fn().mockResolvedValue({ count: 0 }),
        },
        readReceipt: {
          deleteMany: jest.fn().mockResolvedValue({ count: 0 }),
        },
        notification: {
          deleteMany: jest.fn().mockResolvedValue({ count: 0 }),
        },
        channelNotificationOverride: {
          deleteMany: jest.fn().mockResolvedValue({ count: 0 }),
        },
        userRoles: { deleteMany: jest.fn().mockResolvedValue({ count: 0 }) },
        membership: {
          findUnique: jest.fn().mockResolvedValue({ id: 'membership-1' }),
          delete: jest.fn().mockResolvedValue({}),
        },
        moderationLog: { create: jest.fn().mockResolvedValue({}) },
      };
      mockDatabase.$transaction.mockImplementation((callback) =>
        callback(mockTx),
      );

      const order: string[] = [];
      websocketService.sendToRoom.mockImplementation((...args) => {
        order.push(args[0]);
        return true;
      });
      eventEmitter.emitAsync.mockImplementation((event) => {
        order.push(String(event));
        return Promise.resolve([]);
      });

      const banExpiresAt = new Date('2026-10-06T13:00:00.000Z');
      await service.banUser(
        communityId,
        userId,
        moderatorId,
        'spam',
        banExpiresAt,
      );

      expect(mockTx.communityBan.upsert).toHaveBeenCalled();
      expect(mockTx.membership.delete).toHaveBeenCalled();
      expect(mockTx.threadSubscriber.deleteMany).toHaveBeenCalledWith({
        where: { userId, parentMessage: { channel: { communityId } } },
      });
      expect(mockTx.moderationLog.create).toHaveBeenCalledWith(
        expect.objectContaining({
          data: expect.objectContaining({
            action: ModerationAction.BAN_USER,
            targetUserId: userId,
          }),
        }),
      );
      // The room removal is awaited before the community-wide emit, so the
      // banned user cannot receive USER_BANNED twice.
      expect(order).toEqual([
        RoomName.user(userId),
        RoomEvents.MODERATION_USER_BANNED,
        RoomName.community(communityId),
      ]);
      expect(eventEmitter.emitAsync).toHaveBeenCalledWith(
        RoomEvents.MODERATION_USER_BANNED,
        { userId, communityId },
      );
      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        RoomName.community(communityId),
        expect.any(String),
        expect.objectContaining({ communityId, userId }),
      );
      // RT-4: the community hears who, not by whom or why; the target does
      expect(
        sentTo(RoomName.community(communityId), ServerEvents.USER_BANNED),
      ).toEqual({
        communityId,
        userId,
        expiresAt: banExpiresAt.toISOString(),
      });
      expect(sentTo(RoomName.user(userId), ServerEvents.USER_BANNED)).toEqual(
        expect.objectContaining({
          moderatorId,
          reason: 'spam',
          expiresAt: banExpiresAt.toISOString(),
        }),
      );
      // removeMemberInternal removes role assignments via a raw
      // tx.userRoles.deleteMany, bypassing CommunityRolesService — banUser must
      // bump the target user's epoch explicitly.
      expect(permissionsCacheService.bumpUserEpoch).toHaveBeenCalledWith(
        userId,
      );
    });

    it('should throw ForbiddenException when moderator has lower rank (higher position number)', async () => {
      communityRolesService.getUserRolesForCommunity.mockReset();
      communityRolesService.getUserRolesForCommunity
        .mockResolvedValueOnce(createMockUserRoles([mockMemberRole])) // moderator (position 100)
        .mockResolvedValueOnce(createMockUserRoles([mockAdminRole])); // user (position 10)

      await expect(
        service.banUser(communityId, userId, moderatorId, 'spam'),
      ).rejects.toThrow(ForbiddenException);
      expect(permissionsCacheService.bumpUserEpoch).not.toHaveBeenCalled();
    });

    it('should ban a user who is not a member, removing nothing', async () => {
      // Every row lock finds its row but the membership's
      mockDatabase.$queryRaw.mockImplementation(((sql: TemplateStringsArray) =>
        Promise.resolve(
          sql.join('').includes('"Membership"') ? [] : [{ id: 'row-1' }],
        )) as any);

      await service.banUser(communityId, userId, moderatorId, 'spam');

      expect(mockDatabase.communityBan.upsert).toHaveBeenCalled();
      expect(mockDatabase.membership.delete).not.toHaveBeenCalled();
      // No removal, so no event (and no reason text) to that user
      expect(
        websocketService.sendToRoom.mock.calls.map((call) => call[0]),
      ).toEqual([RoomName.community(communityId)]);
    });

    it('should ban again once a temporary ban has run out', async () => {
      mockDatabase.communityBan.findUnique.mockResolvedValue({
        active: true,
        expiresAt: new Date(Date.now() - 1000),
      } as any);

      await service.banUser(communityId, userId, moderatorId, 'spam');

      expect(mockDatabase.communityBan.upsert).toHaveBeenCalled();
    });

    it('should throw NotFoundException when the user does not exist', async () => {
      mockDatabase.user.findUnique.mockResolvedValue(null);

      await expect(
        service.banUser(communityId, userId, moderatorId, 'spam'),
      ).rejects.toThrow(NotFoundException);
      expect(mockDatabase.communityBan.upsert).not.toHaveBeenCalled();
    });

    it('should throw ConflictException when user is already banned', async () => {
      mockDatabase.communityBan.findUnique.mockResolvedValue({
        id: 'ban-1',
        active: true,
      } as any);

      await expect(
        service.banUser(communityId, userId, moderatorId, 'spam'),
      ).rejects.toThrow(ConflictException);
    });

    it('should allow temporary bans with expiry date', async () => {
      const expiresAt = new Date(Date.now() + 86400000); // 1 day from now
      const mockTx = {
        $queryRaw: jest.fn().mockResolvedValue([{ id: 'membership-1' }]),
        threadSubscriber: {
          deleteMany: jest.fn().mockResolvedValue({ count: 0 }),
        },
        communityBan: {
          findUnique: jest.fn().mockResolvedValue(null),
          upsert: jest.fn().mockResolvedValue({}),
        },
        channelMembership: {
          deleteMany: jest.fn().mockResolvedValue({ count: 0 }),
        },
        aliasGroupMember: {
          deleteMany: jest.fn().mockResolvedValue({ count: 0 }),
        },
        readReceipt: {
          deleteMany: jest.fn().mockResolvedValue({ count: 0 }),
        },
        notification: {
          deleteMany: jest.fn().mockResolvedValue({ count: 0 }),
        },
        channelNotificationOverride: {
          deleteMany: jest.fn().mockResolvedValue({ count: 0 }),
        },
        userRoles: { deleteMany: jest.fn().mockResolvedValue({ count: 0 }) },
        membership: {
          findUnique: jest.fn().mockResolvedValue({ id: 'membership-1' }),
          delete: jest.fn().mockResolvedValue({}),
        },
        moderationLog: { create: jest.fn().mockResolvedValue({}) },
      };
      mockDatabase.$transaction.mockImplementation((callback) =>
        callback(mockTx),
      );

      await service.banUser(
        communityId,
        userId,
        moderatorId,
        'temp ban',
        expiresAt,
      );

      expect(mockTx.communityBan.upsert).toHaveBeenCalledWith(
        expect.objectContaining({
          create: expect.objectContaining({ expiresAt }),
        }),
      );
    });
  });

  describe('unbanUser', () => {
    it('should unban a user successfully', async () => {
      mockDatabase.communityBan.findUnique.mockResolvedValue({
        id: 'ban-1',
        active: true,
      } as any);
      mockDatabase.communityBan.update.mockResolvedValue({} as any);
      mockDatabase.moderationLog.create.mockResolvedValue({} as any);

      await service.unbanUser(communityId, userId, moderatorId, 'appealed');

      expect(mockDatabase.communityBan.update).toHaveBeenCalledWith({
        where: { communityId_userId: { communityId, userId } },
        data: { active: false },
      });
      expect(mockDatabase.moderationLog.create).toHaveBeenCalledWith(
        expect.objectContaining({
          data: expect.objectContaining({
            action: ModerationAction.UNBAN_USER,
          }),
        }),
      );
    });

    it('tells the community a ban was lifted, without who lifted it (RT-4)', async () => {
      mockDatabase.communityBan.findUnique.mockResolvedValue({
        id: 'ban-1',
        active: true,
      });

      await service.unbanUser(communityId, userId, moderatorId, 'appealed');

      expect(websocketService.sendToRoom).toHaveBeenCalledTimes(1);
      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        RoomName.community(communityId),
        ServerEvents.USER_UNBANNED,
        { communityId, userId },
      );
    });

    it('emits nothing when the operation fails', async () => {
      mockDatabase.communityBan.findUnique.mockResolvedValue(null);

      await expect(
        service.unbanUser(communityId, userId, moderatorId),
      ).rejects.toThrow(NotFoundException);
      expect(websocketService.sendToRoom).not.toHaveBeenCalled();
    });

    describe('rank', () => {
      const banBy = (bannedBy: string | null) =>
        mockDatabase.communityBan.findUnique.mockResolvedValue({
          id: 'ban-1',
          active: true,
          moderatorId: bannedBy,
        } as any);
      const positions = (byUser: Record<string, number>) =>
        communityRolesService.getUserRolesForCommunity.mockImplementation(
          (id: string) =>
            Promise.resolve({
              roles: byUser[id] ? [{ position: byUser[id] }] : [],
            }) as any,
        );

      it('refuses a ban set by a higher rank', async () => {
        banBy('higher');
        positions({ higher: 10, [moderatorId]: 50 });
        await expect(
          service.unbanUser(communityId, userId, moderatorId),
        ).rejects.toThrow(ForbiddenException);
        expect(mockDatabase.communityBan.update).not.toHaveBeenCalled();
        expect(websocketService.sendToRoom).not.toHaveBeenCalled();
      });

      it('refuses lifting your own ban', async () => {
        banBy('higher');
        await expect(
          service.unbanUser(communityId, moderatorId, moderatorId),
        ).rejects.toThrow(ForbiddenException);
      });

      it('allows a ban set by a peer or lower rank', async () => {
        banBy('peer');
        positions({ peer: 50, [moderatorId]: 50 });
        await service.unbanUser(communityId, userId, moderatorId);
        expect(mockDatabase.communityBan.update).toHaveBeenCalled();
      });

      it('allows a ban whose moderator is gone', async () => {
        banBy(null);
        await service.unbanUser(communityId, userId, moderatorId);
        expect(mockDatabase.communityBan.update).toHaveBeenCalled();
      });

      it('an instance owner is above it', async () => {
        banBy('higher');
        positions({ higher: 10 });
        await service.unbanUser(
          communityId,
          moderatorId,
          moderatorId,
          undefined,
          InstanceRole.OWNER,
        );
        expect(mockDatabase.communityBan.update).toHaveBeenCalled();
      });
    });

    it('should throw NotFoundException when user is not banned', async () => {
      mockDatabase.communityBan.findUnique.mockResolvedValue(null);

      await expect(
        service.unbanUser(communityId, userId, moderatorId),
      ).rejects.toThrow(NotFoundException);
    });

    it('should throw NotFoundException when ban is not active', async () => {
      mockDatabase.communityBan.findUnique.mockResolvedValue({
        id: 'ban-1',
        active: false,
      } as any);

      await expect(
        service.unbanUser(communityId, userId, moderatorId),
      ).rejects.toThrow(NotFoundException);
    });
  });

  describe('isUserBanned', () => {
    it('should return false when no ban exists', async () => {
      mockDatabase.communityBan.findUnique.mockResolvedValue(null);

      const result = await service.isUserBanned(communityId, userId);

      expect(result).toBe(false);
    });

    it('should return true for active ban', async () => {
      mockDatabase.communityBan.findUnique.mockResolvedValue({
        id: 'ban-1',
        active: true,
        expiresAt: null,
      } as any);

      const result = await service.isUserBanned(communityId, userId);

      expect(result).toBe(true);
    });

    it('should return false and auto-expire expired ban', async () => {
      const expiredDate = new Date(Date.now() - 86400000); // yesterday
      mockDatabase.communityBan.findUnique.mockResolvedValue({
        id: 'ban-1',
        active: true,
        expiresAt: expiredDate,
      } as any);
      mockDatabase.communityBan.updateMany.mockResolvedValue({ count: 1 });

      const result = await service.isUserBanned(communityId, userId);

      expect(result).toBe(false);
      expect(mockDatabase.communityBan.updateMany).toHaveBeenCalledWith({
        where: { id: 'ban-1', expiresAt: { lt: expect.any(Date) } },
        data: { active: false },
      });
    });
  });

  describe('kickUser', () => {
    beforeEach(() => {
      // moderator position 10 < target position 100 → can moderate
      communityRolesService.getUserRolesForCommunity
        .mockResolvedValueOnce(createMockUserRoles([mockAdminRole])) // moderator (position 10)
        .mockResolvedValueOnce(createMockUserRoles([mockMemberRole])); // target (position 100)
      membershipService.isMember.mockResolvedValue(true);
      mockDatabase.moderationLog.create.mockResolvedValue({} as any);
    });

    it('should kick a user successfully', async () => {
      const mockTx = {
        $queryRaw: jest.fn().mockResolvedValue([{ id: 'membership-1' }]),
        threadSubscriber: {
          deleteMany: jest.fn().mockResolvedValue({ count: 0 }),
        },
        channelMembership: {
          deleteMany: jest.fn().mockResolvedValue({ count: 0 }),
        },
        aliasGroupMember: {
          deleteMany: jest.fn().mockResolvedValue({ count: 0 }),
        },
        readReceipt: {
          deleteMany: jest.fn().mockResolvedValue({ count: 0 }),
        },
        notification: {
          deleteMany: jest.fn().mockResolvedValue({ count: 0 }),
        },
        channelNotificationOverride: {
          deleteMany: jest.fn().mockResolvedValue({ count: 0 }),
        },
        userRoles: { deleteMany: jest.fn().mockResolvedValue({ count: 0 }) },
        membership: {
          findUnique: jest.fn().mockResolvedValue({ id: 'membership-1' }),
          delete: jest.fn().mockResolvedValue({}),
        },
        moderationLog: { create: jest.fn().mockResolvedValue({}) },
      };
      mockDatabase.$transaction.mockImplementation((callback) =>
        callback(mockTx),
      );

      const order: string[] = [];
      websocketService.sendToRoom.mockImplementation((...args) => {
        order.push(args[0]);
        return true;
      });
      eventEmitter.emitAsync.mockImplementation((event) => {
        order.push(String(event));
        return Promise.resolve([]);
      });

      await service.kickUser(
        communityId,
        userId,
        moderatorId,
        'rule violation',
      );

      expect(mockTx.membership.delete).toHaveBeenCalled();
      // Thread subscriptions in the community go with the membership
      expect(mockTx.threadSubscriber.deleteMany).toHaveBeenCalledWith({
        where: { userId, parentMessage: { channel: { communityId } } },
      });
      expect(mockTx.moderationLog.create).toHaveBeenCalledWith(
        expect.objectContaining({
          data: expect.objectContaining({
            action: ModerationAction.KICK_USER,
          }),
        }),
      );
      // The room removal is awaited before the community-wide emit, so the
      // kicked user cannot receive USER_KICKED twice.
      expect(order).toEqual([
        RoomName.user(userId),
        RoomEvents.MODERATION_USER_KICKED,
        RoomName.community(communityId),
      ]);
      expect(eventEmitter.emitAsync).toHaveBeenCalledWith(
        RoomEvents.MODERATION_USER_KICKED,
        { userId, communityId },
      );
      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        RoomName.community(communityId),
        expect.any(String),
        expect.objectContaining({ communityId, userId }),
      );
      // RT-4: the community hears who, not by whom or why; the target does
      expect(
        sentTo(RoomName.community(communityId), ServerEvents.USER_KICKED),
      ).toEqual({ communityId, userId });
      expect(sentTo(RoomName.user(userId), ServerEvents.USER_KICKED)).toEqual(
        expect.objectContaining({ moderatorId, reason: 'rule violation' }),
      );
      // removeMemberInternal removes role assignments via a raw
      // tx.userRoles.deleteMany, bypassing CommunityRolesService — kickUser must
      // bump the target user's epoch explicitly.
      expect(permissionsCacheService.bumpUserEpoch).toHaveBeenCalledWith(
        userId,
      );
    });

    it('should throw ForbiddenException when moderator has lower rank (higher position number)', async () => {
      communityRolesService.getUserRolesForCommunity.mockReset();
      communityRolesService.getUserRolesForCommunity
        .mockResolvedValueOnce(createMockUserRoles([mockMemberRole])) // moderator (position 100)
        .mockResolvedValueOnce(createMockUserRoles([mockAdminRole])); // target (position 10)

      await expect(
        service.kickUser(communityId, userId, moderatorId, 'rule violation'),
      ).rejects.toThrow(ForbiddenException);
      expect(permissionsCacheService.bumpUserEpoch).not.toHaveBeenCalled();
    });
  });

  describe('timeoutUser', () => {
    beforeEach(() => {
      // moderator position 10 < target position 100 → can moderate
      communityRolesService.getUserRolesForCommunity
        .mockResolvedValueOnce(createMockUserRoles([mockAdminRole])) // moderator (position 10)
        .mockResolvedValueOnce(createMockUserRoles([mockMemberRole])); // target (position 100)
      membershipService.isMember.mockResolvedValue(true);
      mockDatabase.communityTimeout.upsert.mockResolvedValue({} as any);
      mockDatabase.moderationLog.create.mockResolvedValue({} as any);
    });

    it('should timeout a user successfully', async () => {
      await service.timeoutUser(
        communityId,
        userId,
        moderatorId,
        600,
        'cool down',
      );

      expect(mockDatabase.communityTimeout.upsert).toHaveBeenCalled();
      expect(mockDatabase.moderationLog.create).toHaveBeenCalledWith(
        expect.objectContaining({
          data: expect.objectContaining({
            action: ModerationAction.TIMEOUT_USER,
          }),
        }),
      );
      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        RoomName.community(communityId),
        expect.any(String),
        expect.objectContaining({ communityId, userId }),
      );
      // RT-4: the community hears who, not by whom or why; the target does
      expect(
        sentTo(RoomName.community(communityId), ServerEvents.USER_TIMED_OUT),
      ).toEqual({
        communityId,
        userId,
        durationSeconds: 600,
        expiresAt: expect.any(String),
      });
      expect(
        sentTo(RoomName.user(userId), ServerEvents.USER_TIMED_OUT),
      ).toEqual(expect.objectContaining({ moderatorId, reason: 'cool down' }));
      // Timeouts don't touch UserRoles/Role and aren't consulted by
      // PermissionsService — no epoch bump is expected.
      expect(permissionsCacheService.bumpUserEpoch).not.toHaveBeenCalled();
      expect(permissionsCacheService.bumpCommunityEpoch).not.toHaveBeenCalled();
      // Voice: connected calls become listen-only via the room handler
      expect(eventEmitter.emitAsync).toHaveBeenCalledWith(
        RoomEvents.MODERATION_TIMEOUT_CHANGED,
        { userId, communityId },
      );
    });

    it('should throw ForbiddenException when moderator has lower rank (higher position number)', async () => {
      communityRolesService.getUserRolesForCommunity.mockReset();
      communityRolesService.getUserRolesForCommunity
        .mockResolvedValueOnce(createMockUserRoles([mockMemberRole])) // moderator (position 100)
        .mockResolvedValueOnce(createMockUserRoles([mockAdminRole])); // target (position 10)

      await expect(
        service.timeoutUser(communityId, userId, moderatorId, 600),
      ).rejects.toThrow(ForbiddenException);
      expect(timeoutExpiryQueue.add).not.toHaveBeenCalled();
    });

    describe('expiry job', () => {
      const NOW = Date.UTC(2026, 9, 5, 12, 0, 0);

      let nowSpy: jest.SpyInstance<number, []>;

      beforeEach(() => {
        nowSpy = jest.spyOn(Date, 'now').mockReturnValue(NOW);
      });

      afterEach(() => {
        nowSpy.mockRestore();
      });

      it('schedules a delayed job at expiresAt with a deterministic id', async () => {
        mockDatabase.communityTimeout.findUnique.mockResolvedValue(null);

        await service.timeoutUser(communityId, userId, moderatorId, 600);

        const expiresAt = new Date(NOW + 600_000);
        expect(timeoutExpiryQueue.add).toHaveBeenCalledWith(
          'expire',
          {
            userId,
            communityId,
            expiresAt: expiresAt.toISOString(),
            moderatorId,
          },
          {
            jobId: `timeout-expiry-${communityId}-${userId}-${expiresAt.getTime()}`,
            delay: 600_000,
          },
        );
        expect(timeoutExpiryQueue.remove).not.toHaveBeenCalled();
      });

      it('cancels the job of the timeout it replaces', async () => {
        const previous = new Date(NOW + 60_000);
        mockDatabase.communityTimeout.findUnique.mockResolvedValue({
          expiresAt: previous,
        } as any);

        await service.timeoutUser(communityId, userId, moderatorId, 600);

        expect(timeoutExpiryQueue.remove).toHaveBeenCalledWith(
          `timeout-expiry-${communityId}-${userId}-${previous.getTime()}`,
        );
        expect(timeoutExpiryQueue.add).toHaveBeenCalledTimes(1);
      });

      it('still applies the timeout when the queue is unavailable', async () => {
        mockDatabase.communityTimeout.findUnique.mockResolvedValue(null);
        timeoutExpiryQueue.add.mockRejectedValue(new Error('redis down'));

        await expect(
          service.timeoutUser(communityId, userId, moderatorId, 600),
        ).resolves.toBeUndefined();
        expect(mockDatabase.communityTimeout.upsert).toHaveBeenCalled();
      });
    });
  });

  describe('removeTimeout', () => {
    it('should remove timeout successfully', async () => {
      const expiresAt = new Date('2026-10-05T13:00:00.000Z');
      mockDatabase.communityTimeout.findUnique.mockResolvedValue({
        id: 'timeout-1',
        expiresAt,
      } as any);
      mockDatabase.communityTimeout.delete.mockResolvedValue({} as any);
      mockDatabase.moderationLog.create.mockResolvedValue({} as any);

      await service.removeTimeout(communityId, userId, moderatorId, 'mistake');

      expect(mockDatabase.communityTimeout.delete).toHaveBeenCalled();
      // The pending expiry job is no longer needed
      expect(timeoutExpiryQueue.remove).toHaveBeenCalledWith(
        `timeout-expiry-${communityId}-${userId}-${expiresAt.getTime()}`,
      );
      // Voice: publish permissions are restored for connected calls
      expect(eventEmitter.emitAsync).toHaveBeenCalledWith(
        RoomEvents.MODERATION_TIMEOUT_CHANGED,
        { userId, communityId },
      );
      expect(mockDatabase.moderationLog.create).toHaveBeenCalledWith(
        expect.objectContaining({
          data: expect.objectContaining({
            action: ModerationAction.REMOVE_TIMEOUT,
          }),
        }),
      );
      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        RoomName.community(communityId),
        expect.any(String),
        expect.objectContaining({ communityId, userId }),
      );
      // RT-4: the community hears who, not by whom or why; the target does
      expect(
        sentTo(RoomName.community(communityId), ServerEvents.TIMEOUT_REMOVED),
      ).toEqual({ communityId, userId });
      expect(
        sentTo(RoomName.user(userId), ServerEvents.TIMEOUT_REMOVED),
      ).toEqual(expect.objectContaining({ moderatorId, reason: 'mistake' }));
    });

    it('should throw NotFoundException when timeout does not exist', async () => {
      mockDatabase.communityTimeout.findUnique.mockResolvedValue(null);

      await expect(
        service.removeTimeout(communityId, userId, moderatorId),
      ).rejects.toThrow(NotFoundException);
    });
  });

  describe('isUserTimedOut', () => {
    it('should return false when no timeout exists', async () => {
      mockDatabase.communityTimeout.findUnique.mockResolvedValue(null);

      const result = await service.isUserTimedOut(communityId, userId);

      expect(result).toEqual({ isTimedOut: false });
    });

    it('should return true with expiresAt for active timeout', async () => {
      const expiresAt = new Date(Date.now() + 600000); // 10 minutes from now
      mockDatabase.communityTimeout.findUnique.mockResolvedValue({
        id: 'timeout-1',
        expiresAt,
      } as any);

      const result = await service.isUserTimedOut(communityId, userId);

      expect(result).toEqual({ isTimedOut: true, expiresAt });
    });

    it('should auto-clean expired timeout and return false', async () => {
      const expiredDate = new Date(Date.now() - 60000); // 1 minute ago
      mockDatabase.communityTimeout.findUnique.mockResolvedValue({
        id: 'timeout-1',
        expiresAt: expiredDate,
      } as any);
      mockDatabase.communityTimeout.deleteMany.mockResolvedValue({ count: 1 });

      const result = await service.isUserTimedOut(communityId, userId);

      expect(result).toEqual({ isTimedOut: false });
      expect(mockDatabase.communityTimeout.deleteMany).toHaveBeenCalledWith({
        where: { id: 'timeout-1', expiresAt: { lt: expect.any(Date) } },
      });
    });
  });

  describe('getTimeoutStatus', () => {
    const expiresAt = new Date(Date.now() + 600000);
    const ranks = (setter: number, viewer: number) =>
      communityRolesService.getUserRolesForCommunity.mockImplementation(
        (id: string) =>
          Promise.resolve({
            roles: [{ position: id === 'setter' ? setter : viewer }],
          } as any),
      );
    const timedOutBy = (setBy: string | null) =>
      mockDatabase.communityTimeout.findUnique.mockResolvedValue({
        id: 'timeout-1',
        expiresAt,
        moderatorId: setBy,
      } as any);
    const status = (viewer = moderatorId, role?: string) =>
      service.getTimeoutStatus(communityId, userId, viewer, role);

    beforeEach(() => {
      permissionsService.verifyActionsForUserAndResource.mockResolvedValue(
        true,
      );
    });

    it('says nothing about lifting to a member without TIMEOUT_USER', async () => {
      timedOutBy('setter');
      permissionsService.verifyActionsForUserAndResource.mockResolvedValue(
        false,
      );

      expect(await status()).toEqual({ isTimedOut: true, expiresAt });
      expect(
        permissionsService.verifyActionsForUserAndResource,
      ).toHaveBeenCalledWith(moderatorId, communityId, 'COMMUNITY', [
        'TIMEOUT_USER',
      ]);
    });

    it('says nothing about lifting when there is no timeout', async () => {
      mockDatabase.communityTimeout.findUnique.mockResolvedValue(null);

      expect(await status()).toEqual({ isTimedOut: false });
    });

    it('cannot lift a timeout set by a higher role', async () => {
      timedOutBy('setter');
      ranks(10, 20);

      expect(await status()).toEqual({
        isTimedOut: true,
        expiresAt,
        canLift: false,
      });
    });

    it('can lift one set by an equal or lower role', async () => {
      timedOutBy('setter');
      ranks(20, 20);

      expect((await status()).canLift).toBe(true);
    });

    it('can lift their own setting, and one nobody is recorded for', async () => {
      timedOutBy(moderatorId);
      expect((await status()).canLift).toBe(true);
      timedOutBy(null);
      expect((await status()).canLift).toBe(true);
    });

    it('cannot lift their own timeout', async () => {
      timedOutBy('setter');

      expect((await status(userId)).canLift).toBe(false);
    });

    it('lets the instance owner lift any', async () => {
      timedOutBy('setter');
      ranks(10, 20);

      expect((await status(moderatorId, InstanceRole.OWNER)).canLift).toBe(
        true,
      );
    });
  });

  describe('pinMessage', () => {
    it('should pin a message successfully', async () => {
      const channel = ChannelFactory.build({ communityId });
      const message = MessageFactory.build({
        channelId: channel.id,
        pinned: false,
      });
      mockDatabase.message.findUnique.mockResolvedValue({
        ...message,
        channel,
      } as any);
      mockDatabase.message.updateMany.mockResolvedValue({ count: 1 });
      mockDatabase.moderationLog.create.mockResolvedValue({} as any);

      await service.pinMessage(message.id, moderatorId);

      expect(mockDatabase.message.updateMany).toHaveBeenCalledWith({
        where: { id: message.id, pinned: false, deletedAt: null },
        data: expect.objectContaining({
          pinned: true,
          pinnedBy: moderatorId,
        }),
      });
      expect(websocketService.sendToRoom).toHaveBeenCalled();
    });

    it('should throw NotFoundException when message not found', async () => {
      mockDatabase.message.findUnique.mockResolvedValue(null);

      await expect(service.pinMessage(messageId, moderatorId)).rejects.toThrow(
        NotFoundException,
      );
    });

    it('should throw ForbiddenException for direct messages', async () => {
      const message = MessageFactory.build({
        channelId: null,
        directMessageGroupId: 'dm-123',
      });
      mockDatabase.message.findUnique.mockResolvedValue({
        ...message,
        channel: null,
      } as any);

      await expect(service.pinMessage(message.id, moderatorId)).rejects.toThrow(
        ForbiddenException,
      );
    });

    it('should not pin a message a moderator deleted', async () => {
      const channel = ChannelFactory.build({ communityId });
      const message = MessageFactory.build({
        channelId: channel.id,
        pinned: false,
        deletedAt: new Date(),
      });
      mockDatabase.message.findUnique.mockResolvedValue({
        ...message,
        channel,
      } as any);

      await expect(service.pinMessage(message.id, moderatorId)).rejects.toThrow(
        NotFoundException,
      );
      expect(mockDatabase.message.updateMany).not.toHaveBeenCalled();
    });

    it('should throw ConflictException when message is already pinned', async () => {
      const channel = ChannelFactory.build({ communityId });
      const message = MessageFactory.build({
        channelId: channel.id,
        pinned: true,
      });
      mockDatabase.message.findUnique.mockResolvedValue({
        ...message,
        channel,
      } as any);

      await expect(service.pinMessage(message.id, moderatorId)).rejects.toThrow(
        ConflictException,
      );
    });
  });

  describe('unpinMessage', () => {
    it('should unpin a message successfully', async () => {
      const channel = ChannelFactory.build({ communityId });
      const message = MessageFactory.build({
        channelId: channel.id,
        pinned: true,
      });
      mockDatabase.message.findUnique.mockResolvedValue({
        ...message,
        channel,
      } as any);
      mockDatabase.message.updateMany.mockResolvedValue({ count: 1 });
      mockDatabase.moderationLog.create.mockResolvedValue({} as any);

      await service.unpinMessage(message.id, moderatorId);

      expect(mockDatabase.message.updateMany).toHaveBeenCalledWith({
        where: { id: message.id, pinned: true },
        data: expect.objectContaining({
          pinned: false,
          pinnedAt: null,
          pinnedBy: null,
        }),
      });
      expect(websocketService.sendToRoom).toHaveBeenCalled();
    });

    it('should throw ConflictException when message is not pinned', async () => {
      const channel = ChannelFactory.build({ communityId });
      const message = MessageFactory.build({
        channelId: channel.id,
        pinned: false,
      });
      mockDatabase.message.findUnique.mockResolvedValue({
        ...message,
        channel,
      } as any);

      await expect(
        service.unpinMessage(message.id, moderatorId),
      ).rejects.toThrow(ConflictException);
    });
  });

  // #1401: events must go out in the order of the updates
  describe.each([
    [
      'pinMessage',
      false,
      ServerEvents.MESSAGE_PINNED,
      'Message is already pinned',
    ],
    [
      'unpinMessage',
      true,
      ServerEvents.MESSAGE_UNPINNED,
      'Message is not pinned',
    ],
  ] as const)('%s ordering', (method, pinned, event, conflict) => {
    let id: string;

    beforeEach(() => {
      const channel = ChannelFactory.build({ communityId });
      const message = MessageFactory.build({ channelId: channel.id, pinned });
      id = message.id;
      mockDatabase.message.findUnique.mockResolvedValue({
        ...message,
        channel,
      } as any);
      mockDatabase.message.updateMany.mockResolvedValue({ count: 1 });
      mockDatabase.message.update.mockResolvedValue({} as any);
      mockDatabase.moderationLog.create.mockResolvedValue({} as any);
    });

    it('sends the event before writing the log, and still writes it', async () => {
      await service[method](id, moderatorId);

      expect(
        websocketService.sendToRoom.mock.invocationCallOrder[0],
      ).toBeLessThan(
        mockDatabase.moderationLog.create.mock.invocationCallOrder[0],
      );
      expect(mockDatabase.moderationLog.create).toHaveBeenCalledTimes(1);
      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        expect.any(String),
        event,
        expect.objectContaining({ messageId: id }),
      );
    });

    it('conflicts without event or log when another request changed it first', async () => {
      mockDatabase.message.updateMany.mockResolvedValue({ count: 0 });

      await expect(service[method](id, moderatorId)).rejects.toThrow(
        new ConflictException(conflict),
      );
      expect(websocketService.sendToRoom).not.toHaveBeenCalled();
      expect(mockDatabase.moderationLog.create).not.toHaveBeenCalled();
    });
  });

  describe('deleteMessageAsMod', () => {
    it('should soft delete a message successfully', async () => {
      const channel = ChannelFactory.build({ communityId });
      const message = MessageFactory.build({
        channelId: channel.id,
        deletedAt: null,
      });
      mockDatabase.message.findUnique.mockResolvedValue({
        ...message,
        channel,
      } as any);
      mockDatabase.message.update.mockResolvedValue({} as any);
      mockDatabase.moderationLog.create.mockResolvedValue({} as any);

      await service.deleteMessageAsMod(
        message.id,
        moderatorId,
        'inappropriate',
      );

      expect(mockDatabase.message.update).toHaveBeenCalledWith({
        where: { id: message.id },
        data: expect.objectContaining({
          deletedBy: moderatorId,
          deletedByReason: 'inappropriate',
        }),
      });
    });

    it('should throw NotFoundException when message not found', async () => {
      mockDatabase.message.findUnique.mockResolvedValue(null);

      await expect(
        service.deleteMessageAsMod(messageId, moderatorId),
      ).rejects.toThrow(NotFoundException);
    });

    it('should throw ForbiddenException for direct messages', async () => {
      const message = MessageFactory.build({
        channelId: null,
        directMessageGroupId: 'dm-123',
      });
      mockDatabase.message.findUnique.mockResolvedValue({
        ...message,
        channel: null,
      } as any);

      await expect(
        service.deleteMessageAsMod(message.id, moderatorId),
      ).rejects.toThrow(ForbiddenException);
    });

    it('should throw ConflictException when message is already deleted', async () => {
      const channel = ChannelFactory.build({ communityId });
      const message = MessageFactory.build({
        channelId: channel.id,
        deletedAt: new Date(),
      });
      mockDatabase.message.findUnique.mockResolvedValue({
        ...message,
        channel,
      } as any);

      await expect(
        service.deleteMessageAsMod(message.id, moderatorId),
      ).rejects.toThrow(ConflictException);
    });

    it('should emit DELETE_MESSAGE WebSocket event to the channel room', async () => {
      const channel = ChannelFactory.build({ communityId });
      const message = MessageFactory.build({
        channelId: channel.id,
        deletedAt: null,
      });
      mockDatabase.message.findUnique.mockResolvedValue({
        ...message,
        channel,
      } as any);
      mockDatabase.message.update.mockResolvedValue({} as any);
      mockDatabase.moderationLog.create.mockResolvedValue({} as any);

      await service.deleteMessageAsMod(
        message.id,
        moderatorId,
        'rule violation',
      );

      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        message.channelId,
        ServerEvents.DELETE_MESSAGE,
        {
          messageId: message.id,
          channelId: message.channelId,
          directMessageGroupId: null,
          removal: 'soft',
        },
      );
    });
  });

  describe('getModerationLogs', () => {
    it('should return logs with total count', async () => {
      const logs = [
        {
          id: 'log-1',
          action: ModerationAction.BAN_USER,
          moderatorId: 'mod-1',
          targetUserId: null,
        },
        {
          id: 'log-2',
          action: ModerationAction.KICK_USER,
          moderatorId: 'mod-1',
          targetUserId: null,
        },
      ];
      mockDatabase.moderationLog.findMany.mockResolvedValue(logs as any);
      mockDatabase.moderationLog.count.mockResolvedValue(2);

      const result = await service.getModerationLogs(communityId);

      expect(result.total).toBe(2);
      expect(result.logs).toHaveLength(2);
      expect(result.logs[0]).toMatchObject({ id: 'log-1' });
      expect(result.logs[1]).toMatchObject({ id: 'log-2' });
    });

    it('should support filtering by action', async () => {
      mockDatabase.moderationLog.findMany.mockResolvedValue([]);
      mockDatabase.moderationLog.count.mockResolvedValue(0);

      await service.getModerationLogs(communityId, {
        action: ModerationAction.BAN_USER,
      });

      expect(mockDatabase.moderationLog.findMany).toHaveBeenCalledWith(
        expect.objectContaining({
          where: { communityId, action: ModerationAction.BAN_USER },
        }),
      );
    });

    it('returns the message a log entry is about (#703)', async () => {
      mockDatabase.moderationLog.findMany.mockResolvedValue([
        {
          id: 'log-1',
          action: ModerationAction.DELETE_MESSAGE,
          moderatorId: 'mod-1',
          targetUserId: null,
          targetMessageId: 'message-1',
        },
      ] as never);
      mockDatabase.moderationLog.count.mockResolvedValue(1);

      const result = await service.getModerationLogs(communityId);

      expect(result.logs[0]).toMatchObject({
        action: ModerationAction.DELETE_MESSAGE,
        targetMessageId: 'message-1',
      });
    });

    it('should support pagination', async () => {
      mockDatabase.moderationLog.findMany.mockResolvedValue([]);
      mockDatabase.moderationLog.count.mockResolvedValue(0);

      await service.getModerationLogs(communityId, { limit: 10, offset: 20 });

      expect(mockDatabase.moderationLog.findMany).toHaveBeenCalledWith(
        expect.objectContaining({
          skip: 20,
          take: 10,
        }),
      );
    });
  });

  describe('getCommunityIdFromChannel', () => {
    it('should return community ID for valid channel', async () => {
      const channel = ChannelFactory.build({ communityId });
      mockDatabase.channel.findUnique.mockResolvedValue(channel as any);

      const result = await service.getCommunityIdFromChannel(channelId);

      expect(result).toBe(communityId);
    });

    it('should throw NotFoundException when channel not found', async () => {
      mockDatabase.channel.findUnique.mockResolvedValue(null);

      await expect(
        service.getCommunityIdFromChannel(channelId),
      ).rejects.toThrow(NotFoundException);
    });
  });

  describe('getCommunityIdFromMessage', () => {
    it('should return community ID for valid message', async () => {
      const channel = ChannelFactory.build({ communityId });
      const message = MessageFactory.build({ channelId: channel.id });
      mockDatabase.message.findUnique.mockResolvedValue({
        ...message,
        channel,
      } as any);

      const result = await service.getCommunityIdFromMessage(messageId);

      expect(result).toBe(communityId);
    });

    it('should throw NotFoundException when message not found', async () => {
      mockDatabase.message.findUnique.mockResolvedValue(null);

      await expect(
        service.getCommunityIdFromMessage(messageId),
      ).rejects.toThrow(NotFoundException);
    });

    it('should throw NotFoundException for direct messages', async () => {
      const message = MessageFactory.build({
        channelId: null,
        directMessageGroupId: 'dm-123',
      });
      mockDatabase.message.findUnique.mockResolvedValue({
        ...message,
        channel: null,
      } as any);

      await expect(
        service.getCommunityIdFromMessage(message.id),
      ).rejects.toThrow(NotFoundException);
    });
  });

  describe('getBanList', () => {
    it('should return active bans', async () => {
      const bans = [
        { id: 'ban-1', active: true, expiresAt: null },
        {
          id: 'ban-2',
          active: true,
          expiresAt: new Date(Date.now() + 86400000),
        },
      ];
      mockDatabase.communityBan.findMany.mockResolvedValue(bans as any);

      const result = await service.getBanList(communityId);

      expect(result).toHaveLength(2);
    });

    it('should auto-expire and filter out expired bans', async () => {
      const expiredDate = new Date(Date.now() - 86400000);
      const bans = [
        { id: 'ban-1', active: true, expiresAt: null },
        { id: 'ban-2', active: true, expiresAt: expiredDate },
      ];
      mockDatabase.communityBan.findMany.mockResolvedValue(bans as any);
      mockDatabase.communityBan.updateMany.mockResolvedValue({ count: 1 });

      const result = await service.getBanList(communityId);

      expect(result).toHaveLength(1);
      expect(mockDatabase.communityBan.updateMany).toHaveBeenCalledWith({
        where: { id: 'ban-2', expiresAt: { lt: expect.any(Date) } },
        data: { active: false },
      });
    });
  });

  describe('getTimeoutList', () => {
    it('should return active timeouts', async () => {
      const futureDate = new Date(Date.now() + 600000);
      const timeouts = [
        { id: 'timeout-1', expiresAt: futureDate },
        { id: 'timeout-2', expiresAt: futureDate },
      ];
      mockDatabase.communityTimeout.findMany.mockResolvedValue(timeouts as any);

      const result = await service.getTimeoutList(communityId);

      expect(result).toHaveLength(2);
    });

    it('should auto-clean and filter out expired timeouts', async () => {
      const expiredDate = new Date(Date.now() - 60000);
      const futureDate = new Date(Date.now() + 600000);
      const timeouts = [
        { id: 'timeout-1', expiresAt: futureDate },
        { id: 'timeout-2', expiresAt: expiredDate },
      ];
      mockDatabase.communityTimeout.findMany.mockResolvedValue(timeouts as any);
      mockDatabase.communityTimeout.deleteMany.mockResolvedValue({ count: 1 });

      const result = await service.getTimeoutList(communityId);

      expect(result).toHaveLength(1);
      expect(mockDatabase.communityTimeout.deleteMany).toHaveBeenCalledWith({
        where: { id: 'timeout-2', expiresAt: { lt: expect.any(Date) } },
      });
    });
  });

  describe('getPinnedMessages', () => {
    it('should return pinned messages for channel with authors', async () => {
      const messages = [
        MessageFactory.build({
          id: 'msg-1',
          authorId: 'user-1',
          pinned: true,
          searchText: 'not for clients',
        }),
        MessageFactory.build({
          id: 'msg-2',
          authorId: 'user-2',
          pinned: true,
        }),
      ];
      const authors = [
        {
          id: 'user-1',
          username: 'user1',
          displayName: 'User 1',
          avatarUrl: null,
        },
        {
          id: 'user-2',
          username: 'user2',
          displayName: 'User 2',
          avatarUrl: null,
        },
      ];
      mockDatabase.message.findMany.mockResolvedValue(messages as any);
      mockDatabase.user.findMany.mockResolvedValue(authors as any);

      const result = await service.getPinnedMessages(channelId);

      expect(result).toHaveLength(2);
      expect(result[0].author).toEqual(authors[0]);
      expect(result[1].author).toEqual(authors[1]);
      expect(result[0]).not.toHaveProperty('searchText');
      expect(result[0].id).toBe('msg-1');
      // Note: deletedAt is filtered in memory after query
      expect(mockDatabase.message.findMany).toHaveBeenCalledWith({
        where: { channelId, pinned: true },
        orderBy: { pinnedAt: 'asc' },
        include: MESSAGE_INCLUDE_WITH_REPLY,
      });
      expect(mockDatabase.user.findMany).toHaveBeenCalledWith({
        where: { id: { in: ['user-1', 'user-2'] } },
        select: {
          id: true,
          username: true,
          displayName: true,
          avatarUrl: true,
        },
      });
    });
  });
});
