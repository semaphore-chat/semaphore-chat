import { TestBed } from '@suites/unit';
import type { Mocked } from '@suites/doubles.jest';
import { EventEmitter2 } from '@nestjs/event-emitter';
import { ChannelType, RbacActions } from '@prisma/client';
import { DatabaseService } from '@/database/database.service';
import { LivekitService } from '@/livekit/livekit.service';
import { PermissionsService } from '@/roles/permissions.service';
import { REDIS_CLIENT } from '@/redis/redis.constants';
import { RoomEvents } from '@/rooms/room-subscription.events';
import { createMockDatabase } from '@/test-utils';
import { VoicePresenceService } from '@/voice-presence/voice-presence.service';
import {
  ENTRANCE_COOLDOWN_MS,
  ENTRANCE_MAX_MS,
  ENTRANCE_SETTLE_MS,
  EntranceSoundService,
} from './entrance-sound.service';

describe('EntranceSoundService', () => {
  const userId = 'user-1';
  const channelId = 'channel-1';
  const otherChannel = 'channel-2';
  const communityId = 'comm-1';
  const sound = {
    id: 'sound-1',
    fileId: 'file-1',
    name: 'airhorn',
    emoji: '📯',
  };
  const joined = { userId, channelId };
  type Audience = {
    senderConnected: boolean;
    hasLegacyListener: boolean;
  } | null;

  let service: EntranceSoundService;
  let database: ReturnType<typeof createMockDatabase>;
  let events: Mocked<EventEmitter2>;
  let presence: Mocked<VoicePresenceService>;
  let permissions: Mocked<PermissionsService>;
  let livekit: Mocked<LivekitService>;
  let redis: { set: jest.Mock; eval: jest.Mock };

  const played = () =>
    events.emit.mock.calls.filter(
      ([event]) => event === RoomEvents.SOUNDBOARD_SOUND_PLAYED,
    );
  const stopped = () =>
    events.emit.mock.calls.filter(
      ([event]) => event === RoomEvents.SOUNDBOARD_SOUND_STOPPED,
    );

  /** Lets the awaited reads reach the settle timer. */
  async function start(event = joined): Promise<{ done: Promise<void> }> {
    const done = service.onJoined(event);
    for (let i = 0; i < 20; i++) await Promise.resolve();
    return { done };
  }

  async function finish(
    done: Promise<void>,
    ms: number = ENTRANCE_SETTLE_MS,
  ): Promise<void> {
    await jest.advanceTimersByTimeAsync(ms);
    await done;
  }

  async function joinAndSettle(event = joined): Promise<void> {
    const { done } = await start(event);
    await finish(done);
  }

  /** Runs a join whose state changes while the LiveKit lookup is pending. */
  async function changeDuringAudience(change: () => void): Promise<void> {
    let settle!: (value: Audience) => void;
    const pending = new Promise<Audience>((resolve) => {
      settle = resolve;
    });
    livekit.soundboardAudience.mockImplementationOnce(() => pending);
    const { done } = await start();
    await jest.advanceTimersByTimeAsync(ENTRANCE_SETTLE_MS);
    for (let i = 0; i < 20; i++) await Promise.resolve();
    expect(livekit.soundboardAudience).toHaveBeenCalled();
    change();
    settle({ senderConnected: true, hasLegacyListener: false });
    await done;
    expect(played()).toHaveLength(0);
  }

  beforeEach(async () => {
    database = createMockDatabase();
    const store = new Map<string, { value: string; expiresAt: number }>();
    const windows = new Map<
      string,
      { id: string; n: number; expiresAt: number }
    >();
    redis = {
      set: jest.fn((key: string, value: string, ...args: unknown[]) => {
        const now = Date.now();
        const current = store.get(key);
        if (current && current.expiresAt <= now) store.delete(key);
        const px = args.indexOf('PX');
        const ttl = px >= 0 ? Number(args[px + 1]) : undefined;
        if (args.includes('NX') && store.has(key)) return null;
        store.set(key, {
          value,
          expiresAt: ttl === undefined ? Infinity : now + ttl,
        });
        return 'OK';
      }),
      eval: jest.fn(
        (
          _script: string,
          _numKeys: number,
          key: string,
          id: string,
          windowMs: unknown,
          limit: unknown,
        ) => {
          const now = Date.now();
          let window = windows.get(key);
          if (!window || window.expiresAt <= now) {
            window = {
              id: String(id),
              n: 0,
              expiresAt: now + Number(windowMs),
            };
            windows.set(key, window);
          }
          if (window.n >= Number(limit)) return [0, ''];
          window.n++;
          return [1, window.id];
        },
      ),
    };
    const { unit, unitRef } = await TestBed.solitary(EntranceSoundService)
      .mock(DatabaseService)
      .final(database)
      .mock(REDIS_CLIENT)
      .final(redis)
      .compile();
    service = unit;
    events = unitRef.get(EventEmitter2);
    presence = unitRef.get(VoicePresenceService);
    permissions = unitRef.get(PermissionsService);
    livekit = unitRef.get(LivekitService);

    jest.useFakeTimers();
    database.channel.findUnique.mockResolvedValue({
      type: ChannelType.VOICE,
      communityId,
    });
    database.entranceSound.findUnique.mockResolvedValue({ sound });
    presence.recentlyLeft.mockResolvedValue(false);
    presence.getUserPresence.mockResolvedValue({
      id: userId,
      username: 'u',
      joinedAt: new Date(),
      isDeafened: false,
      isServerMuted: false,
    });
    presence.isServerMuted.mockResolvedValue(false);
    permissions.userHasChannelActions.mockResolvedValue(true);
    permissions.getActiveTimeout.mockResolvedValue(null);
    livekit.soundboardAudience.mockResolvedValue({
      senderConnected: true,
      hasLegacyListener: false,
    });
  });

  afterEach(() => {
    service.onModuleDestroy();
    jest.useRealTimers();
    jest.clearAllMocks();
  });

  it('plays the chosen sound once with the entrance payload', async () => {
    await joinAndSettle();

    expect(played()).toEqual([
      [
        RoomEvents.SOUNDBOARD_SOUND_PLAYED,
        {
          playId: expect.any(String),
          channelId,
          communityId,
          userId,
          soundId: sound.id,
          fileId: sound.fileId,
          name: sound.name,
          emoji: sound.emoji,
          carrier: 'event',
          entrance: true,
        },
      ],
    ]);
    expect(stopped()).toHaveLength(0);
  });

  it('stops the same play after 6 seconds', async () => {
    await joinAndSettle();
    const { playId } = played()[0][1] as { playId: string };

    await jest.advanceTimersByTimeAsync(ENTRANCE_MAX_MS - 1);
    expect(stopped()).toHaveLength(0);

    await jest.advanceTimersByTimeAsync(1);
    expect(stopped()).toEqual([
      [RoomEvents.SOUNDBOARD_SOUND_STOPPED, { playId, channelId, userId }],
    ]);
  });

  it('returns before the settle wait finishes', async () => {
    const done = service.onJoined(joined);
    for (let i = 0; i < 20; i++) await Promise.resolve();

    expect(jest.getTimerCount()).toBe(1);
    expect(played()).toHaveLength(0);

    await finish(done);
    expect(played()).toHaveLength(1);
  });

  it('stops when there is no choice, a deleted sound, or not a voice channel', async () => {
    database.entranceSound.findUnique.mockResolvedValueOnce(null);
    await joinAndSettle();
    expect(played()).toHaveLength(0);

    database.entranceSound.findUnique.mockResolvedValueOnce({ sound: null });
    await joinAndSettle();
    expect(played()).toHaveLength(0);

    database.channel.findUnique.mockResolvedValueOnce({
      type: ChannelType.TEXT,
      communityId,
    });
    await joinAndSettle();
    expect(played()).toHaveLength(0);
    expect(presence.recentlyLeft).not.toHaveBeenCalled();
  });

  it('stops for a DM call or unknown channel', async () => {
    database.channel.findUnique.mockResolvedValue(null);

    await joinAndSettle();

    expect(played()).toHaveLength(0);
    expect(database.entranceSound.findUnique).not.toHaveBeenCalled();
  });

  it('stops when presence is gone or deafened', async () => {
    presence.getUserPresence.mockResolvedValueOnce(null);
    await joinAndSettle();
    expect(played()).toHaveLength(0);

    presence.getUserPresence.mockResolvedValueOnce({
      id: userId,
      username: 'u',
      joinedAt: new Date(),
      isDeafened: true,
      isServerMuted: false,
    });
    await joinAndSettle();
    expect(played()).toHaveLength(0);

    await jest.advanceTimersByTimeAsync(ENTRANCE_MAX_MS);
    expect(played()).toHaveLength(0);
  });

  it('stops when server-muted', async () => {
    presence.isServerMuted.mockResolvedValue(true);

    await joinAndSettle();

    expect(played()).toHaveLength(0);
  });

  it('stops when the presence is server-muted even if isServerMuted answers false', async () => {
    presence.getUserPresence.mockResolvedValue({
      id: userId,
      username: 'u',
      joinedAt: new Date(),
      isDeafened: false,
      isServerMuted: true,
    });
    presence.isServerMuted.mockResolvedValue(false);

    await joinAndSettle();

    expect(played()).toHaveLength(0);
  });

  it('stops when the person leaves during the LiveKit lookup', async () => {
    await changeDuringAudience(() => {
      presence.recentlyLeft.mockResolvedValue(true);
    });
  });

  it('stops when server-muted during the LiveKit lookup', async () => {
    await changeDuringAudience(() => {
      presence.isServerMuted.mockResolvedValue(true);
    });
  });

  it('stops when deafened during the LiveKit lookup', async () => {
    await changeDuringAudience(() => {
      presence.getUserPresence.mockResolvedValue({
        id: userId,
        username: 'u',
        joinedAt: new Date(),
        isDeafened: true,
        isServerMuted: false,
      });
    });
  });

  it('stops when timed out during the LiveKit lookup', async () => {
    await changeDuringAudience(() => {
      permissions.getActiveTimeout.mockResolvedValue({
        expiresAt: new Date(Date.now() + 60_000),
      });
    });
  });

  it('stays silent when the module stops during the LiveKit lookup', async () => {
    let settle!: (value: Audience) => void;
    const pending = new Promise<Audience>((resolve) => {
      settle = resolve;
    });
    livekit.soundboardAudience.mockImplementationOnce(() => pending);
    const { done } = await start();
    await jest.advanceTimersByTimeAsync(ENTRANCE_SETTLE_MS);
    for (let i = 0; i < 20; i++) await Promise.resolve();
    expect(livekit.soundboardAudience).toHaveBeenCalled();
    service.onModuleDestroy();
    settle({ senderConnected: true, hasLegacyListener: false });
    await done;

    expect(played()).toHaveLength(0);
    expect(jest.getTimerCount()).toBe(0);
  });

  it('stops without Join, Speak or Use soundboard in the channel', async () => {
    permissions.userHasChannelActions.mockResolvedValue(false);

    await joinAndSettle();

    expect(played()).toHaveLength(0);
    expect(permissions.userHasChannelActions).toHaveBeenCalledWith(
      userId,
      channelId,
      [
        RbacActions.JOIN_CHANNEL,
        RbacActions.SPEAK,
        RbacActions.READ_SOUNDBOARD_SOUND,
      ],
    );
  });

  it('stops when timed out', async () => {
    permissions.getActiveTimeout.mockResolvedValue({
      expiresAt: new Date(Date.now() + 60_000),
    });

    await joinAndSettle();

    expect(played()).toHaveLength(0);
  });

  it('stops when LiveKit cannot say who is connected, or nobody is', async () => {
    livekit.soundboardAudience.mockResolvedValueOnce(null);
    await joinAndSettle();
    expect(played()).toHaveLength(0);

    livekit.soundboardAudience.mockResolvedValueOnce({
      senderConnected: false,
      hasLegacyListener: false,
    });
    await joinAndSettle();
    expect(played()).toHaveLength(0);
  });

  it('stops after a recent leave of the same channel', async () => {
    presence.recentlyLeft.mockResolvedValue(true);

    await joinAndSettle();

    expect(played()).toHaveLength(0);
  });

  it('stops when the right, mute, deafen or sound changes during the wait', async () => {
    let { done } = await start();
    permissions.userHasChannelActions.mockResolvedValue(false);
    await finish(done);
    expect(played()).toHaveLength(0);

    ({ done } = await start());
    presence.isServerMuted.mockResolvedValue(true);
    await finish(done);
    expect(played()).toHaveLength(0);

    presence.isServerMuted.mockResolvedValue(false);
    ({ done } = await start());
    presence.getUserPresence.mockResolvedValue({
      id: userId,
      username: 'u',
      joinedAt: new Date(),
      isDeafened: true,
      isServerMuted: false,
    });
    await finish(done);
    expect(played()).toHaveLength(0);

    presence.getUserPresence.mockResolvedValue({
      id: userId,
      username: 'u',
      joinedAt: new Date(),
      isDeafened: false,
      isServerMuted: false,
    });
    permissions.userHasChannelActions.mockResolvedValue(true);
    const changed = {
      id: 'sound-2',
      fileId: 'file-2',
      name: 'ding',
      emoji: null,
    };
    database.entranceSound.findUnique
      .mockResolvedValueOnce({ sound })
      .mockResolvedValueOnce({ sound: changed });
    await joinAndSettle();
    expect(played()).toEqual([
      [
        RoomEvents.SOUNDBOARD_SOUND_PLAYED,
        expect.objectContaining({
          soundId: changed.id,
          fileId: changed.fileId,
          name: changed.name,
          emoji: null,
        }),
      ],
    ]);

    database.entranceSound.findUnique
      .mockResolvedValueOnce({ sound })
      .mockResolvedValueOnce({ sound: null });
    await joinAndSettle();
    expect(played()).toHaveLength(1);
  });

  it('stops when the person leaves during the wait', async () => {
    let left = false;
    presence.recentlyLeft.mockImplementation(() => Promise.resolve(left));
    const { done } = await start();
    left = true;

    await finish(done);

    expect(played()).toHaveLength(0);
  });

  it('join, leave, join within a second gives at most one', async () => {
    let left = false;
    presence.recentlyLeft.mockImplementation(() => Promise.resolve(left));
    const first = await start();
    left = true;
    const second = await start();

    await finish(first.done);
    await finish(second.done, 0);

    expect(played()).toHaveLength(0);
  });

  it('plays a second channel for the same person once the window allows it', async () => {
    presence.recentlyLeft.mockImplementation((channel: string) =>
      Promise.resolve(channel === channelId),
    );

    await joinAndSettle({ userId, channelId: otherChannel });

    expect(played()).toHaveLength(1);
  });

  it('stays silent when the person played in the last 10 seconds', async () => {
    await joinAndSettle();
    expect(played()).toHaveLength(1);

    await joinAndSettle({ userId, channelId: otherChannel });
    expect(played()).toHaveLength(1);

    await jest.advanceTimersByTimeAsync(ENTRANCE_COOLDOWN_MS - 1000);
    await joinAndSettle({ userId, channelId: otherChannel });
    expect(played()).toHaveLength(2);
  });

  it('stays silent after a play for the rest of the 5 minutes in that channel', async () => {
    let left = false;
    presence.recentlyLeft.mockImplementation(() => Promise.resolve(left));
    await joinAndSettle();
    expect(played()).toHaveLength(1);

    await jest.advanceTimersByTimeAsync(ENTRANCE_COOLDOWN_MS);
    left = true;
    await joinAndSettle();
    expect(played()).toHaveLength(1);
  });

  it('does not queue when the channel window is full', async () => {
    const roomKey = `soundboard:room:${channelId}`;
    for (let i = 0; i < 15; i++) {
      await redis.eval('', 1, roomKey, `w-${i}`, 10_000, 15);
    }

    await joinAndSettle();

    expect(played()).toHaveLength(0);
    await jest.advanceTimersByTimeAsync(ENTRANCE_MAX_MS + ENTRANCE_COOLDOWN_MS);
    expect(played()).toHaveLength(0);
  });

  it('is silent and does not throw when the database or Redis fails', async () => {
    database.entranceSound.findUnique.mockRejectedValueOnce(
      new Error('database down'),
    );
    await expect(joinAndSettle()).resolves.toBeUndefined();
    expect(played()).toHaveLength(0);

    redis.set.mockRejectedValueOnce(new Error('redis down'));
    await expect(joinAndSettle()).resolves.toBeUndefined();
    expect(played()).toHaveLength(0);

    redis.eval.mockRejectedValueOnce(new Error('redis down'));
    await expect(joinAndSettle()).resolves.toBeUndefined();
    expect(played()).toHaveLength(0);
  });

  it('clears the settle timer on module destroy', async () => {
    const { done } = await start();
    expect(jest.getTimerCount()).toBe(1);

    service.onModuleDestroy();
    expect(jest.getTimerCount()).toBe(0);

    await jest.advanceTimersByTimeAsync(ENTRANCE_SETTLE_MS * 2);
    await done;
    expect(played()).toHaveLength(0);
  });

  it('clears the stop timer on module destroy', async () => {
    await joinAndSettle();
    expect(played()).toHaveLength(1);
    expect(jest.getTimerCount()).toBe(1);

    service.onModuleDestroy();
    expect(jest.getTimerCount()).toBe(0);

    await jest.advanceTimersByTimeAsync(ENTRANCE_MAX_MS);
    expect(stopped()).toHaveLength(0);
  });
});
