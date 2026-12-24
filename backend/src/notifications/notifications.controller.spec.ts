import { TestBed } from '@suites/unit';
import type { Mocked } from '@suites/doubles.jest';
import { NotificationsController } from './notifications.controller';
import { NotificationsService } from './notifications.service';
import { ChannelNotificationOverride, InstanceRole } from '@prisma/client';
import type { Response } from 'express';

describe('NotificationsController', () => {
  let controller: NotificationsController;
  let notificationsService: Mocked<NotificationsService>;

  const userId = 'user-123';
  const mockReq = { user: { id: userId, role: InstanceRole.USER } } as any;

  beforeEach(async () => {
    const { unit, unitRef } = await TestBed.solitary(
      NotificationsController,
    ).compile();

    controller = unit;
    notificationsService = unitRef.get(NotificationsService);
  });

  afterEach(() => {
    jest.clearAllMocks();
  });

  it('should be defined', () => {
    expect(controller).toBeDefined();
  });

  describe('getNotifications', () => {
    it('should return notifications with unread count', async () => {
      const mockNotifications = [
        {
          id: 'n-1',
          type: 'MENTION',
          read: false,
          channel: { communityId: 'c-1', name: 'general' },
        },
      ] as any;

      notificationsService.getUserNotifications.mockResolvedValue(
        mockNotifications,
      );
      notificationsService.countUserNotifications.mockResolvedValue(1);
      notificationsService.getUnreadCount.mockResolvedValue(5);

      const query = { unreadOnly: false, limit: 50, offset: 0 };
      const result = await controller.getNotifications(mockReq, query);

      expect(result.notifications).toHaveLength(1);
      expect(result.notifications[0].communityId).toBe('c-1');
      // The list carries the channel name too, like the socket event (#649).
      expect(result.notifications[0].channelName).toBe('general');
      expect(result.total).toBe(1);
      expect(result.unreadCount).toBe(5);
      expect(notificationsService.getUserNotifications).toHaveBeenCalledWith(
        userId,
        query,
        undefined,
      );
      expect(notificationsService.countUserNotifications).toHaveBeenCalledWith(
        userId,
        query,
        undefined,
      );
    });

    it('reports the total of every matching row, not the size of the page', async () => {
      const page = Array.from({ length: 50 }, (_, i) => ({
        id: `n-${i}`,
        type: 'MENTION',
        read: false,
        channel: { communityId: 'c-1' },
      })) as any;

      notificationsService.getUserNotifications.mockResolvedValue(page);
      notificationsService.countUserNotifications.mockResolvedValue(137);
      notificationsService.getUnreadCount.mockResolvedValue(80);

      const result = await controller.getNotifications(mockReq, {
        limit: 50,
        offset: 0,
      });

      expect(result.notifications).toHaveLength(50);
      expect(result.total).toBe(137);
    });

    it('should handle null channel gracefully', async () => {
      const mockNotifications = [
        { id: 'n-1', type: 'DM', read: false, channel: null },
      ] as any;

      notificationsService.getUserNotifications.mockResolvedValue(
        mockNotifications,
      );
      notificationsService.countUserNotifications.mockResolvedValue(1);
      notificationsService.getUnreadCount.mockResolvedValue(1);

      const result = await controller.getNotifications(mockReq, {});

      expect(result.notifications[0].communityId).toBeNull();
      expect(result.notifications[0].channelName).toBeNull();
    });
  });

  describe('getUnreadCount', () => {
    it('should return unread count', async () => {
      notificationsService.getUnreadCount.mockResolvedValue(42);

      const result = await controller.getUnreadCount(mockReq);

      expect(result).toEqual({ count: 42 });
    });
  });

  describe('markAsRead', () => {
    it('should mark notification as read', async () => {
      const notificationId = 'n-123';
      const mockNotification = { id: notificationId, read: true } as any;

      notificationsService.markAsRead.mockResolvedValue(mockNotification);

      const result = await controller.markAsRead(mockReq, notificationId);

      expect(result).toEqual(mockNotification);
      expect(notificationsService.markAsRead).toHaveBeenCalledWith(
        notificationId,
        userId,
      );
    });
  });

  describe('markAllAsRead', () => {
    it('should mark all as read and return count', async () => {
      notificationsService.markAllAsRead.mockResolvedValue({ count: 10 });

      const result = await controller.markAllAsRead(mockReq);

      expect(result).toEqual({ count: 10 });
    });
  });

  describe('dismissNotification', () => {
    it('should dismiss notification', async () => {
      const notificationId = 'n-123';
      const mockNotification = {
        id: notificationId,
        dismissed: true,
      } as any;

      notificationsService.dismissNotification.mockResolvedValue(
        mockNotification,
      );

      const result = await controller.dismissNotification(
        mockReq,
        notificationId,
      );

      expect(result).toEqual(mockNotification);
    });
  });

  describe('deleteNotification', () => {
    it('should delete notification', async () => {
      const notificationId = 'n-123';
      notificationsService.deleteNotification.mockResolvedValue(undefined);

      await controller.deleteNotification(mockReq, notificationId);

      expect(notificationsService.deleteNotification).toHaveBeenCalledWith(
        notificationId,
        userId,
      );
    });
  });

  describe('getSettings', () => {
    it('should return user notification settings', async () => {
      const mockSettings = { userId, muteAll: false } as any;
      notificationsService.getUserSettings.mockResolvedValue(mockSettings);

      const result = await controller.getSettings(mockReq);

      expect(result).toEqual(mockSettings);
    });
  });

  describe('updateSettings', () => {
    it('should update and return settings', async () => {
      const dto = { muteAll: true };
      const mockSettings = { userId, muteAll: true } as any;
      notificationsService.updateUserSettings.mockResolvedValue(mockSettings);

      const result = await controller.updateSettings(mockReq, dto as any);

      expect(result).toEqual(mockSettings);
      expect(notificationsService.updateUserSettings).toHaveBeenCalledWith(
        userId,
        dto,
      );
    });
  });

  describe('getChannelOverride', () => {
    const channelId = 'ch-123';
    const mockRes = (): Response =>
      ({ json: jest.fn() }) as unknown as Response;

    it('should return channel override', async () => {
      const mockOverride: ChannelNotificationOverride = {
        id: 'o-1',
        userId,
        channelId,
        level: 'mentions',
        createdAt: new Date(),
        updatedAt: new Date(),
      };
      notificationsService.getChannelOverride.mockResolvedValue(mockOverride);
      const res = mockRes();

      await controller.getChannelOverride(mockReq, channelId, res);

      expect(notificationsService.getChannelOverride).toHaveBeenCalledWith(
        userId,
        channelId,
      );
      expect(res.json).toHaveBeenCalledWith(mockOverride);
    });

    it('answers JSON null when there is no override', async () => {
      notificationsService.getChannelOverride.mockResolvedValue(null);
      const res = mockRes();

      await controller.getChannelOverride(mockReq, channelId, res);

      // An empty 200 body cannot be decoded by generated clients.
      expect(res.json).toHaveBeenCalledWith(null);
    });
  });

  describe('setChannelOverride', () => {
    it('should set and return channel override', async () => {
      const channelId = 'ch-123';
      const dto = { muted: true };
      const mockOverride = { channelId, muted: true } as any;
      notificationsService.setChannelOverride.mockResolvedValue(mockOverride);

      const result = await controller.setChannelOverride(
        mockReq,
        channelId,
        dto as any,
      );

      expect(result).toEqual(mockOverride);
    });
  });

  describe('deleteChannelOverride', () => {
    it('should delete channel override', async () => {
      const channelId = 'ch-123';
      notificationsService.deleteChannelOverride.mockResolvedValue(undefined);

      await controller.deleteChannelOverride(mockReq, channelId);

      expect(notificationsService.deleteChannelOverride).toHaveBeenCalledWith(
        userId,
        channelId,
      );
    });
  });
});
