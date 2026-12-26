/**
 * Posting a clip to a channel or DM as it is made: by a server capture and by
 * registering a clip the app uploaded.
 */
import {
  ForbiddenException,
  HttpException,
  Logger,
  NotFoundException,
} from '@nestjs/common';
import { EventEmitter2 } from '@nestjs/event-emitter';
import { RbacActions } from '@prisma/client';
import {
  ClipMessageCreateEvent,
  emitClipMessageCreate,
} from '@/common/events/clip-message.events';
import { getErrorMessage } from '@/common/utils/error.utils';
import type { DatabaseService } from '@/database/database.service';
import type { PermissionsService } from '@/roles/permissions.service';

/**
 * The clip's destination has to be postable before the clip is encoded or
 * recorded, so a 403/404 leaves no clip behind.
 */
export async function assertMayPostClip(
  db: DatabaseService,
  permissions: PermissionsService,
  userId: string,
  dto: {
    destination: string;
    targetChannelId?: string;
    targetDirectMessageGroupId?: string;
  },
): Promise<void> {
  if (dto.destination === 'channel' && dto.targetChannelId) {
    const channel = await db.channel.findUnique({
      where: { id: dto.targetChannelId },
    });
    if (!channel) {
      throw new NotFoundException('That channel could not be found.');
    }
    // Posting a clip is sending a message with a file: the same channel
    // permissions as any message (overwrites, timeouts, private channels).
    const allowed = await permissions.userHasChannelActions(
      userId,
      dto.targetChannelId,
      [RbacActions.CREATE_MESSAGE, RbacActions.ATTACH_FILES],
    );
    if (!allowed) {
      throw new ForbiddenException(
        "You don't have permission to post in that channel.",
      );
    }
  }

  if (dto.destination === 'dm' && dto.targetDirectMessageGroupId) {
    const dmMember = await db.directMessageGroupMember.findFirst({
      where: { groupId: dto.targetDirectMessageGroupId, userId },
    });
    if (!dmMember) {
      throw new ForbiddenException(
        "You don't have permission to post in that conversation.",
      );
    }
  }
}

/**
 * Posts the message of a saved clip. It never throws: the clip is saved and
 * counted, so a failed post (slow mode, say) must not report it as failed.
 */
export async function postClipMessage(
  eventEmitter: EventEmitter2,
  logger: Logger,
  clipId: string,
  payload: ClipMessageCreateEvent,
): Promise<{ messageId?: string; notPosted?: string }> {
  // Delegate message creation + broadcast to the messages module via a
  // domain event (avoids importing MessagesModule, which would create a
  // circular module dependency).
  logger.log(`Requesting clip message for file: ${payload.fileId}`);
  try {
    const { messageId } = await emitClipMessageCreate(eventEmitter, payload);
    logger.log(
      `Posted replay clip message ${messageId} to ${payload.destination}`,
    );
    return { messageId };
  } catch (error) {
    logger.warn(
      `Clip ${clipId} not posted to ${payload.destination}: ${getErrorMessage(error)}`,
    );
    return {
      notPosted:
        error instanceof HttpException
          ? error.message
          : 'The message could not be sent.',
    };
  }
}
