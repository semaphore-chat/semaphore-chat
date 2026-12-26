import { TestBed } from '@suites/unit';
import type { Mocked } from '@suites/doubles.jest';
import { ThreadsGateway } from './threads.gateway';
import { MessagePostService } from '@/messages/posting/message-post.service';
import { WsException } from '@nestjs/websockets';

describe('ThreadsGateway', () => {
  let gateway: ThreadsGateway;
  let messagePostService: Mocked<MessagePostService>;

  const mockClient = {
    id: 'socket-1',
    handshake: { user: { id: 'user-1', username: 'alice' } },
  } as any;

  const basePayload = {
    parentMessageId: 'parent-msg-1',
    spans: [
      {
        type: 'PLAINTEXT',
        text: 'hello',
        userId: null,
        specialKind: null,
        communityId: null,
        aliasId: null,
      },
    ],
  };

  const mockReply = {
    id: 'reply-1',
    authorId: 'user-1',
    parentMessageId: 'parent-msg-1',
    spans: basePayload.spans,
    createdAt: new Date(),
  };

  beforeEach(async () => {
    const { unit, unitRef } = await TestBed.solitary(ThreadsGateway).compile();

    gateway = unit;
    messagePostService = unitRef.get(MessagePostService);

    messagePostService.post.mockResolvedValue(mockReply as never);
  });

  afterEach(() => {
    jest.clearAllMocks();
  });

  it('should be defined', () => {
    expect(gateway).toBeDefined();
  });

  describe('handleThreadReply', () => {
    it('posts a reply to the parent, as the socket user', async () => {
      await gateway.handleThreadReply(basePayload as any, mockClient);

      expect(messagePostService.post).toHaveBeenCalledWith({
        to: { parentMessageId: 'parent-msg-1' },
        by: { userId: 'user-1' },
        content: {
          kind: 'readable',
          spans: basePayload.spans,
          attachments: [],
          pendingAttachments: 0,
        },
      });
    });

    it('returns the reply ID on success', async () => {
      const result = await gateway.handleThreadReply(
        basePayload as any,
        mockClient,
      );

      expect(result).toBe('reply-1');
    });

    it('throws WsException when parentMessageId is missing', async () => {
      const payloadWithoutParent = { ...basePayload, parentMessageId: '' };

      await expect(
        gateway.handleThreadReply(payloadWithoutParent as any, mockClient),
      ).rejects.toThrow(WsException);
    });

    it('passes attachments and pendingAttachments on', async () => {
      const payloadWithAttachments = {
        ...basePayload,
        attachments: ['att-1', 'att-2'],
        pendingAttachments: 1,
      };

      await gateway.handleThreadReply(
        payloadWithAttachments as any,
        mockClient,
      );

      expect(messagePostService.post).toHaveBeenCalledWith(
        expect.objectContaining({
          content: expect.objectContaining({
            attachments: ['att-1', 'att-2'],
            pendingAttachments: 1,
          }),
        }),
      );
    });
  });

  describe('lifecycle', () => {
    it('afterInit should not throw', () => {
      expect(() => gateway.afterInit({} as any)).not.toThrow();
    });

    it('handleConnection should not throw', () => {
      expect(() =>
        gateway.handleConnection({ id: 'test' } as any),
      ).not.toThrow();
    });

    it('handleDisconnect should not throw', () => {
      expect(() =>
        gateway.handleDisconnect({ id: 'test' } as any),
      ).not.toThrow();
    });
  });
});
