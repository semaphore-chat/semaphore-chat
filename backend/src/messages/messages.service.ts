import {
  chatEncryptedException,
  sealedEditException,
} from '@/e2ee/e2ee-chat.errors';
import { isDmEncrypted } from '@/e2ee/e2ee-dm.util';
import { lockDirectMessageGroupShared } from '@/channels/channel-lock.util';
import { Injectable, Logger, NotFoundException } from '@nestjs/common';
import { UpdateMessageDto } from './dto/update-message.dto';
import { ChannelAccessService } from '@/roles/channel-access.service';
import { DatabaseService } from '@/database/database.service';
import {
  NotificationsService,
  REMOVED_NOTIFICATION_SELECT,
  type RemovedNotification,
} from '@/notifications/notifications.service';
import {
  assertFilesStillLive,
  isDeadlock,
  lockForDelete,
  lockForEdit,
  releaseMessageFiles,
  releaseRemovedAttachments,
} from '@/common/utils/file-release.utils';
import { assertFilesAttachable } from '@/common/utils/attachable-files.utils';
import {
  afterPageKey,
  encodePageToken,
  readPageToken,
} from '@/common/utils/page-token.utils';
import { Prisma } from '@prisma/client';
import { MESSAGE_INCLUDE_WITH_REPLY, toMessageDto } from './message.mapper';
import { type ContentDeps, prepareContent } from './posting/message-content';
import type { PreparedContent } from './posting/post.types';

/**
 * Refuses an edit of an encrypted message, and any readable change to a
 * message of a chat that is encrypted now. Takes the DM's key share first,
 * which storing a record waits for, so call it before any other lock.
 */
async function assertTakesReadableContent(
  tx: Prisma.TransactionClient,
  messageId: string,
): Promise<void> {
  const message = await tx.message.findUnique({
    where: { id: messageId },
    select: { directMessageGroupId: true, sealedRevision: true },
  });
  const dmId = message?.directMessageGroupId;
  if (!dmId) return;
  await lockDirectMessageGroupShared(tx, dmId);
  if (message.sealedRevision !== null) throw sealedEditException();
  if (await isDmEncrypted(tx, dmId)) throw chatEncryptedException();
}

@Injectable()
export class MessagesService {
  private readonly logger = new Logger(MessagesService.name);

  constructor(
    private readonly databaseService: DatabaseService,
    private readonly channelAccessService: ChannelAccessService,
    private readonly notificationsService: NotificationsService,
  ) {}

  private get contentDeps(): ContentDeps {
    return {
      db: this.databaseService,
      canViewChannel: (userId, channelId) =>
        this.channelAccessService.canViewChannel(userId, channelId),
    };
  }

  assertFilesAttachable(userId: string, fileIds: readonly unknown[]) {
    return assertFilesAttachable(this.databaseService, userId, fileIds);
  }

  /**
   * Read receipts cascade with the message they point at, which would leave
   * the whole conversation unread for those readers. Point them at the newest
   * older message instead; `lastReadAt` stays. With nothing older left, the
   * receipt goes with the message, as there is nothing left to count.
   */
  private async moveReadReceipts(
    tx: Prisma.TransactionClient,
    messageId: string,
  ) {
    const doomed = await tx.message.findMany({
      where: { OR: [{ id: messageId }, { parentMessageId: messageId }] },
      select: {
        id: true,
        channelId: true,
        directMessageGroupId: true,
        sentAt: true,
      },
    });
    const doomedIds = doomed.map((m) => m.id);
    const receipts = await tx.readReceipt.findMany({
      where: { lastReadMessageId: { in: doomedIds } },
      select: { lastReadMessageId: true },
      distinct: ['lastReadMessageId'],
    });

    for (const { lastReadMessageId } of receipts) {
      const read = doomed.find((m) => m.id === lastReadMessageId)!;
      const place = read.channelId
        ? Prisma.sql`"channelId" = ${read.channelId}`
        : Prisma.sql`"directMessageGroupId" = ${read.directMessageGroupId}`;
      // "sentAt" is a UTC timestamp without time zone
      const sentAt = read.sentAt.toISOString().replace('Z', '');
      // FOR KEY SHARE: waits for a delete of the candidate that is under way,
      // then takes the next older message that still exists
      const [older] = await tx.$queryRaw<{ id: string }[]>`
        SELECT "id" FROM "Message"
        WHERE ${place} AND "parentMessageId" IS NULL
          AND "sentAt" <= ${sentAt}::timestamp(3)
          AND "id" NOT IN (${Prisma.join(doomedIds)})
        ORDER BY "sentAt" DESC, "id" DESC
        LIMIT 1
        FOR KEY SHARE`;
      if (older) {
        await tx.readReceipt.updateMany({
          where: { lastReadMessageId },
          data: { lastReadMessageId: older.id },
        });
      }
    }
  }

  /**
   * After a reply is deleted: one fewer, and the latest is whichever is left.
   *
   * The decrement goes first because it takes the parent's row lock. A reply
   * that arrives meanwhile increments the count and sets lastReplyAt while
   * holding that lock, so it has committed by the read below and counts as the
   * latest. Reading first would let such a reply land between the read and the
   * lock, and this write would then put back a lastReplyAt older than it.
   */
  private async recountReplies(
    tx: Prisma.TransactionClient,
    parentMessageId: string,
  ) {
    // Never below zero: older rows can have a count that's already wrong.
    await tx.message.updateMany({
      where: { id: parentMessageId, replyCount: { gt: 0 } },
      data: { replyCount: { decrement: 1 } },
    });
    const latest = await tx.message.findFirst({
      where: { parentMessageId },
      orderBy: { sentAt: 'desc' },
      select: { sentAt: true },
    });
    // updateMany, not update: a parent deleted meanwhile is no row to update,
    // not a P2025 that would undo this delete.
    await tx.message.updateMany({
      where: { id: parentMessageId },
      data: { lastReplyAt: latest?.sentAt ?? null },
    });
  }

  /** What a thread's badge shows. */
  findThreadCounts(parentMessageId: string) {
    return this.databaseService.message.findUnique({
      where: { id: parentMessageId },
      select: {
        channelId: true,
        directMessageGroupId: true,
        replyCount: true,
        lastReplyAt: true,
      },
    });
  }

  /**
   * Keeps a deleted message's nonce, so a client still retrying that send
   * (it never got the ack) can't bring the message back.
   */
  private async rememberDeletedNonces(
    tx: Prisma.TransactionClient,
    messages: { authorId: string | null; clientNonce: string | null }[],
  ) {
    const data = messages.flatMap(({ authorId, clientNonce }) =>
      authorId && clientNonce ? [{ authorId, clientNonce }] : [],
    );
    if (data.length > 0) {
      await tx.messageNonceTombstone.createMany({ data, skipDuplicates: true });
    }
  }

  async findOne(id: string) {
    const message = await this.databaseService.message.findUnique({
      where: { id },
      include: MESSAGE_INCLUDE_WITH_REPLY,
    });

    if (!message) {
      throw new NotFoundException('Message not found');
    }

    return toMessageDto(message);
  }

  async update(
    id: string,
    updateMessageDto: UpdateMessageDto,
    originalAttachments?: string[],
  ) {
    // The same clean-up and length limit as a new message, for the message's
    // place. An edit must also fit the limit, even if the message was longer
    // when the limit was introduced.
    let content: PreparedContent | undefined;
    if (updateMessageDto.spans) {
      const existing = await this.databaseService.message.findUnique({
        where: { id },
        select: {
          channelId: true,
          directMessageGroupId: true,
          authorId: true,
        },
      });
      if (!existing) {
        throw new NotFoundException('Message not found');
      }
      content = await prepareContent(
        this.contentDeps,
        { kind: 'readable', spans: updateMessageDto.spans, attachments: [] },
        {
          channelId: existing.channelId,
          directMessageGroupId: existing.directMessageGroupId,
          parent: null,
        },
        // Edits are by the author (MessageOwnershipGuard)
        existing.authorId ? { userId: existing.authorId } : null,
      );
    }

    return this.databaseService.$transaction(
      async (tx: Prisma.TransactionClient) => {
        const dataToUpdate: Record<string, unknown> = {};
        const removedAttachments = updateMessageDto.attachments
          ? (originalAttachments ?? []).filter(
              (oldId) => !updateMessageDto.attachments!.includes(oldId),
            )
          : [];
        await assertTakesReadableContent(tx, id);
        await lockForEdit(tx, id, removedAttachments.length > 0);

        if (content) {
          // Null, not undefined: no text left means no old text to find it by
          dataToUpdate.searchText = content.searchText ?? null;
          dataToUpdate.editedAt = new Date();

          // Delete old spans, create new ones
          await tx.messageSpan.deleteMany({ where: { messageId: id } });
          await tx.messageSpan.createMany({
            data: content.spans.map((span, i) => ({
              messageId: id,
              position: i,
              ...span,
            })),
          });
        }

        // Handle attachment updates via junction table
        if (updateMessageDto.attachments) {
          const newAttachmentIds = [...new Set(updateMessageDto.attachments)];

          // Delete removed attachments from junction table
          await tx.messageAttachment.deleteMany({
            where: {
              messageId: id,
              fileId: { notIn: newAttachmentIds },
            },
          });

          // Add new attachments
          const existing = await tx.messageAttachment.findMany({
            where: { messageId: id },
            select: { fileId: true },
          });
          const existingIds = new Set(existing.map((a) => a.fileId));
          const toAdd = newAttachmentIds.filter((fid) => !existingIds.has(fid));

          if (toAdd.length > 0) {
            await tx.messageAttachment.createMany({
              data: toAdd.map((fileId, i) => ({
                messageId: id,
                fileId,
                position: existingIds.size + i,
              })),
            });
            await assertFilesStillLive(tx, toAdd);
          }

          // Release removed files
          if (removedAttachments.length > 0) {
            const { authorId } = await tx.message.findUniqueOrThrow({
              where: { id },
              select: { authorId: true },
            });
            await releaseRemovedAttachments(tx, authorId, removedAttachments);
          }
        }

        // Only spans and attachments are editable, both handled above. The DTO
        // also allows the create-time fields (target, quote, pending count),
        // and old clients may repeat them, so they're ignored rather than
        // rejected: nothing has authorized them for this message.
        const updatedMessage = await tx.message.update({
          where: { id },
          data: dataToUpdate,
          include: MESSAGE_INCLUDE_WITH_REPLY,
        });

        return toMessageDto(updatedMessage);
      },
    );
  }

  async remove(id: string) {
    try {
      return await this.removeInTransaction(id);
    } catch (error) {
      // Deleting two messages where one quotes or precedes the other can
      // deadlock; the one Postgres aborts goes through on a second try
      if (!isDeadlock(error)) throw error;
      return this.removeInTransaction(id);
    }
  }

  private async removeInTransaction(id: string) {
    let lost: RemovedNotification[] = [];
    const removed = await this.databaseService.$transaction(
      async (tx: Prisma.TransactionClient) => {
        const doomed = Prisma.sql`(m."id" = ${id} OR m."parentMessageId" = ${id})`;
        await lockForDelete(tx, doomed, {
          withAuthors: true,
          parentOfMessageId: id,
        });
        // Before the deletes below cascade: release the files of the message
        // and its thread, and move the read receipts that point at them.
        await releaseMessageFiles(tx, doomed);
        await this.moveReadReceipts(tx, id);

        // 1. Cascade-delete thread replies
        const threadReplies = await tx.message.findMany({
          where: { parentMessageId: id },
        });

        await this.rememberDeletedNonces(tx, threadReplies);

        // Notifications cascade with their message: note who loses one. The
        // messages are locked, so no more can be written for them.
        // Notification has no index on messageId: one scan of the table, as
        // each cascading delete below does anyway.
        lost = await tx.notification.findMany({
          where: { messageId: { in: [id, ...threadReplies.map((r) => r.id)] } },
          select: REMOVED_NOTIFICATION_SELECT,
        });

        // Delete all thread replies (thread subscribers cascade-delete with the parent)
        await tx.message.deleteMany({ where: { parentMessageId: id } });

        // 2. Delete the parent message
        const deletedMessage = await tx.message.delete({
          where: { id },
          include: MESSAGE_INCLUDE_WITH_REPLY,
        });

        await this.rememberDeletedNonces(tx, [deletedMessage]);

        if (deletedMessage.parentMessageId) {
          await this.recountReplies(tx, deletedMessage.parentMessageId);
        }

        return toMessageDto(deletedMessage);
      },
    );
    this.notificationsService.announceRemoved(lost);
    return removed;
  }

  async findAllForChannel(
    channelId: string,
    limit = 50,
    continuationToken?: string,
    direction: 'older' | 'newer' = 'older',
  ) {
    if (!channelId) {
      throw new NotFoundException('No channelId provided');
    }
    return this.findAllByField(
      'channelId',
      channelId,
      limit,
      continuationToken,
      direction,
    );
  }

  async findAllForDirectMessageGroup(
    directMessageGroupId: string,
    limit = 50,
    continuationToken?: string,
    direction: 'older' | 'newer' = 'older',
  ) {
    if (!directMessageGroupId) {
      throw new NotFoundException('No directMessageGroupId provided');
    }
    return this.findAllByField(
      'directMessageGroupId',
      directMessageGroupId,
      limit,
      continuationToken,
      direction,
    );
  }

  async findAroundForChannel(channelId: string, messageId: string, limit = 50) {
    if (!channelId) {
      throw new NotFoundException('No channelId provided');
    }
    return this.findAroundMessage('channelId', channelId, messageId, limit);
  }

  async findAroundForDirectMessageGroup(
    directMessageGroupId: string,
    messageId: string,
    limit = 50,
  ) {
    if (!directMessageGroupId) {
      throw new NotFoundException('No directMessageGroupId provided');
    }
    return this.findAroundMessage(
      'directMessageGroupId',
      directMessageGroupId,
      messageId,
      limit,
    );
  }

  /**
   * Attaches an uploaded file to a message and releases one of its
   * `pendingAttachments` slots. Without a `fileId` it only releases a slot:
   * the client gave up on that file (its upload failed and the user removed
   * it, or cancelled it mid-upload).
   *
   * Idempotent per file: attaching a file that is already on the message (a
   * client retrying an attach whose response it never got, though the server
   * had committed it, or two such requests racing) changes nothing and
   * returns the message, instead of failing on the (messageId, fileId)
   * unique key or releasing a second slot for the same file. The insert
   * skips duplicates (ON CONFLICT DO NOTHING), so this holds under
   * concurrency without aborting the transaction.
   */
  async addAttachment(messageId: string, fileId?: string) {
    return this.databaseService.$transaction(async (tx) => {
      if (fileId) {
        await assertTakesReadableContent(tx, messageId);
        await lockForEdit(tx, messageId, false);
        // Deleted while the file uploaded
        const exists = await tx.message.findUnique({
          where: { id: messageId },
          select: { id: true },
        });
        if (!exists) throw new NotFoundException('Message not found');
        // Get current max position for ordering
        const maxPos = await tx.messageAttachment.aggregate({
          where: { messageId },
          _max: { position: true },
        });
        const nextPosition = (maxPos._max.position ?? -1) + 1;

        const { count } = await tx.messageAttachment.createMany({
          data: [{ messageId, fileId, position: nextPosition }],
          skipDuplicates: true,
        });
        if (count === 0) {
          // Already attached: nothing to add, no slot to release.
          return toMessageDto(
            await tx.message.findUniqueOrThrow({
              where: { id: messageId },
              include: MESSAGE_INCLUDE_WITH_REPLY,
            }),
          );
        }
        await assertFilesStillLive(tx, [fileId]);
      }

      // One conditional write: two requests giving up the same slot can't
      // both take it below zero
      await tx.message.updateMany({
        where: { id: messageId, pendingAttachments: { gt: 0 } },
        data: { pendingAttachments: { decrement: 1 } },
      });
      const updated = await tx.message.findUnique({
        where: { id: messageId },
        include: MESSAGE_INCLUDE_WITH_REPLY,
      });
      if (!updated) throw new NotFoundException('Message not found');
      return toMessageDto(updated);
    });
  }

  private async findAllByField(
    field: 'channelId' | 'directMessageGroupId',
    value: string,
    limit = 50,
    continuationToken?: string,
    direction: 'older' | 'newer' = 'older',
  ) {
    const where = {
      [field]: value,
      parentMessageId: null,
    };

    const isNewer = direction === 'newer';
    const sortOrder = isNewer ? ('asc' as const) : ('desc' as const);
    const key = continuationToken
      ? await readPageToken(this.databaseService, continuationToken)
      : undefined;
    if (key === null) {
      return { messages: [], continuationToken: undefined };
    }
    const messages = await this.databaseService.message.findMany({
      where: { ...where, ...(key ? afterPageKey(key, sortOrder) : {}) },
      orderBy: [{ sentAt: sortOrder }, { id: sortOrder }],
      take: limit,
      include: MESSAGE_INCLUDE_WITH_REPLY,
    });

    // Compute continuation token before reversing.
    // For both directions, the token is the last element in Prisma's sort order
    // (oldest for 'older', newest for 'newer') so the next page continues from there.
    const nextToken =
      messages.length === limit
        ? encodePageToken(messages[messages.length - 1])
        : undefined;

    // For newer direction, reverse so results are still newest-first
    if (isNewer) {
      messages.reverse();
    }

    const messagesWithMetadata = messages.map((message) =>
      toMessageDto(message),
    );

    return { messages: messagesWithMetadata, continuationToken: nextToken };
  }

  private async findAroundMessage(
    field: 'channelId' | 'directMessageGroupId',
    fieldValue: string,
    messageId: string,
    limit = 50,
  ) {
    const halfLimit = Math.floor((limit - 1) / 2);

    // Fetch the anchor message
    const anchor = await this.databaseService.message.findUnique({
      where: { id: messageId },
      include: MESSAGE_INCLUDE_WITH_REPLY,
    });

    if (
      !anchor ||
      anchor[field] !== fieldValue ||
      anchor.parentMessageId !== null
    ) {
      throw new NotFoundException('Message not found');
    }

    const baseWhere = { [field]: fieldValue, parentMessageId: null };

    // Fetch older messages (sentAt <= anchor, excluding anchor itself, descending)
    // Uses lte + id exclusion to avoid missing messages with identical timestamps.
    const older = await this.databaseService.message.findMany({
      where: {
        ...baseWhere,
        sentAt: { lte: anchor.sentAt },
        id: { not: messageId },
      },
      orderBy: [{ sentAt: 'desc' as const }, { id: 'desc' as const }],
      take: halfLimit,
      include: MESSAGE_INCLUDE_WITH_REPLY,
    });

    // Fetch newer messages (sentAt >= anchor, excluding anchor itself, ascending, then reverse)
    const newer = await this.databaseService.message.findMany({
      where: {
        ...baseWhere,
        sentAt: { gte: anchor.sentAt },
        id: { not: messageId },
      },
      orderBy: [{ sentAt: 'asc' as const }, { id: 'asc' as const }],
      take: halfLimit,
      include: MESSAGE_INCLUDE_WITH_REPLY,
    });

    const olderContinuationToken =
      older.length === halfLimit
        ? encodePageToken(older[older.length - 1])
        : undefined;
    // newer is asc (oldest→newest), so last element is the newest (farthest from anchor)
    const newerContinuationToken =
      newer.length === halfLimit
        ? encodePageToken(newer[newer.length - 1])
        : undefined;

    // Combine in newest-first order: [...newerReversed, anchor, ...older]
    const combined = [...[...newer].reverse(), anchor, ...older];
    const messages = combined.map((m) => toMessageDto(m));

    return { messages, olderContinuationToken, newerContinuationToken };
  }

  /** SQL for the search rows after `token`; null when nothing can follow it. */
  private async searchPageFilter(token?: string): Promise<Prisma.Sql | null> {
    if (!token) return Prisma.empty;
    const key = await readPageToken(this.databaseService, token);
    if (!key) return null;
    // "sentAt" is a UTC timestamp without time zone
    const sentAt = key.sentAt.toISOString().replace('Z', '');
    return Prisma.sql`AND ("sentAt", "id") < (${sentAt}::timestamp(3), ${key.id})`;
  }

  /**
   * Search messages in a specific channel using PostgreSQL full-text search
   * via the GIN-indexed searchVector tsvector column. Newest first; the
   * `continuationToken` (from the previous page) pages it with a keyset on
   * (sentAt, id), so pages never overlap or skip rows.
   */
  async searchChannelMessages(
    channelId: string,
    query: string,
    limit = 50,
    continuationToken?: string,
  ) {
    if (!query || query.trim().length === 0) {
      return [];
    }

    this.logger.log(`Searching messages in channel ${channelId}`);

    const after = await this.searchPageFilter(continuationToken);
    if (!after) return [];

    const rawMessages = await this.databaseService.$queryRaw<{ id: string }[]>`
      SELECT "id" FROM "Message"
      WHERE "channelId" = ${channelId}
        AND "deletedAt" IS NULL
        AND "searchVector" @@ plainto_tsquery('english', ${query})
        ${after}
      ORDER BY "sentAt" DESC, "id" DESC
      LIMIT ${limit}
    `;

    if (rawMessages.length === 0) {
      return [];
    }

    const messageIds = rawMessages.map((m) => m.id);
    const messages = await this.databaseService.message.findMany({
      where: { id: { in: messageIds } },
      include: MESSAGE_INCLUDE_WITH_REPLY,
    });

    // Preserve the ORDER BY sentAt DESC from the raw query
    const messageMap = new Map(messages.map((m) => [m.id, m]));
    const ordered = messageIds
      .map((id) => messageMap.get(id))
      .filter(Boolean) as typeof messages;

    this.logger.log(`Found ${ordered.length} matching messages`);

    return ordered.map((m) => toMessageDto(m));
  }

  /**
   * Search messages in a specific direct message group using PostgreSQL full-text search
   * via the GIN-indexed searchVector tsvector column. Paged like the channel
   * variant, newest first.
   */
  async searchDirectMessages(
    directMessageGroupId: string,
    query: string,
    limit = 50,
    continuationToken?: string,
  ) {
    if (!query || query.trim().length === 0) {
      return [];
    }

    const after = await this.searchPageFilter(continuationToken);
    if (!after) return [];

    const rawMessages = await this.databaseService.$queryRaw<{ id: string }[]>`
      SELECT "id" FROM "Message"
      WHERE "directMessageGroupId" = ${directMessageGroupId}
        AND "deletedAt" IS NULL
        AND "searchVector" @@ plainto_tsquery('english', ${query})
        ${after}
      ORDER BY "sentAt" DESC, "id" DESC
      LIMIT ${limit}
    `;

    if (rawMessages.length === 0) {
      return [];
    }

    const messageIds = rawMessages.map((m) => m.id);
    const messages = await this.databaseService.message.findMany({
      where: { id: { in: messageIds } },
      include: MESSAGE_INCLUDE_WITH_REPLY,
    });

    // Preserve the ORDER BY sentAt DESC from the raw query
    const messageMap = new Map(messages.map((m) => [m.id, m]));
    const ordered = messageIds
      .map((id) => messageMap.get(id))
      .filter(Boolean) as typeof messages;

    return ordered.map((m) => toMessageDto(m));
  }

  /**
   * Search messages across all accessible channels in a community using PostgreSQL full-text search
   * via the GIN-indexed searchVector tsvector column. Paged like the channel
   * variant, newest first.
   */
  async searchCommunityMessages(
    communityId: string,
    userId: string,
    query: string,
    limit = 50,
    continuationToken?: string,
  ) {
    if (!query || query.trim().length === 0) {
      return [];
    }

    // Only the channels the user can see (ChannelAccessService)
    const visibleIds = await this.channelAccessService.visibleChannelIds(
      userId,
      communityId,
    );
    const accessibleChannels = await this.databaseService.channel.findMany({
      where: { communityId, id: { in: visibleIds } },
      select: { id: true, name: true },
    });

    const channelIds = accessibleChannels.map((c) => c.id);
    const channelMap = new Map(accessibleChannels.map((c) => [c.id, c.name]));

    if (channelIds.length === 0) {
      return [];
    }

    const after = await this.searchPageFilter(continuationToken);
    if (!after) return [];

    const rawMessages = await this.databaseService.$queryRaw<
      { id: string; channelId: string }[]
    >`
      SELECT "id", "channelId" FROM "Message"
      WHERE "channelId" = ANY(${channelIds})
        AND "deletedAt" IS NULL
        AND "searchVector" @@ plainto_tsquery('english', ${query})
        ${after}
      ORDER BY "sentAt" DESC, "id" DESC
      LIMIT ${limit}
    `;

    if (rawMessages.length === 0) {
      return [];
    }

    const messageIds = rawMessages.map((m) => m.id);
    const messages = await this.databaseService.message.findMany({
      where: { id: { in: messageIds } },
      include: MESSAGE_INCLUDE_WITH_REPLY,
    });

    // Preserve the ORDER BY sentAt DESC from the raw query
    const messageMap = new Map(messages.map((m) => [m.id, m]));
    const ordered = messageIds
      .map((id) => messageMap.get(id))
      .filter(Boolean) as typeof messages;

    return ordered.map((msg) => ({
      ...toMessageDto(msg),
      channelName: channelMap.get(msg.channelId ?? '') ?? 'Unknown',
    }));
  }
}
