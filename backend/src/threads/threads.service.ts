import {
  afterPageKey,
  encodePageToken,
  readPageToken,
} from '@/common/utils/page-token.utils';
import { Injectable, Logger, NotFoundException } from '@nestjs/common';
import { DatabaseService } from '@/database/database.service';
import { PermissionsService } from '@/roles/permissions.service';
import { MESSAGE_INCLUDE, toMessageDto } from '@/messages/message.mapper';
import { findThreadParent } from '@/messages/posting/message-post.service';
import { Message } from '@prisma/client';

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
  ) {}

  /**
   * Get the parent message for a thread.
   * Throws NotFoundException if not found.
   */
  getParentMessage(parentMessageId: string): Promise<Message> {
    return findThreadParent(this.databaseService, parentMessageId);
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
