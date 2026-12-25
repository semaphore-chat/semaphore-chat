import { encodePageToken } from '@/common/utils/page-token.utils';
import { TestBed } from '@suites/unit';
import { NotFoundException, BadRequestException } from '@nestjs/common';
import { ThreadsService } from './threads.service';
import { DatabaseService } from '@/database/database.service';
import { createMockDatabase, MessageFactory } from '@/test-utils';

describe('ThreadsService', () => {
  let service: ThreadsService;
  let mockDatabase: ReturnType<typeof createMockDatabase>;

  beforeEach(async () => {
    mockDatabase = createMockDatabase();

    const { unit } = await TestBed.solitary(ThreadsService)
      .mock(DatabaseService)
      .final(mockDatabase)
      .compile();

    service = unit;
  });

  afterEach(() => {
    jest.clearAllMocks();
  });

  it('should be defined', () => {
    expect(service).toBeDefined();
  });

  describe('getParentMessage', () => {
    it('should return parent message when found', async () => {
      const parent = MessageFactory.build({ parentMessageId: null });
      mockDatabase.message.findUnique.mockResolvedValue(parent);

      const result = await service.getParentMessage(parent.id);

      expect(result).toEqual(parent);
      expect(mockDatabase.message.findUnique).toHaveBeenCalledWith({
        where: { id: parent.id },
      });
    });

    it('should throw NotFoundException when parent not found', async () => {
      mockDatabase.message.findUnique.mockResolvedValue(null);

      await expect(service.getParentMessage('nonexistent')).rejects.toThrow(
        NotFoundException,
      );
    });

    it('should throw BadRequestException for nested threads', async () => {
      const reply = MessageFactory.build({ parentMessageId: 'some-parent-id' });
      mockDatabase.message.findUnique.mockResolvedValue(reply);

      await expect(service.getParentMessage(reply.id)).rejects.toThrow(
        BadRequestException,
      );
    });
  });

  describe('getThreadReplies', () => {
    const parentMessageId = 'parent-msg-123';

    it('should return paginated replies', async () => {
      const replies = MessageFactory.buildMany(3, { parentMessageId });
      mockDatabase.message.findUnique.mockResolvedValue({
        id: parentMessageId,
      });
      mockDatabase.message.findMany.mockResolvedValue(replies);

      const result = await service.getThreadReplies(parentMessageId, 50);

      expect(result.replies).toEqual(replies);
      expect(result.continuationToken).toBeUndefined();
    });

    it('should return continuation token when results equal limit', async () => {
      const replies = MessageFactory.buildMany(2, { parentMessageId });
      mockDatabase.message.findUnique.mockResolvedValue({
        id: parentMessageId,
      });
      mockDatabase.message.findMany.mockResolvedValue(replies);

      const result = await service.getThreadReplies(parentMessageId, 2);

      expect(result.continuationToken).toBe(encodePageToken(replies[1]));
    });

    it('should use cursor when continuation token provided', async () => {
      const sentAt = new Date('2026-01-01T00:00:00Z');
      const token = encodePageToken({ sentAt, id: 'cursor-id-123' });
      mockDatabase.message.findUnique.mockResolvedValue({
        id: parentMessageId,
      });
      mockDatabase.message.findMany.mockResolvedValue([]);

      await service.getThreadReplies(parentMessageId, 50, token);

      expect(mockDatabase.message.findMany).toHaveBeenCalledWith(
        expect.objectContaining({
          where: {
            parentMessageId,
            sentAt: { gte: sentAt },
            OR: [
              { sentAt: { gt: sentAt } },
              { sentAt, id: { gt: 'cursor-id-123' } },
            ],
          },
        }),
      );
    });

    it('should throw NotFoundException when parent not found', async () => {
      mockDatabase.message.findUnique.mockResolvedValue(null);

      await expect(service.getThreadReplies('nonexistent')).rejects.toThrow(
        NotFoundException,
      );
    });
  });

  describe('getThreadRepliesWithMetadata', () => {
    const parentMessageId = 'parent-msg-123';

    it('should enrich replies with file metadata', async () => {
      const fileId = 'file-123';
      const reply = {
        ...MessageFactory.build({ parentMessageId }),
        spans: [],
        reactions: [],
        attachments: [
          {
            id: 'att-1',
            messageId: 'msg-1',
            fileId,
            position: 0,
            file: {
              id: fileId,
              filename: 'test.png',
              mimeType: 'image/png',
              fileType: 'IMAGE',
              size: 1024,
              thumbnailPath: '/thumbnails/test.png',
            },
          },
        ],
      };

      mockDatabase.message.findUnique.mockResolvedValue({
        id: parentMessageId,
      });
      mockDatabase.message.findMany.mockResolvedValue([reply]);

      const result =
        await service.getThreadRepliesWithMetadata(parentMessageId);

      expect(result.replies).toHaveLength(1);
      expect(result.replies[0].attachments).toEqual([
        expect.objectContaining({
          id: fileId,
          filename: 'test.png',
          hasThumbnail: true,
        }),
      ]);
    });

    it('should convert thumbnailPath to hasThumbnail boolean', async () => {
      const fileId = 'file-123';
      const reply = {
        ...MessageFactory.build({ parentMessageId }),
        spans: [],
        reactions: [],
        attachments: [
          {
            id: 'att-1',
            messageId: 'msg-1',
            fileId,
            position: 0,
            file: {
              id: fileId,
              filename: 'test.png',
              mimeType: 'image/png',
              fileType: 'IMAGE',
              size: 1024,
              thumbnailPath: null,
            },
          },
        ],
      };

      mockDatabase.message.findUnique.mockResolvedValue({
        id: parentMessageId,
      });
      mockDatabase.message.findMany.mockResolvedValue([reply]);

      const result =
        await service.getThreadRepliesWithMetadata(parentMessageId);

      expect(result.replies[0].attachments[0].hasThumbnail).toBe(false);
    });

    it('should return empty attachments when no attachments', async () => {
      const reply = {
        ...MessageFactory.build({ parentMessageId }),
        spans: [],
        reactions: [],
        attachments: [],
      };

      mockDatabase.message.findUnique.mockResolvedValue({
        id: parentMessageId,
      });
      mockDatabase.message.findMany.mockResolvedValue([reply]);

      const result =
        await service.getThreadRepliesWithMetadata(parentMessageId);

      expect(result.replies[0].attachments).toEqual([]);
    });
  });

  describe('subscribeToThread', () => {
    const parentMessageId = 'parent-msg-123';
    const userId = 'user-123';

    it('should upsert thread subscription', async () => {
      const parent = MessageFactory.build({
        id: parentMessageId,
        parentMessageId: null,
      });
      mockDatabase.message.findUnique.mockResolvedValue(parent);
      mockDatabase.threadSubscriber.upsert.mockResolvedValue({});

      await service.subscribeToThread(parentMessageId, userId);

      expect(mockDatabase.threadSubscriber.upsert).toHaveBeenCalledWith({
        where: {
          userId_parentMessageId: { userId, parentMessageId },
        },
        create: { userId, parentMessageId },
        update: {},
      });
    });

    it('should verify parent message exists', async () => {
      mockDatabase.message.findUnique.mockResolvedValue(null);

      await expect(
        service.subscribeToThread(parentMessageId, userId),
      ).rejects.toThrow(NotFoundException);
    });
  });

  describe('unsubscribeFromThread', () => {
    it('should delete thread subscription', async () => {
      const parentMessageId = 'parent-msg-123';
      const userId = 'user-123';
      mockDatabase.threadSubscriber.deleteMany.mockResolvedValue({ count: 1 });

      await service.unsubscribeFromThread(parentMessageId, userId);

      expect(mockDatabase.threadSubscriber.deleteMany).toHaveBeenCalledWith({
        where: { userId, parentMessageId },
      });
    });
  });

  describe('isSubscribed', () => {
    it('should return true when subscribed', async () => {
      mockDatabase.threadSubscriber.findUnique.mockResolvedValue({
        userId: 'user-1',
        parentMessageId: 'msg-1',
      });

      const result = await service.isSubscribed('msg-1', 'user-1');

      expect(result).toBe(true);
    });

    it('should return false when not subscribed', async () => {
      mockDatabase.threadSubscriber.findUnique.mockResolvedValue(null);

      const result = await service.isSubscribed('msg-1', 'user-1');

      expect(result).toBe(false);
    });
  });

  describe('getThreadMetadata', () => {
    const parentMessageId = 'parent-msg-123';
    const lastReplyAt = new Date();

    it('should return metadata with subscription status', async () => {
      mockDatabase.message.findUnique.mockResolvedValue({
        id: parentMessageId,
        replyCount: 5,
        lastReplyAt,
      });
      mockDatabase.threadSubscriber.findUnique.mockResolvedValue({
        userId: 'user-1',
      });

      const result = await service.getThreadMetadata(parentMessageId, 'user-1');

      expect(result).toEqual({
        parentMessageId,
        replyCount: 5,
        lastReplyAt,
        isSubscribed: true,
      });
    });

    it('should return isSubscribed false when no userId provided', async () => {
      mockDatabase.message.findUnique.mockResolvedValue({
        id: parentMessageId,
        replyCount: 0,
        lastReplyAt: null,
      });

      const result = await service.getThreadMetadata(parentMessageId);

      expect(result.isSubscribed).toBe(false);
    });

    it('should throw NotFoundException when message not found', async () => {
      mockDatabase.message.findUnique.mockResolvedValue(null);

      await expect(service.getThreadMetadata('nonexistent')).rejects.toThrow(
        NotFoundException,
      );
    });
  });
});
