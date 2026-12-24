import { FileUploadService } from '@/file-upload/file-upload.service';
import { replyId, threadReply } from './helpers/thread-reply';
import { randomUUID } from 'crypto';
import { existsSync, mkdirSync, rmSync, writeFileSync } from 'fs';
import * as path from 'path';
import * as request from 'supertest';
import { PrismaPg } from '@prisma/adapter-pg';
import { PrismaClient } from '@prisma/client';
import { DELETE_BATCH } from '@/common/utils/file-release.utils';
import { DatabaseService } from '@/database/database.service';
import { FileService } from '@/file/file.service';
import { MessagesService } from '@/messages/messages.service';
import {
  createE2eApp,
  E2eApp,
  loginUser,
  registerUser,
  resetDatabase,
  seedInstanceInvite,
} from './helpers/e2e-app';

/**
 * What deleting a message, channel, community, user or emoji does to the
 * stored files, the storage quota, read receipts and page cursors. Uploads go
 * through the API the way the clients do it: the message first, then the file
 * with `resourceId` = the message id, then the attach call.
 */
describe('Deleting messages and their files (e2e)', () => {
  let app: E2eApp;
  let db: DatabaseService;
  let files: FileService;
  const token = {} as Record<'author' | 'reader', string>;
  const id = {} as Record<'author' | 'reader', string>;
  let communityId: string;
  let channelId: string;

  const http = () => request(app.getHttpServer());
  const auth = (who: 'author' | 'reader' = 'author') => `Bearer ${token[who]}`;
  const spans = (text: string) => [
    {
      type: 'PLAINTEXT',
      text,
      userId: null,
      specialKind: null,
      communityId: null,
      aliasId: null,
    },
  ];
  const TINY_PNG = Buffer.from(
    'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
    'base64',
  );

  type Place = { channelId: string } | { directMessageGroupId: string };

  async function send(
    text = 'message',
    place: Place = { channelId },
    attachments: string[] = [],
  ): Promise<string> {
    const res = await http()
      .post('channelId' in place ? '/api/messages' : '/api/messages/dm')
      .set('Authorization', auth())
      .send({ ...place, spans: spans(text), attachments })
      .expect(201);
    const messageId = (res.body as { id: string }).id;
    // The author's own receipt is written after the response, and locks the
    // message for a moment: don't let it overlap what the test does next
    await until(
      async () =>
        (await db.readReceipt.count({
          where: { userId: id.author, lastReadMessageId: messageId },
        })) > 0,
      "the author's receipt",
    );
    return messageId;
  }

  /** Polls until `met`. The limit is only there to name what never came. */
  async function until(met: () => Promise<boolean>, what: string) {
    const deadline = Date.now() + 20_000;
    while (!(await met())) {
      if (Date.now() > deadline) throw new Error(`never saw ${what}`);
      await new Promise((resolve) => setTimeout(resolve, 10));
    }
  }

  async function reply(
    parentId: string,
    attachments: string[] = [],
  ): Promise<string> {
    return replyId(
      await threadReply(app, auth(), parentId, {
        spans: spans('reply'),
        attachments,
      }),
    );
  }

  async function upload(resourceType: string, resourceId: string) {
    const res = await http()
      .post('/api/file-upload')
      .set('Authorization', auth())
      .field('resourceType', resourceType)
      .field('resourceId', resourceId)
      .attach('file', TINY_PNG, {
        filename: 'photo.png',
        contentType: 'image/png',
      })
      .expect(201);
    return (res.body as { id: string }).id;
  }

  const attach = (messageId: string, fileId: string) =>
    http()
      .post(`/api/messages/${messageId}/attachments`)
      .set('Authorization', auth())
      .send({ fileId })
      .expect(201);

  async function attachedUpload(messageId: string) {
    const fileId = await upload('MESSAGE_ATTACHMENT', messageId);
    await attach(messageId, fileId);
    return fileId;
  }

  const row = (fileId: string) => db.file.findUnique({ where: { id: fileId } });
  const used = async () =>
    Number(
      (await db.user.findUniqueOrThrow({ where: { id: id.author } }))
        .storageUsedBytes,
    );
  const remove = (messageId: string) =>
    http()
      .delete(`/api/messages/${messageId}`)
      .set('Authorization', auth())
      .expect(204);

  /** The row outlived the delete, marked; the clean-up removes the blob. */
  async function expectReleased(...fileIds: string[]) {
    const rows = await Promise.all(fileIds.map(row));
    for (const file of rows) {
      expect(file?.deletedAt).toBeInstanceOf(Date);
      expect(existsSync(file!.storagePath)).toBe(true);
    }
    await files.cleanupOldFiles();
    for (const file of rows) {
      expect(await row(file!.id)).toBeNull();
      expect(existsSync(file!.storagePath)).toBe(false);
    }
  }

  beforeAll(async () => {
    app = await createE2eApp();
    db = app.get(DatabaseService);
    files = app.get(FileService);
    await resetDatabase(app);
    await seedInstanceInvite(app);
    for (const who of ['author', 'reader'] as const) {
      const creds = { username: `it-del-${who}`, password: 'Password123!' };
      await registerUser(app, creds);
      const login = await loginUser(app, creds.username, creds.password);
      token[who] = login.accessToken;
      id[who] = (
        await db.user.findUniqueOrThrow({
          where: { username: creds.username },
        })
      ).id;
    }
    await db.user.update({
      where: { id: id.author },
      data: { role: 'OWNER' },
    });
  });

  beforeEach(async () => {
    const community = await http()
      .post('/api/community')
      .set('Authorization', auth())
      .send({ name: `c-${randomUUID().slice(0, 8)}`, description: 'e2e' })
      .expect(201);
    communityId = (community.body as { id: string }).id;
    await http()
      .post('/api/membership')
      .set('Authorization', auth())
      .send({ userId: id.reader, communityId })
      .expect(201);
    channelId = await createChannel();
  });

  afterAll(async () => {
    await app.close();
  });

  async function createChannel() {
    const res = await http()
      .post('/api/channels')
      .set('Authorization', auth())
      .send({
        name: `ch-${randomUUID().slice(0, 8)}`,
        communityId,
        type: 'TEXT',
        isPrivate: false,
      })
      .expect(201);
    return (res.body as { id: string }).id;
  }

  describe('stored files', () => {
    it('deleting a message releases its files and their quota', async () => {
      const before = await used();
      const message = await send();
      const attached = await attachedUpload(message);
      // Uploaded, but the attach call never came
      const loose = await upload('MESSAGE_ATTACHMENT', message);
      expect(await used()).toBe(before + 2 * TINY_PNG.length);

      await remove(message);

      expect(await used()).toBe(before);
      await expectReleased(attached, loose);
    });

    it('deleting a thread parent releases the files of its replies', async () => {
      const parent = await send();
      const fileId = await attachedUpload(await reply(parent));

      await remove(parent);

      await expectReleased(fileId);
    });

    it('deleting a channel releases its files', async () => {
      const before = await used();
      const fileId = await attachedUpload(await send());

      await http()
        .delete(`/api/channels/${channelId}`)
        .set('Authorization', auth())
        .expect(204);

      expect(await used()).toBe(before);
      await expectReleased(fileId);
    });

    it('deleting a community releases message files and its own', async () => {
      const before = await used();
      const fileId = await attachedUpload(await send());
      const emoji = await upload('CUSTOM_EMOJI', communityId);

      await http()
        .delete(`/api/community/${communityId}`)
        .set('Authorization', auth())
        .expect(204);

      expect(await used()).toBe(before);
      await expectReleased(fileId, emoji);
    });

    it('deleting a user releases the files they own', async () => {
      const creds = { username: 'it-del-gone', password: 'Password123!' };
      await registerUser(app, creds);
      const gone = await loginUser(app, creds.username, creds.password);
      const user = await db.user.findUniqueOrThrow({
        where: { username: creds.username },
      });
      const uploaded = await http()
        .post('/api/file-upload')
        .set('Authorization', `Bearer ${gone.accessToken}`)
        .field('resourceType', 'USER_AVATAR')
        .field('resourceId', user.id)
        .attach('file', TINY_PNG, {
          filename: 'me.png',
          contentType: 'image/png',
        })
        .expect(201);

      await http()
        .delete(`/api/users/admin/${user.id}`)
        .set('Authorization', auth())
        .expect(200);

      await expectReleased((uploaded.body as { id: string }).id);
    });

    it('keeps a file another message still carries, readable there', async () => {
      const first = await send();
      const fileId = await attachedUpload(first);
      const second = await send('again', { channelId }, [fileId]);

      await remove(first);

      expect((await row(fileId))?.deletedAt).toBeNull();
      expect((await row(fileId))?.fileMessageId).toBe(second);
      await http()
        .get(`/api/file/${fileId}`)
        .set('Authorization', auth('reader'))
        .expect(200);

      await remove(second);
      await expectReleased(fileId);
    });

    it('releases an upload taken off a message by an edit', async () => {
      const before = await used();
      const message = await send();
      const fileId = await attachedUpload(message);

      await http()
        .patch(`/api/messages/${message}`)
        .set('Authorization', auth())
        .send({ attachments: [] })
        .expect(200);

      expect(await used()).toBe(before);
      await expectReleased(fileId);
    });

    it('deleting a custom emoji releases its image', async () => {
      const fileId = await upload('CUSTOM_EMOJI', communityId);
      const emoji = await http()
        .post(`/api/custom-emoji/community/${communityId}`)
        .set('Authorization', auth())
        .send({ name: 'party', fileId })
        .expect(201);

      await http()
        .delete(
          `/api/custom-emoji/community/${communityId}/${(emoji.body as { id: string }).id}`,
        )
        .set('Authorization', auth())
        .expect(204);

      await expectReleased(fileId);
    });

    it('drops the row of a file that is already missing', async () => {
      const message = await send();
      const fileId = await attachedUpload(message);
      rmSync((await row(fileId))!.storagePath);
      await app.get(FileUploadService).remove(fileId, id.author);

      await files.cleanupOldFiles();

      expect(await row(fileId)).toBeNull();
    });
  });

  describe('library clips', () => {
    /** As finalizing a capture leaves it: a stored file and a library row. */
    async function libraryClip() {
      const dir = path.resolve('uploads/replays', id.author);
      mkdirSync(dir, { recursive: true });
      const storagePath = path.join(dir, `replay-${randomUUID()}.mp4`);
      writeFileSync(storagePath, 'clip');
      const file = await db.file.create({
        data: {
          filename: path.basename(storagePath),
          mimeType: 'video/mp4',
          fileType: 'VIDEO',
          size: 4,
          checksum: 'e2e',
          uploadedById: id.author,
          resourceType: 'REPLAY_CLIP',
          fileUserId: id.author,
          storagePath,
        },
      });
      const clip = await db.replayClip.create({
        data: { userId: id.author, fileId: file.id, durationSeconds: 5 },
      });
      return { clipId: clip.id, fileId: file.id };
    }

    const share = async (clipId: string, target: string) =>
      (
        (
          await http()
            .post(`/api/livekit/clips/${clipId}/share`)
            .set('Authorization', auth())
            .send({ destination: 'channel', targetChannelId: target })
            .expect(201)
        ).body as { messageId: string }
      ).messageId;

    async function expectClipKept(clipId: string, fileId: string) {
      await files.cleanupOldFiles();
      expect((await row(fileId))?.deletedAt).toBeNull();
      expect(
        await db.replayClip.findUnique({ where: { id: clipId } }),
      ).not.toBeNull();
      await http()
        .get(`/api/file/${fileId}`)
        .set('Authorization', auth())
        .expect(200);
    }

    it('survives deleting one of the messages that share it', async () => {
      const { clipId, fileId } = await libraryClip();
      const first = await share(clipId, channelId);
      const second = await share(clipId, await createChannel());

      await remove(first);

      await expectClipKept(clipId, fileId);
      expect(
        await db.messageAttachment.count({ where: { messageId: second } }),
      ).toBe(1);
    });

    it('survives deleting the thread parent of a reply carrying it', async () => {
      const { clipId, fileId } = await libraryClip();
      const parent = await send();
      await reply(parent, [fileId]);

      await remove(parent);

      await expectClipKept(clipId, fileId);
    });

    it('survives being taken off a message by an edit', async () => {
      const { clipId, fileId } = await libraryClip();
      const message = await share(clipId, channelId);

      await http()
        .patch(`/api/messages/${message}`)
        .set('Authorization', auth())
        .send({ attachments: [] })
        .expect(200);

      await expectClipKept(clipId, fileId);
    });
  });

  describe('read receipts', () => {
    async function markRead(messageId: string, place: Place) {
      await http()
        .post('/api/read-receipts/mark-read')
        .set('Authorization', auth('reader'))
        .send({ ...place, lastReadMessageId: messageId })
        .expect(200);
    }

    async function unread(key: string): Promise<number> {
      const res = await http()
        .get('/api/read-receipts/unread-counts')
        .set('Authorization', auth('reader'))
        .expect(200);
      const counts = res.body as {
        channelId?: string;
        directMessageGroupId?: string;
        unreadCount: number;
      }[];
      return (
        counts.find(
          (c) => c.channelId === key || c.directMessageGroupId === key,
        )?.unreadCount ?? 0
      );
    }

    async function check(place: Place, key: string, withReply: boolean) {
      await send('one', place);
      await send('two', place);
      const last = await send('three', place);
      if (withReply) await reply(last);
      await markRead(last, place);

      await remove(last);

      expect(await unread(key)).toBe(0);
      await send('four', place);
      expect(await unread(key)).toBe(1);
    }

    it('stay on the previous message when the newest is deleted', async () => {
      await check({ channelId }, channelId, false);
    });

    it('do the same when the deleted message has a thread', async () => {
      await check({ channelId }, channelId, true);
    });

    it('do the same in a direct message', async () => {
      const group = await http()
        .post('/api/direct-messages')
        .set('Authorization', auth())
        .send({ userIds: [id.reader] })
        .expect(201);
      const directMessageGroupId = (group.body as { id: string }).id;
      await check({ directMessageGroupId }, directMessageGroupId, false);
    });
  });

  describe('files someone else attached (old rows)', () => {
    /** A reader's message carrying the author's file, as old versions allowed. */
    async function foreignCarrier(fileId: string) {
      const other = await db.message.create({
        data: { channelId, authorId: id.reader },
      });
      await db.messageAttachment.create({
        data: { messageId: other.id, fileId },
      });
      return other.id;
    }

    it('does not keep the file or move it there on delete', async () => {
      const before = await used();
      const message = await send();
      const fileId = await attachedUpload(message);
      await foreignCarrier(fileId);

      await remove(message);

      expect((await row(fileId))?.fileMessageId).toBeNull();
      expect(await used()).toBe(before);
      await expectReleased(fileId);
    });

    it('does not keep the file when an edit takes it off', async () => {
      const message = await send();
      const fileId = await attachedUpload(message);
      await foreignCarrier(fileId);

      await http()
        .patch(`/api/messages/${message}`)
        .set('Authorization', auth())
        .send({ attachments: [] })
        .expect(200);

      await expectReleased(fileId);
    });
  });

  describe('overlapping writes', () => {
    type Tx = Parameters<Parameters<DatabaseService['$transaction']>[0]>[0];

    // What a test leaves behind when it fails half-way would block the next
    // one: let go of every lock and wait for everything it started
    const holders = new Set<number>();
    let releases: (() => Promise<void>)[] = [];
    let started: Promise<unknown>[] = [];
    afterEach(async () => {
      await Promise.allSettled(releases.map((release) => release()));
      await Promise.all(started);
      holders.clear();
      releases = [];
      started = [];
    });

    /** Makes `waiting` count what waits for this transaction. */
    async function countWaitersOf(tx: Tx) {
      const [{ pid }] = await tx.$queryRaw<
        { pid: number }[]
      >`SELECT pg_backend_pid() AS pid`;
      holders.add(pid);
    }

    /** A second transaction that keeps what `take` locked until released. */
    async function hold(take: (tx: Tx) => Promise<unknown>) {
      let release!: () => void;
      const released = new Promise<void>((resolve) => (release = resolve));
      let ready!: () => void;
      const locked = new Promise<void>((resolve) => (ready = resolve));
      const done = db.$transaction(
        async (tx) => {
          await countWaitersOf(tx);
          await take(tx);
          ready();
          await released;
        },
        { timeout: 30_000 },
      );
      const letGo = async () => {
        release();
        await done;
      };
      releases.push(letGo);
      await Promise.race([locked, done]);
      return letGo;
    }

    /** Holds up a delete where it removes the message, files already released. */
    const holdSpans = (messageId: string) =>
      hold(
        (tx) =>
          tx.$queryRaw`SELECT "id" FROM "MessageSpan" WHERE "messageId" = ${messageId} FOR UPDATE`,
      );

    // Its own connection: the app's may all be taken by what is waiting
    const observer = new PrismaClient({
      adapter: new PrismaPg({ connectionString: process.env.DATABASE_URL }),
    });
    afterAll(() => observer.$disconnect());

    /**
     * Until `count` transactions wait for a held one, directly or behind
     * another that does. Any other lock wait in the database doesn't count.
     */
    const waiting = (count: number) =>
      until(async () => {
        const [{ n }] = await observer.$queryRaw<{ n: number }[]>`
          WITH RECURSIVE blocked AS MATERIALIZED (
            SELECT pid, pg_blocking_pids(pid) AS by FROM pg_stat_activity
            WHERE wait_event_type = 'Lock' AND datname = current_database()
          ), behind AS (
            SELECT pid FROM blocked WHERE by && ${[...holders]}::int[]
            UNION
            SELECT b.pid FROM blocked b JOIN behind ON behind.pid = ANY(b.by)
          )
          SELECT count(*)::int AS n FROM behind`;
        return n >= count;
      }, `${count} waiting transactions`);

    /** Starts a query or request now; resolves to how it ended. */
    const start = <T>(work: PromiseLike<T>) => {
      const ended = Promise.resolve(work.then((value) => value)).then(
        (value) => ({ ok: true as const, value }),
        (error: unknown) => ({ ok: false as const, error }),
      );
      started.push(ended);
      return ended;
    };

    const del = (path: string) =>
      start(http().delete(path).set('Authorization', auth()));

    const fileFor = (messageId: string) =>
      db.file.create({
        data: {
          filename: 'late.png',
          mimeType: 'image/png',
          fileType: 'IMAGE',
          size: 1,
          checksum: 'e2e',
          uploadedById: id.author,
          resourceType: 'MESSAGE_ATTACHMENT',
          fileMessageId: messageId,
          storagePath: `/nowhere/${randomUUID()}`,
        },
      });

    const post = (url: string, body: object) =>
      start(http().post(url).set('Authorization', auth()).send(body));
    const sendTo = (channel: string) =>
      post('/api/messages', {
        channelId: channel,
        spans: spans('x'),
        attachments: [],
      });
    const statusOf = async (work: ReturnType<typeof post>) => {
      const result = await work;
      return result.ok ? result.value.status : result.error;
    };

    it('removes a large channel in batches that leave sends alone', async () => {
      const at = (i: number) => new Date(Date.UTC(2020, 0, 1, 0, 0, i));
      const ids = Array.from({ length: DELETE_BATCH + 500 }, () =>
        randomUUID(),
      );
      await db.message.createMany({
        data: ids.map((messageId, i) => ({
          id: messageId,
          channelId,
          authorId: id.author,
          sentAt: at(i),
        })),
      });
      // A thread longer than a batch, its parent among the newest messages
      const parent = ids[ids.length - 1];
      await db.message.createMany({
        data: Array.from({ length: DELETE_BATCH + 1 }, () => ({
          channelId,
          authorId: id.reader,
          parentMessageId: parent,
          sentAt: at(ids.length),
        })),
      });
      const fileIds = [(await fileFor(ids[0])).id, (await fileFor(parent)).id];
      // Holds the delete in the batch that takes the oldest top-level message
      const release = await hold(
        (tx) =>
          tx.$queryRaw`SELECT "id" FROM "Message" WHERE "id" = ${ids[0]} FOR UPDATE`,
      );
      const deleting = del(`/api/channels/${channelId}`);
      await waiting(1);

      // The replies are gone already, and the channel isn't locked
      expect(
        await observer.message.count({ where: { parentMessageId: parent } }),
      ).toBe(0);
      const sending = sendTo(channelId);
      expect(
        await Promise.race([
          statusOf(sending),
          new Promise((resolve) => setTimeout(resolve, 3000, 'still waiting')),
        ]),
      ).toBe(201);
      await release();

      expect(await deleting).toMatchObject({ value: { status: 204 } });
      expect(await db.message.count({ where: { channelId } })).toBe(0);
      for (const fileId of fileIds) {
        expect((await row(fileId))?.deletedAt).toBeInstanceOf(Date);
      }
    });

    it('deletes a channel while more sends wait than there are connections', async () => {
      const other = await createChannel();
      const webhook = await db.webhook.create({
        data: { channelId, name: 'w', tokenHash: randomUUID() },
      });
      // Holds the last step of the delete, which has the channel locked
      const release = await hold(
        (tx) =>
          tx.$queryRaw`SELECT "id" FROM "Webhook" WHERE "id" = ${webhook.id} FOR UPDATE`,
      );
      const deleting = del(`/api/channels/${channelId}`);
      await waiting(1);
      const sends = Array.from({ length: 20 }, () => sendTo(channelId));
      // The delete and a send on every other connection of the pool (10)
      await waiting(9);
      const elsewhere = sendTo(other);
      const released = Date.now();
      await release();

      expect(await deleting).toMatchObject({ value: { status: 204 } });
      expect(await statusOf(elsewhere)).toBe(201);
      expect(await Promise.all(sends.map(statusOf))).toEqual(
        sends.map(() => 404),
      );
      expect(Date.now() - released).toBeLessThan(5000);
    }, 60_000);

    it.each(['channel', 'DM group', 'thread parent'])(
      'answers 404 to a send whose %s is deleted while it waits',
      async (what) => {
        let attempt: () => Promise<unknown>;
        // A thread reply has only the socket, which answers with an ack
        let refusal: object = { status: 404 };
        let take: (tx: Tx) => Promise<unknown>;
        if (what === 'channel') {
          attempt = () => sendTo(channelId);
          take = (tx) => tx.channel.delete({ where: { id: channelId } });
        } else if (what === 'DM group') {
          const group = await post('/api/direct-messages', {
            userIds: [id.reader],
          });
          if (!group.ok) throw group.error;
          const groupId = (group.value.body as { id: string }).id;
          attempt = () =>
            post('/api/messages/dm', {
              directMessageGroupId: groupId,
              spans: spans('x'),
              attachments: [],
            });
          take = (tx) =>
            tx.directMessageGroup.delete({ where: { id: groupId } });
        } else {
          const parent = await send();
          attempt = () =>
            start(threadReply(app, auth(), parent, { spans: spans('x') }));
          refusal = { ok: false, error: { errorCode: 'NOT_FOUND' } };
          take = (tx) => tx.message.delete({ where: { id: parent } });
        }
        const release = await hold(take);
        const sending = attempt();
        await waiting(1);
        await release();

        expect(await sending).toMatchObject({ value: refusal });
      },
    );

    it('lets a reply and a change to its parent take the same file', async () => {
      const parent = await send();
      const fileId = await attachedUpload(await send());
      let goOn!: () => void;
      const ready = new Promise<void>((resolve) => (goOn = resolve));
      let locked!: () => void;
      const holding = new Promise<void>((resolve) => (locked = resolve));
      releases.push(() => Promise.resolve(goOn()));
      // The order an edit of the parent takes them in: message, then file
      const editing = start(
        db.$transaction(async (tx) => {
          await countWaitersOf(tx);
          await tx.$queryRaw`SELECT "id" FROM "Message" WHERE "id" = ${parent} FOR NO KEY UPDATE`;
          locked();
          await ready;
          await tx.$queryRaw`SELECT "id" FROM "File" WHERE "id" = ${fileId} FOR NO KEY UPDATE`;
        }),
      );
      await holding;
      const replying = start(
        threadReply(app, auth(), parent, {
          spans: spans('x'),
          attachments: [fileId],
        }),
      );
      await waiting(1);
      goOn();

      expect((await editing).ok).toBe(true);
      expect(await replying).toMatchObject({ value: { ok: true } });
    });

    it('makes an upload wait for the message delete, then fail', async () => {
      await send('older');
      const message = await send();
      const receipt = await db.readReceipt.create({
        data: { userId: id.reader, channelId, lastReadMessageId: message },
      });
      // Holds the delete between releasing the files and removing the message
      const release = await hold(
        (tx) =>
          tx.$queryRaw`SELECT "id" FROM "ReadReceipt" WHERE "id" = ${receipt.id} FOR UPDATE`,
      );
      const deleting = del(`/api/messages/${message}`);
      await waiting(1);
      const uploading = start(fileFor(message));
      await waiting(2);
      await release();

      expect(await deleting).toMatchObject({ value: { status: 204 } });
      expect((await uploading).ok).toBe(false);
    });

    it.each(['channel', 'community'])(
      'makes an upload wait for a %s delete, then fail; a send goes through and goes too',
      async (what) => {
        const message = await send();
        const release = await holdSpans(message);
        const deleting = del(
          what === 'channel'
            ? `/api/channels/${channelId}`
            : `/api/community/${communityId}`,
        );
        await waiting(1);
        const uploading = start(fileFor(message));
        await waiting(2);
        // The channel is locked only for the last step
        await db.message.create({ data: { channelId, authorId: id.reader } });
        await release();

        expect(await deleting).toMatchObject({ value: { status: 204 } });
        expect((await uploading).ok).toBe(false);
        expect(await db.message.count({ where: { channelId } })).toBe(0);
      },
    );

    /** Three messages, the middle one by the reader; the reader read all. */
    async function neighbours(quote = false) {
      const first = await send('one');
      const middle = (
        await db.message.create({
          data: { channelId, authorId: id.reader, spans: { create: [] } },
        })
      ).id;
      await db.messageSpan.create({
        data: { messageId: middle, position: 0, type: 'PLAINTEXT', text: 'x' },
      });
      const last = await send('three');
      if (quote) {
        await db.message.update({
          where: { id: last },
          data: { replyToId: middle },
        });
      }
      await db.readReceipt.create({
        data: { userId: id.reader, channelId, lastReadMessageId: last },
      });
      return { first, middle, last };
    }
    const receipt = () =>
      db.readReceipt.findFirst({ where: { userId: id.reader, channelId } });
    // Different authors, so the two deletes don't queue on one user row
    const service = () => app.get(MessagesService);

    it.each([
      ['newer', false],
      ['older', false],
      ['older', true],
    ])(
      'keeps the receipt when two neighbours are deleted, %s first (quoting: %s)',
      async (which, quote) => {
        const { first, middle, last } = await neighbours(quote);
        const [one, two] = which === 'newer' ? [last, middle] : [middle, last];
        const release = await holdSpans(one);
        const deletingOne = start(service().remove(one));
        await waiting(1);
        const deletingTwo = start(service().remove(two));
        await waiting(2);
        await release();

        expect(await deletingOne).toMatchObject({ ok: true });
        expect(await deletingTwo).toMatchObject({ ok: true });
        expect((await receipt())?.lastReadMessageId).toBe(first);
      },
    );

    const fileLists: [
      string,
      (fileId: string) => Promise<() => PromiseLike<unknown>>,
    ][] = [
      [
        'sending a message',
        (fileId) =>
          Promise.resolve(() =>
            http()
              .post('/api/messages')
              .set('Authorization', auth())
              .send({ channelId, spans: spans('x'), attachments: [fileId] }),
          ),
      ],
      [
        'replying in a thread',
        async (fileId) => {
          const parent = await send();
          return () =>
            threadReply(app, auth(), parent, {
              spans: spans('x'),
              attachments: [fileId],
            });
        },
      ],
      [
        'adding an attachment',
        async (fileId) => {
          const other = await send();
          return () =>
            http()
              .post(`/api/messages/${other}/attachments`)
              .set('Authorization', auth())
              .send({ fileId });
        },
      ],
      [
        'an edit',
        async (fileId) => {
          const other = await send();
          return () =>
            http()
              .patch(`/api/messages/${other}`)
              .set('Authorization', auth())
              .send({ attachments: [fileId] });
        },
      ],
    ];

    it.each(fileLists)(
      'refuses a released file when %s overlaps its last message delete',
      async (name, prepare) => {
        const message = await send();
        const fileId = await attachedUpload(message);
        const attaching = await prepare(fileId);
        const release = await holdSpans(message);
        const deleting = del(`/api/messages/${message}`);
        await waiting(1);
        const attempt = start(attaching());
        await waiting(2);
        await release();

        expect(await deleting).toMatchObject({ value: { status: 204 } });
        expect(await attempt).toMatchObject({
          value:
            name === 'replying in a thread'
              ? { ok: false, error: { errorCode: 'FILE_NOT_OWNED' } }
              : { status: 403 },
        });
        expect(await db.messageAttachment.count({ where: { fileId } })).toBe(0);
        await expectReleased(fileId);
      },
    );

    it('keeps a file attached again just before its last message goes', async () => {
      const message = await send();
      const fileId = await attachedUpload(message);
      const other = await send();
      const release = await hold(async (tx) => {
        await tx.messageAttachment.create({
          data: { messageId: other, fileId },
        });
        await tx.$queryRaw`SELECT "id" FROM "File" WHERE "id" = ${fileId} FOR SHARE`;
      });
      const deleting = del(`/api/messages/${message}`);
      await waiting(1);
      await release();

      expect(await deleting).toMatchObject({ value: { status: 204 } });
      expect(await row(fileId)).toMatchObject({
        deletedAt: null,
        fileMessageId: other,
      });
    });

    it('locks the user before any message', async () => {
      const message = await send();
      await attachedUpload(message);
      const release = await hold(
        (tx) =>
          tx.$queryRaw`SELECT 1 FROM "User" WHERE "id" = ${id.author} FOR NO KEY UPDATE`,
      );
      const deleting = del(`/api/messages/${message}`);
      await waiting(1);

      // Nothing held on the message yet
      await db.$queryRaw`SELECT 1 FROM "Message" WHERE "id" = ${message} FOR UPDATE NOWAIT`;

      await release();
      expect(await deleting).toMatchObject({ value: { status: 204 } });
    });
  });

  describe('page cursors', () => {
    type Page = { messages: { id: string }[]; continuationToken?: string };

    async function page(url: string, token?: string) {
      const res = await http()
        .get(url)
        .query({ limit: 2, ...(token ? { continuationToken: token } : {}) })
        .set('Authorization', auth())
        .expect(200);
      return res.body as Page & { replies?: { id: string }[] };
    }

    it('carry on after the last loaded message is deleted', async () => {
      const oldest = await send('one');
      const middle = await send('two');
      await send('three');
      const url = `/api/messages/channel/${channelId}`;
      const first = await page(url);
      expect(first.messages.map((m) => m.id)).toContain(middle);

      await remove(middle);

      const next = await page(url, first.continuationToken);
      expect(next.messages.map((m) => m.id)).toEqual([oldest]);
    });

    it('still accept a bare message id', async () => {
      const oldest = await send('one');
      const newest = await send('two');

      const next = await page(`/api/messages/channel/${channelId}`, newest);

      expect(next.messages.map((m) => m.id)).toEqual([oldest]);
    });

    it('carry on in a thread', async () => {
      const parent = await send();
      await reply(parent);
      const second = await reply(parent);
      const third = await reply(parent);
      const url = `/api/threads/${parent}/replies`;
      const first = await page(url);

      await remove(second);

      const next = await page(url, first.continuationToken);
      expect(next.replies?.map((m) => m.id)).toEqual([third]);
    });

    it('carry on in search', async () => {
      const oldest = await send('needle one');
      const middle = await send('needle two');
      await send('needle three');
      const search = (token?: string) =>
        http()
          .get(`/api/messages/search/channel/${channelId}`)
          .query({
            q: 'needle',
            limit: 2,
            ...(token ? { continuationToken: token } : {}),
          })
          .set('Authorization', auth())
          .expect(200);
      const first = await search();

      await remove(middle);

      const next = await search(first.headers['x-continuation-token']);
      expect((next.body as { id: string }[]).map((m) => m.id)).toEqual([
        oldest,
      ]);
    });
  });
});
