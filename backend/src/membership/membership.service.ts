import {
  Injectable,
  Logger,
  NotFoundException,
  ConflictException,
  ForbiddenException,
} from '@nestjs/common';
import { EventEmitter2 } from '@nestjs/event-emitter';
import { CreateMembershipDto } from './dto/create-membership.dto';
import {
  MembershipResponseDto,
  PaginatedMembershipsResponseDto,
} from './dto/membership-response.dto';
import { OnlineMembersDto } from './dto/online-members.dto';
import { compareOnline, OnlineCandidate } from './online-order.util';
import { PresenceService } from '@/presence/presence.service';
import { UserEntity } from '@/user/dto/user-response.dto';
import { InstanceRole, ModerationAction, Prisma } from '@prisma/client';
import { ServerEvents } from '@semaphore-chat/shared';
import { DatabaseService } from '@/database/database.service';
import { CommunityService } from '@/community/community.service';
import { CommunityRolesService } from '@/roles/community-roles.service';
import { isPrismaError } from '@/common/utils/prisma.utils';
import { isBlockedWithAny } from '@/common/utils/user-block.utils';
import { PUBLIC_USER_SELECT } from '@/common/constants/user-select.constant';
import { RoomEvents } from '@/rooms/room-subscription.events';
import {
  EpochBump,
  PermissionsCacheService,
} from '@/roles/permissions-cache.service';
import { PermissionsService } from '@/roles/permissions.service';
import { ChannelAccessService } from '@/roles/channel-access.service';
import { RoleDto } from '@/roles/dto/user-roles-response.dto';
import { WebsocketService } from '@/websocket/websocket.service';
import { InviteService } from '@/invite/invite.service';
import { CustomLinkService } from '@/invite/custom-link.service';
import {
  AcceptInviteResponseDto,
  InviteCommunityDto,
  SkippedInviteCommunityDto,
} from '@/invite/dto/accept-invite-response.dto';
import { RoomName } from '@/common/utils/room-name.util';
import { clampLimit } from '@/common/utils/clamp-limit.util';
import { removeCommunityMemberData } from './member-removal.util';
import {
  afterMemberPageKey,
  encodeMemberPageToken,
  readMemberPageToken,
} from './member-page-token.util';
import {
  lockCommunityShared,
  lockUserForMembership,
  lockMembershipForRemoval,
} from '@/channels/channel-lock.util';
import { activeBan } from '@/invite/invite-lifecycle.util';
import { toRoleDto } from '@/roles/role.mapper';

@Injectable()
export class MembershipService {
  private readonly logger = new Logger(MembershipService.name);

  static readonly MAX_SEARCH_LIMIT = 50;
  static readonly MAX_ONLINE_MEMBERS = 1000;
  /** Longest id list given to one query */
  private static readonly ID_CHUNK = 10_000;

  constructor(
    private readonly databaseService: DatabaseService,
    private readonly communityService: CommunityService,
    private readonly communityRolesService: CommunityRolesService,
    private readonly eventEmitter: EventEmitter2,
    private readonly permissionsCacheService: PermissionsCacheService,
    private readonly permissionsService: PermissionsService,
    private readonly websocketService: WebsocketService,
    private readonly inviteService: InviteService,
    private readonly customLinkService: CustomLinkService,
    private readonly channelAccessService: ChannelAccessService,
    private readonly presenceService: PresenceService,
  ) {}

  /**
   * `actorId`: the member adding someone else (POST /membership). A block in
   * either direction between the two refuses it.
   */
  async create(
    createMembershipDto: CreateMembershipDto,
    actorId?: string,
  ): Promise<MembershipResponseDto> {
    const { userId, communityId } = createMembershipDto;

    try {
      // Check if community exists
      await this.databaseService.community.findUniqueOrThrow({
        where: { id: communityId },
      });

      // Check if user exists (existence check only — avoid fetching sensitive fields)
      await this.databaseService.user.findUniqueOrThrow({
        where: { id: userId },
        select: { id: true },
      });

      // Check if membership already exists
      const existingMembership =
        await this.databaseService.membership.findUnique({
          where: {
            userId_communityId: {
              userId,
              communityId,
            },
          },
        });

      if (existingMembership) {
        throw new ConflictException(
          'User is already a member of this community',
        );
      }

      if (
        actorId &&
        actorId !== userId &&
        (await isBlockedWithAny(this.databaseService, actorId, [userId]))
      ) {
        throw new ForbiddenException('You cannot add this user');
      }

      // Check if user is banned from this community
      const ban = await this.databaseService.communityBan.findUnique({
        where: {
          communityId_userId: { communityId, userId },
        },
      });

      if (ban && ban.active) {
        // Check if ban has expired
        if (!ban.expiresAt || ban.expiresAt > new Date()) {
          throw new ForbiddenException('You are banned from this community');
        }
        // Auto-expire the ban if it has expired
        // Only if still expired: the ban may have been renewed meanwhile
        await this.databaseService.communityBan.updateMany({
          where: { id: ban.id, expiresAt: { lt: new Date() } },
          data: { active: false },
        });
      }

      // A failed lookup or creation fails the join, as at sign-up
      let memberRole =
        await this.communityRolesService.getCommunityMemberRole(communityId);

      // If Member role doesn't exist for this community, create it
      if (!memberRole) {
        this.logger.log(
          `Member role not found for community ${communityId}, creating it...`,
        );
        await this.communityRolesService.createMemberRoleForCommunity(
          communityId,
        );
        memberRole =
          await this.communityRolesService.getCommunityMemberRole(communityId);
      }
      if (!memberRole) {
        this.logger.error(
          `Failed to create or find member role for community ${communityId}`,
        );
      }

      // The membership and its role commit together. A failed assignment fails
      // the join: Postgres has aborted the transaction by then.
      const pendingBumps: EpochBump[] = [];
      const membership = await this.databaseService.$transaction(async (tx) => {
        if (!(await lockCommunityShared(tx, communityId))) {
          throw new NotFoundException('User or community not found');
        }
        // Check the ban again, under the lock a ban takes: one committed since
        // the check above must still keep the user out
        await lockUserForMembership(tx, userId);
        const current = await tx.communityBan.findUnique({
          where: { communityId_userId: { communityId, userId } },
          select: { active: true, expiresAt: true },
        });
        if (
          current?.active &&
          (!current.expiresAt || current.expiresAt > new Date())
        ) {
          throw new ForbiddenException('You are banned from this community');
        }

        const created = await tx.membership.create({
          data: { userId, communityId },
        });
        if (memberRole) {
          await this.communityRolesService.assignUserToCommunityRole(
            userId,
            communityId,
            memberRole.id,
            tx,
            pendingBumps,
            // A role row left over from an earlier membership is kept
            { skipExisting: true },
          );
        }
        return created;
      });
      await this.permissionsCacheService.executeBumps(pendingBumps);
      if (memberRole) {
        this.eventEmitter.emit(RoomEvents.ROLE_ASSIGNED, {
          communityId,
          userId,
          roleId: memberRole.id,
          roleName: memberRole.name,
          joined: true,
        });
      }

      // Add user to the general channel of the community
      try {
        await this.communityService.addMemberToGeneralChannel(
          communityId,
          userId,
        );
      } catch (error) {
        this.logger.warn(
          `Failed to add user ${userId} to general channel in community ${communityId}`,
          error,
        );
        // Don't fail the membership creation for this
      }

      // Emit domain event — the RoomSubscriptionHandler will join sockets
      // and notify the user's UI
      this.eventEmitter.emit(RoomEvents.MEMBERSHIP_CREATED, {
        userId,
        communityId,
      });

      return new MembershipResponseDto(membership);
    } catch (error) {
      if (error instanceof ConflictException) {
        throw error;
      }
      this.logger.error('Error creating membership', error);

      if (isPrismaError(error, 'P2002')) {
        throw new ConflictException(
          'User is already a member of this community',
        );
      }
      // P2003: the account was deleted while joining
      if (isPrismaError(error, 'P2025') || isPrismaError(error, 'P2003')) {
        throw new NotFoundException('User or community not found');
      }

      throw error;
    }
  }

  /**
   * Adds an already-registered user to an invite's communities.
   *
   * The code is validated like registration (one service function, so the same
   * refusals); each community goes through `create()` above, so default roles,
   * general-channel membership, events and bans behave as for any other
   * membership. A banned user is skipped for that community only. No use is
   * spent when there is nothing to join: already in or banned from every
   * community the invite opens.
   *
   * A code no invite can be used for may be a community's custom link.
   */
  async acceptInvite(
    code: string,
    userId: string,
  ): Promise<AcceptInviteResponseDto> {
    const invite = await this.inviteService.validateInviteCode(code);
    // An unusable invite stays refused: no custom link can be given its code
    if (!invite) return this.acceptCustomLink(code, userId);

    const communityIds = invite.defaultCommunities.map(
      (entry) => entry.communityId,
    );
    const communities = await this.databaseService.community.findMany({
      where: { id: { in: communityIds } },
      select: { id: true, name: true },
    });
    const memberships = await this.databaseService.membership.findMany({
      where: { userId, communityId: { in: communityIds } },
      select: { communityId: true },
    });
    const alreadyIn = new Set(memberships.map((row) => row.communityId));

    const bans = await this.databaseService.communityBan.findMany({
      where: { userId, communityId: { in: communityIds }, ...activeBan() },
      select: { communityId: true },
    });
    const bannedFrom = new Set(bans.map((row) => row.communityId));

    const skipped: SkippedInviteCommunityDto[] = [];
    const pending: InviteCommunityDto[] = [];
    for (const community of communities) {
      if (alreadyIn.has(community.id)) {
        skipped.push({ ...community, reason: 'already_member' });
      } else if (bannedFrom.has(community.id)) {
        skipped.push({ ...community, reason: 'banned' });
      } else {
        pending.push(community);
      }
    }
    if (pending.length === 0) {
      // Nothing to join: no use is consumed.
      return { joined: [], skipped };
    }

    // Redeem first, atomically (the invite row is locked in the transaction),
    // so the use limit and expiry hold however many users accept at once. A
    // user who already spent a use on a still-usable invite gets
    // 'already_used': no second use. A past use is no pass once the invite is
    // disabled, expired or used up (otherwise a kicked member could rejoin).
    // A ban or deletion that lands after this transaction comes after the use:
    // a join it refuses doesn't give the use back.
    const { redemption, open } = await this.databaseService.$transaction(
      async (tx) => {
        // What the invite opens may have changed since it was validated
        const open = await this.inviteService.lockCommunitiesForUse(
          tx,
          invite.code,
          userId,
        );
        if (!open) return { redemption: 'unusable' as const, open: [] };
        if (!pending.some(({ id }) => open.includes(id))) {
          return { redemption: 'nothing_to_join' as const, open };
        }
        const redemption = await this.inviteService.redeemForExistingUser(
          tx,
          invite.code,
          userId,
        );
        return { redemption, open };
      },
    );
    if (redemption === 'unusable') {
      // Same answer as registration gives for an invite that can't be used.
      throw new NotFoundException('No invite found for the provided code.');
    }

    const result = await this.joinEach(
      userId,
      pending.filter(({ id }) => open.includes(id)),
    );

    return {
      joined: result.joined,
      skipped: [...skipped, ...result.skipped],
    };
  }

  /**
   * Join a custom link's one community. It has no limit to spend; the join is
   * counted once it has happened.
   */
  private async acceptCustomLink(
    name: string,
    userId: string,
  ): Promise<AcceptInviteResponseDto> {
    const link = await this.customLinkService.findByName(name);
    const community =
      link &&
      (await this.databaseService.community.findUnique({
        where: { id: link.communityId },
        select: { id: true, name: true },
      }));
    if (!link || !community) {
      throw new NotFoundException('No invite found for the provided code.');
    }

    const membership = await this.databaseService.membership.findUnique({
      where: { userId_communityId: { userId, communityId: community.id } },
      select: { id: true },
    });
    if (membership) {
      return {
        joined: [],
        skipped: [{ ...community, reason: 'already_member' }],
      };
    }

    const result = await this.joinEach(userId, [community]);
    if (result.joined.length > 0) {
      await this.customLinkService.countJoin(this.databaseService, link);
    }
    return result;
  }

  /**
   * Join each community through `create()`. One that bans the user, or that
   * they are in by now, is skipped.
   */
  private async joinEach(
    userId: string,
    communities: InviteCommunityDto[],
  ): Promise<AcceptInviteResponseDto> {
    const joined: InviteCommunityDto[] = [];
    const skipped: SkippedInviteCommunityDto[] = [];
    let gone: NotFoundException | undefined;
    for (const community of communities) {
      try {
        await this.create({ userId, communityId: community.id });
        joined.push(community);
      } catch (error) {
        if (error instanceof ForbiddenException) {
          // Banned, or banned again by a concurrent request: the community is
          // skipped; the rest of the invite still applies.
          skipped.push({ ...community, reason: 'banned' });
          continue;
        }
        if (error instanceof ConflictException) {
          skipped.push({ ...community, reason: 'already_member' });
          continue;
        }
        // Deleted meanwhile: the others are still joined
        if (error instanceof NotFoundException) {
          gone = error;
          continue;
        }
        throw error;
      }
    }

    // Nothing was left to join
    if (gone && joined.length === 0) throw gone;

    return { joined, skipped };
  }

  async findAllForCommunity(
    communityId: string,
    limit = 100,
    continuationToken?: string,
    where: Prisma.MembershipWhereInput = { communityId },
  ): Promise<PaginatedMembershipsResponseDto> {
    const after = continuationToken
      ? await readMemberPageToken(
          this.databaseService,
          communityId,
          continuationToken,
        )
      : undefined;

    const memberships = await this.databaseService.membership.findMany({
      // By position, not a Prisma cursor: the last row of the previous page
      // may be gone by now
      where: after ? { AND: [where, afterMemberPageKey(after)] } : where,
      include: {
        user: { select: PUBLIC_USER_SELECT },
      },
      // Order by joinedAt with id as a tiebreaker — joinedAt alone isn't
      // unique (bulk-created memberships can share a timestamp), and the
      // token relies on a stable, deterministic sort order.
      orderBy: [{ joinedAt: 'asc' }, { id: 'asc' }],
      take: limit,
    });

    // The token is the position of the last row returned, only emitted when
    // the page was full (a partial page means we've reached the end).
    const nextToken =
      memberships.length === limit
        ? encodeMemberPageToken(memberships[memberships.length - 1])
        : undefined;

    const rolesByUserId = await this.rolesByUser(
      communityId,
      memberships.map((m) => m.userId),
    );

    return {
      members: memberships.map(
        (membership) =>
          new MembershipResponseDto(
            membership,
            rolesByUserId.get(membership.userId),
          ),
      ),
      continuationToken: nextToken,
    };
  }

  /** The community members who can see a channel, paged like the community. */
  async findViewersForChannel(
    channelId: string,
    limit = 100,
    continuationToken?: string,
  ): Promise<PaginatedMembershipsResponseDto> {
    const viewers = await this.channelAccessService.viewersFilter(channelId);
    if (!viewers) throw new NotFoundException('Channel not found');
    return this.findAllForCommunity(
      viewers.communityId,
      limit,
      continuationToken,
      viewers.where,
    );
  }

  /**
   * The community's online members, whenever they joined. A fixed number of
   * queries whatever the size; full rows only for those returned.
   */
  async findOnline(communityId: string): Promise<OnlineMembersDto> {
    const presence =
      await this.presenceService.getCommunityPresence(communityId);
    if (presence.onlineCount === 0) {
      return { members: [], total: 0, truncated: false };
    }
    const idle = new Set(presence.idleUserIds);

    const [memberships, hoisted] = await Promise.all([
      this.onlineMemberships(communityId, presence.onlineUserIds),
      this.databaseService.userRoles.findMany({
        where: { communityId, isInstanceRole: false, role: { hoist: true } },
        select: {
          userId: true,
          roleId: true,
          role: { select: { position: true } },
        },
      }),
    ]);

    const groups = new Map<string, NonNullable<OnlineCandidate['group']>>();
    for (const { userId, roleId, role } of hoisted) {
      const best = groups.get(userId);
      if (
        !best ||
        role.position < best.position ||
        (role.position === best.position && roleId < best.roleId)
      ) {
        groups.set(userId, { position: role.position, roleId });
      }
    }

    const sorted = memberships
      .map((m) => ({
        userId: m.userId,
        joinedAt: m.joinedAt,
        group: groups.get(m.userId),
        name: m.user.displayName || m.user.username,
      }))
      .sort(compareOnline);
    const shown = sorted.slice(0, MembershipService.MAX_ONLINE_MEMBERS);

    const users = await this.databaseService.user.findMany({
      where: { id: { in: shown.map((m) => m.userId) } },
      select: PUBLIC_USER_SELECT,
    });
    const byId = new Map(users.map((u) => [u.id, u]));

    return {
      members: shown.flatMap((m) => {
        const user = byId.get(m.userId);
        // Gone since the membership was read
        if (!user) return [];
        return {
          userId: m.userId,
          joinedAt: m.joinedAt,
          idle: idle.has(m.userId),
          user: new UserEntity(user),
        };
      }),
      total: sorted.length,
      truncated: sorted.length > shown.length,
    };
  }

  /** The online members with the names they sort by; offline ones aren't read */
  private async onlineMemberships(communityId: string, userIds: string[]) {
    const chunks: string[][] = [];
    for (let i = 0; i < userIds.length; i += MembershipService.ID_CHUNK) {
      chunks.push(userIds.slice(i, i + MembershipService.ID_CHUNK));
    }
    const found = await Promise.all(
      chunks.map((ids) =>
        this.databaseService.membership.findMany({
          where: { communityId, userId: { in: ids } },
          select: {
            userId: true,
            joinedAt: true,
            user: { select: { username: true, displayName: true } },
          },
        }),
      ),
    );
    return found.flat();
  }

  async findAllForUser(userId: string): Promise<MembershipResponseDto[]> {
    const memberships = await this.databaseService.membership.findMany({
      where: { userId },
      include: {
        community: {
          select: {
            id: true,
            name: true,
            description: true,
            avatar: true,
          },
        },
      },
    });

    return memberships.map(
      (membership) => new MembershipResponseDto(membership),
    );
  }

  async findOne(
    userId: string,
    communityId: string,
  ): Promise<MembershipResponseDto> {
    const membership = await this.databaseService.membership.findUnique({
      where: {
        userId_communityId: {
          userId,
          communityId,
        },
      },
    });

    if (!membership) {
      throw new NotFoundException('Membership not found');
    }

    const roles = await this.rolesByUser(communityId, [userId]);
    return new MembershipResponseDto(membership, roles.get(userId) ?? []);
  }

  /**
   * The community roles each of these users holds, for their member entries (the profile's
   * "Roles"). Scoped to the given users, not the whole community.
   */
  private async rolesByUser(
    communityId: string,
    userIds: string[],
  ): Promise<Map<string, RoleDto[]>> {
    const rolesByUserId = new Map<string, RoleDto[]>();
    if (userIds.length === 0) return rolesByUserId;
    const userRoles = await this.databaseService.userRoles.findMany({
      where: { communityId, userId: { in: userIds } },
      include: { role: true },
    });
    for (const ur of userRoles) {
      const existing = rolesByUserId.get(ur.userId) || [];
      existing.push(toRoleDto(ur.role));
      rolesByUserId.set(ur.userId, existing);
    }
    return rolesByUserId;
  }

  /**
   * Leaving (or being removed). The last holder of the community's top role
   * can't go, unless `allowLastTopHolder` (the instance owner removing them).
   */
  async remove(
    userId: string,
    communityId: string,
    allowLastTopHolder = false,
  ): Promise<void> {
    try {
      // Check if membership exists
      await this.databaseService.membership.findUniqueOrThrow({
        where: {
          userId_communityId: {
            userId,
            communityId,
          },
        },
      });

      await this.databaseService.$transaction(async (tx) => {
        await lockCommunityShared(tx, communityId);
        // The membership before any role rows (order in channel-lock.util)
        await lockMembershipForRemoval(tx, userId, communityId);
        if (!allowLastTopHolder) {
          await this.communityRolesService.assertKeepsTopHolder(
            tx,
            userId,
            communityId,
            undefined,
            "The owner can't leave the community. Transfer ownership first, or delete the community.",
          );
        }

        await removeCommunityMemberData(tx, userId, communityId);
      });

      // Role assignments were removed via the raw tx.userRoles.deleteMany
      // above (bypasses CommunityRolesService, so it doesn't self-bump) — invalidate
      // this user's cached permissions now that the transaction committed.
      await this.permissionsCacheService.bumpUserEpoch(userId);

      // Domain event, as for a kick: the RoomSubscriptionHandler removes the
      // user's sockets and disconnects them from the community's voice channels
      await this.eventEmitter.emitAsync(RoomEvents.MODERATION_USER_KICKED, {
        userId,
        communityId,
      });

      this.logger.log(`Removed user ${userId} from community ${communityId}`);
    } catch (error) {
      this.logger.error(
        `Error removing membership for user ${userId} from community ${communityId}`,
        error,
      );

      if (isPrismaError(error, 'P2025')) {
        throw new NotFoundException('Membership not found');
      }

      throw error;
    }
  }

  /**
   * Leaving: the same removal (and the same clean-up) as a kick, announced
   * like one. The owner can't leave until they hand the top role to someone
   * else; a non-member gets 404.
   */
  async leave(userId: string, communityId: string): Promise<void> {
    await this.remove(userId, communityId);

    // The leaver's own sessions get a distinct event: USER_KICKED naming
    // yourself reads as a moderator removal on the native clients. Their
    // sockets already left the community room (the awaited removal event), so
    // the USER_KICKED below reaches only the other members, who refetch the
    // member list.
    const payload = { communityId, userId };
    this.websocketService.sendToRoom(
      RoomName.user(userId),
      ServerEvents.MEMBER_LEFT_COMMUNITY,
      payload,
    );
    this.websocketService.sendToRoom(
      RoomName.community(communityId),
      ServerEvents.USER_KICKED,
      payload,
    );
  }

  /**
   * Removal of someone else (DELETE_MEMBER): kick's rank rule, kick's log entry
   * and kick's events. Removing yourself is leaving. The instance owner
   * bypasses rank, as for every RBAC check.
   */
  async removeByActor(
    actor: { id: string; role: string },
    userId: string,
    communityId: string,
  ): Promise<void> {
    if (actor.id === userId) {
      return this.leave(userId, communityId);
    }
    if (
      actor.role !== InstanceRole.OWNER &&
      !(await this.permissionsService.outranks(actor.id, userId, communityId))
    ) {
      throw new ForbiddenException(
        'Cannot remove a user with equal or higher role',
      );
    }

    await this.remove(userId, communityId, actor.role === InstanceRole.OWNER);

    await this.databaseService.moderationLog.create({
      data: {
        communityId,
        moderatorId: actor.id,
        action: ModerationAction.KICK_USER,
        targetUserId: userId,
      },
    });

    // As for a kick: who removed them goes to the target only
    this.websocketService.sendToRoom(
      RoomName.user(userId),
      ServerEvents.USER_KICKED,
      { communityId, userId, moderatorId: actor.id },
    );
    this.websocketService.sendToRoom(
      RoomName.community(communityId),
      ServerEvents.USER_KICKED,
      { communityId, userId },
    );
  }

  async isMember(userId: string, communityId: string): Promise<boolean> {
    const membership = await this.databaseService.membership.findUnique({
      where: {
        userId_communityId: {
          userId,
          communityId,
        },
      },
    });

    return !!membership;
  }

  async searchMembers(
    communityId: string,
    query: string,
    limit: number = 10,
  ): Promise<MembershipResponseDto[]> {
    limit = clampLimit(limit, MembershipService.MAX_SEARCH_LIMIT);
    const memberships = await this.databaseService.membership.findMany({
      where: {
        communityId,
        user: {
          OR: [
            { username: { contains: query, mode: 'insensitive' } },
            { displayName: { contains: query, mode: 'insensitive' } },
          ],
        },
      },
      include: {
        user: { select: PUBLIC_USER_SELECT },
      },
      take: limit,
      orderBy: {
        user: {
          username: 'asc',
        },
      },
    });

    return memberships.map(
      (membership) => new MembershipResponseDto(membership),
    );
  }
}
