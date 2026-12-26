import { Inject, Injectable, Logger } from '@nestjs/common';
import { OnEvent } from '@nestjs/event-emitter';
import Redis from 'ioredis';
import {
  DM_CALL_PUSH_VERSION,
  dmCallPushTag,
  type DmCallCancelPushPayload,
  type DmCallCancelReason,
  type DmCallHandledPushPayload,
  type DmCallRingPushPayload,
} from '@semaphore-chat/shared';
import { REDIS_CLIENT } from '@/redis/redis.constants';
import { DatabaseService } from '@/database/database.service';
import { PushNotificationsService } from '@/push-notifications/push-notifications.service';
import { stripBidiControls } from '@/common/utils/bidi.utils';
import {
  DM_CALL_ANSWERED,
  DM_CALL_DECLINED,
  DM_CALL_ENDED,
  DM_CALL_STARTED,
  type DmCallAnsweredEvent,
  type DmCallDeclinedEvent,
  type DmCallEndedEvent,
  type DmCallStartedEvent,
} from '@/common/events/dm-call.events';
import { isDndActive } from './dnd.util';

/** The ring window: a device that comes online later is not rung. */
export const DM_CALL_RING_TTL_SECONDS = 30;
/**
 * A cancel may reach a device that was briefly offline for the ring. It only
 * replaces the ringing notification (same tag), so a late one is harmless.
 */
export const DM_CALL_CANCEL_TTL_SECONDS = 24 * 60 * 60;
/** At most one ring push per DM in this window (start/end/start spam). */
export const DM_CALL_RING_COOLDOWN_SECONDS = 15;
/** At most DM_CALL_RINGS_PER_CALLER ring pushes per caller per window. */
export const DM_CALL_RINGS_PER_CALLER = 10;
export const DM_CALL_CALLER_WINDOW_SECONDS = 10 * 60;
/**
 * How long the server remembers who was rung (and by whom), so the end of
 * the call can still stop a web notification that stays up until touched.
 * A day covers even a long call whose end event is lost; the end handler
 * deletes both keys anyway.
 */
export const DM_CALL_RUNG_TTL_SECONDS = 24 * 60 * 60;

/** Who a call rang by push, and the caller's name. */
interface Rung {
  userIds: string[];
  callerName: string;
}

/**
 * Rings DM call recipients whose app is closed, with a Web Push through the
 * server's own VAPID sender (also UnifiedPush endpoints), and stops the ring
 * with a cancel push when the call ends or the recipient declines or joins.
 *
 * Unlike message pushes, a ring is not skipped for an active user: every
 * device rings, and the web service worker itself skips the OS notification
 * while a window of the app is visible (the app rings in-app). DND and
 * `dmNotifications = false` silence the push; the socket ring is unchanged.
 */
/**
 * Replaces the ring (same tag) where a push must show something. Service
 * workers that don't know the type show it as a plain notification.
 */
function handledPayload(
  cancel: DmCallCancelPushPayload,
  reason: DmCallHandledPushPayload['data']['reason'],
): DmCallHandledPushPayload {
  return {
    title: `Call ${reason} on another device`,
    body: `Call from ${cancel.data.callerName}`,
    tag: cancel.tag,
    data: { ...cancel.data, type: 'DM_CALL_HANDLED', reason },
  };
}

@Injectable()
export class DmCallPushService {
  private readonly logger = new Logger(DmCallPushService.name);

  constructor(
    @Inject(REDIS_CLIENT) private readonly redis: Redis,
    private readonly databaseService: DatabaseService,
    private readonly pushNotificationsService: PushNotificationsService,
  ) {}

  @OnEvent(DM_CALL_STARTED)
  async onCallStarted(event: DmCallStartedEvent): Promise<void> {
    try {
      await this.ring(event);
    } catch (error) {
      this.logger.error(
        `Failed to ring DM call ${event.dmGroupId} by push`,
        error,
      );
    }
  }

  @OnEvent(DM_CALL_ANSWERED)
  async onCallAnswered(event: DmCallAnsweredEvent): Promise<void> {
    await this.cancelFor(event, 'answered');
  }

  @OnEvent(DM_CALL_DECLINED)
  async onCallDeclined(event: DmCallDeclinedEvent): Promise<void> {
    await this.cancelFor(event, 'declined');
  }

  @OnEvent(DM_CALL_ENDED)
  async onCallEnded(event: DmCallEndedEvent): Promise<void> {
    try {
      if (!this.pushNotificationsService.isEnabled()) return;
      await this.cancelEnded(event, await this.takeRung(event.dmGroupId));
    } catch (error) {
      this.logger.error(
        `Failed to send DM call end pushes for ${event.dmGroupId}`,
        error,
      );
    }
  }

  /** Who the last ring of a DM still rings, and by whom; forgets both. */
  private async takeRung(dmGroupId: string): Promise<Rung> {
    const results = await this.redis
      .multi()
      .smembers(this.rungKey(dmGroupId))
      .get(this.callerKey(dmGroupId))
      .del(this.rungKey(dmGroupId), this.callerKey(dmGroupId))
      .exec();
    const userIds = results?.[0]?.[1];
    const callerName = results?.[1]?.[1];
    return {
      userIds: Array.isArray(userIds) ? (userIds as string[]) : [],
      callerName: typeof callerName === 'string' ? callerName : 'Someone',
    };
  }

  private async cancelEnded(
    { dmGroupId, startedAt }: DmCallEndedEvent,
    { userIds, callerName }: Rung,
  ): Promise<void> {
    await Promise.all(
      userIds.map((userId) =>
        this.sendCancel(userId, dmGroupId, 'ended', callerName, startedAt),
      ),
    );
  }

  private async ring(event: DmCallStartedEvent): Promise<void> {
    if (!this.pushNotificationsService.isEnabled()) return;

    const { dmGroupId, starter } = event;
    // Anyone still rung here is rung for an earlier call that didn't end
    // cleanly. Whoever this ring reaches needs no cancel, and must not get one:
    // an app that can't tell the calls apart would silence this ring with it.
    const earlier = await this.takeRung(dmGroupId);
    let recipients: string[] = [];
    let isGroup = false;
    let cancelled: Promise<void>;
    try {
      const group = await this.databaseService.directMessageGroup.findUnique({
        where: { id: dmGroupId },
        select: { isGroup: true, members: { select: { userId: true } } },
      });
      isGroup = group?.isGroup ?? false;
      recipients = await this.recipientsOf(
        event,
        (group?.members ?? []).map((member) => member.userId),
      );
    } finally {
      // Not waited for here: a slow push endpoint mustn't delay the ring
      cancelled = this.cancelEnded(
        { dmGroupId, startedAt: event.replaced?.startedAt },
        {
          ...earlier,
          userIds: earlier.userIds.filter((id) => !recipients.includes(id)),
        },
      );
    }
    if (recipients.length === 0) return cancelled;

    const callerName = stripBidiControls(
      starter.displayName || starter.username,
    );
    const rungKey = this.rungKey(dmGroupId);
    await this.redis
      .multi()
      .del(rungKey)
      .sadd(rungKey, ...recipients)
      .expire(rungKey, DM_CALL_RUNG_TTL_SECONDS)
      .set(
        this.callerKey(dmGroupId),
        callerName,
        'EX',
        DM_CALL_RUNG_TTL_SECONDS,
      )
      .exec();

    const expiresAt = event.startedAt + DM_CALL_RING_TTL_SECONDS * 1000;
    await Promise.all(
      recipients.map(async (userId) => {
        const declineToken = this.pushNotificationsService.createDmDeclineToken(
          userId,
          dmGroupId,
          event.callId,
        );
        const payload: DmCallRingPushPayload = {
          title: `${callerName} is calling`,
          body: isGroup ? 'Incoming group voice call' : 'Incoming voice call',
          tag: dmCallPushTag(dmGroupId),
          data: {
            type: 'DM_CALL_RING',
            v: DM_CALL_PUSH_VERSION,
            directMessageGroupId: dmGroupId,
            callerId: starter.id,
            callerName,
            isGroup,
            startedAt: event.startedAt,
            expiresAt,
            ...(declineToken ? { declineToken } : {}),
          },
        };
        try {
          await this.pushNotificationsService.sendToUser(userId, payload, {
            urgency: 'high',
            ttlSeconds: DM_CALL_RING_TTL_SECONDS,
          });
        } catch (error) {
          this.logger.error(
            `Failed to ring user ${userId} for DM call ${dmGroupId}`,
            error,
          );
        }
      }),
    );
  }

  /** Who a new call rings by push: nobody when it is rate limited. */
  private async recipientsOf(
    { dmGroupId, starter }: DmCallStartedEvent,
    memberIds: string[],
  ): Promise<string[]> {
    const candidates = memberIds.filter((userId) => userId !== starter.id);
    if (candidates.length === 0) return [];

    const recipients = await this.ringableRecipients(candidates, starter.id);
    if (recipients.length === 0) return [];

    if (!(await this.ringAllowed(dmGroupId, starter.id))) {
      this.logger.debug(
        `Not ringing DM call ${dmGroupId} by push: rate limited`,
      );
      return [];
    }
    return recipients;
  }

  /**
   * Who of `userIds` may be rung: not those who blocked the caller, nor
   * those with DM notifications off or Do Not Disturb on.
   */
  private async ringableRecipients(
    userIds: string[],
    callerId: string,
  ): Promise<string[]> {
    const [blocks, settings] = await Promise.all([
      this.databaseService.userBlock.findMany({
        where: { blockedId: callerId, blockerId: { in: userIds } },
        select: { blockerId: true },
      }),
      this.databaseService.userNotificationSettings.findMany({
        where: { userId: { in: userIds } },
        select: {
          userId: true,
          dmNotifications: true,
          doNotDisturb: true,
          dndStartTime: true,
          dndEndTime: true,
          dndTimezone: true,
        },
      }),
    ]);
    const blockers = new Set(blocks.map((block) => block.blockerId));
    const silenced = new Set(
      settings
        .filter((row) => !row.dmNotifications || isDndActive(row))
        .map((row) => row.userId),
    );
    // No settings row means the defaults: DM notifications on, no DND
    return userIds.filter((id) => !blockers.has(id) && !silenced.has(id));
  }

  /**
   * One ring per DM per cooldown, and a cap per caller across all DMs, so a
   * caller starting and ending calls in a loop cannot flood anyone's phone.
   */
  private async ringAllowed(
    dmGroupId: string,
    callerId: string,
  ): Promise<boolean> {
    const fresh = await this.redis.set(
      `dm_call_push:cooldown:${dmGroupId}`,
      '1',
      'EX',
      DM_CALL_RING_COOLDOWN_SECONDS,
      'NX',
    );
    if (fresh !== 'OK') return false;

    const callerKey = `dm_call_push:caller_rings:${callerId}`;
    // The count and its remaining window in one round trip. A counter with no
    // window (a crash between INCR and EXPIRE) gets one on the next ring, so it
    // can never block a caller for good. Not `EXPIRE … NX`: that needs Redis 7.
    const results = await this.redis
      .multi()
      .incr(callerKey)
      .ttl(callerKey)
      .exec();
    const count = results?.[0]?.[1];
    if (results?.[1]?.[1] === -1) {
      await this.redis.expire(callerKey, DM_CALL_CALLER_WINDOW_SECONDS);
    }
    return typeof count === 'number' && count <= DM_CALL_RINGS_PER_CALLER;
  }

  /** Stop the ring on one user's devices, if they were rung and still are. */
  private async cancelFor(
    { dmGroupId, userId, startedAt }: DmCallAnsweredEvent,
    reason: DmCallCancelReason,
  ): Promise<void> {
    try {
      if (!this.pushNotificationsService.isEnabled()) return;
      const results = await this.redis
        .multi()
        .srem(this.rungKey(dmGroupId), userId)
        .get(this.callerKey(dmGroupId))
        .exec();
      if (results?.[0]?.[1] !== 1) return;
      const callerName = results[1]?.[1];
      await this.sendCancel(
        userId,
        dmGroupId,
        reason,
        typeof callerName === 'string' ? callerName : 'Someone',
        startedAt,
      );
    } catch (error) {
      this.logger.error(
        `Failed to send DM call ${reason} push for ${dmGroupId}`,
        error,
      );
    }
  }

  private async sendCancel(
    userId: string,
    dmGroupId: string,
    reason: DmCallCancelReason,
    callerName: string,
    startedAt: number | undefined,
  ): Promise<void> {
    const payload: DmCallCancelPushPayload = {
      title:
        reason === 'ended' ? `Missed call from ${callerName}` : 'Call ended',
      body: reason === 'ended' ? 'Tap to open the conversation' : '',
      tag: dmCallPushTag(dmGroupId),
      data: {
        type: 'DM_CALL_CANCEL',
        v: DM_CALL_PUSH_VERSION,
        directMessageGroupId: dmGroupId,
        reason,
        callerName,
        ...(startedAt === undefined ? {} : { startedAt }),
      },
    };
    try {
      // The service worker shows nothing for answered/declined and closes the
      // ring; `ended` leaves a visible "Missed call". WebKit withdraws push
      // permission after three invisible pushes, so Apple gets a visible
      // replacement. Which device joined is not known (LiveKit reports the
      // user only), so that one gets it too.
      await this.pushNotificationsService.sendToUser(userId, payload, {
        urgency: 'high',
        ttlSeconds: DM_CALL_CANCEL_TTL_SECONDS,
        ...(reason === 'ended'
          ? {}
          : { applePayload: handledPayload(payload, reason) }),
      });
    } catch (error) {
      this.logger.error(
        `Failed to send DM call cancel to ${userId} for ${dmGroupId}`,
        error,
      );
    }
  }

  private rungKey(dmGroupId: string): string {
    return `dm_call_push:rung:${dmGroupId}`;
  }

  private callerKey(dmGroupId: string): string {
    return `dm_call_push:caller:${dmGroupId}`;
  }
}
