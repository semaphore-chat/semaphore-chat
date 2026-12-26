import { replyId, threadReply } from './helpers/thread-reply';
import { randomUUID } from 'crypto';
import { getQueueToken } from '@nestjs/bullmq';
import { EventEmitter2 } from '@nestjs/event-emitter';
import { Queue } from 'bullmq';
import * as request from 'supertest';
import { emitClipMessageCreate } from '@/common/events/clip-message.events';
import { DatabaseService } from '@/database/database.service';
import {
  LINK_PREVIEWS_QUEUE,
  MESSAGE_FANOUT_QUEUE,
} from '@/jobs/jobs.constants';
import { NotificationsService } from '@/notifications/notifications.service';
import {
  createE2eApp,
  E2eApp,
  loginUser,
  registerUser,
  resetDatabase,
  seedInstanceInvite,
} from './helpers/e2e-app';

/**
 * What each kind of message does: who is notified (and how), whether it is
 * read for its author, and whether link previews are queued.
 *
 * author   writes the messages that get replies
 * replier  writes the replies and clips
 * member   mentioned; never writes
 * loud     notification level "all"
 * All four are in the community and in the group DM.
 */
describe('Message effects by kind (e2e)', () => {
  let app: E2eApp;
  let db: DatabaseService;
  let fanout: Queue;
  let previewQueue: Queue;
  let previews: jest.SpyInstance;

  const names = ['owner', 'author', 'replier', 'member', 'loud'] as const;
  type Who = (typeof names)[number];
  const token = {} as Record<Who, string>;
  const id = {} as Record<Who, string>;

  let communityId: string;
  let channelId: string;
  let group: string;

  const http = () => request(app.getHttpServer());
  const auth = (who: Who) => `Bearer ${token[who]}`;
  const span = (over: Record<string, unknown>) => ({
    type: 'PLAINTEXT',
    text: 'hi',
    userId: null,
    specialKind: null,
    communityId: null,
    aliasId: null,
    ...over,
  });
  const text = () => [span({ text: randomUUID() })];
  const mention = (who: Who) => [
    span({ type: 'USER_MENTION', text: `@${who}`, userId: id[who] }),
  ];

  const post = async (who: Who, url: string, body: object) => {
    const res = await http()
      .post(url)
      .set('Authorization', auth(who))
      .send({ attachments: [], ...body })
      .expect(201);
    return (res.body as { id: string }).id;
  };
  const inChannel = (who: Who, spans = text()) =>
    post(who, '/api/messages', { channelId, spans });
  const inDm = (who: Who, spans = text()) =>
    post(who, '/api/messages/dm', { directMessageGroupId: group, spans });
  const reply = async (who: Who, parent: string, spans = text()) =>
    replyId(await threadReply(app, auth(who), parent, { spans }));

  async function clip(destination: 'channel' | 'dm') {
    const file = await db.file.create({
      data: {
        filename: 'clip.mp4',
        mimeType: 'video/mp4',
        fileType: 'VIDEO',
        size: 1,
        checksum: randomUUID(),
        uploadedById: id.replier,
        resourceType: 'REPLAY_CLIP',
        fileUserId: id.replier,
        storagePath: `/tmp/${randomUUID()}.mp4`,
        replayClips: { create: { userId: id.replier, durationSeconds: 30 } },
      },
    });
    const { messageId } = await emitClipMessageCreate(app.get(EventEmitter2), {
      authorId: id.replier,
      fileId: file.id,
      durationSeconds: 30,
      sizeMB: 1,
      destination,
      targetChannelId: destination === 'channel' ? channelId : undefined,
      targetDirectMessageGroupId: destination === 'dm' ? group : undefined,
    });
    return messageId;
  }

  /** Waits for the message's queued fan-out (nothing to wait for if none). */
  async function fannedOut(messageId: string) {
    for (let attempt = 0; attempt < 60; attempt++) {
      const job = await fanout.getJob(`fanout-${messageId}`);
      if (job && (await job.isCompleted())) return true;
      // Enqueued just after the response; give up if it never shows
      if (!job && attempt > 20) return false;
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
    throw new Error(`fan-out of ${messageId} did not complete`);
  }

  /** `who type` of every notification for the message, sorted. */
  async function notified(messageId: string) {
    await fannedOut(messageId);
    const rows = await db.notification.findMany({ where: { messageId } });
    const who = (userId: string) => names.find((n) => id[n] === userId)!;
    return rows.map((r) => `${who(r.userId)} ${r.type}`).sort();
  }

  async function readFor(who: Who, messageId: string) {
    for (let attempt = 0; attempt < 30; attempt++) {
      const receipt = await db.readReceipt.findFirst({
        where: { userId: id[who], lastReadMessageId: messageId },
      });
      if (receipt) return true;
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
    return false;
  }

  const follow = (who: Who, parent: string) =>
    http()
      .post(`/api/threads/${parent}/subscribe`)
      .set('Authorization', auth(who))
      .expect(204);

  /** Waits until a query waits on a lock taken by a ThreadSubscriber insert. */
  async function blockedOnThreadSubscriber() {
    for (let attempt = 0; attempt < 60; attempt++) {
      const [{ count }] = await db.$queryRaw<{ count: bigint }[]>`
        SELECT count(*) FROM pg_stat_activity
        WHERE datname = current_database() AND wait_event_type = 'Lock'
          AND query LIKE 'INSERT INTO%"ThreadSubscriber"%'`;
      if (count > 0) return;
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
    throw new Error('the reply never waited for the follow');
  }

  const previewQueued = (messageId: string) =>
    (previews.mock.calls as unknown[][]).some(
      (call) => (call[1] as { messageId: string }).messageId === messageId,
    );

  /** A worker took the preview job and finished it. */
  async function previewDone(messageId: string) {
    for (let attempt = 0; attempt < 60; attempt++) {
      const job = await previewQueue.getJob(`preview-${messageId}`);
      if (job && (await job.isCompleted())) return true;
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
    return false;
  }

  beforeAll(async () => {
    app = await createE2eApp();
    db = app.get(DatabaseService);
    await resetDatabase(app);
    await seedInstanceInvite(app);
    fanout = app.get<Queue>(getQueueToken(MESSAGE_FANOUT_QUEUE));
    previewQueue = app.get<Queue>(getQueueToken(LINK_PREVIEWS_QUEUE));
    previews = jest.spyOn(previewQueue, 'add');

    for (const who of names) {
      const creds = { username: `me-${who}`, password: 'Password123!' };
      id[who] = (await registerUser(app, creds)).id;
      token[who] = (
        await loginUser(app, creds.username, creds.password)
      ).accessToken;
    }
    const community = await http()
      .post('/api/community')
      .set('Authorization', auth('owner'))
      .send({ name: 'Effects', description: 'e2e' })
      .expect(201);
    communityId = (community.body as { id: string }).id;
    for (const who of ['author', 'replier', 'member', 'loud'] as const) {
      await http()
        .post('/api/membership')
        .set('Authorization', auth('owner'))
        .send({ userId: id[who], communityId })
        .expect(201);
    }
    const channel = await http()
      .post('/api/channels')
      .set('Authorization', auth('owner'))
      .send({ name: 'effects', communityId, type: 'TEXT', isPrivate: false })
      .expect(201);
    channelId = (channel.body as { id: string }).id;
    const dm = await http()
      .post('/api/direct-messages')
      .set('Authorization', auth('author'))
      .send({ userIds: [id.replier, id.member, id.loud] })
      .expect(201);
    group = (dm.body as { id: string }).id;
    // The owner must not add "all" rows of their own
    await db.userNotificationSettings.upsert({
      where: { userId: id.loud },
      create: { userId: id.loud, defaultChannelLevel: 'all' },
      update: { defaultChannelLevel: 'all' },
    });
  });

  afterAll(async () => {
    await app.close();
  });

  beforeEach(async () => {
    await db.notification.deleteMany({});
  });

  it('channel message: mention, all-level, read, preview', async () => {
    const message = await inChannel('replier', mention('member'));
    expect(await notified(message)).toEqual([
      'loud CHANNEL_MESSAGE',
      'member USER_MENTION',
    ]);
    expect(await readFor('replier', message)).toBe(true);
    expect(previewQueued(message)).toBe(true);
    expect(await previewDone(message)).toBe(true);
  });

  it('DM message: mention and everyone else, read, preview', async () => {
    const message = await inDm('replier', mention('member'));
    expect(await notified(message)).toEqual([
      'author DIRECT_MESSAGE',
      'loud DIRECT_MESSAGE',
      'member DIRECT_MESSAGE',
    ]);
    expect(await readFor('replier', message)).toBe(true);
    expect(previewQueued(message)).toBe(true);
  });

  it('thread reply in a channel: mention and the parent author, nobody else', async () => {
    const parent = await inChannel('author');
    await fannedOut(parent);
    const message = await reply('replier', parent, mention('member'));

    expect(await notified(message)).toEqual([
      'author THREAD_REPLY',
      'member USER_MENTION',
    ]);
    const rows = await db.notification.findMany({
      where: { messageId: message },
    });
    expect(rows.map((r) => r.parentMessageId)).toEqual([parent, parent]);
    // A reply is not in the timeline, so it moves no read position
    expect(await readFor('replier', message)).toBe(false);
    expect(previewQueued(message)).toBe(true);
    expect(await previewDone(message)).toBe(true);
  });

  it('thread reply in a DM: mention and the parent author, nobody else', async () => {
    const parent = await inDm('author');
    await fannedOut(parent);
    const message = await reply('replier', parent, mention('member'));

    expect(await notified(message)).toEqual([
      'author THREAD_REPLY',
      'member DIRECT_MESSAGE',
    ]);
    expect(previewQueued(message)).toBe(true);
  });

  it('gives a subscriber who is also mentioned one notification, and a retry none', async () => {
    const parent = await inChannel('author');
    await fannedOut(parent);
    const message = await reply('replier', parent, mention('author'));
    expect(await notified(message)).toEqual(['author USER_MENTION']);

    const row = await db.message.findUniqueOrThrow({
      where: { id: message },
      include: { spans: true },
    });
    await app.get(NotificationsService).processMessageForNotifications(row);
    expect(await notified(message)).toEqual(['author USER_MENTION']);
  });

  it('keeps the parent author unsubscribed once they leave the thread', async () => {
    const parent = await inChannel('author');
    const first = await reply('replier', parent);
    expect(await notified(first)).toEqual(['author THREAD_REPLY']);

    await http()
      .delete(`/api/threads/${parent}/subscribe`)
      .set('Authorization', auth('author'))
      .expect(204);
    const second = await reply('replier', parent);
    expect(await notified(second)).toEqual([]);
  });

  it('subscribes the parent author on the first reply to a followed message', async () => {
    const parent = await inChannel('author');
    await follow('member', parent);
    const message = await reply('replier', parent);
    expect(await notified(message)).toEqual([
      'author THREAD_REPLY',
      'member THREAD_REPLY',
    ]);
  });

  it('accepts a first reply while the parent author is following', async () => {
    const parent = await inChannel('author');
    let message: Promise<string> | undefined;
    // The follow is committed only once the reply is waiting on it
    await db.$transaction(
      async (tx) => {
        await tx.threadSubscriber.create({
          data: { userId: id.author, parentMessageId: parent },
        });
        message = reply('replier', parent);
        message.catch(() => undefined);
        await blockedOnThreadSubscriber();
      },
      { timeout: 15_000 },
    );
    expect(await notified(await message!)).toEqual(['author THREAD_REPLY']);
  });

  it('keeps a thread mention unread when the channel or DM is read', async () => {
    for (const send of [inChannel, inDm]) {
      const parent = await send('author');
      await fannedOut(parent);
      const inThread = await reply('replier', parent, mention('member'));
      await notified(inThread);
      const inTimeline = await send('replier', mention('member'));
      await notified(inTimeline);

      await http()
        .post('/api/read-receipts/mark-read')
        .set('Authorization', auth('member'))
        .send({
          lastReadMessageId: inTimeline,
          ...(send === inChannel
            ? { channelId }
            : { directMessageGroupId: group }),
        })
        .expect(200);

      const rows = await db.notification.findMany({
        where: { userId: id.member, messageId: { in: [inThread, inTimeline] } },
      });
      expect(
        Object.fromEntries(rows.map((r) => [r.messageId, r.read])),
      ).toEqual({ [inThread]: false, [inTimeline]: true });
    }
  });

  it('reads a thread mention too when the whole community is marked read', async () => {
    const parent = await inChannel('author');
    const inThread = await reply('replier', parent, mention('member'));
    await notified(inThread);

    await http()
      .post(`/api/read-receipts/communities/${communityId}/mark-read`)
      .set('Authorization', auth('member'))
      .expect(200);

    const row = await db.notification.findFirstOrThrow({
      where: { userId: id.member, messageId: inThread },
    });
    expect(row.read).toBe(true);
  });

  it('does not tell a subscriber about replies from someone they blocked', async () => {
    const parent = await inChannel('author');
    await follow('member', parent);
    await db.userBlock.create({
      data: { blockerId: id.member, blockedId: id.replier },
    });
    try {
      const message = await reply('replier', parent);
      expect(await notified(message)).toEqual(['author THREAD_REPLY']);
    } finally {
      await db.userBlock.deleteMany({ where: { blockerId: id.member } });
    }
  });

  it('does not subscribe an author who replies to their own message', async () => {
    const parent = await inChannel('author');
    await reply('author', parent);
    const subscribers = await db.threadSubscriber.findMany({
      where: { parentMessageId: parent },
    });
    expect(subscribers.map((s) => s.userId)).toEqual([id.author]);
  });

  it('respects a muted channel and lost access for a mention in a thread', async () => {
    const hidden = await db.channel.create({
      data: { name: 'hidden', communityId, type: 'TEXT', isPrivate: true },
    });
    await db.channelMembership.createMany({
      data: [id.author, id.replier].map((userId) => ({
        userId,
        channelId: hidden.id,
      })),
    });
    const parent = await post('author', '/api/messages', {
      channelId: hidden.id,
      spans: text(),
    });
    const outside = await reply('replier', parent, mention('member'));
    expect(await notified(outside)).toEqual(['author THREAD_REPLY']);

    await db.channelNotificationOverride.create({
      data: { userId: id.member, channelId, level: 'none' },
    });
    try {
      const open = await inChannel('author');
      const muted = await reply('replier', open, mention('member'));
      expect(await notified(muted)).toEqual(['author THREAD_REPLY']);

      // The parent's author muted the channel too: its threads are quiet
      await db.channelNotificationOverride.create({
        data: { userId: id.author, channelId, level: 'none' },
      });
      const quiet = await reply('replier', open, text());
      expect(await notified(quiet)).toEqual([]);
    } finally {
      await db.channelNotificationOverride.deleteMany({
        where: { userId: { in: [id.member, id.author] } },
      });
    }
  });

  it('channel clip: all-level notification and read for its author', async () => {
    const message = await clip('channel');
    expect(await notified(message)).toEqual(['loud CHANNEL_MESSAGE']);
    expect(await readFor('replier', message)).toBe(true);
    expect(previewQueued(message)).toBe(false);
  });

  it('DM clip: notifies the group and is read for its author', async () => {
    const message = await clip('dm');
    expect(await notified(message)).toEqual([
      'author DIRECT_MESSAGE',
      'loud DIRECT_MESSAGE',
      'member DIRECT_MESSAGE',
    ]);
    expect(await readFor('replier', message)).toBe(true);
  });
});
