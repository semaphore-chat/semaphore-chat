import { TestBed } from '@suites/unit';
import type { Mocked } from '@suites/doubles.jest';
import {
  BadRequestException,
  ForbiddenException,
  Logger,
  NotFoundException,
} from '@nestjs/common';
import { Prisma, RbacActions } from '@prisma/client';
import {
  ErrorCode,
  MAX_MESSAGE_LENGTH,
  ServerEvents,
} from '@semaphore-chat/shared';
import { DatabaseService } from '@/database/database.service';
import { ModerationService } from '@/moderation/moderation.service';
import { ReadReceiptsService } from '@/read-receipts/read-receipts.service';
import { PermissionsService } from '@/roles/permissions.service';
import { createMockDatabase } from '@/test-utils';
import { WebsocketService } from '@/websocket/websocket.service';
import { MessageDispatchService } from '../message-dispatch.service';
import { MessagePostService } from './message-post.service';
import { channelPost, directMessagePost } from './post-from-dto';
import type { MessagePost, ReadableContent } from './post.types';

/** A row as `message.create` returns it, from the data it was given. */
const row = (data: Record<string, any> = {}) => ({
  id: 'msg-1',
  channelId: null,
  directMessageGroupId: null,
  parentMessageId: null,
  deletedAt: null,
  editedAt: null,
  ...data,
  sentAt: new Date(),
  spans: [],
  reactions: [],
  attachments: [],
});

const NONCE = '0b4d1f9e-3b0a-4c7e-9d55-0f6a7a1b2c3d';

const prismaError = (code: string, target?: string[]) =>
  new Prisma.PrismaClientKnownRequestError(code, {
    code,
    clientVersion: 'test',
    meta: target ? { target } : undefined,
  });

const content = (over: Partial<ReadableContent> = {}) => ({
  kind: 'readable' as const,
  spans: [{ type: 'PLAINTEXT' as const, text: 'hello' }],
  attachments: [] as string[],
  ...over,
});

const toChannel = (over: Partial<MessagePost> = {}): MessagePost => ({
  to: { channelId: 'channel-1' },
  by: { userId: 'user-1' },
  content: content(),
  ...over,
});
const toDm = (over: Partial<MessagePost> = {}) =>
  toChannel({ to: { directMessageGroupId: 'group-1' }, ...over });
const toThread = (over: Partial<MessagePost> = {}) =>
  toChannel({ to: { parentMessageId: 'parent-1' }, ...over });
const toWebhook = (over: Partial<MessagePost> = {}) =>
  toChannel({ by: { webhookId: 'hook-1' }, ...over });

describe('MessagePostService', () => {
  let service: MessagePostService;
  let db: ReturnType<typeof createMockDatabase> & {
    messageNonceTombstone: { findUnique: jest.Mock };
  };
  let permissions: Mocked<PermissionsService>;
  let moderation: Mocked<ModerationService>;
  let readReceipts: Mocked<ReadReceiptsService>;
  let websocket: Mocked<WebsocketService>;
  let dispatch: Mocked<MessageDispatchService>;
  /** The steps that ran, in order. */
  let steps: string[];

  const receipt = {
    channelId: 'channel-1',
    directMessageGroupId: null,
    lastReadMessageId: 'msg-1',
    lastReadAt: new Date(),
  };
  /** The receipt is deliberately not awaited by the send. */
  const flush = () => new Promise((resolve) => setImmediate(resolve));

  const parent = (over: Record<string, unknown> = {}) => ({
    id: 'parent-1',
    authorId: 'parent-author',
    channelId: 'channel-1',
    directMessageGroupId: null,
    parentMessageId: null,
    deletedAt: null,
    ...over,
  });
  /** The parent as looked up, then its counts after the commit. */
  const withParent = (over: Record<string, unknown> = {}) =>
    db.message.findUnique.mockImplementation(({ select }: any) =>
      Promise.resolve(
        select?.replyCount
          ? { replyCount: 1, lastReplyAt: new Date() }
          : parent(over),
      ),
    );

  const createdData = () => db.message.create.mock.calls[0][0].data;

  beforeEach(async () => {
    steps = [];
    const step =
      <T>(name: string, result: T) =>
      () => {
        steps.push(name);
        return Promise.resolve(result);
      };

    db = createMockDatabase() as typeof db;
    db.messageNonceTombstone = {
      findUnique: jest.fn().mockResolvedValue(null),
    };
    db.message.create.mockImplementation(({ data }: any) => {
      steps.push('insert');
      const stored = { ...data };
      delete stored.spans;
      delete stored.attachments;
      return Promise.resolve(row(stored));
    });
    db.message.update.mockImplementation(
      step('count reply', { replyCount: 1 }),
    );
    db.threadSubscriber.createMany.mockResolvedValue({ count: 1 });
    db.threadSubscriber.upsert.mockResolvedValue({});
    db.directMessageGroupMember.findFirst.mockImplementation(
      step('member', { id: 'member-1' }),
    );
    db.directMessageGroup.findUnique.mockImplementation(
      step('block', { isGroup: true, members: [] }),
    );
    db.channel.findUnique.mockImplementation(({ select }: any) => {
      if (select?.slowmodeSeconds) steps.push('slowmode');
      return Promise.resolve({ slowmodeSeconds: 0, communityId: 'c1' });
    });
    db.file.count.mockImplementation(({ where }: any) => {
      steps.push('own files');
      return Promise.resolve(where.id.in.length);
    });
    db.file.findMany.mockResolvedValue([]);
    db.$queryRaw.mockImplementation((sql: TemplateStringsArray) => {
      const text = sql.join('?');
      steps.push(`lock ${/FROM\s+"(\w+)"/.exec(text)?.[1] ?? 'unknown'}`);
      // Any other row lock finds its row; files are all still live
      return Promise.resolve(
        text.includes('"File"') ? [{ id: 'file-1' }] : [{ id: 'row' }],
      );
    });

    const { unit, unitRef } = await TestBed.solitary(MessagePostService)
      .mock(DatabaseService)
      .final(db)
      .compile();
    service = unit;
    permissions = unitRef.get(PermissionsService);
    moderation = unitRef.get(ModerationService);
    readReceipts = unitRef.get(ReadReceiptsService);
    websocket = unitRef.get(WebsocketService);
    dispatch = unitRef.get(MessageDispatchService);

    moderation.getCommunityIdFromChannel.mockResolvedValue('c1');
    moderation.isUserTimedOut.mockImplementation(
      step('timeout', { isTimedOut: false }),
    );
    permissions.userHasChannelActions.mockImplementation(
      step('create message', true),
    );
    permissions.assertCanAttachFiles.mockImplementation(
      step('attach files', undefined),
    );
    dispatch.dispatch.mockResolvedValue(undefined);
    readReceipts.markAsRead.mockResolvedValue(receipt as never);
  });

  afterEach(() => {
    jest.restoreAllMocks();
    jest.clearAllMocks();
  });

  describe('step order', () => {
    const files = content({ attachments: ['file-1'] });

    it('channel', async () => {
      await service.post(toChannel({ content: files }));
      expect(steps).toEqual([
        'timeout',
        'create message',
        'slowmode',
        'attach files',
        'own files',
        'slowmode',
        'lock Channel',
        'lock User',
        'insert',
        'lock File',
      ]);
    });

    it('DM', async () => {
      await service.post(toDm({ content: files }));
      expect(steps).toEqual([
        'member',
        'block',
        'own files',
        'lock DirectMessageGroup',
        'lock User',
        'insert',
        'lock File',
      ]);
    });

    it('channel thread', async () => {
      withParent();
      await service.post(toThread({ content: files }));
      expect(steps).toEqual([
        'timeout',
        'create message',
        'slowmode',
        'attach files',
        'own files',
        'slowmode',
        'lock Channel',
        'lock User',
        'lock User',
        'lock Message',
        'insert',
        'count reply',
        'lock File',
      ]);
    });

    it('DM thread', async () => {
      withParent({ channelId: null, directMessageGroupId: 'group-1' });
      await service.post(toThread());
      expect(steps).toEqual([
        'member',
        'block',
        'lock DirectMessageGroup',
        'lock User',
        'lock User',
        'lock Message',
        'insert',
        'count reply',
      ]);
    });

    it('webhook: no sender checks', async () => {
      await service.post(toWebhook());
      expect(steps).toEqual(['lock Channel', 'insert']);
    });
  });

  describe('slow mode, checked together with the write', () => {
    beforeEach(() => {
      db.channel.findUnique.mockImplementation(({ select }: any) => {
        if (select?.slowmodeSeconds) steps.push('slowmode');
        return Promise.resolve({ slowmodeSeconds: 60, communityId: 'c1' });
      });
      db.message.findFirst.mockImplementation(() => {
        steps.push('last message');
        return Promise.resolve(null);
      });
      db.$executeRaw.mockImplementation(() => {
        steps.push('advisory lock');
        return Promise.resolve(1);
      });
      db.message.findUnique.mockImplementation(({ where }: any) => {
        if (where.authorId_clientNonce) steps.push('nonce');
        return Promise.resolve(null);
      });
    });

    const recheck = [
      'slowmode',
      'advisory lock',
      'nonce',
      'slowmode',
      'last message',
      'lock Channel',
    ];

    it('locks first, then looks for the nonce, then checks again', async () => {
      await service.post(toChannel({ clientNonce: NONCE }));

      expect(steps).toEqual([
        'nonce',
        'timeout',
        'create message',
        'slowmode',
        'last message',
        ...recheck,
        'lock User',
        'insert',
      ]);
      expect(db.$executeRaw.mock.calls[0][1]).toBe('slowmode:channel-1:user-1');
    });

    it('does the same for a thread reply', async () => {
      db.message.findUnique.mockImplementation(({ where, select }: any) => {
        if (where.authorId_clientNonce) {
          steps.push('nonce');
          return Promise.resolve(null);
        }
        return Promise.resolve(
          select?.replyCount
            ? { replyCount: 1, lastReplyAt: new Date() }
            : parent(),
        );
      });

      await service.post(toThread({ clientNonce: NONCE }));

      expect(steps.join()).toContain(recheck.join());
    });

    it('refuses on what the second check finds, and writes nothing', async () => {
      db.message.findFirst
        .mockResolvedValueOnce(null)
        .mockResolvedValue({ sentAt: new Date() });

      await expect(service.post(toChannel())).rejects.toMatchObject({
        response: { errorCode: ErrorCode.SLOWMODE },
      });
      expect(db.message.create).not.toHaveBeenCalled();
    });

    it('stores the message if slow mode was switched off during the wait', async () => {
      let on = true;
      db.channel.findUnique.mockImplementation(() =>
        Promise.resolve({ slowmodeSeconds: on ? 60 : 0, communityId: 'c1' }),
      );
      db.$executeRaw.mockImplementation(() => {
        on = false;
        return Promise.resolve(1);
      });
      db.message.findFirst
        .mockResolvedValueOnce(null)
        .mockResolvedValue({ sentAt: new Date() });

      await service.post(toChannel());

      expect(db.message.create).toHaveBeenCalledTimes(1);
    });

    it('returns a message stored meanwhile, without announcing it', async () => {
      const stored = row({
        id: 'twin',
        channelId: 'channel-1',
        authorId: 'user-1',
        clientNonce: NONCE,
      });
      db.message.findUnique
        .mockResolvedValueOnce(null)
        .mockResolvedValue(stored);
      db.message.findFirst
        .mockResolvedValueOnce(null)
        .mockResolvedValue({ sentAt: new Date() });

      const result = await service.post(toChannel({ clientNonce: NONCE }));
      await flush();

      expect(result.id).toBe('twin');
      expect(db.message.create).not.toHaveBeenCalled();
      expect(dispatch.dispatch).not.toHaveBeenCalled();
      expect(readReceipts.markAsRead).not.toHaveBeenCalled();
    });

    it.each([
      ['a webhook', () => toWebhook()],
      ['a DM', () => toDm()],
    ])('takes no advisory lock for %s', async (_name, build) => {
      await service.post(build());

      expect(db.$executeRaw).not.toHaveBeenCalled();
      expect(steps).not.toContain('slowmode');
    });

    it('takes no advisory lock in a channel without slow mode', async () => {
      db.channel.findUnique.mockResolvedValue({ slowmodeSeconds: 0 });

      await service.post(toChannel());

      expect(db.$executeRaw).not.toHaveBeenCalled();
    });
  });

  describe('target and permission', () => {
    it('refuses a payload naming a channel and a group, after slow mode', async () => {
      await expect(
        service.post(toChannel({ namesTwoTargets: true })),
      ).rejects.toMatchObject({
        response: { errorCode: ErrorCode.MESSAGE_TARGET_INVALID },
      });
      expect(steps).toEqual(['timeout', 'create message', 'slowmode']);
      expect(db.message.create).not.toHaveBeenCalled();
    });

    it.each([
      ['a channel send', channelPost, 'channelId is required'],
      ['a DM send', directMessagePost, 'directMessageGroupId is required'],
    ])('%s requires its target', (_name, build, message) => {
      expect(() => build('user-1', { spans: [] } as never)).toThrow(message);
    });

    it('asks for CREATE_MESSAGE in the channel', async () => {
      permissions.userHasChannelActions.mockResolvedValue(false);

      await expect(service.post(toChannel())).rejects.toThrow(
        ForbiddenException,
      );
      expect(permissions.userHasChannelActions).toHaveBeenCalledWith(
        'user-1',
        'channel-1',
        [RbacActions.CREATE_MESSAGE],
      );
      expect(db.message.create).not.toHaveBeenCalled();
    });

    it('refuses a timed-out sender with the time remaining', async () => {
      moderation.isUserTimedOut.mockResolvedValue({
        isTimedOut: true,
        expiresAt: new Date(Date.now() + 30_000),
      });

      await expect(service.post(toChannel())).rejects.toThrow(
        /Time remaining: 30 seconds/,
      );
      expect(db.message.create).not.toHaveBeenCalled();
    });

    it('refuses a send inside the slow-mode window', async () => {
      db.channel.findUnique.mockResolvedValue({ slowmodeSeconds: 60 });
      db.message.findFirst.mockResolvedValue({ sentAt: new Date() });

      await expect(service.post(toChannel())).rejects.toMatchObject({
        response: { errorCode: ErrorCode.SLOWMODE, retryAfterMs: 60_000 },
      });
      expect(db.message.create).not.toHaveBeenCalled();
    });
  });

  describe('ATTACH_FILES and own files', () => {
    it('checks ATTACH_FILES when sending files or pending attachments', async () => {
      await service.post(
        toChannel({ content: content({ attachments: ['file-1'] }) }),
      );
      await service.post(
        toChannel({ content: content({ pendingAttachments: 2 }) }),
      );

      expect(permissions.assertCanAttachFiles).toHaveBeenCalledTimes(2);
      expect(permissions.assertCanAttachFiles).toHaveBeenCalledWith(
        'user-1',
        'channel-1',
      );
    });

    it('rejects the message when the check fails', async () => {
      permissions.assertCanAttachFiles.mockRejectedValue(
        new ForbiddenException(),
      );

      await expect(
        service.post(
          toChannel({ content: content({ attachments: ['file-1'] }) }),
        ),
      ).rejects.toThrow(ForbiddenException);
      expect(db.message.create).not.toHaveBeenCalled();
    });

    it("rejects a file the author didn't upload", async () => {
      db.file.count.mockResolvedValue(0);

      await expect(
        service.post(
          toChannel({ content: content({ attachments: ['file-1'] }) }),
        ),
      ).rejects.toThrow('You can only attach files you uploaded');
      expect(db.message.create).not.toHaveBeenCalled();
    });

    it('skips the check for text-only, webhook and DM messages', async () => {
      await service.post(toChannel());
      await service.post(
        toWebhook({ content: content({ attachments: ['file-1'] }) }),
      );
      await service.post(
        toDm({ content: content({ attachments: ['file-1'] }) }),
      );

      expect(permissions.assertCanAttachFiles).not.toHaveBeenCalled();
    });
  });

  describe('the row', () => {
    it('writes a channel message as its sender', async () => {
      await service.post(toChannel({ clientNonce: NONCE }));

      expect(createdData()).toMatchObject({
        channelId: 'channel-1',
        directMessageGroupId: null,
        parentMessageId: null,
        authorId: 'user-1',
        clientNonce: NONCE,
        searchText: 'hello',
        sentAt: expect.any(Date),
        spans: { create: [{ position: 0, text: 'hello' }] },
      });
      expect(createdData()).not.toHaveProperty('id');
    });

    it('attributes a webhook message to the webhook, not a user', async () => {
      await service.post(toWebhook());

      expect(createdData()).toMatchObject({
        authorId: null,
        webhookId: 'hook-1',
        channelId: 'channel-1',
      });
    });

    it.each([
      ['exactly the maximum length', MAX_MESSAGE_LENGTH, true],
      ['one code point over', MAX_MESSAGE_LENGTH + 1, false],
    ])('limits the length: %s', async (_name, length, accepted) => {
      const send = service.post(
        toChannel({
          content: content({
            spans: [{ type: 'PLAINTEXT', text: 'a'.repeat(length) }],
          }),
        }),
      );
      if (accepted) {
        await expect(send).resolves.toBeDefined();
      } else {
        await expect(send).rejects.toThrow(BadRequestException);
        expect(db.message.create).not.toHaveBeenCalled();
      }
    });
  });

  describe('a quote', () => {
    const quoting = toChannel({ content: content({ replyToId: 'quoted' }) });

    it('must exist', async () => {
      db.message.findUnique.mockResolvedValue(null);
      await expect(service.post(quoting)).rejects.toMatchObject({
        response: { errorCode: ErrorCode.QUOTE_NOT_FOUND },
      });
    });

    it('must be in the same place', async () => {
      db.message.findUnique.mockResolvedValue({ channelId: 'other' });
      await expect(service.post(quoting)).rejects.toMatchObject({
        response: { errorCode: ErrorCode.QUOTE_OTHER_CONTEXT },
      });
      expect(db.message.create).not.toHaveBeenCalled();
    });
  });

  describe('a DM', () => {
    it('refuses a sender who is not in the group, before anything else', async () => {
      db.directMessageGroupMember.findFirst.mockResolvedValue(null);

      await expect(service.post(toDm({ clientNonce: NONCE }))).rejects.toThrow(
        'You are not a member of this DM group',
      );
      expect(db.directMessageGroupMember.findFirst).toHaveBeenCalledWith({
        where: { groupId: 'group-1', userId: 'user-1' },
        select: { id: true },
      });
      expect(db.message.findUnique).not.toHaveBeenCalled();
      expect(db.message.create).not.toHaveBeenCalled();
    });

    it('has no channel checks', async () => {
      await service.post(toDm());

      expect(moderation.isUserTimedOut).not.toHaveBeenCalled();
      expect(permissions.userHasChannelActions).not.toHaveBeenCalled();
      expect(steps).not.toContain('slowmode');
    });
  });

  describe('a thread reply', () => {
    it('takes no encrypted message', async () => {
      db.message.findUnique.mockImplementation(({ where }: any) =>
        Promise.resolve(
          where.id
            ? parent({ channelId: null, directMessageGroupId: 'group-1' })
            : null,
        ),
      );
      const bytes = new Uint8Array(451);
      bytes[57] = 0x40;
      bytes[59] = 0x80;

      await expect(
        service.post(
          toThread({ content: { kind: 'sealed', bytes, attachments: [] } }),
        ),
      ).rejects.toThrow('Encrypted chats have no thread replies');
      expect(db.message.create).not.toHaveBeenCalled();
    });

    it.each([
      ['gone', null, NotFoundException],
      ['removed', parent({ deletedAt: new Date() }), NotFoundException],
      ['a reply itself', parent({ parentMessageId: 'x' }), BadRequestException],
    ])('refuses a parent that is %s', async (_name, found, error) => {
      db.message.findUnique.mockResolvedValue(found);

      await expect(service.post(toThread())).rejects.toThrow(error);
      expect(db.message.create).not.toHaveBeenCalled();
    });

    it('subscribes the parent author on the first reply, and counts it', async () => {
      withParent();
      db.$queryRaw.mockResolvedValue([{ id: 'row' }]);

      await service.post(toThread());

      expect(db.message.update).toHaveBeenCalledWith(
        expect.objectContaining({
          where: { id: 'parent-1' },
          data: expect.objectContaining({ replyCount: { increment: 1 } }),
        }),
      );
      expect(db.threadSubscriber.createMany).toHaveBeenCalledWith({
        data: [{ userId: 'parent-author', parentMessageId: 'parent-1' }],
        skipDuplicates: true,
      });
      expect(db.threadSubscriber.upsert).toHaveBeenCalled();
    });

    it.each(['a-replier', 'z-replier'])(
      'locks both User rows in id order (%s)',
      async (replier) => {
        withParent();
        db.$queryRaw.mockResolvedValue([{ id: 'row' }]);

        await service.post(toThread({ by: { userId: replier } }));

        const users = db.$queryRaw.mock.calls
          .filter(([sql]) => sql.join('').includes('"User"'))
          .map((call) => call[1]);
        expect(users).toEqual(['parent-author', replier].sort());
      },
    );

    it('refuses when the parent was removed by the time it is locked', async () => {
      withParent();
      db.$queryRaw.mockImplementation((sql: TemplateStringsArray) =>
        Promise.resolve(
          sql.join('').includes('"Message"')
            ? [{ deletedAt: new Date() }]
            : [{ id: 'row' }],
        ),
      );

      await expect(service.post(toThread())).rejects.toThrow(
        'Parent message not found',
      );
      expect(db.message.create).not.toHaveBeenCalled();
    });

    it('announces the reply and the new count, and marks nothing read', async () => {
      withParent();

      await service.post(toThread());

      expect(websocket.sendToRoom.mock.calls.map((c) => c.slice(0, 2))).toEqual(
        [
          ['channel-1', ServerEvents.NEW_THREAD_REPLY],
          ['channel-1', ServerEvents.THREAD_REPLY_COUNT_UPDATED],
        ],
      );
      expect(dispatch.queueSideEffects).toHaveBeenCalledTimes(1);
      expect(dispatch.queueSideEffects).toHaveBeenCalledWith(
        expect.objectContaining({ id: 'msg-1' }),
        { room: 'channel-1', notifications: true, linkPreviews: true },
      );
      expect(readReceipts.markAsRead).not.toHaveBeenCalled();
    });

    it('uses the group room for a DM thread', async () => {
      withParent({ channelId: null, directMessageGroupId: 'group-1' });

      await service.post(toThread());

      expect(websocket.sendToRoom).toHaveBeenCalledWith(
        'dm:group-1',
        ServerEvents.NEW_THREAD_REPLY,
        expect.any(Object),
      );
    });

    it('skips the room for an orphaned parent, but still notifies', async () => {
      withParent({ channelId: null });

      await service.post(toThread());

      expect(websocket.sendToRoom).not.toHaveBeenCalled();
      expect(dispatch.queueSideEffects).toHaveBeenCalledWith(
        expect.anything(),
        { room: '', notifications: true, linkPreviews: false },
      );
    });
  });

  describe('a retry with a nonce', () => {
    const earlier = row({ id: 'msg-old', channelId: 'channel-1' });
    const retry = toChannel({ clientNonce: NONCE });

    it('returns the earlier message, before the checks, without sending', async () => {
      db.message.findUnique.mockResolvedValue(earlier);

      await expect(service.post(retry)).resolves.toMatchObject({
        id: 'msg-old',
      });
      expect(steps).toEqual([]);
      expect(dispatch.dispatch).not.toHaveBeenCalled();
      expect(readReceipts.markAsRead).not.toHaveBeenCalled();
    });

    /** The winner appears between the first lookup and the second. */
    const lateWinner = () =>
      db.message.findUnique
        .mockResolvedValueOnce(null)
        .mockResolvedValue(earlier);
    const logged = () =>
      jest.spyOn(Logger.prototype, 'error').mockImplementation(() => {});

    it('a concurrent send winning by the nonce returns the winner, unannounced', async () => {
      const log = logged();
      lateWinner();
      db.message.create.mockRejectedValue(
        prismaError('P2002', ['authorId', 'clientNonce']),
      );

      await expect(service.post(retry)).resolves.toMatchObject({
        id: 'msg-old',
      });
      expect(dispatch.dispatch).not.toHaveBeenCalled();
      expect(log).not.toHaveBeenCalled();
    });

    it('a concurrent send winning by slow mode returns the winner, unannounced', async () => {
      const log = logged();
      lateWinner();
      db.channel.findUnique.mockResolvedValue({ slowmodeSeconds: 60 });
      db.message.findFirst.mockResolvedValue({ sentAt: new Date() });

      await expect(service.post(retry)).resolves.toMatchObject({
        id: 'msg-old',
      });
      expect(db.message.create).not.toHaveBeenCalled();
      expect(dispatch.dispatch).not.toHaveBeenCalled();
      expect(log).not.toHaveBeenCalled();
    });

    it('logs any other failure it answers with a stored message, without its text', async () => {
      const log = logged();
      lateWinner();
      db.message.create.mockRejectedValue(new Error('lost after hello'));

      await expect(service.post(retry)).resolves.toMatchObject({
        id: 'msg-old',
      });
      expect(log.mock.calls).toEqual([
        [
          'Send of message msg-old failed (Error) but it is stored; not announced',
        ],
      ]);
    });

    it('other failures still fail, and announce nothing', async () => {
      db.message.findUnique.mockResolvedValue(null);
      const error = prismaError('P2002', ['messageId', 'fileId']);
      db.message.create.mockRejectedValue(error);

      await expect(service.post(retry)).rejects.toBe(error);
      expect(dispatch.dispatch).not.toHaveBeenCalled();
    });

    it('keeps the first failure when the second lookup fails too', async () => {
      db.message.findUnique
        .mockResolvedValueOnce(null)
        .mockRejectedValue(new Error('database down'));
      const error = new Error('insert failed');
      db.message.create.mockRejectedValue(error);

      await expect(service.post(retry)).rejects.toBe(error);
    });
  });

  describe('a row deleted meanwhile', () => {
    const exists = () => {
      db.user.findMany.mockResolvedValue([{ id: 'mentioned' }]);
      db.channel.findUnique.mockResolvedValue({ id: 'channel-1' });
    };
    const mention = toChannel({
      content: content({
        spans: [{ type: 'USER_MENTION', text: '@x', userId: 'mentioned' }],
      }),
    });

    it('404s for a missing channel', async () => {
      db.$queryRaw.mockResolvedValue([]);
      await expect(service.post(toChannel())).rejects.toThrow(
        'Channel not found',
      );
      expect(db.message.create).not.toHaveBeenCalled();
    });

    it('404s for a webhook deleted during its own post', async () => {
      db.message.create.mockRejectedValue(prismaError('P2003'));
      db.webhook.findUnique.mockResolvedValue(null);

      await expect(service.post(toWebhook())).rejects.toThrow(
        'Webhook not found',
      );
    });

    it('prepares a mention again and writes it as text', async () => {
      exists();
      db.user.findMany
        .mockResolvedValueOnce([{ id: 'mentioned' }])
        .mockResolvedValue([]);
      db.message.create.mockRejectedValueOnce(prismaError('P2003'));

      await service.post(mention);

      expect(db.message.create).toHaveBeenCalledTimes(2);
      expect(
        db.message.create.mock.calls[1][0].data.spans.create[0],
      ).toMatchObject({ type: 'PLAINTEXT', userId: null });
    });

    it('gives up after the second attempt', async () => {
      exists();
      const error = prismaError('P2003');
      db.message.create.mockRejectedValue(error);

      await expect(service.post(mention)).rejects.toBe(error);
      expect(db.message.create).toHaveBeenCalledTimes(2);
    });
  });

  describe('after the commit', () => {
    it.each([
      ['channel', toChannel(), 'channel-1', ServerEvents.NEW_MESSAGE, true],
      ['DM', toDm(), 'dm:group-1', ServerEvents.NEW_DM, true],
    ])(
      'broadcasts a %s message and queues its jobs',
      async (_name, post, room, event, notifications) => {
        await service.post(post);

        expect(dispatch.dispatch).toHaveBeenCalledWith(
          expect.objectContaining({ id: 'msg-1' }),
          { room, event, notifications, linkPreviews: true },
        );
      },
    );

    it('no notifications for a webhook, no previews when asked for none', async () => {
      await service.post(toWebhook());
      await service.post(toChannel({ linkPreviews: false }));
      await flush();

      expect(dispatch.dispatch.mock.calls.map((c) => c[1])).toEqual([
        expect.objectContaining({ notifications: false, linkPreviews: true }),
        expect.objectContaining({ notifications: true, linkPreviews: false }),
      ]);
      expect(readReceipts.markAsRead).toHaveBeenCalledTimes(1);
    });

    it.each([
      ['a channel', toChannel(), { channelId: 'channel-1' }],
      ['a DM', toDm(), { directMessageGroupId: 'group-1' }],
    ])('marks %s message read for the sender', async (_name, post, where) => {
      await service.post(post);
      await flush();

      expect(readReceipts.markAsRead).toHaveBeenCalledWith('user-1', {
        lastReadMessageId: 'msg-1',
        ...where,
      });
      expect(websocket.sendToRoom).toHaveBeenCalledWith(
        'user:user-1',
        ServerEvents.READ_RECEIPT_UPDATED,
        expect.objectContaining({ lastReadMessageId: 'msg-1' }),
      );
    });

    it('a failed read receipt does not fail the send', async () => {
      readReceipts.markAsRead.mockRejectedValue(new Error('nope'));

      await expect(service.post(toChannel())).resolves.toMatchObject({
        id: 'msg-1',
      });
      await flush();
    });

    it('a failed announcement does not fail the send', async () => {
      dispatch.dispatch.mockRejectedValue(new Error('nope'));

      await expect(service.post(toChannel())).resolves.toMatchObject({
        id: 'msg-1',
      });
    });

    it.each([
      ['cannot be read', () => Promise.reject(new Error('down')), 1],
      ['is gone', () => Promise.resolve(null), 0],
    ])(
      'a reply whose parent %s still succeeds',
      async (_name, lookup, events) => {
        db.message.findUnique.mockImplementation(({ select }: any) =>
          select?.replyCount ? lookup() : Promise.resolve(parent()),
        );

        await expect(service.post(toThread())).resolves.toMatchObject({
          id: 'msg-1',
        });
        expect(websocket.sendToRoom).toHaveBeenCalledTimes(events);
        expect(dispatch.queueSideEffects).toHaveBeenCalled();
      },
    );
  });
});
