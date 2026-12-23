import { TestBed } from '@suites/unit';
import { NotificationsGateway } from './notifications.gateway';
import { WebsocketService } from '@/websocket/websocket.service';
import { UserNotificationSettingsFactory } from '@/test-utils';
import { ServerEvents } from '@semaphore-chat/shared';
import type { Mocked } from '@suites/doubles.jest';

describe('NotificationsGateway', () => {
  let gateway: NotificationsGateway;
  let websocketService: Mocked<WebsocketService>;

  beforeEach(async () => {
    const { unit, unitRef } =
      await TestBed.solitary(NotificationsGateway).compile();

    gateway = unit;
    websocketService = unitRef.get(WebsocketService);
  });

  afterEach(() => {
    jest.clearAllMocks();
  });

  it('should be defined', () => {
    expect(gateway).toBeDefined();
  });

  describe('emitNotificationToUser', () => {
    it('should emit to the correct user room', () => {
      const userId = 'user-123';
      const notification = {
        id: 'n-1',
        type: 'MENTION',
        messageId: 'msg-1',
        channelId: 'ch-1',
        directMessageGroupId: null,
        parentMessageId: null,
        authorId: 'author-1',
        author: {
          id: 'author-1',
          username: 'sender',
          displayName: 'Sender',
          avatarUrl: null,
        },
        message: {
          id: 'msg-1',
          spans: [{ type: 'PLAINTEXT', text: 'Hello' }],
          channelId: 'ch-1',
          directMessageGroupId: null,
        },
        channel: {
          id: 'ch-1',
          name: 'general',
          communityId: 'community-1',
        },
        createdAt: new Date(),
        read: false,
      } as any;

      gateway.emitNotificationToUser(userId, notification);

      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        'user:user-123',
        ServerEvents.NEW_NOTIFICATION,
        expect.objectContaining({
          notificationId: 'n-1',
          type: 'MENTION',
          communityId: 'community-1',
          channelName: 'general',
          parentMessageId: null,
        }),
      );
    });

    it('carries the thread parent of a reply notification (#649)', () => {
      const notification = {
        id: 'n-3',
        type: 'THREAD_REPLY',
        messageId: 'msg-3',
        channelId: 'ch-1',
        directMessageGroupId: null,
        parentMessageId: 'parent-1',
        authorId: 'author-1',
        author: null,
        message: null,
        channel: { id: 'ch-1', name: 'general', communityId: 'community-1' },
        createdAt: new Date(),
        read: false,
      } as any;

      gateway.emitNotificationToUser('user-123', notification);

      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        'user:user-123',
        ServerEvents.NEW_NOTIFICATION,
        expect.objectContaining({ parentMessageId: 'parent-1' }),
      );
    });

    it('should handle null channel gracefully', () => {
      const userId = 'user-123';
      const notification = {
        id: 'n-2',
        type: 'DIRECT_MESSAGE',
        messageId: 'msg-2',
        channelId: null,
        directMessageGroupId: 'dm-1',
        parentMessageId: null,
        authorId: 'author-1',
        author: null,
        message: null,
        channel: null,
        createdAt: new Date(),
        read: false,
      } as any;

      gateway.emitNotificationToUser(userId, notification);

      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        'user:user-123',
        ServerEvents.NEW_NOTIFICATION,
        expect.objectContaining({
          communityId: null,
          channelName: null,
        }),
      );
    });
  });

  describe('emitNotificationRead', () => {
    it('should emit read event to user room', () => {
      const userId = 'user-123';
      const notificationId = 'n-1';

      gateway.emitNotificationRead(userId, notificationId);

      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        'user:user-123',
        ServerEvents.NOTIFICATION_READ,
        { notificationId: 'n-1' },
      );
    });
  });

  describe('emitNotificationsRead', () => {
    it("sends the scope to the user's own room only", () => {
      gateway.emitNotificationsRead('user-123', { scope: 'all' });

      expect(websocketService.sendToRoom).toHaveBeenCalledTimes(1);
      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        'user:user-123',
        ServerEvents.NOTIFICATIONS_READ,
        { scope: 'all' },
      );
    });

    it('narrows the scope to the channel or DM that was read', () => {
      gateway.emitNotificationsRead('user-123', {
        scope: 'channel',
        channelId: 'ch-1',
      });

      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        'user:user-123',
        ServerEvents.NOTIFICATIONS_READ,
        { scope: 'channel', channelId: 'ch-1' },
      );
    });
  });

  describe('emitChannelLevelUpdated', () => {
    it("sends the channel and its level to the user's own room only", () => {
      gateway.emitChannelLevelUpdated('user-123', 'ch-1', null);

      expect(websocketService.sendToRoom).toHaveBeenCalledTimes(1);
      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        'user:user-123',
        ServerEvents.CHANNEL_NOTIFICATION_LEVEL_UPDATED,
        { channelId: 'ch-1', level: null },
      );
    });
  });

  describe('emitSettingsUpdated', () => {
    it("sends the settings to the user's own room, dates as strings", () => {
      const settings = UserNotificationSettingsFactory.build({
        userId: 'user-123',
        createdAt: new Date('2026-01-01T00:00:00.000Z'),
        updatedAt: new Date('2026-01-02T00:00:00.000Z'),
      });

      gateway.emitSettingsUpdated('user-123', settings);

      expect(websocketService.sendToRoom).toHaveBeenCalledTimes(1);
      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        'user:user-123',
        ServerEvents.NOTIFICATION_SETTINGS_UPDATED,
        {
          ...settings,
          createdAt: '2026-01-01T00:00:00.000Z',
          updatedAt: '2026-01-02T00:00:00.000Z',
        },
      );
    });
  });

  describe('emitNotificationDismissed', () => {
    it("sends the dismissed notification to the user's own room", () => {
      gateway.emitNotificationDismissed('user-123', 'n-1');

      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        'user:user-123',
        ServerEvents.NOTIFICATION_DISMISSED,
        { notificationId: 'n-1' },
      );
    });
  });

  describe('lifecycle', () => {
    it('afterInit should not throw', () => {
      expect(() => gateway.afterInit({} as any)).not.toThrow();
    });

    it('handleConnection should not throw', () => {
      expect(() =>
        gateway.handleConnection({ id: 'test-socket' } as any),
      ).not.toThrow();
    });

    it('handleDisconnect should not throw', () => {
      expect(() =>
        gateway.handleDisconnect({ id: 'test-socket' } as any),
      ).not.toThrow();
    });
  });
});
