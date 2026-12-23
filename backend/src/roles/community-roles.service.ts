import { DatabaseService } from '@/database/database.service';
import {
  lockCommunityShared,
  lockMembershipShared,
  lockMembershipForRemoval,
} from '@/channels/channel-lock.util';
import { EventEmitter2 } from '@nestjs/event-emitter';
import { RoomEvents } from '@/rooms/room-subscription.events';
import {
  EpochBump,
  PermissionsCacheService,
} from './permissions-cache.service';
import {
  actionsToStore,
  fieldToStore,
  retryRoleEdit,
  RoleChangedException,
} from './merge-actions.util';
import {
  Injectable,
  Logger,
  BadRequestException,
  NotFoundException,
  ConflictException,
  ForbiddenException,
} from '@nestjs/common';
import { InstanceRole, RbacActions, Prisma } from '@prisma/client';
import { PermissionsService } from './permissions.service';
import { ChannelAccessService } from './channel-access.service';
import { UserRolesResponseDto, RoleDto } from './dto/user-roles-response.dto';
import { CreateRoleDto } from './dto/create-role.dto';
import { UpdateRoleDto } from './dto/update-role.dto';
import { CommunityRolesResponseDto } from './dto/community-roles-response.dto';
import { CommunityRoleStylesDto } from './dto/role-styles.dto';
import {
  getDefaultCommunityRoles,
  DEFAULT_ADMIN_ROLE,
  DEFAULT_MEMBER_ROLE,
} from './default-roles.config';

/** Who is asking, for the rank rules below. */
export interface RoleActor {
  id: string;
  role: string;
}

/**
 * What an actor may do to roles in a community.
 *
 * Rank: lower position = higher rank. An actor works strictly below their own
 * highest role. The community has no owner column, so holders of its top-ranked
 * role act as its owners for rank (they can promote co-admins and edit the top
 * role), as channel permissions already treat them; they still can't place a
 * role above their own rank. The instance owner bypasses everything.
 *
 * Grants: only actions the actor holds, top-role holders included.
 */
interface RoleStanding {
  isOwner: boolean;
  isTop: boolean;
  best: number;
  held: Set<RbacActions>;
  heldRoleIds: Set<string>;
}
import { assertNoDisplayFields, toRoleDto } from './role.mapper';

@Injectable()
export class CommunityRolesService {
  private readonly logger = new Logger(CommunityRolesService.name);

  constructor(
    private readonly databaseService: DatabaseService,
    private readonly eventEmitter: EventEmitter2,
    private readonly permissionsCacheService: PermissionsCacheService,
    private readonly permissionsService: PermissionsService,
    private readonly channelAccessService: ChannelAccessService,
  ) {}

  private async standing(
    actor: RoleActor,
    communityId: string,
  ): Promise<RoleStanding> {
    if (actor.role === InstanceRole.OWNER) {
      return {
        isOwner: true,
        isTop: true,
        best: 0,
        held: new Set(),
        heldRoleIds: new Set(),
      };
    }
    const [rank, mine] = await Promise.all([
      this.permissionsService.getRank(actor.id, communityId),
      this.getUserRolesForCommunity(actor.id, communityId),
    ]);
    return {
      isOwner: false,
      isTop: rank.isTop,
      best: rank.best,
      held: new Set(mine.roles.flatMap((r) => r.actions)),
      heldRoleIds: new Set(mine.roles.map((r) => r.id)),
    };
  }

  /** The role sits strictly below the actor. */
  private assertRoleBelowActor(st: RoleStanding, position: number): void {
    if (st.isTop || position > st.best) return;
    throw new ForbiddenException(
      'You can only manage roles below your highest role',
    );
  }

  /** Where a role may be placed: never above the actor's rank. */
  private assertPositionAllowed(st: RoleStanding, position: number): void {
    if (st.isOwner) return;
    if (st.isTop ? position >= st.best : position > st.best) return;
    throw new ForbiddenException(
      'You can only place roles below your highest role',
    );
  }

  private assertHolds(st: RoleStanding, actions: RbacActions[]): void {
    if (st.isOwner) return;
    const missing = actions.filter((action) => !st.held.has(action));
    if (missing.length > 0) {
      throw new ForbiddenException(
        `Cannot grant permissions you do not have: ${missing.join(', ')}`,
      );
    }
  }

  /**
   * Changing a person's roles: yourself, or someone ranked below you. Nobody
   * but an instance owner outranks the instance owner, not even the top role.
   */
  private async assertCanChangeRolesOf(
    actor: RoleActor,
    st: RoleStanding,
    userId: string,
    communityId: string,
  ): Promise<void> {
    if (st.isOwner || userId === actor.id) return;
    const owners = await this.permissionsService.instanceOwnerIds([userId]);
    if (!owners.has(userId) && st.isTop) return;
    if (await this.permissionsService.outranks(actor.id, userId, communityId)) {
      return;
    }
    throw new ForbiddenException(
      'You can only change the roles of members ranked below you',
    );
  }

  /** Assignment on behalf of a user, with the rank and grant rules. */
  async assignRoleAsActor(
    actor: RoleActor,
    userId: string,
    communityId: string,
    roleId: string,
  ): Promise<void> {
    const role = await this.databaseService.role.findUnique({
      where: { id: roleId },
    });
    if (!role || role.communityId !== communityId) {
      throw new NotFoundException('Role not found in this community');
    }

    const [membership, ban] = await Promise.all([
      this.databaseService.membership.findUnique({
        where: { userId_communityId: { userId, communityId } },
        select: { id: true },
      }),
      this.databaseService.communityBan.findUnique({
        where: { communityId_userId: { communityId, userId } },
        select: { active: true, expiresAt: true },
      }),
    ]);
    if (!membership) {
      throw new BadRequestException('User is not a member of this community');
    }
    if (ban?.active && (!ban.expiresAt || ban.expiresAt > new Date())) {
      throw new BadRequestException('User is banned from this community');
    }

    const [st, overwrites] = await Promise.all([
      this.standing(actor, communityId),
      // The role's channel-overwrite allows are granted with it too
      this.databaseService.channelPermissionOverwrite.findMany({
        where: { roleId },
        select: { allow: true },
      }),
    ]);
    this.assertRoleBelowActor(st, role.position);
    this.assertHolds(st, [
      ...new Set([...role.actions, ...overwrites.flatMap((o) => o.allow)]),
    ]);
    await this.assertCanChangeRolesOf(actor, st, userId, communityId);
    // Nobody lets someone (themselves included) into a channel they can't see
    const hidden = 'This role gives access to channels you can’t see';
    if (
      !st.isOwner &&
      !(await this.channelAccessService.seesRoleViewChannels(
        actor.id,
        communityId,
        roleId,
        'allow',
      ))
    ) {
      throw new ForbiddenException(hidden);
    }

    await this.assignUserToCommunityRole(
      userId,
      communityId,
      roleId,
      undefined,
      undefined,
      st.isOwner ? {} : { seenBy: { actorId: actor.id, message: hidden } },
    );
  }

  /**
   * The community must keep a holder of its top-ranked role: refuse when
   * `userId` would lose their last top-ranked role (all of their roles, or
   * just `roleIds`) and nobody else holds one. The holders' rows are locked,
   * so two co-admins leaving or demoting each other at once go one at a time
   * and the second sees it would leave nobody. Call it inside the transaction
   * that does the removal.
   *
   * `message` lets a caller say what to do instead (leaving: transfer
   * ownership), while role changes keep the default advice.
   */
  async assertKeepsTopHolder(
    tx: Prisma.TransactionClient,
    userId: string,
    communityId: string,
    roleIds?: string[],
    message = 'This would leave the community without anyone holding its top role. Give that role to another member first, or delete the community.',
  ): Promise<void> {
    const holders = await tx.$queryRaw<{ userId: string; roleId: string }[]>`
      SELECT ur."userId", ur."roleId"
      FROM "UserRoles" ur
      JOIN "Role" r ON r."id" = ur."roleId"
      WHERE r."communityId" = ${communityId}
        AND ur."isInstanceRole" = false
        AND r."position" = (
          SELECT MIN("position") FROM "Role" WHERE "communityId" = ${communityId}
        )
      FOR UPDATE OF ur`;
    const removed = (h: { userId: string; roleId: string }) =>
      h.userId === userId && (!roleIds || roleIds.includes(h.roleId));
    if (!holders.some(removed) || holders.some((h) => !removed(h))) return;
    throw new ForbiddenException(message);
  }

  /** Removal on behalf of a user, with the rank rules. */
  async removeRoleAsActor(
    actor: RoleActor,
    userId: string,
    communityId: string,
    roleId: string,
  ): Promise<void> {
    const role = await this.databaseService.role.findUnique({
      where: { id: roleId },
      select: { communityId: true, position: true },
    });
    const hides =
      'This role hides channels you can’t see; only someone who sees them can remove it';
    let checkView = false;
    if (role?.communityId === communityId) {
      const st = await this.standing(actor, communityId);
      checkView = !st.isOwner;
      this.assertRoleBelowActor(st, role.position);
      await this.assertCanChangeRolesOf(actor, st, userId, communityId);
      if (
        !st.isOwner &&
        !(await this.channelAccessService.seesRoleViewChannels(
          actor.id,
          communityId,
          roleId,
          'deny',
        ))
      ) {
        throw new ForbiddenException(hides);
      }
      if (userId === actor.id && !st.isTop) {
        // A role that denies something in a channel is a restriction: the
        // restricted member can't lift it themselves.
        const overwrites =
          await this.databaseService.channelPermissionOverwrite.findMany({
            where: { roleId },
            select: { deny: true },
          });
        if (overwrites.some((o) => o.deny.length > 0)) {
          throw new ForbiddenException(
            'You cannot remove a role that restricts you in a channel',
          );
        }
      }
    }
    // The instance owner acting on someone else may leave the community
    // without a top-role holder; anyone else may not.
    const ownerOnOther =
      actor.role === InstanceRole.OWNER && userId !== actor.id;
    const pendingBumps: EpochBump[] = [];
    await this.databaseService.$transaction(async (tx) => {
      await lockCommunityShared(tx, communityId);
      const closed = checkView
        ? await this.channelAccessService.lockRoleViewChannels(
            tx,
            roleId,
            'deny',
          )
        : [];
      // Memberships before role rows, users in id order. Whoever share-locks
      // the target's roles holds their membership first, so locking it keeps
      // them out while those rows change.
      const users = closed.length ? [userId, actor.id] : [userId];
      for (const id of [...new Set(users)].sort()) {
        if (id === userId && !ownerOnOther) {
          await lockMembershipForRemoval(tx, id, communityId);
        } else if (closed.length) {
          await lockMembershipShared(tx, id, communityId);
        }
      }
      // Before the actor's roles are share-locked: it takes them exclusively
      if (!ownerOnOther) {
        await this.assertKeepsTopHolder(tx, userId, communityId, [roleId]);
      }
      if (
        !(await this.channelAccessService.stillSeesChannels(
          tx,
          actor.id,
          communityId,
          closed,
        ))
      ) {
        throw new ForbiddenException(hides);
      }
      await this.removeUserFromCommunityRole(
        userId,
        communityId,
        roleId,
        tx,
        pendingBumps,
      );
    });
    await this.permissionsCacheService.executeBumps(pendingBumps);
    this.eventEmitter.emit(RoomEvents.ROLE_UNASSIGNED, {
      communityId,
      userId,
      roleId,
    });
  }

  /** Deletion on behalf of a user, with the rank rule. */
  async deleteRoleAsActor(
    actor: RoleActor,
    roleId: string,
    communityId: string,
  ): Promise<void> {
    const role = await this.databaseService.role.findUnique({
      where: { id: roleId },
      select: { communityId: true, position: true },
    });
    if (role?.communityId === communityId) {
      this.assertRoleBelowActor(
        await this.standing(actor, communityId),
        role.position,
      );
    }
    await this.deleteRole(roleId, communityId);
  }

  /**
   * Reorder on behalf of a user. Roles at or above a non-top actor keep their
   * order, and a tie with the actor's role would be broken by the new
   * positions, so it blocks the reorder. A top-role holder can't put a role
   * they don't hold first: that would hand the top rank to it.
   */
  async reorderRolesAsActor(
    actor: RoleActor,
    communityId: string,
    roleIds: string[],
  ): Promise<RoleDto[]> {
    const st = await this.standing(actor, communityId);
    if (!st.isOwner) {
      const roles = await this.databaseService.role.findMany({
        where: { communityId },
        orderBy: [{ position: 'asc' }, { createdAt: 'asc' }],
      });
      const reorderable = roles.filter(
        (r) => !(r.isDefault && r.name === DEFAULT_MEMBER_ROLE.name),
      );
      const incoming = roleIds.filter((id) =>
        reorderable.some((r) => r.id === id),
      );
      const above = reorderable
        .filter((r) => r.position <= st.best)
        .map((r) => r.id);
      const allowed = st.isTop
        ? incoming.length === 0 || st.heldRoleIds.has(incoming[0])
        : above.every((id, i) => incoming[i] === id) &&
          !reorderable.some(
            (r) => r.position === st.best && !st.heldRoleIds.has(r.id),
          );
      if (!allowed) {
        throw new ForbiddenException(
          'You can only reorder roles below your highest role',
        );
      }
    }
    return this.reorderRoles(communityId, roleIds);
  }

  /**
   * Reset on behalf of a user: for every default role the reset would change,
   * the actor must outrank it (before and after) and hold what it would grant.
   */
  async resetDefaultsAsActor(
    actor: RoleActor,
    communityId: string,
  ): Promise<CommunityRolesResponseDto> {
    const st = await this.standing(actor, communityId);
    return this.resetDefaultCommunityRoles(communityId, (target, existing) => {
      if (st.isOwner) return;
      const granted = target.actions.filter(
        (a) => !existing?.actions.includes(a),
      );
      const changes =
        !existing ||
        granted.length > 0 ||
        existing.actions.length !== target.actions.length ||
        existing.position !== target.position;
      if (!changes) return;
      if (existing) this.assertRoleBelowActor(st, existing.position);
      this.assertRoleBelowActor(st, target.position);
      this.assertHolds(st, granted);
    });
  }

  async getUserRolesForCommunity(
    userId: string,
    communityId: string,
  ): Promise<UserRolesResponseDto> {
    const userRoles = await this.databaseService.userRoles.findMany({
      where: {
        userId,
        communityId,
        isInstanceRole: false,
      },
      include: {
        role: true,
      },
    });

    const roles: RoleDto[] = userRoles.map((ur) => toRoleDto(ur.role));

    return {
      userId,
      resourceId: communityId,
      resourceType: 'COMMUNITY',
      roles,
    };
  }

  async getUserRolesForChannel(
    userId: string,
    channelId: string,
  ): Promise<UserRolesResponseDto> {
    // First, get the channel to find its community
    const channel = await this.databaseService.channel.findUnique({
      where: { id: channelId },
      select: { communityId: true },
    });

    if (!channel) {
      // Return empty roles if channel doesn't exist or user has no access
      return {
        userId,
        resourceId: channelId,
        resourceType: 'CHANNEL',
        roles: [],
      };
    }

    // For channels, we inherit roles from the community
    // In the future, you might want to add channel-specific roles
    const userRoles = await this.databaseService.userRoles.findMany({
      where: {
        userId,
        communityId: channel.communityId,
        isInstanceRole: false,
      },
      include: {
        role: true,
      },
    });

    const roles: RoleDto[] = userRoles.map((ur) => toRoleDto(ur.role));

    return {
      userId,
      resourceId: channelId,
      resourceType: 'CHANNEL',
      roles,
    };
  }

  /**
   * Creates default roles for a new community
   * Returns the admin role ID for assigning to the creator
   */
  async createDefaultCommunityRoles(
    communityId: string,
    tx?: Prisma.TransactionClient,
    pendingBumps?: EpochBump[],
  ): Promise<string> {
    const database = tx || this.databaseService;
    const defaultRoles = getDefaultCommunityRoles();

    let adminRoleId: string;

    for (const defaultRole of defaultRoles) {
      const role = await database.role.create({
        data: {
          name: defaultRole.name,
          communityId,
          isDefault: true,
          position: defaultRole.position,
          actions: defaultRole.actions,
          hoist: defaultRole.hoist ?? false,
        },
      });

      // Store admin role ID to return it
      if (defaultRole.name === DEFAULT_ADMIN_ROLE.name) {
        adminRoleId = role.id;
      }
    }

    // Role definitions changed for this community (bump deferred to after
    // commit when running inside a caller-owned transaction).
    await this.permissionsCacheService.bumpNowOrDefer(
      { kind: 'community', communityId },
      tx,
      pendingBumps,
    );

    return adminRoleId!;
  }

  /**
   * Assigns a user to a role in a community. A role is only given to a
   * member: the membership is locked (shared) until the insert commits, so a
   * removal either waits and deletes the new row, or goes first and the
   * assignment is refused. A caller that creates the membership passes its
   * `tx`, with the membership created before this call.
   */
  async assignUserToCommunityRole(
    userId: string,
    communityId: string,
    roleId: string,
    tx?: Prisma.TransactionClient,
    pendingBumps?: EpochBump[],
    options: {
      skipExisting?: boolean;
      /** Refuse unless the actor still sees every channel the role opens. */
      seenBy?: { actorId: string; message: string };
    } = {},
  ): Promise<void> {
    const insert = async (database: Prisma.TransactionClient) => {
      await lockCommunityShared(database, communityId);
      const { seenBy } = options;
      const opened = seenBy
        ? await this.channelAccessService.lockRoleViewChannels(
            database,
            roleId,
            'allow',
          )
        : [];
      // Users in id order; a gone actor membership fails the check below
      const lock = new Map<string, boolean>();
      const users = opened.length ? [userId, seenBy!.actorId] : [userId];
      for (const id of [...new Set(users)].sort()) {
        lock.set(id, await lockMembershipShared(database, id, communityId));
      }
      if (!lock.get(userId)) {
        throw new BadRequestException('User is not a member of this community');
      }
      if (
        seenBy &&
        !(await this.channelAccessService.stillSeesChannels(
          database,
          seenBy.actorId,
          communityId,
          opened,
        ))
      ) {
        throw new ForbiddenException(seenBy.message);
      }

      // A delete of the role waits for the insert, or the read below sees it
      await database.$queryRaw`
        SELECT "id" FROM "Role" WHERE "id" = ${roleId} FOR KEY SHARE`;

      // Verify the role belongs to this community
      const role = await database.role.findUnique({ where: { id: roleId } });
      if (!role || role.communityId !== communityId) {
        throw new NotFoundException('Role not found in this community');
      }

      const data = { userId, communityId, roleId, isInstanceRole: false };
      if (options.skipExisting) {
        await database.userRoles.createMany({
          data: [data],
          skipDuplicates: true,
        });
      } else {
        await database.userRoles.create({ data });
      }
      return role;
    };

    const role = tx
      ? await insert(tx)
      : await this.databaseService.$transaction(insert);

    // Role assignment changed for this user. Like the event emission below,
    // the bump must not happen while a caller-owned transaction is still
    // open — see PermissionsCacheService.bumpNowOrDefer for the pre-commit
    // race this avoids.
    await this.permissionsCacheService.bumpNowOrDefer(
      { kind: 'user', userId },
      tx,
      pendingBumps,
    );

    // Only emit when not called within a transaction (e.g., community creation)
    if (!tx) {
      this.eventEmitter.emit(RoomEvents.ROLE_ASSIGNED, {
        communityId,
        userId,
        roleId,
        roleName: role.name,
      });
    }
  }

  /**
   * Gets the admin role for a specific community
   */
  async getCommunityAdminRole(communityId: string): Promise<RoleDto | null> {
    const role = await this.databaseService.role.findFirst({
      where: {
        name: DEFAULT_ADMIN_ROLE.name,
        communityId,
      },
    });

    if (!role) return null;

    return toRoleDto(role);
  }

  /**
   * Gets the moderator role for a specific community
   */
  async getCommunityModeratorRole(
    communityId: string,
  ): Promise<RoleDto | null> {
    const role = await this.databaseService.role.findFirst({
      where: {
        name: 'Moderator',
        communityId,
      },
    });

    if (!role) return null;

    return toRoleDto(role);
  }

  /**
   * Gets the member role for a specific community
   */
  async getCommunityMemberRole(communityId: string): Promise<RoleDto | null> {
    const role = await this.databaseService.role.findFirst({
      where: {
        name: DEFAULT_MEMBER_ROLE.name,
        communityId,
      },
    });

    if (!role) return null;

    return toRoleDto(role);
  }

  /**
   * Creates just the Member role for a community (used for runtime creation)
   */
  async createMemberRoleForCommunity(
    communityId: string,
    tx?: Prisma.TransactionClient,
    pendingBumps?: EpochBump[],
  ): Promise<string> {
    const database = tx || this.databaseService;

    const role = await database.role.create({
      data: {
        name: DEFAULT_MEMBER_ROLE.name,
        communityId,
        isDefault: true,
        position: DEFAULT_MEMBER_ROLE.position,
        actions: DEFAULT_MEMBER_ROLE.actions,
      },
    });

    await this.permissionsCacheService.bumpNowOrDefer(
      { kind: 'community', communityId },
      tx,
      pendingBumps,
    );

    return role.id;
  }

  /**
   * Reset default community roles to their default permissions.
   * Creates missing default roles and resets permissions on existing ones.
   * Preserves user assignments, custom roles, and colours and grouping.
   *
   * `check` sees each default role as stored, locked, right before it is
   * written; throwing from it rolls the whole reset back.
   */
  async resetDefaultCommunityRoles(
    communityId: string,
    check?: (
      target: ReturnType<typeof getDefaultCommunityRoles>[number],
      existing: { actions: RbacActions[]; position: number } | null,
    ) => void,
  ): Promise<CommunityRolesResponseDto> {
    const defaultRoles = getDefaultCommunityRoles();

    type Changed = { id: string; name: string; created: boolean };
    const changed = await this.databaseService.$transaction(async (tx) => {
      await this.lockRoles(tx, communityId);
      const written: Changed[] = [];

      for (const defaultRole of defaultRoles) {
        const existing = await tx.role.findFirst({
          where: { name: defaultRole.name, communityId },
        });
        check?.(defaultRole, existing);
        const isMember = defaultRole.name === DEFAULT_MEMBER_ROLE.name;

        if (existing) {
          await tx.role.update({
            where: { id: existing.id },
            data: {
              actions: defaultRole.actions,
              isDefault: true,
              position: defaultRole.position,
              ...(isMember && { colour: null, hoist: false }),
            },
          });
          const differs =
            !existing.isDefault ||
            existing.position !== defaultRole.position ||
            existing.actions.length !== defaultRole.actions.length ||
            defaultRole.actions.some((a) => !existing.actions.includes(a)) ||
            (isMember && (!!existing.colour || existing.hoist));
          if (differs) {
            written.push({
              id: existing.id,
              name: existing.name,
              created: false,
            });
          }
        } else {
          const role = await tx.role.create({
            data: {
              name: defaultRole.name,
              communityId,
              isDefault: true,
              position: defaultRole.position,
              actions: defaultRole.actions,
              hoist: defaultRole.hoist ?? false,
            },
          });
          written.push({ id: role.id, name: role.name, created: true });
        }
      }
      return written;
    });

    await this.permissionsCacheService.bumpCommunityEpoch(communityId);

    // Clients hold ranks and permissions: tell them what moved
    for (const role of changed) {
      this.eventEmitter.emit(
        role.created ? RoomEvents.ROLE_CREATED : RoomEvents.ROLE_UPDATED,
        { communityId, roleId: role.id, roleName: role.name },
      );
    }

    this.logger.log(`Reset default roles for community ${communityId}`);
    return this.getCommunityRoles(communityId);
  }

  /**
   * Get all roles for a community
   */
  async getCommunityRoles(
    communityId: string,
  ): Promise<CommunityRolesResponseDto> {
    const roles = await this.databaseService.role.findMany({
      where: { communityId },
      orderBy: [{ position: 'asc' }, { createdAt: 'asc' }],
      // Community role tables are small in practice; cap defensively so a
      // pathological community can't return an unbounded list.
      take: 200,
    });

    const roleDtos: RoleDto[] = roles.map((role) => toRoleDto(role));

    return {
      communityId,
      roles: roleDtos,
    };
  }

  /**
   * The roles that change how people look in a community (coloured or shown
   * separately) and who holds them, so clients don't guess from the member
   * pages they have loaded. Two queries whatever the size.
   */
  async getRoleStyles(communityId: string): Promise<CommunityRoleStylesDto> {
    const roles = (
      await this.databaseService.role.findMany({
        where: {
          communityId,
          OR: [{ colour: { not: null } }, { hoist: true }],
        },
        // Equal positions: lower id first, so every client agrees
        orderBy: [{ position: 'asc' }, { id: 'asc' }],
        select: {
          id: true,
          name: true,
          position: true,
          colour: true,
          hoist: true,
          isDefault: true,
        },
      })
    ).filter((r) => !(r.isDefault && r.name === DEFAULT_MEMBER_ROLE.name));

    const roleIds = roles.map((r) => r.id);
    const holders = roleIds.length
      ? await this.databaseService.userRoles.findMany({
          where: {
            communityId,
            roleId: { in: roleIds },
            isInstanceRole: false,
          },
          select: { userId: true, roleId: true },
        })
      : [];
    const userIds = new Map<string, string[]>(roleIds.map((id) => [id, []]));
    for (const { roleId, userId } of holders) userIds.get(roleId)?.push(userId);

    return {
      roles: roles.map(({ id, name, position, colour, hoist }) => ({
        id,
        name,
        position,
        colour,
        hoist,
        userIds: userIds.get(id) ?? [],
      })),
    };
  }

  /**
   * Holds off other edits and deletes of a community's roles until commit.
   * Always in id order, so two writers of many roles never block each other.
   */
  private async lockRoles(
    tx: Prisma.TransactionClient,
    communityId: string,
  ): Promise<void> {
    await tx.$queryRaw`
      SELECT "id" FROM "Role"
      WHERE "communityId" = ${communityId}
      ORDER BY "id"
      FOR NO KEY UPDATE`;
  }

  /**
   * Reorder roles for a community.
   * Accepts an ordered array of role IDs.
   * Spaces positions evenly through 1..99 (up to 10 apart for small counts)
   * so any number of roles stays strictly above the "Member" default role at
   * position 100. The "Member" default role is always last.
   */
  async reorderRoles(
    communityId: string,
    roleIds: string[],
  ): Promise<RoleDto[]> {
    // Fetch all roles for this community
    const communityRoles = await this.databaseService.role.findMany({
      where: { communityId },
    });

    // Validate all roleIds belong to this community
    const communityRoleIds = new Set(communityRoles.map((r) => r.id));
    const communityRoleMap = new Map(communityRoles.map((r) => [r.id, r]));
    const memberRole = communityRoles.find(
      (r) => r.name === DEFAULT_MEMBER_ROLE.name && r.isDefault,
    );

    // Validate no duplicates
    if (new Set(roleIds).size !== roleIds.length) {
      throw new BadRequestException('Duplicate role IDs in reorder list');
    }

    for (const roleId of roleIds) {
      if (!communityRoleIds.has(roleId)) {
        throw new BadRequestException(
          `Role ${roleId} does not belong to community ${communityId}`,
        );
      }
    }

    // Filter out the Member role from the reorder list — it's always last
    const reorderableIds = roleIds.filter(
      (id) => !memberRole || id !== memberRole.id,
    );

    // Validate completeness: all non-Member roles must be included
    const expectedReorderableIds = communityRoles
      .filter((r) => !memberRole || r.id !== memberRole.id)
      .map((r) => r.id);
    if (reorderableIds.length !== expectedReorderableIds.length) {
      throw new BadRequestException(
        'All non-Member roles must be included in the reorder list',
      );
    }

    // Member sits at the fixed position 100, so only 1..99 is available.
    if (reorderableIds.length > 99) {
      throw new BadRequestException(
        'A community can have at most 99 roles besides Member',
      );
    }

    // Up to 10 apart while there is room (the familiar 10, 20, ... layout),
    // compressed for large communities so no role reaches Member at 100.
    const spacing = Math.max(
      1,
      Math.min(10, Math.floor(99 / reorderableIds.length)),
    );

    await this.databaseService.$transaction(async (tx) => {
      await this.lockRoles(tx, communityId);
      for (let i = 0; i < reorderableIds.length; i++) {
        await tx.role.update({
          where: { id: reorderableIds[i] },
          data: { position: (i + 1) * spacing },
        });
      }

      // Ensure the Member role is always at position 100
      if (memberRole) {
        await tx.role.update({
          where: { id: memberRole.id },
          data: { position: 100 },
        });
      }
    });

    this.logger.log(`Reordered roles for community ${communityId}`);

    await this.permissionsCacheService.bumpCommunityEpoch(communityId);

    // Emit per-role events with correct payload shape
    for (const roleId of reorderableIds) {
      const role = communityRoleMap.get(roleId);
      if (role) {
        this.eventEmitter.emit(RoomEvents.ROLE_UPDATED, {
          communityId,
          roleId: role.id,
          roleName: role.name,
        });
      }
    }

    return (await this.getCommunityRoles(communityId)).roles;
  }

  /**
   * Create a custom role for a community
   */
  async createCommunityRole(
    communityId: string,
    createRoleDto: CreateRoleDto,
    userId?: string,
    userInstanceRole?: string,
    tx?: Prisma.TransactionClient,
    pendingBumps?: EpochBump[],
  ): Promise<RoleDto> {
    const database = tx || this.databaseService;

    // Check if role with this name already exists for the community
    const existingRole = await database.role.findFirst({
      where: {
        name: createRoleDto.name,
        communityId,
      },
    });

    if (existingRole) {
      throw new ConflictException(
        `Role with name "${createRoleDto.name}" already exists in this community`,
      );
    }

    // Validate that all actions are valid
    const validActions = Object.values(RbacActions);
    const invalidActions = createRoleDto.actions.filter(
      (action) => !validActions.includes(action),
    );

    if (invalidActions.length > 0) {
      throw new BadRequestException(
        `Invalid actions: ${invalidActions.join(', ')}`,
      );
    }

    // Privilege escalation prevention: only what you hold, placed below you
    const st = userId
      ? await this.standing(
          { id: userId, role: userInstanceRole ?? '' },
          communityId,
        )
      : null;
    if (st) this.assertHolds(st, createRoleDto.actions);

    // Auto-assign position if not provided: use max position among non-Member roles + 1
    let position = createRoleDto.position;
    if (position === undefined) {
      const maxPositionResult = await database.role.aggregate({
        where: {
          communityId,
          name: { not: DEFAULT_MEMBER_ROLE.name },
        },
        _max: { position: true },
      });
      position = (maxPositionResult._max.position ?? 0) + 1;
      // Ensure position stays below the Member role position (100)
      if (position >= 100) {
        position = 99;
      }
      // A low-ranked actor (e.g. a Member role with CREATE_ROLE) gets a role
      // just below their own
      if (st && !st.isTop && position <= st.best) {
        position = st.best + 1;
      }
    } else if (st) {
      this.assertPositionAllowed(st, position);
    }

    const role = await database.role.create({
      data: {
        name: createRoleDto.name,
        communityId,
        isDefault: false,
        position,
        actions: createRoleDto.actions,
        colour: createRoleDto.colour ?? null,
        hoist: createRoleDto.hoist ?? false,
      },
    });

    this.logger.log(
      `Created custom role "${createRoleDto.name}" for community ${communityId}`,
    );

    await this.permissionsCacheService.bumpNowOrDefer(
      { kind: 'community', communityId },
      tx,
      pendingBumps,
    );

    // Only emit when not called within a transaction (e.g., community creation)
    if (!tx) {
      this.eventEmitter.emit(RoomEvents.ROLE_CREATED, {
        communityId,
        roleId: role.id,
        roleName: role.name,
      });
    }

    return toRoleDto(role);
  }

  /**
   * Update a role's permissions
   */
  async updateRole(
    roleId: string,
    communityId: string,
    updateRoleDto: UpdateRoleDto,
    userId?: string,
    userInstanceRole?: string,
    tx?: Prisma.TransactionClient,
    pendingBumps?: EpochBump[],
  ): Promise<RoleDto> {
    return retryRoleEdit(updateRoleDto, () =>
      this.applyRoleEdit(
        roleId,
        communityId,
        updateRoleDto,
        userId,
        userInstanceRole,
        tx,
        pendingBumps,
      ),
    );
  }

  /** One read, check and write of a role edit. */
  private async applyRoleEdit(
    roleId: string,
    communityId: string,
    updateRoleDto: UpdateRoleDto,
    userId?: string,
    userInstanceRole?: string,
    tx?: Prisma.TransactionClient,
    pendingBumps?: EpochBump[],
  ): Promise<RoleDto> {
    const database = tx || this.databaseService;

    // Check if role exists
    const existingRole = await database.role.findUnique({
      where: { id: roleId },
    });

    if (!existingRole) {
      throw new NotFoundException(`Role with ID ${roleId} not found`);
    }

    // Verify the role belongs to this community
    if (existingRole.communityId !== communityId) {
      throw new NotFoundException(
        `Role with ID ${roleId} not found in this community`,
      );
    }

    // Rank: only roles below your own, and never placed at or above you
    const st = userId
      ? await this.standing(
          { id: userId, role: userInstanceRole ?? '' },
          communityId,
        )
      : null;
    if (st) {
      this.assertRoleBelowActor(st, existingRole.position);
      if (updateRoleDto.position !== undefined) {
        this.assertPositionAllowed(st, updateRoleDto.position);
      }
    }

    // Check if this is a default role and prevent name changes (but allow permission changes)
    if (
      existingRole.isDefault &&
      updateRoleDto.name &&
      updateRoleDto.name.trim() !== existingRole.name.trim()
    ) {
      throw new BadRequestException(
        'Cannot change the name of default roles. Only permissions can be modified.',
      );
    }

    if (
      existingRole.isDefault &&
      existingRole.name === DEFAULT_MEMBER_ROLE.name
    ) {
      assertNoDisplayFields(updateRoleDto);
    }

    const actions = actionsToStore(existingRole.actions, updateRoleDto);
    const { baseColour, baseHoist } = updateRoleDto;
    const colour = fieldToStore(
      existingRole.colour,
      baseColour,
      updateRoleDto.colour,
    );
    const hoist = fieldToStore(
      existingRole.hoist,
      baseHoist,
      updateRoleDto.hoist,
    );

    // Validate actions if provided
    if (updateRoleDto.actions) {
      const validActions = Object.values(RbacActions);
      const invalidActions = updateRoleDto.actions.filter(
        (action) => !validActions.includes(action),
      );

      if (invalidActions.length > 0) {
        throw new BadRequestException(
          `Invalid actions: ${invalidActions.join(', ')}`,
        );
      }

      // Privilege escalation prevention: only what you hold, and only for
      // what this edit adds — a role holding something you lack can still be
      // renamed or have that action removed (#690).
      if (st && actions) {
        const added = actions.filter(
          (action) => !existingRole.actions.includes(action),
        );
        this.assertHolds(st, added);
      }
    }

    // If name is being updated, check for conflicts
    let newName = existingRole.name;
    if (updateRoleDto.name) {
      newName = updateRoleDto.name;

      const conflictingRole = await database.role.findFirst({
        where: {
          name: newName,
          communityId: existingRole.communityId,
          id: { not: roleId },
        },
      });

      if (conflictingRole) {
        throw new ConflictException(
          `Role with name "${updateRoleDto.name}" already exists in this community`,
        );
      }
    }

    // The checks above compared against the role as read. Only write if what
    // they relied on is still stored: its position for the actor's rank, its
    // actions when the edit sets them, and its colour and grouping when the
    // edit compared against them.
    let updatedRole: Awaited<ReturnType<typeof database.role.update>>;
    try {
      updatedRole = await database.role.update({
        where: {
          id: roleId,
          ...(st && { position: existingRole.position }),
          ...(actions && { actions: { equals: existingRole.actions } }),
          ...(colour !== undefined &&
            baseColour !== undefined && { colour: existingRole.colour }),
          ...(hoist !== undefined &&
            baseHoist !== undefined && { hoist: existingRole.hoist }),
        },
        data: {
          name: updateRoleDto.name ? newName : undefined,
          actions,
          colour,
          hoist,
          ...(updateRoleDto.position !== undefined && {
            position: updateRoleDto.position,
          }),
        },
      });
    } catch (error) {
      if (
        error instanceof Prisma.PrismaClientKnownRequestError &&
        error.code === 'P2025'
      ) {
        throw new RoleChangedException();
      }
      throw error;
    }

    this.logger.log(`Updated role ${roleId}`);

    await this.permissionsCacheService.bumpNowOrDefer(
      { kind: 'community', communityId },
      tx,
      pendingBumps,
    );

    if (!tx) {
      this.eventEmitter.emit(RoomEvents.ROLE_UPDATED, {
        communityId,
        roleId,
        roleName: updatedRole.name,
      });
    }

    return toRoleDto(updatedRole);
  }

  /**
   * Delete a custom role
   */
  async deleteRole(
    roleId: string,
    communityId: string,
    tx?: Prisma.TransactionClient,
    pendingBumps?: EpochBump[],
  ): Promise<void> {
    const remove = async (database: Prisma.TransactionClient) => {
      // No assignment can land between the holder check and the delete: its
      // foreign key waits for this lock, or this waits for it
      await database.$queryRaw`
        SELECT "id" FROM "Role" WHERE "id" = ${roleId} FOR UPDATE`;

      // Check if role exists
      const existingRole = await database.role.findUnique({
        where: { id: roleId },
        include: {
          UserRoles: true,
        },
      });

      if (!existingRole) {
        throw new NotFoundException(`Role with ID ${roleId} not found`);
      }

      // Verify the role belongs to this community
      if (existingRole.communityId !== communityId) {
        throw new NotFoundException(
          `Role with ID ${roleId} not found in this community`,
        );
      }

      // Prevent deleting default roles
      if (existingRole.isDefault) {
        throw new BadRequestException('Cannot delete default roles.');
      }

      // Check if role is assigned to any users
      if (existingRole.UserRoles.length > 0) {
        throw new BadRequestException(
          `Cannot delete role "${existingRole.name}" because it is assigned to ${existingRole.UserRoles.length} user(s). Remove all role assignments first.`,
        );
      }

      await database.role.delete({
        where: { id: roleId },
      });
    };
    if (tx) await remove(tx);
    else await this.databaseService.$transaction(remove);

    this.logger.log(`Deleted role ${roleId}`);

    await this.permissionsCacheService.bumpNowOrDefer(
      { kind: 'community', communityId },
      tx,
      pendingBumps,
    );

    if (!tx) {
      this.eventEmitter.emit(RoomEvents.ROLE_DELETED, {
        communityId,
        roleId,
      });
    }
  }

  /**
   * Remove a user from a role in a community
   */
  async removeUserFromCommunityRole(
    userId: string,
    communityId: string,
    roleId: string,
    tx?: Prisma.TransactionClient,
    pendingBumps?: EpochBump[],
  ): Promise<void> {
    const database = tx || this.databaseService;

    // Find and delete the user role assignment
    const userRole = await database.userRoles.findFirst({
      where: {
        userId,
        communityId,
        roleId,
        isInstanceRole: false,
      },
    });

    if (!userRole) {
      throw new NotFoundException('User role assignment not found');
    }

    await database.userRoles.delete({
      where: { id: userRole.id },
    });

    this.logger.log(
      `Removed user ${userId} from role ${roleId} in community ${communityId}`,
    );

    await this.permissionsCacheService.bumpNowOrDefer(
      { kind: 'user', userId },
      tx,
      pendingBumps,
    );

    if (!tx) {
      this.eventEmitter.emit(RoomEvents.ROLE_UNASSIGNED, {
        communityId,
        userId,
        roleId,
      });
    }
  }

  /**
   * Get all users assigned to a specific role
   */
  async getUsersForRole(
    roleId: string,
    communityId?: string,
  ): Promise<
    Array<{ userId: string; username: string; displayName?: string }>
  > {
    const userRoles = await this.databaseService.userRoles.findMany({
      where: {
        roleId,
        communityId,
        isInstanceRole: communityId === undefined,
      },
      include: {
        user: {
          select: {
            id: true,
            username: true,
            displayName: true,
          },
        },
      },
    });

    return userRoles.map((ur) => ({
      userId: ur.user.id,
      username: ur.user.username,
      displayName: ur.user.displayName || undefined,
    }));
  }
}
