import { ServerEvents } from '@semaphore-chat/shared';
import * as request from 'supertest';
import type Redis from 'ioredis';
import { REDIS_CLIENT } from '@/redis/redis.constants';
import { VoicePresenceService } from '@/voice-presence/voice-presence.service';
import { WebsocketService } from '@/websocket/websocket.service';
import { createE2eApp, E2eApp } from './helpers/e2e-app';
import { authzFixture, AuthzFixture } from './helpers/authz-fixture';

// Token signing needs no LiveKit server, only credentials
process.env.LIVEKIT_API_KEY ??= 'devkey';
process.env.LIVEKIT_API_SECRET ??=
  'e2e-secret-that-is-at-least-32-characters-long';
process.env.LIVEKIT_URL ??= 'ws://localhost:7880';
// Nothing listens here: presence can't ask who is in a room and goes on
delete process.env.LIVEKIT_INTERNAL_URL;

/**
 * Who may be in a replay's voices, and who is told one is kept: the personal
 * setting, the two presence fields, the notice endpoints and the token flag.
 * A second backend copy shares the database and Redis.
 */
describe('Replay voices (e2e)', () => {
  const names = ['owner', 'alice', 'bob', 'stranger'] as const;
  type Who = (typeof names)[number];
  let f: AuthzFixture<Who>;
  let other: E2eApp;
  let voice: VoicePresenceService;
  let channel: string;
  let dm: string;

  const otherHttp = () => request(other.getHttpServer());
  const setKeepOut = (app: 'first' | 'other', who: Who, value: unknown) =>
    (app === 'first' ? f.http() : otherHttp())
      .patch('/api/appearance-settings')
      .set('Authorization', f.bearer(who))
      .send({ keepVoiceOutOfReplays: value });
  const presence = async (
    path: string,
    who: Who,
    viewer: Who = who,
  ): Promise<Record<string, unknown> | undefined> => {
    const res = await otherHttp()
      .get(`/api/${path}/voice-presence`)
      .set('Authorization', f.bearer(viewer))
      .expect(200);
    return (res.body as { users: Record<string, unknown>[] }).users.find(
      (user) => user.id === f.id[who],
    );
  };
  const inChannel = (who: Who) => presence(`channels/${channel}`, who);
  const inDm = (who: Who) => presence(`dm-groups/${dm}`, who);
  const notice = (path: string, who: Who, recording: boolean) =>
    f
      .http()
      .post(`/api/${path}/voice-presence/replay-voices`)
      .set('Authorization', f.bearer(who))
      .send({ recording });
  const join = (room: string, who: Who, sid: string, shows = true) =>
    voice.handleWebhookParticipantJoined(
      room,
      f.id[who],
      undefined,
      sid,
      shows,
    );
  /** Spy on what a copy sends to rooms; resolves updates of one user. */
  const updates = (app: E2eApp) => {
    const send = jest.spyOn(app.get(WebsocketService), 'sendToRoom');
    return (event: ServerEvents) =>
      (send.mock.calls as [string, ServerEvents, { user: object }][])
        .filter(([, name]) => name === event)
        .map(([, , payload]) => payload.user);
  };
  const until = async (done: () => boolean) => {
    const deadline = Date.now() + 5000;
    while (!done()) {
      if (Date.now() > deadline) throw new Error('not sent within 5s');
      await new Promise((r) => setTimeout(r, 20));
    }
  };

  beforeAll(async () => {
    f = await authzFixture('replayvoices', names);
    other = await createE2eApp();
    const c = await f.community();
    await f.join(c.id, 'alice', 'bob');
    const res = await f
      .http()
      .post('/api/channels')
      .set('Authorization', f.bearer('owner'))
      .send({
        name: 'call',
        communityId: c.id,
        type: 'VOICE',
        isPrivate: false,
      })
      .expect(201);
    channel = (res.body as { id: string }).id;
    const group = await f
      .http()
      .post('/api/direct-messages')
      .set('Authorization', f.bearer('alice'))
      .send({ userIds: [f.id.bob] })
      .expect(201);
    dm = (group.body as { id: string }).id;
    voice = f.app.get(VoicePresenceService);
  });

  afterAll(async () => {
    await other.close();
    await f.app.close();
  });

  beforeEach(async () => {
    const redis = f.app.get<Redis>(REDIS_CLIENT);
    const keys = [
      ...(await redis.keys('*voice_presence*')),
      ...(await redis.keys('voice_replay_recording*')),
    ];
    if (keys.length) await redis.del(...keys);
    await f.db.userAppearanceSettings.updateMany({
      data: { keepVoiceOutOfReplays: false },
    });
  });

  afterEach(() => {
    jest.restoreAllMocks();
  });

  describe('the setting', () => {
    it('is off by default and is each person’s own', async () => {
      const read = async (who: Who) =>
        (
          (
            await f
              .http()
              .get('/api/appearance-settings')
              .set('Authorization', f.bearer(who))
              .expect(200)
          ).body as { keepVoiceOutOfReplays: boolean }
        ).keepVoiceOutOfReplays;

      expect(await read('alice')).toBe(false);
      await setKeepOut('first', 'alice', true).expect(200);
      expect(await read('alice')).toBe(true);
      expect(await read('bob')).toBe(false);
    });

    it('survives a save from an app that does not know it', async () => {
      await setKeepOut('first', 'alice', true).expect(200);
      const res = await f
        .http()
        .patch('/api/appearance-settings')
        .set('Authorization', f.bearer('alice'))
        .send({ themeMode: 'light' })
        .expect(200);
      expect(res.body).toMatchObject({ keepVoiceOutOfReplays: true });
    });

    it('refuses what is not a boolean, and a request without a login', async () => {
      await setKeepOut('first', 'alice', 'yes').expect(400);
      await setKeepOut('first', 'alice', null).expect(400);
      await f
        .http()
        .patch('/api/appearance-settings')
        .send({ keepVoiceOutOfReplays: true })
        .expect(401);
    });
  });

  describe('presence', () => {
    it('lists only those whose app shows the notice', async () => {
      await join(channel, 'alice', 'A1');
      await join(channel, 'bob', 'B1', false);

      expect(await inChannel('alice')).toMatchObject({
        voiceInReplays: true,
        recordsVoices: false,
      });
      expect(await inChannel('bob')).toMatchObject({ voiceInReplays: false });
      expect(await inChannel('bob')).not.toHaveProperty('replayNotice');
    });

    it('follows a change made through another backend copy, in both kinds of call', async () => {
      await join(channel, 'alice', 'A1');
      await join(dm, 'alice', 'A2');
      const sent = updates(other);

      await setKeepOut('other', 'alice', true).expect(200);
      await until(
        () =>
          sent(ServerEvents.VOICE_CHANNEL_USER_UPDATED).length === 1 &&
          sent(ServerEvents.DM_VOICE_USER_UPDATED).length === 1,
      );

      for (const event of [
        ServerEvents.VOICE_CHANNEL_USER_UPDATED,
        ServerEvents.DM_VOICE_USER_UPDATED,
      ]) {
        expect(sent(event)[0]).toMatchObject({ voiceInReplays: false });
      }
      expect(await inChannel('alice')).toMatchObject({ voiceInReplays: false });
      expect(await inDm('alice')).toMatchObject({ voiceInReplays: false });
    });
  });

  describe('the notice', () => {
    it('refuses strangers, and members who are not in the call', async () => {
      await notice(`channels/${channel}`, 'stranger', true).expect(403);
      await notice(`channels/${channel}`, 'alice', true).expect(409);
      await notice(`dm-groups/${dm}`, 'stranger', true).expect(403);
      // The instance owner passes the guard but is not in this DM
      await notice(`dm-groups/${dm}`, 'owner', true).expect(403);
      await notice(`dm-groups/${dm}`, 'bob', true).expect(409);
      await f
        .http()
        .post(`/api/channels/${channel}/voice-presence/replay-voices`)
        .set('Authorization', f.bearer('alice'))
        .send({})
        .expect(400);
    });

    it.each(['channel', 'dm'] as const)(
      'is seen on every copy, in a %s call, until turned off or left',
      async (kind) => {
        const room = kind === 'channel' ? channel : dm;
        const path =
          kind === 'channel' ? `channels/${channel}` : `dm-groups/${dm}`;
        const read = kind === 'channel' ? inChannel : inDm;
        await join(room, 'alice', 'A1');

        await notice(path, 'alice', true).expect(201);
        expect(await read('alice')).toMatchObject({ recordsVoices: true });

        await notice(path, 'alice', false).expect(201);
        expect(await read('alice')).toMatchObject({ recordsVoices: false });

        await notice(path, 'alice', true).expect(201);
        await voice.handleWebhookParticipantLeft(room, f.id.alice, 'A1');
        await join(room, 'alice', 'A3');
        expect(await read('alice')).toMatchObject({ recordsVoices: false });
      },
    );

    it('is forgotten when they join again in a new session, not by the same one', async () => {
      await join(channel, 'alice', 'A1');
      await notice(`channels/${channel}`, 'alice', true).expect(201);

      await join(channel, 'alice', 'A1');
      expect(await inChannel('alice')).toMatchObject({ recordsVoices: true });

      const sent = updates(f.app);
      await join(channel, 'alice', 'A2');
      expect(await inChannel('alice')).toMatchObject({ recordsVoices: false });
      expect(sent(ServerEvents.VOICE_CHANNEL_USER_UPDATED)).toEqual([
        expect.objectContaining({ recordsVoices: false }),
      ]);
    });

    it('goes with the presence when it expires', async () => {
      await join(channel, 'alice', 'A1');
      await notice(`channels/${channel}`, 'alice', true).expect(201);
      const redis = f.app.get<Redis>(REDIS_CLIENT);
      await redis.del(`voice_presence:user:${channel}:${f.id.alice}`);

      await voice.handleWebhookParticipantLeft(channel, f.id.alice);

      expect(
        await redis.exists(`voice_replay_recording:${channel}:${f.id.alice}`),
      ).toBe(0);
    });
  });

  describe('the token', () => {
    const attributes = async (path: string, roomId: string, extra: object) => {
      const res = await f
        .http()
        .post(`/api/livekit/${path}`)
        .set('Authorization', f.bearer('alice'))
        .send({ identity: f.id.alice, roomId, ...extra })
        .expect(201);
      const [, payload] = (res.body as { token: string }).token.split('.');
      return (
        JSON.parse(Buffer.from(payload, 'base64url').toString()) as {
          attributes: Record<string, string>;
        }
      ).attributes;
    };

    it.each(['token', 'dm-token'])(
      '%s carries what the app says it can show',
      async (path) => {
        const room = path === 'token' ? channel : dm;
        expect(
          await attributes(path, room, { replayNotice: true }),
        ).toHaveProperty(['semaphore.replayNotice'], '1');
        expect(await attributes(path, room, {})).not.toHaveProperty([
          'semaphore.replayNotice',
        ]);
      },
    );
  });
});
