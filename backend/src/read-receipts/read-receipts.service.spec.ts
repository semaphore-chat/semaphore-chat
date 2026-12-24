import { NotificationsService } from '@/notifications/notifications.service';
import { WebsocketService } from '@/websocket/websocket.service';
import { ServerEvents } from '@semaphore-chat/shared';
import { TestBed } from '@suites/unit';
import { ReadReceiptsService } from './read-receipts.service';
import { DatabaseService } from '@/database/database.service';
import type { Mocked } from '@suites/doubles.jest';
import { ChannelAccessService } from '@/roles/channel-access.service';
import {
  BadRequestException,
  ForbiddenException,
  NotFoundException,
} from '@nestjs/common';
import {
  createMockDatabase,
  ReadReceiptFactory,
  MessageFactory,
  ChannelFactory,
  DirectMessageGroupFactory,
  MembershipFactory,
} from '@/test-utils';
import { MarkAsReadDto } from './dto/mark-as-read.dto';
import { Prisma } from '@prisma/client';

const countsAsUnread = (userId: string) => ({
  parentMessageId: null,
  deletedAt: null,
  OR: [{ authorId: null }, { authorId: { not: userId } }],
});

describe('ReadReceiptsService', () => {
  let service: ReadReceiptsService;
  let mockDatabase: ReturnType<typeof createMockDatabase>;
  let notifications: Mocked<NotificationsService>;
  let websocket: Mocked<WebsocketService>;
  let channelAccessService: Mocked<ChannelAccessService>;

  beforeEach(async () => {
    mockDatabase = createMockDatabase();

    const { unit, unitRef } = await TestBed.solitary(ReadReceiptsService)
      .mock(DatabaseService)
      .final(mockDatabase)
      .compile();

    service = unit;
    notifications = unitRef.get(NotificationsService);
    websocket = unitRef.get(WebsocketService);
    channelAccessService = unitRef.get(ChannelAccessService);
    // The fixtures below list each membership's visible channels under
    // `community.channels`; ChannelAccessService returns those ids.
    channelAccessService.visibleChannelIds.mockImplementation(async () => {
      const results = mockDatabase.membership.findMany.mock.results;
      const memberships = ((await results[results.length - 1]?.value) ??
        []) as { community?: { channels?: { id: string }[] } }[];
      return memberships.flatMap(
        (m) => m.community?.channels?.map((c) => c.id) ?? [],
      );
    });
    // Default: the caller can see the channel / is in the DM group
    channelAccessService.canViewChannel.mockResolvedValue(true);
    // Channel -> community lookup; tests with channel entries override this
    mockDatabase.channel.findMany.mockResolvedValue([]);
    mockDatabase.directMessageGroupMember.findFirst.mockResolvedValue({
      id: 'dm-member-1',
    });
  });

  afterEach(() => {
    jest.clearAllMocks();
  });

  describe('markCommunityReadAndAnnounce', () => {
    const lastReadAt = new Date('2024-06-01T00:00:00Z');

    beforeEach(() => {
      channelAccessService.visibleChannelIds.mockResolvedValue([
        'ch-1',
        'ch-2',
      ]);
    });

    it('moves only the channels the user can see and announces each moved one', async () => {
      const moved = [
        { channelId: 'ch-1', lastReadMessageId: 'msg-1', lastReadAt },
      ];
      mockDatabase.$queryRaw.mockResolvedValue(moved);

      await expect(
        service.markCommunityReadAndAnnounce('user-1', 'community-1'),
      ).resolves.toEqual(moved);

      expect(channelAccessService.visibleChannelIds).toHaveBeenCalledWith(
        'user-1',
        'community-1',
      );
      expect(mockDatabase.$queryRaw).toHaveBeenCalledTimes(1);
      // ch-2 didn't move (empty or already read): its notifications still are
      expect(
        notifications.markChannelsNotificationsAsRead,
      ).toHaveBeenCalledWith('user-1', ['ch-1', 'ch-2']);
      expect(websocket.sendToRoom.mock.calls).toEqual([
        [
          'user:user-1',
          ServerEvents.READ_RECEIPT_UPDATED,
          {
            channelId: 'ch-1',
            directMessageGroupId: null,
            lastReadMessageId: 'msg-1',
            lastReadAt: lastReadAt.toISOString(),
          },
        ],
      ]);
    });

    it('announces the moved positions even if reading notifications fails', async () => {
      mockDatabase.$queryRaw.mockResolvedValue([
        { channelId: 'ch-1', lastReadMessageId: 'msg-1', lastReadAt },
      ]);
      notifications.markChannelsNotificationsAsRead.mockRejectedValue(
        new Error('db down'),
      );

      await expect(
        service.markCommunityReadAndAnnounce('user-1', 'community-1'),
      ).rejects.toThrow('db down');

      expect(websocket.sendToRoom).toHaveBeenCalledTimes(1);
    });

    describe('newest message deleted under the upsert', () => {
      const rawError = (originalCode: string) =>
        new Prisma.PrismaClientKnownRequestError('Raw query failed', {
          code: 'P2010',
          clientVersion: 'test',
          meta: { driverAdapterError: { cause: { originalCode } } },
        });
      const mark = () =>
        service.markCommunityReadAndAnnounce('user-1', 'community-1');

      beforeEach(() => mockDatabase.$queryRaw.mockReset());

      it('runs it again', async () => {
        mockDatabase.$queryRaw
          .mockRejectedValueOnce(rawError('23503'))
          .mockResolvedValueOnce([]);

        await expect(mark()).resolves.toEqual([]);

        expect(mockDatabase.$queryRaw).toHaveBeenCalledTimes(2);
      });

      it('gives up after three tries', async () => {
        mockDatabase.$queryRaw.mockRejectedValue(rawError('23503'));

        await expect(mark()).rejects.toThrow('Raw query failed');

        expect(mockDatabase.$queryRaw).toHaveBeenCalledTimes(3);
      });

      it('does not retry another error', async () => {
        mockDatabase.$queryRaw.mockRejectedValue(rawError('40P01'));

        await expect(mark()).rejects.toThrow('Raw query failed');

        expect(mockDatabase.$queryRaw).toHaveBeenCalledTimes(1);
      });
    });

    it('does nothing when the user can see no channel', async () => {
      channelAccessService.visibleChannelIds.mockResolvedValue([]);

      await expect(
        service.markCommunityReadAndAnnounce('user-1', 'community-1'),
      ).resolves.toEqual([]);

      expect(mockDatabase.$queryRaw).not.toHaveBeenCalled();
      expect(
        notifications.markChannelsNotificationsAsRead,
      ).not.toHaveBeenCalled();
      expect(websocket.sendToRoom).not.toHaveBeenCalled();
    });
  });

  describe('markReadAndAnnounce', () => {
    const user = {
      id: 'user-1',
      username: 'alice',
      displayName: 'Alice',
      avatarUrl: 'avatar-1',
    };
    const lastReadAt = new Date('2024-06-01T00:00:00Z');
    const receipt = (ids: Record<string, string | null>) => ({
      channelId: null,
      directMessageGroupId: null,
      lastReadMessageId: 'msg-1',
      lastReadAt,
      ...ids,
    });
    const dto = { lastReadMessageId: 'msg-1' } as any;

    it('in a channel: marks mentions read, tells only the user', async () => {
      jest
        .spyOn(service, 'markAsRead')
        .mockResolvedValue(receipt({ channelId: 'ch-1' }) as any);

      await service.markReadAndAnnounce(user, dto);

      expect(notifications.markContextNotificationsAsRead).toHaveBeenCalledWith(
        'user-1',
        expect.objectContaining({
          channelId: 'ch-1',
          directMessageGroupId: null,
        }),
      );
      expect(websocket.sendToRoom).toHaveBeenCalledTimes(1);
      expect(websocket.sendToRoom).toHaveBeenCalledWith(
        'user:user-1',
        ServerEvents.READ_RECEIPT_UPDATED,
        {
          channelId: 'ch-1',
          directMessageGroupId: null,
          lastReadMessageId: 'msg-1',
          lastReadAt: lastReadAt.toISOString(),
        },
      );
    });

    it('in a DM: also tells the group who read it', async () => {
      jest
        .spyOn(service, 'markAsRead')
        .mockResolvedValue(receipt({ directMessageGroupId: 'dm-1' }) as any);

      await service.markReadAndAnnounce(user, dto);

      expect(websocket.sendToRoom).toHaveBeenCalledWith(
        'dm:dm-1',
        ServerEvents.READ_RECEIPT_UPDATED,
        expect.objectContaining({
          userId: 'user-1',
          username: 'alice',
          displayName: 'Alice',
          avatarUrl: 'avatar-1',
        }),
      );
    });

    it('a refused receipt announces nothing', async () => {
      jest.spyOn(service, 'markAsRead').mockRejectedValue(new Error('no'));

      await expect(
        service.markReadAndAnnounce(user as any, dto),
      ).rejects.toThrow('no');
      expect(websocket.sendToRoom).not.toHaveBeenCalled();
    });
  });

  describe('markAsRead', () => {
    const userId = 'user-123';
    const channelId = 'channel-123';
    const dmGroupId = 'dm-group-123';
    const messageId = 'message-123';

    it('should create a read receipt for a channel', async () => {
      const message = MessageFactory.build({ id: messageId, channelId });
      const readReceipt = ReadReceiptFactory.buildForChannel({
        userId,
        channelId,
        lastReadMessageId: messageId,
      });

      const dto: MarkAsReadDto = {
        lastReadMessageId: messageId,
        channelId,
      };

      mockDatabase.message.findUnique.mockResolvedValue(message);
      mockDatabase.readReceipt.findFirst.mockResolvedValue(null);
      mockDatabase.readReceipt.create.mockResolvedValue(readReceipt);

      const result = await service.markAsRead(userId, dto);

      expect(result).toEqual(readReceipt);
      expect(mockDatabase.message.findUnique).toHaveBeenCalledWith({
        where: { id: messageId },
      });
      expect(mockDatabase.readReceipt.create).toHaveBeenCalledWith({
        data: {
          userId,
          channelId,
          lastReadMessageId: messageId,
          lastReadAt: expect.any(Date),
        },
      });
    });

    it('should create a read receipt for a DM group', async () => {
      const message = MessageFactory.buildDirectMessage({
        id: messageId,
        directMessageGroupId: dmGroupId,
      });
      const readReceipt = ReadReceiptFactory.buildForDirectMessageGroup({
        userId,
        directMessageGroupId: dmGroupId,
        lastReadMessageId: messageId,
      });

      const dto: MarkAsReadDto = {
        lastReadMessageId: messageId,
        directMessageGroupId: dmGroupId,
      };

      mockDatabase.message.findUnique.mockResolvedValue(message);
      mockDatabase.readReceipt.findFirst.mockResolvedValue(null);
      mockDatabase.readReceipt.create.mockResolvedValue(readReceipt);

      const result = await service.markAsRead(userId, dto);

      expect(result).toEqual(readReceipt);
      expect(mockDatabase.readReceipt.create).toHaveBeenCalledWith({
        data: {
          userId,
          directMessageGroupId: dmGroupId,
          lastReadMessageId: messageId,
          lastReadAt: expect.any(Date),
        },
      });
    });

    it('should update existing read receipt for a channel', async () => {
      const newMessageId = 'message-456';
      const message = MessageFactory.build({
        id: newMessageId,
        channelId,
        sentAt: new Date('2024-01-02'),
      });
      const existingReceipt = ReadReceiptFactory.buildForChannel({
        userId,
        channelId,
        lastReadMessageId: messageId,
      });
      const currentWatermarkMessage = MessageFactory.build({
        id: messageId,
        channelId,
        sentAt: new Date('2024-01-01'),
      });
      const updatedReceipt = ReadReceiptFactory.buildForChannel({
        userId,
        channelId,
        lastReadMessageId: newMessageId,
      });

      const dto: MarkAsReadDto = {
        lastReadMessageId: newMessageId,
        channelId,
      };

      mockDatabase.message.findUnique
        .mockResolvedValueOnce(message) // Validate incoming message
        .mockResolvedValueOnce(currentWatermarkMessage); // Fetch current watermark
      mockDatabase.readReceipt.findFirst.mockResolvedValue(existingReceipt);
      mockDatabase.readReceipt.update.mockResolvedValue(updatedReceipt);

      const result = await service.markAsRead(userId, dto);

      expect(result).toEqual(updatedReceipt);
      expect(mockDatabase.readReceipt.update).toHaveBeenCalledWith({
        where: {
          id: existingReceipt.id,
          lastReadMessageId: existingReceipt.lastReadMessageId,
        },
        data: {
          lastReadMessageId: newMessageId,
          lastReadAt: expect.any(Date),
        },
      });
    });

    it('should throw BadRequestException when neither channelId nor directMessageGroupId is provided', async () => {
      const dto: MarkAsReadDto = {
        lastReadMessageId: messageId,
      };

      await expect(service.markAsRead(userId, dto)).rejects.toThrow(
        BadRequestException,
      );
      await expect(service.markAsRead(userId, dto)).rejects.toThrow(
        'Must provide exactly one of channelId or directMessageGroupId',
      );
    });

    it('should throw BadRequestException when both channelId and directMessageGroupId are provided', async () => {
      const dto: MarkAsReadDto = {
        lastReadMessageId: messageId,
        channelId,
        directMessageGroupId: dmGroupId,
      };

      await expect(service.markAsRead(userId, dto)).rejects.toThrow(
        BadRequestException,
      );
    });

    it('should throw BadRequestException when message does not exist', async () => {
      const dto: MarkAsReadDto = {
        lastReadMessageId: messageId,
        channelId,
      };

      mockDatabase.message.findUnique.mockResolvedValue(null);

      await expect(service.markAsRead(userId, dto)).rejects.toThrow(
        BadRequestException,
      );
      await expect(service.markAsRead(userId, dto)).rejects.toThrow(
        'Message not found',
      );
    });

    it('should throw BadRequestException when message does not belong to the specified channel', async () => {
      const wrongChannelId = 'wrong-channel-123';
      const message = MessageFactory.build({
        id: messageId,
        channelId: wrongChannelId,
      });

      const dto: MarkAsReadDto = {
        lastReadMessageId: messageId,
        channelId,
      };

      mockDatabase.message.findUnique.mockResolvedValue(message);

      await expect(service.markAsRead(userId, dto)).rejects.toThrow(
        BadRequestException,
      );
      await expect(service.markAsRead(userId, dto)).rejects.toThrow(
        'Message does not belong to the specified channel or DM group',
      );
    });

    it('should not regress watermark when new message is older than current watermark', async () => {
      const olderMessageId = 'message-older';
      const currentMessageId = 'message-current';
      const olderMessage = MessageFactory.build({
        id: olderMessageId,
        channelId,
        sentAt: new Date('2024-01-01'),
      });
      const currentWatermarkMessage = MessageFactory.build({
        id: currentMessageId,
        channelId,
        sentAt: new Date('2024-01-02'),
      });
      const existingReceipt = ReadReceiptFactory.buildForChannel({
        userId,
        channelId,
        lastReadMessageId: currentMessageId,
      });

      const dto: MarkAsReadDto = {
        lastReadMessageId: olderMessageId,
        channelId,
      };

      mockDatabase.message.findUnique
        .mockResolvedValueOnce(olderMessage) // Validate incoming message
        .mockResolvedValueOnce(currentWatermarkMessage); // Fetch current watermark message
      mockDatabase.readReceipt.findFirst.mockResolvedValue(existingReceipt);

      const result = await service.markAsRead(userId, dto);

      expect(result).toEqual(existingReceipt);
      expect(mockDatabase.readReceipt.update).not.toHaveBeenCalled();
      expect(mockDatabase.readReceipt.create).not.toHaveBeenCalled();
    });

    it('should advance watermark when new message is newer than current watermark', async () => {
      const newerMessageId = 'message-newer';
      const currentMessageId = 'message-current';
      const newerMessage = MessageFactory.build({
        id: newerMessageId,
        channelId,
        sentAt: new Date('2024-01-03'),
      });
      const currentWatermarkMessage = MessageFactory.build({
        id: currentMessageId,
        channelId,
        sentAt: new Date('2024-01-02'),
      });
      const existingReceipt = ReadReceiptFactory.buildForChannel({
        userId,
        channelId,
        lastReadMessageId: currentMessageId,
      });
      const updatedReceipt = ReadReceiptFactory.buildForChannel({
        userId,
        channelId,
        lastReadMessageId: newerMessageId,
      });

      const dto: MarkAsReadDto = {
        lastReadMessageId: newerMessageId,
        channelId,
      };

      mockDatabase.message.findUnique
        .mockResolvedValueOnce(newerMessage) // Validate incoming message
        .mockResolvedValueOnce(currentWatermarkMessage); // Fetch current watermark message
      mockDatabase.readReceipt.findFirst.mockResolvedValue(existingReceipt);
      mockDatabase.readReceipt.update.mockResolvedValue(updatedReceipt);

      const result = await service.markAsRead(userId, dto);

      expect(result).toEqual(updatedReceipt);
      expect(mockDatabase.readReceipt.update).toHaveBeenCalledWith({
        where: {
          id: existingReceipt.id,
          lastReadMessageId: existingReceipt.lastReadMessageId,
        },
        data: {
          lastReadMessageId: newerMessageId,
          lastReadAt: expect.any(Date),
        },
      });
    });

    it('should advance watermark when current watermark message was deleted', async () => {
      const newMessageId = 'message-new';
      const deletedMessageId = 'message-deleted';
      const newMessage = MessageFactory.build({
        id: newMessageId,
        channelId,
        sentAt: new Date('2024-01-01'),
      });
      const existingReceipt = ReadReceiptFactory.buildForChannel({
        userId,
        channelId,
        lastReadMessageId: deletedMessageId,
      });
      const updatedReceipt = ReadReceiptFactory.buildForChannel({
        userId,
        channelId,
        lastReadMessageId: newMessageId,
      });

      const dto: MarkAsReadDto = {
        lastReadMessageId: newMessageId,
        channelId,
      };

      mockDatabase.message.findUnique
        .mockResolvedValueOnce(newMessage) // Validate incoming message
        .mockResolvedValueOnce(null); // Current watermark message was deleted
      mockDatabase.readReceipt.findFirst.mockResolvedValue(existingReceipt);
      mockDatabase.readReceipt.update.mockResolvedValue(updatedReceipt);

      const result = await service.markAsRead(userId, dto);

      expect(result).toEqual(updatedReceipt);
      expect(mockDatabase.readReceipt.update).toHaveBeenCalledWith({
        where: {
          id: existingReceipt.id,
          lastReadMessageId: existingReceipt.lastReadMessageId,
        },
        data: {
          lastReadMessageId: newMessageId,
          lastReadAt: expect.any(Date),
        },
      });
    });

    it('should throw BadRequestException when message does not belong to the specified DM group', async () => {
      const wrongDmGroupId = 'wrong-dm-group-123';
      const message = MessageFactory.buildDirectMessage({
        id: messageId,
        directMessageGroupId: wrongDmGroupId,
      });

      const dto: MarkAsReadDto = {
        lastReadMessageId: messageId,
        directMessageGroupId: dmGroupId,
      };

      mockDatabase.message.findUnique.mockResolvedValue(message);

      await expect(service.markAsRead(userId, dto)).rejects.toThrow(
        BadRequestException,
      );
    });

    it('keeps a newer mark that landed between the read and the update', async () => {
      const message = MessageFactory.build({
        id: 'message-mine',
        channelId,
        sentAt: new Date('2024-01-02'),
      });
      const receipt = ReadReceiptFactory.build({
        userId,
        channelId,
        lastReadMessageId: 'message-old',
      });
      const movedReceipt = { ...receipt, lastReadMessageId: 'message-newest' };
      mockDatabase.message.findUnique
        .mockResolvedValueOnce(message)
        .mockResolvedValueOnce({ sentAt: new Date('2024-01-01') } as any)
        .mockResolvedValueOnce({ sentAt: new Date('2024-01-03') } as any);
      mockDatabase.readReceipt.findFirst.mockResolvedValue(receipt);
      mockDatabase.readReceipt.findUnique.mockResolvedValue(movedReceipt);
      mockDatabase.readReceipt.update.mockRejectedValueOnce(
        new Prisma.PrismaClientKnownRequestError('gone', {
          code: 'P2025',
          clientVersion: 'test',
        }),
      );

      const result = await service.markAsRead(userId, {
        lastReadMessageId: message.id,
        channelId,
      });

      expect(result).toEqual(movedReceipt);
      expect(mockDatabase.readReceipt.update).toHaveBeenCalledTimes(1);
    });

    describe('the receipt moved under the update', () => {
      const message = MessageFactory.build({
        id: 'message-mine',
        channelId: 'channel-123',
        sentAt: new Date('2024-01-03'),
      });
      const receipt = ReadReceiptFactory.build({
        userId: 'user-123',
        channelId: 'channel-123',
        lastReadMessageId: 'message-old',
      });
      const gone = () =>
        new Prisma.PrismaClientKnownRequestError('gone', {
          code: 'P2025',
          clientVersion: 'test',
        });
      const mark = () =>
        service.markAsRead(userId, {
          lastReadMessageId: message.id,
          channelId,
        });

      beforeEach(() => {
        mockDatabase.message.findUnique.mockReset();
        mockDatabase.message.findUnique
          .mockResolvedValueOnce(message)
          .mockResolvedValueOnce({ sentAt: new Date('2024-01-01') } as any)
          .mockResolvedValueOnce({ sentAt: new Date('2024-01-02') } as any);
        mockDatabase.readReceipt.findFirst.mockResolvedValue(receipt);
        mockDatabase.readReceipt.update.mockReset();
        mockDatabase.readReceipt.update.mockRejectedValueOnce(gone());
      });

      it('retries from a position that is still older', async () => {
        const moved = { ...receipt, lastReadMessageId: 'message-between' };
        const updated = { ...receipt, lastReadMessageId: message.id };
        mockDatabase.readReceipt.findUnique.mockResolvedValue(moved);
        mockDatabase.readReceipt.update.mockResolvedValueOnce(updated);

        await expect(mark()).resolves.toEqual(updated);

        expect(mockDatabase.readReceipt.update).toHaveBeenCalledTimes(2);
        expect(mockDatabase.readReceipt.update).toHaveBeenLastCalledWith({
          where: { id: receipt.id, lastReadMessageId: 'message-between' },
          data: {
            lastReadMessageId: message.id,
            lastReadAt: expect.any(Date),
          },
        });
      });

      it('throws when the receipt was deleted meanwhile', async () => {
        mockDatabase.readReceipt.findUnique.mockResolvedValue(null);

        await expect(mark()).rejects.toThrow('gone');

        expect(mockDatabase.readReceipt.update).toHaveBeenCalledTimes(1);
      });
    });

    describe('create race (P2002)', () => {
      const uniqueViolation = () =>
        new Prisma.PrismaClientKnownRequestError('Unique constraint failed', {
          code: 'P2002',
          clientVersion: 'test',
        });

      it('re-reads the concurrently created channel receipt and advances it when the incoming message is newer', async () => {
        const newMessageId = 'message-raced-new';
        const existingMessageId = 'message-raced-existing';
        const message = MessageFactory.build({
          id: newMessageId,
          channelId,
          sentAt: new Date('2024-01-03'),
        });
        const racedReceipt = ReadReceiptFactory.buildForChannel({
          userId,
          channelId,
          lastReadMessageId: existingMessageId,
        });
        const currentWatermarkMessage = MessageFactory.build({
          id: existingMessageId,
          channelId,
          sentAt: new Date('2024-01-02'),
        });
        const updatedReceipt = ReadReceiptFactory.buildForChannel({
          userId,
          channelId,
          lastReadMessageId: newMessageId,
        });

        const dto: MarkAsReadDto = {
          lastReadMessageId: newMessageId,
          channelId,
        };

        mockDatabase.message.findUnique
          .mockResolvedValueOnce(message) // Validate incoming message
          .mockResolvedValueOnce(currentWatermarkMessage); // Fetch current watermark
        mockDatabase.readReceipt.findFirst
          .mockResolvedValueOnce(null) // Nothing before the create
          .mockResolvedValueOnce(racedReceipt); // The winner's receipt
        mockDatabase.readReceipt.create.mockRejectedValue(uniqueViolation());
        mockDatabase.readReceipt.update.mockResolvedValue(updatedReceipt);

        const result = await service.markAsRead(userId, dto);

        expect(result).toEqual(updatedReceipt);
        expect(mockDatabase.readReceipt.findFirst).toHaveBeenLastCalledWith({
          where: { userId, channelId },
        });
        expect(mockDatabase.readReceipt.update).toHaveBeenCalledWith({
          where: {
            id: racedReceipt.id,
            lastReadMessageId: racedReceipt.lastReadMessageId,
          },
          data: {
            lastReadMessageId: newMessageId,
            lastReadAt: expect.any(Date),
          },
        });
      });

      it('keeps the concurrently created DM receipt when the incoming message is older', async () => {
        const olderMessageId = 'message-raced-older';
        const existingMessageId = 'message-raced-existing';
        const message = MessageFactory.buildDirectMessage({
          id: olderMessageId,
          directMessageGroupId: dmGroupId,
          sentAt: new Date('2024-01-01'),
        });
        const racedReceipt = ReadReceiptFactory.buildForDirectMessageGroup({
          userId,
          directMessageGroupId: dmGroupId,
          lastReadMessageId: existingMessageId,
        });
        const currentWatermarkMessage = MessageFactory.buildDirectMessage({
          id: existingMessageId,
          directMessageGroupId: dmGroupId,
          sentAt: new Date('2024-01-02'),
        });

        const dto: MarkAsReadDto = {
          lastReadMessageId: olderMessageId,
          directMessageGroupId: dmGroupId,
        };

        mockDatabase.message.findUnique
          .mockResolvedValueOnce(message) // Validate incoming message
          .mockResolvedValueOnce(currentWatermarkMessage); // Fetch current watermark
        mockDatabase.readReceipt.findFirst
          .mockResolvedValueOnce(null) // Nothing before the create
          .mockResolvedValueOnce(racedReceipt); // The winner's receipt
        mockDatabase.readReceipt.create.mockRejectedValue(uniqueViolation());

        const result = await service.markAsRead(userId, dto);

        expect(result).toEqual(racedReceipt);
        expect(mockDatabase.readReceipt.findFirst).toHaveBeenLastCalledWith({
          where: { userId, directMessageGroupId: dmGroupId },
        });
        expect(mockDatabase.readReceipt.update).not.toHaveBeenCalled();
      });

      it('still throws a non-P2002 create error', async () => {
        const message = MessageFactory.build({ id: messageId, channelId });

        const dto: MarkAsReadDto = {
          lastReadMessageId: messageId,
          channelId,
        };

        mockDatabase.message.findUnique.mockResolvedValue(message);
        mockDatabase.readReceipt.findFirst.mockResolvedValue(null);
        mockDatabase.readReceipt.create.mockRejectedValue(new Error('db down'));

        await expect(service.markAsRead(userId, dto)).rejects.toThrow(
          'db down',
        );
        expect(mockDatabase.readReceipt.update).not.toHaveBeenCalled();
      });
    });
  });

  describe('getUnreadCount', () => {
    const userId = 'user-123';
    const channelId = 'channel-123';
    const dmGroupId = 'dm-group-123';

    it('should return unread count for a channel with existing read receipt', async () => {
      const lastReadMessageId = 'message-100';
      const lastReadMessage = MessageFactory.build({
        id: lastReadMessageId,
        channelId,
        sentAt: new Date('2024-01-01'),
      });
      const readReceipt = ReadReceiptFactory.buildForChannel({
        userId,
        channelId,
        lastReadMessageId,
      });

      mockDatabase.readReceipt.findFirst.mockResolvedValue(readReceipt);
      mockDatabase.message.findUnique.mockResolvedValue(lastReadMessage);
      mockDatabase.message.count.mockResolvedValue(5);
      mockDatabase.notification.count.mockResolvedValue(2);

      const result = await service.getUnreadCount(userId, channelId);

      expect(result).toEqual({
        channelId,
        directMessageGroupId: undefined,
        unreadCount: 5,
        mentionCount: 2,
        lastReadMessageId,
        lastReadAt: readReceipt.lastReadAt,
      });
      expect(mockDatabase.message.count).toHaveBeenCalledWith({
        where: {
          channelId,
          sentAt: { gt: lastReadMessage.sentAt },
          ...countsAsUnread('user-123'),
        },
      });
      expect(mockDatabase.notification.count).toHaveBeenCalledWith({
        where: {
          userId,
          read: false,
          dismissed: false,
          channelId,
          type: { in: ['USER_MENTION', 'SPECIAL_MENTION'] },
        },
      });
    });

    it('should return unread count for a DM group with existing read receipt', async () => {
      const lastReadMessageId = 'message-200';
      const lastReadMessage = MessageFactory.buildDirectMessage({
        id: lastReadMessageId,
        directMessageGroupId: dmGroupId,
        sentAt: new Date('2024-01-01'),
      });
      const readReceipt = ReadReceiptFactory.buildForDirectMessageGroup({
        userId,
        directMessageGroupId: dmGroupId,
        lastReadMessageId,
      });

      mockDatabase.readReceipt.findFirst.mockResolvedValue(readReceipt);
      mockDatabase.message.findUnique.mockResolvedValue(lastReadMessage);
      mockDatabase.message.count.mockResolvedValue(3);
      mockDatabase.notification.count.mockResolvedValue(1);

      const result = await service.getUnreadCount(userId, undefined, dmGroupId);

      expect(result).toEqual({
        channelId: undefined,
        directMessageGroupId: dmGroupId,
        unreadCount: 3,
        mentionCount: 1,
        lastReadMessageId,
        lastReadAt: readReceipt.lastReadAt,
      });
      expect(mockDatabase.notification.count).toHaveBeenCalledWith({
        where: {
          userId,
          read: false,
          dismissed: false,
          directMessageGroupId: dmGroupId,
          type: { in: ['USER_MENTION', 'SPECIAL_MENTION', 'DIRECT_MESSAGE'] },
        },
      });
    });

    it('should return total message count when no read receipt exists', async () => {
      mockDatabase.readReceipt.findFirst.mockResolvedValue(null);
      mockDatabase.message.count.mockResolvedValue(10);
      mockDatabase.notification.count.mockResolvedValue(0);

      const result = await service.getUnreadCount(userId, channelId);

      expect(result).toEqual({
        channelId,
        directMessageGroupId: undefined,
        unreadCount: 10,
        mentionCount: 0,
      });
      expect(mockDatabase.message.count).toHaveBeenCalledWith({
        where: { channelId, ...countsAsUnread('user-123') },
      });
    });

    it('should return total message count when last read message was deleted', async () => {
      const lastReadMessageId = 'deleted-message';
      const readReceipt = ReadReceiptFactory.buildForChannel({
        userId,
        channelId,
        lastReadMessageId,
      });

      mockDatabase.readReceipt.findFirst.mockResolvedValue(readReceipt);
      mockDatabase.message.findUnique.mockResolvedValue(null);
      mockDatabase.message.count.mockResolvedValue(15);
      mockDatabase.notification.count.mockResolvedValue(3);

      const result = await service.getUnreadCount(userId, channelId);

      expect(result).toEqual({
        channelId,
        directMessageGroupId: undefined,
        unreadCount: 15,
        mentionCount: 3,
      });
    });

    it('should throw BadRequestException when neither channelId nor directMessageGroupId is provided', async () => {
      await expect(service.getUnreadCount(userId)).rejects.toThrow(
        BadRequestException,
      );
    });

    it('should throw BadRequestException when both channelId and directMessageGroupId are provided', async () => {
      await expect(
        service.getUnreadCount(userId, channelId, dmGroupId),
      ).rejects.toThrow(BadRequestException);
    });

    it('should exclude thread replies from unread counts', async () => {
      const lastReadMessageId = 'message-100';
      const lastReadMessage = MessageFactory.build({
        id: lastReadMessageId,
        channelId,
        sentAt: new Date('2024-01-01'),
      });
      const readReceipt = ReadReceiptFactory.buildForChannel({
        userId,
        channelId,
        lastReadMessageId,
      });

      mockDatabase.readReceipt.findFirst.mockResolvedValue(readReceipt);
      mockDatabase.message.findUnique.mockResolvedValue(lastReadMessage);
      mockDatabase.message.count.mockResolvedValue(3);
      mockDatabase.notification.count.mockResolvedValue(0);

      await service.getUnreadCount(userId, channelId);

      expect(mockDatabase.message.count).toHaveBeenCalledWith({
        where: expect.objectContaining({
          parentMessageId: null,
        }),
      });
    });
  });

  describe('getUnreadCounts', () => {
    const userId = 'user-123';

    it('should return unread counts for all channels and DM groups', async () => {
      const communityId = 'community-123';
      const channelId1 = 'channel-1';
      const channelId2 = 'channel-2';
      const dmGroupId1 = 'dm-group-1';

      const channel1 = ChannelFactory.build({ id: channelId1 });
      const channel2 = ChannelFactory.build({ id: channelId2 });
      const membership = {
        ...MembershipFactory.build({
          userId,
          communityId,
        }),
        community: {
          id: communityId,
          channels: [channel1, channel2],
        },
      } as any;
      const dmGroup = DirectMessageGroupFactory.build({ id: dmGroupId1 });

      const readReceipt1 = ReadReceiptFactory.buildForChannel({
        userId,
        channelId: channelId1,
        lastReadMessageId: 'msg-1',
      });
      const lastReadMessage1 = MessageFactory.build({
        id: 'msg-1',
        channelId: channelId1,
        sentAt: new Date('2024-01-01'),
      });

      mockDatabase.readReceipt.findMany.mockResolvedValue([readReceipt1]);
      mockDatabase.membership.findMany.mockResolvedValue([membership]);
      mockDatabase.channel.findMany.mockResolvedValue([
        { id: channelId1, communityId },
        { id: channelId2, communityId },
      ]);
      mockDatabase.directMessageGroupMember.findMany.mockResolvedValue([
        { userId, groupId: dmGroupId1, group: dmGroup } as any,
      ]);
      // notification.groupBy for mention counts
      mockDatabase.notification.groupBy
        .mockResolvedValueOnce([
          { channelId: channelId1, _count: { channelId: 1 } },
        ])
        .mockResolvedValueOnce([
          {
            directMessageGroupId: dmGroupId1,
            _count: { directMessageGroupId: 2 },
          },
        ]);
      mockDatabase.message.findMany.mockResolvedValue([lastReadMessage1]);
      mockDatabase.message.groupBy
        .mockResolvedValueOnce([
          { channelId: channelId2, _count: { channelId: 5 } },
        ])
        .mockResolvedValueOnce([
          {
            directMessageGroupId: dmGroupId1,
            _count: { directMessageGroupId: 3 },
          },
        ]);
      mockDatabase.message.count.mockResolvedValue(2);

      const result = await service.getUnreadCounts(userId);

      expect(channelAccessService.visibleChannelIds).toHaveBeenCalledWith(
        userId,
        [communityId],
      );
      expect(result).toHaveLength(3);
      expect(result).toContainEqual({
        channelId: channelId1,
        communityId,
        unreadCount: 2,
        mentionCount: 1,
        lastReadMessageId: 'msg-1',
        lastReadAt: readReceipt1.lastReadAt,
      });
      expect(result).toContainEqual({
        channelId: channelId2,
        communityId,
        unreadCount: 5,
        mentionCount: 0,
      });
      expect(result).toContainEqual({
        directMessageGroupId: dmGroupId1,
        communityId: null,
        unreadCount: 3,
        mentionCount: 2,
      });
      expect(mockDatabase.message.groupBy).toHaveBeenCalledTimes(2);
    });

    it('tags each channel entry with its type, so badges can count TEXT channels only', async () => {
      const communityId = 'community-123';
      const membership = {
        ...MembershipFactory.build({ userId, communityId }),
      } as any;
      mockDatabase.readReceipt.findMany.mockResolvedValue([]);
      mockDatabase.membership.findMany.mockResolvedValue([membership]);
      channelAccessService.visibleChannelIds.mockResolvedValue([
        'ch-text',
        'ch-voice',
      ]);
      mockDatabase.channel.findMany.mockResolvedValue([
        { id: 'ch-text', communityId, type: 'TEXT' },
        { id: 'ch-voice', communityId, type: 'VOICE' },
      ]);
      mockDatabase.directMessageGroupMember.findMany.mockResolvedValue([]);
      mockDatabase.notification.groupBy.mockResolvedValueOnce([]);
      mockDatabase.message.findMany.mockResolvedValue([]);
      mockDatabase.message.groupBy.mockResolvedValueOnce([
        { channelId: 'ch-text', _count: { channelId: 2 } },
        { channelId: 'ch-voice', _count: { channelId: 1 } },
      ]);

      const result = await service.getUnreadCounts(userId);

      expect(mockDatabase.channel.findMany).toHaveBeenCalledWith(
        expect.objectContaining({
          select: { id: true, communityId: true, type: true },
        }),
      );
      expect(result).toContainEqual({
        channelId: 'ch-text',
        communityId,
        channelType: 'TEXT',
        unreadCount: 2,
        mentionCount: 0,
      });
      expect(result).toContainEqual({
        channelId: 'ch-voice',
        communityId,
        channelType: 'VOICE',
        unreadCount: 1,
        mentionCount: 0,
      });
    });

    it('should handle channels without read receipts', async () => {
      const communityId = 'community-123';
      const channelId = 'channel-no-receipt';
      const channel = ChannelFactory.build({ id: channelId });
      const membership = {
        ...MembershipFactory.build({
          userId,
          communityId,
        }),
        community: {
          id: communityId,
          channels: [channel],
        },
      } as any;

      mockDatabase.readReceipt.findMany.mockResolvedValue([]);
      mockDatabase.membership.findMany.mockResolvedValue([membership]);
      mockDatabase.channel.findMany.mockResolvedValue([
        { id: channelId, communityId },
      ]);
      mockDatabase.directMessageGroupMember.findMany.mockResolvedValue([]);
      mockDatabase.notification.groupBy.mockResolvedValueOnce([
        { channelId, _count: { channelId: 1 } },
      ]);
      mockDatabase.message.findMany.mockResolvedValue([]);
      mockDatabase.message.groupBy
        .mockResolvedValueOnce([{ channelId, _count: { channelId: 10 } }])
        .mockResolvedValueOnce([]);

      const result = await service.getUnreadCounts(userId);

      expect(result).toContainEqual({
        channelId,
        communityId,
        unreadCount: 10,
        mentionCount: 1,
      });
    });

    it('should handle DM groups without read receipts', async () => {
      const dmGroupId = 'dm-group-no-receipt';
      const dmGroup = DirectMessageGroupFactory.build({ id: dmGroupId });

      mockDatabase.readReceipt.findMany.mockResolvedValue([]);
      mockDatabase.membership.findMany.mockResolvedValue([]);
      mockDatabase.directMessageGroupMember.findMany.mockResolvedValue([
        { userId, groupId: dmGroupId, group: dmGroup } as any,
      ]);
      mockDatabase.notification.groupBy.mockResolvedValueOnce([
        {
          directMessageGroupId: dmGroupId,
          _count: { directMessageGroupId: 4 },
        },
      ]);
      mockDatabase.message.findMany.mockResolvedValue([]);
      // Since there are no channels, the first groupBy won't be called
      // Only the DM groupBy will be called
      mockDatabase.message.groupBy.mockResolvedValueOnce([
        {
          directMessageGroupId: dmGroupId,
          _count: { directMessageGroupId: 7 },
        },
      ]);

      const result = await service.getUnreadCounts(userId);

      expect(result).toContainEqual({
        directMessageGroupId: dmGroupId,
        communityId: null,
        unreadCount: 7,
        mentionCount: 4,
      });
    });

    it('should handle deleted last read messages', async () => {
      const communityId = 'community-123';
      const channelId = 'channel-deleted-msg';
      const channel = ChannelFactory.build({ id: channelId });
      const membership = {
        ...MembershipFactory.build({
          userId,
          communityId,
        }),
        community: {
          id: communityId,
          channels: [channel],
        },
      } as any;
      const readReceipt = ReadReceiptFactory.buildForChannel({
        userId,
        channelId,
        lastReadMessageId: 'deleted-msg',
      });

      mockDatabase.readReceipt.findMany.mockResolvedValue([readReceipt]);
      mockDatabase.membership.findMany.mockResolvedValue([membership]);
      mockDatabase.channel.findMany.mockResolvedValue([
        { id: channelId, communityId },
      ]);
      mockDatabase.directMessageGroupMember.findMany.mockResolvedValue([]);
      mockDatabase.notification.groupBy.mockResolvedValueOnce([
        { channelId, _count: { channelId: 2 } },
      ]);
      mockDatabase.message.findMany.mockResolvedValue([]); // No last read message found
      // The channel HAS a read receipt, so channelsWithoutReceipt is empty.
      // The Promise.all groupBy calls skip (empty arrays → Promise.resolve([])).
      // The first actual groupBy call is for channelReceiptsWithoutTimestamp (deleted message).
      mockDatabase.message.groupBy.mockResolvedValue([
        { channelId, _count: { channelId: 20 } },
      ]);

      const result = await service.getUnreadCounts(userId);

      expect(result).toContainEqual({
        channelId,
        communityId,
        unreadCount: 20,
        mentionCount: 2,
      });
    });

    it('should batch queries efficiently (no N+1 problem)', async () => {
      const communityId = 'community-123';
      const channelIds = ['ch-1', 'ch-2', 'ch-3'];
      const channels = channelIds.map((id) => ChannelFactory.build({ id }));
      const membership = {
        ...MembershipFactory.build({
          userId,
          communityId,
        }),
        community: {
          id: communityId,
          channels,
        },
      } as any;

      mockDatabase.readReceipt.findMany.mockResolvedValue([]);
      mockDatabase.membership.findMany.mockResolvedValue([membership]);
      mockDatabase.channel.findMany.mockResolvedValue(
        channelIds.map((id) => ({ id, communityId })),
      );
      mockDatabase.directMessageGroupMember.findMany.mockResolvedValue([]);
      mockDatabase.notification.groupBy.mockResolvedValueOnce([]);
      mockDatabase.message.findMany.mockResolvedValue([]);
      mockDatabase.message.groupBy
        .mockResolvedValueOnce(
          channelIds.map((id) => ({
            channelId: id,
            _count: { channelId: 5 },
          })),
        )
        .mockResolvedValueOnce([]);

      await service.getUnreadCounts(userId);

      // Should use groupBy for batch counting instead of individual counts
      expect(mockDatabase.message.groupBy).toHaveBeenCalledWith({
        by: ['channelId'],
        where: { channelId: { in: channelIds }, ...countsAsUnread('user-123') },
        _count: { channelId: true },
      });
      // Should NOT call count for each channel individually
      expect(mockDatabase.message.count).not.toHaveBeenCalled();
    });

    it('marks DM entries without a community, even when they have a read receipt', async () => {
      const dmGroupId = 'dm-with-receipt';
      const dmGroup = DirectMessageGroupFactory.build({ id: dmGroupId });
      const readReceipt = ReadReceiptFactory.buildForDirectMessageGroup({
        userId,
        directMessageGroupId: dmGroupId,
        lastReadMessageId: 'dm-msg-1',
      });

      mockDatabase.readReceipt.findMany.mockResolvedValue([readReceipt]);
      mockDatabase.membership.findMany.mockResolvedValue([]);
      mockDatabase.directMessageGroupMember.findMany.mockResolvedValue([
        { userId, groupId: dmGroupId, group: dmGroup },
      ]);
      mockDatabase.notification.groupBy.mockResolvedValue([]);
      mockDatabase.message.findMany.mockResolvedValue([
        MessageFactory.build({
          id: 'dm-msg-1',
          channelId: null,
          sentAt: new Date('2024-01-01'),
        }),
      ]);
      mockDatabase.message.count.mockResolvedValue(4);

      const result = await service.getUnreadCounts(userId);

      expect(result).toContainEqual({
        directMessageGroupId: dmGroupId,
        communityId: null,
        unreadCount: 4,
        mentionCount: 0,
        lastReadMessageId: 'dm-msg-1',
        lastReadAt: readReceipt.lastReadAt,
      });
      expect(mockDatabase.channel.findMany).not.toHaveBeenCalled();
    });

    it('looks up channel communities in one query, so database calls do not grow with the channel count', async () => {
      const communityId = 'community-123';

      const totalDbCalls = () =>
        Object.values(mockDatabase).reduce<number>((total, model) => {
          if (!model || typeof model !== 'object') return total;
          return (
            total +
            Object.values(model as Record<string, unknown>)
              .filter((fn) => jest.isMockFunction(fn))
              .reduce<number>((n, fn) => n + fn.mock.calls.length, 0)
          );
        }, 0);

      const callsFor = async (channelIds: string[]) => {
        jest.clearAllMocks();
        mockDatabase.readReceipt.findMany.mockResolvedValue([]);
        mockDatabase.membership.findMany.mockResolvedValue([
          {
            ...MembershipFactory.build({ userId, communityId }),
            community: {
              id: communityId,
              channels: channelIds.map((id) => ChannelFactory.build({ id })),
            },
          },
        ]);
        mockDatabase.channel.findMany.mockResolvedValue(
          channelIds.map((id) => ({ id, communityId })),
        );
        mockDatabase.directMessageGroupMember.findMany.mockResolvedValue([]);
        mockDatabase.notification.groupBy.mockResolvedValue([]);
        mockDatabase.message.findMany.mockResolvedValue([]);
        mockDatabase.message.groupBy.mockResolvedValue(
          channelIds.map((id) => ({ channelId: id, _count: { channelId: 1 } })),
        );

        await service.getUnreadCounts(userId);
        return totalDbCalls();
      };

      const oneChannel = await callsFor(['ch-1']);
      const threeChannels = await callsFor(['ch-1', 'ch-2', 'ch-3']);

      expect(threeChannels).toBe(oneChannel);
      expect(mockDatabase.channel.findMany).toHaveBeenCalledTimes(1);
      expect(mockDatabase.channel.findMany).toHaveBeenCalledWith({
        where: { id: { in: ['ch-1', 'ch-2', 'ch-3'] } },
        select: { id: true, communityId: true, type: true },
      });
    });
  });

  describe('getLastReadMessageId', () => {
    const userId = 'user-123';
    const channelId = 'channel-123';
    const dmGroupId = 'dm-group-123';

    it('should return last read message ID for a channel', async () => {
      const lastReadMessageId = 'message-123';
      const readReceipt = ReadReceiptFactory.buildForChannel({
        userId,
        channelId,
        lastReadMessageId,
      });

      mockDatabase.readReceipt.findFirst.mockResolvedValue(readReceipt);

      const result = await service.getLastReadMessageId(userId, channelId);

      expect(result).toBe(lastReadMessageId);
      expect(mockDatabase.readReceipt.findFirst).toHaveBeenCalledWith({
        where: { userId, channelId },
      });
    });

    it('should return last read message ID for a DM group', async () => {
      const lastReadMessageId = 'message-456';
      const readReceipt = ReadReceiptFactory.buildForDirectMessageGroup({
        userId,
        directMessageGroupId: dmGroupId,
        lastReadMessageId,
      });

      mockDatabase.readReceipt.findFirst.mockResolvedValue(readReceipt);

      const result = await service.getLastReadMessageId(
        userId,
        undefined,
        dmGroupId,
      );

      expect(result).toBe(lastReadMessageId);
    });

    it('should return null when no read receipt exists', async () => {
      mockDatabase.readReceipt.findFirst.mockResolvedValue(null);

      const result = await service.getLastReadMessageId(userId, channelId);

      expect(result).toBeNull();
    });

    it('should throw BadRequestException when neither channelId nor directMessageGroupId is provided', async () => {
      await expect(service.getLastReadMessageId(userId)).rejects.toThrow(
        BadRequestException,
      );
    });

    it('should throw BadRequestException when both channelId and directMessageGroupId are provided', async () => {
      await expect(
        service.getLastReadMessageId(userId, channelId, dmGroupId),
      ).rejects.toThrow(BadRequestException);
    });
  });

  describe('getDmPeerReads', () => {
    const userId = 'user-123';
    const dmGroupId = 'dm-group-123';

    it('should return peer watermarks excluding the requesting user', async () => {
      const peerReads = [
        { userId: 'peer-1', lastReadAt: new Date('2024-01-15') },
        { userId: 'peer-2', lastReadAt: new Date('2024-01-16') },
      ];

      mockDatabase.directMessageGroupMember.findFirst.mockResolvedValue({
        groupId: dmGroupId,
        userId,
      });
      mockDatabase.readReceipt.findMany.mockResolvedValue(peerReads);

      const result = await service.getDmPeerReads(userId, dmGroupId);

      expect(result).toEqual(peerReads);
      expect(
        mockDatabase.directMessageGroupMember.findFirst,
      ).toHaveBeenCalledWith({
        where: { groupId: dmGroupId, userId },
      });
      expect(mockDatabase.readReceipt.findMany).toHaveBeenCalledWith({
        where: { directMessageGroupId: dmGroupId, userId: { not: userId } },
        select: { userId: true, lastReadAt: true },
      });
    });

    it('should return empty array when no peers have read receipts', async () => {
      mockDatabase.directMessageGroupMember.findFirst.mockResolvedValue({
        groupId: dmGroupId,
        userId,
      });
      mockDatabase.readReceipt.findMany.mockResolvedValue([]);

      const result = await service.getDmPeerReads(userId, dmGroupId);

      expect(result).toEqual([]);
    });

    it('should return multiple peer watermarks for group DMs', async () => {
      const peerReads = [
        { userId: 'peer-1', lastReadAt: new Date('2024-01-15') },
        { userId: 'peer-2', lastReadAt: new Date('2024-01-16') },
        { userId: 'peer-3', lastReadAt: new Date('2024-01-17') },
      ];

      mockDatabase.directMessageGroupMember.findFirst.mockResolvedValue({
        groupId: dmGroupId,
        userId,
      });
      mockDatabase.readReceipt.findMany.mockResolvedValue(peerReads);

      const result = await service.getDmPeerReads(userId, dmGroupId);

      expect(result).toHaveLength(3);
    });

    it('should throw ForbiddenException when user is not a member', async () => {
      mockDatabase.directMessageGroupMember.findFirst.mockResolvedValue(null);

      await expect(service.getDmPeerReads(userId, dmGroupId)).rejects.toThrow(
        ForbiddenException,
      );
      await expect(service.getDmPeerReads(userId, dmGroupId)).rejects.toThrow(
        'You are not a member of this DM group',
      );
    });
  });

  describe('getMessageReaders', () => {
    const channelId = 'channel-123';
    const messageId = 'message-789';
    const sentAt = new Date('2024-01-15');

    const message = {
      sentAt,
      channelId,
      directMessageGroupId: null,
    };

    const readReceipts = [
      {
        userId: 'user-123',
        channelId,
        lastReadMessageId: messageId,
        lastReadAt: sentAt,
        user: {
          id: 'user-123',
          username: 'self',
          displayName: 'Self',
          avatarUrl: null,
        },
      },
      {
        userId: 'user-456',
        channelId,
        lastReadMessageId: messageId,
        lastReadAt: sentAt,
        user: {
          id: 'user-456',
          username: 'other',
          displayName: 'Other',
          avatarUrl: null,
        },
      },
    ];

    it('should return readers who have read the message', async () => {
      mockDatabase.message.findUnique.mockResolvedValue(message);
      mockDatabase.readReceipt.findMany.mockResolvedValue(readReceipts);

      const result = await service.getMessageReaders(
        messageId,
        channelId,
        undefined,
        'someone-else',
      );

      expect(result).toHaveLength(2);
      expect(result).toEqual([
        {
          userId: 'user-123',
          username: 'self',
          displayName: 'Self',
          avatarUrl: null,
          readAt: sentAt,
        },
        {
          userId: 'user-456',
          username: 'other',
          displayName: 'Other',
          avatarUrl: null,
          readAt: sentAt,
        },
      ]);
      expect(mockDatabase.message.findUnique).toHaveBeenCalledWith({
        where: { id: messageId },
        select: { sentAt: true, channelId: true, directMessageGroupId: true },
      });
      expect(mockDatabase.readReceipt.findMany).toHaveBeenCalledWith({
        where: {
          channelId,
          lastReadAt: { gte: sentAt },
        },
        include: {
          user: {
            select: {
              id: true,
              username: true,
              displayName: true,
              avatarUrl: true,
            },
          },
        },
      });
    });

    it('should exclude the requesting user from readers', async () => {
      mockDatabase.message.findUnique.mockResolvedValue(message);
      mockDatabase.readReceipt.findMany.mockResolvedValue(readReceipts);

      const result = await service.getMessageReaders(
        messageId,
        channelId,
        undefined,
        'user-123',
      );

      expect(result).toHaveLength(1);
      expect(result[0].userId).toBe('user-456');
      expect(result).toEqual([
        {
          userId: 'user-456',
          username: 'other',
          displayName: 'Other',
          avatarUrl: null,
          readAt: sentAt,
        },
      ]);
    });

    it('should return all readers when excludeUserId is not provided', async () => {
      mockDatabase.message.findUnique.mockResolvedValue(message);
      mockDatabase.readReceipt.findMany.mockResolvedValue(readReceipts);

      const result = await service.getMessageReaders(
        messageId,
        channelId,
        undefined,
        'someone-else',
      );

      expect(result).toHaveLength(2);
      expect(result.map((r) => r.userId)).toEqual(['user-123', 'user-456']);
    });
  });

  describe('access control (hidden channels, DM membership)', () => {
    const userId = 'user-1';

    describe('a channel the user cannot see answers 404, like a missing one', () => {
      beforeEach(() => {
        channelAccessService.canViewChannel.mockResolvedValue(false);
      });

      it('markAsRead', async () => {
        await expect(
          service.markAsRead(userId, {
            lastReadMessageId: 'msg-1',
            channelId: 'hidden-1',
          } as any),
        ).rejects.toBeInstanceOf(NotFoundException);
        expect(mockDatabase.readReceipt.upsert).not.toHaveBeenCalled();
        expect(channelAccessService.canViewChannel).toHaveBeenCalledWith(
          userId,
          'hidden-1',
        );
      });

      it('getUnreadCount', async () => {
        await expect(
          service.getUnreadCount(userId, 'hidden-1'),
        ).rejects.toBeInstanceOf(NotFoundException);
      });

      it('getLastReadMessageId', async () => {
        await expect(
          service.getLastReadMessageId(userId, 'hidden-1'),
        ).rejects.toBeInstanceOf(NotFoundException);
        expect(mockDatabase.readReceipt.findFirst).not.toHaveBeenCalled();
      });

      it('getMessageReaders', async () => {
        await expect(
          service.getMessageReaders('msg-1', 'hidden-1', undefined, userId),
        ).rejects.toBeInstanceOf(NotFoundException);
        expect(mockDatabase.readReceipt.findMany).not.toHaveBeenCalled();
      });
    });

    describe('a DM group the user is not in is forbidden', () => {
      beforeEach(() => {
        mockDatabase.directMessageGroupMember.findFirst.mockResolvedValue(null);
      });

      it.each([
        [
          'markAsRead',
          () =>
            service.markAsRead(userId, {
              lastReadMessageId: 'msg-1',
              directMessageGroupId: 'dm-1',
            } as any),
        ],
        [
          'getUnreadCount',
          () => service.getUnreadCount(userId, undefined, 'dm-1'),
        ],
        [
          'getLastReadMessageId',
          () => service.getLastReadMessageId(userId, undefined, 'dm-1'),
        ],
        [
          'getMessageReaders',
          () => service.getMessageReaders('msg-1', undefined, 'dm-1', userId),
        ],
      ])('%s', async (_name, call) => {
        await expect(call()).rejects.toBeInstanceOf(ForbiddenException);
        expect(
          mockDatabase.directMessageGroupMember.findFirst,
        ).toHaveBeenCalledWith({
          where: { groupId: 'dm-1', userId },
          select: { id: true },
        });
      });
    });

    it('getUnreadCounts drops receipts of channels the user can no longer see', async () => {
      mockDatabase.readReceipt.findMany.mockResolvedValue([
        {
          id: 'r1',
          userId,
          channelId: 'visible-1',
          directMessageGroupId: null,
          lastReadMessageId: null,
          lastReadAt: new Date(),
        },
        {
          id: 'r2',
          userId,
          channelId: 'hidden-1',
          directMessageGroupId: null,
          lastReadMessageId: null,
          lastReadAt: new Date(),
        },
      ]);
      mockDatabase.membership.findMany.mockResolvedValue([
        { communityId: 'c1' },
      ]);
      channelAccessService.visibleChannelIds.mockResolvedValue(['visible-1']);
      mockDatabase.directMessageGroupMember.findMany.mockResolvedValue([]);
      mockDatabase.notification.groupBy.mockResolvedValue([]);
      mockDatabase.message.findMany.mockResolvedValue([]);
      mockDatabase.message.count.mockResolvedValue(0);
      mockDatabase.message.groupBy?.mockResolvedValue?.([]);

      const counts = await service.getUnreadCounts(userId);

      const channelIds = counts.map((c) => c.channelId).filter(Boolean);
      expect(channelIds).toContain('visible-1');
      expect(channelIds).not.toContain('hidden-1');
    });
  });
});
