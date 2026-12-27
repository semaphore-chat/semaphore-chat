import { TestBed } from '@suites/unit';
import type { Mocked } from '@suites/doubles.jest';
import { getQueueToken } from '@nestjs/bullmq';
import type { Queue } from 'bullmq';
import { MessagesController } from './messages.controller';
import { MessagesService } from './messages.service';
import { MessagePostService } from './posting/message-post.service';
import { ReactionsService } from './reactions.service';
import { WebsocketService } from '@/websocket/websocket.service';
import { MessageFactory, UserFactory } from '@/test-utils';
import { UpdateMessageDto } from './dto/update-message.dto';
import type { MessageDto } from './dto/message-response.dto';
import { AddReactionDto } from './dto/add-reaction.dto';
import { RemoveReactionDto } from './dto/remove-reaction.dto';
import { AddAttachmentDto } from './dto/add-attachment.dto';
import { ServerEvents } from '@semaphore-chat/shared';
import { LINK_PREVIEWS_QUEUE } from '@/jobs/jobs.constants';
import { PermissionsService } from '@/roles/permissions.service';
import { ForbiddenException } from '@nestjs/common';

describe('MessagesController', () => {
  let controller: MessagesController;
  let service: Mocked<MessagesService>;
  let messagePostService: Mocked<MessagePostService>;
  let reactionsService: Mocked<ReactionsService>;
  let websocketService: Mocked<WebsocketService>;
  let linkPreviewsQueue: Mocked<Queue>;
  let permissionsService: Mocked<PermissionsService>;
  const authorReq = { user: { id: 'author-1' } } as any;

  const mockUser = UserFactory.build();
  const mockRequest = {
    user: { id: mockUser.id },
  } as any;

  beforeEach(async () => {
    const { unit, unitRef } =
      await TestBed.solitary(MessagesController).compile();

    controller = unit;
    service = unitRef.get(MessagesService);
    messagePostService = unitRef.get(MessagePostService);
    reactionsService = unitRef.get(ReactionsService);
    websocketService = unitRef.get(WebsocketService);
    linkPreviewsQueue = unitRef.get(getQueueToken(LINK_PREVIEWS_QUEUE));
    permissionsService = unitRef.get(PermissionsService);
    (linkPreviewsQueue.add as jest.Mock).mockResolvedValue(undefined);
  });

  afterEach(() => {
    jest.clearAllMocks();
  });

  it('should be defined', () => {
    expect(controller).toBeDefined();
  });

  describe.each([
    ['create', 'channelId'],
    ['createDirectMessage', 'directMessageGroupId'],
  ] as const)('%s', (handler, targetKey) => {
    it('sends as the request user and returns the message', async () => {
      const dto = { spans: [], [targetKey]: 'target-1' } as any;
      const sent = { id: 'msg-1', attachments: [] } as any;
      messagePostService.post.mockResolvedValue(sent);

      await expect(
        controller[handler](mockRequest, dto, 'session-1'),
      ).resolves.toBe(sent);
      expect(messagePostService.post).toHaveBeenCalledWith(
        expect.objectContaining({
          to: { [targetKey]: 'target-1' },
          by: { userId: mockUser.id, sessionId: 'session-1' },
        }),
      );
    });
  });

  describe('findAllForGroup', () => {
    it('should find messages for DM group with default limit', async () => {
      const groupId = 'group-123';
      const mockMessages = {
        messages: [MessageFactory.build(), MessageFactory.build()],
        continuationToken: undefined,
      };

      service.findAllForDirectMessageGroup.mockResolvedValue(
        mockMessages as any,
      );

      const result = await controller.findAllForGroup(groupId, 50);

      expect(service.findAllForDirectMessageGroup).toHaveBeenCalledWith(
        groupId,
        50,
        undefined,
        'older',
      );
      expect(result).toEqual(mockMessages);
    });

    it('should use custom limit and continuation token', async () => {
      const groupId = 'group-123';
      const limit = 25;
      const continuationToken = 'token-abc';

      service.findAllForDirectMessageGroup.mockResolvedValue({
        messages: [],
        continuationToken: undefined,
      });

      await controller.findAllForGroup(groupId, limit, continuationToken);

      expect(service.findAllForDirectMessageGroup).toHaveBeenCalledWith(
        groupId,
        25,
        continuationToken,
        'older',
      );
    });
  });

  describe('findAllForChannel', () => {
    it('should find messages for channel with default limit', async () => {
      const channelId = 'channel-123';
      const mockMessages = {
        messages: [MessageFactory.build()],
        continuationToken: 'next-token',
      };

      service.findAllForChannel.mockResolvedValue(mockMessages as any);

      const result = await controller.findAllForChannel(channelId, 50);

      expect(service.findAllForChannel).toHaveBeenCalledWith(
        channelId,
        50,
        undefined,
        'older',
      );
      expect(result).toEqual(mockMessages);
    });

    it('should use provided limit', async () => {
      const channelId = 'channel-123';

      service.findAllForChannel.mockResolvedValue({
        messages: [],
        continuationToken: undefined,
      });

      await controller.findAllForChannel(channelId, 100);

      expect(service.findAllForChannel).toHaveBeenCalledWith(
        channelId,
        100,
        undefined,
        'older',
      );
    });

    it('should pass limit=50 as-is without clamping', async () => {
      const channelId = 'channel-123';

      service.findAllForChannel.mockResolvedValue({
        messages: [],
        continuationToken: undefined,
      });

      await controller.findAllForChannel(channelId, 50);

      expect(service.findAllForChannel).toHaveBeenCalledWith(
        channelId,
        50,
        undefined,
        'older',
      );
    });

    it('should clamp limit=200 to 100', async () => {
      const channelId = 'channel-123';

      service.findAllForChannel.mockResolvedValue({
        messages: [],
        continuationToken: undefined,
      });

      await controller.findAllForChannel(channelId, 200);

      expect(service.findAllForChannel).toHaveBeenCalledWith(
        channelId,
        100,
        undefined,
        'older',
      );
    });

    it('should keep limit=100 unchanged', async () => {
      const channelId = 'channel-123';

      service.findAllForChannel.mockResolvedValue({
        messages: [],
        continuationToken: undefined,
      });

      await controller.findAllForChannel(channelId, 100);

      expect(service.findAllForChannel).toHaveBeenCalledWith(
        channelId,
        100,
        undefined,
        'older',
      );
    });
  });

  describe('limit clamping', () => {
    const response = () => ({ setHeader: jest.fn() }) as never;

    function mockPagedServices() {
      service.findAllForDirectMessageGroup.mockResolvedValue({
        messages: [],
        continuationToken: undefined,
      });
      service.findAllForChannel.mockResolvedValue({
        messages: [],
        continuationToken: undefined,
      });
      service.findAroundForChannel.mockResolvedValue({
        messages: [],
        olderContinuationToken: undefined,
        newerContinuationToken: undefined,
      });
      service.findAroundForDirectMessageGroup.mockResolvedValue({
        messages: [],
        olderContinuationToken: undefined,
        newerContinuationToken: undefined,
      });
      service.searchChannelMessages.mockResolvedValue([]);
      service.searchDirectMessages.mockResolvedValue([]);
      service.searchCommunityMessages.mockResolvedValue([]);
    }

    it('holds a negative limit at 1 on every paged route', async () => {
      mockPagedServices();

      await controller.findAllForGroup('group-1', -5);
      await controller.findAllForChannel('channel-1', -5);
      await controller.findAroundForChannel('channel-1', 'message-1', -5);
      await controller.findAroundForGroup('group-1', 'message-1', -5);
      await controller.searchChannelMessages(
        'channel-1',
        'q',
        -5,
        undefined,
        response(),
      );
      await controller.searchDirectMessages(
        'group-1',
        'q',
        -5,
        undefined,
        response(),
      );
      await controller.searchCommunityMessages(
        'community-1',
        'q',
        mockRequest,
        -5,
        undefined,
        response(),
      );

      expect(service.findAllForDirectMessageGroup).toHaveBeenCalledWith(
        'group-1',
        1,
        undefined,
        'older',
      );
      expect(service.findAllForChannel).toHaveBeenCalledWith(
        'channel-1',
        1,
        undefined,
        'older',
      );
      expect(service.findAroundForChannel).toHaveBeenCalledWith(
        'channel-1',
        'message-1',
        1,
      );
      expect(service.findAroundForDirectMessageGroup).toHaveBeenCalledWith(
        'group-1',
        'message-1',
        1,
      );
      expect(service.searchChannelMessages).toHaveBeenCalledWith(
        'channel-1',
        'q',
        1,
        undefined,
      );
      expect(service.searchDirectMessages).toHaveBeenCalledWith(
        'group-1',
        'q',
        1,
        undefined,
      );
      expect(service.searchCommunityMessages).toHaveBeenCalledWith(
        'community-1',
        mockUser.id,
        'q',
        1,
        undefined,
      );
    });

    it('caps an oversized limit at 100 on every paged route', async () => {
      mockPagedServices();

      await controller.findAllForGroup('group-1', 500);
      await controller.findAllForChannel('channel-1', 500);
      await controller.findAroundForChannel('channel-1', 'message-1', 500);
      await controller.findAroundForGroup('group-1', 'message-1', 500);
      await controller.searchChannelMessages(
        'channel-1',
        'q',
        500,
        undefined,
        response(),
      );
      await controller.searchDirectMessages(
        'group-1',
        'q',
        500,
        undefined,
        response(),
      );
      await controller.searchCommunityMessages(
        'community-1',
        'q',
        mockRequest,
        500,
        undefined,
        response(),
      );

      expect(service.findAllForDirectMessageGroup).toHaveBeenCalledWith(
        'group-1',
        100,
        undefined,
        'older',
      );
      expect(service.findAllForChannel).toHaveBeenCalledWith(
        'channel-1',
        100,
        undefined,
        'older',
      );
      expect(service.findAroundForChannel).toHaveBeenCalledWith(
        'channel-1',
        'message-1',
        100,
      );
      expect(service.findAroundForDirectMessageGroup).toHaveBeenCalledWith(
        'group-1',
        'message-1',
        100,
      );
      expect(service.searchChannelMessages).toHaveBeenCalledWith(
        'channel-1',
        'q',
        100,
        undefined,
      );
      expect(service.searchDirectMessages).toHaveBeenCalledWith(
        'group-1',
        'q',
        100,
        undefined,
      );
      expect(service.searchCommunityMessages).toHaveBeenCalledWith(
        'community-1',
        mockUser.id,
        'q',
        100,
        undefined,
      );
    });
  });

  describe('search paging', () => {
    const response = () => ({ setHeader: jest.fn() }) as any;

    it('passes the cursor through and returns the next-page header for a full page', async () => {
      const rows = [
        MessageFactory.build({ id: 'msg-2' }),
        MessageFactory.build({ id: 'msg-1' }),
      ];
      service.searchChannelMessages.mockResolvedValue(rows as any);
      const res = response();

      await expect(
        controller.searchChannelMessages('channel-1', 'q', 2, 'msg-3', res),
      ).resolves.toBe(rows);
      expect(service.searchChannelMessages).toHaveBeenCalledWith(
        'channel-1',
        'q',
        2,
        'msg-3',
      );
      expect(res.setHeader).toHaveBeenCalledWith(
        'X-Continuation-Token',
        expect.stringMatching(/^\d+_msg-1$/),
      );
    });

    it('omits the header when the page is not full', async () => {
      service.searchChannelMessages.mockResolvedValue([
        MessageFactory.build({ id: 'msg-1' }),
      ] as any);
      const res = response();

      await controller.searchChannelMessages(
        'channel-1',
        'q',
        2,
        undefined,
        res,
      );

      expect(res.setHeader).not.toHaveBeenCalled();
    });

    it('pages the group and community searches the same way', async () => {
      service.searchDirectMessages.mockResolvedValue([
        MessageFactory.build({ id: 'dm-2' }),
        MessageFactory.build({ id: 'dm-1' }),
      ] as any);
      service.searchCommunityMessages.mockResolvedValue([
        MessageFactory.build({ id: 'cm-2' }),
        MessageFactory.build({ id: 'cm-1' }),
      ] as any);
      const groupRes = response();
      const communityRes = response();

      await controller.searchDirectMessages(
        'group-1',
        'q',
        2,
        'dm-3',
        groupRes,
      );
      await controller.searchCommunityMessages(
        'community-1',
        'q',
        mockRequest,
        2,
        'cm-3',
        communityRes,
      );

      expect(service.searchDirectMessages).toHaveBeenCalledWith(
        'group-1',
        'q',
        2,
        'dm-3',
      );
      expect(service.searchCommunityMessages).toHaveBeenCalledWith(
        'community-1',
        mockUser.id,
        'q',
        2,
        'cm-3',
      );
      expect(groupRes.setHeader).toHaveBeenCalledWith(
        'X-Continuation-Token',
        expect.stringMatching(/^\d+_dm-1$/),
      );
      expect(communityRes.setHeader).toHaveBeenCalledWith(
        'X-Continuation-Token',
        expect.stringMatching(/^\d+_cm-1$/),
      );
    });
  });

  describe('addReaction', () => {
    it('should add reaction and emit WebSocket event for channel message', async () => {
      const addReactionDto: AddReactionDto = {
        messageId: 'msg-123',
        emoji: '👍',
      };

      const mockMessage = MessageFactory.build({
        id: 'msg-123',
        channelId: 'channel-123',
        reactions: [{ emoji: '👍', userId: mockUser.id }],
      } as any);

      reactionsService.addReaction.mockResolvedValue(mockMessage as any);

      const result = await controller.addReaction(addReactionDto, mockRequest);

      expect(reactionsService.addReaction).toHaveBeenCalledWith(
        'msg-123',
        '👍',
        mockUser.id,
      );
      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        'channel-123',
        ServerEvents.REACTION_ADDED,
        {
          messageId: 'msg-123',
          reaction: { emoji: '👍', userIds: [mockUser.id] },
          channelId: 'channel-123',
          directMessageGroupId: null,
          parentMessageId: null,
        },
      );
      expect(result).toEqual({
        id: mockMessage.id,
        channelId: mockMessage.channelId,
        directMessageGroupId: mockMessage.directMessageGroupId,
        parentMessageId: null,
        deletedAt: null,
        reactions: [{ emoji: '👍', userIds: [mockUser.id] }],
      });
    });

    it('should add reaction and emit WebSocket event for DM message', async () => {
      const addReactionDto: AddReactionDto = {
        messageId: 'msg-456',
        emoji: '❤️',
      };

      const mockMessage = MessageFactory.build({
        id: 'msg-456',
        channelId: null,
        directMessageGroupId: 'dm-group-123',
        reactions: [{ emoji: '❤️', userId: mockUser.id }],
      } as any);

      reactionsService.addReaction.mockResolvedValue(mockMessage as any);

      await controller.addReaction(addReactionDto, mockRequest);

      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        'dm:dm-group-123',
        ServerEvents.REACTION_ADDED,
        expect.objectContaining({
          messageId: 'msg-456',
        }),
      );
    });

    it('should not emit WebSocket when no room ID exists', async () => {
      const addReactionDto: AddReactionDto = {
        messageId: 'msg-789',
        emoji: '🎉',
      };

      const mockMessage = MessageFactory.build({
        channelId: null,
        directMessageGroupId: null,
        reactions: [],
      } as any);

      reactionsService.addReaction.mockResolvedValue(mockMessage as any);

      await controller.addReaction(addReactionDto, mockRequest);

      expect(websocketService.sendToRoom).not.toHaveBeenCalled();
    });
  });

  describe('removeReaction', () => {
    it('should remove reaction and emit WebSocket event', async () => {
      const removeReactionDto: RemoveReactionDto = {
        messageId: 'msg-123',
        emoji: '👍',
      };

      const mockMessage = MessageFactory.build({
        id: 'msg-123',
        channelId: 'channel-123',
        reactions: [],
      } as any);

      reactionsService.removeReaction.mockResolvedValue(mockMessage as any);

      const result = await controller.removeReaction(
        removeReactionDto,
        mockRequest,
      );

      expect(reactionsService.removeReaction).toHaveBeenCalledWith(
        'msg-123',
        '👍',
        mockUser.id,
      );
      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        'channel-123',
        ServerEvents.REACTION_REMOVED,
        {
          messageId: 'msg-123',
          emoji: '👍',
          reactions: [],
          channelId: 'channel-123',
          directMessageGroupId: null,
          parentMessageId: null,
        },
      );
      expect(result).toEqual({
        id: mockMessage.id,
        channelId: mockMessage.channelId,
        directMessageGroupId: mockMessage.directMessageGroupId,
        parentMessageId: null,
        deletedAt: null,
        reactions: [],
      });
    });

    it('should handle DM group messages when removing reaction', async () => {
      const removeReactionDto: RemoveReactionDto = {
        messageId: 'msg-456',
        emoji: '❤️',
      };

      const mockMessage = MessageFactory.build({
        channelId: null,
        directMessageGroupId: 'dm-group-123',
        reactions: [],
      } as any);

      reactionsService.removeReaction.mockResolvedValue(mockMessage as any);

      await controller.removeReaction(removeReactionDto, mockRequest);

      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        'dm:dm-group-123',
        ServerEvents.REACTION_REMOVED,
        expect.any(Object),
      );
    });
  });

  describe('addAttachment', () => {
    it('refuses to attach a file without ATTACH_FILES in the channel', async () => {
      service.findOne.mockResolvedValue(
        MessageFactory.build({ id: 'msg-1', channelId: 'channel-1' }) as any,
      );
      permissionsService.assertCanAttachFiles.mockRejectedValue(
        new ForbiddenException(),
      );

      await expect(
        controller.addAttachment('msg-1', { fileId: 'file-1' }, authorReq),
      ).rejects.toThrow(ForbiddenException);
      expect(service.addAttachment).not.toHaveBeenCalled();
    });

    it('releases a pending slot (no fileId) without an attach check', async () => {
      service.findOne.mockResolvedValue(
        MessageFactory.build({ id: 'msg-1', channelId: 'channel-1' }) as any,
      );
      service.addAttachment.mockResolvedValue({} as any);

      await controller.addAttachment('msg-1', {}, authorReq);

      expect(permissionsService.assertCanAttachFiles).not.toHaveBeenCalled();
    });

    it('should add attachment and emit update event with enriched message', async () => {
      const messageId = 'msg-123';
      const addAttachmentDto: AddAttachmentDto = {
        fileId: 'file-abc',
      };

      const originalMessage = MessageFactory.build({
        id: messageId,
        channelId: 'channel-123',
      });

      const updatedMessage = MessageFactory.build({
        ...originalMessage,
        attachments: ['file-abc'],
        pendingAttachments: 0,
      } as any);

      const enrichedMessage = updatedMessage;

      service.findOne.mockResolvedValue(originalMessage as any);
      service.addAttachment.mockResolvedValue(updatedMessage as any);

      const result = await controller.addAttachment(
        messageId,
        addAttachmentDto,
        authorReq,
      );

      expect(service.findOne).toHaveBeenCalledWith(messageId);
      expect(permissionsService.assertCanAttachFiles).toHaveBeenCalledWith(
        'author-1',
        'channel-123',
      );
      expect(service.addAttachment).toHaveBeenCalledWith(messageId, 'file-abc');
      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        'channel-123',
        ServerEvents.UPDATE_MESSAGE,
        { message: enrichedMessage },
      );
      expect(result).toEqual(enrichedMessage);
    });

    it('should handle failed upload by passing undefined fileId', async () => {
      const messageId = 'msg-123';
      const addAttachmentDto: AddAttachmentDto = {
        fileId: undefined,
      };

      const originalMessage = MessageFactory.build({
        channelId: 'channel-123',
      });
      const updatedMessage = MessageFactory.build({ pendingAttachments: 0 });

      service.findOne.mockResolvedValue(originalMessage as any);
      service.addAttachment.mockResolvedValue(updatedMessage as any);

      await controller.addAttachment(messageId, addAttachmentDto, authorReq);

      expect(service.addAttachment).toHaveBeenCalledWith(messageId, undefined);
    });
  });

  describe('findOne', () => {
    it('should return a single message by ID with enriched attachments', async () => {
      const messageId = 'msg-123';
      const mockMessage = MessageFactory.build({ id: messageId });
      const enrichedMessage = mockMessage;

      service.findOne.mockResolvedValue(mockMessage as any);

      const result = await controller.findOne(messageId);

      expect(service.findOne).toHaveBeenCalledWith(messageId);
      expect(result).toEqual(enrichedMessage);
    });
  });

  describe('update', () => {
    it('needs ATTACH_FILES to add a new file in an edit', async () => {
      service.findOne.mockResolvedValue(
        MessageFactory.build({
          id: 'msg-9',
          channelId: 'channel-9',
          attachments: [{ id: 'old-file' }],
        } as any) as any,
      );
      permissionsService.assertCanAttachFiles.mockRejectedValue(
        new ForbiddenException(),
      );

      await expect(
        controller.update(
          'msg-9',
          { attachments: ['old-file', 'new-file'] } as any,
          authorReq,
        ),
      ).rejects.toThrow(ForbiddenException);
      expect(permissionsService.assertCanAttachFiles).toHaveBeenCalledWith(
        'author-1',
        'channel-9',
      );
      expect(service.update).not.toHaveBeenCalled();
    });

    it('should update message and emit WebSocket event with enriched message', async () => {
      const messageId = 'msg-123';
      const updateDto: UpdateMessageDto = {
        spans: [
          {
            type: 'TEXT' as any,
            text: 'Updated content',
            userId: null,
            specialKind: null,
            communityId: null,
            aliasId: null,
            emojiId: null,
          },
        ],
      };

      const originalMessage = MessageFactory.build({
        id: messageId,
        channelId: 'channel-123',
        attachments: [{ id: 'old-file', filename: 'test.png' }],
      } as any);

      const updatedMessage = MessageFactory.build({
        id: messageId,
      });

      const enrichedMessage = updatedMessage;

      service.findOne.mockResolvedValue(originalMessage as any);
      service.update.mockResolvedValue(updatedMessage as any);

      const result = await controller.update(messageId, updateDto, authorReq);

      expect(service.findOne).toHaveBeenCalledWith(messageId);
      expect(service.update).toHaveBeenCalledWith(messageId, updateDto, [
        'old-file',
      ]);
      expect(permissionsService.assertCanAttachFiles).not.toHaveBeenCalled();
      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        'channel-123',
        ServerEvents.UPDATE_MESSAGE,
        { message: enrichedMessage },
      );
      expect(result).toEqual(enrichedMessage);

      // Edit path enqueues link-preview reprocessing with a jobId distinct
      // from the create-path job (`preview-${id}`, no suffix) in
      // MessageDispatchService — otherwise BullMQ's jobId dedupe could
      // swallow the edit's reprocessing as a duplicate of an
      // still-queued/active create job for the same message. `-` separators
      // because BullMQ rejects custom jobIds containing `:`.
      expect(linkPreviewsQueue.add).toHaveBeenCalledWith(
        'process',
        {
          messageId,
          room: 'channel-123',
          event: ServerEvents.UPDATE_MESSAGE,
        },
        {
          jobId: expect.stringMatching(
            new RegExp(`^preview-${messageId}-edit-`),
          ),
        },
      );
      const [, , options] = (linkPreviewsQueue.add as jest.Mock).mock.calls[0];
      expect(options.jobId).not.toBe(`preview-${messageId}`);
      expect(options.jobId).not.toContain(':');
    });

    it('does not enqueue link-preview reprocessing when the update has no spans', async () => {
      const messageId = 'msg-999';
      const updateDto: UpdateMessageDto = {};

      const originalMessage = MessageFactory.build({
        id: messageId,
        channelId: 'channel-123',
        attachments: [],
      } as any);
      const updatedMessage = MessageFactory.build({ id: messageId });

      service.findOne.mockResolvedValue(originalMessage as any);
      service.update.mockResolvedValue(updatedMessage as any);

      await controller.update(messageId, updateDto, authorReq);

      expect(linkPreviewsQueue.add).not.toHaveBeenCalled();
    });

    it('enqueues two edits of the same message with distinct jobIds', async () => {
      const messageId = 'msg-777';
      const updateDto: UpdateMessageDto = { spans: [] };

      const originalMessage = MessageFactory.build({
        id: messageId,
        channelId: 'channel-123',
        attachments: [],
      } as any);
      const updatedMessage = MessageFactory.build({ id: messageId });

      service.findOne.mockResolvedValue(originalMessage as any);
      service.update.mockResolvedValue(updatedMessage as any);

      await controller.update(messageId, updateDto, authorReq);
      await controller.update(messageId, updateDto, authorReq);

      const jobIds = (linkPreviewsQueue.add as jest.Mock).mock.calls.map(
        (call) => call[2].jobId,
      );
      expect(jobIds).toHaveLength(2);
      expect(jobIds[0]).not.toBe(jobIds[1]);
    });

    it('logs and swallows an enqueue failure without failing the request', async () => {
      const messageId = 'msg-321';
      const updateDto: UpdateMessageDto = { spans: [] };

      const originalMessage = MessageFactory.build({
        id: messageId,
        channelId: 'channel-123',
        attachments: [],
      } as any);
      const updatedMessage = MessageFactory.build({ id: messageId });
      const enrichedMessage = updatedMessage;

      service.findOne.mockResolvedValue(originalMessage as any);
      service.update.mockResolvedValue(updatedMessage as any);
      (linkPreviewsQueue.add as jest.Mock).mockRejectedValue(
        new Error('redis boom'),
      );
      const warnSpy = jest
        .spyOn(controller['logger'], 'warn')
        .mockImplementation(() => undefined);

      const result = await controller.update(messageId, updateDto, authorReq);

      expect(result).toEqual(enrichedMessage);
      expect(warnSpy).toHaveBeenCalledWith(
        'Failed to enqueue link preview processing on edit',
        expect.any(Error),
      );
    });

    it('passes a sealed edit straight through and queues no link preview', async () => {
      const messageId = 'msg-sealed';
      const updateDto: UpdateMessageDto = { sealed: 'AQID' };
      const originalMessage = {
        id: messageId,
        directMessageGroupId: 'dm-group-123',
        channelId: null,
        attachments: [],
      } as unknown as MessageDto;
      const updatedMessage = {
        id: messageId,
        sealed: 'AQID',
        revision: 1,
      } as unknown as MessageDto;

      service.findOne.mockResolvedValue(originalMessage);
      service.updateSealed.mockResolvedValue({
        message: updatedMessage,
        changed: true,
      });

      const result = await controller.update(
        messageId,
        updateDto,
        authorReq,
        'session-1',
      );

      expect(service.assertFilesAttachable).not.toHaveBeenCalled();
      expect(permissionsService.assertCanAttachFiles).not.toHaveBeenCalled();
      expect(service.updateSealed).toHaveBeenCalledWith(
        messageId,
        updateDto,
        'session-1',
        'author-1',
      );
      expect(service.update).not.toHaveBeenCalled();
      expect(websocketService.sendToRoom).toHaveBeenCalledTimes(1);
      expect(linkPreviewsQueue.add).not.toHaveBeenCalled();
      expect(result).toEqual(updatedMessage);
    });

    it('announces nothing for a sealed edit that changed nothing', async () => {
      const stored = {
        id: 'msg-same',
        directMessageGroupId: 'dm-group-123',
        attachments: [],
        sealed: 'AQID',
        revision: 1,
      } as unknown as MessageDto;
      service.findOne.mockResolvedValue(stored);
      service.updateSealed.mockResolvedValue({
        message: stored,
        changed: false,
      });

      await expect(
        controller.update(stored.id, { sealed: 'AQID' }, authorReq),
      ).resolves.toEqual(stored);

      expect(websocketService.sendToRoom).not.toHaveBeenCalled();
    });

    it('queues no link preview for a sealed message even with spans in the DTO', async () => {
      const messageId = 'msg-sealed-spans';
      const updateDto: UpdateMessageDto = {
        spans: [
          { type: 'PLAINTEXT', text: 'x' },
        ] as unknown as UpdateMessageDto['spans'],
      };
      const originalMessage = {
        id: messageId,
        directMessageGroupId: 'dm-group-123',
        channelId: null,
        attachments: [],
      } as unknown as MessageDto;
      const updatedMessage = {
        id: messageId,
        sealed: 'AQID',
        revision: 1,
      } as unknown as MessageDto;

      service.findOne.mockResolvedValue(originalMessage);
      service.update.mockResolvedValue(updatedMessage);

      await controller.update(messageId, updateDto, authorReq);

      expect(linkPreviewsQueue.add).not.toHaveBeenCalled();
    });

    it('should handle DM group message updates', async () => {
      const messageId = 'msg-456';
      const updateDto: UpdateMessageDto = {
        spans: [],
      };

      const originalMessage = MessageFactory.build({
        channelId: null,
        directMessageGroupId: 'dm-group-123',
        attachments: [],
      } as any);

      const updatedMessage = MessageFactory.build();
      const enrichedMessage = updatedMessage;

      service.findOne.mockResolvedValue(originalMessage as any);
      service.update.mockResolvedValue(updatedMessage as any);

      await controller.update(messageId, updateDto, authorReq);

      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        'dm:dm-group-123',
        ServerEvents.UPDATE_MESSAGE,
        { message: enrichedMessage },
      );
    });
  });

  describe('remove', () => {
    it('should delete message and emit WebSocket event', async () => {
      const messageId = 'msg-123';
      const mockMessage = MessageFactory.build({
        id: messageId,
        channelId: 'channel-123',
        attachments: ['file-1', 'file-2'],
      } as any);

      service.findOne.mockResolvedValue(mockMessage as any);
      service.remove.mockResolvedValue(void 0 as any);

      await controller.remove(messageId);

      expect(service.findOne).toHaveBeenCalledWith(messageId);
      expect(service.remove).toHaveBeenCalledWith(messageId);
      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        'channel-123',
        ServerEvents.DELETE_MESSAGE,
        {
          messageId,
          channelId: 'channel-123',
          directMessageGroupId: mockMessage.directMessageGroupId,
          removal: 'hard',
        },
      );
    });

    it('should delete DM message and emit to DM group', async () => {
      const messageId = 'msg-456';
      const mockMessage = MessageFactory.build({
        id: messageId,
        channelId: null,
        directMessageGroupId: 'dm-group-123',
        attachments: [],
      } as any);

      service.findOne.mockResolvedValue(mockMessage as any);
      service.remove.mockResolvedValue(void 0 as any);

      await controller.remove(messageId);

      expect(websocketService.sendToRoom).toHaveBeenCalledWith(
        'dm:dm-group-123',
        ServerEvents.DELETE_MESSAGE,
        expect.objectContaining({
          messageId,
          directMessageGroupId: 'dm-group-123',
          removal: 'hard',
        }),
      );
    });

    it('should call remove with just the message ID', async () => {
      const messageId = 'msg-789';
      const mockMessage = MessageFactory.build({
        channelId: 'channel-123',
      });

      service.findOne.mockResolvedValue(mockMessage as any);
      service.remove.mockResolvedValue(void 0 as any);

      await controller.remove(messageId);

      expect(service.remove).toHaveBeenCalledWith(messageId);
    });
  });
});
