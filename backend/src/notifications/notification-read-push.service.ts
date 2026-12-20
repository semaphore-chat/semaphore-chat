import { Inject, Injectable, Logger } from '@nestjs/common';
import Redis from 'ioredis';
import {
  NOTIFICATION_READ_PUSH_VERSION,
  type NotificationReadPushPayload,
  type NotificationReadPushScope,
} from '@semaphore-chat/shared';
import { REDIS_CLIENT } from '@/redis/redis.constants';
import { PushNotificationsService } from '@/push-notifications/push-notifications.service';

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
      const key = this.shownKey(userId);
      await this.redis
        .multi()
        .sadd(key, member)
        .expire(key, NOTIFICATION_READ_PUSH_SHOWN_TTL_SECONDS)
        .exec();
    } catch (error) {
      this.logger.error(
        `Failed to record a shown notification push for user ${userId}`,
        error,
      );
    }
  }

  /** Withdraw a conversation's pushed notifications if any were shown. */
  async read(
    userId: string,
    context: NotificationReadPushContext,
  ): Promise<void> {
    if (!this.pushNotificationsService.isEnabled()) return;
    const member = this.member(context);
    if (!member) return;

    try {
      const removed = await this.redis.srem(this.shownKey(userId), member);
      if (removed !== 1) return;

      if (context.channelId) {
        await this.sendReadPush(userId, {
          scope: 'channel',
          channelId: context.channelId,
        });
      } else if (context.directMessageGroupId) {
        await this.sendReadPush(userId, {
          scope: 'directMessage',
          directMessageGroupId: context.directMessageGroupId,
        });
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
      const key = this.shownKey(userId);
      const results = await this.redis.multi().scard(key).del(key).exec();
      const shown = results?.[0]?.[1];
      if (typeof shown !== 'number' || shown === 0) return;
      await this.sendReadPush(userId, { scope: 'all' });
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
    },
  ): Promise<void> {
    const payload: NotificationReadPushPayload = {
      title: '',
      body: '',
      data: {
        type: 'NOTIFICATIONS_READ',
        v: NOTIFICATION_READ_PUSH_VERSION,
        scope: target.scope,
        ...(target.channelId ? { channelId: target.channelId } : {}),
        ...(target.directMessageGroupId
          ? { directMessageGroupId: target.directMessageGroupId }
          : {}),
      },
    };
    // High urgency: a slower read push could arrive after a newer message and
    // remove it.
    await this.pushNotificationsService.sendToUser(userId, payload, {
      urgency: 'high',
      ttlSeconds: NOTIFICATION_READ_PUSH_TTL_SECONDS,
      userAgentPrefix: NOTIFICATION_READ_PUSH_USER_AGENT_PREFIX,
    });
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
