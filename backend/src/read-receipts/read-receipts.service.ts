import {
  Injectable,
  Logger,
  BadRequestException,
  ForbiddenException,
  NotFoundException,
} from '@nestjs/common';
import { ChannelAccessService } from '@/roles/channel-access.service';
import { DatabaseService } from '@/database/database.service';
import { MarkAsReadDto } from './dto/mark-as-read.dto';
import { NotificationsService } from '@/notifications/notifications.service';
import { WebsocketService } from '@/websocket/websocket.service';
import { RoomName } from '@/common/utils/room-name.util';
import { isPrismaError } from '@/common/utils/prisma.utils';
import { ServerEvents } from '@semaphore-chat/shared';
import type { UserEntity } from '@/user/dto/user-response.dto';
import { Prisma, type ChannelType, type ReadReceipt } from '@prisma/client';
import type { ChannelReadPositionDto } from './dto/read-receipts-response.dto';

type ReadReceiptAuthor = Pick<
  UserEntity,
  'id' | 'username' | 'displayName' | 'avatarUrl'
>;

export interface UnreadCount {
  channelId?: string;
  directMessageGroupId?: string;
  /** Community of `channelId`; null for DM entries. */
  communityId?: string | null;
  /** The channel's type (TEXT or VOICE); absent for DM entries. */
  channelType?: ChannelType;
  unreadCount: number;
  mentionCount: number;
  lastReadMessageId?: string;
  lastReadAt?: Date;
}

/** Runs of the bulk watermark upsert when its newest message gets deleted. */
const ADVANCE_ATTEMPTS = 3;

/** Postgres foreign_key_violation, as a driver adapter reports it for raw SQL. */
function isRawForeignKeyViolation(error: unknown): boolean {
  if (!isPrismaError(error, 'P2010')) return false;
  const meta = error.meta as
    { driverAdapterError?: { cause?: { originalCode?: string } } } | undefined;
  return meta?.driverAdapterError?.cause?.originalCode === '23503';
}

/**
 * What can be unread for `userId`: top-level messages that are still there and
 * aren't their own. Webhook messages have no author.
 */
const countsAsUnread = (userId: string) => ({
  parentMessageId: null,
  deletedAt: null,
  OR: [{ authorId: null }, { authorId: { not: userId } }],
});

@Injectable()
export class ReadReceiptsService {
  private readonly logger = new Logger(ReadReceiptsService.name);

  constructor(
    private readonly databaseService: DatabaseService,
    private readonly channelAccessService: ChannelAccessService,
    private readonly notificationsService: NotificationsService,
    private readonly websocketService: WebsocketService,
  ) {}

  /**
   * Every per-context endpoint (REST and the MARK_AS_READ socket event) goes
   * through this: a channel needs view permission (ChannelAccessService;
   * missing and hidden channels get the same 404, so existence doesn't
   * leak), a DM group needs membership.
   */
  private async assertContextAccess(
    userId: string,
    channelId?: string,
    directMessageGroupId?: string,
  ): Promise<void> {
    if (channelId) {
      if (
        !(await this.channelAccessService.canViewChannel(userId, channelId))
      ) {
        throw new NotFoundException('Channel not found');
      }
      return;
    }
    if (directMessageGroupId) {
      const member =
        await this.databaseService.directMessageGroupMember.findFirst({
          where: { groupId: directMessageGroupId, userId },
          select: { id: true },
        });
      if (!member) {
        throw new ForbiddenException('You are not a member of this DM group');
      }
    }
  }

  /**
   * Mark messages as read up to a specific message ID
   * Creates or updates a read receipt for the user
   */
  /**
   * A user marking something read, on any transport: the receipt, the mentions
   * there, and telling the user's other sessions. In a DM it also tells the
   * group, for "seen by". Channels don't get that, for privacy.
   */
  async markReadAndAnnounce(user: ReadReceiptAuthor, dto: MarkAsReadDto) {
    const readReceipt = await this.markAsRead(user.id, dto);

    // Keeps mentionCount consistent with the receipt after a refetch or reconnect
    await this.notificationsService.markContextNotificationsAsRead(
      user.id,
      readReceipt,
    );

    const receiptPayload = {
      channelId: readReceipt.channelId,
      directMessageGroupId: readReceipt.directMessageGroupId,
      lastReadMessageId: readReceipt.lastReadMessageId,
      lastReadAt: readReceipt.lastReadAt.toISOString(),
    };
    this.websocketService.sendToRoom(
      RoomName.user(user.id),
      ServerEvents.READ_RECEIPT_UPDATED,
      receiptPayload,
    );

    if (readReceipt.directMessageGroupId) {
      this.websocketService.sendToRoom(
        RoomName.dmGroup(readReceipt.directMessageGroupId),
        ServerEvents.READ_RECEIPT_UPDATED,
        {
          ...receiptPayload,
          // So other clients can update "seen by" without refetching
          userId: user.id,
          username: user.username,
          displayName: user.displayName,
          avatarUrl: user.avatarUrl,
        },
      );
    }

    return readReceipt;
  }

  /**
   * Mark every channel of a community the user can see as read, up to its
   * newest message (thread replies excluded, as in unread counts). Same effects
   * as markReadAndAnnounce per channel, but set-based. Returns the positions
   * that moved; only those are announced.
   */
  async markCommunityReadAndAnnounce(
    userId: string,
    communityId: string,
  ): Promise<ChannelReadPositionDto[]> {
    const channelIds = await this.channelAccessService.visibleChannelIds(
      userId,
      communityId,
    );
    if (channelIds.length === 0) return [];

    const moved = await this.advanceToNewest(userId, channelIds);

    // Announced as soon as they're committed: a failure below mustn't leave the
    // other devices stale
    for (const position of moved) {
      this.websocketService.sendToRoom(
        RoomName.user(userId),
        ServerEvents.READ_RECEIPT_UPDATED,
        {
          channelId: position.channelId,
          directMessageGroupId: null,
          lastReadMessageId: position.lastReadMessageId,
          lastReadAt: position.lastReadAt.toISOString(),
        },
      );
    }

    // Channels without messages too: their notifications are read all the same
    await this.notificationsService.markChannelsNotificationsAsRead(
      userId,
      channelIds,
    );

    return moved;
  }

  /**
   * One upsert for all the channels, so a concurrent mark-read can't be undone:
   * the row is only updated if its watermark message is older than ours. A
   * watermark this statement can't see was committed after it started (a
   * receipt can't outlive its message, which cascades): the comparison is then
   * NULL and the row is left alone. That watermark's message may still be older
   * than ours; the row then stays there until the next mark.
   *
   * A newest message deleted while the statement waits fails the foreign key
   * check and with it every channel, so run it again: it then picks the next
   * newest.
   */
  private async advanceToNewest(
    userId: string,
    channelIds: string[],
  ): Promise<ChannelReadPositionDto[]> {
    for (let attempt = 1; ; attempt++) {
      try {
        return await this.upsertNewest(userId, channelIds);
      } catch (error) {
        if (attempt >= ADVANCE_ATTEMPTS || !isRawForeignKeyViolation(error)) {
          throw error;
        }
      }
    }
  }

  private async upsertNewest(
    userId: string,
    channelIds: string[],
  ): Promise<ChannelReadPositionDto[]> {
    return this.databaseService.$queryRaw<ChannelReadPositionDto[]>`
      INSERT INTO "ReadReceipt" AS r
        ("id", "userId", "channelId", "lastReadMessageId", "lastReadAt")
      SELECT gen_random_uuid(), ${userId}, c."id", newest."id", ${new Date()}
      FROM "Channel" c
      CROSS JOIN LATERAL (
        SELECT m."id" FROM "Message" m
        WHERE m."channelId" = c."id" AND m."parentMessageId" IS NULL
        ORDER BY m."sentAt" DESC
        LIMIT 1
      ) newest
      WHERE c."id" IN (${Prisma.join(channelIds)})
      -- One lock order for concurrent calls
      ORDER BY c."id"
      ON CONFLICT ("userId", "channelId") DO UPDATE
        SET "lastReadMessageId" = EXCLUDED."lastReadMessageId",
            "lastReadAt" = EXCLUDED."lastReadAt"
        WHERE (SELECT "sentAt" FROM "Message" WHERE "id" = r."lastReadMessageId")
            < (SELECT "sentAt" FROM "Message" WHERE "id" = EXCLUDED."lastReadMessageId")
      RETURNING "channelId", "lastReadMessageId", "lastReadAt"
    `;
  }

  async markAsRead(userId: string, markAsReadDto: MarkAsReadDto) {
    const { lastReadMessageId, channelId, directMessageGroupId } =
      markAsReadDto;

    // Validate that exactly one of channelId or directMessageGroupId is provided
    if (
      (!channelId && !directMessageGroupId) ||
      (channelId && directMessageGroupId)
    ) {
      throw new BadRequestException(
        'Must provide exactly one of channelId or directMessageGroupId',
      );
    }

    await this.assertContextAccess(userId, channelId, directMessageGroupId);

    // Verify the message exists and belongs to the specified channel/DM group
    const message = await this.databaseService.message.findUnique({
      where: { id: lastReadMessageId },
    });

    if (!message) {
      throw new BadRequestException('Message not found');
    }

    if (
      (channelId && message.channelId !== channelId) ||
      (directMessageGroupId &&
        message.directMessageGroupId !== directMessageGroupId)
    ) {
      throw new BadRequestException(
        'Message does not belong to the specified channel or DM group',
      );
    }

    // Guard against watermark regression: only advance, never go backwards
    const existingReceipt = await this.databaseService.readReceipt.findFirst({
      where: channelId
        ? { userId, channelId }
        : { userId, directMessageGroupId },
    });

    let readReceipt: ReadReceipt;
    if (existingReceipt) {
      readReceipt = await this.applyWatermark(
        existingReceipt,
        message.sentAt,
        lastReadMessageId,
      );
    } else {
      try {
        readReceipt = await this.databaseService.readReceipt.create({
          data: {
            userId,
            ...(channelId ? { channelId } : { directMessageGroupId }),
            lastReadMessageId,
            lastReadAt: new Date(),
          },
        });
      } catch (error) {
        if (!isPrismaError(error, 'P2002')) {
          throw error;
        }
        // A concurrent mark-read (e.g. the sender's fire-and-forget one) created
        // the receipt between our findFirst and create. Re-read it and apply the
        // same watermark rule instead of failing on the unique constraint.
        const racedReceipt = await this.databaseService.readReceipt.findFirst({
          where: channelId
            ? { userId, channelId }
            : { userId, directMessageGroupId },
        });
        if (!racedReceipt) {
          throw error;
        }
        readReceipt = await this.applyWatermark(
          racedReceipt,
          message.sentAt,
          lastReadMessageId,
        );
      }
    }

    this.logger.debug(
      `User ${userId} marked ${channelId || directMessageGroupId} as read up to message ${lastReadMessageId}`,
    );

    return readReceipt;
  }

  /**
   * Move a receipt's watermark to `lastReadMessageId`, but only forwards: if the
   * stored watermark message still exists and is at or after the incoming
   * message, keep the stored receipt (a deleted watermark message never blocks
   * the advance). Shared by the found-receipt and create-race paths.
   */
  private async applyWatermark(
    existingReceipt: ReadReceipt,
    incomingSentAt: Date,
    lastReadMessageId: string,
  ): Promise<ReadReceipt> {
    const currentWatermarkMessage =
      await this.databaseService.message.findUnique({
        where: { id: existingReceipt.lastReadMessageId },
        select: { sentAt: true },
      });

    if (
      currentWatermarkMessage &&
      currentWatermarkMessage.sentAt >= incomingSentAt
    ) {
      return existingReceipt;
    }

    try {
      return await this.databaseService.readReceipt.update({
        // Only if nobody moved it since it was read
        where: {
          id: existingReceipt.id,
          lastReadMessageId: existingReceipt.lastReadMessageId,
        },
        data: { lastReadMessageId, lastReadAt: new Date() },
      });
    } catch (error) {
      if (!isPrismaError(error, 'P2025')) throw error;
      const movedReceipt = await this.databaseService.readReceipt.findUnique({
        where: { id: existingReceipt.id },
      });
      if (!movedReceipt) throw error;
      return this.applyWatermark(
        movedReceipt,
        incomingSentAt,
        lastReadMessageId,
      );
    }
  }

  /**
   * Get the unread count for a specific channel or DM group
   */
  async getUnreadCount(
    userId: string,
    channelId?: string,
    directMessageGroupId?: string,
  ): Promise<UnreadCount> {
    // Validate that exactly one is provided
    if (
      (!channelId && !directMessageGroupId) ||
      (channelId && directMessageGroupId)
    ) {
      throw new BadRequestException(
        'Must provide exactly one of channelId or directMessageGroupId',
      );
    }

    await this.assertContextAccess(userId, channelId, directMessageGroupId);

    // Find the read receipt
    const readReceipt = await this.databaseService.readReceipt.findFirst({
      where: channelId
        ? { userId, channelId }
        : { userId, directMessageGroupId },
    });

    // Build notification type filter for mention counts
    const mentionTypes = directMessageGroupId
      ? (['USER_MENTION', 'SPECIAL_MENTION', 'DIRECT_MESSAGE'] as const)
      : (['USER_MENTION', 'SPECIAL_MENTION'] as const);

    const notificationWhere = {
      userId,
      read: false,
      dismissed: false,
      ...(channelId ? { channelId } : { directMessageGroupId }),
      type: { in: [...mentionTypes] },
    };

    // If no read receipt exists, all messages are unread
    if (!readReceipt) {
      const [unreadCount, mentionCount] = await Promise.all([
        this.databaseService.message.count({
          where: {
            ...(channelId ? { channelId } : { directMessageGroupId }),
            ...countsAsUnread(userId),
          },
        }),
        this.databaseService.notification.count({ where: notificationWhere }),
      ]);

      return {
        channelId,
        directMessageGroupId,
        unreadCount,
        mentionCount,
      };
    }

    // Find the last read message to get its timestamp
    const lastReadMessage = await this.databaseService.message.findUnique({
      where: { id: readReceipt.lastReadMessageId },
      select: { sentAt: true },
    });

    if (!lastReadMessage) {
      // If the last read message was deleted, treat all messages as unread
      const [unreadCount, mentionCount] = await Promise.all([
        this.databaseService.message.count({
          where: {
            ...(channelId ? { channelId } : { directMessageGroupId }),
            ...countsAsUnread(userId),
          },
        }),
        this.databaseService.notification.count({ where: notificationWhere }),
      ]);

      return {
        channelId,
        directMessageGroupId,
        unreadCount,
        mentionCount,
      };
    }

    // Count messages sent after the last read message
    const [unreadCount, mentionCount] = await Promise.all([
      this.databaseService.message.count({
        where: {
          ...(channelId ? { channelId } : { directMessageGroupId }),
          sentAt: { gt: lastReadMessage.sentAt },
          ...countsAsUnread(userId),
        },
      }),
      this.databaseService.notification.count({ where: notificationWhere }),
    ]);

    return {
      channelId,
      directMessageGroupId,
      unreadCount,
      mentionCount,
      lastReadMessageId: readReceipt.lastReadMessageId,
      lastReadAt: readReceipt.lastReadAt,
    };
  }

  /**
   * Get unread counts for all channels and DM groups the user has access to
   * Optimized to avoid N+1 queries by batching database operations
   */
  async getUnreadCounts(userId: string): Promise<UnreadCount[]> {
    // Get all read receipts for this user
    const readReceipts = await this.databaseService.readReceipt.findMany({
      where: { userId },
    });

    // Every channel the user can see, across their communities
    // (ChannelAccessService is the one visibility rule)
    const memberships = await this.databaseService.membership.findMany({
      where: { userId },
      select: { communityId: true },
    });
    const channelIds = await this.channelAccessService.visibleChannelIds(
      userId,
      memberships.map((m) => m.communityId),
    );

    // Channel -> community for the entries below: one lookup for every channel
    const channels =
      channelIds.length > 0
        ? await this.databaseService.channel.findMany({
            where: { id: { in: channelIds } },
            select: { id: true, communityId: true, type: true },
          })
        : [];
    const channelCommunities = new Map(
      channels.map((c) => [c.id, c.communityId]),
    );
    const channelTypes = new Map(channels.map((c) => [c.id, c.type]));

    // Get all DM groups the user is a member of
    const dmGroupMemberships =
      await this.databaseService.directMessageGroupMember.findMany({
        where: { userId },
        include: {
          group: true,
        },
      });

    // Build a list of all channel IDs and DM group IDs
    const dmGroupIds = dmGroupMemberships.map((dm) => dm.groupId);

    const unreadCounts: UnreadCount[] = [];

    // Batch fetch mention counts from notification table
    const [channelMentionCounts, dmMentionCounts] = await Promise.all([
      channelIds.length > 0
        ? this.databaseService.notification.groupBy({
            by: ['channelId'],
            where: {
              userId,
              read: false,
              dismissed: false,
              channelId: { in: channelIds },
              type: { in: ['USER_MENTION', 'SPECIAL_MENTION'] },
            },
            _count: { channelId: true },
          })
        : Promise.resolve([]),
      dmGroupIds.length > 0
        ? this.databaseService.notification.groupBy({
            by: ['directMessageGroupId'],
            where: {
              userId,
              read: false,
              dismissed: false,
              directMessageGroupId: { in: dmGroupIds },
              type: {
                in: ['USER_MENTION', 'SPECIAL_MENTION', 'DIRECT_MESSAGE'],
              },
            },
            _count: { directMessageGroupId: true },
          })
        : Promise.resolve([]),
    ]);

    const channelMentionMap = new Map<string, number>();
    for (const c of channelMentionCounts) {
      channelMentionMap.set(c.channelId!, c._count.channelId);
    }
    const dmMentionMap = new Map<string, number>();
    for (const c of dmMentionCounts) {
      dmMentionMap.set(c.directMessageGroupId!, c._count.directMessageGroupId);
    }

    // Batch fetch all last read message timestamps
    const lastReadMessageIds = readReceipts
      .map((r) => r.lastReadMessageId)
      .filter(Boolean);

    const lastReadMessages =
      lastReadMessageIds.length > 0
        ? await this.databaseService.message.findMany({
            where: { id: { in: lastReadMessageIds } },
            select: { id: true, sentAt: true },
          })
        : [];

    const lastReadMessageMap = new Map(
      lastReadMessages.map((m) => [m.id, m.sentAt]),
    );

    // Batch count all messages for channels/DMs without read receipts
    const channelsWithoutReceipt = channelIds.filter(
      (id) => !readReceipts.some((r) => r.channelId === id),
    );
    const dmGroupsWithoutReceipt = dmGroupIds.filter(
      (id) => !readReceipts.some((r) => r.directMessageGroupId === id),
    );

    // Parallel batch counting for channels and DMs without receipts
    const [channelCounts, dmGroupCounts] = await Promise.all([
      channelsWithoutReceipt.length > 0
        ? this.databaseService.message.groupBy({
            by: ['channelId'],
            where: {
              channelId: { in: channelsWithoutReceipt },
              ...countsAsUnread(userId),
            },
            _count: { channelId: true },
          })
        : Promise.resolve([]),
      dmGroupsWithoutReceipt.length > 0
        ? this.databaseService.message.groupBy({
            by: ['directMessageGroupId'],
            where: {
              directMessageGroupId: { in: dmGroupsWithoutReceipt },
              ...countsAsUnread(userId),
            },
            _count: { directMessageGroupId: true },
          })
        : Promise.resolve([]),
    ]);

    // Add entries for channels/DMs without read receipts that have something:
    // messages, or a mention (in a thread, say) with nothing else unread
    const channelCountMap = new Map<string, number>();
    for (const c of channelCounts) {
      channelCountMap.set(c.channelId!, c._count.channelId);
    }
    for (const channelId of channelsWithoutReceipt) {
      const unreadCount = channelCountMap.get(channelId) ?? 0;
      const mentionCount = channelMentionMap.get(channelId) ?? 0;
      if (unreadCount === 0 && mentionCount === 0) continue;
      unreadCounts.push({
        channelId,
        communityId: channelCommunities.get(channelId) ?? null,
        channelType: channelTypes.get(channelId),
        unreadCount,
        mentionCount,
      });
    }
    const dmCountMap = new Map<string, number>();
    for (const c of dmGroupCounts) {
      dmCountMap.set(c.directMessageGroupId!, c._count.directMessageGroupId);
    }
    for (const directMessageGroupId of dmGroupsWithoutReceipt) {
      const unreadCount = dmCountMap.get(directMessageGroupId) ?? 0;
      const mentionCount = dmMentionMap.get(directMessageGroupId) ?? 0;
      if (unreadCount === 0 && mentionCount === 0) continue;
      unreadCounts.push({
        directMessageGroupId,
        communityId: null,
        unreadCount,
        mentionCount,
      });
    }

    // Process channels with read receipts
    // Only receipts of channels the user can still see
    const visibleChannels = new Set(channelIds);
    const channelReceipts = readReceipts.filter(
      (r) => r.channelId && visibleChannels.has(r.channelId),
    );
    const channelReceiptsWithTimestamp: Array<{
      channelId: string;
      lastReadMessageId: string;
      lastReadAt: Date;
      lastReadAtDate: Date;
    }> = [];
    const channelReceiptsWithoutTimestamp: string[] = [];

    for (const receipt of channelReceipts) {
      const lastReadAt = lastReadMessageMap.get(receipt.lastReadMessageId);
      if (lastReadAt) {
        channelReceiptsWithTimestamp.push({
          channelId: receipt.channelId!,
          lastReadMessageId: receipt.lastReadMessageId,
          lastReadAt: receipt.lastReadAt,
          lastReadAtDate: lastReadAt,
        });
      } else {
        channelReceiptsWithoutTimestamp.push(receipt.channelId!);
      }
    }

    // Batch: channels where last read message was deleted — count all messages
    if (channelReceiptsWithoutTimestamp.length > 0) {
      const counts = await this.databaseService.message.groupBy({
        by: ['channelId'],
        where: {
          channelId: { in: channelReceiptsWithoutTimestamp },
          ...countsAsUnread(userId),
        },
        _count: { channelId: true },
      });
      const countMap = new Map(
        counts.map((c) => [c.channelId!, c._count.channelId]),
      );
      for (const channelId of channelReceiptsWithoutTimestamp) {
        unreadCounts.push({
          channelId,
          communityId: channelCommunities.get(channelId) ?? null,
          channelType: channelTypes.get(channelId),
          unreadCount: countMap.get(channelId) ?? 0,
          mentionCount: channelMentionMap.get(channelId) ?? 0,
        });
      }
    }

    // Parallel: channels with valid timestamps — each has different sentAt threshold
    if (channelReceiptsWithTimestamp.length > 0) {
      const results = await Promise.all(
        channelReceiptsWithTimestamp.map(async (receipt) => {
          const count = await this.databaseService.message.count({
            where: {
              channelId: receipt.channelId,
              sentAt: { gt: receipt.lastReadAtDate },
              ...countsAsUnread(userId),
            },
          });
          return {
            channelId: receipt.channelId,
            communityId: channelCommunities.get(receipt.channelId) ?? null,
            channelType: channelTypes.get(receipt.channelId),
            unreadCount: count,
            mentionCount: channelMentionMap.get(receipt.channelId) ?? 0,
            lastReadMessageId: receipt.lastReadMessageId,
            lastReadAt: receipt.lastReadAt,
          };
        }),
      );
      unreadCounts.push(...results);
    }

    // Process DM groups with read receipts
    // Only receipts of groups the user is still in
    const currentDmGroups = new Set(dmGroupIds);
    const dmReceipts = readReceipts.filter(
      (r) =>
        r.directMessageGroupId && currentDmGroups.has(r.directMessageGroupId),
    );
    const dmReceiptsWithTimestamp: Array<{
      directMessageGroupId: string;
      lastReadMessageId: string;
      lastReadAt: Date;
      lastReadAtDate: Date;
    }> = [];
    const dmReceiptsWithoutTimestamp: string[] = [];

    for (const receipt of dmReceipts) {
      const lastReadAt = lastReadMessageMap.get(receipt.lastReadMessageId);
      if (lastReadAt) {
        dmReceiptsWithTimestamp.push({
          directMessageGroupId: receipt.directMessageGroupId!,
          lastReadMessageId: receipt.lastReadMessageId,
          lastReadAt: receipt.lastReadAt,
          lastReadAtDate: lastReadAt,
        });
      } else {
        dmReceiptsWithoutTimestamp.push(receipt.directMessageGroupId!);
      }
    }

    // Batch: DM groups where last read message was deleted — count all messages
    if (dmReceiptsWithoutTimestamp.length > 0) {
      const counts = await this.databaseService.message.groupBy({
        by: ['directMessageGroupId'],
        where: {
          directMessageGroupId: { in: dmReceiptsWithoutTimestamp },
          ...countsAsUnread(userId),
        },
        _count: { directMessageGroupId: true },
      });
      const countMap = new Map(
        counts.map((c) => [
          c.directMessageGroupId!,
          c._count.directMessageGroupId,
        ]),
      );
      for (const dmGroupId of dmReceiptsWithoutTimestamp) {
        unreadCounts.push({
          directMessageGroupId: dmGroupId,
          communityId: null,
          unreadCount: countMap.get(dmGroupId) ?? 0,
          mentionCount: dmMentionMap.get(dmGroupId) ?? 0,
        });
      }
    }

    // Parallel: DM groups with valid timestamps
    if (dmReceiptsWithTimestamp.length > 0) {
      const results = await Promise.all(
        dmReceiptsWithTimestamp.map(async (receipt) => {
          const count = await this.databaseService.message.count({
            where: {
              directMessageGroupId: receipt.directMessageGroupId,
              sentAt: { gt: receipt.lastReadAtDate },
              ...countsAsUnread(userId),
            },
          });
          return {
            directMessageGroupId: receipt.directMessageGroupId,
            communityId: null,
            unreadCount: count,
            mentionCount: dmMentionMap.get(receipt.directMessageGroupId) ?? 0,
            lastReadMessageId: receipt.lastReadMessageId,
            lastReadAt: receipt.lastReadAt,
          };
        }),
      );
      unreadCounts.push(...results);
    }

    return unreadCounts;
  }

  /**
   * Get the last read message ID for a specific channel or DM group
   */
  async getLastReadMessageId(
    userId: string,
    channelId?: string,
    directMessageGroupId?: string,
  ): Promise<string | null> {
    if (
      (!channelId && !directMessageGroupId) ||
      (channelId && directMessageGroupId)
    ) {
      throw new BadRequestException(
        'Must provide exactly one of channelId or directMessageGroupId',
      );
    }

    await this.assertContextAccess(userId, channelId, directMessageGroupId);

    const readReceipt = await this.databaseService.readReceipt.findFirst({
      where: channelId
        ? { userId, channelId }
        : { userId, directMessageGroupId },
    });

    return readReceipt?.lastReadMessageId || null;
  }

  /**
   * Get peer read watermarks for a DM group.
   * Returns all other members' lastReadAt timestamps (excludes the requesting user).
   */
  async getDmPeerReads(
    userId: string,
    directMessageGroupId: string,
  ): Promise<{ userId: string; lastReadAt: Date }[]> {
    const membership =
      await this.databaseService.directMessageGroupMember.findFirst({
        where: { groupId: directMessageGroupId, userId },
      });
    if (!membership) {
      throw new ForbiddenException('You are not a member of this DM group');
    }

    return this.databaseService.readReceipt.findMany({
      where: { directMessageGroupId, userId: { not: userId } },
      select: { userId: true, lastReadAt: true },
    });
  }

  /**
   * Get all users who have read a specific message
   * A message is considered "read" if the user's lastReadAt >= message.sentAt
   */
  async getMessageReaders(
    messageId: string,
    channelId: string | undefined,
    directMessageGroupId: string | undefined,
    requesterId: string,
  ) {
    if (
      (!channelId && !directMessageGroupId) ||
      (channelId && directMessageGroupId)
    ) {
      throw new BadRequestException(
        'Must provide exactly one of channelId or directMessageGroupId',
      );
    }

    await this.assertContextAccess(
      requesterId,
      channelId,
      directMessageGroupId,
    );
    const excludeUserId = requesterId;

    // Get the message to know its timestamp
    const message = await this.databaseService.message.findUnique({
      where: { id: messageId },
      select: { sentAt: true, channelId: true, directMessageGroupId: true },
    });

    if (!message) {
      throw new BadRequestException('Message not found');
    }

    // Verify the message belongs to the specified context
    if (
      (channelId && message.channelId !== channelId) ||
      (directMessageGroupId &&
        message.directMessageGroupId !== directMessageGroupId)
    ) {
      throw new BadRequestException(
        'Message does not belong to the specified channel or DM group',
      );
    }

    // Find all read receipts where:
    // 1. The receipt is for the same channel/DM
    // 2. The lastReadAt is >= message.sentAt (meaning they've read past this message)
    const readReceipts = await this.databaseService.readReceipt.findMany({
      where: {
        ...(channelId ? { channelId } : { directMessageGroupId }),
        lastReadAt: { gte: message.sentAt },
      },
      include: {
        user: {
          select: {
            id: true,
            username: true,
            displayName: true,
            avatarUrl: true,
          },
        },
      },
    });

    return readReceipts
      .filter((r) => r.user !== null)
      .filter((r) => !excludeUserId || r.user!.id !== excludeUserId)
      .map((r) => ({
        userId: r.user!.id,
        username: r.user!.username,
        displayName: r.user!.displayName,
        avatarUrl: r.user!.avatarUrl,
        readAt: r.lastReadAt,
      }));
  }
}
