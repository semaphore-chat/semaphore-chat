import { Inject, Injectable, Logger } from '@nestjs/common';
import Redis from 'ioredis';
import {
  NOTIFICATION_READ_PUSH_VERSION,
  type NotificationReadPushPayload,
  type NotificationReadPushScope,
} from '@semaphore-chat/shared';
import { REDIS_CLIENT } from '@/redis/redis.constants';
import { PushNotificationsService } from '@/push-notifications/push-notifications.service';
import { DatabaseService } from '@/database/database.service';

/** How long a shown conversation is remembered. */
export const NOTIFICATION_READ_PUSH_SHOWN_TTL_SECONDS = 7 * 24 * 60 * 60;
/** As long as the pushes it withdraws may still be delivered. */
export const NOTIFICATION_READ_PUSH_TTL_SECONDS = 24 * 60 * 60;
/** Only the Android app understands a read push; browsers would show it. */
export const NOTIFICATION_READ_PUSH_USER_AGENT_PREFIX = 'Semaphore-Android/';

export interface NotificationReadPushContext {
  channelId?: string | null;
  directMessageGroupId?: string | null;
}

/**
 * Tells a user's Android devices to withdraw pushed notifications once the
 * conversation is read somewhere else (for example on the desktop).
 */
@Injectable()
export class NotificationReadPushService {
  private readonly logger = new Logger(NotificationReadPushService.name);

  constructor(
    @Inject(REDIS_CLIENT) private readonly redis: Redis,
    private readonly pushNotificationsService: PushNotificationsService,
    private readonly databaseService: DatabaseService,
  ) {}

  /** Remember that a conversation's notification was pushed to the user. */
  async pushed(
    userId: string,
    context: NotificationReadPushContext,
  ): Promise<void> {
    if (!this.pushNotificationsService.isEnabled()) return;
    const member = this.member(context);
    if (!member) return;

    try {
      await this.remember(userId, member);
    } catch (error) {
      this.logger.error(
        `Failed to record a shown notification push for user ${userId}`,
        error,
      );
    }
  }

  /**
   * Which of these channels have a pushed notification not yet withdrawn (one
   * Redis read), so a bulk read only runs conversationRead for those.
   */
  async shownChannelIds(
    userId: string,
    channelIds: string[],
  ): Promise<string[]> {
    if (!this.pushNotificationsService.isEnabled()) return [];
    const shown = new Set(await this.redis.smembers(this.shownKey(userId)));
    return channelIds.filter((channelId) =>
      shown.has(this.member({ channelId })!),
    );
  }

  /** Withdraw a conversation's pushed notifications once it is fully read. */
  async conversationRead(
    userId: string,
    context: NotificationReadPushContext,
  ): Promise<void> {
    if (!this.pushNotificationsService.isEnabled()) return;
    const member = this.member(context);
    if (!member) return;

    const conversation = context.channelId
      ? { channelId: context.channelId }
      : { directMessageGroupId: context.directMessageGroupId! };

    try {
      const newestRead = await this.databaseService.notification.findFirst({
        where: { userId, read: true, ...conversation },
        orderBy: { createdAt: 'desc' },
        select: { createdAt: true },
      });
      if (!newestRead) return;

      // Find then count: a notification created in between makes the count 1;
      // one created after the count is newer than readUpTo.
      const unread = await this.databaseService.notification.count({
        where: { userId, read: false, dismissed: false, ...conversation },
      });
      if (unread > 0) return;

      const removed = await this.redis.srem(this.shownKey(userId), member);
      if (removed !== 1) return;

      const result = await this.sendReadPush(userId, {
        scope: context.channelId ? 'channel' : 'directMessage',
        ...(context.channelId
          ? { channelId: context.channelId }
          : { directMessageGroupId: context.directMessageGroupId! }),
        readUpTo: newestRead.createdAt.getTime(),
      });
      if (result && result.failed > 0 && result.sent === 0) {
        await this.remember(userId, member);
      }
    } catch (error) {
      this.logger.error(
        `Failed to send a notification read push for user ${userId}`,
        error,
      );
    }
  }

  /**
   * Withdraw the pushed notifications of messages that were deleted, the
   * newest of them created at `upTo`. A read push takes everything up to a
   * time, so nothing is sent while an older notification is still unread.
   */
  async messagesDeleted(
    userId: string,
    context: NotificationReadPushContext,
    upTo: Date,
  ): Promise<void> {
    if (!this.pushNotificationsService.isEnabled()) return;
    const member = this.member(context);
    if (!member) return;

    const conversation = context.channelId
      ? { channelId: context.channelId }
      : { directMessageGroupId: context.directMessageGroupId! };

    try {
      const shown = await this.redis.smembers(this.shownKey(userId));
      if (!shown.includes(member)) return;

      const unread = { userId, read: false, dismissed: false, ...conversation };
      const older = await this.databaseService.notification.count({
        where: { ...unread, createdAt: { lte: upTo } },
      });
      if (older > 0) return;

      // Newer unread ones stay shown, for a later read to withdraw
      const newer = await this.databaseService.notification.count({
        where: unread,
      });
      if (newer === 0) await this.redis.srem(this.shownKey(userId), member);

      const result = await this.sendReadPush(userId, {
        scope: context.channelId ? 'channel' : 'directMessage',
        ...conversation,
        readUpTo: upTo.getTime(),
      });
      if (result && result.failed > 0 && result.sent === 0) {
        await this.remember(userId, member);
      }
    } catch (error) {
      this.logger.error(
        `Failed to send a notification read push for user ${userId}`,
        error,
      );
    }
  }

  /** Withdraw every pushed notification after Mark all read. */
  async readAll(userId: string): Promise<void> {
    if (!this.pushNotificationsService.isEnabled()) return;

    try {
      const newestRead = await this.databaseService.notification.findFirst({
        where: { userId, read: true },
        orderBy: { createdAt: 'desc' },
        select: { createdAt: true },
      });
      if (!newestRead) return;

      const key = this.shownKey(userId);
      const results = await this.redis.multi().smembers(key).del(key).exec();
      const members = results?.[0]?.[1];
      if (!Array.isArray(members) || members.length === 0) return;

      const result = await this.sendReadPush(userId, {
        scope: 'all',
        readUpTo: newestRead.createdAt.getTime(),
      });
      if (result && result.failed > 0 && result.sent === 0) {
        await this.remember(userId, ...(members as string[]));
      }
    } catch (error) {
      this.logger.error(
        `Failed to send a notification read-all push for user ${userId}`,
        error,
      );
    }
  }

  private async sendReadPush(
    userId: string,
    target: {
      scope: NotificationReadPushScope;
      channelId?: string;
      directMessageGroupId?: string;
      readUpTo: number;
    },
  ): Promise<{ sent: number; failed: number }> {
    const payload: NotificationReadPushPayload = {
      title: '',
      body: '',
      data: {
        type: 'NOTIFICATIONS_READ',
        v: NOTIFICATION_READ_PUSH_VERSION,
        scope: target.scope,
        readUpTo: target.readUpTo,
        ...(target.channelId ? { channelId: target.channelId } : {}),
        ...(target.directMessageGroupId
          ? { directMessageGroupId: target.directMessageGroupId }
          : {}),
      },
    };
    // High urgency: a slower read push could arrive after a newer message and
    // remove it.
    return this.pushNotificationsService.sendToUser(userId, payload, {
      urgency: 'high',
      ttlSeconds: NOTIFICATION_READ_PUSH_TTL_SECONDS,
      userAgentPrefix: NOTIFICATION_READ_PUSH_USER_AGENT_PREFIX,
    });
  }

  private async remember(userId: string, ...members: string[]): Promise<void> {
    const key = this.shownKey(userId);
    await this.redis
      .multi()
      .sadd(key, ...members)
      .expire(key, NOTIFICATION_READ_PUSH_SHOWN_TTL_SECONDS)
      .exec();
  }

  private member(context: NotificationReadPushContext): string | null {
    if (context.channelId) return `channel:${context.channelId}`;
    if (context.directMessageGroupId) {
      return `dm:${context.directMessageGroupId}`;
    }
    return null;
  }

  private shownKey(userId: string): string {
    return `notif_push:shown:${userId}`;
  }
}
