import { TestBed } from '@suites/unit';
import type { Mocked } from '@suites/doubles.jest';
import { ClipMessageListener } from './clip-message.listener';
import { MessagePostService } from './posting/message-post.service';
import { ClipMessageCreateEvent } from '@/common/events/clip-message.events';

describe('ClipMessageListener', () => {
  let listener: ClipMessageListener;
  let messagePostService: Mocked<MessagePostService>;

  beforeEach(async () => {
    const { unit, unitRef } =
      await TestBed.solitary(ClipMessageListener).compile();

    listener = unit;
    messagePostService = unitRef.get(MessagePostService);

    jest.clearAllMocks();
  });

  it('should be defined', () => {
    expect(listener).toBeDefined();
  });

  it('registers the handler with suppressErrors: false so create failures propagate to the emitter', () => {
    // The whole error contract hinges on this option: with the default
    // (suppressErrors: true) a listener exception is swallowed and emitAsync
    // resolves to [undefined] instead of rejecting with the original error.
    const metadata: Array<{
      event: string;
      options?: Record<string, unknown>;
    }> = Reflect.getMetadata(
      'EVENT_LISTENER_METADATA',
      ClipMessageListener.prototype.handleClipMessageCreate,
    );

    expect(metadata).toEqual([
      expect.objectContaining({
        options: { suppressErrors: false },
      }),
    ]);
  });

  describe('handleClipMessageCreate', () => {
    const channelEvent: ClipMessageCreateEvent = {
      authorId: 'user-123',
      fileId: 'file-1',
      durationSeconds: 60,
      sizeMB: 10,
      destination: 'channel',
      targetChannelId: 'channel-1',
    };

    const dmEvent: ClipMessageCreateEvent = {
      authorId: 'user-123',
      fileId: 'file-2',
      durationSeconds: 30,
      sizeMB: 5,
      destination: 'dm',
      targetDirectMessageGroupId: 'dm-group-1',
    };

    it.each([
      [
        'a channel',
        channelEvent,
        { channelId: 'channel-1' },
        'Replay clip - 60s (10MB)',
      ],
      [
        'a DM',
        dmEvent,
        { directMessageGroupId: 'dm-group-1' },
        'Replay clip - 30s (5MB)',
      ],
    ])(
      'posts a clip to %s, without link previews',
      async (_name, event, to, text) => {
        messagePostService.post.mockResolvedValue({ id: 'message-1' } as never);

        await listener.handleClipMessageCreate(event);

        expect(messagePostService.post).toHaveBeenCalledWith({
          to,
          by: { userId: 'user-123' },
          content: {
            kind: 'readable',
            spans: [{ type: 'PLAINTEXT', text }],
            attachments: [event.fileId],
            pendingAttachments: 0,
          },
          linkPreviews: false,
        });
      },
    );

    it('refuses a clip with no target', async () => {
      await expect(
        listener.handleClipMessageCreate({
          ...channelEvent,
          targetChannelId: undefined,
        }),
      ).rejects.toThrow('Must provide exactly one');
      expect(messagePostService.post).not.toHaveBeenCalled();
    });

    it('should return the created message id', async () => {
      const message = { id: 'message-1', attachments: ['file-1'] };
      messagePostService.post.mockResolvedValue(message as never);

      const result = await listener.handleClipMessageCreate(channelEvent);

      expect(result).toEqual({ messageId: 'message-1' });
    });

    it('should propagate errors from message creation', async () => {
      messagePostService.post.mockRejectedValue(new Error('DB error'));

      await expect(
        listener.handleClipMessageCreate(channelEvent),
      ).rejects.toThrow('DB error');
    });
  });
});
