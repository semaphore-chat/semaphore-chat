import { findSentMessage, isNonceCollision } from '@/messages/message-nonce';
import { assertFilesStillLive } from '@/common/utils/file-release.utils';
import { isPrismaError } from '@/common/utils/prisma.utils';
import {
  afterPageKey,
  encodePageToken,
  readPageToken,
} from '@/common/utils/page-token.utils';
import {
  Injectable,
  Logger,
  NotFoundException,
  BadRequestException,
  ForbiddenException,
} from '@nestjs/common';
import { DatabaseService } from '@/database/database.service';
import { WebsocketService } from '@/websocket/websocket.service';
import { MessageDispatchService } from '@/messages/message-dispatch.service';
import { RoomName } from '@/common/utils/room-name.util';
import { toWireMessage } from '@/common/utils/message-wire.utils';
import { ServerEvents } from '@semaphore-chat/shared';
import type { MessageDto } from '@/messages/dto/message-response.dto';
import { PermissionsService } from '@/roles/permissions.service';
import { flattenSpansToText } from '@/common/utils/text.utils';
import { sanitizeEmojiSpans } from '@/common/utils/emoji-span.utils';
import { assertFilesAttachable } from '@/common/utils/attachable-files.utils';
import { assertMessageLength } from '@/common/utils/message-length.utils';
import { assertNotBlockedInDm } from '@/common/utils/user-block.utils';
import { sanitizeChannelMentionSpans } from '@/common/utils/channel-mention-span.utils';
import { ChannelAccessService } from '@/roles/channel-access.service';
import { lockUserShared } from '@/channels/channel-lock.util';
import { CreateThreadReplyDto } from './dto/create-thread-reply.dto';
import { MessagesService } from '@/messages/messages.service';
import { MESSAGE_INCLUDE, toMessageDto } from '@/messages/message.mapper';
import { Message, Prisma, $Enums } from '@prisma/client';

/**
 * Service for managing message threads.
 * Handles thread replies, subscriptions, and thread metadata.
 */
@Injectable()
export class ThreadsService {
  private readonly logger = new Logger(ThreadsService.name);

  constructor(
    private readonly databaseService: DatabaseService,
    private readonly permissionsService: PermissionsService,
    private readonly channelAccessService: ChannelAccessService,
    private readonly websocketService: WebsocketService,
    private readonly messageDispatchService: MessageDispatchService,
    private readonly messagesService: MessagesService,
  ) {}

  /**
   * Sanitize spans to only include valid Prisma Span fields.
   * This strips any extra fields that may be sent by the client.
   */
  private sanitizeSpans(
    spans: {
      type: $Enums.SpanType;
      text?: string | null;
      userId?: string | null;
      specialKind?: string | null;
      communityId?: string | null;
      channelId?: string | null;
      aliasId?: string | null;
      emojiId?: string | null;
      bold?: boolean | null;
      italic?: boolean | null;
      strikethrough?: boolean | null;
      code?: boolean | null;
    }[],
  ) {
    return spans.map((span) => ({
      type: span.type,
      text: span.text ?? null,
      userId: span.userId ?? null,
      specialKind: span.specialKind ?? null,
      communityId: span.communityId ?? null,
      channelId: span.channelId ?? null,
      aliasId: span.aliasId ?? null,
      emojiId: span.emojiId ?? null,
      bold: span.bold ?? null,
      italic: span.italic ?? null,
      strikethrough: span.strikethrough ?? null,
      code: span.code ?? null,
    }));
  }

  /**
   * Get the parent message for a thread.
   * Throws NotFoundException if not found.
   */
  async getParentMessage(parentMessageId: string): Promise<Message> {
    const parent = await this.databaseService.message.findUnique({
      where: { id: parentMessageId },
    });

    // A moderator-removed message takes no new replies or subscribers
    if (!parent || parent.deletedAt) {
      throw new NotFoundException('Parent message not found');
    }

    // Prevent nested threads - can't reply to a thread reply
    if (parent.parentMessageId) {
      throw new BadRequestException('Cannot create nested threads');
    }

    return parent;
  }

  /**
   * A reply from a client, on any transport: the write and its announcement. A
   * retry with the same clientNonce gets the reply it already created, and
   * nothing is announced twice.
   */
  async sendThreadReply(dto: CreateThreadReplyDto, authorId: string) {
    const target = { ...(await this.replyTarget(dto.parentMessageId)) };
    const sent = await findSentMessage(
      this.databaseService,
      authorId,
      dto.clientNonce,
      target,
    );
    if (sent) return toMessageDto(sent);

    try {
      const reply = await this.createThreadReply(dto, authorId);
      await this.announceReply(reply, dto.parentMessageId);
      return reply;
    } catch (error) {
      const raced = isNonceCollision(error)
        ? await findSentMessage(
            this.databaseService,
            authorId,
            dto.clientNonce,
            target,
          )
        : null;
      if (!raced) throw error;
      return toMessageDto(raced);
    }
  }

  /** Tells the room, then queues what can happen after the response. */
  private async announceReply(reply: MessageDto, parentMessageId: string) {
    const parentMessage = await this.databaseService.message.findUnique({
      where: { id: parentMessageId },
      select: {
        channelId: true,
        directMessageGroupId: true,
        replyCount: true,
        lastReplyAt: true,
      },
    });

    if (!parentMessage) {
      throw new NotFoundException('Parent message not found');
    }

    const roomId = parentMessage.directMessageGroupId
      ? RoomName.dmGroup(parentMessage.directMessageGroupId)
      : parentMessage.channelId;

    if (roomId) {
      this.websocketService.sendToRoom(roomId, ServerEvents.NEW_THREAD_REPLY, {
        reply: toWireMessage(reply),
        parentMessageId,
      });

      // The parent's badge
      this.websocketService.sendToRoom(
        roomId,
        ServerEvents.THREAD_REPLY_COUNT_UPDATED,
        {
          parentMessageId,
          replyCount: parentMessage.replyCount,
          lastReplyAt: parentMessage.lastReplyAt?.toISOString() ?? null,
          channelId: parentMessage.channelId ?? null,
          directMessageGroupId: parentMessage.directMessageGroupId ?? null,
        },
      );
    }

    // Mentions, subscribers and link previews: the same queues as any message
    this.messageDispatchService.queueSideEffects(reply, {
      room: roomId ?? '',
      notifications: true,
      linkPreviews: roomId !== null,
    });
  }

  private replyTarget(parentMessageId: string) {
    return this.getParentMessage(parentMessageId).then((parent) => ({
      channelId: parent.channelId,
      directMessageGroupId: parent.directMessageGroupId,
      parentMessageId,
    }));
  }

  /**
   * Create a thread reply message.
   * Also increments the parent's replyCount and auto-subscribes the user, and
   * on the first reply the parent's author.
   */
  async createThreadReply(dto: CreateThreadReplyDto, authorId: string) {
    const {
      parentMessageId,
      spans,
      attachments,
      pendingAttachments,
      clientNonce,
    } = dto;

    // Validate parent message exists and isn't a thread reply itself
    const parent = await this.getParentMessage(parentMessageId);

    // Same as a new DM message: only current members may reply, whatever their
    // instance role (RbacGuard lets an instance owner through), and a 1:1 DM
    // with a block between the two is closed
    if (parent.directMessageGroupId) {
      const member =
        await this.databaseService.directMessageGroupMember.findFirst({
          where: { groupId: parent.directMessageGroupId, userId: authorId },
          select: { id: true },
        });
      if (!member) {
        throw new ForbiddenException('You are not a member of this DM group');
      }
      await assertNotBlockedInDm(
        this.databaseService,
        authorId,
        parent.directMessageGroupId,
      );
    }

    // A reply is a message in the parent's channel: the same slow-mode rule
    // applies. DM threads have no channel and no slow mode.
    if (parent.channelId) {
      await this.messagesService.checkSlowmode(parent.channelId, authorId);
    }

    // Attaching files in a channel thread needs ATTACH_FILES
    if (
      parent.channelId &&
      ((attachments?.length ?? 0) > 0 || (pendingAttachments ?? 0) > 0)
    ) {
      await this.permissionsService.assertCanAttachFiles(
        authorId,
        parent.channelId,
      );
    }
    await assertFilesAttachable(
      this.databaseService,
      authorId,
      attachments ?? [],
    );

    // Sanitize spans to only include valid Prisma fields
    const fieldSanitizedSpans = this.sanitizeSpans(spans);

    // Convert EMOJI spans with unknown/foreign emojiIds to plaintext so a
    // hand-crafted payload can't trip the FK (P2003 -> 500) or reference
    // another community's emoji. DM threads (no channelId) downgrade all
    // EMOJI spans since there is no community to validate against.
    const emojiSafeSpans = await sanitizeEmojiSpans(
      this.databaseService,
      fieldSanitizedSpans,
      parent.channelId,
    );
    // #channel mentions: same community, visible to the author, no name stored
    const sanitizedSpans = await sanitizeChannelMentionSpans(
      this.databaseService,
      emojiSafeSpans,
      parent.channelId,
      authorId,
      (userId, channelId) =>
        this.channelAccessService.canViewChannel(userId, channelId),
    );
    // After sanitizing: a downgraded channel mention can change the text.
    assertMessageLength(sanitizedSpans);

    const searchText = flattenSpansToText(sanitizedSpans);

    // Use transaction to ensure atomicity
    const insert = async (tx: Prisma.TransactionClient) => {
      // The parent's author may be subscribed below. The User rows before the
      // message rows (channel-lock.util): deleting an account locks its row
      // first. In id order, as a role change locks the owners' rows.
      const userIds = [authorId];
      if (parent.authorId && parent.authorId !== authorId) {
        userIds.push(parent.authorId);
      }
      let parentAuthorId: string | null = null;
      for (const userId of userIds.sort()) {
        const exists = await lockUserShared(tx, userId);
        if (exists && userId !== authorId) parentAuthorId = userId;
      }

      // Create the reply message
      const reply = await tx.message.create({
        data: {
          authorId,
          channelId: parent.channelId,
          directMessageGroupId: parent.directMessageGroupId,
          parentMessageId,
          spans: {
            create: sanitizedSpans.map((s, i) => ({ position: i, ...s })),
          },
          searchText,
          ...(attachments && attachments.length > 0
            ? {
                attachments: {
                  create: attachments.map((fileId, i) => ({
                    fileId,
                    position: i,
                  })),
                },
              }
            : {}),
          pendingAttachments: pendingAttachments || 0,
          clientNonce,
        },
        include: MESSAGE_INCLUDE,
      });
      // Update parent message's reply count and lastReplyAt
      const { replyCount } = await tx.message.update({
        where: { id: parentMessageId },
        data: {
          replyCount: { increment: 1 },
          lastReplyAt: new Date(),
        },
        select: { replyCount: true },
      });

      // The first reply subscribes the parent's author, who may have followed
      // the thread already (or be doing so right now). Deleting every reply
      // brings the count back to zero, so an author who left is subscribed
      // again by the next one.
      if (parentAuthorId && replyCount === 1) {
        await tx.threadSubscriber.createMany({
          data: [{ userId: parentAuthorId, parentMessageId }],
          skipDuplicates: true,
        });
      }

      // Auto-subscribe the replier to the thread (upsert to avoid duplicates)
      await tx.threadSubscriber.upsert({
        where: {
          userId_parentMessageId: {
            userId: authorId,
            parentMessageId,
          },
        },
        create: {
          userId: authorId,
          parentMessageId,
        },
        update: {}, // No update needed if already subscribed
      });

      // Last: files are locked after messages (channel-lock.util)
      if (attachments && attachments.length > 0) {
        await assertFilesStillLive(tx, attachments);
      }

      return reply;
    };
    let result: Awaited<ReturnType<typeof insert>>;
    try {
      result = await this.databaseService.$transaction(insert);
    } catch (error) {
      // The parent, or the whole conversation, was deleted meanwhile
      if (isPrismaError(error, 'P2003')) {
        await this.getParentMessage(parentMessageId);
      }
      throw error;
    }

    this.logger.debug(
      `Created thread reply ${result.id} for parent ${parentMessageId}`,
    );

    return toMessageDto(result);
  }

  /**
   * Get paginated thread replies for a parent message.
   */
  async getThreadReplies(
    parentMessageId: string,
    limit = 50,
    continuationToken?: string,
    viewerId?: string,
  ) {
    // Verify parent exists
    const parent = await this.databaseService.message.findUnique({
      where: { id: parentMessageId },
      select: { id: true, deletedAt: true, channelId: true },
    });

    if (!parent) {
      throw new NotFoundException('Parent message not found');
    }

    // The thread of a moderator-removed message goes with it, for those who
    // may not see what was removed
    if (
      parent.deletedAt &&
      !(
        parent.channelId &&
        viewerId &&
        (await this.permissionsService.canSeeRemovedMessages(
          viewerId,
          parent.channelId,
        ))
      )
    ) {
      return { replies: [], continuationToken: undefined };
    }

    const key = continuationToken
      ? await readPageToken(this.databaseService, continuationToken)
      : undefined;
    if (key === null) {
      return { replies: [], continuationToken: undefined };
    }
    const replies = await this.databaseService.message.findMany({
      where: { parentMessageId, ...(key ? afterPageKey(key, 'asc') : {}) },
      // Oldest first for thread context
      orderBy: [{ sentAt: 'asc' }, { id: 'asc' }],
      take: limit,
      include: MESSAGE_INCLUDE,
    });

    const nextToken =
      replies.length === limit
        ? encodePageToken(replies[replies.length - 1])
        : undefined;

    return { replies, continuationToken: nextToken };
  }

  /**
   * Get thread replies with file metadata enrichment.
   * Relations (spans, reactions, attachments with file) are loaded via Prisma include.
   */
  async getThreadRepliesWithMetadata(
    parentMessageId: string,
    limit = 50,
    continuationToken?: string,
    viewerId?: string,
  ) {
    const { replies, continuationToken: nextToken } =
      await this.getThreadReplies(
        parentMessageId,
        limit,
        continuationToken,
        viewerId,
      );

    // Transform replies: group reactions and convert attachments to file metadata
    const repliesWithMetadata = replies.map(toMessageDto);

    return { replies: repliesWithMetadata, continuationToken: nextToken };
  }

  /**
   * Subscribe a user to a thread.
   */
  async subscribeToThread(
    parentMessageId: string,
    userId: string,
  ): Promise<void> {
    // Verify parent exists and isn't a thread reply
    await this.getParentMessage(parentMessageId);

    await this.databaseService.threadSubscriber.upsert({
      where: {
        userId_parentMessageId: {
          userId,
          parentMessageId,
        },
      },
      create: {
        userId,
        parentMessageId,
      },
      update: {},
    });

    this.logger.debug(`User ${userId} subscribed to thread ${parentMessageId}`);
  }

  /**
   * Unsubscribe a user from a thread.
   */
  async unsubscribeFromThread(
    parentMessageId: string,
    userId: string,
  ): Promise<void> {
    await this.databaseService.threadSubscriber.deleteMany({
      where: {
        userId,
        parentMessageId,
      },
    });

    this.logger.debug(
      `User ${userId} unsubscribed from thread ${parentMessageId}`,
    );
  }

  /**
   * Get all subscribers for a thread (for notifications).
   * Excludes the specified user (typically the message author).
   */
  async getThreadSubscribers(
    parentMessageId: string,
    excludeUserId?: string,
  ): Promise<string[]> {
    const subscribers = await this.databaseService.threadSubscriber.findMany({
      where: {
        parentMessageId,
        ...(excludeUserId ? { userId: { not: excludeUserId } } : {}),
      },
      select: { userId: true },
    });

    return subscribers.map((s) => s.userId);
  }

  /**
   * Check if a user is subscribed to a thread.
   */
  async isSubscribed(
    parentMessageId: string,
    userId: string,
  ): Promise<boolean> {
    const subscription = await this.databaseService.threadSubscriber.findUnique(
      {
        where: {
          userId_parentMessageId: {
            userId,
            parentMessageId,
          },
        },
      },
    );

    return !!subscription;
  }

  /**
   * Get thread metadata for a parent message.
   * Returns reply count, last reply time, and subscription status.
   */
  async getThreadMetadata(parentMessageId: string, userId?: string) {
    const parent = await this.databaseService.message.findUnique({
      where: { id: parentMessageId },
      select: {
        id: true,
        replyCount: true,
        lastReplyAt: true,
      },
    });

    if (!parent) {
      throw new NotFoundException('Message not found');
    }

    let isSubscribed = false;
    if (userId) {
      isSubscribed = await this.isSubscribed(parentMessageId, userId);
    }

    return {
      parentMessageId: parent.id,
      replyCount: parent.replyCount,
      lastReplyAt: parent.lastReplyAt,
      isSubscribed,
    };
  }
}
