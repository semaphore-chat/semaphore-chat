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
    for (const name of ['sadd', 'srem', 'scard', 'del', 'expire'] as const) {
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

  const userId = 'user-1';
  const shownKey = `notif_push:shown:${userId}`;

  beforeEach(async () => {
    redis = new FakeRedis();

    const { unit, unitRef } = await TestBed.solitary(
      NotificationReadPushService,
    )
      .mock(REDIS_CLIENT)
      .final(redis)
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

  describe('read', () => {
    it('sends a high-urgency Android read push for a shown channel', async () => {
      await service.pushed(userId, { channelId: 'ch-1' });
      push.sendToUser.mockClear();

      await service.read(userId, { channelId: 'ch-1' });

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

    it('sends a directMessage read push for a shown DM', async () => {
      await service.pushed(userId, { directMessageGroupId: 'dm-1' });
      push.sendToUser.mockClear();

      await service.read(userId, { directMessageGroupId: 'dm-1' });

      expect(push.sendToUser).toHaveBeenCalledWith(
        userId,
        {
          title: '',
          body: '',
          data: {
            type: 'NOTIFICATIONS_READ',
            v: 1,
            scope: 'directMessage',
            directMessageGroupId: 'dm-1',
          },
        },
        expect.objectContaining({ urgency: 'high' }),
      );
    });

    it('carries no notificationId or message content', async () => {
      await service.pushed(userId, { channelId: 'ch-1' });
      push.sendToUser.mockClear();

      await service.read(userId, { channelId: 'ch-1' });

      const payload = push.sendToUser.mock.calls[0][1];
      expect(payload).not.toHaveProperty('tag');
      expect(payload.data).not.toHaveProperty('notificationId');
      expect(payload.title).toBe('');
      expect(payload.body).toBe('');
    });

    it('sends nothing when the conversation was not shown', async () => {
      await service.read(userId, { channelId: 'ch-1' });

      expect(push.sendToUser).not.toHaveBeenCalled();
    });

    it('sends nothing on a second read', async () => {
      await service.pushed(userId, { channelId: 'ch-1' });
      push.sendToUser.mockClear();

      await service.read(userId, { channelId: 'ch-1' });
      await service.read(userId, { channelId: 'ch-1' });

      expect(push.sendToUser).toHaveBeenCalledTimes(1);
    });

    it('does nothing at all when push is disabled', async () => {
      await service.pushed(userId, { channelId: 'ch-1' });
      push.sendToUser.mockClear();
      push.isEnabled.mockReturnValue(false);

      await service.read(userId, { channelId: 'ch-1' });

      expect(redis.sets.get(shownKey)).toEqual(new Set(['channel:ch-1']));
      expect(push.sendToUser).not.toHaveBeenCalled();
    });

    it('logs a Redis failure and resolves without sending', async () => {
      await service.pushed(userId, { channelId: 'ch-1' });
      push.sendToUser.mockClear();
      const log = jest.spyOn(Logger.prototype, 'error').mockImplementation();
      redis.srem = jest.fn(() => {
        throw new Error('redis down');
      });

      await expect(
        service.read(userId, { channelId: 'ch-1' }),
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
        service.read(userId, { channelId: 'ch-1' }),
      ).resolves.toBeUndefined();

      expect(log).toHaveBeenCalled();
      expect(String(log.mock.calls[0][0])).toContain(userId);
    });
  });

  describe('readAll', () => {
    it('deletes the set and sends one all-read push when it had members', async () => {
      await service.pushed(userId, { channelId: 'ch-1' });
      await service.pushed(userId, { directMessageGroupId: 'dm-1' });
      push.sendToUser.mockClear();

      await service.readAll(userId);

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
          },
        },
        {
          urgency: 'high',
          ttlSeconds: NOTIFICATION_READ_PUSH_TTL_SECONDS,
          userAgentPrefix: NOTIFICATION_READ_PUSH_USER_AGENT_PREFIX,
        },
      );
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

      expect(redis.sets.get(shownKey)).toEqual(new Set(['channel:ch-1']));
      expect(push.sendToUser).not.toHaveBeenCalled();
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
