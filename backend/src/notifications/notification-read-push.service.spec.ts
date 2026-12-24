import { Logger } from '@nestjs/common';
import { TestBed } from '@suites/unit';
import type { Mocked } from '@suites/doubles.jest';
import {
  NotificationReadPushService,
  NOTIFICATION_READ_PUSH_SHOWN_TTL_SECONDS,
  NOTIFICATION_READ_PUSH_TTL_SECONDS,
  NOTIFICATION_READ_PUSH_USER_AGENT_PREFIX,
} from './notification-read-push.service';
import { PushNotificationsService } from '@/push-notifications/push-notifications.service';
import { REDIS_CLIENT } from '@/redis/redis.constants';
import { DatabaseService } from '@/database/database.service';
import { createMockDatabase } from '@/test-utils';

/**
 * The Redis commands this service uses, with MULTI running its queued
 * commands in order. TTLs are recorded, not enforced.
 */
class FakeRedis {
  sets = new Map<string, Set<string>>();
  ttls = new Map<string, number>();

  sadd(key: string, ...members: string[]) {
    const set = this.sets.get(key) ?? new Set<string>();
    const before = set.size;
    members.forEach((member) => set.add(member));
    this.sets.set(key, set);
    return set.size - before;
  }
  srem(key: string, member: string) {
    return this.sets.get(key)?.delete(member) ? 1 : 0;
  }
  smembers(key: string) {
    return [...(this.sets.get(key) ?? [])];
  }
  scard(key: string) {
    return this.sets.get(key)?.size ?? 0;
  }
  del(...keys: string[]) {
    let removed = 0;
    for (const key of keys) {
      if (this.sets.delete(key)) removed++;
    }
    return removed;
  }
  expire(key: string, seconds: number) {
    this.ttls.set(key, seconds);
    return 1;
  }
  multi() {
    const ops: Array<() => unknown> = [];
    const chain: Record<string, unknown> = {};
    for (const name of [
      'sadd',
      'srem',
      'smembers',
      'scard',
      'del',
      'expire',
    ] as const) {
      chain[name] = (...args: unknown[]) => {
        ops.push(() =>
          (this[name] as (...a: unknown[]) => unknown).apply(this, args),
        );
        return chain;
      };
    }
    chain.exec = () =>
      Promise.resolve(ops.map((op) => [null, op()] as [null, unknown]));
    return chain;
  }
}

describe('NotificationReadPushService', () => {
  let service: NotificationReadPushService;
  let redis: FakeRedis;
  let push: Mocked<PushNotificationsService>;
  let db: ReturnType<typeof createMockDatabase>;

  const userId = 'user-1';
  const shownKey = `notif_push:shown:${userId}`;
  const newestReadAt = new Date('2026-01-02T03:04:05.678Z');

  beforeEach(async () => {
    redis = new FakeRedis();
    db = createMockDatabase();
    db.notification.findFirst.mockResolvedValue({ createdAt: newestReadAt });
    db.notification.count.mockResolvedValue(0);

    const { unit, unitRef } = await TestBed.solitary(
      NotificationReadPushService,
    )
      .mock(REDIS_CLIENT)
      .final(redis)
      .mock(DatabaseService)
      .final(db)
      .compile();
    service = unit;
    push = unitRef.get(PushNotificationsService);

    push.isEnabled.mockReturnValue(true);
    push.sendToUser.mockResolvedValue({ sent: 1, failed: 0 });
  });

  afterEach(() => {
    jest.clearAllMocks();
    jest.restoreAllMocks();
  });

  describe('pushed', () => {
    it('records a channel conversation with a 7-day expiry', async () => {
      await service.pushed(userId, { channelId: 'ch-1' });

      expect(redis.sets.get(shownKey)).toEqual(new Set(['channel:ch-1']));
      expect(redis.ttls.get(shownKey)).toBe(
        NOTIFICATION_READ_PUSH_SHOWN_TTL_SECONDS,
      );
    });

    it('records a DM conversation', async () => {
      await service.pushed(userId, { directMessageGroupId: 'dm-1' });

      expect(redis.sets.get(shownKey)).toEqual(new Set(['dm:dm-1']));
    });

    it('does nothing when push is disabled', async () => {
      push.isEnabled.mockReturnValue(false);

      await service.pushed(userId, { channelId: 'ch-1' });

      expect(redis.sets.has(shownKey)).toBe(false);
    });

    it('does nothing without a conversation', async () => {
      await service.pushed(userId, {
        channelId: null,
        directMessageGroupId: null,
      });

      expect(redis.sets.has(shownKey)).toBe(false);
    });

    it('logs a Redis failure and resolves', async () => {
      const log = jest.spyOn(Logger.prototype, 'error').mockImplementation();
      redis.multi = jest.fn(() => {
        throw new Error('redis down');
      });

      await expect(
        service.pushed(userId, { channelId: 'ch-1' }),
      ).resolves.toBeUndefined();
      expect(log).toHaveBeenCalled();
      expect(String(log.mock.calls[0][0])).toContain(userId);
      expect(String(log.mock.calls[0][0])).not.toContain('ch-1');
    });
  });

  describe('conversationRead', () => {
    it('sends a high-urgency Android read push with readUpTo for a shown channel', async () => {
      await service.pushed(userId, { channelId: 'ch-1' });
      push.sendToUser.mockClear();

      await service.conversationRead(userId, { channelId: 'ch-1' });

      expect(push.sendToUser).toHaveBeenCalledTimes(1);
      expect(push.sendToUser).toHaveBeenCalledWith(
        userId,
        {
          title: '',
          body: '',
          data: {
            type: 'NOTIFICATIONS_READ',
            v: 1,
            scope: 'channel',
            readUpTo: newestReadAt.getTime(),
            channelId: 'ch-1',
          },
        },
        {
          urgency: 'high',
          ttlSeconds: NOTIFICATION_READ_PUSH_TTL_SECONDS,
          userAgentPrefix: NOTIFICATION_READ_PUSH_USER_AGENT_PREFIX,
        },
      );
      expect(redis.sets.get(shownKey)?.size ?? 0).toBe(0);
    });

    it('sends a directMessage read push with readUpTo for a shown DM', async () => {
      await service.pushed(userId, { directMessageGroupId: 'dm-1' });
      push.sendToUser.mockClear();

      await service.conversationRead(userId, { directMessageGroupId: 'dm-1' });

      expect(push.sendToUser).toHaveBeenCalledWith(
        userId,
        {
          title: '',
          body: '',
          data: {
            type: 'NOTIFICATIONS_READ',
            v: 1,
            scope: 'directMessage',
            readUpTo: newestReadAt.getTime(),
            directMessageGroupId: 'dm-1',
          },
        },
        expect.objectContaining({ urgency: 'high' }),
      );
    });

    it('finds the newest read notification before counting unread ones', async () => {
      await service.pushed(userId, { channelId: 'ch-1' });

      await service.conversationRead(userId, { channelId: 'ch-1' });

      expect(db.notification.findFirst).toHaveBeenCalledWith({
        where: { userId, read: true, channelId: 'ch-1' },
        orderBy: { createdAt: 'desc' },
        select: { createdAt: true },
      });
      expect(db.notification.count).toHaveBeenCalledWith({
        where: {
          userId,
          read: false,
          dismissed: false,
          channelId: 'ch-1',
        },
      });
      expect(
        db.notification.findFirst.mock.invocationCallOrder[0],
      ).toBeLessThan(db.notification.count.mock.invocationCallOrder[0]);
    });

    it('sends nothing while an unread thread reply is left in the channel', async () => {
      await service.pushed(userId, { channelId: 'ch-1' });
      push.sendToUser.mockClear();
      db.notification.count.mockResolvedValue(1);

      await service.conversationRead(userId, { channelId: 'ch-1' });

      expect(push.sendToUser).not.toHaveBeenCalled();
      expect(redis.sets.get(shownKey)).toEqual(new Set(['channel:ch-1']));
    });

    it('sends nothing when no read notification is found', async () => {
      await service.pushed(userId, { channelId: 'ch-1' });
      push.sendToUser.mockClear();
      db.notification.findFirst.mockResolvedValue(null);

      await service.conversationRead(userId, { channelId: 'ch-1' });

      expect(db.notification.count).not.toHaveBeenCalled();
      expect(push.sendToUser).not.toHaveBeenCalled();
      expect(redis.sets.get(shownKey)).toEqual(new Set(['channel:ch-1']));
    });

    it('carries no notificationId or message content', async () => {
      await service.pushed(userId, { channelId: 'ch-1' });
      push.sendToUser.mockClear();

      await service.conversationRead(userId, { channelId: 'ch-1' });

      const payload = push.sendToUser.mock.calls[0][1];
      expect(payload).not.toHaveProperty('tag');
      expect(payload.data).not.toHaveProperty('notificationId');
      expect(payload.title).toBe('');
      expect(payload.body).toBe('');
    });

    it('sends nothing when the conversation was not shown', async () => {
      await service.conversationRead(userId, { channelId: 'ch-1' });

      expect(push.sendToUser).not.toHaveBeenCalled();
    });

    it('sends nothing on a second read', async () => {
      await service.pushed(userId, { channelId: 'ch-1' });
      push.sendToUser.mockClear();

      await service.conversationRead(userId, { channelId: 'ch-1' });
      await service.conversationRead(userId, { channelId: 'ch-1' });

      expect(push.sendToUser).toHaveBeenCalledTimes(1);
    });

    it('does nothing at all when push is disabled', async () => {
      await service.pushed(userId, { channelId: 'ch-1' });
      push.sendToUser.mockClear();
      push.isEnabled.mockReturnValue(false);

      await service.conversationRead(userId, { channelId: 'ch-1' });

      expect(db.notification.findFirst).not.toHaveBeenCalled();
      expect(redis.sets.get(shownKey)).toEqual(new Set(['channel:ch-1']));
      expect(push.sendToUser).not.toHaveBeenCalled();
    });

    it('does nothing without a conversation id', async () => {
      await service.conversationRead(userId, {
        channelId: null,
        directMessageGroupId: null,
      });

      expect(db.notification.findFirst).not.toHaveBeenCalled();
      expect(push.sendToUser).not.toHaveBeenCalled();
    });

    it('remembers a failed send and sends again on a later read', async () => {
      await service.pushed(userId, { channelId: 'ch-1' });
      push.sendToUser.mockClear();
      push.sendToUser.mockResolvedValueOnce({ sent: 0, failed: 1 });

      await service.conversationRead(userId, { channelId: 'ch-1' });

      expect(push.sendToUser).toHaveBeenCalledTimes(1);
      expect(redis.sets.get(shownKey)).toEqual(new Set(['channel:ch-1']));
      expect(redis.ttls.get(shownKey)).toBe(
        NOTIFICATION_READ_PUSH_SHOWN_TTL_SECONDS,
      );

      push.sendToUser.mockResolvedValueOnce({ sent: 1, failed: 0 });
      await service.conversationRead(userId, { channelId: 'ch-1' });

      expect(push.sendToUser).toHaveBeenCalledTimes(2);
      expect(redis.sets.get(shownKey)?.size ?? 0).toBe(0);
    });

    it('stays removed when no Android phone received the send', async () => {
      await service.pushed(userId, { channelId: 'ch-1' });
      push.sendToUser.mockClear();
      push.sendToUser.mockResolvedValueOnce({ sent: 0, failed: 0 });

      await service.conversationRead(userId, { channelId: 'ch-1' });

      expect(redis.sets.get(shownKey)?.size ?? 0).toBe(0);
    });

    it('stays removed when at least one phone received the send', async () => {
      await service.pushed(userId, { channelId: 'ch-1' });
      push.sendToUser.mockClear();
      push.sendToUser.mockResolvedValueOnce({ sent: 1, failed: 1 });

      await service.conversationRead(userId, { channelId: 'ch-1' });

      expect(redis.sets.get(shownKey)?.size ?? 0).toBe(0);
    });

    it('logs a database failure with the user id and resolves without sending', async () => {
      await service.pushed(userId, { channelId: 'ch-1' });
      push.sendToUser.mockClear();
      const log = jest.spyOn(Logger.prototype, 'error').mockImplementation();
      db.notification.findFirst.mockRejectedValue(new Error('db down'));

      await expect(
        service.conversationRead(userId, { channelId: 'ch-1' }),
      ).resolves.toBeUndefined();

      expect(push.sendToUser).not.toHaveBeenCalled();
      expect(log).toHaveBeenCalled();
      expect(String(log.mock.calls[0][0])).toContain(userId);
      expect(String(log.mock.calls[0][0])).not.toContain('ch-1');
    });

    it('logs a Redis failure and resolves without sending', async () => {
      await service.pushed(userId, { channelId: 'ch-1' });
      push.sendToUser.mockClear();
      const log = jest.spyOn(Logger.prototype, 'error').mockImplementation();
      redis.srem = jest.fn(() => {
        throw new Error('redis down');
      });

      await expect(
        service.conversationRead(userId, { channelId: 'ch-1' }),
      ).resolves.toBeUndefined();

      expect(push.sendToUser).not.toHaveBeenCalled();
      expect(log).toHaveBeenCalled();
      expect(String(log.mock.calls[0][0])).toContain(userId);
      expect(String(log.mock.calls[0][0])).not.toContain('ch-1');
    });

    it('logs a push failure and resolves', async () => {
      await service.pushed(userId, { channelId: 'ch-1' });
      push.sendToUser.mockRejectedValue(new Error('push down'));
      const log = jest.spyOn(Logger.prototype, 'error').mockImplementation();

      await expect(
        service.conversationRead(userId, { channelId: 'ch-1' }),
      ).resolves.toBeUndefined();

      expect(log).toHaveBeenCalled();
      expect(String(log.mock.calls[0][0])).toContain(userId);
    });
  });

  describe('shownChannelIds', () => {
    it('returns the asked-for channels with a shown notification', async () => {
      await service.pushed(userId, { channelId: 'ch-1' });
      await service.pushed(userId, { channelId: 'ch-9' });
      await service.pushed(userId, { directMessageGroupId: 'ch-2' });

      await expect(
        service.shownChannelIds(userId, ['ch-1', 'ch-2']),
      ).resolves.toEqual(['ch-1']);
    });

    it('returns nothing when push is disabled', async () => {
      await service.pushed(userId, { channelId: 'ch-1' });
      push.isEnabled.mockReturnValue(false);

      await expect(service.shownChannelIds(userId, ['ch-1'])).resolves.toEqual(
        [],
      );
    });
  });

  describe('messagesDeleted', () => {
    const upTo = new Date('2026-01-02T03:00:00.000Z');
    const member = 'channel:channel-1';

    beforeEach(() => {
      redis.sadd(shownKey, member);
      push.isEnabled.mockReturnValue(true);
      push.sendToUser.mockResolvedValue({ sent: 1, failed: 0 });
    });

    const withdraw = () =>
      service.messagesDeleted(userId, { channelId: 'channel-1' }, upTo);

    it('withdraws up to the deleted notification, though nothing is read', async () => {
      db.notification.findFirst.mockResolvedValue(null);

      await withdraw();

      const [, payload] = push.sendToUser.mock.calls[0];
      expect(payload.data).toMatchObject({
        type: 'NOTIFICATIONS_READ',
        scope: 'channel',
        channelId: 'channel-1',
        readUpTo: upTo.getTime(),
      });
      expect(redis.smembers(shownKey)).toEqual([]);
    });

    it('keeps the conversation shown while newer ones are unread', async () => {
      db.notification.count.mockResolvedValueOnce(0).mockResolvedValueOnce(2);

      await withdraw();

      expect(push.sendToUser).toHaveBeenCalled();
      expect(redis.smembers(shownKey)).toEqual([member]);
    });

    it('sends nothing while an older one is unread, which the push would take too', async () => {
      db.notification.count.mockResolvedValue(1);

      await withdraw();

      expect(push.sendToUser).not.toHaveBeenCalled();
    });

    it('sends nothing for a conversation with no push shown', async () => {
      redis.del(shownKey);

      await withdraw();

      expect(push.sendToUser).not.toHaveBeenCalled();
    });
  });

  describe('readAll', () => {
    it('deletes the set and sends one all-read push with readUpTo when it had members', async () => {
      await service.pushed(userId, { channelId: 'ch-1' });
      await service.pushed(userId, { directMessageGroupId: 'dm-1' });
      push.sendToUser.mockClear();

      await service.readAll(userId);

      expect(db.notification.findFirst).toHaveBeenCalledWith({
        where: { userId, read: true },
        orderBy: { createdAt: 'desc' },
        select: { createdAt: true },
      });
      expect(redis.sets.has(shownKey)).toBe(false);
      expect(push.sendToUser).toHaveBeenCalledTimes(1);
      expect(push.sendToUser).toHaveBeenCalledWith(
        userId,
        {
          title: '',
          body: '',
          data: {
            type: 'NOTIFICATIONS_READ',
            v: 1,
            scope: 'all',
            readUpTo: newestReadAt.getTime(),
          },
        },
        {
          urgency: 'high',
          ttlSeconds: NOTIFICATION_READ_PUSH_TTL_SECONDS,
          userAgentPrefix: NOTIFICATION_READ_PUSH_USER_AGENT_PREFIX,
        },
      );
    });

    it('sends nothing and keeps the set when no read notification is found', async () => {
      await service.pushed(userId, { channelId: 'ch-1' });
      push.sendToUser.mockClear();
      db.notification.findFirst.mockResolvedValue(null);

      await service.readAll(userId);

      expect(push.sendToUser).not.toHaveBeenCalled();
      expect(redis.sets.get(shownKey)).toEqual(new Set(['channel:ch-1']));
    });

    it('sends nothing when no conversation was shown', async () => {
      await service.readAll(userId);

      expect(push.sendToUser).not.toHaveBeenCalled();
    });

    it('does nothing at all when push is disabled', async () => {
      await service.pushed(userId, { channelId: 'ch-1' });
      push.sendToUser.mockClear();
      push.isEnabled.mockReturnValue(false);

      await service.readAll(userId);

      expect(db.notification.findFirst).not.toHaveBeenCalled();
      expect(redis.sets.get(shownKey)).toEqual(new Set(['channel:ch-1']));
      expect(push.sendToUser).not.toHaveBeenCalled();
    });

    it('restores every member after a failed send and sends again on a later readAll', async () => {
      await service.pushed(userId, { channelId: 'ch-1' });
      await service.pushed(userId, { directMessageGroupId: 'dm-1' });
      push.sendToUser.mockClear();
      push.sendToUser.mockResolvedValueOnce({ sent: 0, failed: 2 });

      await service.readAll(userId);

      expect(redis.sets.get(shownKey)).toEqual(
        new Set(['channel:ch-1', 'dm:dm-1']),
      );
      expect(redis.ttls.get(shownKey)).toBe(
        NOTIFICATION_READ_PUSH_SHOWN_TTL_SECONDS,
      );

      push.sendToUser.mockResolvedValueOnce({ sent: 2, failed: 0 });
      await service.readAll(userId);

      expect(push.sendToUser).toHaveBeenCalledTimes(2);
      expect(redis.sets.has(shownKey)).toBe(false);
    });

    it('logs a database failure with the user id and resolves', async () => {
      await service.pushed(userId, { channelId: 'ch-1' });
      push.sendToUser.mockClear();
      const log = jest.spyOn(Logger.prototype, 'error').mockImplementation();
      db.notification.findFirst.mockRejectedValue(new Error('db down'));

      await expect(service.readAll(userId)).resolves.toBeUndefined();

      expect(push.sendToUser).not.toHaveBeenCalled();
      expect(log).toHaveBeenCalled();
      expect(String(log.mock.calls[0][0])).toContain(userId);
      expect(String(log.mock.calls[0][0])).not.toContain('ch-1');
    });

    it('logs a Redis failure and resolves', async () => {
      const log = jest.spyOn(Logger.prototype, 'error').mockImplementation();
      redis.multi = jest.fn(() => {
        throw new Error('redis down');
      });

      await expect(service.readAll(userId)).resolves.toBeUndefined();

      expect(log).toHaveBeenCalled();
      expect(String(log.mock.calls[0][0])).toContain(userId);
    });

    it('logs a push failure and resolves', async () => {
      await service.pushed(userId, { channelId: 'ch-1' });
      push.sendToUser.mockRejectedValue(new Error('push down'));
      const log = jest.spyOn(Logger.prototype, 'error').mockImplementation();

      await expect(service.readAll(userId)).resolves.toBeUndefined();

      expect(log).toHaveBeenCalled();
      expect(String(log.mock.calls[0][0])).toContain(userId);
    });
  });
});
