import { ServerEvents } from '@semaphore-chat/shared';
import type Redis from 'ioredis';
import { LivekitService } from '@/livekit/livekit.service';
import { REDIS_CLIENT } from '@/redis/redis.constants';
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
  let inRoom: jest.SpyInstance;
  let send: jest.SpyInstance;

  const channelMembers = () =>
    redis.smembers(`voice_presence:channel:${channel}:members`);
  const dmMembers = () => redis.smembers(`dm_voice_presence:dm:${dm}:members`);
  const expireChannel = (who: Who) =>
    redis.del(`voice_presence:user:${channel}:${f.id[who]}`);
  const expireDm = (who: Who) =>
    redis.del(`dm_voice_presence:user:${dm}:${f.id[who]}`);
  const join = (room: string, who: Who) =>
    voice.handleWebhookParticipantJoined(room, f.id[who]);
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
    const keys = await redis.keys('*voice_presence*');
    if (keys.length) await redis.del(...keys);
    inRoom = jest
      .spyOn(livekit, 'isParticipantInRoom')
      .mockResolvedValue(false);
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

  describe('the call after an unclean end', () => {
    const started = () => sent(ServerEvents.DM_VOICE_CALL_STARTED);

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
      inRoom.mockResolvedValue(true);
      send.mockClear();

      await join(dm, 'alice');

      expect(started()).toHaveLength(1);
    });

    it('does not ring again when heartbeats restore a running call', async () => {
      await join(dm, 'alice');
      await join(dm, 'bob');
      await expireDm('alice');
      await expireDm('bob');
      inRoom.mockResolvedValue(true);
      send.mockClear();

      await voice.refreshDmPresence(dm, f.id.alice);
      await voice.refreshDmPresence(dm, f.id.bob);

      expect(started()).toHaveLength(0);
      expect(sent(ServerEvents.DM_VOICE_CALL_ENDED)).toHaveLength(0);
      expect(await voice.getDmPresence(dm)).toHaveLength(2);
    });
  });

  describe('reconcile', () => {
    it('announces each leave once with two replicas running it', async () => {
      await join(channel, 'alice');
      await join(channel, 'bob');
      await join(dm, 'alice');
      await expireChannel('alice');
      await expireDm('alice');

      await Promise.all([
        voice.reconcileExpiredPresence(),
        voice.reconcileExpiredPresence(),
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
        inRoom.mockImplementation(async () => {
          await join(room(), 'alice');
          // Only what the reconcile says after the rejoin is of interest
          send.mockClear();
          return false;
        });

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
      inRoom.mockRestore();
      // The real service, over a client whose calls fail
      jest.replaceProperty(
        livekit as unknown as { roomServiceClient: unknown },
        'roomServiceClient',
        { getParticipant: jest.fn().mockRejectedValue(new Error('down')) },
      );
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
