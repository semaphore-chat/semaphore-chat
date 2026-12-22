import { TestBed } from '@suites/unit';
import type { Mocked } from '@suites/doubles.jest';
import { HttpException, NotFoundException } from '@nestjs/common';
import { EventEmitter2 } from '@nestjs/event-emitter';
import { ChannelType } from '@prisma/client';
import { ErrorCode } from '@semaphore-chat/shared';
import { DatabaseService } from '@/database/database.service';
import { LivekitService } from '@/livekit/livekit.service';
import { REDIS_CLIENT } from '@/redis/redis.constants';
import { PermissionsService } from '@/roles/permissions.service';
import { RoomEvents } from '@/rooms/room-subscription.events';
import { createMockDatabase } from '@/test-utils';
import { VoicePresenceService } from '@/voice-presence/voice-presence.service';
import { SoundboardPlayService } from './soundboard-play.service';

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
  let permissions: Mocked<PermissionsService>;
  /**
   * Just answers: the limits are Redis behaviour, tested against a real one in
   * test/soundboard-limits.e2e-spec.ts.
   */
  let redis: Record<'set' | 'eval' | 'pttl' | 'del', jest.Mock>;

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
    redis = {
      set: jest.fn().mockResolvedValue('OK'),
      eval: jest.fn().mockResolvedValue([1, 'window-1']),
      pttl: jest.fn().mockResolvedValue(-2),
      del: jest.fn().mockResolvedValue(1),
    };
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
    permissions = unitRef.get(PermissionsService);
    permissions.getActiveTimeout.mockResolvedValue(null);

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

  it('refuses presence without a LiveKit participant', async () => {
    livekit.soundboardAudience.mockResolvedValue({
      senderConnected: false,
      hasLegacyListener: false,
    });
    const { status, body } = await refusal(play());
    expect(status).toBe(409);
    expect(body.errorCode).toBe(ErrorCode.SOUNDBOARD_NOT_IN_CALL);
  });

  it.each`
    change                   | status | errorCode
    ${'a server mute'}       | ${403} | ${ErrorCode.SOUNDBOARD_SERVER_MUTED}
    ${'a deafen'}            | ${409} | ${ErrorCode.SOUNDBOARD_DEAFENED}
    ${'leaving the call'}    | ${409} | ${ErrorCode.SOUNDBOARD_NOT_IN_CALL}
    ${'a community timeout'} | ${403} | ${undefined}
  `(
    'refuses when $change lands during the LiveKit lookup',
    async ({ change, status, errorCode }) => {
      livekit.soundboardAudience.mockImplementation(() => {
        if (change === 'a server mute') {
          presence.isServerMuted.mockResolvedValue(true);
        } else if (change === 'a deafen') {
          presence.getUserPresence.mockResolvedValue({
            ...present,
            isDeafened: true,
          } as never);
        } else if (change === 'leaving the call') {
          presence.getUserPresence.mockResolvedValue(null);
        } else {
          permissions.getActiveTimeout.mockResolvedValue({
            expiresAt: new Date(Date.now() + 60_000),
          });
        }
        return Promise.resolve({
          senderConnected: true,
          hasLegacyListener: false,
        });
      });

      const refused = await refusal(play());

      expect(refused.status).toBe(status);
      expect(refused.body.errorCode).toBe(errorCode);
      // The turn is given back: the script runs a second time
      expect(redis.eval).toHaveBeenCalledTimes(2);
    },
  );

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

  it('takes no turn for a press refused before the limits', async () => {
    presence.getUserPresence.mockResolvedValue(null);
    await refusal(play());
    expect(redis.set).not.toHaveBeenCalled();
    expect(redis.eval).not.toHaveBeenCalled();
  });

  it('lets a press through when only the limit commands fail', async () => {
    redis.set.mockRejectedValue(new Error('redis is down'));
    await expect(play()).resolves.toBeDefined();
  });

  it('503s play and stop when presence cannot be read', async () => {
    presence.getUserPresence.mockRejectedValue(new Error('redis is down'));
    expect((await refusal(play())).status).toBe(503);
    expect((await refusal(service.stop(userId, channelId, 'p'))).status).toBe(
      503,
    );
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

  it("stop carries the caller's own id", async () => {
    await service.stop(userId, channelId, 'play-1');
    expect(events.emit).toHaveBeenCalledWith(
      RoomEvents.SOUNDBOARD_SOUND_STOPPED,
      { playId: 'play-1', channelId, userId },
    );
  });

  it('stop from someone not in the call sends nothing', async () => {
    presence.getUserPresence.mockResolvedValue(null);
    await service.stop(userId, channelId, 'play-1');
    expect(events.emit).not.toHaveBeenCalled();
  });
});
