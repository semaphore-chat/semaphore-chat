import { EventEmitter2 } from '@nestjs/event-emitter';
import { ServerEvents } from '@semaphore-chat/shared';
import type Redis from 'ioredis';
import { LivekitService } from '@/livekit/livekit.service';
import { LivekitReplayService } from '@/livekit/livekit-replay.service';
import { REDIS_CLIENT } from '@/redis/redis.constants';
import { ChannelAccessService } from '@/roles/channel-access.service';
import { VoicePresenceService } from '@/voice-presence/voice-presence.service';
import { WebsocketService } from '@/websocket/websocket.service';
import { authzFixture, AuthzFixture } from './helpers/authz-fixture';

/**
 * Voice presence whose data expired without a leave, against real Redis: it is
 * removed and announced once, unless the user is back or may still be there.
 */
describe('Expired voice presence (e2e)', () => {
  const names = ['owner', 'alice', 'bob'] as const;
  type Who = (typeof names)[number];
  let f: AuthzFixture<Who>;
  let voice: VoicePresenceService;
  let livekit: LivekitService;
  let redis: Redis;
  let channel: string;
  let dm: string;
  let send: jest.SpyInstance;

  // A LiveKit whose rooms the tests fill: who is connected, in which session
  const NOW = 0;
  const LONG_AGO = 10 * 60 * 1000;
  const rooms = new Map<string, Map<string, object>>();
  let livekitDown = false;
  let onAsk: (() => Promise<void>) | undefined;
  const connect = (room: string, who: Who, sid: string, ageMs = LONG_AGO) => {
    const joinedAtMs = Date.now() - ageMs;
    const participants = rooms.get(room) ?? new Map<string, object>();
    rooms.set(room, participants);
    participants.set(f.id[who], {
      identity: f.id[who],
      sid,
      joinedAt: BigInt(Math.floor(joinedAtMs / 1000)),
      joinedAtMs: BigInt(joinedAtMs),
    });
  };
  const ask = async (room: string) => {
    if (livekitDown) throw new Error('down');
    const found = rooms.get(room) ?? new Map<string, object>();
    await onAsk?.();
    return found;
  };
  const fakeLivekit = {
    listParticipants: async (room: string) => [...(await ask(room)).values()],
    getParticipant: async (room: string, identity: string) => {
      const found = (await ask(room)).get(identity);
      if (found) return found;
      throw Object.assign(new Error('no participant'), {
        status: 404,
        code: 'not_found',
      });
    },
  };

  const channelMembers = () =>
    redis.smembers(`voice_presence:channel:${channel}:members`);
  const dmMembers = () => redis.smembers(`dm_voice_presence:dm:${dm}:members`);
  const expireChannel = (who: Who) =>
    redis.del(`voice_presence:user:${channel}:${f.id[who]}`);
  const expireDm = (who: Who) =>
    redis.del(`dm_voice_presence:user:${dm}:${f.id[who]}`);
  const clearPresence = async () => {
    const keys = await redis.keys('*voice_presence*');
    if (keys.length) await redis.del(...keys);
  };
  const join = (room: string, who: Who, sid?: string) =>
    voice.handleWebhookParticipantJoined(
      room,
      f.id[who],
      undefined,
      undefined,
      sid,
    );
  const started = () => sent(ServerEvents.DM_VOICE_CALL_STARTED);
  const ended = () => sent(ServerEvents.DM_VOICE_CALL_ENDED);
  const sent = (event: ServerEvents) =>
    (send.mock.calls as [string, ServerEvents, unknown][]).filter(
      ([, name]) => name === event,
    );

  beforeAll(async () => {
    f = await authzFixture('voiceexpiry', names);
    const c = await f.community();
    await f.join(c.id, 'alice', 'bob');
    channel = c.generalChannel;
    const res = await f
      .http()
      .post('/api/direct-messages')
      .set('Authorization', f.bearer('alice'))
      .send({ userIds: [f.id.bob] })
      .expect(201);
    dm = (res.body as { id: string }).id;
    voice = f.app.get(VoicePresenceService);
    livekit = f.app.get(LivekitService);
    redis = f.app.get<Redis>(REDIS_CLIENT);
  });

  afterAll(async () => {
    await f.app.close();
  });

  beforeEach(async () => {
    await clearPresence();
    rooms.clear();
    livekitDown = false;
    onAsk = undefined;
    jest.replaceProperty(
      livekit as unknown as { roomServiceClient: unknown },
      'roomServiceClient',
      fakeLivekit,
    );
    send = jest.spyOn(f.app.get(WebsocketService), 'sendToRoom');
  });

  afterEach(() => {
    jest.restoreAllMocks();
  });

  describe('leave after the data expired', () => {
    it('removes a channel member and announces it once', async () => {
      await join(channel, 'alice');
      await expireChannel('alice');

      await voice.handleWebhookParticipantLeft(channel, f.id.alice);
      await voice.handleWebhookParticipantLeft(channel, f.id.alice);

      expect(await channelMembers()).toEqual([]);
      expect(await voice.getUserVoiceChannels(f.id.alice)).toEqual([]);
      expect(sent(ServerEvents.VOICE_CHANNEL_USER_LEFT)).toHaveLength(1);
    });

    it('ends a DM call', async () => {
      await join(dm, 'alice');
      await expireDm('alice');

      await voice.handleWebhookParticipantLeft(dm, f.id.alice);

      expect(await dmMembers()).toEqual([]);
      expect(sent(ServerEvents.DM_VOICE_USER_LEFT)).toHaveLength(1);
      expect(sent(ServerEvents.DM_VOICE_CALL_ENDED)).toHaveLength(1);
    });
  });

  describe('a late leave of an old session', () => {
    const cases = [
      ['channel', () => channel, expireChannel, channelMembers],
      ['DM call', () => dm, expireDm, dmMembers],
    ] as const;

    it.each(cases)(
      'keeps someone connected to a %s in a newer one',
      async (_, room, expire, members) => {
        await join(room(), 'alice', 'S1');
        await expire('alice');
        connect(room(), 'alice', 'S2');
        send.mockClear();

        await voice.handleWebhookParticipantLeft(room(), f.id.alice, 'S1');

        expect(await members()).toEqual([f.id.alice]);
        expect(send).not.toHaveBeenCalled();
      },
    );

    it.each(cases)(
      'keeps them in a %s when only the stored session is unknown',
      async (_, room, _expire, members) => {
        await join(room(), 'alice');
        connect(room(), 'alice', 'S2');

        await voice.handleWebhookParticipantLeft(room(), f.id.alice, 'S1');

        expect(await members()).toEqual([f.id.alice]);
      },
    );

    it.each(cases)(
      'removes them from a %s when it was their last one',
      async (_, room, expire, members) => {
        await join(room(), 'alice', 'S1');
        await expire('alice');
        // LiveKit may still list the session that is leaving
        connect(room(), 'alice', 'S1');

        await voice.handleWebhookParticipantLeft(room(), f.id.alice, 'S1');

        expect(await members()).toEqual([]);
      },
    );
  });

  it('an expiry in one channel leaves the replay recording of another', async () => {
    const other = (await f.community()).generalChannel;
    const session = (channelId: string) =>
      f.db.egressSession.create({
        data: {
          egressId: `egress-${channelId}`,
          userId: f.id.alice,
          roomName: channelId,
          channelId,
          segmentPath: `none-${channelId}`,
          status: 'active',
          startedAt: new Date(),
        },
      });
    const status = async (id: string) =>
      (await f.db.egressSession.findUniqueOrThrow({ where: { id } })).status;
    const recording = await session(other);

    await join(channel, 'alice');
    await expireChannel('alice');
    const stopped = jest.spyOn(
      LivekitReplayService.prototype,
      'stopReplayBuffer',
    );
    await voice.reconcileExpiredPresence();
    await Promise.allSettled(
      stopped.mock.results.map(({ value }) => value as Promise<unknown>),
    );

    expect(stopped).toHaveBeenCalledTimes(1);
    expect(await status(recording.id)).toBe('active');
  });

  describe('the call after an unclean end', () => {
    describe("the caller's heartbeat races the webhook", () => {
      const heartbeat = () => voice.refreshDmPresence(dm, f.id.alice);
      const webhook = () => join(dm, 'alice', 'S2');

      it.each([
        ['heartbeat first', () => heartbeat().then(webhook)],
        ['webhook first', () => webhook().then(heartbeat)],
        ['both at once', () => Promise.all([heartbeat(), webhook()])],
      ])('rings once: %s', async (_, redial) => {
        await join(dm, 'alice', 'S1');
        await expireDm('alice');
        connect(dm, 'alice', 'S2', NOW);
        send.mockClear();

        await redial();

        expect(started()).toHaveLength(1);
        expect(ended()).toHaveLength(1);
        expect(await dmMembers()).toEqual([f.id.alice]);
        expect(await voice.getDmCallId(dm)).not.toBeNull();
      });

      it('rings by the heartbeat alone when the webhook is lost', async () => {
        await join(dm, 'alice', 'S1');
        await expireDm('alice');
        connect(dm, 'alice', 'S2', NOW);
        send.mockClear();

        await heartbeat();

        expect(started()).toHaveLength(1);
      });

      it('rings by the webhook when the heartbeat could not ask LiveKit', async () => {
        await join(dm, 'alice', 'S1');
        await expireDm('alice');
        livekitDown = true;
        send.mockClear();

        await heartbeat();
        expect(started()).toHaveLength(0);
        await webhook();
        expect(started()).toHaveLength(1);
        // The same webhook delivered again
        await webhook();
        expect(started()).toHaveLength(1);
      });
    });

    describe('a running call does not ring again', () => {
      it.each([
        ['the only one left', () => expireDm('alice')],
        ['no longer listed', () => clearPresence()],
      ])(
        'after a restart, for a heartbeat of someone %s',
        async (_, restart) => {
          await join(dm, 'alice', 'S1');
          await restart();
          connect(dm, 'alice', 'S1');
          send.mockClear();

          await voice.refreshDmPresence(dm, f.id.alice);

          expect(started()).toHaveLength(0);
          expect(ended()).toHaveLength(0);
          expect(await voice.getDmPresence(dm)).toHaveLength(1);
        },
      );

      it.each([
        ['with live presence', false],
        ['after a restart', true],
      ])('for a reconnect in a new session %s', async (_, expired) => {
        await join(dm, 'alice', 'S1');
        await join(dm, 'bob', 'B1');
        if (expired) {
          await expireDm('alice');
          await expireDm('bob');
        }
        connect(dm, 'bob', 'B1');
        connect(dm, 'alice', 'S2', NOW);
        send.mockClear();

        await voice.refreshDmPresence(dm, f.id.alice);
        await join(dm, 'alice', 'S2');

        expect(started()).toHaveLength(0);
        expect(ended()).toHaveLength(0);
      });
    });

    it("the old call's end leaves a call that starts right behind it", async () => {
      await join(dm, 'alice', 'S1');
      // Wherever the end clears the call's keys, the next call gets in first
      const del = redis.del.bind(redis) as (...keys: string[]) => unknown;
      let next: Promise<void> | undefined;
      jest.spyOn(redis, 'del').mockImplementation((async (
        ...keys: string[]
      ) => {
        if (keys.some((key) => key.includes(':call_id:'))) {
          await (next ??= join(dm, 'bob', 'B1'));
        }
        return del(...keys);
      }) as never);

      await voice.handleWebhookParticipantLeft(dm, f.id.alice, 'S1');
      await (next ??= join(dm, 'bob', 'B1'));

      expect(await dmMembers()).toEqual([f.id.bob]);
      expect(await voice.getDmCallId(dm)).not.toBeNull();
    });

    it.each(['alice', 'bob'] as const)('rings when %s calls', async (who) => {
      await join(dm, 'alice');
      await expireDm('alice');
      send.mockClear();

      await join(dm, who);

      expect(await dmMembers()).toEqual([f.id[who]]);
      expect(started()).toHaveLength(1);
      expect(sent(ServerEvents.DM_VOICE_CALL_ENDED)).toHaveLength(1);
    });

    it('rings for a new session even while LiveKit has the caller', async () => {
      await join(dm, 'alice');
      await expireDm('alice');
      connect(dm, 'alice', 'S2', NOW);
      send.mockClear();

      await join(dm, 'alice');

      expect(started()).toHaveLength(1);
    });

    it('does not ring again when heartbeats restore a running call', async () => {
      await join(dm, 'alice');
      await join(dm, 'bob');
      await expireDm('alice');
      await expireDm('bob');
      connect(dm, 'alice', 'S1');
      connect(dm, 'bob', 'B1');
      send.mockClear();

      await voice.refreshDmPresence(dm, f.id.alice);
      await voice.refreshDmPresence(dm, f.id.bob);

      expect(started()).toHaveLength(0);
      expect(sent(ServerEvents.DM_VOICE_CALL_ENDED)).toHaveLength(0);
      expect(await voice.getDmPresence(dm)).toHaveLength(2);
    });
  });

  describe('reconcile', () => {
    it('asks LiveKit once per room', async () => {
      await join(channel, 'alice');
      await join(channel, 'bob');
      await expireChannel('alice');
      await expireChannel('bob');
      let asked = 0;
      onAsk = () => Promise.resolve(void asked++);

      await voice.reconcileExpiredPresence();

      expect(await channelMembers()).toEqual([]);
      expect(asked).toBe(1);
    });

    it('announces each leave once with two replicas running it', async () => {
      await join(channel, 'alice');
      await join(channel, 'bob');
      await join(dm, 'alice');
      await expireChannel('alice');
      await expireDm('alice');
      const otherReplica = new VoicePresenceService(
        redis,
        f.app.get(WebsocketService),
        f.db,
        f.app.get(EventEmitter2),
        f.app.get(ChannelAccessService),
        livekit,
      );

      await Promise.all([
        voice.reconcileExpiredPresence(),
        otherReplica.reconcileExpiredPresence(),
      ]);

      expect(await channelMembers()).toEqual([f.id.bob]);
      expect(await dmMembers()).toEqual([]);
      expect(sent(ServerEvents.VOICE_CHANNEL_USER_LEFT)).toHaveLength(1);
      expect(sent(ServerEvents.DM_VOICE_USER_LEFT)).toHaveLength(1);
      expect(sent(ServerEvents.DM_VOICE_CALL_ENDED)).toHaveLength(1);
    });

    it.each([
      ['channel', () => channel, expireChannel, channelMembers],
      ['DM call', () => dm, expireDm, dmMembers],
    ] as const)(
      'lets a rejoin win while it removes from a %s',
      async (_, room, expire, members) => {
        await join(room(), 'alice');
        await expire('alice');
        // The rejoin lands between the read and the removal
        onAsk = async () => {
          await join(room(), 'alice');
          // Only what the reconcile says after the rejoin is of interest
          send.mockClear();
        };

        await voice.reconcileExpiredPresence();

        expect(await members()).toEqual([f.id.alice]);
        expect(sent(ServerEvents.VOICE_CHANNEL_USER_LEFT)).toHaveLength(0);
        expect(sent(ServerEvents.DM_VOICE_USER_LEFT)).toHaveLength(0);
        expect(sent(ServerEvents.DM_VOICE_CALL_ENDED)).toHaveLength(0);
      },
    );
  });

  describe('LiveKit cannot be asked', () => {
    beforeEach(() => {
      livekitDown = true;
    });

    it.each([
      ['a channel', () => channel, expireChannel],
      ['a DM call', () => dm, expireDm],
    ] as const)(
      'a read of %s does not wait for it',
      async (_, room, expire) => {
        await join(room(), 'alice');
        await expire('alice');
        const asked = jest.fn(() => new Promise<void>(() => {}));
        livekitDown = false;
        onAsk = asked;

        await Promise.race([
          Promise.all([
            voice.getChannelPresence(room()),
            voice.getDmPresence(room()),
          ]),
          new Promise((resolve) => setTimeout(resolve, 500)),
        ]);

        expect(asked).not.toHaveBeenCalled();
      },
    );

    it('nobody leaves on a 404 that is not from LiveKit', async () => {
      livekitDown = false;
      onAsk = () =>
        Promise.reject(Object.assign(new Error('<html>'), { status: 404 }));
      await join(channel, 'alice');
      await expireChannel('alice');

      await voice.reconcileExpiredPresence();

      expect(await channelMembers()).toEqual([f.id.alice]);
    });

    it('nobody leaves, and a heartbeat restores them', async () => {
      await join(channel, 'alice');
      await join(dm, 'alice');
      await expireChannel('alice');
      await expireDm('alice');

      await voice.reconcileExpiredPresence();
      expect(await channelMembers()).toEqual([f.id.alice]);
      expect(await dmMembers()).toEqual([f.id.alice]);
      expect(sent(ServerEvents.VOICE_CHANNEL_USER_LEFT)).toHaveLength(0);
      expect(sent(ServerEvents.DM_VOICE_CALL_ENDED)).toHaveLength(0);

      await voice.refreshPresence(channel, f.id.alice);
      expect(await voice.getChannelPresence(channel)).toHaveLength(1);
    });
  });

  it('a heartbeat does not bring back someone LiveKit no longer has', async () => {
    await join(channel, 'alice');
    await expireChannel('alice');
    send.mockClear();

    await voice.refreshPresence(channel, f.id.alice);

    expect(await channelMembers()).toEqual([]);
    expect(sent(ServerEvents.VOICE_CHANNEL_USER_JOINED)).toHaveLength(0);
    expect(sent(ServerEvents.VOICE_CHANNEL_USER_LEFT)).toHaveLength(1);
  });
});
