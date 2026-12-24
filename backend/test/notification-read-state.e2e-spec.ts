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
      const sent = jest.spyOn(app.get(WebsocketService), 'sendToRoom');

      await http()
        .delete(`/api/messages/${parent.id}`)
        .set('Authorization', auth('author'))
        .expect(204);

      const dismissed = sent.mock.calls
        .filter(([, event]) => event === ServerEvents.NOTIFICATION_DISMISSED)
        .map(([room, , payload]) => [
          room,
          (payload as { notificationId: string }).notificationId,
        ]);
      sent.mockRestore();
      expect(dismissed.sort()).toEqual(
        lost.map((n) => [`user:${id.reader}`, n]).sort(),
      );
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
