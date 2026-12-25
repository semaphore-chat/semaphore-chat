import { SpanType } from '@prisma/client';
import { createMockDatabase } from '@/test-utils';
import { addToThread, insertMessage } from './message-insert';

describe('message insert', () => {
  let db: ReturnType<typeof createMockDatabase>;
  const tx = () => db as unknown as Parameters<typeof insertMessage>[0];

  beforeEach(() => {
    db = createMockDatabase();
  });

  describe('insertMessage', () => {
    const row = {
      id: 'message-1',
      channelId: 'channel-1',
      authorId: 'author',
      sentAt: new Date('2026-01-01T00:00:00.000Z'),
    };

    beforeEach(() => {
      db.message.create.mockResolvedValue({
        ...row,
        spans: [],
        reactions: [],
        attachments: [],
      });
    });

    const written = () =>
      db.message.create.mock.calls[0][0] as { data: Record<string, unknown> };

    it('writes spans and files at their positions', async () => {
      const message = await insertMessage(tx(), {
        ...row,
        spans: [
          { type: SpanType.PLAINTEXT, text: 'a' },
          { type: SpanType.PLAINTEXT, text: 'b' },
        ],
        attachments: ['file-2', 'file-1'],
      });

      expect(message).toMatchObject({
        id: 'message-1',
        sentAt: '2026-01-01T00:00:00.000Z',
      });
      expect(written().data).toEqual({
        ...row,
        spans: {
          create: [
            { position: 0, type: SpanType.PLAINTEXT, text: 'a' },
            { position: 1, type: SpanType.PLAINTEXT, text: 'b' },
          ],
        },
        attachments: {
          create: [
            { fileId: 'file-2', position: 0 },
            { fileId: 'file-1', position: 1 },
          ],
        },
      });
    });

    it('writes no attachment rows without files', async () => {
      await insertMessage(tx(), { ...row, spans: [], attachments: [] });

      expect(written().data).not.toHaveProperty('attachments');
    });
  });

  describe('addToThread', () => {
    const reply = {
      parentMessageId: 'parent',
      authorId: 'replier',
      parentAuthorId: 'starter',
    };

    it('counts the reply and subscribes both on the first one', async () => {
      db.message.update.mockResolvedValue({ replyCount: 1 });

      await addToThread(tx(), reply);

      expect(db.message.update).toHaveBeenCalledWith({
        where: { id: 'parent' },
        data: {
          replyCount: { increment: 1 },
          lastReplyAt: expect.any(Date) as Date,
        },
        select: { replyCount: true },
      });
      expect(db.threadSubscriber.createMany).toHaveBeenCalledWith({
        data: [{ userId: 'starter', parentMessageId: 'parent' }],
        skipDuplicates: true,
      });
      expect(db.threadSubscriber.upsert).toHaveBeenCalled();
    });

    it.each([
      { name: 'a later reply', replyCount: 2, parentAuthorId: 'starter' },
      { name: 'no parent author', replyCount: 1, parentAuthorId: null },
    ])(
      'subscribes only the replier for $name',
      async ({ replyCount, parentAuthorId }) => {
        db.message.update.mockResolvedValue({ replyCount });

        await addToThread(tx(), { ...reply, parentAuthorId });

        expect(db.threadSubscriber.createMany).not.toHaveBeenCalled();
        expect(db.threadSubscriber.upsert).toHaveBeenCalled();
      },
    );
  });
});
