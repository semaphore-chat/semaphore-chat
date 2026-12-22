import { HttpException } from '@nestjs/common';
import { EventEmitter2 } from '@nestjs/event-emitter';
import { ChannelType } from '@prisma/client';
import { randomUUID } from 'node:crypto';
import Redis from 'ioredis';
import type { DatabaseService } from '@/database/database.service';
import type { LivekitService } from '@/livekit/livekit.service';
import type { PermissionsService } from '@/roles/permissions.service';
import {
  SOUNDBOARD_CHANNEL_LIMIT,
  SoundboardPlayService,
} from '@/soundboard/soundboard-play.service';
import type { VoicePresenceService } from '@/voice-presence/voice-presence.service';

/** The soundboard's limits against a real Redis; everything else is faked. */
describe('soundboard play limits (e2e)', () => {
  let redis: Redis;
  let service: SoundboardPlayService;
  /** Runs during the LiveKit lookup, then answers whether the sender is there. */
  let lookup: () => Promise<boolean>;
  let channelId: string;
  let roomKey: string;

  const cooldownKey = (user: string) => `soundboard:cd:${user}`;
  const play = (user: string = randomUUID()) =>
    service.play(user, channelId, { soundId: 'sound-1' });
  const refusal = async (press: Promise<unknown>) => {
    const error = await press.then(
      () => {
        throw new Error('expected a refusal');
      },
      (e: unknown) => e as HttpException,
    );
    return {
      status: error.getStatus(),
      body: error.getResponse() as { retryAfterMs?: number },
    };
  };
  const fill = async (presses: number) => {
    for (let i = 0; i < presses; i++) await play();
  };

  beforeAll(() => {
    redis = new Redis({
      host: process.env.REDIS_HOST || 'localhost',
      port: parseInt(process.env.REDIS_PORT || '6379', 10),
      password: process.env.REDIS_PASSWORD || undefined,
      db: parseInt(process.env.REDIS_DB || '0', 10),
    });
    service = new SoundboardPlayService(
      {
        channel: {
          findUnique: () => ({ type: ChannelType.VOICE, communityId: 'c' }),
        },
        soundboardSound: { findUnique: () => ({ communityId: 'c' }) },
      } as unknown as DatabaseService,
      {
        getUserPresence: () => Promise.resolve({ isDeafened: false }),
        isServerMuted: () => Promise.resolve(false),
      } as unknown as VoicePresenceService,
      {
        soundboardAudience: async () => ({
          senderConnected: await lookup(),
          hasLegacyListener: false,
        }),
      } as unknown as LivekitService,
      new EventEmitter2(),
      {
        getActiveTimeout: () => Promise.resolve(null),
      } as unknown as PermissionsService,
      redis,
    );
  });

  beforeEach(() => {
    lookup = () => Promise.resolve(true);
    channelId = randomUUID();
    roomKey = `soundboard:room:${channelId}`;
  });

  afterAll(async () => {
    const keys = await redis.keys('soundboard:*');
    if (keys.length) await redis.del(...keys);
    await redis.quit();
  });

  it('gives one user a press per second', async () => {
    const user = randomUUID();
    await play(user);
    const ttl = await redis.pttl(cooldownKey(user));
    expect(ttl).toBeGreaterThan(0);
    expect(ttl).toBeLessThanOrEqual(1000);

    const { status, body } = await refusal(play(user));
    expect(status).toBe(429);
    expect(body.retryAfterMs).toBeLessThanOrEqual(1000);

    // As when the second is over
    await redis.del(cooldownKey(user));
    await expect(play(user)).resolves.toBeDefined();
  });

  it('lets 15 presses through per channel window and 429s the 16th', async () => {
    await fill(SOUNDBOARD_CHANNEL_LIMIT);
    const late = randomUUID();
    const { status, body } = await refusal(play(late));
    expect(status).toBe(429);
    expect(body.retryAfterMs).toBeGreaterThan(0);
    expect(body.retryAfterMs).toBeLessThanOrEqual(10_000);
    expect(await redis.exists(cooldownKey(late))).toBe(0);
    expect(await redis.hget(roomKey, 'n')).toBe('15');
  });

  it('ends the window 10 seconds after its first press', async () => {
    await play();
    const first = await redis.pttl(roomKey);
    expect(first).toBeGreaterThan(5000);
    expect(first).toBeLessThanOrEqual(10_000);

    // Later presses don't push the end back
    await redis.pexpire(roomKey, 5000);
    await play();
    expect(await redis.pttl(roomKey)).toBeLessThanOrEqual(5000);
  });

  it('gives a press LiveKit refuses its place and cooldown back', async () => {
    await play();
    const user = randomUUID();
    lookup = () => Promise.resolve(false);
    expect((await refusal(play(user))).status).toBe(409);
    expect(await redis.hget(roomKey, 'n')).toBe('1');
    expect(await redis.exists(cooldownKey(user))).toBe(0);
  });

  it('gives a place back after others pressed in the same window', async () => {
    lookup = async () => {
      lookup = () => Promise.resolve(true);
      await play(); // someone else, during this press's lookup
      return false;
    };
    await refusal(play());
    expect(await redis.hget(roomKey, 'n')).toBe('1');
  });

  it('leaves no key behind when the window ends during the lookup', async () => {
    lookup = async () => {
      await redis.del(roomKey); // as when it expires
      return false;
    };
    await refusal(play());
    expect(await redis.exists(roomKey)).toBe(0);
  });

  it("never takes a late give-back from the next window's count", async () => {
    lookup = async () => {
      await redis.del(roomKey); // the window ends...
      lookup = () => Promise.resolve(true);
      await play(); // ...and the next one starts
      return false;
    };
    await refusal(play());
    expect(await redis.hget(roomKey, 'n')).toBe('1');
    expect(await redis.pttl(roomKey)).toBeGreaterThan(0);

    await fill(SOUNDBOARD_CHANNEL_LIMIT - 1);
    expect((await refusal(play())).status).toBe(429);
  });

  it("leaves a later press's cooldown alone", async () => {
    const user = randomUUID();
    lookup = async () => {
      await redis.set(cooldownKey(user), 'a later press', 'PX', 1000);
      return false;
    };
    await refusal(play(user));
    expect(await redis.get(cooldownKey(user))).toBe('a later press');
  });

  it('gives a stuck counter an expiry, so the channel heals', async () => {
    await redis.hset(roomKey, 'id', 'stuck', 'n', SOUNDBOARD_CHANNEL_LIMIT);
    expect((await refusal(play())).status).toBe(429);
    const ttl = await redis.pttl(roomKey);
    expect(ttl).toBeGreaterThan(0);
    expect(ttl).toBeLessThanOrEqual(10_000);
  });
});
