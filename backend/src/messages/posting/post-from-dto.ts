import { BadRequestException } from '@nestjs/common';
import { e2ee, ErrorCode } from '@semaphore-chat/shared';
import {
  fileNotAttachableException,
  SEALED_ATTACHMENT_MAX,
} from '@/common/utils/attachable-files.utils';
import type { CreateMessageDto } from '../dto/create-message.dto';
import type { MessagePost, PostTarget, SealedContent } from './post.types';

export const targetInvalid = (
  message = 'Must provide exactly one of channelId or directMessageGroupId',
) =>
  new BadRequestException(message, {
    description: 'Bad Request',
    errorCode: ErrorCode.MESSAGE_TARGET_INVALID,
  });

/** Decodes an encrypted message's bytes; it comes with no readable content. */
export function sealedMessageBytes(
  sealed: string,
  {
    spans,
    pendingAttachments,
  }: {
    spans?: CreateMessageDto['spans'] | null;
    pendingAttachments?: CreateMessageDto['pendingAttachments'];
  },
): Uint8Array {
  const bytes = e2ee.base64UrlToBytes(sealed);
  const readable =
    spans != null && !(Array.isArray(spans) && spans.length === 0);
  if (bytes === null || readable || pendingAttachments) {
    throw new BadRequestException(
      'An encrypted message has no readable spans or pending attachments',
      { description: 'Bad Request', errorCode: ErrorCode.VALIDATION_FAILED },
    );
  }
  return bytes;
}

/** An encrypted message's own attached files, each once, at most 20. */
function sealedAttachmentIds(attachments: unknown): string[] {
  if (attachments == null) return [];
  if (!Array.isArray(attachments)) {
    throw new BadRequestException('attachments must be an array', {
      description: 'Bad Request',
      errorCode: ErrorCode.VALIDATION_FAILED,
    });
  }
  const denied = fileNotAttachableException();
  if (attachments.length > SEALED_ATTACHMENT_MAX) throw denied;
  if (attachments.some((fileId) => typeof fileId !== 'string')) throw denied;
  return [...new Set(attachments as string[])];
}

/** An encrypted message comes with its files but no readable text. */
function sealedContent(
  sealed: string,
  { spans, attachments, pendingAttachments, replyToId }: CreateMessageDto,
): SealedContent {
  const bytes = sealedMessageBytes(sealed, { spans, pendingAttachments });
  return {
    kind: 'sealed',
    bytes,
    attachments: sealedAttachmentIds(attachments),
    replyToId,
  };
}

function fromDto(
  userId: string,
  dto: CreateMessageDto,
  to: PostTarget,
  sessionId: string | undefined,
): MessagePost {
  return {
    to,
    by: { userId, sessionId },
    content:
      dto.sealed == null
        ? {
            kind: 'readable',
            spans: dto.spans,
            attachments: dto.attachments ?? [],
            pendingAttachments: dto.pendingAttachments,
            replyToId: dto.replyToId,
          }
        : sealedContent(dto.sealed, dto),
    clientNonce: dto.clientNonce,
    namesTwoTargets: !!dto.channelId && !!dto.directMessageGroupId,
  };
}

/** A send to a channel, whose target the caller has authorized. */
export function channelPost(
  userId: string,
  dto: CreateMessageDto,
  sessionId?: string,
): MessagePost {
  if (!dto.channelId) {
    throw targetInvalid('channelId is required for channel messages');
  }
  return fromDto(userId, dto, { channelId: dto.channelId }, sessionId);
}

/** A send to a DM group, whose target the caller has authorized. */
export function directMessagePost(
  userId: string,
  dto: CreateMessageDto,
  sessionId?: string,
): MessagePost {
  if (!dto.directMessageGroupId) {
    throw targetInvalid('directMessageGroupId is required for direct messages');
  }
  const to = { directMessageGroupId: dto.directMessageGroupId };
  return fromDto(userId, dto, to, sessionId);
}
