import { SpanColumns, toRowSpans } from '@/messages/message.mapper';
import {
  BadRequestException,
  Injectable,
  Logger,
  NotFoundException,
  ForbiddenException,
} from '@nestjs/common';
import { EventEmitter2 } from '@nestjs/event-emitter';
import { DatabaseService } from '@/database/database.service';
import { CreateDmGroupDto } from './dto/create-dm-group.dto';
import { AddMembersDto } from './dto/add-members.dto';
import {
  DmGroupLastMessageDto,
  DmGroupMemberDto,
  DmGroupResponseDto,
} from './dto/dm-group-response.dto';
import { SealedMessagesPageDto } from './dto/sealed-messages.dto';
import { RoomEvents } from '@/rooms/room-subscription.events';
import { isBlockedWithAny } from '@/common/utils/user-block.utils';
import {
  MAX_DM_GROUP_MEMBERS,
  MAX_SEALED_PAGE,
  MAX_SEALED_PAGE_BYTES,
} from './direct-messages.constants';
import { lastDmMessageIdsQuery } from './last-message.query';
import { sealedPageQuery, SealedPageRow } from './sealed-page.query';
import {
  encodePageToken,
  readPageToken,
} from '@/common/utils/page-token.utils';
import { clampLimit } from '@/common/utils/clamp-limit.util';

function toDmMember(member: DmGroupMemberDto): DmGroupMemberDto {
  return {
    id: member.id,
    userId: member.userId,
    joinedAt: member.joinedAt,
    user: member.user,
  };
}

function toDmLastMessage(message: {
  id: string;
  authorId: string | null;
  spans: SpanColumns[];
  sealedRevision: number | null;
  sealed?: Uint8Array | null;
  deletedAt?: Date | null;
  sentAt: Date;
}): DmGroupLastMessageDto {
  return {
    id: message.id,
    authorId: message.authorId,
    spans: toRowSpans(message),
    sentAt: message.sentAt,
    ...(message.sealed && !message.deletedAt
      ? {
          sealed: Buffer.from(message.sealed).toString('base64url'),
          revision: message.sealedRevision ?? 0,
        }
      : {}),
  };
}

@Injectable()
export class DirectMessagesService {
  private readonly logger = new Logger(DirectMessagesService.name);

  constructor(
    private readonly databaseService: DatabaseService,
    private readonly eventEmitter: EventEmitter2,
  ) {}

  async findUserDmGroups(userId: string): Promise<DmGroupResponseDto[]> {
    // Step 1: Get user's DM group memberships (just group IDs)
    const memberships =
      await this.databaseService.directMessageGroupMember.findMany({
        where: { userId },
        select: { groupId: true },
      });

    if (memberships.length === 0) {
      return [];
    }

    const groupIds = memberships.map((m) => m.groupId);

    // Step 2: Batch queries in parallel for better performance
    const [groups, allMembers, lastMessages] = await Promise.all([
      // Fetch all groups
      this.databaseService.directMessageGroup.findMany({
        where: { id: { in: groupIds } },
        orderBy: { createdAt: 'desc' },
      }),
      // Fetch all members for all groups with user data
      this.databaseService.directMessageGroupMember.findMany({
        where: { groupId: { in: groupIds } },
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
      }),
      this.findLastMessages(groupIds),
    ]);

    // Step 3: Build lookup maps for efficient assembly
    const membersByGroupId = new Map<string, typeof allMembers>();
    for (const member of allMembers) {
      const existing = membersByGroupId.get(member.groupId) || [];
      existing.push(member);
      membersByGroupId.set(member.groupId, existing);
    }

    const lastMessageByGroupId = new Map(
      lastMessages.map((m) => [m.directMessageGroupId, m]),
    );

    // Step 4: Assemble and sort by most recent activity
    const result = groups.map((group) => {
      const lastMessage = lastMessageByGroupId.get(group.id) || null;
      return {
        id: group.id,
        name: group.name,
        isGroup: group.isGroup,
        createdAt: group.createdAt,
        members: (membersByGroupId.get(group.id) || []).map(toDmMember),
        lastMessage: lastMessage ? toDmLastMessage(lastMessage) : null,
      };
    });

    const activityTime = new Map<string, number>();
    for (const group of result) {
      activityTime.set(
        group.id,
        group.lastMessage
          ? new Date(group.lastMessage.sentAt).getTime()
          : group.createdAt.getTime(),
      );
    }

    result.sort(
      (a, b) => (activityTime.get(b.id) ?? 0) - (activityTime.get(a.id) ?? 0),
    );

    return result;
  }

  /** The newest message of each DM that has one. */
  private async findLastMessages(groupIds: string[]) {
    const ids = await this.databaseService.$queryRaw<{ id: string }[]>(
      lastDmMessageIdsQuery(groupIds),
    );

    return this.databaseService.message.findMany({
      where: { id: { in: ids.map((m) => m.id) } },
      select: {
        id: true,
        authorId: true,
        spans: true,
        sealed: true,
        sealedRevision: true,
        deletedAt: true,
        sentAt: true,
        directMessageGroupId: true,
      },
    });
  }

  /**
   * A DM's sealed messages, newest first, for the app's own search. At most
   * `limit` (500) and 1 MiB of sealed bytes a page; a page always has at
   * least one message when there is one.
   */
  async findSealedMessages(
    dmId: string,
    userId: string,
    before?: string,
    limit: number = MAX_SEALED_PAGE,
  ): Promise<SealedMessagesPageDto> {
    const member =
      await this.databaseService.directMessageGroupMember.findFirst({
        where: { groupId: dmId, userId },
        select: { id: true },
      });
    if (!member) {
      throw new ForbiddenException('You are not a member of this DM group');
    }

    const pageSize = clampLimit(limit, MAX_SEALED_PAGE);
    const key = before
      ? await readPageToken(this.databaseService, before)
      : undefined;
    if (key === null) return { messages: [] };

    // Ids and sizes first: the bytes are read only of what fits the page
    const found = await this.databaseService.$queryRaw<SealedPageRow[]>(
      sealedPageQuery(dmId, key, pageSize),
    );
    let totalBytes = 0;
    let fits = 0;
    for (const { size } of found) {
      if (fits > 0 && totalBytes + size > MAX_SEALED_PAGE_BYTES) break;
      totalBytes += size;
      fits++;
    }
    const picked = found.slice(0, fits);
    const last = picked.at(-1);
    if (!last) return { messages: [] };

    const rows = await this.databaseService.message.findMany({
      where: {
        id: { in: picked.map((row) => row.id) },
        sealed: { not: null },
        deletedAt: null,
      },
      orderBy: [{ sentAt: 'desc' }, { id: 'desc' }],
      select: {
        id: true,
        authorId: true,
        sentAt: true,
        editedAt: true,
        sealed: true,
        sealedRevision: true,
        replyToId: true,
      },
    });

    const messages: SealedMessagesPageDto['messages'] = [];
    for (const row of rows) {
      if (!row.sealed || row.sealedRevision === null) continue;
      messages.push({
        id: row.id,
        authorId: row.authorId,
        sentAt: row.sentAt.toISOString(),
        editedAt: row.editedAt ? row.editedAt.toISOString() : null,
        sealed: Buffer.from(row.sealed).toString('base64url'),
        revision: row.sealedRevision,
        replyToId: row.replyToId,
      });
    }

    const hasMore = found.length === pageSize || picked.length < found.length;
    return {
      messages,
      ...(hasMore
        ? {
            continuationToken: encodePageToken({
              sentAt: last.sentAt,
              id: last.id,
            }),
          }
        : {}),
    };
  }

  async createDmGroup(
    createDmGroupDto: CreateDmGroupDto,
    creatorId: string,
  ): Promise<DmGroupResponseDto> {
    // Include the creator in the user list if not already present
    const allUserIds = Array.from(
      new Set([creatorId, ...createDmGroupDto.userIds]),
    );

    // A block in either direction stops opening a DM between the two
    await this.assertNoBlocks(
      creatorId,
      allUserIds.filter((id) => id !== creatorId),
    );

    // Determine if it's a group (more than 2 users) or 1:1 DM
    const isGroup = createDmGroupDto.isGroup ?? allUserIds.length > 2;

    // For 1:1 DMs, check if one already exists
    if (!isGroup && allUserIds.length === 2) {
      const existingDm = await this.findExisting1on1Dm(
        allUserIds[0],
        allUserIds[1],
      );
      if (existingDm) {
        return this.formatDmGroupResponse(existingDm);
      }
    }

    // Create the DM group
    const dmGroup = await this.databaseService.directMessageGroup.create({
      data: {
        name: createDmGroupDto.name,
        isGroup,
        members: {
          create: allUserIds.map((userId) => ({
            userId,
          })),
        },
      },
      include: {
        members: {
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
        },
        messages: {
          take: 1,
          orderBy: { sentAt: 'desc' },
          select: {
            id: true,
            authorId: true,
            spans: true,
            sealed: true,
            sealedRevision: true,
            deletedAt: true,
            sentAt: true,
          },
        },
      },
    });

    // Emit domain event — the RoomSubscriptionHandler will join all members
    this.eventEmitter.emit(RoomEvents.DM_GROUP_CREATED, {
      groupId: dmGroup.id,
      memberIds: allUserIds,
    });

    return this.formatDmGroupResponse(dmGroup);
  }

  async findDmGroup(
    groupId: string,
    userId: string,
  ): Promise<DmGroupResponseDto> {
    // Verify user is a member of this DM group
    const membership =
      await this.databaseService.directMessageGroupMember.findFirst({
        where: {
          groupId,
          userId,
        },
      });

    if (!membership) {
      throw new ForbiddenException('You are not a member of this DM group');
    }

    const dmGroup = await this.databaseService.directMessageGroup.findUnique({
      where: { id: groupId },
      include: {
        members: {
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
        },
        messages: {
          take: 1,
          orderBy: { sentAt: 'desc' },
          select: {
            id: true,
            authorId: true,
            spans: true,
            sealed: true,
            sealedRevision: true,
            deletedAt: true,
            sentAt: true,
          },
        },
      },
    });

    if (!dmGroup) {
      throw new NotFoundException('DM group not found');
    }

    return this.formatDmGroupResponse(dmGroup);
  }

  async addMembers(
    groupId: string,
    addMembersDto: AddMembersDto,
    userId: string,
  ): Promise<DmGroupResponseDto> {
    // Verify user is a member and the group is a group chat (not 1:1 DM)
    const dmGroup = await this.databaseService.directMessageGroup.findFirst({
      where: { id: groupId },
      include: {
        members: {
          select: { userId: true },
        },
      },
    });

    if (
      !dmGroup ||
      !dmGroup.members.some((member) => member.userId === userId)
    ) {
      throw new ForbiddenException('You are not a member of this DM group');
    }

    if (!dmGroup.isGroup) {
      throw new ForbiddenException('Cannot add members to a 1:1 DM');
    }

    // The total includes the caller and anyone already in the group; repeats
    // of existing members do not grow it.
    const memberIds = new Set(dmGroup.members.map((member) => member.userId));
    const newMemberIds = new Set(
      addMembersDto.userIds.filter((id) => !memberIds.has(id)),
    );
    if (memberIds.size + newMemberIds.size > MAX_DM_GROUP_MEMBERS) {
      throw new BadRequestException(
        `A group chat can have at most ${MAX_DM_GROUP_MEMBERS} members`,
      );
    }

    // Nobody adds someone who blocked them, or whom they blocked
    await this.assertNoBlocks(userId, addMembersDto.userIds);

    // An id that names no user is reported and left out; the rest are added
    const users = await this.databaseService.user.findMany({
      where: { id: { in: addMembersDto.userIds } },
      select: { id: true },
    });
    const existing = new Set(users.map((user) => user.id));

    // Add new members (check for duplicates manually to avoid errors)
    const added: string[] = [];
    try {
      for (const newUserId of addMembersDto.userIds) {
        if (!existing.has(newUserId)) {
          this.logger.warn(`User ${newUserId} does not exist; not added`);
          continue;
        }
        try {
          await this.databaseService.directMessageGroupMember.create({
            data: {
              groupId,
              userId: newUserId,
            },
          });
        } catch (error) {
          // A repeated add is not an error
          if ((error as { code?: string }).code !== 'P2002') throw error;
          this.logger.warn(
            `User ${newUserId} is already a member of group ${groupId}`,
          );
        }
        added.push(newUserId);
      }
    } finally {
      // Emit domain event — the RoomSubscriptionHandler will join new members
      if (added.length) {
        this.eventEmitter.emit(RoomEvents.DM_GROUP_MEMBER_ADDED, {
          groupId,
          userIds: added,
        });
      }
    }

    return this.findDmGroup(groupId, userId);
  }

  async leaveDmGroup(groupId: string, userId: string): Promise<void> {
    await this.databaseService.directMessageGroupMember.delete({
      where: {
        groupId_userId: {
          groupId,
          userId,
        },
      },
    });

    // Thread subscriptions in the group end with the membership
    await this.databaseService.threadSubscriber.deleteMany({
      where: { userId, parentMessage: { directMessageGroupId: groupId } },
    });

    // Emit domain event — the RoomSubscriptionHandler will remove sockets
    this.eventEmitter.emit(RoomEvents.DM_GROUP_MEMBER_LEFT, {
      groupId,
      userId,
    });
  }

  private async assertNoBlocks(userId: string, others: string[]) {
    if (await isBlockedWithAny(this.databaseService, userId, others)) {
      throw new ForbiddenException('You cannot start a conversation with them');
    }
  }

  /**
   * The 1:1 DM of exactly these two users. A group one of them left, or that
   * lost a deleted account, is not it: `every` and `none` alone also match
   * those, which would hand the group to someone who isn't in it.
   */
  private async findExisting1on1Dm(userId1: string, userId2: string) {
    return this.databaseService.directMessageGroup.findFirst({
      where: {
        isGroup: false,
        AND: [
          { members: { some: { userId: userId1 } } },
          { members: { some: { userId: userId2 } } },
          { members: { none: { userId: { notIn: [userId1, userId2] } } } },
        ],
      },
      include: {
        members: {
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
        },
        messages: {
          take: 1,
          orderBy: { sentAt: 'desc' },
          select: {
            id: true,
            authorId: true,
            spans: true,
            sealed: true,
            sealedRevision: true,
            deletedAt: true,
            sentAt: true,
          },
        },
      },
    });
  }

  private formatDmGroupResponse(dmGroup: {
    id: string;
    name: string | null;
    isGroup: boolean;
    createdAt: Date;
    members: {
      id: string;
      userId: string;
      joinedAt: Date;
      user: {
        id: string;
        username: string;
        displayName: string | null;
        avatarUrl: string | null;
      };
    }[];
    messages: {
      id: string;
      authorId: string | null;
      // Prisma relation (MessageSpan[]), not the shared `Span[]` DTO shape —
      // SpanDto already models Prisma's nullable-column convention (see
      // DmGroupLastMessageDto, which this feeds directly).
      spans: SpanColumns[];
      sealedRevision: number | null;
      sealed?: Uint8Array | null;
      deletedAt?: Date | null;
      sentAt: Date;
    }[];
  }): DmGroupResponseDto {
    return {
      id: dmGroup.id,
      name: dmGroup.name,
      isGroup: dmGroup.isGroup,
      createdAt: dmGroup.createdAt,
      members: dmGroup.members.map(toDmMember),
      lastMessage: dmGroup.messages[0]
        ? toDmLastMessage(dmGroup.messages[0])
        : null,
    };
  }
}
