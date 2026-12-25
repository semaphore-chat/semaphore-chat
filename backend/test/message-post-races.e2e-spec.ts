import { randomUUID } from 'crypto';
import * as request from 'supertest';
import { DatabaseService } from '@/database/database.service';
import { ModerationService } from '@/moderation/moderation.service';
import {
  createE2eApp,
  E2eApp,
  loginUser,
  registerUser,
  resetDatabase,
  seedInstanceInvite,
} from './helpers/e2e-app';
import { lockHarness } from './helpers/lock-harness';
import { threadReply } from './helpers/thread-reply';

/**
 * A post overlapping the deletion of what it goes into or comes from: one of
 * the two waits for the other, without a deadlock.
 */
describe('Posting while rows are deleted (e2e)', () => {
  let app: E2eApp;
  let db: DatabaseService;
  let owner: string;
  let communityId: string;
  const locks = lockHarness(() => db);

  const http = () => request(app.getHttpServer());
  const spans = [{ type: 'PLAINTEXT', text: 'hi' }];
  /** Runs the request now, rather than when awaited. */
  const start = <T>(work: PromiseLike<T>) =>
    Promise.resolve(work.then((r) => r));

  async function newMember() {
    const username = `pr-${randomUUID().slice(0, 8)}`;
    const creds = { username, password: 'Password123!' };
    const { id } = await registerUser(app, creds);
    const token = (await loginUser(app, username, creds.password)).accessToken;
    await http()
      .post('/api/membership')
      .set('Authorization', owner)
      .send({ userId: id, communityId })
      .expect(201);
    return { id, auth: `Bearer ${token}` };
  }

  async function newChannel() {
    const res = await http()
      .post('/api/channels')
      .set('Authorization', owner)
      .send({
        name: `c-${randomUUID().slice(0, 8)}`,
        communityId,
        type: 'TEXT',
        isPrivate: false,
      })
      .expect(201);
    return (res.body as { id: string }).id;
  }

  const send = (auth: string, channelId: string, over: object = {}) =>
    http()
      .post('/api/messages')
      .set('Authorization', auth)
      .send({ channelId, spans, attachments: [], ...over });

  beforeAll(async () => {
    app = await createE2eApp();
    db = app.get(DatabaseService);
    await resetDatabase(app);
    await seedInstanceInvite(app);
    const creds = { username: 'pr-owner', password: 'Password123!' };
    await registerUser(app, creds);
    owner = `Bearer ${(await loginUser(app, creds.username, creds.password)).accessToken}`;
    const community = await http()
      .post('/api/community')
      .set('Authorization', owner)
      .send({ name: 'Races', description: 'e2e' })
      .expect(201);
    communityId = (community.body as { id: string }).id;
  });

  afterAll(async () => {
    await app.close();
  });

  it.each(['the send', 'the delete'])(
    'a send against deleting its channel, %s first',
    async (first) => {
      const member = await newMember();
      const channelId = await newChannel();
      // Both queue on the channel row
      const blocker = locks.hold(
        (tx) =>
          tx.$queryRaw`SELECT 1 FROM "Channel" WHERE id = ${channelId} FOR UPDATE`,
      );
      await blocker.locked;
      const sending = () => start(send(member.auth, channelId));
      const deleting = () =>
        start(
          http()
            .delete(`/api/channels/${channelId}`)
            .set('Authorization', owner),
        );
      const one = first === 'the send' ? sending() : deleting();
      await locks.waitBlocked(1);
      const two = first === 'the send' ? deleting() : sending();
      await locks.waitBlocked(2);
      await blocker.release();

      const [sent, deleted] =
        first === 'the send' ? [await one, await two] : [await two, await one];
      expect(deleted.status).toBe(204);
      expect(sent.status).toBe(first === 'the send' ? 201 : 404);
      expect(await db.message.count({ where: { channelId } })).toBe(0);
    },
  );

  it.each(['the send', 'the delete'])(
    "a send against deleting its author's account, %s first",
    async (first) => {
      const member = await newMember();
      const channelId = await newChannel();
      const blocker = locks.hold(
        (tx) =>
          tx.$queryRaw`SELECT 1 FROM "User" WHERE id = ${member.id} FOR UPDATE`,
      );
      await blocker.locked;
      const sending = () => start(send(member.auth, channelId));
      const deleting = () =>
        start(
          http()
            .delete(`/api/users/admin/${member.id}`)
            .set('Authorization', owner),
        );
      const one = first === 'the send' ? sending() : deleting();
      await locks.waitBlocked(1);
      const two = first === 'the send' ? deleting() : sending();
      await locks.waitBlocked(2);
      await blocker.release();

      const [sent, deleted] =
        first === 'the send' ? [await one, await two] : [await two, await one];
      expect(deleted.status).toBeLessThan(300);
      // A send that lost has no author left to write for
      expect(sent.status === 201).toBe(first === 'the send');
      expect(await db.message.count({ where: { authorId: member.id } })).toBe(
        0,
      );
    },
  );

  it('a reply against its parent being deleted', async () => {
    const member = await newMember();
    const channelId = await newChannel();
    const parent = (await send(owner, channelId).expect(201)).body as {
      id: string;
    };
    const blocker = locks.hold(
      (tx) =>
        tx.$queryRaw`SELECT 1 FROM "Message" WHERE id = ${parent.id} FOR UPDATE`,
    );
    await blocker.locked;
    const replying = start(threadReply(app, member.auth, parent.id, { spans }));
    await locks.waitBlocked(1);
    const deleting = start(
      http().delete(`/api/messages/${parent.id}`).set('Authorization', owner),
    );
    await locks.waitBlocked(2);
    await blocker.release();

    expect((await deleting).status).toBe(204);
    // It got there first, and went with its parent
    expect((await replying).ok).toBe(true);
    expect(await db.message.count({ where: { channelId } })).toBe(0);
  });

  it('a retry refused by slow mode gets the message its twin wrote', async () => {
    const member = await newMember();
    const channelId = await newChannel();
    await db.channel.update({
      where: { id: channelId },
      data: { slowmodeSeconds: 3600 },
    });
    // The first send has found no earlier message, and waits at its checks
    const moderation = app.get(ModerationService);
    const original = moderation.isUserTimedOut.bind(
      moderation,
    ) as ModerationService['isUserTimedOut'];
    let arrived!: () => void;
    let release!: () => void;
    const reached = new Promise<void>((resolve) => (arrived = resolve));
    const released = new Promise<void>((resolve) => (release = resolve));
    const spy = jest
      .spyOn(moderation, 'isUserTimedOut')
      .mockImplementationOnce(async (...args) => {
        arrived();
        await released;
        return original(...args);
      });
    const clientNonce = randomUUID();
    try {
      const slow = start(send(member.auth, channelId, { clientNonce }));
      await reached;
      const fast = await send(member.auth, channelId, { clientNonce }).expect(
        201,
      );
      release();
      const late = await slow;
      expect(late.status).toBe(201);
      expect((late.body as { id: string }).id).toBe(
        (fast.body as { id: string }).id,
      );
    } finally {
      release();
      spy.mockRestore();
    }
    expect(await db.message.count({ where: { authorId: member.id } })).toBe(1);
  });
});
