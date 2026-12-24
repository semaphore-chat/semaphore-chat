import {
  BadRequestException,
  ForbiddenException,
  Injectable,
  Logger,
} from '@nestjs/common';
import { ErrorCode, ServerEvents } from '@semaphore-chat/shared';
import { RoomName } from '@/common/utils/room-name.util';
import { ModerationService } from '@/moderation/moderation.service';
import { ReadReceiptsService } from '@/read-receipts/read-receipts.service';
import { WebsocketService } from '@/websocket/websocket.service';
import { CreateMessageDto } from './dto/create-message.dto';
import { DatabaseService } from '@/database/database.service';
import { MessageDispatchService } from './message-dispatch.service';
import { findSentMessage, isNonceCollision, SendTarget } from './message-nonce';
import { toMessageDto } from './message.mapper';
import { NotificationsService } from '@/notifications/notifications.service';
import { MessagesService } from './messages.service';

/**
 * A user sending a message, on any transport: the checks, the write, the
 * sender's read receipt and the broadcast. Callers handle authorization of the
 * target (RbacGuard) and how to report a failure.
 *
 * Messages not sent by a user (webhooks, clips) use MessagesService.create and
 * MessageDispatchService directly.
 */
@Injectable()
export class MessageSendService {
  private readonly logger = new Logger(MessageSendService.name);

  constructor(
    private readonly databaseService: DatabaseService,
    private readonly messagesService: MessagesService,
    private readonly messageDispatchService: MessageDispatchService,
    private readonly moderationService: ModerationService,
    private readonly readReceiptsService: ReadReceiptsService,
    private readonly websocketService: WebsocketService,
    private readonly notificationsService: NotificationsService,
  ) {}

  async sendToChannel(authorId: string, dto: CreateMessageDto) {
    const { channelId } = dto;
    if (!channelId) {
      throw new BadRequestException(
        'channelId is required for channel messages',
        {
          description: 'Bad Request',
          errorCode: ErrorCode.MESSAGE_TARGET_INVALID,
        },
      );
    }

    const target = { channelId };
    const sent = await this.findSent(authorId, dto, target);
    if (sent) return sent;

    await this.assertNotTimedOut(channelId, authorId);
    await this.messagesService.checkSlowmode(channelId, authorId);

    const { message, retried } = await this.write(authorId, dto, target);
    if (retried) return message;

    await this.announce(authorId, message, target);

    return message;
  }

  async sendToDirectMessageGroup(authorId: string, dto: CreateMessageDto) {
    const { directMessageGroupId } = dto;
    if (!directMessageGroupId) {
      throw new BadRequestException(
        'directMessageGroupId is required for direct messages',
        {
          description: 'Bad Request',
          errorCode: ErrorCode.MESSAGE_TARGET_INVALID,
        },
      );
    }

    await this.assertDmMember(authorId, directMessageGroupId);

    const target = { directMessageGroupId };
    const sent = await this.findSent(authorId, dto, target);
    if (sent) return sent;

    const { message, retried } = await this.write(authorId, dto, target);
    if (retried) return message;

    await this.announce(authorId, message, target);

    return message;
  }

  /**
   * What follows writing a message posted as a user, clips included: it is
   * read for its author, broadcast, and its notifications and link previews
   * are queued.
   */
  async announce(
    authorId: string,
    message: Parameters<MessageDispatchService['dispatch']>[0],
    target: { channelId: string } | { directMessageGroupId: string },
    { linkPreviews = true }: { linkPreviews?: boolean } = {},
  ) {
    this.markReadForSender(authorId, message.id, target);

    await this.messageDispatchService.dispatch(message, {
      ...('channelId' in target
        ? { room: target.channelId, event: ServerEvents.NEW_MESSAGE }
        : {
            room: RoomName.dmGroup(target.directMessageGroupId),
            event: ServerEvents.NEW_DM,
          }),
      notifications: true,
      linkPreviews,
    });
  }

  private async findSent(
    authorId: string,
    dto: CreateMessageDto,
    target: SendTarget,
  ) {
    const sent = await findSentMessage(
      this.databaseService,
      authorId,
      dto.clientNonce,
      target,
    );
    return sent && toMessageDto(sent);
  }

  /** Creates the message, unless a concurrent send with its nonce just did. */
  private async write(
    authorId: string,
    dto: CreateMessageDto,
    target: SendTarget,
  ) {
    try {
      const message = await this.messagesService.create({
        ...dto,
        authorId,
        sentAt: new Date(),
      });
      return { message, retried: false };
    } catch (error) {
      const sent = isNonceCollision(error)
        ? await this.findSent(authorId, dto, target)
        : null;
      if (!sent) throw error;
      return { message: sent, retried: true };
    }
  }

  /**
   * Only the group's current members may post in a DM, whatever their instance
   * role: RbacGuard lets an instance owner through, and a DM isn't theirs to
   * read or write. The block check is in MessagesService.create.
   */
  private async assertDmMember(userId: string, groupId: string) {
    const member =
      await this.databaseService.directMessageGroupMember.findFirst({
        where: { groupId, userId },
        select: { id: true },
      });
    if (!member) {
      throw new ForbiddenException('You are not a member of this DM group', {
        description: 'Forbidden',
        errorCode: ErrorCode.FORBIDDEN,
      });
    }
  }

  /**
   * RBAC already masks posting for a timed-out user, except an instance owner,
   * who skips RBAC. This also gives the sender the time remaining. Shared with
   * other transports that post a user's message (clips).
   */
  async assertNotTimedOut(channelId: string, userId: string) {
    const communityId =
      await this.moderationService.getCommunityIdFromChannel(channelId);
    const { isTimedOut, expiresAt } =
      await this.moderationService.isUserTimedOut(communityId, userId);
    if (isTimedOut) {
      const remainingMs = expiresAt ? expiresAt.getTime() - Date.now() : 0;
      throw new ForbiddenException({
        statusCode: 403,
        message: `You are timed out in this community. Time remaining: ${Math.ceil(remainingMs / 1000)} seconds`,
        error: 'Forbidden',
        errorCode: ErrorCode.TIMED_OUT,
        retryAfterMs: Math.max(remainingMs, 0),
      });
    }
  }

  /** Not awaited: a failed receipt must not fail or delay the send. */
  private markReadForSender(
    userId: string,
    lastReadMessageId: string,
    target: { channelId: string } | { directMessageGroupId: string },
  ) {
    this.readReceiptsService
      .markAsRead(userId, { lastReadMessageId, ...target })
      .then(async (receipt) => {
        this.websocketService.sendToRoom(
          RoomName.user(userId),
          ServerEvents.READ_RECEIPT_UPDATED,
          {
            channelId: receipt.channelId,
            directMessageGroupId: receipt.directMessageGroupId,
            lastReadMessageId: receipt.lastReadMessageId,
            lastReadAt: receipt.lastReadAt.toISOString(),
          },
        );
        // The mentions up to there were passed over, as with marking read
        await this.notificationsService.markContextNotificationsAsRead(
          userId,
          receipt,
        );
      })
      .catch((error) =>
        this.logger.error('Failed to auto-mark message as read', error),
      );
  }
}
