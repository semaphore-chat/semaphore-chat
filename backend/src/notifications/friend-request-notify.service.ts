import { Inject, Injectable, Logger } from '@nestjs/common';
import { OnEvent } from '@nestjs/event-emitter';
import { FriendshipStatus, UserNotificationSettings } from '@prisma/client';
import Redis from 'ioredis';
import {
  FRIEND_REQUEST_PUSH_VERSION,
  friendRequestPushTag,
  ServerEvents,
  type FriendRequestPushPayload,
  type FriendRequestWithdrawnPushPayload,
} from '@semaphore-chat/shared';
import { PUBLIC_USER_SELECT } from '@/common/constants/user-select.constant';
import { stripBidiControls } from '@/common/utils/bidi.utils';
import { RoomName } from '@/common/utils/room-name.util';
import { DatabaseService } from '@/database/database.service';
import { PresenceService } from '@/presence/presence.service';
import { PushNotificationsService } from '@/push-notifications/push-notifications.service';
import { REDIS_CLIENT } from '@/redis/redis.constants';
import {
  RoomEvents,
  type FriendshipChangedEvent,
} from '@/rooms/room-subscription.events';
import { WebsocketService } from '@/websocket/websocket.service';
import { isDndActive } from './dnd.util';
import { NOTIFICATION_READ_PUSH_USER_AGENT_PREFIX } from './notification-read-push.service';

/** One alert per sender and receiver in this window (cancel/resend loops). */
export const FRIEND_REQUEST_COOLDOWN_SECONDS = 24 * 60 * 60;
/** At most this many alerting requests per sender per window. */
export const FRIEND_REQUESTS_PER_SENDER = 10;
export const FRIEND_REQUEST_SENDER_WINDOW_SECONDS = 60 * 60;
/** How long a push (and its withdrawal) waits for an offline device. */
export const FRIEND_REQUEST_PUSH_TTL_SECONDS = 24 * 60 * 60;
/**
 * How long a push is remembered, so its end can withdraw it. Far longer than
 * the push TTL: a delivered alert stays on the phone until it is taken down.
 */
export const FRIEND_REQUEST_PUSHED_TTL_SECONDS = 30 * 24 * 60 * 60;

/**
 * Decides whether an incoming friend request deserves an alert. If so, sends
 * the receiver `friendRequestNotify`, and a push when they aren't active.
 * There is no Notification row: the pending request is the state.
 *
 * Every other case is silent, so the sender learns nothing and the request
 * itself is never affected.
 */
@Injectable()
export class FriendRequestNotifyService {
  private readonly logger = new Logger(FriendRequestNotifyService.name);

  constructor(
    @Inject(REDIS_CLIENT) private readonly redis: Redis,
    private readonly databaseService: DatabaseService,
    private readonly websocketService: WebsocketService,
    private readonly presenceService: PresenceService,
    private readonly pushNotificationsService: PushNotificationsService,
  ) {}

  @OnEvent(RoomEvents.FRIEND_REQUEST_SENT)
  async onRequestSent(event: FriendshipChangedEvent): Promise<void> {
    try {
      await this.notify(event);
    } catch (error) {
      this.logger.error(
        `Failed to notify of friend request ${event.friendshipId}`,
        error,
      );
    }
  }

  /** Answered, withdrawn or cleared by a block: take a pushed alert down. */
  @OnEvent(RoomEvents.FRIEND_REQUEST_ACCEPTED)
  @OnEvent(RoomEvents.FRIEND_REQUEST_DECLINED)
  @OnEvent(RoomEvents.FRIEND_REQUEST_CANCELLED)
  async onRequestEnded(event: FriendshipChangedEvent): Promise<void> {
    try {
      if (!this.pushNotificationsService.isEnabled()) return;
      if (!(await this.takePushed(event.friendshipId))) return;
      await this.sendWithdrawal(event.userBId, event.friendshipId);
    } catch (error) {
      this.logger.error(
        `Failed to withdraw friend request push ${event.friendshipId}`,
        error,
      );
    }
  }

  private async notify(event: FriendshipChangedEvent): Promise<void> {
    const { friendshipId, userAId: senderId, userBId: receiverId } = event;

    // No row means the defaults: alerts on, no DND
    const settings =
      await this.databaseService.userNotificationSettings.findUnique({
        where: { userId: receiverId },
      });
    if (settings && !settings.friendRequestNotifications) return;
    if (!(await this.alertAllowed(senderId, receiverId))) return;

    const request = await this.databaseService.friendship.findUnique({
      where: { id: friendshipId },
      select: {
        status: true,
        createdAt: true,
        userA: { select: PUBLIC_USER_SELECT },
      },
    });
    if (request?.status !== FriendshipStatus.PENDING) return;

    const sender = request.userA;
    const username = stripBidiControls(sender.username);
    const displayName = stripBidiControls(sender.displayName ?? '') || null;
    this.websocketService.sendToRoom(
      RoomName.user(receiverId),
      ServerEvents.FRIEND_REQUEST_NOTIFY,
      {
        friendshipId,
        sender: {
          id: sender.id,
          username,
          displayName,
          avatarUrl: sender.avatarUrl,
        },
        sentAt: request.createdAt.toISOString(),
      },
    );

    if (!(await this.shouldPush(receiverId, settings))) return;

    const senderName = displayName || username;
    const payload: FriendRequestPushPayload = {
      title: senderName,
      body: 'Sent you a friend request',
      tag: friendRequestPushTag(friendshipId),
      data: {
        type: 'FRIEND_REQUEST',
        v: FRIEND_REQUEST_PUSH_VERSION,
        friendshipId,
        senderId: sender.id,
        senderName,
        ...(sender.avatarUrl ? { senderAvatarFileId: sender.avatarUrl } : {}),
        sentAt: request.createdAt.getTime(),
      },
    };
    // Recorded before sending, so an end that lands meanwhile sees it
    await this.redis.set(
      this.pushedKey(friendshipId),
      '1',
      'EX',
      FRIEND_REQUEST_PUSHED_TTL_SECONDS,
    );
    await this.pushNotificationsService.sendToUser(receiverId, payload, {
      urgency: 'normal',
      ttlSeconds: FRIEND_REQUEST_PUSH_TTL_SECONDS,
    });

    // The request may have ended while this ran. Withdraw even if the end
    // handler already did: its push may have gone out before the alert.
    const current = await this.databaseService.friendship.findUnique({
      where: { id: friendshipId },
      select: { status: true },
    });
    if (current?.status !== FriendshipStatus.PENDING) {
      await this.takePushed(friendshipId);
      await this.sendWithdrawal(receiverId, friendshipId);
    }
  }

  /** The per-pair cooldown, then the per-sender cap. */
  private async alertAllowed(
    senderId: string,
    receiverId: string,
  ): Promise<boolean> {
    const fresh = await this.redis.set(
      `friendreq:notified:${senderId}:${receiverId}`,
      '1',
      'EX',
      FRIEND_REQUEST_COOLDOWN_SECONDS,
      'NX',
    );
    if (fresh !== 'OK') return false;

    // The counter is created with its window, so it never lacks one
    const senderKey = `friendreq:sender:${senderId}`;
    const results = await this.redis
      .multi()
      .set(senderKey, '0', 'EX', FRIEND_REQUEST_SENDER_WINDOW_SECONDS, 'NX')
      .incr(senderKey)
      .exec();
    const count = results?.[1]?.[1];
    return typeof count === 'number' && count <= FRIEND_REQUESTS_PER_SENDER;
  }

  /** Push only for someone who is away and not in Do Not Disturb. */
  private async shouldPush(
    userId: string,
    settings: UserNotificationSettings | null,
  ): Promise<boolean> {
    if (!this.pushNotificationsService.isEnabled()) return false;
    if (settings && isDndActive(settings)) return false;
    return !(await this.presenceService.isActive(userId));
  }

  /** Whether a push was recorded for this request, forgetting it. */
  private async takePushed(friendshipId: string): Promise<boolean> {
    const key = this.pushedKey(friendshipId);
    // MULTI, not GETDEL: that needs Redis 6.2
    const results = await this.redis.multi().get(key).del(key).exec();
    return typeof results?.[0]?.[1] === 'string';
  }

  /**
   * Android only: a push that shows nothing makes a browser show its own
   * notice. A failure is retried once: the record of the push is already gone.
   */
  private async sendWithdrawal(
    receiverId: string,
    friendshipId: string,
  ): Promise<void> {
    const payload: FriendRequestWithdrawnPushPayload = {
      title: '',
      body: '',
      tag: friendRequestPushTag(friendshipId),
      data: {
        type: 'FRIEND_REQUEST_WITHDRAWN',
        v: FRIEND_REQUEST_PUSH_VERSION,
        friendshipId,
      },
    };
    const send = () =>
      this.pushNotificationsService.sendToUser(receiverId, payload, {
        urgency: 'normal',
        ttlSeconds: FRIEND_REQUEST_PUSH_TTL_SECONDS,
        userAgentPrefix: NOTIFICATION_READ_PUSH_USER_AGENT_PREFIX,
      });
    const failed = await send().then(
      (result) => result.failed > 0,
      () => true,
    );
    if (failed) await send();
  }

  private pushedKey(friendshipId: string): string {
    return `friendreq:pushed:${friendshipId}`;
  }
}
