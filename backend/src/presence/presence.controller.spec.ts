import { TestBed } from '@suites/unit';
import type { Mocked } from '@suites/doubles.jest';
import { PresenceController } from './presence.controller';
import { PresenceService } from './presence.service';
import { AuthenticatedRequest } from '@/types';
import { UserFactory } from '@/test-utils';

const VIEWER = {
  user: { id: '00000000-0000-4000-a000-0000000000aa' },
} as unknown as AuthenticatedRequest;

describe('PresenceController', () => {
  let controller: PresenceController;
  let presenceService: Mocked<PresenceService>;

  const mockUsers = [
    UserFactory.build({ id: '00000000-0000-4000-a000-000000000001' }),
    UserFactory.build({ id: '00000000-0000-4000-a000-000000000002' }),
    UserFactory.build({ id: '00000000-0000-4000-a000-000000000003' }),
  ];

  beforeEach(async () => {
    const { unit, unitRef } =
      await TestBed.solitary(PresenceController).compile();

    controller = unit;
    presenceService = unitRef.get(PresenceService);
    // default: every target is visible to the viewer and nobody is idle
    presenceService.visibleUserIds.mockImplementation((_viewer, ids) =>
      Promise.resolve(new Set(ids)),
    );
    presenceService.areIdle.mockResolvedValue({});
  });

  afterEach(() => {
    jest.clearAllMocks();
  });

  it('should be defined', () => {
    expect(controller).toBeDefined();
  });

  describe('getUserPresence', () => {
    it('should return user presence when user is online', async () => {
      const userId = mockUsers[0].id;
      presenceService.getUserStatus.mockResolvedValue('online');

      const result = await controller.getUserPresence(VIEWER, userId);

      expect(result).toEqual({
        userId,
        isOnline: true,
        status: 'online',
      });
      expect(presenceService.getUserStatus).toHaveBeenCalledWith(userId);
    });

    it('should return status idle and isOnline true when the user is idle', async () => {
      const userId = mockUsers[0].id;
      presenceService.getUserStatus.mockResolvedValue('idle');

      await expect(controller.getUserPresence(VIEWER, userId)).resolves.toEqual(
        {
          userId,
          isOnline: true,
          status: 'idle',
        },
      );
    });

    it('should return user presence when user is offline', async () => {
      const userId = mockUsers[0].id;
      presenceService.getUserStatus.mockResolvedValue('offline');

      const result = await controller.getUserPresence(VIEWER, userId);

      expect(result).toEqual({
        userId,
        isOnline: false,
        status: 'offline',
      });
    });

    it('should include userId in response', async () => {
      const userId = 'test-user-123';
      presenceService.getUserStatus.mockResolvedValue('online');

      const result = await controller.getUserPresence(VIEWER, userId);

      expect(result.userId).toBe(userId);
    });
  });

  describe('getBulkPresence', () => {
    it('should return presence for all online users', async () => {
      const onlineUserIds = [mockUsers[0].id, mockUsers[1].id];
      presenceService.getOnlineUsers.mockResolvedValue(onlineUserIds);

      const result = await controller.getBulkPresence(VIEWER);

      expect(result.presence).toEqual({
        [onlineUserIds[0]]: true,
        [onlineUserIds[1]]: true,
      });
      expect(result.idleUserIds).toEqual([]);
      expect(presenceService.getOnlineUsers).toHaveBeenCalled();
    });

    it('should return empty object when no users are online', async () => {
      presenceService.getOnlineUsers.mockResolvedValue([]);

      const result = await controller.getBulkPresence(VIEWER);

      expect(result.presence).toEqual({});
      expect(result.idleUserIds).toEqual([]);
      expect(presenceService.areIdle).not.toHaveBeenCalled();
    });

    it('should mark all returned users as online', async () => {
      const onlineUserIds = [mockUsers[0].id, mockUsers[1].id, mockUsers[2].id];
      presenceService.getOnlineUsers.mockResolvedValue(onlineUserIds);

      const result = await controller.getBulkPresence(VIEWER);

      // All users should be marked as true (online)
      expect(Object.values(result.presence).every((v) => v === true)).toBe(
        true,
      );
    });

    it('returns the idle subset of the online users', async () => {
      const [u1, u2, u3] = mockUsers.map((u) => u.id);
      presenceService.getOnlineUsers.mockResolvedValue([u1, u2, u3]);
      presenceService.areIdle.mockResolvedValue({
        [u1]: true,
        [u2]: false,
        [u3]: true,
      });

      const result = await controller.getBulkPresence(VIEWER);

      expect(result.presence).toEqual({ [u1]: true, [u2]: true, [u3]: true });
      expect(result.idleUserIds).toEqual([u1, u3]);
    });
  });

  describe('getMultipleUserPresence', () => {
    it('should return presence for multiple users via areOnline', async () => {
      const user1 = mockUsers[0].id;
      const user2 = mockUsers[1].id;
      const userIds = `${user1},${user2}`;

      presenceService.areOnline.mockResolvedValue({
        [user1]: true,
        [user2]: false,
      });

      const result = await controller.getMultipleUserPresence(VIEWER, userIds);

      expect(result.presence).toEqual({
        [user1]: true,
        [user2]: false,
      });
      expect(result.idleUserIds).toEqual([]);
      expect(presenceService.areOnline).toHaveBeenCalledWith([user1, user2]);
      expect(presenceService.areIdle).toHaveBeenCalledWith([user1]);
    });

    it('should handle single user ID', async () => {
      const userId = mockUsers[0].id;
      presenceService.areOnline.mockResolvedValue({ [userId]: true });

      const result = await controller.getMultipleUserPresence(VIEWER, userId);

      expect(result.presence).toEqual({
        [userId]: true,
      });
      expect(presenceService.areOnline).toHaveBeenCalledWith([userId]);
    });

    it('should filter out non-UUID values', async () => {
      const validId = mockUsers[0].id;
      const userIds = `${validId},not-a-uuid,,,also-invalid`;

      presenceService.areOnline.mockResolvedValue({ [validId]: true });

      const result = await controller.getMultipleUserPresence(VIEWER, userIds);

      expect(result.presence).toEqual({ [validId]: true });
      expect(presenceService.areOnline).toHaveBeenCalledWith([validId]);
    });

    it('should handle mixed online/offline status', async () => {
      const user1 = mockUsers[0].id;
      const user2 = mockUsers[1].id;
      const user3 = mockUsers[2].id;
      const userIds = `${user1},${user2},${user3}`;

      presenceService.areOnline.mockResolvedValue({
        [user1]: true,
        [user2]: false,
        [user3]: true,
      });

      const result = await controller.getMultipleUserPresence(VIEWER, userIds);

      expect(result.presence).toEqual({
        [user1]: true,
        [user2]: false,
        [user3]: true,
      });
    });

    it('returns the idle subset of the online users only', async () => {
      const user1 = mockUsers[0].id;
      const user2 = mockUsers[1].id;
      const user3 = mockUsers[2].id;
      const userIds = `${user1},${user2},${user3}`;

      presenceService.areOnline.mockResolvedValue({
        [user1]: true,
        [user2]: false,
        [user3]: true,
      });
      presenceService.areIdle.mockResolvedValue({
        [user1]: true,
        [user2]: true,
        [user3]: false,
      });

      const result = await controller.getMultipleUserPresence(VIEWER, userIds);

      expect(result.presence).toEqual({
        [user1]: true,
        [user2]: false,
        [user3]: true,
      });
      expect(result.idleUserIds).toEqual([user1]);
      expect(presenceService.areIdle).toHaveBeenCalledWith([user1, user3]);
    });

    it('should handle empty user IDs gracefully', async () => {
      presenceService.areOnline.mockResolvedValue({});

      const result = await controller.getMultipleUserPresence(VIEWER, '');

      expect(result.presence).toEqual({});
      expect(result.idleUserIds).toEqual([]);
      expect(presenceService.areOnline).toHaveBeenCalledWith([]);
    });
  });

  describe('visibility (strangers read as offline)', () => {
    const stranger = mockUsers[0].id;
    const mate = mockUsers[1].id;

    beforeEach(() => {
      presenceService.visibleUserIds.mockImplementation((_viewer, ids) =>
        Promise.resolve(new Set(ids.filter((id) => id === mate))),
      );
    });

    it('user/:userId reports a stranger as offline without reading presence', async () => {
      presenceService.getUserStatus.mockResolvedValue('online');

      const result = await controller.getUserPresence(VIEWER, stranger);

      expect(result).toEqual({
        userId: stranger,
        isOnline: false,
        status: 'offline',
      });
      expect(presenceService.getUserStatus).not.toHaveBeenCalled();
    });

    it('user/:userId answers for a connected user', async () => {
      presenceService.getUserStatus.mockResolvedValue('idle');
      expect(await controller.getUserPresence(VIEWER, mate)).toEqual({
        userId: mate,
        isOnline: true,
        status: 'idle',
      });
    });

    it('users/:userIds reports strangers as offline and idle only among visible online users', async () => {
      presenceService.areOnline.mockResolvedValue({ [mate]: true });
      presenceService.areIdle.mockResolvedValue({ [mate]: true });

      const result = await controller.getMultipleUserPresence(
        VIEWER,
        `${stranger},${mate}`,
      );

      expect(result.presence).toEqual({ [stranger]: false, [mate]: true });
      expect(result.idleUserIds).toEqual([mate]);
      expect(presenceService.areOnline).toHaveBeenCalledWith([mate]);
      expect(presenceService.areIdle).toHaveBeenCalledWith([mate]);
    });

    it('users/bulk returns only online users visible to the viewer and their idle subset', async () => {
      presenceService.getOnlineUsers.mockResolvedValue([stranger, mate]);
      presenceService.areIdle.mockResolvedValue({ [mate]: true });

      const result = await controller.getBulkPresence(VIEWER);

      expect(result.presence).toEqual({ [mate]: true });
      expect(result.idleUserIds).toEqual([mate]);
      expect(presenceService.areIdle).toHaveBeenCalledWith([mate]);
    });
  });

  describe('getCommunityPresence', () => {
    it('returns the service’s community presence as-is', async () => {
      const communityId = '00000000-0000-4000-a000-0000000000cc';
      const presence = {
        onlineUserIds: [mockUsers[0].id, mockUsers[1].id],
        idleUserIds: [mockUsers[0].id],
        onlineCount: 2,
        memberCount: 5,
      };
      presenceService.getCommunityPresence.mockResolvedValue(presence);

      await expect(
        controller.getCommunityPresence(communityId),
      ).resolves.toEqual(presence);
      expect(presenceService.getCommunityPresence).toHaveBeenCalledWith(
        communityId,
      );
    });
  });
});
