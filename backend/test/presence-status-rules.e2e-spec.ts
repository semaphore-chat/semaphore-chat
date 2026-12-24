import Redis from 'ioredis';
import { PresenceService } from '@/presence/presence.service';
import { REDIS_CLIENT } from '@/redis/redis.constants';
import { createE2eApp, E2eApp } from './helpers/e2e-app';

/**
 * How a user's status follows from their connections. The rules live in the
 * Lua script `updateStatus` runs, so they need a real Redis.
 */
describe('Presence status rules (e2e)', () => {
  let app: E2eApp;
  let presence: PresenceService;
  let redis: Redis;

  const grace = 5 * 60_000;
  const now = 10_000_000_000;

  beforeAll(async () => {
    app = await createE2eApp();
    presence = app.get(PresenceService);
    redis = app.get(REDIS_CLIENT);
  });

  afterAll(async () => {
    await app.close();
  });

  /** The status of a user with these connections seen, and these idle. */
  async function status(
    seen: Record<string, number>,
    idle: Record<string, string> = {},
  ) {
    const userId = `rules-${Math.random()}`;
    for (const [connection, at] of Object.entries(seen)) {
      await redis.zadd(`presence:seen:${userId}`, at, connection);
    }
    if (Object.keys(idle).length > 0) {
      await redis.hset(`presence:idle:${userId}`, idle);
    }
    return (await presence.updateStatus(userId, now)).status;
  }

  it('is offline with no live connection', async () => {
    await expect(status({})).resolves.toBe('offline');
    await expect(status({ stale: now - 10 * 60_000 })).resolves.toBe('offline');
  });

  it('is online while one connection is active', async () => {
    await expect(
      status({ a: now, b: now }, { a: String(now - grace * 2) }),
    ).resolves.toBe('online');
  });

  it('is online while any idle connection is under the grace', async () => {
    await expect(
      status(
        { a: now, b: now },
        { a: String(now - grace - 1), b: String(now - grace + 1) },
      ),
    ).resolves.toBe('online');
  });

  it('is idle once every connection has been idle for the grace', async () => {
    await expect(
      status(
        { a: now, b: now },
        { a: String(now - grace - 1), b: String(now - grace) },
      ),
    ).resolves.toBe('idle');
  });

  it('treats a legacy "1" idle value as idle since now', async () => {
    await expect(status({ a: now }, { a: '1' })).resolves.toBe('online');
  });

  it('ignores the idle time of a stale connection', async () => {
    await expect(
      status(
        { live: now, stale: now - 10 * 60_000 },
        { live: String(now - grace), stale: String(now) },
      ),
    ).resolves.toBe('idle');
  });
});
