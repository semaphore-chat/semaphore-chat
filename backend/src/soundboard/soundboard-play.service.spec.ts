/* eslint-disable @typescript-eslint/require-await -- the fake returns promises, as ioredis does */
import { TestBed } from '@suites/unit';
import type { Mocked } from '@suites/doubles.jest';
import { HttpException, NotFoundException } from '@nestjs/common';
import { EventEmitter2 } from '@nestjs/event-emitter';
import { ChannelType } from '@prisma/client';
import { ErrorCode } from '@semaphore-chat/shared';
import { DatabaseService } from '@/database/database.service';
import { LivekitService } from '@/livekit/livekit.service';
import { REDIS_CLIENT } from '@/redis/redis.constants';
import { RoomEvents } from '@/rooms/room-subscription.events';
import { createMockDatabase } from '@/test-utils';
import { VoicePresenceService } from '@/voice-presence/voice-presence.service';
import {
  SOUNDBOARD_CHANNEL_LIMIT,
  SoundboardPlayService,
} from './soundboard-play.service';

/** The Redis commands the limits use, kept in memory with a clock. */
class FakeRedis {
  now = 0;
  down = false;
  private readonly values = new Map<string, { n: number; until: number }>();

  private read(key: string) {
    const entry = this.values.get(key);
    return entry && entry.until > this.now ? entry : undefined;
  }

  private check() {
    if (this.down) throw new Error('redis is down');
  }

  async set(key: string, value: string | number, unit: 'PX', ttl: number) {
    this.check();
    if (this.read(key)) return null;
    this.values.set(key, { n: Number(value), until: this.now + ttl });
    void unit;
    return 'OK';
  }

  async pttl(key: string) {
    this.check();
    const entry = this.read(key);
    return entry ? entry.until - this.now : -2;
  }

  async del(key: string) {
    this.check();
    this.values.delete(key);
  }

  value(key: string) {
    return this.read(key)?.n;
  }

  multi() {
    const ops: (() => unknown)[] = [];
    const chain = {
      set: (key: string, n: number, unit: 'EX', seconds: number) => {
        void unit;
        ops.push(() => {
          if (!this.read(key)) {
            this.values.set(key, { n, until: this.now + seconds * 1000 });
          }
        });
        return chain;
      },
      incr: (key: string) => {
        ops.push(() => ++this.read(key)!.n);
        return chain;
      },
      decr: (key: string) => {
        ops.push(() => {
          const entry = this.read(key);
          if (entry) entry.n--;
        });
        return chain;
      },
      del: (key: string) => {
        ops.push(() => this.values.delete(key));
        return chain;
      },
      exec: async () => {
        this.check();
        return ops.map((op) => [null, op()]);
      },
    };
    return chain;
  }
}

describe('SoundboardPlayService', () => {
  const channelId = 'voice-1';
  const userId = 'user-1';
  const sound = {
    id: 'sound-1',
    communityId: 'comm-1',
    name: 'airhorn',
    emoji: null,
    fileId: 'file-1',
  };
  const present = { id: userId, isDeafened: false, isServerMuted: false };

  let service: SoundboardPlayService;
  let database: ReturnType<typeof createMockDatabase>;
  let presence: Mocked<VoicePresenceService>;
  let livekit: Mocked<LivekitService>;
  let events: Mocked<EventEmitter2>;
  let redis: FakeRedis;

  const play = (extra: { canSendTrack?: boolean } = {}, user = userId) =>
    service.play(user, channelId, { soundId: sound.id, ...extra });

  /** The status and body of the refusal. */
  async function refusal(promise: Promise<unknown>) {
    const error = await promise.then(
      () => {
        throw new Error('expected a refusal');
      },
      (e: unknown) => e as HttpException,
    );
    expect(events.emit).not.toHaveBeenCalled();
    return {
      status: error.getStatus(),
      body: error.getResponse() as {
        errorCode?: ErrorCode;
        retryAfterMs?: number;
      },
    };
  }

  beforeEach(async () => {
    database = createMockDatabase();
    redis = new FakeRedis();
    const { unit, unitRef } = await TestBed.solitary(SoundboardPlayService)
      .mock(DatabaseService)
      .final(database)
      .mock(REDIS_CLIENT)
      .final(redis)
      .compile();
    service = unit;
    presence = unitRef.get(VoicePresenceService);
    livekit = unitRef.get(LivekitService);
    events = unitRef.get(EventEmitter2);

    database.channel.findUnique.mockResolvedValue({
      type: ChannelType.VOICE,
      communityId: 'comm-1',
    });
    database.soundboardSound.findUnique.mockResolvedValue(sound);
    presence.getUserPresence.mockResolvedValue(present as never);
    presence.isServerMuted.mockResolvedValue(false);
    livekit.soundboardAudience.mockResolvedValue({
      senderConnected: true,
      hasLegacyListener: false,
    });
  });

  it('broadcasts the sound and answers with the same payload', async () => {
    const result = await play();

    expect(result).toEqual({
      playId: expect.any(String),
      channelId,
      communityId: 'comm-1',
      userId,
      soundId: sound.id,
      fileId: sound.fileId,
      name: 'airhorn',
      emoji: null,
      carrier: 'event',
    });
    expect(events.emit).toHaveBeenCalledWith(
      RoomEvents.SOUNDBOARD_SOUND_PLAYED,
      result,
    );
  });

  it('404s an unknown channel and a text channel', async () => {
    database.channel.findUnique.mockResolvedValueOnce(null);
    await expect(play()).rejects.toThrow(NotFoundException);
    database.channel.findUnique.mockResolvedValueOnce({
      type: ChannelType.TEXT,
      communityId: 'comm-1',
    });
    await expect(play()).rejects.toThrow(NotFoundException);
    expect(events.emit).not.toHaveBeenCalled();
  });

  it('404s an unknown sound', async () => {
    database.soundboardSound.findUnique.mockResolvedValue(null);
    expect((await refusal(play())).status).toBe(404);
  });

  it("404s another community's sound, like an unknown one", async () => {
    database.soundboardSound.findUnique.mockResolvedValue({
      ...sound,
      communityId: 'comm-2',
    });
    expect((await refusal(play())).status).toBe(404);
  });

  it('refuses someone with no presence in the call', async () => {
    presence.getUserPresence.mockResolvedValue(null);
    const { status, body } = await refusal(play());
    expect(status).toBe(409);
    expect(body.errorCode).toBe(ErrorCode.SOUNDBOARD_NOT_IN_CALL);
    expect(presence.getUserPresence).toHaveBeenCalledWith(channelId, userId);
  });

  it('refuses presence without a LiveKit participant, at no cost', async () => {
    livekit.soundboardAudience.mockResolvedValueOnce({
      senderConnected: false,
      hasLegacyListener: false,
    });
    const { status, body } = await refusal(play());
    expect(status).toBe(409);
    expect(body.errorCode).toBe(ErrorCode.SOUNDBOARD_NOT_IN_CALL);
    expect(redis.value(`soundboard:room:${channelId}`)).toBe(0);

    // No cooldown left behind
    await expect(play()).resolves.toBeDefined();
  });

  it('refuses a server-muted user (whatever RBAC said)', async () => {
    presence.isServerMuted.mockResolvedValue(true);
    const { status, body } = await refusal(play());
    expect(status).toBe(403);
    expect(body.errorCode).toBe(ErrorCode.SOUNDBOARD_SERVER_MUTED);
  });

  it('refuses a deafened user', async () => {
    presence.getUserPresence.mockResolvedValue({
      ...present,
      isDeafened: true,
    } as never);
    const { status, body } = await refusal(play());
    expect(status).toBe(409);
    expect(body.errorCode).toBe(ErrorCode.SOUNDBOARD_DEAFENED);
  });

  it('lets a self-muted user play (presence has no self mute)', async () => {
    await expect(play()).resolves.toMatchObject({ carrier: 'event' });
  });

  it('does not start the cooldown on a refused press', async () => {
    presence.getUserPresence.mockResolvedValueOnce(null);
    await refusal(play());
    await expect(play()).resolves.toBeDefined();
  });

  it('429s a second press within a second, and allows one after it', async () => {
    await play();
    events.emit.mockClear();
    redis.now += 400;
    const { status, body } = await refusal(play());
    expect(status).toBe(429);
    expect(body).toMatchObject({
      errorCode: ErrorCode.RATE_LIMITED,
      retryAfterMs: 600,
    });
    // It never reached LiveKit
    expect(livekit.soundboardAudience).toHaveBeenCalledTimes(1);

    redis.now += 600;
    await expect(play()).resolves.toBeDefined();
  });

  it('429s the 16th press in a channel within 10 seconds', async () => {
    for (let i = 0; i < SOUNDBOARD_CHANNEL_LIMIT; i++) {
      await play({}, `user-${i}`);
    }
    events.emit.mockClear();
    redis.now += 4000;
    const { status, body } = await refusal(play({}, 'late'));
    expect(status).toBe(429);
    expect(body.retryAfterMs).toBe(6000);
    // The refused user keeps no cooldown
    expect(redis.value('soundboard:cd:late')).toBeUndefined();

    redis.now += 6000;
    await expect(play({}, 'late')).resolves.toBeDefined();
  });

  it('plays when Redis fails', async () => {
    redis.down = true;
    await expect(play()).resolves.toBeDefined();
    await expect(play()).resolves.toBeDefined();
  });

  it.each`
    case                            | canSendTrack | audience                                               | carrier
    ${'everyone plays events'}      | ${true}      | ${{ senderConnected: true, hasLegacyListener: false }} | ${'event'}
    ${'one old client'}             | ${true}      | ${{ senderConnected: true, hasLegacyListener: true }}  | ${'track'}
    ${'old client, cannot publish'} | ${false}     | ${{ senderConnected: true, hasLegacyListener: true }}  | ${'event'}
    ${'old client, flag missing'}   | ${undefined} | ${{ senderConnected: true, hasLegacyListener: true }}  | ${'event'}
    ${'LiveKit cannot say'}         | ${true}      | ${null}                                                | ${'event'}
  `('carrier with $case is $carrier', async (row) => {
    livekit.soundboardAudience.mockResolvedValue(row.audience);
    await expect(
      play({ canSendTrack: row.canSendTrack }),
    ).resolves.toMatchObject({ carrier: row.carrier });
  });

  it("stop carries the caller's own id", () => {
    service.stop(userId, channelId, 'play-1');
    expect(events.emit).toHaveBeenCalledWith(
      RoomEvents.SOUNDBOARD_SOUND_STOPPED,
      { playId: 'play-1', channelId, userId },
    );
  });
});
