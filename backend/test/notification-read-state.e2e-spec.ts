import { randomUUID } from 'crypto';
import * as request from 'supertest';
import { SpanType } from '@prisma/client';
import { ServerEvents } from '@semaphore-chat/shared';
import { DatabaseService } from '@/database/database.service';
import { NotificationsService } from '@/notifications/notifications.service';
import { WebsocketService } from '@/websocket/websocket.service';
import {
  createE2eApp,
  E2eApp,
  loginUser,
  registerUser,
  resetDatabase,
  seedInstanceInvite,
} from './helpers/e2e-app';

/**
 * A mention's read state follows the reader's position, deleting a message
 * tells those who lose a notification, and removed or own messages aren't
 * unread. Mentions are fanned out by calling the job's method directly, so
 * that each test decides whether it runs before or after the read.
 */
describe('Notification read state (e2e)', () => {
  let app: E2eApp;
  let db: DatabaseService;
  let notifications: NotificationsService;
  const token = {} as Record<'author' | 'reader', string>;
  const id = {} as Record<'author' | 'reader', string>;
  let communityId: string;
  let channelId: string;
  let clock = Date.now() - 3_600_000;

  const http = () => request(app.getHttpServer());
  const auth = (who: 'author' | 'reader') => `Bearer ${token[who]}`;

  /** A message written straight to the database: nothing is fanned out. */
  async function message(
    options: {
      author?: 'author' | 'reader' | null;
      mention?: boolean;
      parentMessageId?: string;
      deletedAt?: Date;
    } = {},
  ) {
    const { author = 'author', mention = false } = options;
    clock += 1000;
    return db.message.create({
      data: {
        channelId,
        authorId: author ? id[author] : null,
        sentAt: new Date(clock),
        parentMessageId: options.parentMessageId,
        deletedAt: options.deletedAt,
        spans: {
          create: [
            mention
              ? { position: 0, type: SpanType.USER_MENTION, userId: id.reader }
              : { position: 0, type: SpanType.PLAINTEXT, text: 'hi' },
          ],
        },
      },
      include: { spans: true },
    });
  }

  const fanOut = (m: Awaited<ReturnType<typeof message>>) =>
    notifications.processMessageForNotifications(m);

  const markRead = (messageId: string) =>
    http()
      .post('/api/read-receipts/mark-read')
      .set('Authorization', auth('reader'))
      .send({ channelId, lastReadMessageId: messageId })
      .expect(200);

  const notificationFor = (messageId: string) =>
    db.notification.findFirst({ where: { userId: id.reader, messageId } });

  /** The bell's count: every unread notification of the reader. */
  const bell = async () =>
    (
      (
        await http()
          .get('/api/notifications/unread-count')
          .set('Authorization', auth('reader'))
          .expect(200)
      ).body as { count: number }
    ).count;

  /** The notifications a NOTIFICATION_DISMISSED went out for, during `work`. */
  async function dismissedDuring(work: () => Promise<unknown>) {
    const sent = jest.spyOn(app.get(WebsocketService), 'sendToRoom');
    await work();
    const dismissed = sent.mock.calls
      .filter(([, event]) => event === ServerEvents.NOTIFICATION_DISMISSED)
      .map(([room, , payload]) => [
        room,
        (payload as { notificationId: string }).notificationId,
      ]);
    sent.mockRestore();
    return dismissed;
  }

  async function counts() {
    const res = await http()
      .get('/api/read-receipts/unread-counts')
      .set('Authorization', auth('reader'))
      .expect(200);
    const entry = (
      res.body as {
        channelId?: string;
        unreadCount: number;
        mentionCount: number;
      }[]
    ).find((c) => c.channelId === channelId);
    const single = await http()
      .get(`/api/read-receipts/unread-count?channelId=${channelId}`)
      .set('Authorization', auth('reader'))
      .expect(200);
    const one = single.body as { unreadCount: number; mentionCount: number };
    // The list and the single count agree (a channel with nothing is left out)
    expect(one.unreadCount).toBe(entry?.unreadCount ?? 0);
    expect(one.mentionCount).toBe(entry?.mentionCount ?? 0);
    return { unread: one.unreadCount, mentions: one.mentionCount };
  }

  beforeAll(async () => {
    app = await createE2eApp();
    db = app.get(DatabaseService);
    notifications = app.get(NotificationsService);
    await resetDatabase(app);
    await seedInstanceInvite(app);
    for (const who of ['author', 'reader'] as const) {
      const creds = { username: `nrs-${who}`, password: 'Password123!' };
      id[who] = (await registerUser(app, creds)).id;
      token[who] = (
        await loginUser(app, creds.username, creds.password)
      ).accessToken;
    }
    await db.user.update({
      where: { id: id.author },
      data: { role: 'OWNER' },
    });
  });

  beforeEach(async () => {
    const community = await http()
      .post('/api/community')
      .set('Authorization', auth('author'))
      .send({ name: `c-${randomUUID().slice(0, 8)}`, description: 'e2e' })
      .expect(201);
    communityId = (community.body as { id: string }).id;
    await http()
      .post('/api/membership')
      .set('Authorization', auth('author'))
      .send({ userId: id.reader, communityId })
      .expect(201);
    const channel = await http()
      .post('/api/channels')
      .set('Authorization', auth('author'))
      .send({
        name: `ch-${randomUUID().slice(0, 8)}`,
        communityId,
        type: 'TEXT',
        isPrivate: false,
      })
      .expect(201);
    channelId = (channel.body as { id: string }).id;
  });

  afterAll(async () => {
    await app.close();
  });

  describe('read position', () => {
    it('creates a mention read when the message was read before the fan-out', async () => {
      const mention = await message({ mention: true });
      await markRead(mention.id);
      await fanOut(mention);

      expect((await notificationFor(mention.id))?.read).toBe(true);
      expect(await counts()).toEqual({ unread: 0, mentions: 0 });
    });

    it('creates an "all" level notification read the same way', async () => {
      await db.channelNotificationOverride.create({
        data: { userId: id.reader, channelId, level: 'all' },
      });
      const read = await message();
      await markRead(read.id);
      const unread = await message();
      await fanOut(read);
      await fanOut(unread);

      expect((await notificationFor(read.id))?.read).toBe(true);
      expect((await notificationFor(unread.id))?.read).toBe(false);
    });

    it('leaves a mention newer than the position unread', async () => {
      const older = await message({ mention: true });
      const newer = await message({ mention: true });
      await fanOut(older);
      await fanOut(newer);
      await markRead(older.id);

      expect((await notificationFor(older.id))?.read).toBe(true);
      expect((await notificationFor(newer.id))?.read).toBe(false);
      expect(await counts()).toEqual({ unread: 1, mentions: 1 });
    });

    it('leaves a thread mention unread, whenever it arrives', async () => {
      const parent = await message();
      const early = await message({
        mention: true,
        parentMessageId: parent.id,
      });
      const late = await message({ mention: true, parentMessageId: parent.id });
      const last = await message();
      await fanOut(early);
      await markRead(last.id);
      await fanOut(late);

      expect((await notificationFor(early.id))?.read).toBe(false);
      expect((await notificationFor(late.id))?.read).toBe(false);
    });
  });

  describe('deleting a message', () => {
    it('tells those who lose a notification, for the thread too', async () => {
      const parent = await message({ mention: true });
      const reply = await message({
        mention: true,
        parentMessageId: parent.id,
      });
      const kept = await message({ mention: true });
      await fanOut(parent);
      await fanOut(reply);
      await fanOut(kept);
      const lost = [
        (await notificationFor(parent.id))!.id,
        (await notificationFor(reply.id))!.id,
      ];
      const dismissed = await dismissedDuring(() =>
        http()
          .delete(`/api/messages/${parent.id}`)
          .set('Authorization', auth('author'))
          .expect(204),
      );

      expect(dismissed.sort()).toEqual(
        lost.map((n) => [`user:${id.reader}`, n]).sort(),
      );
    });
  });

  describe('removing a message', () => {
    it('by a moderator takes its notifications too', async () => {
      const older = await message();
      const mention = await message({ mention: true });
      await fanOut(mention);
      const lost = (await notificationFor(mention.id))!.id;

      const dismissed = await dismissedDuring(() =>
        http()
          .delete(`/api/moderation/message/${mention.id}`)
          .set('Authorization', auth('author'))
          .send({})
          .expect(200),
      );

      expect(dismissed).toEqual([[`user:${id.reader}`, lost]]);
      expect(await notificationFor(mention.id)).toBeNull();
      await markRead(older.id);
      expect(await counts()).toEqual({ unread: 0, mentions: 0 });
    });

    it('sends nothing for a notification already read', async () => {
      const mention = await message({ mention: true });
      await fanOut(mention);
      await markRead(mention.id);

      const dismissed = await dismissedDuring(() =>
        http()
          .delete(`/api/messages/${mention.id}`)
          .set('Authorization', auth('author'))
          .expect(204),
      );

      expect(dismissed).toEqual([]);
    });

    // Removed by a moderator before their notifications went with them
    it('counts no mention or notification left on it, and mark-read clears it', async () => {
      await db.notification.deleteMany({ where: { userId: id.reader } });
      const older = await message();
      const mention = await message({ mention: true });
      await fanOut(mention);
      await db.message.update({
        where: { id: mention.id },
        data: { deletedAt: new Date() },
      });

      expect(await bell()).toBe(0);
      expect((await counts()).mentions).toBe(0);
      await markRead(older.id);
      expect((await notificationFor(mention.id))?.read).toBe(true);
      expect(await counts()).toEqual({ unread: 0, mentions: 0 });
    });

    it('counts none without a read position either', async () => {
      const mention = await message({ mention: true });
      await fanOut(mention);
      await db.message.update({
        where: { id: mention.id },
        data: { deletedAt: new Date() },
      });

      expect(await counts()).toEqual({ unread: 0, mentions: 0 });
    });
  });

  describe('other ways the position moves', () => {
    it('keeps a mention that arrived after "mark community read" moved it', async () => {
      const read = await message({ mention: true });
      const reply = await message({ mention: true, parentMessageId: read.id });
      await fanOut(read);
      await fanOut(reply);
      await markRead(read.id);
      await db.notification.updateMany({
        where: { userId: id.reader, messageId: read.id },
        data: { read: false },
      });
      const later = await message({ mention: true });
      await fanOut(later);

      // What markCommunityReadAndAnnounce does once the positions have moved
      await notifications.markChannelsNotificationsAsRead(id.reader, [
        channelId,
      ]);

      expect((await notificationFor(read.id))?.read).toBe(true);
      expect((await notificationFor(reply.id))?.read).toBe(true);
      expect((await notificationFor(later.id))?.read).toBe(false);
    });

    it('clears the mentions a send moves past, but not thread mentions', async () => {
      const mention = await message({ mention: true });
      const reply = await message({
        mention: true,
        parentMessageId: mention.id,
      });
      await fanOut(mention);
      await fanOut(reply);

      await http()
        .post('/api/messages')
        .set('Authorization', auth('reader'))
        .send({
          channelId,
          spans: [{ type: SpanType.PLAINTEXT, text: 'yo' }],
          attachments: [],
        })
        .expect(201);

      // The receipt is written after the response
      const deadline = Date.now() + 5000;
      while (
        !(await notificationFor(mention.id))?.read &&
        Date.now() < deadline
      ) {
        await new Promise((resolve) => setTimeout(resolve, 50));
      }
      expect((await notificationFor(mention.id))?.read).toBe(true);
      expect((await notificationFor(reply.id))?.read).toBe(false);
    });

    it('leaves unread a mention of the same millisecond as the last read message', async () => {
      const read = await message();
      const twin = await message({ mention: true });
      await db.message.update({
        where: { id: twin.id },
        data: { sentAt: read.sentAt },
      });
      await markRead(read.id);
      await fanOut({ ...twin, sentAt: read.sentAt });

      expect((await notificationFor(twin.id))?.read).toBe(false);
      await markRead(read.id);
      expect((await notificationFor(twin.id))?.read).toBe(false);
    });
  });

  describe('unread counts', () => {
    it("leaves out removed messages and the reader's own, but not webhooks'", async () => {
      const read = await message();
      await markRead(read.id);
      await message({ deletedAt: new Date() });
      await message({ author: 'reader' });
      expect(await counts()).toEqual({ unread: 0, mentions: 0 });

      await message({ author: null });
      await message();
      expect(await counts()).toEqual({ unread: 2, mentions: 0 });
    });

    it('does so without a read position too', async () => {
      await message({ deletedAt: new Date() });
      await message({ author: 'reader' });
      expect(await counts()).toEqual({ unread: 0, mentions: 0 });

      await message({ author: null });
      expect(await counts()).toEqual({ unread: 1, mentions: 0 });
    });

    it('still lists the mentions of a channel with nothing else unread', async () => {
      const parent = await message({ author: 'reader' });
      const reply = await message({
        mention: true,
        parentMessageId: parent.id,
      });
      await fanOut(reply);

      expect(await counts()).toEqual({ unread: 0, mentions: 1 });
    });
  });
});
