import { createHash, randomUUID } from 'crypto';
import type { Server } from 'http';
import type { AddressInfo } from 'net';
import type { Server as IoServer } from 'socket.io';
import { io, Socket } from 'socket.io-client';
import { AccessToken } from 'livekit-server-sdk';
import {
  ServerEvents,
  type SoundboardSoundPlayedPayload,
} from '@semaphore-chat/shared';
import { ResourceType } from '@prisma/client';
import { EventEmitter2 } from '@nestjs/event-emitter';
import type Redis from 'ioredis';
import { PresenceGateway } from '@/presence/presence.gateway';
import { REDIS_CLIENT } from '@/redis/redis.constants';
import { PermissionsService } from '@/roles/permissions.service';
import { RoomsService } from '@/rooms/rooms.service';
import { RoomEvents } from '@/rooms/room-subscription.events';
import { EntranceSoundService } from '@/soundboard/entrance-sound.service';
import { VoicePresenceService } from '@/voice-presence/voice-presence.service';
import { WebsocketService } from '@/websocket/websocket.service';
import type { AuthenticatedSocket } from '@/common/utils/socket.utils';
import { RoomName } from '@/common/utils/room-name.util';
import { LivekitService } from '@/livekit/livekit.service';
import { authzFixture, AuthzFixture, unique } from './helpers/authz-fixture';

process.env.LIVEKIT_API_KEY ??= 'devkey';
process.env.LIVEKIT_API_SECRET ??=
  'e2e-secret-that-is-at-least-32-characters-long';
process.env.LIVEKIT_URL ??= 'ws://localhost:7880';

/** Bounded poll for a condition reached by a background handler. */
async function until(
  condition: () => boolean | Promise<boolean>,
  what: string,
  timeoutMs = 10_000,
): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  while (!(await condition())) {
    if (Date.now() > deadline) throw new Error(`timed out: ${what}`);
    await new Promise((resolve) => setTimeout(resolve, 20));
  }
}

/**
 * Entrance sounds on real joins: signed LiveKit webhooks, REST presence calls,
 * a real Redis and listening sockets. LiveKit's room client is faked.
 */
describe('Entrance sounds on voice joins (e2e)', () => {
  const names = ['owner', 'member', 'outsider'] as const;
  type Who = (typeof names)[number];
  let f: AuthzFixture<Who>;
  let redis: Redis;
  let livekit: LivekitService;
  let voice: VoicePresenceService;
  let url: string;
  let communityId: string;
  let channel: string;
  let otherChannel: string;
  let privateChannel: string;
  let sound: { id: string; name: string; fileId: string };
  let fileId: string;

  interface Participant {
    identity: string;
    sid: string;
    joinedAt: bigint;
    attributes: Record<string, string>;
  }
  const rooms = new Map<string, Map<string, Participant>>();
  const events: { who: Who; event: ServerEvents; payload: unknown }[] = [];
  const sockets = new Map<Who, Socket>();
  const handledDisconnects = new Set<string>();
  const extraSpies: (() => void)[] = [];

  const connectRoom = (room: string, who: Who, sid: string) => {
    const participants = rooms.get(room) ?? new Map<string, Participant>();
    rooms.set(room, participants);
    participants.set(f.id[who], {
      identity: f.id[who],
      sid,
      joinedAt: BigInt(Math.floor(Date.now() / 1000)),
      attributes: {},
    });
  };
  const disconnectRoom = (room: string, who: Who) => {
    rooms.get(room)?.delete(f.id[who]);
  };
  const fakeLivekit = {
    listParticipants: (room: string) =>
      Promise.resolve([
        ...(rooms.get(room) ?? new Map<string, Participant>()).values(),
      ]),
    getParticipant: (room: string, identity: string) => {
      const found = (rooms.get(room) ?? new Map<string, Participant>()).get(
        identity,
      );
      if (found) return Promise.resolve(found);
      return Promise.reject(
        Object.assign(new Error('no participant'), {
          status: 404,
          code: 'not_found',
        }),
      );
    },
  };

  const leftKey = (room: string, who: Who) =>
    `voice_presence:left:${room}:${f.id[who]}`;

  async function webhook(
    event: 'participant_joined' | 'participant_left',
    room: string,
    who: Who,
    sid: string,
  ): Promise<void> {
    const body = JSON.stringify({
      event,
      room: { name: room, sid: 'RM_e2e' },
      participant: { identity: f.id[who], sid },
      id: `EV_${randomUUID()}`,
    });
    const token = new AccessToken(
      process.env.LIVEKIT_API_KEY,
      process.env.LIVEKIT_API_SECRET,
    );
    token.sha256 = createHash('sha256').update(body).digest('base64');
    await f
      .http()
      .post('/api/livekit/webhook')
      .set('Content-Type', 'application/webhook+json')
      .set('Authorization', await token.toJwt())
      .send(body)
      .expect(201);
  }

  const joinRest = (room: string, who: Who) =>
    f
      .http()
      .post(`/api/channels/${room}/voice-presence/join`)
      .set('Authorization', f.bearer(who))
      .expect(201);
  const leaveRest = (room: string, who: Who) =>
    f
      .http()
      .post(`/api/channels/${room}/voice-presence/leave`)
      .set('Authorization', f.bearer(who))
      .expect(201);

  const played = (who: Who, room: string) =>
    events.filter(
      (e) =>
        e.who === who &&
        e.event === ServerEvents.SOUNDBOARD_SOUND_PLAYED &&
        (e.payload as { channelId?: string }).channelId === room,
    );

  async function connectSocket(who: Who) {
    const client = io(url, {
      transports: ['websocket'],
      reconnection: false,
      auth: { token: f.bearer(who) },
    });
    client.onAny((event: string, payload: unknown) => {
      events.push({ who, event: event as ServerEvents, payload });
    });
    await new Promise<void>((resolve, reject) => {
      client.once('connect', () => resolve());
      client.once('connect_error', reject);
    });
    sockets.set(who, client);
    const server: IoServer = f.app.get(WebsocketService)['server'];
    await f.app
      .get(RoomsService)
      .joinAllUserRooms(
        server.of('/').sockets.get(client.id!) as AuthenticatedSocket,
      );
  }

  const spyRecentlyLeft = () => {
    const spy = jest.spyOn(voice, 'recentlyLeft');
    extraSpies.push(() => spy.mockRestore());
    return spy;
  };

  const spyCooldownWrites = () => {
    const original = redis.set.bind(redis) as (
      ...args: unknown[]
    ) => Promise<unknown>;
    const writes: Promise<unknown>[] = [];
    const spy = jest.spyOn(redis, 'set').mockImplementation(((
      ...args: unknown[]
    ) => {
      const result = original(...args);
      if (args[0] === `entrance:cd:${f.id.member}`) writes.push(result);
      return result;
    }) as unknown as typeof redis.set);
    extraSpies.push(() => spy.mockRestore());
    return writes;
  };

  beforeAll(async () => {
    // eslint-disable-next-line @typescript-eslint/unbound-method -- called with the gateway as `this` below
    const handleDisconnect = PresenceGateway.prototype.handleDisconnect;
    jest
      .spyOn(PresenceGateway.prototype, 'handleDisconnect')
      .mockImplementation(async function (this: PresenceGateway, client) {
        try {
          await handleDisconnect.call(this, client);
        } finally {
          handledDisconnects.add(client.id);
        }
      });

    f = await authzFixture('entrance', names);
    await f.app.listen(0, '127.0.0.1');
    const server = f.app.getHttpServer() as unknown as Server;
    url = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
    redis = f.app.get<Redis>(REDIS_CLIENT);
    livekit = f.app.get(LivekitService);
    voice = f.app.get(VoicePresenceService);

    const community = await f.community();
    communityId = community.id;
    await f.join(communityId, 'member', 'outsider');
    const makeChannel = async (name: string, isPrivate: boolean) => {
      const res = await f
        .http()
        .post('/api/channels')
        .set('Authorization', f.bearer('owner'))
        .send({ name: unique(name), communityId, type: 'VOICE', isPrivate })
        .expect(201);
      return (res.body as { id: string }).id;
    };
    channel = await makeChannel('voice', false);
    otherChannel = await makeChannel('other-voice', false);
    privateChannel = await makeChannel('private-voice', true);
    await f
      .http()
      .post('/api/channel-membership')
      .set('Authorization', f.bearer('owner'))
      .send({ userId: f.id.member, channelId: privateChannel })
      .expect(201);

    const file = await f.db.file.create({
      data: {
        filename: 'entrance-airhorn.mp3',
        mimeType: 'audio/mpeg',
        fileType: 'AUDIO',
        size: 10,
        checksum: unique('entrance'),
        resourceType: ResourceType.SOUNDBOARD_SOUND,
        fileCommunityId: communityId,
        storagePath: 'test/entrance-airhorn.mp3',
        uploadedById: f.id.owner,
      },
    });
    fileId = file.id;
    const created = await f.db.soundboardSound.create({
      data: {
        communityId,
        name: 'entrance-airhorn',
        fileId,
        createdBy: f.id.owner,
      },
    });
    sound = {
      id: created.id,
      name: created.name,
      fileId: created.fileId,
    };
    await f.db.entranceSound.create({
      data: { userId: f.id.member, communityId, soundId: sound.id },
    });

    jest.replaceProperty(
      livekit as unknown as { roomServiceClient: unknown },
      'roomServiceClient',
      fakeLivekit,
    );
    jest.spyOn(livekit, 'updatePublishPermissions').mockResolvedValue();
    jest.spyOn(livekit, 'removeParticipant').mockResolvedValue();

    await connectSocket('member');
    await connectSocket('outsider');
  });

  afterAll(async () => {
    for (const client of sockets.values()) {
      const id = client.id;
      client.close();
      if (!id) continue;
      await until(
        () => handledDisconnects.has(id),
        `disconnect handled for ${id}`,
      );
    }
    await f?.app.close();
    jest.restoreAllMocks();
  });

  beforeEach(async () => {
    const keys = new Set<string>();
    for (const pattern of ['voice_presence:*', 'entrance:*', 'soundboard:*']) {
      for (const key of await redis.keys(pattern)) keys.add(key);
    }
    if (keys.size) await redis.del(...keys);
    rooms.clear();
    events.length = 0;
    extraSpies.splice(0).forEach((restore) => restore());
  });

  it('a signed join plays once, and a leave then join in the same channel stays silent', async () => {
    const recent = spyRecentlyLeft();
    connectRoom(channel, 'member', 'S1');

    await webhook('participant_joined', channel, 'member', 'S1');
    await until(
      () => played('member', channel).length >= 1,
      'the entrance sound',
    );
    const payloads = played('member', channel).map(
      (e) => e.payload as SoundboardSoundPlayedPayload,
    );
    expect(payloads).toHaveLength(1);
    expect(payloads[0]).toMatchObject({
      channelId: channel,
      communityId,
      userId: f.id.member,
      soundId: sound.id,
      fileId,
      name: sound.name,
      emoji: null,
      carrier: 'event',
      entrance: true,
    });
    expect(typeof payloads[0].playId).toBe('string');

    await webhook('participant_left', channel, 'member', 'S1');
    expect(await redis.get(leftKey(channel, 'member'))).toBe('1');
    const ttl = await redis.pttl(leftKey(channel, 'member'));
    expect(ttl).toBeGreaterThan(0);
    expect(ttl).toBeLessThanOrEqual(300_000);

    connectRoom(channel, 'member', 'S2');
    await webhook('participant_joined', channel, 'member', 'S2');
    await until(
      () => recent.mock.calls.length >= 2,
      'the second join to settle',
    );
    await new Promise<void>((resolve) => setImmediate(resolve));
    expect(played('member', channel)).toHaveLength(1);
  });

  it('REST leaving and joining in a loop never plays more than once', async () => {
    const recent = spyRecentlyLeft();
    const cooldownWrites = spyCooldownWrites();
    connectRoom(channel, 'member', 'S1');
    await joinRest(channel, 'member');
    await until(
      () => played('member', channel).length >= 1,
      'the first entrance sound',
    );
    expect(played('member', channel)).toHaveLength(1);

    await leaveRest(channel, 'member');
    expect(await redis.get(leftKey(channel, 'member'))).toBe('1');

    for (let i = 0; i < 3; i++) {
      connectRoom(channel, 'member', `S${i + 2}`);
      await joinRest(channel, 'member');
      disconnectRoom(channel, 'member');
      await leaveRest(channel, 'member');
    }
    connectRoom(otherChannel, 'member', 'S9');
    await joinRest(otherChannel, 'member');

    await until(() => recent.mock.calls.length >= 5, 'every join to settle');
    await until(() => cooldownWrites.length >= 2, 'the cooldown checks');
    await Promise.all(cooldownWrites);
    await new Promise<void>((resolve) => setImmediate(resolve));

    expect(played('member', channel)).toHaveLength(1);
    expect(played('member', otherChannel)).toHaveLength(0);
  });

  it('two entrance service instances on one Redis play a join once', async () => {
    const emitter = f.app.get(EventEmitter2);
    const spy = jest.spyOn(emitter, 'emit');
    extraSpies.push(() => spy.mockRestore());
    const first = f.app.get(EntranceSoundService);
    const second = new EntranceSoundService(
      f.db,
      emitter,
      voice,
      f.app.get(PermissionsService),
      livekit,
      redis,
    );
    connectRoom(channel, 'member', 'S1');
    await redis.set(
      `voice_presence:user:${channel}:${f.id.member}`,
      JSON.stringify({
        id: f.id.member,
        username: 'member',
        joinedAt: new Date().toISOString(),
        isDeafened: false,
        isServerMuted: false,
      }),
      'EX',
      90,
    );
    const event = { userId: f.id.member, channelId: channel };

    try {
      await Promise.all([first.onJoined(event), second.onJoined(event)]);
    } finally {
      second.onModuleDestroy();
    }

    const plays = spy.mock.calls.filter(
      ([name]) => name === RoomEvents.SOUNDBOARD_SOUND_PLAYED,
    );
    expect(plays).toHaveLength(1);
  });

  it('a member who cannot see a private channel receives nothing', async () => {
    connectRoom(privateChannel, 'member', 'S1');

    await webhook('participant_joined', privateChannel, 'member', 'S1');
    await until(
      () => played('member', privateChannel).length >= 1,
      'the private channel entrance sound',
    );
    await new Promise<void>((resolve) => setImmediate(resolve));

    const server: IoServer = f.app.get(WebsocketService)['server'];
    const outsiderSocket = server
      .of('/')
      .sockets.get(sockets.get('outsider')!.id!);
    expect(outsiderSocket?.rooms.has(RoomName.channel(privateChannel))).toBe(
      false,
    );
    expect(played('outsider', privateChannel)).toHaveLength(0);
  });
});
