import { randomUUID } from 'crypto';
import * as request from 'supertest';
import { ErrorCode } from '@semaphore-chat/shared';
import { lockSlowmodeSender } from '@/channels/channel-lock.util';
import { DatabaseService } from '@/database/database.service';
import { MessagePostService } from '@/messages/posting/message-post.service';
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
      expect(sent.status).toBe(first === 'the send' ? 201 : 403);
      expect(await db.message.count({ where: { authorId: member.id } })).toBe(
        0,
      );
    },
  );

  it('a reply against its parent being deleted', async () => {
    const member = await newMember();
    const channelId = await newChannel();
    // Not sent: a send's read mark, which nothing awaits, would count as blocked
    const parent = await db.message.create({
      data: { channelId, authorId: member.id },
    });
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

  it("a send outlasts Prisma's default transaction limit behind a held channel", async () => {
    const member = await newMember();
    const channelId = await newChannel();
    const blocker = locks.hold(
      (tx) =>
        tx.$queryRaw`SELECT 1 FROM "Channel" WHERE id = ${channelId} FOR UPDATE`,
    );
    await blocker.locked;
    const sending = start(send(member.auth, channelId));
    await locks.waitBlocked(1);
    // The time itself is what is tested: the default limit is 5 s
    await new Promise((resolve) => setTimeout(resolve, 6000));
    await blocker.release();

    expect((await sending).status).toBe(201);
  });

  it.each(['the reply', 'the delete'])(
    'a reply mentioning who pinned its parent against deleting that account, %s first',
    async (first) => {
      const member = await newMember();
      const pinner = await newMember();
      const channelId = await newChannel();
      // Not sent: a send's read receipt, not awaited, could queue on the lock
      const parent = await db.message.create({
        data: {
          channelId,
          authorId: member.id,
          pinned: true,
          pinnedAt: new Date(),
          pinnedBy: pinner.id,
        },
      });
      // Deleting the account clears pinnedBy, so both need the parent
      const blocker = locks.hold(
        (tx) =>
          tx.$queryRaw`SELECT 1 FROM "Message" WHERE id = ${parent.id} FOR UPDATE`,
      );
      await blocker.locked;
      const replying = () =>
        start(
          threadReply(app, member.auth, parent.id, {
            spans: [
              { type: 'USER_MENTION', userId: pinner.id, text: '@pinner' },
            ],
          }),
        );
      const deleting = () =>
        start(
          http()
            .delete(`/api/users/admin/${pinner.id}`)
            .set('Authorization', owner),
        );
      const one = first === 'the reply' ? replying() : deleting();
      await locks.waitBlocked(1);
      const two = first === 'the reply' ? deleting() : replying();
      await locks.waitBlocked(2);
      await blocker.release();

      await Promise.all([one, two]);
      const [reply, deleted] = (
        first === 'the reply' ? [await one, await two] : [await two, await one]
      ) as [Awaited<ReturnType<typeof replying>>, request.Response];
      expect(deleted.status).toBeLessThan(300);
      const spansStored = await db.messageSpan.findMany({
        where: { message: { parentMessageId: parent.id } },
      });
      expect(reply.ok).toBe(true);
      // Written first, it keeps a mention that lost its user; written after,
      // the mention is plain text
      expect(spansStored).toMatchObject([
        {
          type: first === 'the reply' ? 'USER_MENTION' : 'PLAINTEXT',
          userId: null,
          text: '@pinner',
        },
      ]);
    },
  );

  describe('posts to a channel with slow mode, all at once', () => {
    async function slowChannel(slowmodeSeconds = 3600) {
      const channelId = await newChannel();
      await db.channel.update({
        where: { id: channelId },
        data: { slowmodeSeconds },
      });
      return channelId;
    }

    /** Not sent: a send would use up the sender's turn. */
    async function parentIn(channelId: string) {
      const author = await newMember();
      const parent = await db.message.create({
        data: { channelId, authorId: author.id },
      });
      return parent.id;
    }

    /** Ten posts, channel messages and thread replies in turn. */
    const burst = (
      auth: string,
      channelId: string,
      parentId: string,
      nonce: () => string,
    ) =>
      Array.from({ length: 10 }, async (_, i) => {
        const body = { spans, clientNonce: nonce() };
        if (i % 2) {
          const ack = await threadReply(app, auth, parentId, body);
          return ack.ok
            ? { id: ack.messageId }
            : { refused: ack.error.errorCode };
        }
        const res = await send(auth, channelId, body);
        const { id, errorCode } = res.body as Record<string, string>;
        return res.status === 201 ? { id } : { refused: errorCode };
      });

    /**
     * Holds each post between its checks and its write until `count` are
     * there, so that all have passed the check made before the write.
     */
    function writeTogether(count: number) {
      type Write = (...args: unknown[]) => Promise<unknown>;
      const posting = app.get<MessagePostService>(
        MessagePostService,
      ) as unknown as {
        write: Write;
      };
      const original = posting.write;
      let waiting = 0;
      let open!: () => void;
      const all = new Promise<void>((resolve) => (open = resolve));
      return jest
        .spyOn(posting, 'write')
        .mockImplementation(async (...args) => {
          if (++waiting === count) open();
          await all;
          const written: unknown = await Reflect.apply(original, posting, args);
          return written;
        });
    }

    it('stores one of ten messages and replies from one person', async () => {
      const member = await newMember();
      const channelId = await slowChannel();
      const parentId = await parentIn(channelId);
      const spy = writeTogether(10);
      try {
        const results = await Promise.all(
          burst(member.auth, channelId, parentId, randomUUID),
        );
        expect(results.filter((r) => 'id' in r)).toHaveLength(1);
        expect(results.filter((r) => 'refused' in r)).toEqual(
          Array(9).fill({ refused: ErrorCode.SLOWMODE }),
        );
      } finally {
        spy.mockRestore();
      }
      expect(await db.message.count({ where: { authorId: member.id } })).toBe(
        1,
      );
    });

    it.each(['messages', 'replies'])(
      'answers ten retries of one of the %s with the same message, announced once',
      async (kind) => {
        const member = await newMember();
        const channelId = await slowChannel();
        const parentId = await parentIn(channelId);
        const clientNonce = randomUUID();
        const spy = writeTogether(10);
        const announced = jest.spyOn(
          app.get<MessagePostService>(MessagePostService) as unknown as {
            announce: () => Promise<void>;
          },
          'announce',
        );
        let results: object[];
        let announcements: number;
        try {
          results = await Promise.all(
            Array.from({ length: 10 }, async () => {
              if (kind === 'replies') {
                const ack = await threadReply(app, member.auth, parentId, {
                  spans,
                  clientNonce,
                });
                return ack.ok ? { id: ack.messageId } : ack.error;
              }
              const res = await send(member.auth, channelId, { clientNonce });
              return res.status === 201
                ? { id: (res.body as { id: string }).id }
                : (res.body as object);
            }),
          );
          announcements = announced.mock.calls.length;
        } finally {
          spy.mockRestore();
          announced.mockRestore();
        }
        expect(announcements).toBe(1);
        const stored = await db.message.findMany({
          where: { authorId: member.id },
        });
        expect(stored).toHaveLength(1);
        expect(results).toEqual(Array(10).fill({ id: stored[0].id }));
      },
    );

    it('stores one message from each of two people', async () => {
      const one = await newMember();
      const two = await newMember();
      const channelId = await slowChannel();
      const spy = writeTogether(2);
      try {
        await Promise.all([
          send(one.auth, channelId).expect(201),
          send(two.auth, channelId).expect(201),
        ]);
      } finally {
        spy.mockRestore();
      }
    });

    it('does not make one person wait for another', async () => {
      const one = await newMember();
      const two = await newMember();
      const channelId = await slowChannel();
      // As if a post of the first person's were still being written
      const blocker = locks.hold((tx) =>
        lockSlowmodeSender(tx, channelId, one.id),
      );
      await blocker.locked;
      const waiting = start(send(one.auth, channelId));
      await locks.waitBlocked(1);

      await send(two.auth, channelId).expect(201);

      await blocker.release();
      expect((await waiting).status).toBe(201);
    });

    it('refuses nothing without slow mode', async () => {
      const member = await newMember();
      const channelId = await slowChannel(0);
      const parentId = await parentIn(channelId);
      const spy = writeTogether(10);
      try {
        const results = await Promise.all(
          burst(member.auth, channelId, parentId, randomUUID),
        );
        expect(results.filter((r) => 'id' in r)).toHaveLength(10);
      } finally {
        spy.mockRestore();
      }
    });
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
