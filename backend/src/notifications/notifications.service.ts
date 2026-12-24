import { stripBidiControls } from '@/common/utils/bidi.utils';
import { toSpanDto } from '@/messages/message.mapper';
import {
  Injectable,
  Logger,
  NotFoundException,
  forwardRef,
  Inject,
} from '@nestjs/common';
import { ConfigService } from '@nestjs/config';
import { ChannelAccessService } from '@/roles/channel-access.service';
import { PermissionsService } from '@/roles/permissions.service';
import { DatabaseService } from '@/database/database.service';
import {
  Message,
  MessageSpan,
  SpanType,
  NotificationType,
  Notification,
  UserNotificationSettings,
  ChannelNotificationOverride,
  Prisma,
} from '@prisma/client';
import { CreateNotificationDto } from './dto/create-notification.dto';
import { UpdateNotificationSettingsDto } from './dto/update-notification-settings.dto';
import { UpdateChannelOverrideDto } from './dto/update-channel-override.dto';
import { NotificationQueryDto } from './dto/notification-query.dto';
import { NotificationsGateway } from './notifications.gateway';
import { NotificationReadPushService } from './notification-read-push.service';
import {
  PushNotificationsService,
  type PushUrgency,
} from '@/push-notifications/push-notifications.service';
import { PresenceService } from '@/presence/presence.service';
import { flattenSpansToDisplayText } from '@/common/utils/text.utils';
import { NOTIFICATION_MESSAGE_NOT_REMOVED } from '@/common/utils/removed-message.utils';
import { isDndActive } from './dnd.util';
import { clampLimit } from '@/common/utils/clamp-limit.util';

/** Full includes for a freshly-created Notification, matching createNotification()'s shape. */
const NOTIFICATION_INCLUDE = {
  author: {
    select: {
      id: true,
      username: true,
      displayName: true,
      avatarUrl: true,
    },
  },
  message: {
    select: {
      id: true,
      spans: true,
      channelId: true,
      directMessageGroupId: true,
    },
  },
  channel: {
    select: {
      id: true,
      name: true,
      communityId: true,
    },
  },
  // A DM's name and whether it is a group, for native conversation-style
  // push notifications.
  directMessageGroup: {
    select: {
      isGroup: true,
      name: true,
    },
  },
} as const;

/**
 * RFC 8030 urgency for a notification's push: what is addressed to the user
 * (a DM, a mention, a reply to their thread) is `high`, so a push service or
 * a phone in Doze delivers it at once; a channel message is `normal`.
 */
export function pushUrgency(type: NotificationType): PushUrgency {
  return type === NotificationType.CHANNEL_MESSAGE ? 'normal' : 'high';
}

/** The where-clause fragment from NotificationsService.accessFilter. */
export type NotificationAccess = Awaited<
  ReturnType<NotificationsService['accessFilter']>
>;

/**
 * What reading a channel marks read, outside its threads: a thread reply is not
 * in the channel's timeline.
 */
const CHANNEL_READ_TYPES: NotificationType[] = [
  NotificationType.USER_MENTION,
  NotificationType.SPECIAL_MENTION,
  NotificationType.CHANNEL_MESSAGE,
];

/** What is needed of a notification that is about to be deleted. */
export const REMOVED_NOTIFICATION_SELECT = {
  id: true,
  userId: true,
  channelId: true,
  directMessageGroupId: true,
  read: true,
  dismissed: true,
  createdAt: true,
} satisfies Prisma.NotificationSelect;

export type RemovedNotification = Prisma.NotificationGetPayload<{
  select: typeof REMOVED_NOTIFICATION_SELECT;
}>;

@Injectable()
export class NotificationsService {
  private readonly logger = new Logger(NotificationsService.name);

  constructor(
    private readonly databaseService: DatabaseService,
    @Inject(forwardRef(() => NotificationsGateway))
    private readonly notificationsGateway: NotificationsGateway,
    private readonly pushNotificationsService: PushNotificationsService,
    private readonly notificationReadPushService: NotificationReadPushService,
    private readonly presenceService: PresenceService,
    private readonly configService: ConfigService,
    private readonly channelAccessService: ChannelAccessService,
    private readonly permissionsService: PermissionsService,
  ) {}

  /**
   * Process a message to detect mentions and create notifications
   * This is the main entry point called after a message is created
   */
  async processMessageForNotifications(
    message: Message & {
      spans: Pick<MessageSpan, 'type' | 'userId' | 'specialKind' | 'aliasId'>[];
    },
  ): Promise<void> {
    // Don't create notifications for deleted messages
    if (message.deletedAt) {
      return;
    }

    // NOTE: this method used to swallow all errors here (notification
    // failures "shouldn't break message sending"). That reasoning applied
    // when this was invoked fire-and-forget from the request path. It is
    // now called from NotificationsFanoutProcessor (a BullMQ job) — the
    // request path already returned once the job was enqueued, so letting
    // errors propagate here is what lets BullMQ retry the job instead of
    // silently losing the fan-out.
    const mentionedUserIds = new Set<string>();
    // Personal and alias mentions win over @here/@channel for the same user.
    const directlyMentioned = new Set<string>();

    // Only users who can see the channel may be notified about it
    // (ChannelAccessService): no names or content of hidden channels leak
    // through mentions. Computed lazily, at most once: plain messages in
    // large public channels never need it (see the threshold guard).
    const viewers = this.lazyViewers(message.channelId);

    // Extract mentioned users from spans
    for (const span of message.spans) {
      if (span.type === SpanType.USER_MENTION && span.userId) {
        mentionedUserIds.add(span.userId);
        directlyMentioned.add(span.userId);
      }

      // Handle @here and @channel special mentions
      if (span.type === SpanType.SPECIAL_MENTION) {
        const users = await this.getSpecialMentionUsers(
          message.channelId ? await viewers() : null,
          span.specialKind,
        );
        users.forEach((userId) => mentionedUserIds.add(userId));
      }

      // Handle alias group mentions
      if (span.type === SpanType.ALIAS_MENTION && span.aliasId) {
        const aliasMembers = await this.getAliasMentionUsers(span.aliasId);
        aliasMembers.forEach((userId) => {
          mentionedUserIds.add(userId);
          directlyMentioned.add(userId);
        });
      }
    }

    // Remove the author from mentioned users (don't notify yourself)
    if (message.authorId) {
      mentionedUserIds.delete(message.authorId);
    }

    if (message.channelId && mentionedUserIds.size > 0) {
      // Cheap for public channels: only the mentioned ids are looked up
      const allowed = new Set(
        await this.channelAccessService.filterViewers(message.channelId, [
          ...mentionedUserIds,
        ]),
      );
      for (const userId of mentionedUserIds) {
        if (!allowed.has(userId)) mentionedUserIds.delete(userId);
      }
    }

    if (message.directMessageGroupId && mentionedUserIds.size > 0) {
      // A DM's mentions only reach its own members, and not those who blocked
      // the author (a block doesn't stop a group DM, its notifications do)
      const allowed = new Set(
        await this.dmRecipients(message, [...mentionedUserIds]),
      );
      for (const userId of mentionedUserIds) {
        if (!allowed.has(userId)) mentionedUserIds.delete(userId);
      }
    }

    // Create notifications for mentioned users. A mention goes first, so it
    // wins over the thread reply notification below.
    const mentionPromises = Array.from(mentionedUserIds).map((userId) =>
      this.createNotificationIfAllowed(
        userId,
        !message.channelId
          ? NotificationType.DIRECT_MESSAGE
          : directlyMentioned.has(userId)
            ? NotificationType.USER_MENTION
            : NotificationType.SPECIAL_MENTION,
        message,
      ),
    );

    await Promise.all(mentionPromises);

    // A thread reply tells those mentioned and the thread's subscribers, never
    // the whole DM or everyone on the "all" level.
    if (message.parentMessageId) {
      await this.createThreadReplyNotifications(
        message,
        message.parentMessageId,
      );
      return;
    }

    // Handle DM notifications for all DM members (excluding already-notified via mentions)
    if (message.directMessageGroupId) {
      await this.createDMNotifications(message, mentionedUserIds);
    }

    // Handle CHANNEL_MESSAGE notifications for users with "all" notification level
    if (message.channelId) {
      await this.createChannelMessageNotifications(
        message,
        mentionedUserIds,
        viewers,
      );
    }
  }

  /**
   * Which of `userIds` may be notified about a DM message: members of its
   * group who haven't blocked its author.
   */
  private async dmRecipients(
    message: Pick<Message, 'directMessageGroupId' | 'authorId'>,
    userIds: string[],
  ): Promise<string[]> {
    if (!message.directMessageGroupId || userIds.length === 0) return [];
    const members =
      await this.databaseService.directMessageGroupMember.findMany({
        where: {
          groupId: message.directMessageGroupId,
          userId: { in: userIds },
        },
        select: { userId: true },
      });
    if (!message.authorId) return members.map((m) => m.userId);

    return this.withoutBlockersOf(
      message.authorId,
      members.map((m) => m.userId),
    );
  }

  /** `userIds` without those who blocked `authorId`. */
  private async withoutBlockersOf(
    authorId: string,
    userIds: string[],
  ): Promise<string[]> {
    const blockers = await this.databaseService.userBlock.findMany({
      where: { blockedId: authorId, blockerId: { in: userIds } },
      select: { blockerId: true },
    });
    const blocked = new Set(blockers.map((b) => b.blockerId));
    return userIds.filter((id) => !blocked.has(id));
  }

  /** Memoized ChannelAccessService.viewerUserIds for one message. */
  private lazyViewers(channelId: string | null): () => Promise<string[]> {
    let pending: Promise<string[]> | null = null;
    return () => {
      if (!channelId) return Promise.resolve([]);
      pending ??= this.channelAccessService.viewerUserIds(channelId);
      return pending;
    };
  }

  /**
   * Get users for alias group mentions
   */
  private async getAliasMentionUsers(aliasGroupId: string): Promise<string[]> {
    const members = await this.databaseService.aliasGroupMember.findMany({
      where: { aliasGroupId },
      select: { userId: true },
    });
    return members.map((m) => m.userId);
  }

  /**
   * Get users for special mentions (@here, @channel): the channel's viewers
   * (ChannelAccessService), and for @here only those online.
   */
  private async getSpecialMentionUsers(
    channelViewers: string[] | null,
    specialKind: string | null,
  ): Promise<string[]> {
    if (!channelViewers || channelViewers.length === 0) return [];

    if (specialKind === 'channel') {
      return channelViewers;
    }

    if (specialKind === 'here') {
      const online = await this.presenceService.areOnline(channelViewers);
      return channelViewers.filter((id) => online[id]);
    }

    return [];
  }

  /**
   * Create DM notifications for all members except author and already-notified users
   */
  private async createDMNotifications(
    message: Message,
    alreadyNotifiedUserIds = new Set<string>(),
  ): Promise<void> {
    if (!message.directMessageGroupId) return;

    const members =
      await this.databaseService.directMessageGroupMember.findMany({
        where: { groupId: message.directMessageGroupId },
        select: { userId: true },
      });

    const recipients = await this.dmRecipients(
      message,
      members
        .filter(
          (m) =>
            m.userId !== message.authorId &&
            !alreadyNotifiedUserIds.has(m.userId),
        )
        .map((m) => m.userId),
    );

    const notificationPromises = recipients.map((userId) =>
      this.createNotificationIfAllowed(
        userId,
        NotificationType.DIRECT_MESSAGE,
        message,
      ),
    );

    await Promise.all(notificationPromises);
  }

  /**
   * Max community size for CHANNEL_MESSAGE notifications.
   * Skipped for larger communities to avoid performance issues on self-hosted instances.
   * Configurable via CHANNEL_MESSAGE_MEMBER_THRESHOLD (default 5000).
   */
  private getChannelMessageMemberThreshold(): number {
    const raw = this.configService.get<string>(
      'CHANNEL_MESSAGE_MEMBER_THRESHOLD',
    );
    if (!raw) return 5000;

    const parsed = parseInt(raw, 10);
    if (!Number.isFinite(parsed) || parsed <= 0) {
      // Explicit but invalid (e.g. "0", negative, non-numeric) — treat as a
      // misconfiguration and fall back loudly rather than silently.
      this.logger.warn(
        `Invalid CHANNEL_MESSAGE_MEMBER_THRESHOLD="${raw}" (must be a positive number) — falling back to default threshold 5000`,
      );
      return 5000;
    }
    return parsed;
  }

  /**
   * The schema default for UserNotificationSettings.defaultChannelLevel —
   * used below as the in-memory default for members who have no settings
   * row, instead of reading (and create-on-read auto-creating) one per
   * member the way getUserSettings()/shouldNotify() do.
   */
  private static readonly DEFAULT_CHANNEL_LEVEL = 'mentions';

  /**
   * Create CHANNEL_MESSAGE notifications for users with "all" notification
   * level, batched to avoid the O(recipients) query fan-out of calling
   * shouldNotify()/createNotification() per member:
   *
   *   1. ONE userNotificationSettings.findMany() for all eligible members
   *      (in-memory default applied for members with no settings row — no
   *      create-on-read here, unlike getUserSettings()).
   *   2. ONE channelNotificationOverride.findMany() for the same members.
   *   3. Compute the allowed set in memory. For this call site
   *      (channelId set, directMessageGroupId null, type ===
   *      CHANNEL_MESSAGE always) shouldNotify()'s rules collapse to: allow
   *      iff the resolved level (override ?? defaultChannelLevel) === 'all'
   *      — the DM gate and THREAD_REPLY bypass branches never apply here,
   *      and 'none'/'mentions' both resolve to false for this type, so
   *      checking for 'all' exactly reproduces shouldNotify()'s result.
   *   4. ONE notification.createMany() for the allowed set.
   *   5. ONE notification.findMany() over the just-created rows (matching
   *      createNotification()'s include shape) to emit the WS event and
   *      send push notifications per recipient — unchanged from before.
   *
   * Retry idempotency: this method is invoked from a BullMQ job
   * (NotificationsFanoutProcessor) whose errors propagate so the queue
   * retries the whole job on failure. A prior attempt may have already run
   * createMany for some of these recipients before failing later (e.g. a
   * push/WS-side error, or a later throw in the same job for the
   * mention/DM notifications). Re-running from the top must not re-create
   * rows for recipients who already have one — see the
   * notification.findMany() existing-check below, which excludes them from
   * BOTH createMany AND the post-create WS/push emission by keeping them
   * out of `eligibleUserIds` entirely.
   */
  private async createChannelMessageNotifications(
    message: Message,
    alreadyNotifiedUserIds: Set<string>,
    viewers: () => Promise<string[]>,
  ): Promise<void> {
    if (!message.channelId) return;
    // Notification.authorId is required — matches createNotificationIfAllowed's
    // `!message.authorId` guard (e.g. webhook-posted messages have no author).
    if (!message.authorId) return;

    const channelId = message.channelId;
    const authorId = message.authorId;

    // Performance guard (cheap path first, as before): a channel the whole
    // community sees is skipped on the member count alone, without
    // computing viewers; restricted channels are judged by their viewers.
    const threshold = this.getChannelMessageMemberThreshold();
    if (await this.channelAccessService.isVisibleToWholeCommunity(channelId)) {
      const channel = await this.databaseService.channel.findUnique({
        where: { id: channelId },
        select: { communityId: true },
      });
      const memberCount = channel
        ? await this.databaseService.membership.count({
            where: { communityId: channel.communityId },
          })
        : 0;
      if (memberCount > threshold) {
        this.logger.warn(
          `Skipping CHANNEL_MESSAGE notifications for channel ${channelId}: community has ${memberCount} members (threshold: ${threshold})`,
        );
        return;
      }
    }

    // Eligible users: the channel's viewers (ChannelAccessService)
    const userIds = await viewers();
    if (userIds.length > threshold) {
      this.logger.warn(
        `Skipping CHANNEL_MESSAGE notifications for channel ${channelId}: ${userIds.length} viewers (threshold: ${threshold})`,
      );
      return;
    }

    // Filter out author and already-notified users
    let eligibleUserIds = userIds.filter(
      (userId) =>
        userId !== message.authorId && !alreadyNotifiedUserIds.has(userId),
    );

    if (eligibleUserIds.length === 0) return;

    // Retry idempotency: exclude anyone who already has a notification for
    // this message from a prior (partial) attempt at this same BullMQ job,
    // whatever its type (a @here mention, then offline, would otherwise be
    // notified twice). This runs against the CURRENT recipient list on every
    // attempt, not just the in-run mention/DM dedupe above.
    const alreadyCreated = await this.databaseService.notification.findMany({
      where: {
        messageId: message.id,
        userId: { in: eligibleUserIds },
      },
      select: { userId: true },
    });
    if (alreadyCreated.length > 0) {
      const alreadyCreatedUserIds = new Set(
        alreadyCreated.map((n) => n.userId),
      );
      eligibleUserIds = eligibleUserIds.filter(
        (userId) => !alreadyCreatedUserIds.has(userId),
      );
    }

    if (eligibleUserIds.length === 0) return;

    // ONE query for settings across all eligible recipients (no create-on-read).
    const settingsRows =
      await this.databaseService.userNotificationSettings.findMany({
        where: { userId: { in: eligibleUserIds } },
        select: { userId: true, defaultChannelLevel: true },
      });
    const defaultLevelByUser = new Map(
      settingsRows.map((s) => [s.userId, s.defaultChannelLevel]),
    );

    // ONE query for channel-specific overrides across all eligible recipients.
    const overrideRows =
      await this.databaseService.channelNotificationOverride.findMany({
        where: { channelId, userId: { in: eligibleUserIds } },
        select: { userId: true, level: true },
      });
    const overrideLevelByUser = new Map(
      overrideRows.map((o) => [o.userId, o.level]),
    );

    const allowedUserIds = eligibleUserIds.filter((userId) => {
      const defaultLevel =
        defaultLevelByUser.get(userId) ??
        NotificationsService.DEFAULT_CHANNEL_LEVEL;
      const level = overrideLevelByUser.get(userId) ?? defaultLevel;
      return level === 'all';
    });

    if (allowedUserIds.length === 0) return;

    await this.databaseService.notification.createMany({
      data: allowedUserIds.map((userId) => ({
        userId,
        type: NotificationType.CHANNEL_MESSAGE,
        messageId: message.id,
        channelId,
        directMessageGroupId: message.directMessageGroupId ?? undefined,
        authorId,
      })),
    });

    // Already read before this job ran: created read, and not pushed. Asked
    // after the insert, so that a read that lands in between is caught either
    // here or by its own markContextNotificationsAsRead.
    if (!message.parentMessageId) {
      const readers = await this.readersOf(message, allowedUserIds);
      if (readers.length > 0) {
        await this.databaseService.notification.updateMany({
          where: {
            userId: { in: readers },
            read: false,
            messageId: message.id,
          },
          data: { read: true },
        });
      }
    }

    // ONE follow-up query to get full records for WS emit + push, mirroring
    // createNotification()'s include shape.
    const createdNotifications =
      await this.databaseService.notification.findMany({
        where: {
          messageId: message.id,
          type: NotificationType.CHANNEL_MESSAGE,
          userId: { in: allowedUserIds },
        },
        include: NOTIFICATION_INCLUDE,
      });

    for (const notification of createdNotifications) {
      this.notificationsGateway.emitNotificationToUser(
        notification.userId,
        notification,
      );

      if (notification.read) continue;
      this.sendPushNotification(notification.userId, notification).catch(
        (error) => {
          this.logger.error(
            `Failed to send push notification to user ${notification.userId}:`,
            error,
          );
        },
      );
    }
  }

  /**
   * Which of `userIds` have read this message: their channel or DM position is
   * on it or on a later one. Another message of the same millisecond doesn't
   * count.
   */
  private async readersOf(
    message: Pick<
      Message,
      'id' | 'channelId' | 'directMessageGroupId' | 'sentAt'
    >,
    userIds: string[],
  ): Promise<string[]> {
    const { channelId, directMessageGroupId, sentAt } = message;
    if (!channelId && !directMessageGroupId) return [];
    const receipts = await this.databaseService.readReceipt.findMany({
      where: {
        userId: { in: userIds },
        ...(channelId ? { channelId } : { directMessageGroupId }),
        OR: [
          { lastReadMessageId: message.id },
          { lastReadMessage: { sentAt: { gt: sentAt } } },
        ],
      },
      select: { userId: true },
    });
    return receipts.map((r) => r.userId);
  }

  /**
   * Create a notification if user's settings allow it, and the user has none
   * for this message yet: one message, at most one notification per person.
   *
   * Retry idempotency: called for mention, DM and thread reply recipients
   * from processMessageForNotifications, which is invoked from a BullMQ job
   * whose errors propagate for retry. A prior attempt at this job may have
   * already created a (userId, messageId) notification
   * before a later recipient in the same Promise.all() batch threw. There's
   * no unique DB constraint on (userId, messageId, type) to enforce this at
   * the database level (see schema.prisma Notification model), so this is a
   * check-then-insert rather than createMany+skipDuplicates. That's safe
   * without a transaction/lock: BullMQ's jobId dedupe (see
   * MessageDispatchService) guarantees only one worker processes a given
   * message's fan-out job at a time, so no concurrent duplicate job can
   * race this check.
   */
  private async createNotificationIfAllowed(
    userId: string,
    type: NotificationType,
    message: Message,
  ): Promise<Notification | null> {
    // Check if user should be notified based on settings
    const shouldNotify = await this.shouldNotify(
      userId,
      message.channelId,
      message.directMessageGroupId,
      type,
    );

    if (!shouldNotify || !message.authorId) {
      return null;
    }

    // Any type counts: a retry may reach this user by another route than the
    // failed attempt did (a @here mention, then offline), and a mentioned
    // thread subscriber already has the mention.
    const existing = await this.databaseService.notification.findFirst({
      where: { userId, messageId: message.id },
      select: { id: true },
    });
    if (existing) {
      return null;
    }

    return this.createNotification(
      {
        userId,
        type,
        messageId: message.id,
        channelId: message.channelId ?? undefined,
        directMessageGroupId: message.directMessageGroupId ?? undefined,
        authorId: message.authorId,
        // A mention written in a thread reply opens the thread (the reply is
        // not in the channel's timeline), like THREAD_REPLY notifications.
        parentMessageId: message.parentMessageId ?? undefined,
      },
      // Reading a channel or DM says nothing about its threads
      message.parentMessageId ? undefined : message,
    );
  }

  /**
   * Check if user should receive notification based on settings
   */
  async shouldNotify(
    userId: string,
    channelId: string | null,
    directMessageGroupId: string | null,
    type: NotificationType,
  ): Promise<boolean> {
    // Get user notification settings (creates default if missing)
    const settings = await this.getUserSettings(userId);

    // DND deliberately does NOT gate notification creation — it suppresses
    // delivery side effects only: push in sendPushNotification() (server)
    // and sounds/desktop notifications in useNotificationSideEffects (client).

    // Check DM notifications — applies to both DIRECT_MESSAGE and THREAD_REPLY in DM context
    if (directMessageGroupId && !settings.dmNotifications) {
      return false;
    }

    // Check channel-specific settings. A muted channel is quiet in its threads
    // too, followed ones included (native core does the same).
    if (channelId) {
      const channelOverride = await this.getChannelOverride(userId, channelId);
      const level = channelOverride?.level ?? settings.defaultChannelLevel;

      if (level === 'none') {
        return false;
      }

      if (level === 'mentions' && type === NotificationType.CHANNEL_MESSAGE) {
        return false;
      }
    }

    return true;
  }

  /**
   * Create a notification record and emit WebSocket event. With
   * `readableMessage`, a recipient who has already read it gets the
   * notification read, and no push.
   */
  async createNotification(
    dto: CreateNotificationDto,
    readableMessage?: Pick<
      Message,
      'id' | 'channelId' | 'directMessageGroupId' | 'sentAt'
    >,
  ): Promise<Notification> {
    const notification = await this.databaseService.notification.create({
      data: {
        userId: dto.userId,
        type: dto.type,
        messageId: dto.messageId,
        channelId: dto.channelId,
        directMessageGroupId: dto.directMessageGroupId,
        authorId: dto.authorId,
        parentMessageId: dto.parentMessageId,
      },
      include: NOTIFICATION_INCLUDE,
    });

    // After the insert, so that a read that lands in between is caught either
    // here or by its own markContextNotificationsAsRead
    if (
      readableMessage &&
      (await this.readersOf(readableMessage, [dto.userId])).length > 0
    ) {
      await this.databaseService.notification.updateMany({
        where: { id: notification.id },
        data: { read: true },
      });
      notification.read = true;
    }

    // Emit WebSocket event to notify the user in real-time
    this.notificationsGateway.emitNotificationToUser(dto.userId, notification);

    // Send push notification (fire-and-forget to avoid blocking)
    if (!notification.read) {
      this.sendPushNotification(dto.userId, notification).catch((error) => {
        this.logger.error(
          `Failed to send push notification to user ${dto.userId}:`,
          error,
        );
      });
    }

    return notification;
  }

  /**
   * Send push notification to subscribed users.
   * Always sends when push is configured — the push subscription toggle
   * serves as the opt-in/out mechanism.
   */
  private async sendPushNotification(
    userId: string,
    notification: Notification & {
      author: {
        id: string;
        username: string;
        displayName: string | null;
        avatarUrl?: string | null;
      } | null;
      channel: { name: string; communityId: string } | null;
      directMessageGroup?: { isGroup: boolean; name: string | null } | null;
      message: { spans: { text?: string | null }[] } | null;
    },
  ): Promise<void> {
    try {
      // Check if push notifications are enabled
      if (!this.pushNotificationsService.isEnabled()) {
        return;
      }

      // Suppress push if user is actively using the app.
      // They already receive real-time WebSocket notifications + in-app desktop notifications.
      const isActive = await this.presenceService.isActive(userId);
      if (isActive) {
        this.logger.debug(
          `Suppressing push notification for active user ${userId}`,
        );
        return;
      }

      // Respect Do-Not-Disturb (manual toggle or scheduled window)
      const settings = await this.getUserSettings(userId);
      if (isDndActive(settings)) {
        this.logger.debug(
          `Suppressing push notification for user ${userId} (DND active)`,
        );
        return;
      }

      // Format notification for push
      const title = this.formatPushTitle(notification);
      const body = this.formatPushBody(notification);

      // Scoped action token authorizing the "Mark as read" push action
      // button (unauthenticated — the SW has no JWT). Omitted when
      // JWT_SECRET isn't configured.
      const markReadToken = this.pushNotificationsService.createActionToken(
        userId,
        notification.id,
      );

      const conversation = this.pushConversation(notification);

      const result = await this.pushNotificationsService.sendToUser(
        userId,
        {
          title,
          body,
          tag: notification.id, // Prevents duplicate notifications
          data: {
            // Who sent it and where, for native conversation-style notifications
            // (Android's MessagingStyle). Additive: older clients ignore them.
            ...this.pushSender(notification.author),
            ...conversation,
            notificationId: notification.id,
            channelId: notification.channelId,
            communityId: notification.channel?.communityId,
            directMessageGroupId: notification.directMessageGroupId,
            // What a tap opens: the message, and its thread for a reply
            messageId: notification.messageId,
            parentMessageId: notification.parentMessageId,
            type: notification.type,
            // Epoch ms; additive: older clients ignore it. Compared with a
            // read push's readUpTo to keep newer messages.
            sentAt: notification.createdAt.getTime(),
            ...(markReadToken ? { markReadToken } : {}),
          },
        },
        { urgency: pushUrgency(notification.type) },
      );

      // Only record conversations the push service actually delivered to.
      if (!result || result.sent > 0) {
        await this.notificationReadPushService.pushed(userId, {
          channelId: notification.channelId,
          directMessageGroupId: notification.directMessageGroupId,
        });
      }

      this.sendReadPush(userId, () =>
        this.notificationReadPushService.conversationRead(userId, {
          channelId: notification.channelId,
          directMessageGroupId: notification.directMessageGroupId,
        }),
      );

      this.logger.debug(`Push notification sent to user ${userId}`);
    } catch (error) {
      this.logger.error(
        `Failed to send push notification to user ${userId}:`,
        error,
      );
      // Don't throw - push failures shouldn't break notification creation
    }
  }

  /**
   * The sender's fields for a push payload's `data`: none when there is no author
   * (a webhook's message).
   */
  private pushSender(
    author: {
      id: string;
      username: string;
      displayName: string | null;
      avatarUrl?: string | null;
    } | null,
  ): Record<string, string> {
    if (!author) return {};
    return {
      authorId: author.id,
      authorUsername: stripBidiControls(author.username),
      ...(author.displayName
        ? { authorName: stripBidiControls(author.displayName) }
        : {}),
      ...(author.avatarUrl ? { authorAvatarFileId: author.avatarUrl } : {}),
    };
  }

  /**
   * The conversation's name and whether it is a group, for a push payload's
   * `data`: `#channel` for a channel; a group DM's own name, if it has one.
   */
  private pushConversation(notification: {
    channel: { name: string } | null;
    directMessageGroup?: { isGroup: boolean; name: string | null } | null;
  }): { conversationName?: string; isGroup: boolean } {
    if (notification.channel) {
      return {
        conversationName: `#${stripBidiControls(notification.channel.name)}`,
        isGroup: true,
      };
    }
    const group = notification.directMessageGroup;
    return {
      ...(group?.name
        ? { conversationName: stripBidiControls(group.name) }
        : {}),
      isGroup: group?.isGroup ?? false,
    };
  }

  /**
   * Format push notification title
   */
  private formatPushTitle(
    notification: Notification & {
      author: { username: string; displayName: string | null } | null;
      channel: { name: string } | null;
    },
  ): string {
    const authorName = stripBidiControls(
      notification.author?.displayName ||
        notification.author?.username ||
        'Someone',
    );

    if (notification.type === NotificationType.DIRECT_MESSAGE) {
      return `Message from ${authorName}`;
    }

    if (notification.channel) {
      return `#${stripBidiControls(notification.channel.name)}`;
    }

    return 'New notification';
  }

  /**
   * Format push notification body
   */
  private formatPushBody(
    notification: Notification & {
      author: { username: string; displayName: string | null } | null;
      message: { spans: { text?: string | null }[] } | null;
    },
  ): string {
    const authorName = stripBidiControls(
      notification.author?.displayName ||
        notification.author?.username ||
        'Someone',
    );

    const MAX_BODY_LENGTH = 100;
    // Bidi controls are dropped here, not in the shared flattening helper:
    // link-preview address extraction reads the same text as stored.
    const flattened = notification.message?.spans
      ? flattenSpansToDisplayText(notification.message.spans)
      : undefined;
    const rawText = flattened ? stripBidiControls(flattened) : undefined;
    const messageText =
      rawText && rawText.length > MAX_BODY_LENGTH
        ? rawText.slice(0, MAX_BODY_LENGTH) + '...'
        : rawText;

    switch (notification.type) {
      case NotificationType.USER_MENTION:
        return messageText
          ? `${authorName}: ${messageText}`
          : `${authorName} mentioned you`;
      case NotificationType.SPECIAL_MENTION:
        return messageText
          ? `${authorName}: ${messageText}`
          : `${authorName} mentioned everyone`;
      case NotificationType.DIRECT_MESSAGE:
        return messageText || 'New message';
      case NotificationType.CHANNEL_MESSAGE:
        return messageText
          ? `${authorName}: ${messageText}`
          : `${authorName} sent a message`;
      case NotificationType.THREAD_REPLY:
        return messageText
          ? `${authorName}: ${messageText}`
          : `${authorName} replied to a thread`;
      default:
        return 'You have a new notification';
    }
  }

  /**
   * Filter shared by a notifications page, its total count and the unread
   * count, so they can never drift apart. Only notifications the reader can
   * still see: channels they can view now (ChannelAccessService), DM groups
   * they belong to, and rows tied to neither.
   */
  private async notificationFilter(
    userId: string,
    unreadOnly?: boolean,
    includeDismissed = true,
    access?: NotificationAccess,
  ) {
    return {
      userId,
      ...(unreadOnly && { read: false }),
      ...(!includeDismissed && { dismissed: false }),
      ...(access ?? (await this.accessFilter(userId))),
      // The same rule as the unread and mention counts
      ...(unreadOnly && { AND: [NOTIFICATION_MESSAGE_NOT_REMOVED] }),
    };
  }

  /** Where-clause fragment limiting notifications to what the user can see. */
  async accessFilter(userId: string) {
    const [memberships, dmMemberships] = await Promise.all([
      this.databaseService.membership.findMany({
        where: { userId },
        select: { communityId: true },
      }),
      this.databaseService.directMessageGroupMember.findMany({
        where: { userId },
        select: { groupId: true },
      }),
    ]);
    const communityIds = (memberships ?? []).map((m) => m.communityId);
    const visibleChannelIds = communityIds.length
      ? await this.channelAccessService.visibleChannelIds(userId, communityIds)
      : [];
    return {
      OR: [
        { channelId: null, directMessageGroupId: null, messageId: null },
        { channelId: { in: visibleChannelIds } },
        {
          directMessageGroupId: {
            in: (dmMemberships ?? []).map((m) => m.groupId),
          },
        },
      ],
    };
  }

  /**
   * Get notifications for a user with pagination
   */
  async getUserNotifications(
    userId: string,
    query: NotificationQueryDto,
    access?: NotificationAccess,
  ) {
    const {
      unreadOnly,
      includeDismissed = true,
      limit = 50,
      offset = 0,
    } = query;
    // NotificationQueryDto already enforces @Max(100) at the validation
    // layer, but cap again here defensively in case this method is ever
    // called directly (bypassing the pipe).
    const cappedLimit = clampLimit(limit, 100);

    const notifications = await this.databaseService.notification.findMany({
      where: await this.notificationFilter(
        userId,
        unreadOnly,
        includeDismissed,
        access,
      ),
      orderBy: { createdAt: 'desc' },
      take: cappedLimit,
      skip: offset,
      include: {
        author: {
          select: {
            id: true,
            username: true,
            displayName: true,
            avatarUrl: true,
          },
        },
        message: {
          select: {
            id: true,
            spans: true,
            channelId: true,
            directMessageGroupId: true,
            deletedAt: true,
          },
        },
        channel: {
          select: {
            communityId: true,
            name: true,
          },
        },
      },
    });

    // The preview of a since-removed message follows the same visibility rule
    const canSeeRemoved = new Map<string, boolean>();
    return Promise.all(
      notifications.map(async (notification) => {
        if (!notification.message) return notification;
        const { deletedAt, ...row } = notification.message;
        const message = { ...row, spans: row.spans.map(toSpanDto) };
        if (!deletedAt) return { ...notification, message };

        let allowed = false;
        if (message.channelId) {
          const known = canSeeRemoved.get(message.channelId);
          allowed =
            known ??
            (await this.permissionsService.canSeeRemovedMessages(
              userId,
              message.channelId,
            ));
          canSeeRemoved.set(message.channelId, allowed);
        }
        return {
          ...notification,
          message: allowed ? message : { ...message, spans: [] },
        };
      }),
    );
  }

  /**
   * Count every notification matching the same filter as a page, ignoring
   * limit/offset. This is the `total` of the list response.
   */
  async countUserNotifications(
    userId: string,
    query: NotificationQueryDto,
    access?: NotificationAccess,
  ): Promise<number> {
    return this.databaseService.notification.count({
      where: await this.notificationFilter(
        userId,
        query.unreadOnly,
        query.includeDismissed ?? true,
        access,
      ),
    });
  }

  /**
   * Get unread notification count for user
   */
  async getUnreadCount(
    userId: string,
    access?: NotificationAccess,
  ): Promise<number> {
    return this.databaseService.notification.count({
      where: await this.notificationFilter(userId, true, false, access),
    });
  }

  /**
   * Mark a notification as read and emit WebSocket event
   */
  async markAsRead(
    notificationId: string,
    userId: string,
  ): Promise<Notification> {
    // Verify notification belongs to user
    const notification = await this.databaseService.notification.findFirst({
      where: {
        id: notificationId,
        userId,
        ...(await this.accessFilter(userId)),
      },
    });

    if (!notification) {
      throw new NotFoundException('Notification not found');
    }

    const updatedNotification = await this.databaseService.notification.update({
      where: { id: notificationId },
      data: { read: true },
    });

    // Emit WebSocket event to update other connected clients
    this.notificationsGateway.emitNotificationRead(userId, notificationId);

    if (!notification.read) {
      this.sendReadPush(userId, () =>
        this.notificationReadPushService.conversationRead(userId, {
          channelId: notification.channelId,
          directMessageGroupId: notification.directMessageGroupId,
        }),
      );
    }

    return updatedNotification;
  }

  /**
   * Mark the mention-type notifications of a channel or DM group as read, up to
   * the message that was read: one for a newer message stays unread. Those of
   * removed messages go too: there is nothing left to read. Called when a
   * user's read position moves, so that mentionCount stays consistent with it.
   */
  async markContextNotificationsAsRead(
    userId: string,
    context: {
      channelId?: string | null;
      directMessageGroupId?: string | null;
      lastReadMessageId: string;
    },
  ): Promise<number> {
    const { channelId, directMessageGroupId, lastReadMessageId } = context;
    if (!channelId && !directMessageGroupId) return 0;

    const mentionTypes: NotificationType[] = directMessageGroupId
      ? [
          NotificationType.USER_MENTION,
          NotificationType.SPECIAL_MENTION,
          NotificationType.DIRECT_MESSAGE,
        ]
      : CHANNEL_READ_TYPES;

    const lastRead = await this.databaseService.message.findUnique({
      where: { id: lastReadMessageId },
      select: { sentAt: true },
    });
    // Deleted meanwhile: the receipt is being moved to an older message
    if (!lastRead) return 0;

    const result = await this.databaseService.notification.updateMany({
      where: {
        userId,
        read: false,
        ...(channelId ? { channelId } : { directMessageGroupId }),
        type: { in: mentionTypes },
        OR: [
          { message: { deletedAt: { not: null } } },
          {
            parentMessageId: null,
            OR: [
              { messageId: null },
              { messageId: lastReadMessageId },
              { message: { sentAt: { lt: lastRead.sentAt } } },
            ],
          },
        ],
      },
      data: { read: true },
    });

    this.sendReadPush(userId, () =>
      this.notificationReadPushService.conversationRead(userId, {
        channelId,
        directMessageGroupId,
      }),
    );

    // Reading the channel/DM read its mentions too: the user's other devices
    // refetch their badge (nothing was read when the count is zero).
    if (result.count > 0) {
      if (channelId) {
        this.notificationsGateway.emitNotificationsRead(userId, {
          scope: 'channel',
          channelId,
        });
      } else if (directMessageGroupId) {
        this.notificationsGateway.emitNotificationsRead(userId, {
          scope: 'directMessage',
          directMessageGroupId,
        });
      }
    }

    return result.count;
  }

  /**
   * markContextNotificationsAsRead for many channels at once (marking a whole
   * community read): one update, then the same per-channel events for the
   * channels that had something unread. Read pushes go to the channels with a
   * notification shown on the phone, which includes one whose earlier read push
   * failed and has nothing unread now. Asked for by name, so it covers the
   * mentions in threads too. Otherwise each channel is read up to its position:
   * a mention that arrived after the positions moved stays unread.
   */
  async markChannelsNotificationsAsRead(
    userId: string,
    channelIds: string[],
  ): Promise<void> {
    const positions = await this.databaseService.readReceipt.findMany({
      where: { userId, channelId: { in: channelIds } },
      select: {
        channelId: true,
        lastReadMessageId: true,
        lastReadMessage: { select: { sentAt: true } },
      },
    });
    const rows = await this.databaseService.notification.updateManyAndReturn({
      where: {
        userId,
        read: false,
        channelId: { in: channelIds },
        type: { in: CHANNEL_READ_TYPES },
        OR: [
          { messageId: null },
          { parentMessageId: { not: null } },
          { message: { deletedAt: { not: null } } },
          ...positions.flatMap((position) => [
            { messageId: position.lastReadMessageId },
            {
              channelId: position.channelId,
              message: { sentAt: { lt: position.lastReadMessage.sentAt } },
            },
          ]),
        ],
      },
      data: { read: true },
      select: { channelId: true },
    });

    const affected = [...new Set(rows.map((r) => r.channelId!))];
    for (const channelId of affected) {
      this.notificationsGateway.emitNotificationsRead(userId, {
        scope: 'channel',
        channelId,
      });
    }

    // One at a time: each read push does its own queries
    this.sendReadPush(userId, async () => {
      const shown = await this.notificationReadPushService.shownChannelIds(
        userId,
        channelIds,
      );
      for (const channelId of shown) {
        await this.notificationReadPushService.conversationRead(userId, {
          channelId,
        });
      }
    });
  }

  /**
   * Mark all notifications as read for a user
   */
  async markAllAsRead(userId: string): Promise<{ count: number }> {
    const result = await this.databaseService.notification.updateMany({
      where: { userId, read: false },
      data: { read: true },
    });

    this.sendReadPush(userId, () =>
      this.notificationReadPushService.readAll(userId),
    );

    if (result.count > 0) {
      this.notificationsGateway.emitNotificationsRead(userId, { scope: 'all' });
    }

    return { count: result.count };
  }

  /**
   * Tells users about notifications that went with their deleted messages: a
   * NOTIFICATION_DISMISSED for each unread one, so their devices drop the row,
   * close the alert and count again, and a read push for what their phones
   * still show. Nothing for those already read or dismissed: a long thread
   * would send an event, and cost a refetch, per reply.
   */
  announceRemoved(removed: RemovedNotification[]): void {
    const pushes = new Map<string, RemovedNotification>();
    for (const row of removed) {
      if (row.read || row.dismissed) continue;
      this.notificationsGateway.emitNotificationDismissed(row.userId, row.id);
      // The newest per user and conversation covers the rest
      const key = `${row.userId}:${row.channelId ?? row.directMessageGroupId}`;
      const newest = pushes.get(key);
      if (!newest || newest.createdAt < row.createdAt) pushes.set(key, row);
    }

    // One at a time: a busy channel's message can have thousands of recipients
    void (async () => {
      for (const row of pushes.values()) {
        await this.notificationReadPushService.messagesDeleted(
          row.userId,
          row,
          row.createdAt,
        );
      }
    })().catch((error) =>
      this.logger.error('Failed to withdraw deleted notifications', error),
    );
  }

  /** Not awaited: a slow or failing push service never holds up a read. */
  private sendReadPush(userId: string, send: () => Promise<void>): void {
    void send().catch((error) =>
      this.logger.error(
        `Failed to send a notification read push for user ${userId}`,
        error,
      ),
    );
  }

  /**
   * Dismiss a notification
   */
  async dismissNotification(
    notificationId: string,
    userId: string,
  ): Promise<Notification> {
    const notification = await this.databaseService.notification.findFirst({
      where: { id: notificationId, userId },
    });

    if (!notification) {
      throw new NotFoundException('Notification not found');
    }

    const dismissed = await this.databaseService.notification.update({
      where: { id: notificationId },
      data: { dismissed: true },
    });

    // The list loses a row; dismissing an unread notification lowers the unread
    // count too, since that count leaves dismissed rows out.
    this.notificationsGateway.emitNotificationDismissed(userId, notificationId);

    return dismissed;
  }

  /**
   * Delete a notification
   */
  async deleteNotification(
    notificationId: string,
    userId: string,
  ): Promise<void> {
    const notification = await this.databaseService.notification.findFirst({
      where: { id: notificationId, userId },
    });

    if (!notification) {
      throw new NotFoundException('Notification not found');
    }

    await this.databaseService.notification.delete({
      where: { id: notificationId },
    });
  }

  /**
   * Get user notification settings (creates default if missing)
   */
  async getUserSettings(userId: string): Promise<UserNotificationSettings> {
    return this.databaseService.userNotificationSettings.upsert({
      where: { userId },
      create: { userId },
      update: {},
    });
  }

  /**
   * Update user notification settings
   */
  async updateUserSettings(
    userId: string,
    dto: UpdateNotificationSettingsDto,
  ): Promise<UserNotificationSettings> {
    // Ensure settings exist
    await this.getUserSettings(userId);

    const settings = await this.databaseService.userNotificationSettings.update(
      {
        where: { userId },
        data: dto,
      },
    );
    this.notificationsGateway.emitSettingsUpdated(userId, settings);
    return settings;
  }

  /**
   * All of the user's channel overrides, limited to channels they can still
   * see (so a channel that became hidden isn't revealed).
   */
  async getChannelOverrides(
    userId: string,
  ): Promise<ChannelNotificationOverride[]> {
    const memberships = await this.databaseService.membership.findMany({
      where: { userId },
      select: { communityId: true },
    });
    const channelIds = await this.channelAccessService.visibleChannelIds(
      userId,
      memberships.map((m) => m.communityId),
    );
    return this.databaseService.channelNotificationOverride.findMany({
      where: { userId, channelId: { in: channelIds } },
    });
  }

  /**
   * Get channel notification override for user
   */
  async getChannelOverride(
    userId: string,
    channelId: string,
  ): Promise<ChannelNotificationOverride | null> {
    return this.databaseService.channelNotificationOverride.findUnique({
      where: {
        userId_channelId: { userId, channelId },
      },
    });
  }

  /**
   * Set channel notification override
   */
  async setChannelOverride(
    userId: string,
    channelId: string,
    dto: UpdateChannelOverrideDto,
  ): Promise<ChannelNotificationOverride> {
    if (!(await this.channelAccessService.canViewChannel(userId, channelId))) {
      throw new NotFoundException('Channel not found');
    }
    const override =
      await this.databaseService.channelNotificationOverride.upsert({
        where: {
          userId_channelId: { userId, channelId },
        },
        update: {
          level: dto.level,
        },
        create: {
          userId,
          channelId,
          level: dto.level,
        },
      });
    this.notificationsGateway.emitChannelLevelUpdated(
      userId,
      channelId,
      override.level as 'all' | 'mentions' | 'none',
    );
    return override;
  }

  /**
   * Delete channel notification override
   */
  async deleteChannelOverride(
    userId: string,
    channelId: string,
  ): Promise<void> {
    await this.databaseService.channelNotificationOverride.deleteMany({
      where: { userId, channelId },
    });
    this.notificationsGateway.emitChannelLevelUpdated(userId, channelId, null);
  }

  /**
   * Notifies a thread's subscribers of a reply, except its author. Errors
   * propagate, so the queued job is retried.
   */
  private async createThreadReplyNotifications(
    reply: Message,
    parentMessageId: string,
  ): Promise<void> {
    if (!reply.authorId) return;

    const subscribers = await this.databaseService.threadSubscriber.findMany({
      where: {
        parentMessageId,
        userId: { not: reply.authorId },
      },
      select: { userId: true },
    });
    let userIds = subscribers.map((s) => s.userId);
    if (userIds.length === 0) return;

    // Channel threads: only subscribers who can still see the channel
    // (ChannelAccessService; a subscription can outlive access) and haven't
    // blocked the reply's author.
    if (reply.channelId) {
      const allowed = new Set(
        await this.channelAccessService.filterViewers(reply.channelId, userIds),
      );
      userIds = await this.withoutBlockersOf(
        reply.authorId,
        userIds.filter((id) => allowed.has(id)),
      );
    } else if (reply.directMessageGroupId) {
      // DM threads: only current members of the group who haven't blocked
      userIds = await this.dmRecipients(reply, userIds);
    }

    await Promise.all(
      userIds.map((userId) =>
        this.createNotificationIfAllowed(
          userId,
          NotificationType.THREAD_REPLY,
          reply,
        ),
      ),
    );
  }

  // ============================================================================
  // DEBUG METHODS (Admin only)
  // ============================================================================

  /**
   * Create a test notification for debugging purposes.
   * Bypasses normal message processing - creates a notification directly.
   */
  async createTestNotification(
    userId: string,
    type: NotificationType,
  ): Promise<Notification> {
    this.logger.debug(
      `Creating test notification for user ${userId}, type: ${type}`,
    );

    return this.createNotification({
      userId,
      type,
      authorId: userId, // Self-notification for testing
    });
  }

  /**
   * Clear all notification data for a user (debug/testing only).
   * Removes all notifications, settings, and channel overrides.
   */
  async clearUserNotificationData(userId: string): Promise<{
    notificationsDeleted: number;
    settingsDeleted: number;
    overridesDeleted: number;
  }> {
    this.logger.debug(`Clearing all notification data for user ${userId}`);

    const [notificationsResult, settingsResult, overridesResult] =
      await Promise.all([
        this.databaseService.notification.deleteMany({
          where: { userId },
        }),
        this.databaseService.userNotificationSettings.deleteMany({
          where: { userId },
        }),
        this.databaseService.channelNotificationOverride.deleteMany({
          where: { userId },
        }),
      ]);

    return {
      notificationsDeleted: notificationsResult.count,
      settingsDeleted: settingsResult.count,
      overridesDeleted: overridesResult.count,
    };
  }
}
