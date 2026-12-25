import { BadRequestException } from '@nestjs/common';
import { ErrorCode } from '@semaphore-chat/shared';
import type { CreateMessageDto } from '../dto/create-message.dto';
import type { MessagePost, PostTarget } from './post.types';

export const targetInvalid = (
  message = 'Must provide exactly one of channelId or directMessageGroupId',
) =>
  new BadRequestException(message, {
    description: 'Bad Request',
    errorCode: ErrorCode.MESSAGE_TARGET_INVALID,
  });

function fromDto(
  userId: string,
  dto: CreateMessageDto,
  to: PostTarget,
): MessagePost {
  return {
    to,
    by: { userId },
    content: {
      kind: 'readable',
      spans: dto.spans,
      attachments: dto.attachments ?? [],
      pendingAttachments: dto.pendingAttachments,
      replyToId: dto.replyToId,
    },
    clientNonce: dto.clientNonce,
    namesTwoTargets: !!dto.channelId && !!dto.directMessageGroupId,
  };
}

/** A send to a channel, whose target the caller has authorized. */
export function channelPost(
  userId: string,
  dto: CreateMessageDto,
): MessagePost {
  if (!dto.channelId) {
    throw targetInvalid('channelId is required for channel messages');
  }
  return fromDto(userId, dto, { channelId: dto.channelId });
}

/** A send to a DM group, whose target the caller has authorized. */
export function directMessagePost(
  userId: string,
  dto: CreateMessageDto,
): MessagePost {
  if (!dto.directMessageGroupId) {
    throw targetInvalid('directMessageGroupId is required for direct messages');
  }
  return fromDto(userId, dto, {
    directMessageGroupId: dto.directMessageGroupId,
  });
}
