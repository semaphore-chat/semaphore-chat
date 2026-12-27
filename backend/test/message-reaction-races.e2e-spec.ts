import * as request from 'supertest';
import { io, Socket } from 'socket.io-client';
import { ClientEvents, ServerEvents } from '@semaphore-chat/shared';
import { DatabaseService } from '@/database/database.service';
import {
  createE2eApp,
  E2eApp,
  loginUser,
  LoginResult,
  registerUser,
  resetDatabase,
  seedInstanceInvite,
} from './helpers/e2e-app';
import { lockHarness } from './helpers/lock-harness';

const password = 'Password123!';
const ROUNDS = 100;

type Place = 'dm' | 'channel';

/** Adding reactions against real Postgres, over HTTP and a real socket. */
describe('Reactions at the same time (e2e)', () => {
  let app: E2eApp;
  let db: DatabaseService;
  let url: string;
  let alice: LoginResult & { id: string };
  let bob: LoginResult & { id: string };
  let dm: string;
  let channel: string;
  let socket: Socket;
  const { hold, waitBlocked } = lockHarness(() => db);

  const http = () => request(app.getHttpServer());
  const react = (who: LoginResult, messageId: string) =>
    Promise.resolve(
      http()
        .post('/api/messages/reactions')
        .set('Authorization', `Bearer ${who.accessToken}`)
        .send({ messageId, emoji: '👍' })
        .then((res) => res),
    );

  const newMessage = async (place: Place) =>
    (
      await db.message.create({
        data: {
          authorId: alice.id,
          ...(place === 'dm'
            ? { directMessageGroupId: dm }
            : { channelId: channel }),
        },
      })
    ).id;

  beforeAll(async () => {
    app = await createE2eApp();
    db = app.get(DatabaseService);
    await app.listen(0);
    url = (await app.getUrl()).replace('[::1]', 'localhost');
    await resetDatabase(app);
    await seedInstanceInvite(app);

    await registerUser(app, { username: 'owner', password });
    const person = async (username: string) => {
      const { id } = await registerUser(app, { username, password });
      return { id, ...(await loginUser(app, username, password)) };
    };
    alice = await person('alice');
    bob = await person('bob');
    const owner = await loginUser(app, 'owner', password);
    const asOwner = (path: string, body: object) =>
      http()
        .post(path)
        .set('Authorization', `Bearer ${owner.accessToken}`)
        .send(body)
        .expect(201);

    const community = (
      (await asOwner('/api/community', { name: 'Races', description: 'e2e' }))
        .body as { id: string }
    ).id;
    for (const userId of [alice.id, bob.id]) {
      await asOwner('/api/membership', { userId, communityId: community });
    }
    channel = (
      (
        await asOwner('/api/channels', {
          name: 'races',
          communityId: community,
          type: 'TEXT',
          isPrivate: false,
        })
      ).body as { id: string }
    ).id;
    dm = (
      (
        await http()
          .post('/api/direct-messages')
          .set('Authorization', `Bearer ${alice.accessToken}`)
          .send({ userIds: [bob.id] })
          .expect(201)
      ).body as { id: string }
    ).id;

    socket = io(url, {
      transports: ['websocket'],
      reconnection: false,
      auth: { token: bob.accessToken, protocol: 2 },
    });
    await new Promise<void>((resolve, reject) => {
      socket.once('connect', () => resolve());
      socket.once('connect_error', reject);
    });
    await socket.timeout(5000).emitWithAck(ClientEvents.SUBSCRIBE_ALL);
  });

  afterAll(async () => {
    socket?.disconnect();
    await app.close();
  });

  it.each<Place>(['dm', 'channel'])(
    'tells everyone about both of two people reacting at once (%s)',
    async (place) => {
      const ids: string[] = [];
      for (let i = 0; i < ROUNDS; i++) ids.push(await newMessage(place));
      /** Per message, the most people any one event named. */
      const most = new Map<string, number>();
      let events = 0;
      const heard = (event: {
        messageId: string;
        reaction: { userIds: string[] };
      }) => {
        events++;
        most.set(
          event.messageId,
          Math.max(
            most.get(event.messageId) ?? 0,
            event.reaction.userIds.length,
          ),
        );
      };
      socket.on(ServerEvents.REACTION_ADDED, heard);

      for (const id of ids) {
        const answers = await Promise.all([react(alice, id), react(bob, id)]);
        expect(answers.map((res) => res.status)).toEqual([201, 201]);
      }
      const deadline = Date.now() + 15_000;
      while (events < ROUNDS * 2 && Date.now() < deadline) {
        await new Promise((resolve) => setTimeout(resolve, 20));
      }
      socket.off(ServerEvents.REACTION_ADDED, heard);

      expect(events).toBe(ROUNDS * 2);
      expect(ids.filter((id) => most.get(id) !== 2)).toEqual([]);
    },
    60_000,
  );

  it.each<Place>(['dm', 'channel'])(
    'keeps one row for a reaction sent several times at once (%s)',
    async (place) => {
      for (let round = 0; round < 30; round++) {
        const id = await newMessage(place);
        const answers = await Promise.all(
          Array.from({ length: 5 }, () => react(alice, id)),
        );
        expect(answers.map((res) => res.status)).toEqual(Array(5).fill(201));
        expect(
          await db.messageReaction.count({ where: { messageId: id } }),
        ).toBe(1);
      }
    },
    60_000,
  );

  it('waits for a lock held longer than Prisma’s default time', async () => {
    const id = await newMessage('dm');
    const held = hold(
      (tx) =>
        tx.$queryRaw`SELECT 1 FROM "Message" WHERE "id" = ${id} FOR UPDATE`,
    );
    await held.locked;
    const reacted = react(bob, id);
    await waitBlocked(1);
    // The time is what is tested: longer than the default 5 s of a transaction
    await held.release((tx) => tx.$executeRaw`SELECT pg_sleep(6)`);
    expect((await reacted).status).toBe(201);
    expect(await db.messageReaction.count({ where: { messageId: id } })).toBe(
      1,
    );
  }, 60_000);
});
