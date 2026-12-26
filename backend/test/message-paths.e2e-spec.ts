import { randomUUID } from 'crypto';
import { getQueueToken } from '@nestjs/bullmq';
import { EventEmitter2 } from '@nestjs/event-emitter';
import { ErrorCode, SendAck, ServerEvents } from '@semaphore-chat/shared';
import { Queue } from 'bullmq';
import Redis from 'ioredis';
import * as request from 'supertest';
import { emitClipMessageCreate } from '@/common/events/clip-message.events';
import { RoomName } from '@/common/utils/room-name.util';
import { DatabaseService } from '@/database/database.service';
import {
  LINK_PREVIEWS_QUEUE,
  MESSAGE_FANOUT_QUEUE,
} from '@/jobs/jobs.constants';
import { REDIS_CLIENT } from '@/redis/redis.constants';
import { WebsocketService } from '@/websocket/websocket.service';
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
 * Every path that posts a message, side by side: the answer, the events in
 * order, the rows, the queued jobs, and which refusal comes first.
 *
 * owner   InstanceRole.OWNER, sets things up
 * sender  Member of the community, posts
 * reader  Member of the community, writes the messages that get replies
 * sender and reader share a 1:1 DM.
 *
 * Lines marked "changes in PR n" record behaviour that a later change to the
 * posting code is expected to alter.
 */
describe('Message paths (e2e)', () => {
  let app: E2eApp;
  let db: DatabaseService;

  const http = () => request(app.getHttpServer());

  /** Bounded poll. */
  async function until(what: string, done: () => unknown) {
    for (let attempt = 0; attempt < 500; attempt++) {
      if (await done()) return;
      await new Promise((resolve) => setTimeout(resolve, 10));
    }
    throw new Error(`timed out waiting for ${what}`);
  }

  beforeAll(async () => {
    app = await createE2eApp();
    db = app.get(DatabaseService);
  });

  afterAll(async () => {
    await app.close();
  });

  describe('welcome message', () => {
    it('is stored with search text', async () => {
      const redis = app.get<Redis>(REDIS_CLIENT);
      await resetDatabase(app);
      await redis.del('onboarding:setup-token');
      await http().get('/api/onboarding/status').expect(200);
      await http()
        .post('/api/onboarding/setup')
        .send({
          adminUsername: 'mp-admin',
          adminPassword: 'Password123!',
          instanceName: 'Paths',
          setupToken: await redis.get('onboarding:setup-token'),
        })
        .expect(200);

      const [welcome] = await db.message.findMany({
        include: { spans: true },
      });
      expect(welcome.spans.map((s) => [s.position, s.type])).toEqual([
        [0, 'PLAINTEXT'],
      ]);
      expect(welcome.searchText).toContain('welcome to paths!');
      await redis.del('onboarding:setup-token');
    });
  });

  describe('posting', () => {
    const names = ['owner', 'sender', 'reader'] as const;
    type Who = (typeof names)[number];
    const token = {} as Record<Who, string>;
    const id = {} as Record<Who, string>;

    let channelId: string;
    let group: string;
    let webhook: { id: string; path: string };

    let fanout: Queue;
    let previews: Queue;
    let fanoutAdd: jest.SpyInstance;
    let previewAdd: jest.SpyInstance;
    let sendToRoom: jest.SpyInstance;

    const auth = (who: Who) => `Bearer ${token[who]}`;

    // --- masking ---------------------------------------------------------

    /** Known ids, and what they are called in the expectations. */
    const labels = new Map<string, string>();
    const label = (value: string, name: string) => {
      labels.set(value, `<${name}>`);
      return value;
    };

    /** Replaces ids and times, so whole payloads can be compared. */
    function mask<T = unknown>(value: unknown): T {
      let json = JSON.stringify(value);
      for (const [known, name] of labels) {
        json = json.split(known).join(name);
      }
      json = json
        .replace(/\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z/g, '<time>')
        .replace(/[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}/g, '<uuid>');
      return JSON.parse(json) as T;
    }

    // --- content ---------------------------------------------------------

    const span = (over: Record<string, unknown> = {}) => ({
      type: 'PLAINTEXT',
      text: 'hi',
      ...over,
    });
    const twoSpans = () => [
      span({ text: 'first ' }),
      span({ text: 'second', bold: true }),
    ];
    const tooLong = () => [span({ text: 'x'.repeat(4001) })];

    const spanDto = (over: Record<string, unknown>) => ({
      type: 'PLAINTEXT',
      text: null,
      userId: null,
      specialKind: null,
      communityId: null,
      aliasId: null,
      emojiId: null,
      bold: null,
      italic: null,
      strikethrough: null,
      code: null,
      channelId: null,
      ...over,
    });
    const twoSpanDtos = [
      spanDto({ text: 'first ' }),
      spanDto({ text: 'second', bold: true }),
    ];
    const attachmentDto = (n: number) => ({
      id: `<file${n}>`,
      filename: `file${n}.png`,
      mimeType: 'image/png',
      fileType: 'IMAGE',
      size: n,
      hasThumbnail: false,
      width: null,
      height: null,
    });
    const messageDto = (over: Record<string, unknown>) => ({
      clientNonce: null,
      id: '<message>',
      channelId: null,
      directMessageGroupId: null,
      authorId: '<sender>',
      spans: twoSpanDtos,
      attachments: [attachmentDto(1), attachmentDto(2)],
      pendingAttachments: 2,
      reactions: [],
      linkPreviews: null,
      replyCount: 0,
      lastReplyAt: null,
      pinned: false,
      pinnedAt: null,
      pinnedBy: null,
      sentAt: '<time>',
      editedAt: null,
      deletedAt: null,
      parentMessageId: null,
      replyToId: null,
      replyTo: null,
      webhook: null,
      deletedBy: null,
      deletedByReason: null,
      ...over,
    });

    async function makeFile(n: number, uploadedById = id.sender) {
      const file = await db.file.create({
        data: {
          filename: `file${n}.png`,
          mimeType: 'image/png',
          fileType: 'IMAGE',
          size: n,
          checksum: randomUUID(),
          uploadedById,
          resourceType: 'MESSAGE_ATTACHMENT',
          storagePath: `/tmp/${randomUUID()}.png`,
        },
      });
      return label(file.id, `file${n}`);
    }
    const twoFiles = async () => [await makeFile(1), await makeFile(2)];

    // --- sending ---------------------------------------------------------

    interface Input {
      spans?: object[];
      attachments?: string[];
      /** Left out of the payload when the key is absent. */
      pendingAttachments?: number | null;
      replyToId?: string;
    }

    interface Result {
      /** What the caller of the path gets back. */
      answer: unknown;
      /** Set when the message was accepted. */
      messageId?: string;
    }

    async function rest(url: string, input: Input): Promise<Result> {
      const res = await http()
        .post(url)
        .set('Authorization', auth('sender'))
        .send({ spans: twoSpans(), attachments: [], ...input });
      const body = res.body as Record<string, unknown>;
      return res.status === 201
        ? { answer: body, messageId: body.id as string }
        : {
            answer: {
              status: res.status,
              errorCode: body.errorCode,
              message: body.message,
            },
          };
    }

    const toChannel = (input: Input = {}) =>
      rest('/api/messages', { ...input, ...{ channelId } });
    const toDm = (input: Input = {}) =>
      rest('/api/messages/dm', {
        ...input,
        ...{ directMessageGroupId: group },
      });

    async function toThread(
      parent: string,
      input: Input = {},
    ): Promise<Result> {
      const ack: SendAck = await threadReply(app, auth('sender'), parent, {
        spans: twoSpans(),
        ...input,
      });
      return { answer: ack, messageId: ack.ok ? ack.messageId : undefined };
    }

    async function toWebhook(content: string): Promise<Result> {
      const res = await http().post(webhook.path).send({ content });
      const body = res.body as Record<string, unknown>;
      return res.status === 201
        ? { answer: body, messageId: body.id as string }
        : {
            answer: {
              status: res.status,
              errorCode: body.errorCode,
              message: body.message,
            },
          };
    }

    /** A clip that is ready to be posted, as the LiveKit module asks for it. */
    async function toClip(
      destination: 'channel' | 'dm',
      uploadedById = id.sender,
    ): Promise<Result> {
      const fileId = await makeFile(1, uploadedById);
      await db.file.update({
        where: { id: fileId },
        data: {
          filename: 'clip.mp4',
          mimeType: 'video/mp4',
          fileType: 'VIDEO',
          resourceType: 'REPLAY_CLIP',
          // A clip is posted once it is one
          replayClips: {
            create: { userId: uploadedById, durationSeconds: 30 },
          },
        },
      });
      try {
        const answer = await emitClipMessageCreate(app.get(EventEmitter2), {
          authorId: id.sender,
          fileId,
          durationSeconds: 30,
          sizeMB: 1,
          destination,
          targetChannelId: destination === 'channel' ? channelId : undefined,
          targetDirectMessageGroupId: destination === 'dm' ? group : undefined,
        });
        return { answer, messageId: answer.messageId };
      } catch (error) {
        const response = (
          error as { getResponse: () => Record<string, unknown> }
        ).getResponse();
        return {
          answer: {
            errorCode: response.errorCode,
            message: response.message,
          },
        };
      }
    }

    // --- observing -------------------------------------------------------

    const MESSAGE_EVENTS: ServerEvents[] = [
      ServerEvents.NEW_MESSAGE,
      ServerEvents.NEW_DM,
      ServerEvents.UPDATE_MESSAGE,
      ServerEvents.NEW_THREAD_REPLY,
      ServerEvents.THREAD_REPLY_COUNT_UPDATED,
      ServerEvents.READ_RECEIPT_UPDATED,
    ];

    /** `[room, event, payload]` of what posting sent, in order. */
    const events = () =>
      (sendToRoom.mock.calls as [string, ServerEvents, unknown][]).filter(
        ([, event]) => MESSAGE_EVENTS.includes(event),
      );

    const jobCalls = () =>
      [
        ...(fanoutAdd.mock.calls as [string, object, { jobId: string }][]),
        ...(previewAdd.mock.calls as [string, object, { jobId: string }][]),
      ].map(([name, data, opts]) => ({ name, data, jobId: opts.jobId }));

    const clearSpies = () => {
      sendToRoom.mockClear();
      fanoutAdd.mockClear();
      previewAdd.mockClear();
    };

    /**
     * Waits for what a send leaves running: the queued jobs, and the
     * sender's read mark where the path has one.
     */
    async function settled(receipt: boolean) {
      for (const { jobId } of jobCalls()) {
        const queue = jobId.startsWith('fanout-') ? fanout : previews;
        await until(`job ${jobId}`, async () =>
          (await queue.getJob(jobId))?.isCompleted(),
        );
      }
      if (receipt) {
        await until('the read receipt', () =>
          events().some(([, e]) => e === ServerEvents.READ_RECEIPT_UPDATED),
        );
      }
    }

    /** A message by the reader for a reply to hang from. */
    async function parentIn(place: 'channel' | 'dm') {
      const res = await http()
        .post(place === 'channel' ? '/api/messages' : '/api/messages/dm')
        .set('Authorization', auth('reader'))
        .send({
          spans: [span({ text: 'parent' })],
          attachments: [],
          ...(place === 'channel'
            ? { channelId }
            : { directMessageGroupId: group }),
        })
        .expect(201);
      const parent = (res.body as { id: string }).id;
      await settled(true);
      clearSpies();
      return label(parent, 'parent');
    }

    async function storedRow(messageId: string) {
      const row = await db.message.findUniqueOrThrow({
        where: { id: messageId },
        include: {
          spans: { orderBy: { position: 'asc' } },
          attachments: { orderBy: { position: 'asc' } },
        },
      });
      return mask({
        searchText: row.searchText,
        spans: row.spans.map((s) => [s.position, s.text]),
        attachments: row.attachments.map((a) => [a.position, a.fileId]),
        pendingAttachments: row.pendingAttachments,
        authorId: row.authorId,
      });
    }

    const readReceipts = (messageId: string) =>
      db.readReceipt.count({
        where: { userId: id.sender, lastReadMessageId: messageId },
      });

    const setSlowmode = (slowmodeSeconds: number) =>
      db.channel.update({
        where: { id: channelId },
        data: { slowmodeSeconds },
      });

    async function withSlowmode<T>(work: () => Promise<T>): Promise<T> {
      await setSlowmode(3600);
      try {
        return await work();
      } finally {
        await setSlowmode(0);
      }
    }

    async function withBlock<T>(work: () => Promise<T>): Promise<T> {
      await db.userBlock.create({
        data: { blockerId: id.reader, blockedId: id.sender },
      });
      try {
        return await work();
      } finally {
        await db.userBlock.deleteMany({ where: { blockerId: id.reader } });
      }
    }

    beforeAll(async () => {
      await resetDatabase(app);
      await seedInstanceInvite(app);
      fanout = app.get<Queue>(getQueueToken(MESSAGE_FANOUT_QUEUE));
      previews = app.get<Queue>(getQueueToken(LINK_PREVIEWS_QUEUE));
      fanoutAdd = jest.spyOn(fanout, 'add');
      previewAdd = jest.spyOn(previews, 'add');
      sendToRoom = jest.spyOn(app.get(WebsocketService), 'sendToRoom');

      for (const who of names) {
        const creds = { username: `mp-${who}`, password: 'Password123!' };
        id[who] = label((await registerUser(app, creds)).id, who);
        token[who] = (
          await loginUser(app, creds.username, creds.password)
        ).accessToken;
      }
      const community = await http()
        .post('/api/community')
        .set('Authorization', auth('owner'))
        .send({ name: 'Paths', description: 'e2e' })
        .expect(201);
      const communityId = (community.body as { id: string }).id;
      for (const who of ['sender', 'reader'] as const) {
        await http()
          .post('/api/membership')
          .set('Authorization', auth('owner'))
          .send({ userId: id[who], communityId })
          .expect(201);
      }
      const channel = await http()
        .post('/api/channels')
        .set('Authorization', auth('owner'))
        .send({ name: 'paths', communityId, type: 'TEXT', isPrivate: false })
        .expect(201);
      channelId = label((channel.body as { id: string }).id, 'channel');
      const dm = await http()
        .post('/api/direct-messages')
        .set('Authorization', auth('sender'))
        .send({ userIds: [id.reader] })
        .expect(201);
      group = label((dm.body as { id: string }).id, 'dm');
      const hook = await http()
        .post(`/api/channels/${channelId}/webhooks`)
        .set('Authorization', auth('owner'))
        .send({ name: 'hook' })
        .expect(201);
      const created = hook.body as { id: string; url: string };
      webhook = {
        id: label(created.id, 'webhook'),
        path: new URL(created.url, 'http://localhost').pathname,
      };
    });

    beforeEach(() => {
      clearSpies();
    });

    // --- what each path does --------------------------------------------

    interface Path {
      name: string;
      /** Makes what the send needs; returns the send itself. */
      prepare: () => Promise<() => Promise<Result>>;
      answer: unknown;
      events: () => unknown[];
      /** Jobs queued, of `fanout` and `preview`. */
      jobs: ('fanout' | 'preview')[];
      /** The room a queued link preview updates. */
      room: () => string;
      row: unknown;
      /** Whether the message is read for its sender. */
      receipt: boolean;
      /** For replies: what the parent is left with. */
      thread: boolean;
    }

    const row = (over: Record<string, unknown> = {}) => ({
      searchText: 'first  second',
      spans: [
        [0, 'first '],
        [1, 'second'],
      ],
      attachments: [
        [0, '<file1>'],
        [1, '<file2>'],
      ],
      pendingAttachments: 2,
      authorId: '<sender>',
      ...over,
    });

    const receiptEvent = (place: 'channel' | 'dm') => [
      RoomName.user('<sender>'),
      ServerEvents.READ_RECEIPT_UPDATED,
      {
        channelId: place === 'channel' ? '<channel>' : null,
        directMessageGroupId: place === 'dm' ? '<dm>' : null,
        lastReadMessageId: '<message>',
        lastReadAt: '<time>',
      },
    ];

    const replyEvents = (place: 'channel' | 'dm') => {
      const where = {
        channelId: place === 'channel' ? '<channel>' : null,
        directMessageGroupId: place === 'dm' ? '<dm>' : null,
      };
      const room = place === 'channel' ? '<channel>' : RoomName.dmGroup('<dm>');
      return [
        [
          room,
          ServerEvents.NEW_THREAD_REPLY,
          {
            reply: messageDto({ ...where, parentMessageId: '<parent>' }),
            parentMessageId: '<parent>',
          },
        ],
        [
          room,
          ServerEvents.THREAD_REPLY_COUNT_UPDATED,
          {
            parentMessageId: '<parent>',
            replyCount: 1,
            lastReplyAt: '<time>',
            ...where,
          },
        ],
      ];
    };

    const clipSpans = [spanDto({ text: 'Replay clip - 30s (1MB)' })];
    const clipDto = (over: Record<string, unknown>) =>
      messageDto({
        spans: clipSpans,
        attachments: [
          {
            ...attachmentDto(1),
            filename: 'clip.mp4',
            mimeType: 'video/mp4',
            fileType: 'VIDEO',
          },
        ],
        pendingAttachments: 0,
        ...over,
      });
    const clipRow = row({
      searchText: 'replay clip - 30s (1mb)',
      spans: [[0, 'Replay clip - 30s (1MB)']],
      attachments: [[0, '<file1>']],
      pendingAttachments: 0,
    });

    const full = async (): Promise<Input> => ({
      attachments: await twoFiles(),
      pendingAttachments: 2,
    });

    const paths: Path[] = [
      {
        name: 'channel',
        prepare: async () => {
          const input = await full();
          return () => toChannel(input);
        },
        answer: messageDto({ channelId: '<channel>' }),
        events: () => [
          [
            '<channel>',
            ServerEvents.NEW_MESSAGE,
            { message: messageDto({ channelId: '<channel>' }) },
          ],
          receiptEvent('channel'),
        ],
        jobs: ['fanout', 'preview'],
        room: () => '<channel>',
        row: row(),
        receipt: true,
        thread: false,
      },
      {
        name: 'DM',
        prepare: async () => {
          const input = await full();
          return () => toDm(input);
        },
        answer: messageDto({ directMessageGroupId: '<dm>' }),
        events: () => [
          [
            RoomName.dmGroup('<dm>'),
            ServerEvents.NEW_DM,
            { message: messageDto({ directMessageGroupId: '<dm>' }) },
          ],
          receiptEvent('dm'),
        ],
        jobs: ['fanout', 'preview'],
        room: () => RoomName.dmGroup('<dm>'),
        row: row(),
        receipt: true,
        thread: false,
      },
      {
        name: 'channel thread',
        prepare: async () => {
          const parent = await parentIn('channel');
          const input = await full();
          return () => toThread(parent, input);
        },
        answer: { ok: true, messageId: '<message>' },
        events: () => replyEvents('channel'),
        jobs: ['fanout', 'preview'],
        room: () => '<channel>',
        row: row(),
        receipt: false,
        thread: true,
      },
      {
        name: 'DM thread',
        prepare: async () => {
          const parent = await parentIn('dm');
          const input = await full();
          return () => toThread(parent, input);
        },
        answer: { ok: true, messageId: '<message>' },
        events: () => replyEvents('dm'),
        jobs: ['fanout', 'preview'],
        room: () => RoomName.dmGroup('<dm>'),
        row: row(),
        receipt: false,
        thread: true,
      },
      {
        name: 'webhook',
        prepare: () => Promise.resolve(() => toWebhook('from a hook')),
        answer: { id: '<message>' },
        events: () => [
          [
            '<channel>',
            ServerEvents.NEW_MESSAGE,
            {
              message: messageDto({
                channelId: '<channel>',
                authorId: null,
                spans: [spanDto({ text: 'from a hook' })],
                attachments: [],
                pendingAttachments: 0,
                webhook: { id: '<webhook>', name: 'hook', avatarUrl: null },
              }),
            },
          ],
        ],
        jobs: ['preview'],
        room: () => '<channel>',
        row: row({
          searchText: 'from a hook',
          spans: [[0, 'from a hook']],
          attachments: [],
          pendingAttachments: 0,
          authorId: null,
        }),
        receipt: false,
        thread: false,
      },
      {
        name: 'channel clip',
        prepare: () => Promise.resolve(() => toClip('channel')),
        answer: { messageId: '<message>' },
        events: () => [
          [
            '<channel>',
            ServerEvents.NEW_MESSAGE,
            { message: clipDto({ channelId: '<channel>' }) },
          ],
          receiptEvent('channel'),
        ],
        jobs: ['fanout'],
        room: () => '<channel>',
        row: clipRow,
        receipt: true,
        thread: false,
      },
      {
        name: 'DM clip',
        prepare: () => Promise.resolve(() => toClip('dm')),
        answer: { messageId: '<message>' },
        events: () => [
          [
            RoomName.dmGroup('<dm>'),
            ServerEvents.NEW_DM,
            { message: clipDto({ directMessageGroupId: '<dm>' }) },
          ],
          receiptEvent('dm'),
        ],
        jobs: ['fanout'],
        room: () => RoomName.dmGroup('<dm>'),
        row: clipRow,
        receipt: true,
        thread: false,
      },
    ];

    it.each(paths)('$name: answer, events, rows and jobs', async (path) => {
      const send = await path.prepare();
      const result = await send();
      label(result.messageId!, 'message');
      await settled(path.receipt);

      expect(mask(result.answer)).toEqual(path.answer);
      expect(mask(events())).toEqual(path.events());
      const jobs = {
        fanout: {
          name: 'fanout',
          data: { messageId: '<message>' },
          jobId: 'fanout-<message>',
        },
        preview: {
          name: 'process',
          data: {
            messageId: '<message>',
            room: path.room(),
            event: ServerEvents.UPDATE_MESSAGE,
          },
          jobId: 'preview-<message>',
        },
      };
      expect(mask(jobCalls())).toEqual(path.jobs.map((job) => jobs[job]));
      expect(await storedRow(result.messageId!)).toEqual(path.row);
      expect(await readReceipts(result.messageId!)).toBe(path.receipt ? 1 : 0);

      if (path.thread) {
        const reply = await db.message.findUniqueOrThrow({
          where: { id: result.messageId },
        });
        const parent = await db.message.findUniqueOrThrow({
          where: { id: reply.parentMessageId! },
        });
        expect(parent.replyCount).toBe(1);
        expect(parent.lastReplyAt).not.toBeNull();
        const subscribers = await db.threadSubscriber.findMany({
          where: { parentMessageId: parent.id },
        });
        expect(mask<string[]>(subscribers.map((s) => s.userId)).sort()).toEqual(
          ['<reader>', '<sender>'],
        );
      }
    });

    // --- pendingAttachments ---------------------------------------------

    const userPaths: {
      name: string;
      prepare: () => Promise<(input: Input) => Promise<Result>>;
      /** Stored for a null pendingAttachments. A missing one is 0 everywhere. */
      storedNull: number | null;
    }[] = [
      {
        name: 'channel',
        prepare: () => Promise.resolve(toChannel),
        storedNull: null,
      },
      { name: 'DM', prepare: () => Promise.resolve(toDm), storedNull: null },
      {
        name: 'channel thread',
        prepare: async () => {
          const parent = await parentIn('channel');
          return (input: Input) => toThread(parent, input);
        },
        storedNull: 0,
      },
      {
        name: 'DM thread',
        prepare: async () => {
          const parent = await parentIn('dm');
          return (input: Input) => toThread(parent, input);
        },
        storedNull: 0,
      },
    ];

    it.each(userPaths)(
      '$name: stores a missing, null and given pendingAttachments',
      async ({ prepare, storedNull }) => {
        const send = await prepare();
        const stored: (number | null)[] = [];
        for (const input of [
          {},
          { pendingAttachments: null },
          { pendingAttachments: 2 },
        ]) {
          const { messageId } = await send(input);
          const saved = await db.message.findUniqueOrThrow({
            where: { id: messageId },
          });
          stored.push(saved.pendingAttachments);
        }
        expect(stored).toEqual([0, storedNull, 2]);
      },
    );

    // --- empty spans -----------------------------------------------------

    it.each(userPaths.slice(0, 2))(
      '$name: refuses a message without spans',
      async ({ prepare }) => {
        const send = await prepare();
        const { answer } = await send({ spans: [] });
        expect(answer).toMatchObject({
          status: 400,
          errorCode: ErrorCode.VALIDATION_FAILED,
        });
      },
    );

    it.each(userPaths.slice(2))(
      '$name: accepts a reply without spans',
      async ({ prepare }) => {
        const send = await prepare();
        const { messageId } = await send({ spans: [] });
        expect(await db.messageSpan.count({ where: { messageId } })).toBe(0);
      },
    );

    // --- two faults at once ----------------------------------------------

    /** The refusal, whether it came over REST, the socket or the clip event. */
    const code = ({ answer }: Result) => {
      const a = answer as {
        errorCode?: string;
        error?: { errorCode: string };
      };
      return a.error?.errorCode ?? a.errorCode;
    };

    it('channel: slow mode comes before length', async () => {
      await toChannel();
      await withSlowmode(async () => {
        expect(code(await toChannel({ spans: tooLong() }))).toBe(
          ErrorCode.SLOWMODE,
        );
      });
      expect(code(await toChannel({ spans: tooLong() }))).toBe(
        ErrorCode.MESSAGE_TOO_LONG,
      );
    });

    it('channel thread: slow mode comes before length', async () => {
      const parent = await parentIn('channel');
      await toChannel();
      await withSlowmode(async () => {
        expect(code(await toThread(parent, { spans: tooLong() }))).toBe(
          ErrorCode.SLOWMODE,
        );
      });
      expect(code(await toThread(parent, { spans: tooLong() }))).toBe(
        ErrorCode.MESSAGE_TOO_LONG,
      );
    });

    it('channel clip: slow mode comes before a file that is not yours', async () => {
      await toChannel();
      await withSlowmode(async () => {
        expect(code(await toClip('channel', id.reader))).toBe(
          ErrorCode.SLOWMODE,
        );
      });
      expect(code(await toClip('channel', id.reader))).toBe(
        ErrorCode.FILE_NOT_OWNED,
      );
    });

    it.each([
      {
        name: 'DM',
        prepare: async () => {
          const attachments = [await makeFile(1, id.reader)];
          return () => toDm({ attachments });
        },
      },
      {
        name: 'DM thread',
        prepare: async () => {
          const parent = await parentIn('dm');
          const attachments = [await makeFile(1, id.reader)];
          return () => toThread(parent, { attachments });
        },
      },
      {
        name: 'DM clip',
        prepare: () => Promise.resolve(() => toClip('dm', id.reader)),
      },
    ])('$name: a block comes before a bad file', async ({ prepare }) => {
      const send = await prepare();
      await withBlock(async () => {
        expect(code(await send())).toBe(ErrorCode.DM_BLOCKED);
      });
      expect(code(await send())).toBe(ErrorCode.FILE_NOT_OWNED);
    });

    it('channel: a bad quote comes before a missing ATTACH_FILES', async () => {
      const elsewhere = (await toDm()).messageId!;
      const overwrite = (deny: string[]) =>
        http()
          .put(`/api/channels/${channelId}/overwrites`)
          .set('Authorization', auth('owner'))
          .send({
            preset: 'NORMAL',
            overwrites: deny.length
              ? [{ targetType: 'EVERYONE', allow: [], deny }]
              : [],
          })
          .expect(200);
      await overwrite(['ATTACH_FILES']);
      try {
        const attachments = [await makeFile(1)];
        expect(
          code(await toChannel({ attachments, replyToId: randomUUID() })),
        ).toBe(ErrorCode.QUOTE_NOT_FOUND);
        expect(
          code(await toChannel({ attachments, replyToId: elsewhere })),
        ).toBe(ErrorCode.QUOTE_OTHER_CONTEXT);
        expect(code(await toChannel({ attachments }))).toBe(
          ErrorCode.ATTACH_NOT_ALLOWED,
        );
      } finally {
        await overwrite([]);
      }
    });

    // --- mentions that resolve to nothing --------------------------------

    const deadMentions = [
      { type: 'USER_MENTION', key: 'userId' },
      { type: 'ALIAS_MENTION', key: 'aliasId' },
      { type: 'COMMUNITY_MENTION', key: 'communityId' },
    ];

    it.each(deadMentions)(
      'stores a $type of something deleted as plain text, on send, reply and edit',
      async ({ type, key }) => {
        const spans = [span({ type, text: '@gone', [key]: randomUUID() })];
        const before = await db.message.count();
        const storedAsText = async (messageId: string) => {
          const stored = await db.messageSpan.findMany({
            where: { messageId },
          });
          expect(
            stored.map((s) => [
              s.type,
              s.text,
              s.userId,
              s.aliasId,
              s.communityId,
            ]),
          ).toEqual([['PLAINTEXT', '@gone', null, null, null]]);
        };

        for (const send of [toChannel, toDm]) {
          await storedAsText((await send({ spans })).messageId!);
        }
        for (const place of ['channel', 'dm'] as const) {
          const parent = await parentIn(place);
          const { messageId } = await toThread(parent, { spans });
          await storedAsText(messageId!);
        }
        // The two parents and the four messages
        expect(await db.message.count()).toBe(before + 6);

        const own = (await toChannel()).messageId!;
        const edit = await http()
          .patch(`/api/messages/${own}`)
          .set('Authorization', auth('sender'))
          .send({ spans });
        expect(edit.status).toBe(200);
        await storedAsText(own);
      },
    );

    it('stores a mention of a group that does not resolve here as plain text', async () => {
      const place = await db.community.create({
        data: { name: `Groups ${randomUUID()}` },
      });
      try {
        const group = await db.aliasGroup.create({
          data: { name: 'team', communityId: place.id },
        });
        const spans = [
          span({ type: 'ALIAS_MENTION', text: '@team', aliasId: group.id }),
        ];
        for (const send of [toChannel, toDm]) {
          const { messageId } = await send({ spans });
          const [stored] = await db.messageSpan.findMany({
            where: { messageId },
          });
          expect([stored.type, stored.text, stored.aliasId]).toEqual([
            'PLAINTEXT',
            '@team',
            null,
          ]);
        }
      } finally {
        await db.community.delete({ where: { id: place.id } });
      }
    });

    // --- one file twice --------------------------------------------------

    it.each(userPaths)(
      '$name: attaches a file listed twice once',
      async ({ prepare }) => {
        const send = await prepare();
        const file = await makeFile(1);
        const { messageId } = await send({ attachments: [file, file] });
        const attached = await db.messageAttachment.findMany({
          where: { messageId },
        });
        expect(attached.map((a) => [a.position, a.fileId])).toEqual([
          [0, file],
        ]);
      },
    );

    it('edit: attaches a new file listed twice once', async () => {
      const own = (await toChannel()).messageId!;
      const file = await makeFile(1);
      const edit = await http()
        .patch(`/api/messages/${own}`)
        .set('Authorization', auth('sender'))
        .send({ attachments: [file, file] });
      expect(edit.status).toBe(200);
      expect(
        await db.messageAttachment.count({ where: { messageId: own } }),
      ).toBe(1);
    });

    it('edit: a message left without text is not found by its old text', async () => {
      const own = (await toChannel()).messageId!;
      const edit = await http()
        .patch(`/api/messages/${own}`)
        .set('Authorization', auth('sender'))
        .send({ spans: [span({ text: '' })] });
      expect(edit.status).toBe(200);
      const { searchText } = await db.message.findUniqueOrThrow({
        where: { id: own },
      });
      expect(searchText).toBeNull();
    });

    // --- a webhook deleted during its own post ---------------------------

    it('fails a post whose webhook is deleted meanwhile', async () => {
      const locks = lockHarness(() => db);
      // The post finds the webhook, then waits on its row to insert
      const deletion = locks.hold((tx) =>
        tx.webhook.delete({ where: { id: webhook.id } }),
      );
      await deletion.locked;
      const posted = toWebhook('too late');
      try {
        await locks.waitBlocked(1);
      } finally {
        await deletion.release();
      }
      expect((await posted).answer).toEqual({
        status: 404,
        errorCode: ErrorCode.NOT_FOUND,
        message: 'Webhook not found',
      });
      expect(sendToRoom).not.toHaveBeenCalledWith(
        channelId,
        ServerEvents.NEW_MESSAGE,
        expect.anything(),
      );
    });

    // --- rows that change during a post -----------------------------------

    it('answers five sends with one nonce in slow mode with one message', async () => {
      const before = await db.message.count();
      const clientNonce = randomUUID();
      // The sender's earlier messages are outside this window
      await db.message.updateMany({
        where: { channelId, authorId: id.sender },
        data: { sentAt: new Date(Date.now() - 2 * 3600_000) },
      });
      const results = await withSlowmode(() =>
        Promise.all(
          Array.from({ length: 5 }, () =>
            http()
              .post('/api/messages')
              .set('Authorization', auth('sender'))
              .send({
                channelId,
                spans: twoSpans(),
                attachments: [],
                clientNonce,
              }),
          ),
        ),
      );
      expect(results.map((r) => r.status)).toEqual([201, 201, 201, 201, 201]);
      expect(
        new Set(results.map((r) => (r.body as { id: string }).id)).size,
      ).toBe(1);
      expect(await db.message.count()).toBe(before + 1);
    });

    it('a reply that cannot be announced is still a success', async () => {
      const parent = await parentIn('channel');
      sendToRoom.mockImplementationOnce(() => {
        throw new Error('adapter down');
      });
      const { answer, messageId } = await toThread(parent);
      expect(answer).toMatchObject({ ok: true });
      expect(await db.message.count({ where: { id: messageId } })).toBe(1);
    });

    it('refuses a reply whose parent is removed meanwhile', async () => {
      const parent = await parentIn('channel');
      const locks = lockHarness(() => db);
      // The reply finds the parent, then waits on its row to insert
      const removal = locks.hold((tx) =>
        tx.message.update({
          where: { id: parent },
          data: { deletedAt: new Date() },
        }),
      );
      await removal.locked;
      const replying = toThread(parent);
      try {
        await locks.waitBlocked(1);
      } finally {
        await removal.release();
      }
      expect((await replying).answer).toMatchObject({
        ok: false,
        error: { errorCode: ErrorCode.NOT_FOUND },
      });
      expect(
        await db.message.count({ where: { parentMessageId: parent } }),
      ).toBe(0);
    });
  });
});
