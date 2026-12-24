import { PermissionsService } from '@/roles/permissions.service';
import { NOTIFICATION_MESSAGE_NOT_REMOVED } from '@/common/utils/removed-message.utils';
import { TestBed } from '@suites/unit';
import type { Mocked } from '@suites/doubles.jest';
import { ConfigService } from '@nestjs/config';
import { NotificationsService, pushUrgency } from './notifications.service';

import { DatabaseService } from '@/database/database.service';
import { PushNotificationsService } from '@/push-notifications/push-notifications.service';
import { PresenceService } from '@/presence/presence.service';
import { NotificationsGateway } from './notifications.gateway';
import { NotificationReadPushService } from './notification-read-push.service';
import { ChannelAccessService } from '@/roles/channel-access.service';
import { NotificationType, SpanType } from '@prisma/client';
import {
  createMockDatabase,
  NotificationFactory,
  UserNotificationSettingsFactory,
  ChannelNotificationOverrideFactory,
  MessageFactory,
} from '@/test-utils';

function createReadPushRedis() {
  const sets = new Map<string, Set<string>>();
  const ttls = new Map<string, number>();
  const ops = {
    sadd(key: string, ...members: string[]) {
      const set = sets.get(key) ?? new Set<string>();
      const before = set.size;
      members.forEach((member) => set.add(member));
      sets.set(key, set);
      return set.size - before;
    },
    srem(key: string, member: string) {
      return sets.get(key)?.delete(member) ? 1 : 0;
    },
    smembers(key: string) {
      return [...(sets.get(key) ?? [])];
    },
    del(...keys: string[]) {
      let removed = 0;
      for (const key of keys) {
        if (sets.delete(key)) removed++;
      }
      return removed;
    },
    expire(key: string, seconds: number) {
      ttls.set(key, seconds);
      return 1;
    },
  };
  return {
    sets,
    ttls,
    ...ops,
    multi() {
      const queued: Array<() => unknown> = [];
      const chain: Record<string, unknown> = {};
      for (const name of [
        'sadd',
        'srem',
        'smembers',
        'del',
        'expire',
      ] as const) {
        chain[name] = (...args: unknown[]) => {
          queued.push(() =>
            (ops[name] as (...a: unknown[]) => unknown).apply(ops, args),
          );
          return chain;
        };
      }
      chain.exec = () => Promise.resolve(queued.map((op) => [null, op()]));
      return chain;
    },
  };
}

describe('NotificationsService', () => {
  let service: NotificationsService;
  let mockDatabase: ReturnType<typeof createMockDatabase>;

  let pushNotificationsService: Mocked<PushNotificationsService>;
  let notificationReadPushService: Mocked<NotificationReadPushService>;
  let presenceService: Mocked<PresenceService>;
  let configService: Mocked<ConfigService>;
  let notificationsGateway: Mocked<NotificationsGateway>;
  let channelAccessService: Mocked<ChannelAccessService>;
  let permissionsService: Mocked<PermissionsService>;

  beforeEach(async () => {
    mockDatabase = createMockDatabase();
    mockDatabase.userBlock.findMany.mockResolvedValue([]);
    // Nobody has read the message yet
    mockDatabase.readReceipt.findMany.mockResolvedValue([]);

    const { unit, unitRef } = await TestBed.solitary(NotificationsService)
      .mock(DatabaseService)
      .final(mockDatabase)
      .compile();

    service = unit;

    pushNotificationsService = unitRef.get(PushNotificationsService);
    notificationReadPushService = unitRef.get(NotificationReadPushService);
    presenceService = unitRef.get(PresenceService);
    configService = unitRef.get(ConfigService);
    notificationsGateway = unitRef.get(NotificationsGateway);
    channelAccessService = unitRef.get(ChannelAccessService);
    permissionsService = unitRef.get(PermissionsService);

    // Default mock behaviors
    pushNotificationsService.isEnabled.mockReturnValue(false);
    presenceService.isActive.mockResolvedValue(false);
    pushNotificationsService.sendToUser.mockResolvedValue({
      sent: 0,
      failed: 0,
    });
    notificationReadPushService.pushed.mockResolvedValue(undefined);
    notificationReadPushService.conversationRead.mockResolvedValue(undefined);
    notificationReadPushService.readAll.mockResolvedValue(undefined);
    // Default: no CHANNEL_MESSAGE_MEMBER_THRESHOLD override configured —
    // individual tests override this via configService.get.mockImplementation.
    (configService.get as jest.Mock).mockReturnValue(undefined);
    // Default: everyone these tests mention can see the channel; tests about
    // visibility override it. Channels are public by default (cheap path).
    channelAccessService.viewerUserIds.mockResolvedValue([
      'author-1',
      'user-1',
      'user-2',
      'user-3',
      'target-user',
      'user-mention',
      'recipient-1',
      'subscriber-1',
      'subscriber-2',
    ]);
    channelAccessService.isVisibleToWholeCommunity.mockResolvedValue(false);
    // List access: member of community c1 who can view ch1, and in DM group dm1
    mockDatabase.membership.findMany.mockResolvedValue([
      { communityId: 'c1' },
    ] as never);
    mockDatabase.directMessageGroupMember.findMany.mockResolvedValue([
      { groupId: 'dm1' },
    ] as never);
    channelAccessService.visibleChannelIds.mockResolvedValue(['ch1']);
    // filterViewers: the candidates that are in the viewer list above
    channelAccessService.filterViewers.mockImplementation(
      async (channelId: string, ids: string[]) => {
        const viewers = await channelAccessService.viewerUserIds(channelId);
        return ids.filter((id) => viewers.includes(id));
      },
    );
    mockDatabase.notification.findMany.mockResolvedValue([]);
    // No one opted into "all": the CHANNEL_MESSAGE pass creates nothing
    mockDatabase.userNotificationSettings.findMany.mockResolvedValue([]);
    mockDatabase.channelNotificationOverride.findMany.mockResolvedValue([]);
  });

  afterEach(() => {
    jest.clearAllMocks();
  });

  describe('processMessageForNotifications', () => {
    it('should create notifications for mentioned users', async () => {
      const userId1 = 'user-1';
      const userId2 = 'user-2';
      const authorId = 'author-1';
      const channelId = 'channel-1';

      const message = MessageFactory.build({
        id: 'msg-1',
        channelId,
        authorId,
        spans: [
          {
            type: SpanType.USER_MENTION,
            userId: userId1,
            text: null,
            specialKind: null,
            communityId: null,
            aliasId: null,
          },
          {
            type: SpanType.USER_MENTION,
            userId: userId2,
            text: null,
            specialKind: null,
            communityId: null,
            aliasId: null,
          },
        ],
      } as any);

      const settings = UserNotificationSettingsFactory.build();
      mockDatabase.userNotificationSettings.upsert.mockResolvedValue(settings);
      mockDatabase.channelNotificationOverride.findUnique.mockResolvedValue(
        null,
      );
      mockDatabase.notification.create.mockImplementation((args) =>
        Promise.resolve({
          ...NotificationFactory.build(args.data),
          author: {
            id: authorId,
            username: 'test',
            displayName: null,
            avatarUrl: null,
          },
          message: {
            id: 'msg-1',
            spans: [],
            channelId,
            directMessageGroupId: null,
          },
        }),
      );

      await service.processMessageForNotifications(message as any);

      // Should create 2 notifications (one for each mentioned user)
      expect(mockDatabase.notification.create).toHaveBeenCalledTimes(2);
      expect(mockDatabase.notification.create).toHaveBeenCalledWith(
        expect.objectContaining({
          data: expect.objectContaining({
            userId: userId1,
            type: NotificationType.USER_MENTION,
            messageId: message.id,
            channelId,
            authorId,
          }),
          include: expect.any(Object),
        }),
      );
      expect(mockDatabase.notification.create).toHaveBeenCalledWith(
        expect.objectContaining({
          data: expect.objectContaining({
            userId: userId2,
          }),
          include: expect.any(Object),
        }),
      );
    });

    it('a mention inside a thread reply carries its parent message id', async () => {
      const message = {
        ...MessageFactory.build({
          id: 'reply-1',
          channelId: 'channel-1',
          authorId: 'author-1',
          parentMessageId: 'parent-1',
        }),
        spans: [
          {
            type: SpanType.USER_MENTION,
            userId: 'user-mention',
            specialKind: null,
            aliasId: null,
          },
        ],
      };

      mockDatabase.userNotificationSettings.upsert.mockResolvedValue(
        UserNotificationSettingsFactory.build(),
      );
      mockDatabase.channelNotificationOverride.findUnique.mockResolvedValue(
        null,
      );
      mockDatabase.notification.create.mockResolvedValue(
        NotificationFactory.build({
          type: NotificationType.USER_MENTION,
          messageId: 'reply-1',
          parentMessageId: 'parent-1',
        }),
      );

      mockDatabase.threadSubscriber.findMany.mockResolvedValue([]);

      await service.processMessageForNotifications(message);

      expect(mockDatabase.notification.create).toHaveBeenCalledWith(
        expect.objectContaining({
          data: expect.objectContaining({
            type: NotificationType.USER_MENTION,
            messageId: 'reply-1',
            channelId: 'channel-1',
            parentMessageId: 'parent-1',
          }),
        }),
      );
    });

    it('should not create notification for message author', async () => {
      const authorId = 'author-1';
      const message = MessageFactory.build({
        authorId,
        spans: [
          {
            type: SpanType.USER_MENTION,
            userId: authorId, // Author mentioning themselves
            text: null,
            specialKind: null,
            communityId: null,
            aliasId: null,
          },
        ],
      } as any);

      await service.processMessageForNotifications(message as any);

      expect(mockDatabase.notification.create).not.toHaveBeenCalled();
    });

    it('notifies every viewer of the channel for @channel (ChannelAccessService)', async () => {
      const channelId = 'channel-1';
      const message = MessageFactory.build({
        channelId,
        authorId: 'author-1',
        spans: [
          {
            type: SpanType.SPECIAL_MENTION,
            specialKind: 'channel',
            userId: null,
            text: null,
            communityId: null,
            aliasId: null,
          },
        ],
      } as any);

      channelAccessService.viewerUserIds.mockResolvedValue([
        'user-1',
        'user-2',
        'user-3',
      ]);
      const settings = UserNotificationSettingsFactory.build();
      mockDatabase.userNotificationSettings.upsert.mockResolvedValue(settings);
      mockDatabase.channelNotificationOverride.findUnique.mockResolvedValue(
        null,
      );
      mockDatabase.notification.create.mockImplementation((args) =>
        Promise.resolve(NotificationFactory.build(args.data)),
      );

      await service.processMessageForNotifications(message as any);

      expect(channelAccessService.viewerUserIds).toHaveBeenCalledWith(
        channelId,
      );
      expect(mockDatabase.notification.create).toHaveBeenCalledTimes(3);
      // No hand-rolled visibility queries
      expect(mockDatabase.channelMembership.findMany).not.toHaveBeenCalled();
    });

    it('excludes the author from @channel', async () => {
      const channelId = 'channel-1';
      const message = MessageFactory.build({
        channelId,
        authorId: 'author-1',
        spans: [
          {
            type: SpanType.SPECIAL_MENTION,
            specialKind: 'channel',
            userId: null,
            text: null,
            communityId: null,
            aliasId: null,
          },
        ],
      } as any);

      channelAccessService.viewerUserIds.mockResolvedValue([
        'author-1',
        'user-1',
        'user-2',
        'user-3',
      ]);
      const settings = UserNotificationSettingsFactory.build();
      mockDatabase.userNotificationSettings.upsert.mockResolvedValue(settings);
      mockDatabase.channelNotificationOverride.findUnique.mockResolvedValue(
        null,
      );
      mockDatabase.notification.create.mockImplementation((args) =>
        Promise.resolve(NotificationFactory.build(args.data)),
      );

      await service.processMessageForNotifications(message as any);

      expect(mockDatabase.notification.create).toHaveBeenCalledTimes(3);
    });

    it('notifies only online viewers for @here', async () => {
      const channelId = 'channel-1';
      const message = MessageFactory.build({
        channelId,
        authorId: 'author-1',
        spans: [
          {
            type: SpanType.SPECIAL_MENTION,
            specialKind: 'here',
            userId: null,
            text: null,
            communityId: null,
            aliasId: null,
          },
        ],
      } as any);

      channelAccessService.viewerUserIds.mockResolvedValue([
        'user-1',
        'user-2',
      ]);
      presenceService.areOnline.mockResolvedValue({
        'user-1': true,
        'user-2': false,
      });
      // CHANNEL_MESSAGE fan-out for the other viewer: nobody opted in
      mockDatabase.notification.findMany.mockResolvedValue([]);
      mockDatabase.userNotificationSettings.findMany.mockResolvedValue([]);
      mockDatabase.channelNotificationOverride.findMany.mockResolvedValue([]);
      const settings = UserNotificationSettingsFactory.build();
      mockDatabase.userNotificationSettings.upsert.mockResolvedValue(settings);
      mockDatabase.channelNotificationOverride.findUnique.mockResolvedValue(
        null,
      );
      mockDatabase.notification.create.mockImplementation((args) =>
        Promise.resolve(NotificationFactory.build(args.data)),
      );

      await service.processMessageForNotifications(message as any);

      expect(mockDatabase.notification.create).toHaveBeenCalledTimes(1);
      expect(mockDatabase.notification.create).toHaveBeenCalledWith(
        expect.objectContaining({
          data: expect.objectContaining({
            userId: 'user-1',
            type: NotificationType.SPECIAL_MENTION,
          }),
        }),
      );
      expect(presenceService.areOnline).toHaveBeenCalledWith([
        'user-1',
        'user-2',
      ]);
    });

    it('notifies nobody for @here when nobody is online', async () => {
      const channelId = 'channel-1';
      const message = MessageFactory.build({
        channelId,
        authorId: 'author-1',
        spans: [
          {
            type: SpanType.SPECIAL_MENTION,
            specialKind: 'here',
            userId: null,
            text: null,
            communityId: null,
            aliasId: null,
          },
        ],
      } as any);

      channelAccessService.viewerUserIds.mockResolvedValue([
        'user-1',
        'user-2',
      ]);
      presenceService.areOnline.mockResolvedValue({
        'user-1': false,
        'user-2': false,
      });

      await service.processMessageForNotifications(message as any);

      expect(mockDatabase.notification.create).not.toHaveBeenCalled();
    });

    it('leaves out the author for @here', async () => {
      const channelId = 'channel-1';
      const message = MessageFactory.build({
        channelId,
        authorId: 'author-1',
        spans: [
          {
            type: SpanType.SPECIAL_MENTION,
            specialKind: 'here',
            userId: null,
            text: null,
            communityId: null,
            aliasId: null,
          },
        ],
      } as any);

      channelAccessService.viewerUserIds.mockResolvedValue([
        'author-1',
        'user-1',
      ]);
      presenceService.areOnline.mockResolvedValue({
        'author-1': true,
        'user-1': true,
      });
      mockDatabase.userNotificationSettings.upsert.mockResolvedValue(
        UserNotificationSettingsFactory.build(),
      );
      mockDatabase.channelNotificationOverride.findUnique.mockResolvedValue(
        null,
      );
      mockDatabase.notification.create.mockImplementation((args) =>
        Promise.resolve(NotificationFactory.build(args.data)),
      );

      await service.processMessageForNotifications(message as any);

      expect(mockDatabase.notification.create).toHaveBeenCalledTimes(1);
      expect(mockDatabase.notification.create).toHaveBeenCalledWith(
        expect.objectContaining({
          data: expect.objectContaining({
            userId: 'user-1',
            type: NotificationType.SPECIAL_MENTION,
          }),
        }),
      );
      expect(mockDatabase.notification.create).not.toHaveBeenCalledWith(
        expect.objectContaining({
          data: expect.objectContaining({ userId: 'author-1' }),
        }),
      );
    });

    it('creates SPECIAL_MENTION notifications for @channel and leaves out the author', async () => {
      const channelId = 'channel-1';
      const message = MessageFactory.build({
        channelId,
        authorId: 'author-1',
        spans: [
          {
            type: SpanType.SPECIAL_MENTION,
            specialKind: 'channel',
            userId: null,
            text: null,
            communityId: null,
            aliasId: null,
          },
        ],
      } as any);

      channelAccessService.viewerUserIds.mockResolvedValue([
        'author-1',
        'user-1',
        'user-2',
      ]);
      mockDatabase.userNotificationSettings.upsert.mockResolvedValue(
        UserNotificationSettingsFactory.build(),
      );
      mockDatabase.channelNotificationOverride.findUnique.mockResolvedValue(
        null,
      );
      mockDatabase.notification.create.mockImplementation((args) =>
        Promise.resolve(NotificationFactory.build(args.data)),
      );

      await service.processMessageForNotifications(message as any);

      expect(mockDatabase.notification.create).toHaveBeenCalledTimes(2);
      expect(mockDatabase.notification.create).not.toHaveBeenCalledWith(
        expect.objectContaining({
          data: expect.objectContaining({ userId: 'author-1' }),
        }),
      );
      for (const userId of ['user-1', 'user-2']) {
        expect(mockDatabase.notification.create).toHaveBeenCalledWith(
          expect.objectContaining({
            data: expect.objectContaining({
              userId,
              type: NotificationType.SPECIAL_MENTION,
            }),
          }),
        );
      }
    });

    it('gives a personally mentioned @channel user one USER_MENTION notification', async () => {
      const channelId = 'channel-1';
      const message = MessageFactory.build({
        channelId,
        authorId: 'author-1',
        spans: [
          {
            type: SpanType.SPECIAL_MENTION,
            specialKind: 'channel',
            userId: null,
            text: null,
            communityId: null,
            aliasId: null,
          },
          {
            type: SpanType.USER_MENTION,
            userId: 'user-1',
            text: null,
            specialKind: null,
            communityId: null,
            aliasId: null,
          },
        ],
      } as any);

      channelAccessService.viewerUserIds.mockResolvedValue([
        'user-1',
        'user-2',
      ]);
      mockDatabase.userNotificationSettings.upsert.mockResolvedValue(
        UserNotificationSettingsFactory.build(),
      );
      mockDatabase.channelNotificationOverride.findUnique.mockResolvedValue(
        null,
      );
      mockDatabase.notification.create.mockImplementation((args) =>
        Promise.resolve(NotificationFactory.build(args.data)),
      );

      await service.processMessageForNotifications(message as any);

      expect(mockDatabase.notification.create).toHaveBeenCalledTimes(2);
      expect(
        mockDatabase.notification.create.mock.calls.filter(
          ([args]) => args.data.userId === 'user-1',
        ),
      ).toHaveLength(1);
      expect(mockDatabase.notification.create).toHaveBeenCalledWith(
        expect.objectContaining({
          data: expect.objectContaining({
            userId: 'user-1',
            type: NotificationType.USER_MENTION,
          }),
        }),
      );
      expect(mockDatabase.notification.create).toHaveBeenCalledWith(
        expect.objectContaining({
          data: expect.objectContaining({
            userId: 'user-2',
            type: NotificationType.SPECIAL_MENTION,
          }),
        }),
      );
    });

    it('gives an alias-mentioned @channel user one USER_MENTION notification', async () => {
      const channelId = 'channel-1';
      const message = MessageFactory.build({
        channelId,
        authorId: 'author-1',
        spans: [
          {
            type: SpanType.SPECIAL_MENTION,
            specialKind: 'channel',
            userId: null,
            text: null,
            communityId: null,
            aliasId: null,
          },
          {
            type: SpanType.ALIAS_MENTION,
            aliasId: 'alias-1',
            userId: null,
            text: null,
            specialKind: null,
            communityId: null,
          },
        ],
      } as any);

      channelAccessService.viewerUserIds.mockResolvedValue([
        'user-1',
        'user-2',
      ]);
      mockDatabase.aliasGroupMember.findMany.mockResolvedValue([
        { userId: 'user-1' },
      ]);
      mockDatabase.userNotificationSettings.upsert.mockResolvedValue(
        UserNotificationSettingsFactory.build(),
      );
      mockDatabase.channelNotificationOverride.findUnique.mockResolvedValue(
        null,
      );
      mockDatabase.notification.create.mockImplementation((args) =>
        Promise.resolve(NotificationFactory.build(args.data)),
      );

      await service.processMessageForNotifications(message as any);

      expect(mockDatabase.notification.create).toHaveBeenCalledTimes(2);
      expect(mockDatabase.notification.create).toHaveBeenCalledWith(
        expect.objectContaining({
          data: expect.objectContaining({
            userId: 'user-1',
            type: NotificationType.USER_MENTION,
          }),
        }),
      );
      expect(mockDatabase.notification.create).toHaveBeenCalledWith(
        expect.objectContaining({
          data: expect.objectContaining({
            userId: 'user-2',
            type: NotificationType.SPECIAL_MENTION,
          }),
        }),
      );
    });

    it('does not notify a mentioned user who cannot see the channel', async () => {
      const channelId = 'channel-1';
      const message = MessageFactory.build({
        channelId,
        authorId: 'author-1',
        spans: [
          {
            type: SpanType.USER_MENTION,
            specialKind: null,
            userId: 'outsider',
            text: null,
            communityId: null,
            aliasId: null,
          },
          {
            type: SpanType.USER_MENTION,
            specialKind: null,
            userId: 'viewer',
            text: null,
            communityId: null,
            aliasId: null,
          },
        ],
      } as any);

      channelAccessService.viewerUserIds.mockResolvedValue(['viewer']);
      const settings = UserNotificationSettingsFactory.build();
      mockDatabase.userNotificationSettings.upsert.mockResolvedValue(settings);
      mockDatabase.channelNotificationOverride.findUnique.mockResolvedValue(
        null,
      );
      mockDatabase.notification.create.mockImplementation((args) =>
        Promise.resolve(NotificationFactory.build(args.data)),
      );

      await service.processMessageForNotifications(message as any);

      expect(mockDatabase.notification.create).toHaveBeenCalledTimes(1);
      expect(mockDatabase.notification.create).toHaveBeenCalledWith(
        expect.objectContaining({
          data: expect.objectContaining({ userId: 'viewer' }),
        }),
      );
    });

    it('should notify all DM members when message has @mention (mention + regular DM)', async () => {
      const dmGroupId = 'dm-group-1';
      const authorId = 'author-1';
      const mentionedUserId = 'user-1';
      const message = MessageFactory.buildDirectMessage({
        directMessageGroupId: dmGroupId,
        authorId,
        spans: [
          {
            type: SpanType.USER_MENTION,
            userId: mentionedUserId,
            text: null,
            specialKind: null,
            communityId: null,
            aliasId: null,
          },
        ],
      } as any);

      // 4-person DM group
      const members = [
        { userId: authorId },
        { userId: mentionedUserId },
        { userId: 'user-2' },
        { userId: 'user-3' },
      ];

      // The query for a subset of the members is answered as Postgres would
      mockDatabase.directMessageGroupMember.findMany.mockImplementation(
        (args: { where: { userId?: { in: string[] } } }) =>
          Promise.resolve(
            members.filter(
              (m) =>
                !args.where.userId || args.where.userId.in.includes(m.userId),
            ),
          ),
      );
      const settings = UserNotificationSettingsFactory.build();
      mockDatabase.userNotificationSettings.upsert.mockResolvedValue(settings);
      mockDatabase.notification.create.mockImplementation((args) =>
        Promise.resolve(NotificationFactory.build(args.data)),
      );

      await service.processMessageForNotifications(message as any);

      // Should create 3 notifications total:
      // 1 DIRECT_MESSAGE (mention) for user-1, 2 DIRECT_MESSAGE for user-2 and user-3
      expect(mockDatabase.notification.create).toHaveBeenCalledTimes(3);
      // user-1 gets a DIRECT_MESSAGE via mention path
      expect(mockDatabase.notification.create).toHaveBeenCalledWith(
        expect.objectContaining({
          data: expect.objectContaining({
            userId: mentionedUserId,
            type: NotificationType.DIRECT_MESSAGE,
          }),
          include: expect.any(Object),
        }),
      );
      // user-2 and user-3 get DIRECT_MESSAGE via DM path
      expect(mockDatabase.notification.create).toHaveBeenCalledWith(
        expect.objectContaining({
          data: expect.objectContaining({
            userId: 'user-2',
            type: NotificationType.DIRECT_MESSAGE,
          }),
          include: expect.any(Object),
        }),
      );
      expect(mockDatabase.notification.create).toHaveBeenCalledWith(
        expect.objectContaining({
          data: expect.objectContaining({
            userId: 'user-3',
            type: NotificationType.DIRECT_MESSAGE,
          }),
          include: expect.any(Object),
        }),
      );
    });

    it('should handle DM notifications', async () => {
      const dmGroupId = 'dm-group-1';
      const message = MessageFactory.buildDirectMessage({
        directMessageGroupId: dmGroupId,
        authorId: 'author-1',
        spans: [],
      } as any);

      const members = [{ userId: 'user-1' }, { userId: 'user-2' }];

      mockDatabase.directMessageGroupMember.findMany.mockResolvedValue(members);
      const settings = UserNotificationSettingsFactory.build();
      mockDatabase.userNotificationSettings.upsert.mockResolvedValue(settings);
      mockDatabase.notification.create.mockImplementation((args) =>
        Promise.resolve(NotificationFactory.build(args.data)),
      );

      await service.processMessageForNotifications(message as any);

      expect(mockDatabase.notification.create).toHaveBeenCalledTimes(2);
    });

    // ==========================================================================
    // Batched CHANNEL_MESSAGE fan-out (issue B1 N+1 fix).
    //
    // createChannelMessageNotifications() replaced the per-recipient
    // shouldNotify()/createNotification() loop with:
    //   1 settings findMany + 1 override findMany + 1 createMany + 1
    //   follow-up findMany, regardless of recipient count. Each shouldNotify
    //   rule that's reachable from this call site (channelId set,
    //   directMessageGroupId null, type always CHANNEL_MESSAGE) gets its own
    //   test below, mirroring the rules exercised via shouldNotify() in the
    //   describe('shouldNotify') block for the mention/DM/thread call sites.
    // ==========================================================================
    describe('createChannelMessageNotifications (batched)', () => {
      const channelId = 'channel-1';
      const communityId = 'community-1';
      const authorId = 'author-1';

      function buildMessage() {
        return MessageFactory.build({
          id: 'msg-1',
          channelId,
          authorId,
          spans: [],
        } as any);
      }

      /** A channel with `viewerCount` viewers (for the threshold guard). */
      function mockPublicChannel(viewerCount?: number) {
        if (viewerCount !== undefined) {
          channelAccessService.viewerUserIds.mockResolvedValue(
            Array.from({ length: viewerCount }, (_, i) => `viewer-${i}`),
          );
        }
      }

      beforeEach(() => {
        mockDatabase.notification.createMany.mockResolvedValue({ count: 0 });
        mockDatabase.notification.findMany.mockResolvedValue([]);
        // The channel's viewers (ChannelAccessService) are the members each
        // test lists via membership.findMany.
        channelAccessService.viewerUserIds.mockImplementation(async () => {
          const members = (await mockDatabase.membership.findMany()) as
            { userId: string }[] | undefined;
          return (members ?? []).map((m) => m.userId);
        });
      });

      it('creates CHANNEL_MESSAGE notifications for members whose resolved level is "all" (rule: all-level pass)', async () => {
        mockPublicChannel();
        mockDatabase.membership.findMany.mockResolvedValue([
          { userId: 'user-1' },
          { userId: 'user-2' },
        ]);
        mockDatabase.userNotificationSettings.findMany.mockResolvedValue([
          { userId: 'user-1', defaultChannelLevel: 'all' },
          { userId: 'user-2', defaultChannelLevel: 'all' },
        ]);
        mockDatabase.channelNotificationOverride.findMany.mockResolvedValue([]);
        mockDatabase.notification.createMany.mockResolvedValue({ count: 2 });
        mockDatabase.notification.findMany
          // 1st call: retry-idempotency existing-check — nobody created yet.
          .mockResolvedValueOnce([])
          // 2nd call: post-create read for WS/push emission.
          .mockResolvedValueOnce(
            NotificationFactory.buildMany(2, {
              type: NotificationType.CHANNEL_MESSAGE,
              channelId,
              authorId,
            }).map((n, i) => ({
              ...n,
              userId: `user-${i + 1}`,
              author: {
                id: authorId,
                username: 'a',
                displayName: null,
                avatarUrl: null,
              },
              message: {
                id: 'msg-1',
                spans: [],
                channelId,
                directMessageGroupId: null,
              },
              channel: { id: channelId, name: 'general', communityId },
            })),
          );

        await service.processMessageForNotifications(buildMessage() as any);

        expect(mockDatabase.notification.createMany).toHaveBeenCalledTimes(1);
        expect(mockDatabase.notification.createMany).toHaveBeenCalledWith({
          data: [
            expect.objectContaining({
              userId: 'user-1',
              type: NotificationType.CHANNEL_MESSAGE,
              messageId: 'msg-1',
              channelId,
              authorId,
            }),
            expect.objectContaining({
              userId: 'user-2',
              type: NotificationType.CHANNEL_MESSAGE,
            }),
          ],
        });
        // notification.findMany is called twice: the retry-idempotency
        // existing-check before createMany, then the post-create read that
        // drives the WS emit + push flow per created recipient.
        expect(mockDatabase.notification.findMany).toHaveBeenCalledTimes(2);
      });

      it('excludes a member whose default level is "mentions" (rule: mentions-only excludes CHANNEL_MESSAGE)', async () => {
        mockPublicChannel();
        mockDatabase.membership.findMany.mockResolvedValue([
          { userId: 'user-1' },
        ]);
        mockDatabase.userNotificationSettings.findMany.mockResolvedValue([
          { userId: 'user-1', defaultChannelLevel: 'mentions' },
        ]);
        mockDatabase.channelNotificationOverride.findMany.mockResolvedValue([]);

        await service.processMessageForNotifications(buildMessage() as any);

        expect(mockDatabase.notification.createMany).not.toHaveBeenCalled();
      });

      it('excludes a member with no settings row, defaulting to schema default "mentions" (rule: missing-settings default, no create-on-read)', async () => {
        mockPublicChannel();
        mockDatabase.membership.findMany.mockResolvedValue([
          { userId: 'user-1' },
        ]);
        // No settings row for user-1 at all.
        mockDatabase.userNotificationSettings.findMany.mockResolvedValue([]);
        mockDatabase.channelNotificationOverride.findMany.mockResolvedValue([]);

        await service.processMessageForNotifications(buildMessage() as any);

        expect(mockDatabase.notification.createMany).not.toHaveBeenCalled();
        // The batch path must never create-on-read a settings row.
        expect(
          mockDatabase.userNotificationSettings.upsert,
        ).not.toHaveBeenCalled();
        expect(
          mockDatabase.userNotificationSettings.create,
        ).not.toHaveBeenCalled();
      });

      it('includes a member via a per-channel "all" override even though their default is "mentions" (rule: override wins over default)', async () => {
        mockPublicChannel();
        mockDatabase.membership.findMany.mockResolvedValue([
          { userId: 'user-1' },
        ]);
        mockDatabase.userNotificationSettings.findMany.mockResolvedValue([
          { userId: 'user-1', defaultChannelLevel: 'mentions' },
        ]);
        mockDatabase.channelNotificationOverride.findMany.mockResolvedValue([
          { userId: 'user-1', level: 'all' },
        ]);
        mockDatabase.notification.createMany.mockResolvedValue({ count: 1 });

        await service.processMessageForNotifications(buildMessage() as any);

        expect(mockDatabase.notification.createMany).toHaveBeenCalledWith({
          data: [expect.objectContaining({ userId: 'user-1' })],
        });
      });

      it('excludes a member muted via a per-channel "none" override even though their default is "all" (rule: mute override wins over default)', async () => {
        mockPublicChannel();
        mockDatabase.membership.findMany.mockResolvedValue([
          { userId: 'user-1' },
        ]);
        mockDatabase.userNotificationSettings.findMany.mockResolvedValue([
          { userId: 'user-1', defaultChannelLevel: 'all' },
        ]);
        mockDatabase.channelNotificationOverride.findMany.mockResolvedValue([
          { userId: 'user-1', level: 'none' },
        ]);

        await service.processMessageForNotifications(buildMessage() as any);

        expect(mockDatabase.notification.createMany).not.toHaveBeenCalled();
      });

      it('excludes the author and already-mention-notified users before querying settings (rule: self-exclusion / already-notified de-dup)', async () => {
        mockPublicChannel();
        mockDatabase.membership.findMany.mockResolvedValue([
          { userId: authorId },
          { userId: 'user-1' },
        ]);

        // user-1 was already notified via the mention path.
        const message = MessageFactory.build({
          id: 'msg-1',
          channelId,
          authorId,
          spans: [
            {
              type: SpanType.USER_MENTION,
              userId: 'user-1',
              text: null,
              specialKind: null,
              communityId: null,
              aliasId: null,
            },
          ],
        } as any);
        mockDatabase.userNotificationSettings.upsert.mockResolvedValue(
          UserNotificationSettingsFactory.build(),
        );
        mockDatabase.channelNotificationOverride.findUnique.mockResolvedValue(
          null,
        );
        mockDatabase.notification.create.mockResolvedValue(
          NotificationFactory.build({ userId: 'user-1' }),
        );

        await service.processMessageForNotifications(message as any);

        // Only the mention-path create fires; the channel-message batch has
        // nobody left to query settings for (author + already-notified are
        // filtered out before the settings/override queries run).
        expect(mockDatabase.notification.create).toHaveBeenCalledTimes(1);
        expect(
          mockDatabase.userNotificationSettings.findMany,
        ).not.toHaveBeenCalled();
        expect(mockDatabase.notification.createMany).not.toHaveBeenCalled();
      });

      it('queries settings and overrides EXACTLY ONCE regardless of recipient count (the N+1 fix)', async () => {
        const N = 200;
        mockPublicChannel();
        const members = Array.from({ length: N }, (_, i) => ({
          userId: `user-${i}`,
        }));
        mockDatabase.membership.findMany.mockResolvedValue(members);
        mockDatabase.userNotificationSettings.findMany.mockResolvedValue(
          members.map((m) => ({
            userId: m.userId,
            defaultChannelLevel: 'all',
          })),
        );
        mockDatabase.channelNotificationOverride.findMany.mockResolvedValue([]);
        mockDatabase.notification.createMany.mockResolvedValue({ count: N });

        await service.processMessageForNotifications(buildMessage() as any);

        expect(
          mockDatabase.userNotificationSettings.findMany,
        ).toHaveBeenCalledTimes(1);
        expect(
          mockDatabase.channelNotificationOverride.findMany,
        ).toHaveBeenCalledTimes(1);
        expect(mockDatabase.notification.createMany).toHaveBeenCalledTimes(1);
        // No per-recipient settings queries at all — the old N+1 loop.
        expect(
          mockDatabase.userNotificationSettings.upsert,
        ).not.toHaveBeenCalled();
        expect(
          mockDatabase.channelNotificationOverride.findUnique,
        ).not.toHaveBeenCalled();
      });

      it('skips fan-out and logs a WARN for communities over the configured threshold (rule: large-community threshold guard)', async () => {
        configService.get.mockImplementation((key: string) =>
          key === 'CHANNEL_MESSAGE_MEMBER_THRESHOLD' ? '5' : undefined,
        );
        mockPublicChannel(6);
        const warnSpy = jest
          .spyOn(service['logger'], 'warn')
          .mockImplementation(() => undefined);

        await service.processMessageForNotifications(buildMessage() as any);

        expect(
          mockDatabase.userNotificationSettings.findMany,
        ).not.toHaveBeenCalled();
        expect(mockDatabase.notification.createMany).not.toHaveBeenCalled();
        expect(warnSpy).toHaveBeenCalledWith(
          expect.stringContaining('6 viewers'),
        );
      });

      it('cheap path: a public channel over the threshold is skipped on the member count, without computing viewers', async () => {
        configService.get.mockImplementation((key: string) =>
          key === 'CHANNEL_MESSAGE_MEMBER_THRESHOLD' ? '5' : undefined,
        );
        channelAccessService.isVisibleToWholeCommunity.mockResolvedValue(true);
        mockDatabase.channel.findUnique.mockResolvedValue({ communityId });
        mockDatabase.membership.count.mockResolvedValue(6);
        jest
          .spyOn(service['logger'], 'warn')
          .mockImplementation(() => undefined);

        // A plain message: no mentions, so nothing else needs viewers either
        await service.processMessageForNotifications(buildMessage() as any);

        expect(mockDatabase.membership.count).toHaveBeenCalledWith({
          where: { communityId },
        });
        expect(channelAccessService.viewerUserIds).not.toHaveBeenCalled();
        expect(mockDatabase.notification.createMany).not.toHaveBeenCalled();
      });

      it('a public channel under the threshold computes viewers once', async () => {
        channelAccessService.isVisibleToWholeCommunity.mockResolvedValue(true);
        mockDatabase.channel.findUnique.mockResolvedValue({ communityId });
        mockDatabase.membership.count.mockResolvedValue(2);
        mockDatabase.membership.findMany.mockResolvedValue([
          { userId: 'user-1' },
        ]);
        mockDatabase.userNotificationSettings.findMany.mockResolvedValue([]);
        mockDatabase.channelNotificationOverride.findMany.mockResolvedValue([]);

        await service.processMessageForNotifications(buildMessage() as any);

        expect(channelAccessService.viewerUserIds).toHaveBeenCalledTimes(1);
      });

      it('treats an explicit "0" threshold as invalid, warns, and falls back to the default 5000', async () => {
        configService.get.mockImplementation((key: string) =>
          key === 'CHANNEL_MESSAGE_MEMBER_THRESHOLD' ? '0' : undefined,
        );
        mockPublicChannel(4999);
        mockDatabase.userNotificationSettings.findMany.mockResolvedValue([]);
        mockDatabase.channelNotificationOverride.findMany.mockResolvedValue([]);
        const warnSpy = jest
          .spyOn(service['logger'], 'warn')
          .mockImplementation(() => undefined);

        await service.processMessageForNotifications(buildMessage() as any);

        // Falls back to 5000, so 4999 viewers is still under threshold.
        expect(
          mockDatabase.userNotificationSettings.findMany,
        ).toHaveBeenCalled();
        expect(warnSpy).toHaveBeenCalledWith(
          expect.stringContaining('Invalid CHANNEL_MESSAGE_MEMBER_THRESHOLD'),
        );
      });

      it('defaults the threshold to 5000 when CHANNEL_MESSAGE_MEMBER_THRESHOLD is unset', async () => {
        configService.get.mockReturnValue(undefined);
        mockPublicChannel(5001);

        await service.processMessageForNotifications(buildMessage() as any);

        expect(
          mockDatabase.userNotificationSettings.findMany,
        ).not.toHaveBeenCalled();
        expect(mockDatabase.notification.createMany).not.toHaveBeenCalled();
      });

      it('proceeds when the viewer count is at/under the default 5000 threshold', async () => {
        configService.get.mockReturnValue(undefined);
        mockPublicChannel(4999);
        mockDatabase.userNotificationSettings.findMany.mockResolvedValue([]);
        mockDatabase.channelNotificationOverride.findMany.mockResolvedValue([]);

        await service.processMessageForNotifications(buildMessage() as any);

        expect(
          mockDatabase.userNotificationSettings.findMany,
        ).toHaveBeenCalled();
      });

      it('applies the threshold to the channel viewers, not the community size', async () => {
        configService.get.mockImplementation((key: string) =>
          key === 'CHANNEL_MESSAGE_MEMBER_THRESHOLD' ? '5' : undefined,
        );
        mockPublicChannel(3);
        mockDatabase.userNotificationSettings.findMany.mockResolvedValue([]);
        mockDatabase.channelNotificationOverride.findMany.mockResolvedValue([]);

        await service.processMessageForNotifications(buildMessage() as any);

        expect(mockDatabase.membership.count).not.toHaveBeenCalled();
        expect(
          mockDatabase.userNotificationSettings.findMany,
        ).toHaveBeenCalled();
      });

      it('propagates a batch-query failure so the caller (BullMQ processor) can retry, instead of swallowing it', async () => {
        mockPublicChannel();
        mockDatabase.membership.findMany.mockResolvedValue([
          { userId: 'user-1' },
        ]);
        mockDatabase.userNotificationSettings.findMany.mockRejectedValue(
          new Error('DB error'),
        );

        await expect(
          service.processMessageForNotifications(buildMessage() as any),
        ).rejects.toThrow('DB error');
      });

      it('excludes a recipient who already has a CHANNEL_MESSAGE notification for this message from a prior attempt, and only emits WS/push for newly-created rows (rule: BullMQ retry idempotency)', async () => {
        mockPublicChannel();
        mockDatabase.membership.findMany.mockResolvedValue([
          { userId: 'user-1' },
          { userId: 'user-2' },
        ]);
        mockDatabase.userNotificationSettings.findMany.mockResolvedValue([
          { userId: 'user-1', defaultChannelLevel: 'all' },
          { userId: 'user-2', defaultChannelLevel: 'all' },
        ]);
        mockDatabase.channelNotificationOverride.findMany.mockResolvedValue([]);
        // user-1 already has a CHANNEL_MESSAGE notification for this
        // message — simulating a prior (failed) attempt at this job.
        mockDatabase.notification.findMany
          .mockResolvedValueOnce([{ userId: 'user-1' }])
          .mockResolvedValueOnce(
            NotificationFactory.buildMany(1, {
              type: NotificationType.CHANNEL_MESSAGE,
              channelId,
              authorId,
            }).map((n) => ({
              ...n,
              userId: 'user-2',
              author: {
                id: authorId,
                username: 'a',
                displayName: null,
                avatarUrl: null,
              },
              message: {
                id: 'msg-1',
                spans: [],
                channelId,
                directMessageGroupId: null,
              },
              channel: { id: channelId, name: 'general', communityId },
            })),
          );
        mockDatabase.notification.createMany.mockResolvedValue({ count: 1 });

        await service.processMessageForNotifications(buildMessage() as any);

        // Only user-2 (the recipient without a prior notification) is
        // (re-)created — user-1 is excluded from both the write and the
        // settings/override lookups that would otherwise run for them.
        expect(mockDatabase.notification.createMany).toHaveBeenCalledTimes(1);
        expect(mockDatabase.notification.createMany).toHaveBeenCalledWith({
          data: [expect.objectContaining({ userId: 'user-2' })],
        });
        expect(
          notificationsGateway.emitNotificationToUser,
        ).toHaveBeenCalledTimes(1);
        expect(
          notificationsGateway.emitNotificationToUser,
        ).toHaveBeenCalledWith(
          'user-2',
          expect.objectContaining({ userId: 'user-2' }),
        );
      });

      it('the retry check counts a notification of any type for this message, but not THREAD_REPLY', async () => {
        mockPublicChannel();
        mockDatabase.membership.findMany.mockResolvedValue([
          { userId: 'user-1' },
        ]);
        mockDatabase.userNotificationSettings.findMany.mockResolvedValue([
          { userId: 'user-1', defaultChannelLevel: 'all' },
        ]);
        mockDatabase.channelNotificationOverride.findMany.mockResolvedValue([]);
        // user-1 was notified for @here (SPECIAL_MENTION) by the first attempt
        mockDatabase.notification.findMany.mockResolvedValueOnce([
          { userId: 'user-1' },
        ]);

        await service.processMessageForNotifications(buildMessage() as any);

        expect(mockDatabase.notification.findMany).toHaveBeenCalledWith({
          where: {
            messageId: 'msg-1',
            userId: { in: ['user-1'] },
          },
          select: { userId: true },
        });
        expect(mockDatabase.notification.createMany).not.toHaveBeenCalled();
      });
    });

    describe('retry idempotency across a partial-failure retry (BullMQ job)', () => {
      it("a retry that reaches a user by another route (a @here mention, then channel level 'all') does not notify them twice", async () => {
        const message = MessageFactory.build({
          id: 'msg-1',
          channelId: 'channel-1',
          authorId: 'author-1',
          spans: [
            {
              type: SpanType.USER_MENTION,
              userId: 'user-mention',
              text: null,
              specialKind: null,
              communityId: null,
              aliasId: null,
            },
          ],
        } as any);
        jest.spyOn(service, 'shouldNotify').mockResolvedValue(true);
        channelAccessService.viewerUserIds.mockResolvedValue(['user-mention']);
        channelAccessService.filterViewers.mockResolvedValue(['user-mention']);
        // The failed attempt already made a notification of ANOTHER type
        mockDatabase.notification.findFirst.mockImplementation(((args: any) =>
          Promise.resolve(
            args.where.type === undefined
              ? { id: 'made-by-the-first-attempt' }
              : null,
          )) as any);

        await service.processMessageForNotifications(message as any);

        expect(mockDatabase.notification.findFirst).toHaveBeenCalledWith({
          where: { userId: 'user-mention', messageId: 'msg-1' },
          select: { id: true },
        });
        expect(mockDatabase.notification.create).not.toHaveBeenCalled();
      });

      it('does not duplicate a notification created before the job failed, and emits WS only for the newly-created recipient on retry', async () => {
        const authorId = 'author-1';
        const channelId = 'channel-1';
        const communityId = 'community-1';
        const message = MessageFactory.build({
          id: 'msg-1',
          channelId,
          authorId,
          spans: [
            {
              type: SpanType.USER_MENTION,
              userId: 'user-mention',
              text: null,
              specialKind: null,
              communityId: null,
              aliasId: null,
            },
          ],
        } as any);

        jest.spyOn(service, 'shouldNotify').mockResolvedValue(true);
        // Both users can see the channel
        channelAccessService.viewerUserIds.mockResolvedValue([
          'user-mention',
          'user-channel',
        ]);
        mockDatabase.notification.create.mockResolvedValue(
          NotificationFactory.build({
            userId: 'user-mention',
            type: NotificationType.USER_MENTION,
          }),
        );

        // --- Run 1: mention notification is created, then the channel
        // batch throws (simulating a failure partway through the job) ---
        mockDatabase.notification.findFirst.mockResolvedValueOnce(null); // no prior mention notification
        // channel-batch existing-check (run 1): nobody created yet.
        mockDatabase.notification.findMany.mockResolvedValueOnce([]);
        mockDatabase.userNotificationSettings.findMany.mockRejectedValueOnce(
          new Error('DB blip'),
        );

        await expect(
          service.processMessageForNotifications(message as any),
        ).rejects.toThrow('DB blip');

        expect(mockDatabase.notification.create).toHaveBeenCalledTimes(1);

        // --- Run 2 (BullMQ retry): same message re-processed ---
        // The mention notification now already exists in the DB.
        mockDatabase.notification.findFirst.mockResolvedValueOnce({
          id: 'existing-mention-notif',
        });
        mockDatabase.userNotificationSettings.findMany.mockResolvedValue([
          { userId: 'user-channel', defaultChannelLevel: 'all' },
        ]);
        mockDatabase.channelNotificationOverride.findMany.mockResolvedValue([]);
        mockDatabase.notification.findMany
          .mockResolvedValueOnce([]) // channel-batch existing-check: nobody yet
          .mockResolvedValueOnce([
            {
              ...NotificationFactory.build({
                userId: 'user-channel',
                type: NotificationType.CHANNEL_MESSAGE,
              }),
              author: {
                id: authorId,
                username: 'a',
                displayName: null,
                avatarUrl: null,
              },
              message: {
                id: 'msg-1',
                spans: [],
                channelId,
                directMessageGroupId: null,
              },
              channel: { id: channelId, name: 'general', communityId },
            },
          ]);
        mockDatabase.notification.createMany.mockResolvedValue({ count: 1 });

        await service.processMessageForNotifications(message as any);

        // The mention notification was NOT re-created on retry.
        expect(mockDatabase.notification.create).toHaveBeenCalledTimes(1);
        // The channel-message notification for the new recipient was created.
        expect(mockDatabase.notification.createMany).toHaveBeenCalledTimes(1);
        expect(mockDatabase.notification.createMany).toHaveBeenCalledWith({
          data: [expect.objectContaining({ userId: 'user-channel' })],
        });
        // WS emit only fired for: user-mention (run 1) + user-channel (run 2).
        // Never a second emit for user-mention on the retry.
        expect(
          notificationsGateway.emitNotificationToUser,
        ).toHaveBeenCalledTimes(2);
        expect(
          notificationsGateway.emitNotificationToUser,
        ).toHaveBeenCalledWith(
          'user-mention',
          expect.objectContaining({ userId: 'user-mention' }),
        );
        expect(
          notificationsGateway.emitNotificationToUser,
        ).toHaveBeenCalledWith(
          'user-channel',
          expect.objectContaining({ userId: 'user-channel' }),
        );
      });
    });
  });

  describe('shouldNotify', () => {
    const userId = 'user-1';
    const channelId = 'channel-1';

    it('should still create notification records when desktop notifications are disabled', async () => {
      const settings = UserNotificationSettingsFactory.buildMutedDesktop();
      mockDatabase.userNotificationSettings.upsert.mockResolvedValue(settings);
      mockDatabase.channelNotificationOverride.findUnique.mockResolvedValue(
        null,
      );

      const result = await service.shouldNotify(
        userId,
        channelId,
        null,
        NotificationType.USER_MENTION,
      );

      expect(result).toBe(true);
    });

    it('should still create notification records when in DND time window', async () => {
      const settings = UserNotificationSettingsFactory.buildWithDND({
        dndStartTime: '22:00',
        dndEndTime: '08:00',
      });
      mockDatabase.userNotificationSettings.upsert.mockResolvedValue(settings);
      mockDatabase.channelNotificationOverride.findUnique.mockResolvedValue(
        null,
      );

      const result = await service.shouldNotify(
        userId,
        channelId,
        null,
        NotificationType.USER_MENTION,
      );

      expect(result).toBe(true);
    });

    it('should return false when DM notifications are disabled for DMs', async () => {
      const settings = UserNotificationSettingsFactory.buildMutedDMs();
      mockDatabase.userNotificationSettings.upsert.mockResolvedValue(settings);

      const result = await service.shouldNotify(
        userId,
        null,
        'dm-group-1',
        NotificationType.DIRECT_MESSAGE,
      );

      expect(result).toBe(false);
    });

    it('should return false when channel is muted', async () => {
      const settings = UserNotificationSettingsFactory.build();
      const override = ChannelNotificationOverrideFactory.buildMuted({
        userId,
        channelId,
      });

      mockDatabase.userNotificationSettings.upsert.mockResolvedValue(settings);
      mockDatabase.channelNotificationOverride.findUnique.mockResolvedValue(
        override,
      );

      const result = await service.shouldNotify(
        userId,
        channelId,
        null,
        NotificationType.USER_MENTION,
      );

      expect(result).toBe(false);
    });

    it('should return false for channel messages when set to mentions-only', async () => {
      const settings = UserNotificationSettingsFactory.buildMentionsOnlyMode();
      mockDatabase.userNotificationSettings.upsert.mockResolvedValue(settings);
      mockDatabase.channelNotificationOverride.findUnique.mockResolvedValue(
        null,
      );

      const result = await service.shouldNotify(
        userId,
        channelId,
        null,
        NotificationType.CHANNEL_MESSAGE,
      );

      expect(result).toBe(false);
    });

    it('should return true for mentions when set to mentions-only', async () => {
      const settings = UserNotificationSettingsFactory.buildMentionsOnlyMode();
      mockDatabase.userNotificationSettings.upsert.mockResolvedValue(settings);
      mockDatabase.channelNotificationOverride.findUnique.mockResolvedValue(
        null,
      );

      const result = await service.shouldNotify(
        userId,
        channelId,
        null,
        NotificationType.USER_MENTION,
      );

      expect(result).toBe(true);
    });

    it('should return false for thread reply when channel is muted', async () => {
      const settings = UserNotificationSettingsFactory.build();
      const override = ChannelNotificationOverrideFactory.buildMuted({
        userId,
        channelId,
      });

      mockDatabase.userNotificationSettings.upsert.mockResolvedValue(settings);
      mockDatabase.channelNotificationOverride.findUnique.mockResolvedValue(
        override,
      );

      const result = await service.shouldNotify(
        userId,
        channelId,
        null,
        NotificationType.THREAD_REPLY,
      );

      expect(result).toBe(false);
    });

    it('should return true for thread reply on the mentions level', async () => {
      mockDatabase.userNotificationSettings.upsert.mockResolvedValue(
        UserNotificationSettingsFactory.build({
          defaultChannelLevel: 'mentions',
        }),
      );
      mockDatabase.channelNotificationOverride.findUnique.mockResolvedValue(
        null,
      );

      const result = await service.shouldNotify(
        userId,
        channelId,
        null,
        NotificationType.THREAD_REPLY,
      );

      expect(result).toBe(true);
    });

    it('should return false for thread reply in DM when DM notifications are disabled', async () => {
      const settings = UserNotificationSettingsFactory.buildMutedDMs();
      mockDatabase.userNotificationSettings.upsert.mockResolvedValue(settings);

      const result = await service.shouldNotify(
        userId,
        null,
        'dm-group-1',
        NotificationType.THREAD_REPLY,
      );

      expect(result).toBe(false);
    });

    it('should use upsert to get-or-create settings', async () => {
      const newSettings = UserNotificationSettingsFactory.build({ userId });
      mockDatabase.userNotificationSettings.upsert.mockResolvedValue(
        newSettings,
      );
      mockDatabase.channelNotificationOverride.findUnique.mockResolvedValue(
        null,
      );

      await service.shouldNotify(
        userId,
        channelId,
        null,
        NotificationType.USER_MENTION,
      );

      expect(mockDatabase.userNotificationSettings.upsert).toHaveBeenCalledWith(
        {
          where: { userId },
          create: { userId },
          update: {},
        },
      );
    });
  });

  describe('getUserNotifications', () => {
    it('should return paginated notifications', async () => {
      const userId = 'user-1';
      const notifications = NotificationFactory.buildMany(3, { userId });

      mockDatabase.notification.findMany.mockResolvedValue(notifications);

      const result = await service.getUserNotifications(userId, {
        limit: 50,
        offset: 0,
      });

      expect(result).toHaveLength(3);
      expect(mockDatabase.notification.findMany).toHaveBeenCalledWith({
        where: {
          userId,
          OR: [
            { channelId: null, directMessageGroupId: null, messageId: null },
            { channelId: { in: ['ch1'] } },
            { directMessageGroupId: { in: ['dm1'] } },
          ],
        },
        orderBy: { createdAt: 'desc' },
        take: 50,
        skip: 0,
        include: expect.any(Object),
      });
    });

    describe('the preview of a message removed by a moderator', () => {
      const withMessage = (deletedAt: Date | null) => [
        {
          id: 'n1',
          message: {
            id: 'm1',
            channelId: 'c1',
            directMessageGroupId: null,
            spans: [{ text: 'original' }],
            deletedAt,
          },
        },
      ];
      const list = () =>
        service.getUserNotifications('user-1', { limit: 50, offset: 0 });

      it('is blank for a reader who may not see removed messages', async () => {
        mockDatabase.notification.findMany.mockResolvedValue(
          withMessage(new Date()),
        );
        permissionsService.canSeeRemovedMessages.mockResolvedValue(false);

        const [row] = await list();

        expect(row.message?.spans).toEqual([]);
        expect(permissionsService.canSeeRemovedMessages).toHaveBeenCalledWith(
          'user-1',
          'c1',
        );
      });

      it('is kept for a reader who may', async () => {
        mockDatabase.notification.findMany.mockResolvedValue(
          withMessage(new Date()),
        );
        permissionsService.canSeeRemovedMessages.mockResolvedValue(true);

        const [row] = await list();

        expect(row.message?.spans).toEqual([{ text: 'original' }]);
      });

      it('is untouched for a live message, with no permission check and no added field', async () => {
        mockDatabase.notification.findMany.mockResolvedValue(withMessage(null));

        const [row] = await list();

        expect(row.message?.spans).toEqual([{ text: 'original' }]);
        expect(row.message).not.toHaveProperty('deletedAt');
        expect(permissionsService.canSeeRemovedMessages).not.toHaveBeenCalled();
      });
    });

    it('should filter by unread only', async () => {
      const userId = 'user-1';
      mockDatabase.notification.findMany.mockResolvedValue([]);

      await service.getUserNotifications(userId, {
        unreadOnly: true,
        limit: 50,
        offset: 0,
      });

      expect(mockDatabase.notification.findMany).toHaveBeenCalledWith({
        where: {
          userId,
          read: false,
          AND: [NOTIFICATION_MESSAGE_NOT_REMOVED],
          OR: [
            { channelId: null, directMessageGroupId: null, messageId: null },
            { channelId: { in: ['ch1'] } },
            { directMessageGroupId: { in: ['dm1'] } },
          ],
        },
        orderBy: { createdAt: 'desc' },
        take: 50,
        skip: 0,
        include: expect.any(Object),
      });
    });

    it('leaves dismissed rows out of the page when includeDismissed is false', async () => {
      mockDatabase.notification.findMany.mockResolvedValue([]);

      await service.getUserNotifications('user-1', {
        includeDismissed: false,
        limit: 50,
        offset: 0,
      });

      expect(mockDatabase.notification.findMany).toHaveBeenCalledWith(
        expect.objectContaining({
          where: {
            userId: 'user-1',
            dismissed: false,
            OR: [
              { channelId: null, directMessageGroupId: null, messageId: null },
              { channelId: { in: ['ch1'] } },
              { directMessageGroupId: { in: ['dm1'] } },
            ],
          },
        }),
      );
    });

    it('includes dismissed rows when includeDismissed is true or absent', async () => {
      mockDatabase.notification.findMany.mockResolvedValue([]);

      await service.getUserNotifications('user-1', {
        includeDismissed: true,
        limit: 50,
        offset: 0,
      });
      expect(mockDatabase.notification.findMany).toHaveBeenLastCalledWith(
        expect.objectContaining({
          where: {
            userId: 'user-1',
            OR: [
              { channelId: null, directMessageGroupId: null, messageId: null },
              { channelId: { in: ['ch1'] } },
              { directMessageGroupId: { in: ['dm1'] } },
            ],
          },
        }),
      );

      await service.getUserNotifications('user-1', { limit: 50, offset: 0 });
      expect(mockDatabase.notification.findMany).toHaveBeenLastCalledWith(
        expect.objectContaining({
          where: {
            userId: 'user-1',
            OR: [
              { channelId: null, directMessageGroupId: null, messageId: null },
              { channelId: { in: ['ch1'] } },
              { directMessageGroupId: { in: ['dm1'] } },
            ],
          },
        }),
      );
    });

    it('should cap an oversized limit at 100 even if it bypasses DTO validation', async () => {
      const userId = 'user-1';
      mockDatabase.notification.findMany.mockResolvedValue([]);

      await service.getUserNotifications(userId, {
        limit: 99999,
        offset: 0,
      });

      expect(mockDatabase.notification.findMany).toHaveBeenCalledWith(
        expect.objectContaining({ take: 100 }),
      );
    });

    it('should hold a negative limit at 1 even if it bypasses DTO validation', async () => {
      const userId = 'user-1';
      mockDatabase.notification.findMany.mockResolvedValue([]);

      await service.getUserNotifications(userId, {
        limit: -5,
        offset: 0,
      });

      expect(mockDatabase.notification.findMany).toHaveBeenCalledWith(
        expect.objectContaining({ take: 1 }),
      );
    });
  });

  describe('countUserNotifications', () => {
    it('counts every matching row, ignoring limit and offset', async () => {
      mockDatabase.notification.count.mockResolvedValue(137);

      const total = await service.countUserNotifications('user-1', {
        unreadOnly: true,
        limit: 10,
        offset: 20,
      });

      expect(total).toBe(137);
      expect(mockDatabase.notification.count).toHaveBeenCalledWith({
        where: {
          userId: 'user-1',
          read: false,
          AND: [NOTIFICATION_MESSAGE_NOT_REMOVED],
          OR: [
            { channelId: null, directMessageGroupId: null, messageId: null },
            { channelId: { in: ['ch1'] } },
            { directMessageGroupId: { in: ['dm1'] } },
          ],
        },
      });
    });

    it('leaves dismissed rows out of the total when includeDismissed is false', async () => {
      mockDatabase.notification.count.mockResolvedValue(0);

      await service.countUserNotifications('user-1', {
        includeDismissed: false,
        limit: 50,
        offset: 0,
      });

      expect(mockDatabase.notification.count).toHaveBeenCalledWith({
        where: {
          userId: 'user-1',
          dismissed: false,
          OR: [
            { channelId: null, directMessageGroupId: null, messageId: null },
            { channelId: { in: ['ch1'] } },
            { directMessageGroupId: { in: ['dm1'] } },
          ],
        },
      });
    });

    it('counts dismissed rows by default', async () => {
      mockDatabase.notification.count.mockResolvedValue(0);

      await service.countUserNotifications('user-1', {
        limit: 50,
        offset: 0,
      });

      expect(mockDatabase.notification.count).toHaveBeenCalledWith({
        where: {
          userId: 'user-1',
          OR: [
            { channelId: null, directMessageGroupId: null, messageId: null },
            { channelId: { in: ['ch1'] } },
            { directMessageGroupId: { in: ['dm1'] } },
          ],
        },
      });
    });

    it('counts read and unread rows when unreadOnly is false', async () => {
      mockDatabase.notification.count.mockResolvedValue(3);

      await service.countUserNotifications('user-1', {
        unreadOnly: false,
        limit: 50,
        offset: 0,
      });

      expect(mockDatabase.notification.count).toHaveBeenCalledWith({
        where: {
          userId: 'user-1',
          OR: [
            { channelId: null, directMessageGroupId: null, messageId: null },
            { channelId: { in: ['ch1'] } },
            { directMessageGroupId: { in: ['dm1'] } },
          ],
        },
      });
    });
  });

  describe('getUnreadCount', () => {
    it('should return unread notification count', async () => {
      const userId = 'user-1';
      mockDatabase.notification.count.mockResolvedValue(5);

      const result = await service.getUnreadCount(userId);

      expect(result).toBe(5);
      expect(mockDatabase.notification.count).toHaveBeenCalledWith({
        where: {
          userId,
          read: false,
          AND: [NOTIFICATION_MESSAGE_NOT_REMOVED],
          dismissed: false,
          OR: [
            { channelId: null, directMessageGroupId: null, messageId: null },
            { channelId: { in: ['ch1'] } },
            { directMessageGroupId: { in: ['dm1'] } },
          ],
        },
      });
    });
  });

  describe('the list follows what the reader can still see', () => {
    const accessOr = (channels: string[], groups: string[]) => ({
      OR: [
        { channelId: null, directMessageGroupId: null, messageId: null },
        { channelId: { in: channels } },
        { directMessageGroupId: { in: groups } },
      ],
    });

    it('lists channel notifications for a member who can view the channel', async () => {
      mockDatabase.notification.findMany.mockResolvedValue([]);
      await service.getUserNotifications('user-1', { limit: 50, offset: 0 });
      expect(channelAccessService.visibleChannelIds).toHaveBeenCalledWith(
        'user-1',
        ['c1'],
      );
      expect(mockDatabase.notification.findMany).toHaveBeenCalledWith(
        expect.objectContaining({
          where: { userId: 'user-1', ...accessOr(['ch1'], ['dm1']) },
        }),
      );
    });

    it('matches no channel once the user is out of every community', async () => {
      mockDatabase.membership.findMany.mockResolvedValue([]);
      mockDatabase.notification.findMany.mockResolvedValue([]);
      await service.getUserNotifications('user-1', { limit: 50, offset: 0 });
      expect(channelAccessService.visibleChannelIds).not.toHaveBeenCalled();
      expect(mockDatabase.notification.findMany).toHaveBeenCalledWith(
        expect.objectContaining({
          where: { userId: 'user-1', ...accessOr([], ['dm1']) },
        }),
      );
    });

    it('matches no channel the user lost access to (private channel removal)', async () => {
      channelAccessService.visibleChannelIds.mockResolvedValue([]);
      mockDatabase.notification.findMany.mockResolvedValue([]);
      await service.getUserNotifications('user-1', { limit: 50, offset: 0 });
      expect(mockDatabase.notification.findMany).toHaveBeenCalledWith(
        expect.objectContaining({
          where: { userId: 'user-1', ...accessOr([], ['dm1']) },
        }),
      );
    });

    it('keeps DM notifications for DM group members only', async () => {
      mockDatabase.directMessageGroupMember.findMany.mockResolvedValue([
        { groupId: 'dm1' },
        { groupId: 'dm2' },
      ] as never);
      mockDatabase.notification.findMany.mockResolvedValue([]);
      await service.getUserNotifications('user-1', { limit: 50, offset: 0 });
      expect(mockDatabase.notification.findMany).toHaveBeenCalledWith(
        expect.objectContaining({
          where: { userId: 'user-1', ...accessOr(['ch1'], ['dm1', 'dm2']) },
        }),
      );
    });

    it('applies the same filter to the list, the total and the unread count', async () => {
      mockDatabase.notification.findMany.mockResolvedValue([]);
      mockDatabase.notification.count.mockResolvedValue(0);
      await service.getUserNotifications('user-1', {
        unreadOnly: true,
        limit: 50,
        offset: 0,
      });
      await service.countUserNotifications('user-1', { unreadOnly: true });
      await service.getUnreadCount('user-1');
      const listWhere =
        mockDatabase.notification.findMany.mock.calls[0][0]?.where;
      const [totalCall, unreadCall] =
        mockDatabase.notification.count.mock.calls;
      expect(totalCall[0]?.where).toEqual(listWhere);
      expect(unreadCall[0]?.where).toEqual({
        ...listWhere,
        dismissed: false,
      });
    });

    it('does not mark a notification the user can no longer see', async () => {
      mockDatabase.notification.findFirst.mockResolvedValue(null);
      await expect(service.markAsRead('notif-1', 'user-1')).rejects.toThrow(
        'Notification not found',
      );
      expect(mockDatabase.notification.findFirst).toHaveBeenCalledWith({
        where: {
          id: 'notif-1',
          userId: 'user-1',
          ...accessOr(['ch1'], ['dm1']),
        },
      });
      expect(mockDatabase.notification.update).not.toHaveBeenCalled();
    });
  });

  describe('markAsRead', () => {
    it('should mark notification as read', async () => {
      const userId = 'user-1';
      const notificationId = 'notif-1';
      const notification = NotificationFactory.build({
        id: notificationId,
        userId,
      });
      const updatedNotification = { ...notification, read: true };

      mockDatabase.notification.findFirst.mockResolvedValue(notification);
      mockDatabase.notification.update.mockResolvedValue(updatedNotification);

      const result = await service.markAsRead(notificationId, userId);

      expect(result.read).toBe(true);
      expect(mockDatabase.notification.update).toHaveBeenCalledWith({
        where: { id: notificationId },
        data: { read: true },
      });
    });

    it('should throw NotFoundException if notification not found', async () => {
      mockDatabase.notification.findFirst.mockResolvedValue(null);

      await expect(service.markAsRead('nonexistent', 'user-1')).rejects.toThrow(
        'Notification not found',
      );
    });

    it('checks the conversation when an unread channel notification is read', async () => {
      const notification = NotificationFactory.build({
        id: 'notif-1',
        userId: 'user-1',
        channelId: 'channel-1',
        read: false,
      });
      mockDatabase.notification.findFirst.mockResolvedValue(notification);
      mockDatabase.notification.update.mockResolvedValue({
        ...notification,
        read: true,
      });

      await service.markAsRead('notif-1', 'user-1');

      expect(notificationReadPushService.conversationRead).toHaveBeenCalledWith(
        'user-1',
        {
          channelId: 'channel-1',
          directMessageGroupId: null,
        },
      );
      expect(mockDatabase.notification.count).not.toHaveBeenCalled();
    });

    it('checks a DM conversation when an unread notification is read', async () => {
      const notification = NotificationFactory.build({
        id: 'notif-1',
        userId: 'user-1',
        directMessageGroupId: 'dm-1',
        read: false,
      });
      mockDatabase.notification.findFirst.mockResolvedValue(notification);
      mockDatabase.notification.update.mockResolvedValue({
        ...notification,
        read: true,
      });

      await service.markAsRead('notif-1', 'user-1');

      expect(notificationReadPushService.conversationRead).toHaveBeenCalledWith(
        'user-1',
        {
          channelId: null,
          directMessageGroupId: 'dm-1',
        },
      );
    });

    it('does not check the conversation on a second read of an already read notification', async () => {
      const notification = NotificationFactory.build({
        id: 'notif-1',
        userId: 'user-1',
        channelId: 'channel-1',
        read: true,
      });
      mockDatabase.notification.findFirst.mockResolvedValue(notification);
      mockDatabase.notification.update.mockResolvedValue(notification);

      await service.markAsRead('notif-1', 'user-1');

      expect(mockDatabase.notification.count).not.toHaveBeenCalled();
      expect(
        notificationReadPushService.conversationRead,
      ).not.toHaveBeenCalled();
    });

    it('a read push failure does not break marking as read', async () => {
      const notification = NotificationFactory.build({
        id: 'notif-1',
        userId: 'user-1',
        channelId: 'channel-1',
        read: false,
      });
      mockDatabase.notification.findFirst.mockResolvedValue(notification);
      mockDatabase.notification.update.mockResolvedValue({
        ...notification,
        read: true,
      });
      notificationReadPushService.conversationRead.mockRejectedValueOnce(
        new Error('redis down'),
      );

      const result = await service.markAsRead('notif-1', 'user-1');

      expect(result.read).toBe(true);
    });

    it('a database failure on the conversation check does not fail marking as read', async () => {
      const notification = NotificationFactory.build({
        id: 'notif-1',
        userId: 'user-1',
        channelId: 'channel-1',
        read: false,
      });
      mockDatabase.notification.findFirst.mockResolvedValue(notification);
      mockDatabase.notification.update.mockResolvedValue({
        ...notification,
        read: true,
      });
      mockDatabase.notification.count.mockRejectedValue(new Error('db down'));

      const result = await service.markAsRead('notif-1', 'user-1');

      expect(result.read).toBe(true);
      expect(notificationReadPushService.conversationRead).toHaveBeenCalled();
    });

    it('a never-answering conversation query does not hold up marking as read', async () => {
      const notification = NotificationFactory.build({
        id: 'notif-1',
        userId: 'user-1',
        channelId: 'channel-1',
        read: false,
      });
      mockDatabase.notification.findFirst.mockResolvedValue(notification);
      mockDatabase.notification.update.mockResolvedValue({
        ...notification,
        read: true,
      });
      mockDatabase.notification.count.mockReturnValue(
        new Promise(() => undefined),
      );

      await expect(
        service.markAsRead('notif-1', 'user-1'),
      ).resolves.toMatchObject({ read: true });
    });

    it('a never-answering read push service does not hold up marking as read', async () => {
      const notification = NotificationFactory.build({
        id: 'notif-1',
        userId: 'user-1',
        channelId: 'channel-1',
        read: false,
      });
      mockDatabase.notification.findFirst.mockResolvedValue(notification);
      mockDatabase.notification.update.mockResolvedValue({
        ...notification,
        read: true,
      });
      notificationReadPushService.conversationRead.mockReturnValueOnce(
        new Promise<void>(() => undefined),
      );

      await expect(
        service.markAsRead('notif-1', 'user-1'),
      ).resolves.toMatchObject({ read: true });
      expect(notificationReadPushService.conversationRead).toHaveBeenCalled();
    });
  });

  describe('markContextNotificationsAsRead', () => {
    const lastReadAt = new Date('2026-01-01T00:00:00Z');

    beforeEach(() => {
      mockDatabase.message.findUnique.mockResolvedValue({ sentAt: lastReadAt });
    });

    it('should mark channel mention notifications as read', async () => {
      mockDatabase.notification.updateMany.mockResolvedValue({ count: 3 });

      const result = await service.markContextNotificationsAsRead('user-1', {
        channelId: 'channel-1',
        directMessageGroupId: null,
        lastReadMessageId: 'msg-1',
      });

      expect(result).toBe(3);
      expect(notificationsGateway.emitNotificationsRead).toHaveBeenCalledWith(
        'user-1',
        { scope: 'channel', channelId: 'channel-1' },
      );
      expect(mockDatabase.notification.updateMany).toHaveBeenCalledWith({
        where: {
          userId: 'user-1',
          read: false,
          channelId: 'channel-1',
          type: { in: ['USER_MENTION', 'SPECIAL_MENTION', 'CHANNEL_MESSAGE'] },
          OR: [
            { message: { deletedAt: { not: null } } },
            {
              parentMessageId: null,
              OR: [
                { messageId: null },
                { messageId: 'msg-1' },
                { message: { sentAt: { lt: lastReadAt } } },
              ],
            },
          ],
        },
        data: { read: true },
      });
    });

    it('should include DIRECT_MESSAGE type for DM groups', async () => {
      mockDatabase.notification.updateMany.mockResolvedValue({ count: 2 });

      const result = await service.markContextNotificationsAsRead('user-1', {
        channelId: null,
        directMessageGroupId: 'dm-group-1',
        lastReadMessageId: 'msg-1',
      });

      expect(result).toBe(2);
      expect(notificationsGateway.emitNotificationsRead).toHaveBeenCalledWith(
        'user-1',
        { scope: 'directMessage', directMessageGroupId: 'dm-group-1' },
      );
      expect(mockDatabase.notification.updateMany).toHaveBeenCalledWith({
        where: {
          userId: 'user-1',
          read: false,
          directMessageGroupId: 'dm-group-1',
          type: { in: ['USER_MENTION', 'SPECIAL_MENTION', 'DIRECT_MESSAGE'] },
          OR: [
            { message: { deletedAt: { not: null } } },
            {
              parentMessageId: null,
              OR: [
                { messageId: null },
                { messageId: 'msg-1' },
                { message: { sentAt: { lt: lastReadAt } } },
              ],
            },
          ],
        },
        data: { read: true },
      });
    });

    it('should return 0 when no context provided', async () => {
      const result = await service.markContextNotificationsAsRead('user-1', {
        channelId: null,
        directMessageGroupId: null,
        lastReadMessageId: 'msg-1',
      });

      expect(result).toBe(0);
      expect(mockDatabase.notification.updateMany).not.toHaveBeenCalled();
      expect(notificationsGateway.emitNotificationsRead).not.toHaveBeenCalled();
    });

    it('announces nothing when no mention was unread', async () => {
      mockDatabase.notification.updateMany.mockResolvedValue({ count: 0 });

      await service.markContextNotificationsAsRead('user-1', {
        channelId: 'channel-1',
        directMessageGroupId: null,
        lastReadMessageId: 'msg-1',
      });

      expect(notificationsGateway.emitNotificationsRead).not.toHaveBeenCalled();
    });

    it('requests a conversation read check even when no mention was unread', async () => {
      mockDatabase.notification.updateMany.mockResolvedValue({ count: 0 });

      await service.markContextNotificationsAsRead('user-1', {
        channelId: 'channel-1',
        directMessageGroupId: null,
        lastReadMessageId: 'msg-1',
      });

      expect(notificationReadPushService.conversationRead).toHaveBeenCalledWith(
        'user-1',
        {
          channelId: 'channel-1',
          directMessageGroupId: null,
        },
      );
    });

    it('requests a DM conversation read check for the DM context', async () => {
      mockDatabase.notification.updateMany.mockResolvedValue({ count: 1 });

      await service.markContextNotificationsAsRead('user-1', {
        channelId: null,
        directMessageGroupId: 'dm-1',
        lastReadMessageId: 'msg-1',
      });

      expect(notificationReadPushService.conversationRead).toHaveBeenCalledWith(
        'user-1',
        {
          channelId: null,
          directMessageGroupId: 'dm-1',
        },
      );
    });

    it('does not wait for the push service', async () => {
      mockDatabase.notification.updateMany.mockResolvedValue({ count: 1 });
      notificationReadPushService.conversationRead.mockReturnValueOnce(
        new Promise<void>(() => undefined),
      );

      await expect(
        service.markContextNotificationsAsRead('user-1', {
          channelId: 'channel-1',
          directMessageGroupId: null,
          lastReadMessageId: 'msg-1',
        }),
      ).resolves.toBe(1);
      expect(notificationReadPushService.conversationRead).toHaveBeenCalled();
    });

    it('a read push failure does not break marking the context read', async () => {
      mockDatabase.notification.updateMany.mockResolvedValue({ count: 1 });
      notificationReadPushService.conversationRead.mockRejectedValueOnce(
        new Error('redis down'),
      );

      await expect(
        service.markContextNotificationsAsRead('user-1', {
          channelId: 'channel-1',
          directMessageGroupId: null,
          lastReadMessageId: 'msg-1',
        }),
      ).resolves.toBe(1);
    });

    it('sends nothing when an unread thread reply is left in the channel', async () => {
      const redis = createReadPushRedis();
      const realReadPush = new NotificationReadPushService(
        redis as never,
        pushNotificationsService as never,
        mockDatabase as never,
      );
      (
        service as unknown as {
          notificationReadPushService: NotificationReadPushService;
        }
      ).notificationReadPushService = realReadPush;
      pushNotificationsService.isEnabled.mockReturnValue(true);
      pushNotificationsService.sendToUser.mockResolvedValue({
        sent: 1,
        failed: 0,
      });
      await realReadPush.pushed('user-1', { channelId: 'channel-1' });
      pushNotificationsService.sendToUser.mockClear();
      mockDatabase.notification.updateMany.mockResolvedValue({ count: 1 });
      mockDatabase.notification.findFirst.mockResolvedValue({
        createdAt: new Date('2026-01-02T03:04:05.678Z'),
      });
      mockDatabase.notification.count.mockResolvedValue(1);

      await service.markContextNotificationsAsRead('user-1', {
        channelId: 'channel-1',
        directMessageGroupId: null,
        lastReadMessageId: 'msg-1',
      });
      await new Promise((resolve) => setImmediate(resolve));

      expect(pushNotificationsService.sendToUser).not.toHaveBeenCalled();
      expect(redis.sets.get('notif_push:shown:user-1')).toEqual(
        new Set(['channel:channel-1']),
      );
    });
  });

  describe('markChannelsNotificationsAsRead', () => {
    it('reads them in one update, then signals each channel that had unread ones once', async () => {
      mockDatabase.notification.updateManyAndReturn.mockResolvedValue([
        { channelId: 'ch1' },
        { channelId: 'ch1' },
      ] as never);
      notificationReadPushService.shownChannelIds.mockResolvedValue(['ch1']);

      await service.markChannelsNotificationsAsRead('user-1', ['ch1', 'ch2']);
      await new Promise(setImmediate);

      expect(
        mockDatabase.notification.updateManyAndReturn,
      ).toHaveBeenCalledWith({
        where: {
          userId: 'user-1',
          read: false,
          channelId: { in: ['ch1', 'ch2'] },
          type: {
            in: ['USER_MENTION', 'SPECIAL_MENTION', 'CHANNEL_MESSAGE'],
          },
          OR: [
            { messageId: null },
            { parentMessageId: { not: null } },
            { message: { deletedAt: { not: null } } },
          ],
        },
        data: { read: true },
        select: { channelId: true },
      });
      expect(notificationsGateway.emitNotificationsRead.mock.calls).toEqual([
        ['user-1', { scope: 'channel', channelId: 'ch1' }],
      ]);
      expect(notificationReadPushService.conversationRead.mock.calls).toEqual([
        ['user-1', { channelId: 'ch1' }],
      ]);
    });

    it('signals nothing when nothing was unread or shown', async () => {
      mockDatabase.notification.updateManyAndReturn.mockResolvedValue([]);
      notificationReadPushService.shownChannelIds.mockResolvedValue([]);

      await service.markChannelsNotificationsAsRead('user-1', ['ch1']);
      await new Promise(setImmediate);

      expect(notificationsGateway.emitNotificationsRead).not.toHaveBeenCalled();
      expect(
        notificationReadPushService.conversationRead,
      ).not.toHaveBeenCalled();
    });

    it('retries the read push of a shown channel with nothing unread', async () => {
      mockDatabase.notification.updateManyAndReturn.mockResolvedValue([]);
      notificationReadPushService.shownChannelIds.mockResolvedValue(['ch2']);

      await service.markChannelsNotificationsAsRead('user-1', ['ch1', 'ch2']);
      await new Promise(setImmediate);

      expect(notificationReadPushService.shownChannelIds).toHaveBeenCalledWith(
        'user-1',
        ['ch1', 'ch2'],
      );
      expect(notificationReadPushService.conversationRead.mock.calls).toEqual([
        ['user-1', { channelId: 'ch2' }],
      ]);
      expect(notificationsGateway.emitNotificationsRead).not.toHaveBeenCalled();
    });
  });

  describe('getChannelOverrides', () => {
    it('returns only overrides of channels the user can still see', async () => {
      const rows = [{ id: 'o1', channelId: 'ch1', level: 'none' }];
      mockDatabase.channelNotificationOverride.findMany.mockResolvedValue(rows);

      await expect(service.getChannelOverrides('user-1')).resolves.toEqual(
        rows,
      );

      expect(channelAccessService.visibleChannelIds).toHaveBeenCalledWith(
        'user-1',
        ['c1'],
      );
      expect(
        mockDatabase.channelNotificationOverride.findMany,
      ).toHaveBeenCalledWith({
        where: { userId: 'user-1', channelId: { in: ['ch1'] } },
      });
    });
  });

  describe('markAllAsRead', () => {
    it('should mark all notifications as read', async () => {
      const userId = 'user-1';
      mockDatabase.notification.updateMany.mockResolvedValue({ count: 10 });

      const result = await service.markAllAsRead(userId);

      expect(result.count).toBe(10);
      expect(mockDatabase.notification.updateMany).toHaveBeenCalledWith({
        where: { userId, read: false },
        data: { read: true },
      });
      expect(notificationsGateway.emitNotificationsRead).toHaveBeenCalledWith(
        userId,
        { scope: 'all' },
      );
    });

    it('announces nothing when everything was already read', async () => {
      mockDatabase.notification.updateMany.mockResolvedValue({ count: 0 });

      await service.markAllAsRead('user-1');

      expect(notificationsGateway.emitNotificationsRead).not.toHaveBeenCalled();
    });

    it('requests an all-read push', async () => {
      mockDatabase.notification.updateMany.mockResolvedValue({ count: 2 });

      await service.markAllAsRead('user-1');

      expect(notificationReadPushService.readAll).toHaveBeenCalledWith(
        'user-1',
      );
    });

    it('a read push failure does not break marking all as read', async () => {
      mockDatabase.notification.updateMany.mockResolvedValue({ count: 2 });
      notificationReadPushService.readAll.mockRejectedValueOnce(
        new Error('redis down'),
      );

      await expect(service.markAllAsRead('user-1')).resolves.toEqual({
        count: 2,
      });
    });
  });

  describe('dismissNotification', () => {
    it("announces the dismissal to the user's other devices", async () => {
      const notification = NotificationFactory.build({
        id: 'notif-1',
        userId: 'user-1',
      });
      mockDatabase.notification.findFirst.mockResolvedValue(notification);
      mockDatabase.notification.update.mockResolvedValue({
        ...notification,
        dismissed: true,
      });

      await service.dismissNotification('notif-1', 'user-1');

      expect(
        notificationsGateway.emitNotificationDismissed,
      ).toHaveBeenCalledWith('user-1', 'notif-1');
    });

    it("announces nothing when the notification is not the user's", async () => {
      mockDatabase.notification.findFirst.mockResolvedValue(null);

      await expect(
        service.dismissNotification('notif-1', 'user-1'),
      ).rejects.toThrow('Notification not found');

      expect(
        notificationsGateway.emitNotificationDismissed,
      ).not.toHaveBeenCalled();
    });
  });

  describe('getUserSettings', () => {
    it('should return existing settings', async () => {
      const userId = 'user-1';
      const settings = UserNotificationSettingsFactory.build({ userId });

      mockDatabase.userNotificationSettings.upsert.mockResolvedValue(settings);

      const result = await service.getUserSettings(userId);

      expect(result).toEqual(settings);
    });

    it('should create default settings if none exist', async () => {
      const userId = 'user-1';
      const newSettings = UserNotificationSettingsFactory.build({ userId });

      mockDatabase.userNotificationSettings.upsert.mockResolvedValue(
        newSettings,
      );

      const result = await service.getUserSettings(userId);

      expect(result).toEqual(newSettings);
    });

    it('should use upsert instead of find-then-create', async () => {
      const userId = 'user-1';
      const settings = UserNotificationSettingsFactory.build({ userId });

      mockDatabase.userNotificationSettings.upsert.mockResolvedValue(settings);

      await service.getUserSettings(userId);

      expect(mockDatabase.userNotificationSettings.upsert).toHaveBeenCalledWith(
        {
          where: { userId },
          create: { userId },
          update: {},
        },
      );
      // Verify the old find-then-create pattern is NOT used
      expect(
        mockDatabase.userNotificationSettings.findUnique,
      ).not.toHaveBeenCalled();
      expect(
        mockDatabase.userNotificationSettings.create,
      ).not.toHaveBeenCalled();
    });
  });

  describe('updateUserSettings', () => {
    it('should update user settings', async () => {
      const userId = 'user-1';
      const existingSettings = UserNotificationSettingsFactory.build({
        userId,
      });
      const updates = {
        doNotDisturb: true,
        dndStartTime: '22:00',
        dndEndTime: '08:00',
      };

      mockDatabase.userNotificationSettings.upsert.mockResolvedValue(
        existingSettings,
      );
      mockDatabase.userNotificationSettings.update.mockResolvedValue({
        ...existingSettings,
        ...updates,
      });

      const result = await service.updateUserSettings(userId, updates);

      expect(result.doNotDisturb).toBe(true);
      expect(mockDatabase.userNotificationSettings.update).toHaveBeenCalledWith(
        {
          where: { userId },
          data: updates,
        },
      );
      expect(notificationsGateway.emitSettingsUpdated).toHaveBeenCalledWith(
        userId,
        { ...existingSettings, ...updates },
      );
    });

    it('announces nothing when the write fails', async () => {
      mockDatabase.userNotificationSettings.upsert.mockResolvedValue(
        UserNotificationSettingsFactory.build({ userId: 'user-1' }),
      );
      mockDatabase.userNotificationSettings.update.mockRejectedValue(
        new Error('db down'),
      );

      await expect(
        service.updateUserSettings('user-1', { playSound: false }),
      ).rejects.toThrow('db down');
      expect(notificationsGateway.emitSettingsUpdated).not.toHaveBeenCalled();
    });
  });

  describe('getChannelOverride', () => {
    it('should return channel override if exists', async () => {
      const userId = 'user-1';
      const channelId = 'channel-1';
      const override = ChannelNotificationOverrideFactory.build({
        userId,
        channelId,
      });

      mockDatabase.channelNotificationOverride.findUnique.mockResolvedValue(
        override,
      );

      const result = await service.getChannelOverride(userId, channelId);

      expect(result).toEqual(override);
    });

    it('should return null if no override exists', async () => {
      mockDatabase.channelNotificationOverride.findUnique.mockResolvedValue(
        null,
      );

      const result = await service.getChannelOverride('user-1', 'channel-1');

      expect(result).toBeNull();
    });
  });

  describe('setChannelOverride', () => {
    beforeEach(() => {
      channelAccessService.canViewChannel.mockResolvedValue(true);
    });

    it('should create new channel override', async () => {
      const userId = 'user-1';
      const channelId = 'channel-1';
      const override = ChannelNotificationOverrideFactory.buildMuted({
        userId,
        channelId,
      });

      mockDatabase.channelNotificationOverride.upsert.mockResolvedValue(
        override,
      );

      const result = await service.setChannelOverride(userId, channelId, {
        level: 'none',
      });

      expect(result).toEqual(override);
      expect(
        mockDatabase.channelNotificationOverride.upsert,
      ).toHaveBeenCalledWith({
        where: { userId_channelId: { userId, channelId } },
        update: { level: 'none' },
        create: { userId, channelId, level: 'none' },
      });
      expect(notificationsGateway.emitChannelLevelUpdated).toHaveBeenCalledWith(
        userId,
        channelId,
        'none',
      );
    });

    it('announces nothing when the write fails', async () => {
      mockDatabase.channelNotificationOverride.upsert.mockRejectedValue(
        new Error('db down'),
      );

      await expect(
        service.setChannelOverride('user-1', 'channel-1', { level: 'all' }),
      ).rejects.toThrow('db down');
      expect(
        notificationsGateway.emitChannelLevelUpdated,
      ).not.toHaveBeenCalled();
    });
  });

  describe('deleteChannelOverride', () => {
    it('should delete channel override', async () => {
      const userId = 'user-1';
      const channelId = 'channel-1';

      mockDatabase.channelNotificationOverride.deleteMany.mockResolvedValue({
        count: 1,
      });

      await service.deleteChannelOverride(userId, channelId);

      expect(
        mockDatabase.channelNotificationOverride.deleteMany,
      ).toHaveBeenCalledWith({
        where: { userId, channelId },
      });
      expect(notificationsGateway.emitChannelLevelUpdated).toHaveBeenCalledWith(
        userId,
        channelId,
        null,
      );
    });
  });

  // ============================================================================
  // PUSH NOTIFICATION SUPPRESSION FOR ACTIVE USERS
  // ============================================================================

  describe('push notification suppression for active users', () => {
    const authorId = 'author-1';
    const targetUserId = 'target-user';
    const channelId = 'channel-1';

    beforeEach(() => {
      pushNotificationsService.isEnabled.mockReturnValue(true);
    });

    function setupForPushTest() {
      const notification = NotificationFactory.build({
        type: NotificationType.USER_MENTION,
        authorId,
        channelId,
      });

      mockDatabase.notification.create.mockResolvedValue({
        ...notification,
        author: {
          id: authorId,
          username: 'johndoe',
          displayName: 'John Doe',
          avatarUrl: null,
        },
        message: {
          id: 'msg-1',
          spans: [{ text: 'Hello' }],
          channelId,
          directMessageGroupId: null,
        },
        channel: { id: channelId, name: 'general', communityId: 'community-1' },
      });

      const settings = UserNotificationSettingsFactory.build();
      mockDatabase.userNotificationSettings.upsert.mockResolvedValue(settings);
      mockDatabase.channelNotificationOverride.findUnique.mockResolvedValue(
        null,
      );

      return MessageFactory.build({
        id: 'msg-1',
        channelId,
        authorId,
        spans: [
          {
            type: SpanType.USER_MENTION,
            userId: targetUserId,
            text: null,
            specialKind: null,
            communityId: null,
            aliasId: null,
          },
        ],
      } as any);
    }

    it('should suppress push notification when user is active', async () => {
      presenceService.isActive.mockResolvedValue(true);
      const message = setupForPushTest();

      await service.processMessageForNotifications(message as any);

      expect(presenceService.isActive).toHaveBeenCalledWith(targetUserId);
      expect(pushNotificationsService.sendToUser).not.toHaveBeenCalled();
    });

    it('should send push notification when user is not active', async () => {
      presenceService.isActive.mockResolvedValue(false);
      const message = setupForPushTest();

      await service.processMessageForNotifications(message as any);

      expect(presenceService.isActive).toHaveBeenCalledWith(targetUserId);
      expect(pushNotificationsService.sendToUser).toHaveBeenCalledWith(
        targetUserId,
        expect.objectContaining({ title: expect.any(String) }),
        expect.anything(),
      );
    });

    it('sends the message and thread ids, with high urgency for a mention', async () => {
      presenceService.isActive.mockResolvedValue(false);
      const message = setupForPushTest();

      await service.processMessageForNotifications(message as any);

      const [, payload, options] =
        pushNotificationsService.sendToUser.mock.calls[0];
      const row = (await mockDatabase.notification.create.mock.results[0]
        .value) as { messageId: string; parentMessageId: string | null };
      expect(payload.data).toEqual(
        expect.objectContaining({
          messageId: row.messageId,
          parentMessageId: row.parentMessageId,
          channelId,
          communityId: 'community-1',
          type: NotificationType.USER_MENTION,
        }),
      );
      expect(options).toEqual({ urgency: 'high' });
    });

    it('names the sender and the conversation for native conversation notifications', async () => {
      presenceService.isActive.mockResolvedValue(false);
      const message = setupForPushTest();

      await service.processMessageForNotifications(message as any);

      const [, payload] = pushNotificationsService.sendToUser.mock.calls[0];
      expect(payload.data).toEqual(
        expect.objectContaining({
          authorId,
          authorUsername: 'johndoe',
          authorName: 'John Doe',
          conversationName: '#general',
          isGroup: true,
        }),
      );
      // No avatar: the key is left out rather than sent empty.
      expect(payload.data).not.toHaveProperty('authorAvatarFileId');
    });

    it('names a DM from its group, and copes with no group', () => {
      expect(
        (service as any).pushConversation({
          channel: null,
          directMessageGroup: { isGroup: true, name: 'Team \u202Eevil' },
        }),
      ).toEqual({ conversationName: 'Team evil', isGroup: true });
      expect(
        (service as any).pushConversation({
          channel: null,
          directMessageGroup: { isGroup: false, name: null },
        }),
      ).toEqual({ isGroup: false });
      expect(
        (service as any).pushConversation({
          channel: null,
          directMessageGroup: null,
        }),
      ).toEqual({ isGroup: false });
    });

    it('sends no sender fields for a message with no author', () => {
      expect((service as any).pushSender(null)).toEqual({});
      expect(
        (service as any).pushSender({
          id: 'u1',
          username: 'ada',
          displayName: null,
          avatarUrl: 'file-1',
        }),
      ).toEqual({
        authorId: 'u1',
        authorUsername: 'ada',
        authorAvatarFileId: 'file-1',
      });
    });

    it('should always create notification record and emit WebSocket event regardless of active state', async () => {
      presenceService.isActive.mockResolvedValue(true);
      const message = setupForPushTest();

      await service.processMessageForNotifications(message as any);

      // Notification record should still be created
      expect(mockDatabase.notification.create).toHaveBeenCalled();
      // Push should be suppressed
      expect(pushNotificationsService.sendToUser).not.toHaveBeenCalled();
    });

    it('should suppress push when DND is active (manual toggle)', async () => {
      presenceService.isActive.mockResolvedValue(false);
      const message = setupForPushTest();
      mockDatabase.userNotificationSettings.upsert.mockResolvedValue(
        UserNotificationSettingsFactory.build({ doNotDisturb: true }),
      );

      await service.processMessageForNotifications(message as any);

      // Record + WS emission still happen; only push is suppressed
      expect(mockDatabase.notification.create).toHaveBeenCalled();
      expect(pushNotificationsService.sendToUser).not.toHaveBeenCalled();
    });

    it('should send push when DND is enabled but outside the scheduled window', async () => {
      presenceService.isActive.mockResolvedValue(false);
      const message = setupForPushTest();
      // Window that can never contain "now": start === end is all-day,
      // so instead compute a 1-minute window guaranteed not to include now (UTC)
      const now = new Date();
      const farHour = (now.getUTCHours() + 12) % 24;
      const pad = (n: number) => String(n).padStart(2, '0');
      mockDatabase.userNotificationSettings.upsert.mockResolvedValue(
        UserNotificationSettingsFactory.build({
          doNotDisturb: true,
          dndStartTime: `${pad(farHour)}:00`,
          dndEndTime: `${pad(farHour)}:59`,
          dndTimezone: 'UTC',
        }),
      );

      await service.processMessageForNotifications(message as any);

      expect(pushNotificationsService.sendToUser).toHaveBeenCalled();
    });
  });

  // ============================================================================
  // PUSH ACTION TOKEN (Mark as read)
  // ============================================================================

  describe('push notification action token', () => {
    const authorId = 'author-1';
    const targetUserId = 'target-user';
    const channelId = 'channel-1';

    beforeEach(() => {
      pushNotificationsService.isEnabled.mockReturnValue(true);
    });

    function setupForPushTest() {
      const notification = NotificationFactory.build({
        type: NotificationType.USER_MENTION,
        authorId,
        channelId,
      });

      mockDatabase.notification.create.mockResolvedValue({
        ...notification,
        author: {
          id: authorId,
          username: 'johndoe',
          displayName: 'John Doe',
          avatarUrl: null,
        },
        message: {
          id: 'msg-1',
          spans: [{ text: 'Hello' }],
          channelId,
          directMessageGroupId: null,
        },
        channel: { id: channelId, name: 'general', communityId: 'community-1' },
      });

      const settings = UserNotificationSettingsFactory.build();
      mockDatabase.userNotificationSettings.upsert.mockResolvedValue(settings);
      mockDatabase.channelNotificationOverride.findUnique.mockResolvedValue(
        null,
      );

      return MessageFactory.build({
        id: 'msg-1',
        channelId,
        authorId,
        spans: [
          {
            type: SpanType.USER_MENTION,
            userId: targetUserId,
            text: null,
            specialKind: null,
            communityId: null,
            aliasId: null,
          },
        ],
      } as any);
    }

    it('should include markReadToken in push payload data when a token is created', async () => {
      pushNotificationsService.createActionToken.mockReturnValue(
        'signed-token-value',
      );
      const message = setupForPushTest();

      await service.processMessageForNotifications(message as any);

      expect(pushNotificationsService.createActionToken).toHaveBeenCalledWith(
        targetUserId,
        expect.any(String),
      );
      expect(pushNotificationsService.sendToUser).toHaveBeenCalledWith(
        targetUserId,
        expect.objectContaining({
          data: expect.objectContaining({
            markReadToken: 'signed-token-value',
          }),
        }),
        expect.anything(),
      );
    });

    it('should omit markReadToken from push payload data when token creation returns null', async () => {
      pushNotificationsService.createActionToken.mockReturnValue(null);
      const message = setupForPushTest();

      await service.processMessageForNotifications(message as any);

      const call = pushNotificationsService.sendToUser.mock.calls.find(
        ([uid]) => uid === targetUserId,
      );
      expect(call).toBeDefined();
      const data = call![1].data as Record<string, unknown>;
      expect(data).not.toHaveProperty('markReadToken');
    });
  });

  describe('notification read push recording', () => {
    const authorId = 'author-1';
    const targetUserId = 'target-user';
    const channelId = 'channel-1';

    beforeEach(() => {
      pushNotificationsService.isEnabled.mockReturnValue(true);
    });

    function setupForPushTest() {
      const notification = NotificationFactory.build({
        type: NotificationType.USER_MENTION,
        authorId,
        channelId,
      });

      mockDatabase.notification.create.mockResolvedValue({
        ...notification,
        author: {
          id: authorId,
          username: 'johndoe',
          displayName: 'John Doe',
          avatarUrl: null,
        },
        message: {
          id: 'msg-1',
          spans: [{ text: 'Hello' }],
          channelId,
          directMessageGroupId: null,
        },
        channel: { id: channelId, name: 'general', communityId: 'community-1' },
      });
      mockDatabase.userNotificationSettings.upsert.mockResolvedValue(
        UserNotificationSettingsFactory.build(),
      );
      mockDatabase.channelNotificationOverride.findUnique.mockResolvedValue(
        null,
      );

      return MessageFactory.build({
        id: 'msg-1',
        channelId,
        authorId,
        spans: [
          {
            type: SpanType.USER_MENTION,
            userId: targetUserId,
            text: null,
            specialKind: null,
            communityId: null,
            aliasId: null,
          },
        ],
      } as any);
    }

    const flush = () => new Promise((resolve) => setImmediate(resolve));

    it('records the conversation after a push reached a subscription', async () => {
      presenceService.isActive.mockResolvedValue(false);
      pushNotificationsService.sendToUser.mockResolvedValue({
        sent: 1,
        failed: 0,
      });
      const message = setupForPushTest();

      await service.processMessageForNotifications(message as any);
      await flush();

      expect(notificationReadPushService.pushed).toHaveBeenCalledWith(
        targetUserId,
        { channelId, directMessageGroupId: null },
      );
    });

    it('does not record when no subscription received the push', async () => {
      presenceService.isActive.mockResolvedValue(false);
      pushNotificationsService.sendToUser.mockResolvedValue({
        sent: 0,
        failed: 0,
      });
      const message = setupForPushTest();

      await service.processMessageForNotifications(message as any);
      await flush();

      expect(notificationReadPushService.pushed).not.toHaveBeenCalled();
    });

    it('does nothing when push is disabled', async () => {
      presenceService.isActive.mockResolvedValue(false);
      pushNotificationsService.isEnabled.mockReturnValue(false);
      const message = setupForPushTest();

      await service.processMessageForNotifications(message as any);
      await flush();

      expect(pushNotificationsService.sendToUser).not.toHaveBeenCalled();
      expect(notificationReadPushService.pushed).not.toHaveBeenCalled();
    });

    it('does not record when sending the push fails', async () => {
      presenceService.isActive.mockResolvedValue(false);
      pushNotificationsService.sendToUser.mockRejectedValue(
        new Error('push failed'),
      );
      const message = setupForPushTest();

      await service.processMessageForNotifications(message as any);
      await flush();

      expect(notificationReadPushService.pushed).not.toHaveBeenCalled();
    });

    it('checks the conversation read after recording the push', async () => {
      presenceService.isActive.mockResolvedValue(false);
      pushNotificationsService.sendToUser.mockResolvedValue({
        sent: 1,
        failed: 0,
      });
      const message = setupForPushTest();

      await service.processMessageForNotifications(message as any);
      await flush();

      expect(notificationReadPushService.conversationRead).toHaveBeenCalledWith(
        targetUserId,
        {
          channelId,
          directMessageGroupId: null,
        },
      );
      expect(
        notificationReadPushService.pushed.mock.invocationCallOrder[0],
      ).toBeLessThan(
        notificationReadPushService.conversationRead.mock
          .invocationCallOrder[0],
      );
    });

    it('stamps message pushes with the notification createdAt as sentAt', async () => {
      presenceService.isActive.mockResolvedValue(false);
      pushNotificationsService.sendToUser.mockResolvedValue({
        sent: 1,
        failed: 0,
      });
      const message = setupForPushTest();

      await service.processMessageForNotifications(message as any);
      await flush();

      const row = (await mockDatabase.notification.create.mock.results[0]
        .value) as { createdAt: Date };
      const [, payload] = pushNotificationsService.sendToUser.mock.calls[0];
      expect(payload.data).toEqual(
        expect.objectContaining({ sentAt: row.createdAt.getTime() }),
      );
    });

    it('a read during the send sends the read push afterwards', async () => {
      const redis = createReadPushRedis();
      const realReadPush = new NotificationReadPushService(
        redis as never,
        pushNotificationsService as never,
        mockDatabase as never,
      );
      (
        service as unknown as {
          notificationReadPushService: NotificationReadPushService;
        }
      ).notificationReadPushService = realReadPush;
      const readAt = new Date('2026-01-02T03:04:05.678Z');
      let read = false;
      mockDatabase.notification.findFirst.mockImplementation(
        (args: { where?: { messageId?: string } }) =>
          Promise.resolve(
            args?.where?.messageId ? null : { createdAt: readAt },
          ),
      );
      mockDatabase.notification.count.mockImplementation(() =>
        Promise.resolve(read ? 0 : 1),
      );
      presenceService.isActive.mockResolvedValue(false);
      pushNotificationsService.sendToUser.mockImplementation(() => {
        read = true;
        return Promise.resolve({ sent: 1, failed: 0 });
      });
      const message = setupForPushTest();

      await service.processMessageForNotifications(message as any);
      await flush();
      await flush();

      const calls = pushNotificationsService.sendToUser.mock.calls;
      expect(calls).toHaveLength(2);
      const row = (await mockDatabase.notification.create.mock.results[0]
        .value) as { createdAt: Date };
      expect(calls[0][1].data).toEqual(
        expect.objectContaining({
          type: NotificationType.USER_MENTION,
          sentAt: row.createdAt.getTime(),
        }),
      );
      expect(calls[1][1]).toEqual({
        title: '',
        body: '',
        data: {
          type: 'NOTIFICATIONS_READ',
          v: 1,
          scope: 'channel',
          readUpTo: readAt.getTime(),
          channelId,
        },
      });
      expect(calls[1][2]).toEqual(expect.objectContaining({ urgency: 'high' }));
    });
  });

  // ============================================================================
  // PUSH NOTIFICATION BODY
  // ============================================================================

  describe('push notification body formatting', () => {
    const authorId = 'author-1';
    const channelId = 'channel-1';
    const communityId = 'community-1';

    const authorInfo = {
      id: authorId,
      username: 'johndoe',
      displayName: 'John Doe',
      avatarUrl: null,
    };

    const channelInfo = {
      id: channelId,
      name: 'general',
      communityId,
    };

    beforeEach(() => {
      pushNotificationsService.isEnabled.mockReturnValue(true);
    });

    function setupNotificationCreate(
      type: NotificationType,
      spans: any[],
      options: { channel?: boolean } = {},
    ) {
      const notification = NotificationFactory.build({
        type,
        authorId,
        channelId: options.channel !== false ? channelId : null,
      });

      mockDatabase.notification.create.mockResolvedValue({
        ...notification,
        author: authorInfo,
        message: { id: 'msg-1', spans, channelId, directMessageGroupId: null },
        channel: options.channel !== false ? channelInfo : null,
      });

      return notification;
    }

    it('should include message text in USER_MENTION push body', async () => {
      const spans = [
        {
          type: SpanType.PLAINTEXT,
          text: 'Hello world',
          userId: null,
          specialKind: null,
          communityId: null,
          aliasId: null,
        },
      ];
      setupNotificationCreate(NotificationType.USER_MENTION, spans);

      const settings = UserNotificationSettingsFactory.build();
      mockDatabase.userNotificationSettings.upsert.mockResolvedValue(settings);
      mockDatabase.channelNotificationOverride.findUnique.mockResolvedValue(
        null,
      );

      const message = MessageFactory.build({
        id: 'msg-1',
        channelId,
        authorId,
        spans: [
          {
            type: SpanType.USER_MENTION,
            userId: 'target-user',
            text: null,
            specialKind: null,
            communityId: null,
            aliasId: null,
          },
        ],
      } as any);

      await service.processMessageForNotifications(message as any);

      expect(pushNotificationsService.sendToUser).toHaveBeenCalledWith(
        'target-user',
        expect.objectContaining({
          body: 'John Doe: Hello world',
        }),
        expect.anything(),
      );
    });

    it('should fallback to generic text for USER_MENTION when message has no text spans', async () => {
      setupNotificationCreate(NotificationType.USER_MENTION, []);

      const settings = UserNotificationSettingsFactory.build();
      mockDatabase.userNotificationSettings.upsert.mockResolvedValue(settings);
      mockDatabase.channelNotificationOverride.findUnique.mockResolvedValue(
        null,
      );

      const message = MessageFactory.build({
        id: 'msg-1',
        channelId,
        authorId,
        spans: [
          {
            type: SpanType.USER_MENTION,
            userId: 'target-user',
            text: null,
            specialKind: null,
            communityId: null,
            aliasId: null,
          },
        ],
      } as any);

      await service.processMessageForNotifications(message as any);

      expect(pushNotificationsService.sendToUser).toHaveBeenCalledWith(
        'target-user',
        expect.objectContaining({
          body: 'John Doe mentioned you',
        }),
        expect.anything(),
      );
    });

    it('should include message text in DIRECT_MESSAGE push body', async () => {
      const spans = [
        {
          type: SpanType.PLAINTEXT,
          text: 'Hey there!',
          userId: null,
          specialKind: null,
          communityId: null,
          aliasId: null,
        },
      ];
      const notification = NotificationFactory.build({
        type: NotificationType.DIRECT_MESSAGE,
        authorId,
        channelId: null,
        directMessageGroupId: 'dm-group-1',
      });

      mockDatabase.notification.create.mockResolvedValue({
        ...notification,
        author: authorInfo,
        message: {
          id: 'msg-1',
          spans,
          channelId: null,
          directMessageGroupId: 'dm-group-1',
        },
        channel: null,
      });

      const settings = UserNotificationSettingsFactory.build();
      mockDatabase.userNotificationSettings.upsert.mockResolvedValue(settings);

      const message = MessageFactory.buildDirectMessage({
        id: 'msg-1',
        directMessageGroupId: 'dm-group-1',
        authorId,
        spans: [],
      } as any);

      mockDatabase.directMessageGroupMember.findMany.mockResolvedValue([
        { userId: 'recipient-1' },
      ]);

      await service.processMessageForNotifications(message as any);

      expect(pushNotificationsService.sendToUser).toHaveBeenCalledWith(
        'recipient-1',
        expect.objectContaining({
          body: 'Hey there!',
        }),
        expect.anything(),
      );
    });

    it('should fallback to generic text for DIRECT_MESSAGE when message has no text spans', async () => {
      const notification = NotificationFactory.build({
        type: NotificationType.DIRECT_MESSAGE,
        authorId,
        channelId: null,
        directMessageGroupId: 'dm-group-1',
      });

      mockDatabase.notification.create.mockResolvedValue({
        ...notification,
        author: authorInfo,
        message: {
          id: 'msg-1',
          spans: [],
          channelId: null,
          directMessageGroupId: 'dm-group-1',
        },
        channel: null,
      });

      const settings = UserNotificationSettingsFactory.build();
      mockDatabase.userNotificationSettings.upsert.mockResolvedValue(settings);

      const message = MessageFactory.buildDirectMessage({
        id: 'msg-1',
        directMessageGroupId: 'dm-group-1',
        authorId,
        spans: [],
      } as any);

      mockDatabase.directMessageGroupMember.findMany.mockResolvedValue([
        { userId: 'recipient-1' },
      ]);

      await service.processMessageForNotifications(message as any);

      expect(pushNotificationsService.sendToUser).toHaveBeenCalledWith(
        'recipient-1',
        expect.objectContaining({
          body: 'New message',
        }),
        expect.anything(),
      );
    });

    it('should include message text in THREAD_REPLY push body', async () => {
      const spans = [
        {
          type: SpanType.PLAINTEXT,
          text: 'I agree!',
          userId: null,
          specialKind: null,
          communityId: null,
          aliasId: null,
        },
      ];
      const notification = NotificationFactory.build({
        type: NotificationType.THREAD_REPLY,
        authorId,
        channelId,
      });

      mockDatabase.notification.create.mockResolvedValue({
        ...notification,
        author: authorInfo,
        message: {
          id: 'reply-1',
          spans,
          channelId,
          directMessageGroupId: null,
        },
        channel: channelInfo,
      });

      const settings = UserNotificationSettingsFactory.build();
      mockDatabase.userNotificationSettings.upsert.mockResolvedValue(settings);
      mockDatabase.channelNotificationOverride.findUnique.mockResolvedValue(
        null,
      );

      mockDatabase.threadSubscriber.findMany.mockResolvedValue([
        { userId: 'subscriber-1' },
      ]);

      const reply = MessageFactory.build({
        id: 'reply-1',
        channelId,
        authorId,
        spans: [
          {
            type: SpanType.PLAINTEXT,
            text: 'I agree!',
            userId: null,
            specialKind: null,
            communityId: null,
            aliasId: null,
          },
        ],
      } as any);

      await service.processMessageForNotifications({
        ...reply,
        parentMessageId: 'parent-msg-1',
      } as never);

      expect(pushNotificationsService.sendToUser).toHaveBeenCalledWith(
        'subscriber-1',
        expect.objectContaining({
          body: 'John Doe: I agree!',
        }),
        expect.anything(),
      );
    });

    it('thread replies notify only subscribers who can still see the channel', async () => {
      const spans = [
        {
          type: SpanType.PLAINTEXT,
          text: 'I agree!',
          userId: null,
          specialKind: null,
          communityId: null,
          aliasId: null,
        },
      ];
      const notification = NotificationFactory.build({
        type: NotificationType.THREAD_REPLY,
        authorId,
        channelId,
      });

      mockDatabase.notification.create.mockResolvedValue({
        ...notification,
        author: authorInfo,
        message: {
          id: 'reply-1',
          spans,
          channelId,
          directMessageGroupId: null,
        },
        channel: channelInfo,
      });

      const settings = UserNotificationSettingsFactory.build();
      mockDatabase.userNotificationSettings.upsert.mockResolvedValue(settings);
      mockDatabase.channelNotificationOverride.findUnique.mockResolvedValue(
        null,
      );

      mockDatabase.threadSubscriber.findMany.mockResolvedValue([
        { userId: 'subscriber-1' },
        { userId: 'lost-access' },
      ]);
      channelAccessService.viewerUserIds.mockResolvedValue(['subscriber-1']);

      const reply = MessageFactory.build({
        id: 'reply-1',
        channelId,
        authorId,
        spans: [
          {
            type: SpanType.PLAINTEXT,
            text: 'I agree!',
            userId: null,
            specialKind: null,
            communityId: null,
            aliasId: null,
          },
        ],
      } as any);

      await service.processMessageForNotifications({
        ...reply,
        parentMessageId: 'parent-msg-1',
      } as never);

      expect(channelAccessService.viewerUserIds).toHaveBeenCalledWith(
        channelId,
      );
      expect(pushNotificationsService.sendToUser).toHaveBeenCalledWith(
        'subscriber-1',
        expect.anything(),
        expect.anything(),
      );
      expect(pushNotificationsService.sendToUser).not.toHaveBeenCalledWith(
        'lost-access',
        expect.anything(),
      );
      expect(mockDatabase.notification.create).not.toHaveBeenCalledWith(
        expect.objectContaining({
          data: expect.objectContaining({ userId: 'lost-access' }),
        }),
      );
    });

    it('should truncate long message text to 100 characters', async () => {
      const longText = 'A'.repeat(150);
      const spans = [
        {
          type: SpanType.PLAINTEXT,
          text: longText,
          userId: null,
          specialKind: null,
          communityId: null,
          aliasId: null,
        },
      ];
      setupNotificationCreate(NotificationType.USER_MENTION, spans);

      const settings = UserNotificationSettingsFactory.build();
      mockDatabase.userNotificationSettings.upsert.mockResolvedValue(settings);
      mockDatabase.channelNotificationOverride.findUnique.mockResolvedValue(
        null,
      );

      const message = MessageFactory.build({
        id: 'msg-1',
        channelId,
        authorId,
        spans: [
          {
            type: SpanType.USER_MENTION,
            userId: 'target-user',
            text: null,
            specialKind: null,
            communityId: null,
            aliasId: null,
          },
        ],
      } as any);

      await service.processMessageForNotifications(message as any);

      expect(pushNotificationsService.sendToUser).toHaveBeenCalledWith(
        'target-user',
        expect.objectContaining({
          body: `John Doe: ${'A'.repeat(100)}...`,
        }),
        expect.anything(),
      );
    });

    it('should preserve original case in message text', async () => {
      const spans = [
        {
          type: SpanType.PLAINTEXT,
          text: 'Hello World! Testing CaSe',
          userId: null,
          specialKind: null,
          communityId: null,
          aliasId: null,
        },
      ];
      setupNotificationCreate(NotificationType.USER_MENTION, spans);

      const settings = UserNotificationSettingsFactory.build();
      mockDatabase.userNotificationSettings.upsert.mockResolvedValue(settings);
      mockDatabase.channelNotificationOverride.findUnique.mockResolvedValue(
        null,
      );

      const message = MessageFactory.build({
        id: 'msg-1',
        channelId,
        authorId,
        spans: [
          {
            type: SpanType.USER_MENTION,
            userId: 'target-user',
            text: null,
            specialKind: null,
            communityId: null,
            aliasId: null,
          },
        ],
      } as any);

      await service.processMessageForNotifications(message as any);

      expect(pushNotificationsService.sendToUser).toHaveBeenCalledWith(
        'target-user',
        expect.objectContaining({
          body: 'John Doe: Hello World! Testing CaSe',
        }),
        expect.anything(),
      );
    });

    it('should join multiple spans into a single text', async () => {
      const spans = [
        {
          type: SpanType.PLAINTEXT,
          text: 'Hello',
          userId: null,
          specialKind: null,
          communityId: null,
          aliasId: null,
        },
        {
          type: SpanType.PLAINTEXT,
          text: 'World',
          userId: null,
          specialKind: null,
          communityId: null,
          aliasId: null,
        },
      ];
      setupNotificationCreate(NotificationType.USER_MENTION, spans);

      const settings = UserNotificationSettingsFactory.build();
      mockDatabase.userNotificationSettings.upsert.mockResolvedValue(settings);
      mockDatabase.channelNotificationOverride.findUnique.mockResolvedValue(
        null,
      );

      const message = MessageFactory.build({
        id: 'msg-1',
        channelId,
        authorId,
        spans: [
          {
            type: SpanType.USER_MENTION,
            userId: 'target-user',
            text: null,
            specialKind: null,
            communityId: null,
            aliasId: null,
          },
        ],
      } as any);

      await service.processMessageForNotifications(message as any);

      expect(pushNotificationsService.sendToUser).toHaveBeenCalledWith(
        'target-user',
        expect.objectContaining({
          body: 'John Doe: Hello World',
        }),
        expect.anything(),
      );
    });
  });

  // ============================================================================
  // DEBUG METHODS
  // ============================================================================

  describe('createTestNotification', () => {
    it('should create a test notification for the user', async () => {
      const userId = 'user-1';
      const type = NotificationType.DIRECT_MESSAGE;
      const notification = NotificationFactory.build({
        userId,
        type,
        authorId: userId,
      });

      mockDatabase.notification.create.mockResolvedValue({
        ...notification,
        author: {
          id: userId,
          username: 'test',
          displayName: null,
          avatarUrl: null,
        },
        message: null,
      });

      const result = await service.createTestNotification(userId, type);

      expect(result).toBeDefined();
      expect(mockDatabase.notification.create).toHaveBeenCalledWith(
        expect.objectContaining({
          data: expect.objectContaining({
            userId,
            type,
            authorId: userId,
          }),
        }),
      );
    });

    it('should create test notification with USER_MENTION type', async () => {
      const userId = 'user-1';
      const type = NotificationType.USER_MENTION;
      const notification = NotificationFactory.build({
        userId,
        type,
        authorId: userId,
      });

      mockDatabase.notification.create.mockResolvedValue({
        ...notification,
        author: {
          id: userId,
          username: 'test',
          displayName: null,
          avatarUrl: null,
        },
        message: null,
      });

      const result = await service.createTestNotification(userId, type);

      expect(result).toBeDefined();
      expect(result.type).toBe(type);
    });
  });

  describe('clearUserNotificationData', () => {
    it('should delete all notification data for the user', async () => {
      const userId = 'user-1';

      mockDatabase.notification.deleteMany.mockResolvedValue({ count: 5 });
      mockDatabase.userNotificationSettings.deleteMany.mockResolvedValue({
        count: 1,
      });
      mockDatabase.channelNotificationOverride.deleteMany.mockResolvedValue({
        count: 3,
      });

      const result = await service.clearUserNotificationData(userId);

      expect(result).toEqual({
        notificationsDeleted: 5,
        settingsDeleted: 1,
        overridesDeleted: 3,
      });

      expect(mockDatabase.notification.deleteMany).toHaveBeenCalledWith({
        where: { userId },
      });
      expect(
        mockDatabase.userNotificationSettings.deleteMany,
      ).toHaveBeenCalledWith({
        where: { userId },
      });
      expect(
        mockDatabase.channelNotificationOverride.deleteMany,
      ).toHaveBeenCalledWith({
        where: { userId },
      });
    });

    it('should return zeros when no data exists', async () => {
      const userId = 'user-1';

      mockDatabase.notification.deleteMany.mockResolvedValue({ count: 0 });
      mockDatabase.userNotificationSettings.deleteMany.mockResolvedValue({
        count: 0,
      });
      mockDatabase.channelNotificationOverride.deleteMany.mockResolvedValue({
        count: 0,
      });

      const result = await service.clearUserNotificationData(userId);

      expect(result).toEqual({
        notificationsDeleted: 0,
        settingsDeleted: 0,
        overridesDeleted: 0,
      });
    });
  });

  describe('a thread reply in the queued fan-out', () => {
    const reply = (over: Record<string, unknown> = {}) =>
      ({
        id: 'reply-1',
        channelId: null,
        directMessageGroupId: 'dm-1',
        authorId: 'author-1',
        parentMessageId: 'parent-1',
        deletedAt: null,
        spans: [],
        ...over,
      }) as never;

    it('never notifies the whole DM, only subscribers', async () => {
      mockDatabase.threadSubscriber.findMany.mockResolvedValue([]);

      await service.processMessageForNotifications(reply());

      expect(
        mockDatabase.directMessageGroupMember.findMany,
      ).not.toHaveBeenCalled();
      expect(mockDatabase.notification.create).not.toHaveBeenCalled();
    });

    it('never notifies the "all" level members of a channel', async () => {
      mockDatabase.threadSubscriber.findMany.mockResolvedValue([]);

      await service.processMessageForNotifications(
        reply({ channelId: 'channel-1', directMessageGroupId: null }),
      );

      expect(channelAccessService.viewerUserIds).not.toHaveBeenCalled();
      expect(mockDatabase.notification.createMany).not.toHaveBeenCalled();
    });

    it('lets errors through, so the job is retried', async () => {
      mockDatabase.threadSubscriber.findMany.mockRejectedValue(
        new Error('database down'),
      );

      await expect(
        service.processMessageForNotifications(reply()),
      ).rejects.toThrow('database down');
    });
  });

  describe('cheap visibility checks for mentions and thread replies', () => {
    it('checks @user mentions with filterViewers on just the mentioned ids, without loading all viewers', async () => {
      channelAccessService.filterViewers.mockResolvedValue([]);
      // A large public channel: the channel-message pass skips on the count
      channelAccessService.isVisibleToWholeCommunity.mockResolvedValue(true);
      mockDatabase.channel.findUnique.mockResolvedValue({ communityId: 'c1' });
      mockDatabase.membership.count.mockResolvedValue(1_000_000);
      const message = {
        id: 'msg-cheap',
        channelId: 'channel-1',
        directMessageGroupId: null,
        authorId: 'author-1',
        deletedAt: null,
        spans: [
          {
            type: 'USER_MENTION',
            userId: 'user-1',
            specialKind: null,
            aliasId: null,
          },
          {
            type: 'USER_MENTION',
            userId: 'user-2',
            specialKind: null,
            aliasId: null,
          },
        ],
      } as never;

      await service.processMessageForNotifications(message);

      expect(channelAccessService.filterViewers).toHaveBeenCalledWith(
        'channel-1',
        ['user-1', 'user-2'],
      );
      expect(channelAccessService.viewerUserIds).not.toHaveBeenCalled();
    });

    it('drops channel thread subscribers who blocked the reply author', async () => {
      mockDatabase.threadSubscriber.findMany.mockResolvedValue([
        { userId: 'subscriber-1' },
        { userId: 'subscriber-2' },
      ]);
      channelAccessService.filterViewers.mockResolvedValue([
        'subscriber-1',
        'subscriber-2',
      ]);
      mockDatabase.userBlock.findMany.mockResolvedValue([
        { blockerId: 'subscriber-1' },
      ]);
      const notify = jest
        .spyOn(service as any, 'createNotificationIfAllowed')
        .mockResolvedValue(undefined);

      await service.processMessageForNotifications({
        id: 'reply-1',
        channelId: 'channel-1',
        directMessageGroupId: null,
        authorId: 'author-1',
        parentMessageId: 'parent-1',
        deletedAt: null,
        spans: [],
      } as never);

      expect(mockDatabase.userBlock.findMany).toHaveBeenCalledWith({
        where: {
          blockedId: 'author-1',
          blockerId: { in: ['subscriber-1', 'subscriber-2'] },
        },
        select: { blockerId: true },
      });
      expect(notify.mock.calls.map((call) => call[0])).toEqual([
        'subscriber-2',
      ]);
    });

    it('checks thread-reply subscribers with filterViewers', async () => {
      mockDatabase.threadSubscriber.findMany.mockResolvedValue([
        { userId: 'subscriber-1' },
        { userId: 'subscriber-2' },
      ]);
      channelAccessService.filterViewers.mockResolvedValue([]);

      await service.processMessageForNotifications({
        id: 'reply-1',
        channelId: 'channel-1',
        directMessageGroupId: null,
        authorId: 'author-1',
        parentMessageId: 'parent-1',
        deletedAt: null,
        spans: [],
      } as never);

      expect(channelAccessService.filterViewers).toHaveBeenCalledWith(
        'channel-1',
        ['subscriber-1', 'subscriber-2'],
      );
      expect(channelAccessService.viewerUserIds).not.toHaveBeenCalled();
    });
  });

  describe('push text and bidi controls', () => {
    const base = {
      type: NotificationType.CHANNEL_MESSAGE,
      author: { username: 'u', displayName: 'Jo\u202Ehn' },
      channel: { name: 'gen\u2066eral' },
      message: { spans: [{ text: 'hi\u202E there' }] },
    };

    it('drops bidi controls from the name parts and the text of the body', () => {
      const body = (service as any).formatPushBody(base);
      expect(body).toBe('John: hi there');
    });

    it('drops them from the title (channel and author names)', () => {
      expect((service as any).formatPushTitle(base)).toBe('#general');
      expect(
        (service as any).formatPushTitle({
          ...base,
          type: NotificationType.DIRECT_MESSAGE,
        }),
      ).toBe('Message from John');
    });

    it('formats a SPECIAL_MENTION push body with and without text', () => {
      expect(
        (service as any).formatPushBody({
          ...base,
          type: NotificationType.SPECIAL_MENTION,
        }),
      ).toBe('John: hi there');
      expect(
        (service as any).formatPushBody({
          ...base,
          type: NotificationType.SPECIAL_MENTION,
          message: { spans: [] },
        }),
      ).toBe('John mentioned everyone');
    });
  });

  describe('a message the recipient has already read', () => {
    const message = {
      id: 'msg-1',
      channelId: 'channel-1',
      directMessageGroupId: null,
      sentAt: new Date('2026-01-01T00:00:00Z'),
    };

    it('creates the notification read and sends no push', async () => {
      pushNotificationsService.isEnabled.mockReturnValue(true);
      mockDatabase.notification.create.mockResolvedValue(
        NotificationFactory.build({ read: false }),
      );
      mockDatabase.readReceipt.findMany.mockResolvedValue([
        { userId: 'target-user' },
      ]);

      const created = await service.createNotification(
        {
          userId: 'target-user',
          type: NotificationType.USER_MENTION,
          messageId: 'msg-1',
          channelId: 'channel-1',
          authorId: 'author-1',
        },
        message,
      );
      await new Promise(setImmediate);

      expect(created.read).toBe(true);
      expect(pushNotificationsService.sendToUser).not.toHaveBeenCalled();
      expect(mockDatabase.readReceipt.findMany).toHaveBeenCalledWith(
        expect.objectContaining({
          where: {
            userId: { in: ['target-user'] },
            channelId: 'channel-1',
            OR: [
              { lastReadMessageId: message.id },
              { lastReadMessage: { sentAt: { gt: message.sentAt } } },
            ],
          },
        }),
      );
    });
  });
});

describe('pushUrgency', () => {
  it.each([
    [NotificationType.DIRECT_MESSAGE, 'high'],
    [NotificationType.USER_MENTION, 'high'],
    [NotificationType.SPECIAL_MENTION, 'high'],
    [NotificationType.THREAD_REPLY, 'high'],
    [NotificationType.CHANNEL_MESSAGE, 'normal'],
  ])('%s is %s', (type, urgency) => {
    expect(pushUrgency(type)).toBe(urgency);
  });
});
