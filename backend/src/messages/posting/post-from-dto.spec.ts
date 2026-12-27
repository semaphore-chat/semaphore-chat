import { BadRequestException } from '@nestjs/common';
import { e2ee, ErrorCode } from '@semaphore-chat/shared';
import type { CreateMessageDto } from '../dto/create-message.dto';
import { channelPost, directMessagePost } from './post-from-dto';

// Only the fields these functions read; the DTO decorators do not run here.
const dtoOf = (over: Partial<CreateMessageDto>) =>
  ({ ...over }) as unknown as CreateMessageDto;

const sealedBytes = new Uint8Array([1, 2, 3, 4]);
const sealed = e2ee.bytesToBase64Url(sealedBytes);

describe('message post DTO conversion', () => {
  it('turns a sealed channel message into a post with its reply reference', () => {
    const post = channelPost(
      'user-1',
      dtoOf({
        channelId: 'channel-1',
        sealed,
        spans: [],
        attachments: [],
        replyToId: 'quoted-1',
        clientNonce: 'nonce-1',
      }),
      'session-1',
    );
    expect(post).toEqual({
      to: { channelId: 'channel-1' },
      by: { userId: 'user-1', sessionId: 'session-1' },
      content: {
        kind: 'sealed',
        bytes: sealedBytes,
        attachments: [],
        replyToId: 'quoted-1',
      },
      clientNonce: 'nonce-1',
      namesTwoTargets: false,
    });
  });

  it('turns a readable DM into a post, with attachments defaulted', () => {
    const span = { type: 'PLAINTEXT' as const, text: 'hello' };
    const post = directMessagePost(
      'user-1',
      dtoOf({
        directMessageGroupId: 'group-1',
        spans: [span],
      }),
    );
    expect(post).toEqual({
      to: { directMessageGroupId: 'group-1' },
      by: { userId: 'user-1', sessionId: undefined },
      content: {
        kind: 'readable',
        spans: [span],
        attachments: [],
        pendingAttachments: undefined,
        replyToId: undefined,
      },
      clientNonce: undefined,
      namesTwoTargets: false,
    });
  });

  it('notes when a payload names both targets', () => {
    const post = channelPost(
      'user-1',
      dtoOf({
        channelId: 'channel-1',
        directMessageGroupId: 'group-1',
        sealed,
        spans: [],
        attachments: [],
      }),
    );
    expect(post.namesTwoTargets).toBe(true);
  });

  it.each([
    ['invalid base64', { sealed: '***', spans: [], attachments: [] }],
    [
      'spans beside it',
      {
        sealed,
        spans: [{ type: 'PLAINTEXT' as const, text: 'x' }],
        attachments: [],
      },
    ],
    ['attachments beside it', { sealed, spans: [], attachments: ['file-1'] }],
    [
      'pending attachments',
      { sealed, spans: [], attachments: [], pendingAttachments: 1 },
    ],
  ])('refuses a sealed message with %s', (_name, over) => {
    let thrown: unknown;
    try {
      directMessagePost(
        'user-1',
        dtoOf({ directMessageGroupId: 'group-1', ...over }),
      );
    } catch (error) {
      thrown = error;
    }
    expect(thrown).toBeInstanceOf(BadRequestException);
    expect((thrown as BadRequestException).getResponse()).toMatchObject({
      errorCode: ErrorCode.VALIDATION_FAILED,
    });
  });

  it('allows empty or absent spans and attachments beside a sealed message', () => {
    const post = directMessagePost(
      'user-1',
      dtoOf({
        directMessageGroupId: 'group-1',
        sealed,
        spans: undefined,
        attachments: undefined,
        pendingAttachments: null,
      }),
    );
    expect(post.content).toEqual({
      kind: 'sealed',
      bytes: sealedBytes,
      attachments: [],
      replyToId: undefined,
    });
  });

  it.each([
    ['channel', channelPost, 'channelId is required for channel messages'],
    [
      'DM',
      directMessagePost,
      'directMessageGroupId is required for direct messages',
    ],
  ])('%s posts require their target', (_name, build, message) => {
    let thrown: unknown;
    try {
      build('user-1', dtoOf({ spans: [] }));
    } catch (error) {
      thrown = error;
    }
    expect(thrown).toBeInstanceOf(BadRequestException);
    expect((thrown as BadRequestException).getResponse()).toMatchObject({
      message,
      errorCode: ErrorCode.MESSAGE_TARGET_INVALID,
    });
  });
});
