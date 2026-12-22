import {
  ForbiddenException,
  Injectable,
  NotFoundException,
} from '@nestjs/common';
import {
  InstanceRole,
  OverwriteTarget,
  Prisma,
  RbacActions,
} from '@prisma/client';
import { DatabaseService } from '@/database/database.service';
import { RbacResourceType } from '@/auth/rbac-resource.decorator';
import { RoomName } from '@/common/utils/room-name.util';
import {
  ALL_CAPABILITIES,
  canViewChannel,
  ChannelCapabilities,
  ChannelPermissionInput,
  isVisibleToWholeCommunity,
  toCapabilities,
  postingRoleNames,
  PostingRole,
} from './channel-permissions.util';
import {
  CHANNEL_PERMISSION_SELECT,
  ChannelPermissionRow,
  PermissionsService,
} from './permissions.service';

export interface ChannelCapabilitiesResult extends ChannelCapabilities {
  channelId: string;
  /** End of the user's community timeout, if one is active. */
  timedOutUntil: Date | null;
  /** Roles whose holders can post here (names only; [] if not viewable). */
  postingRoleNames: string[];
  /** Not every community member sees the channel. */
  restricted: boolean;
}

/** What one user's bulk evaluation across communities needs, loaded once. */
interface UserContext {
  userId: string;
  isOwner: boolean;
  memberOf: Set<string>;
  actionsByCommunity: Map<string, RbacActions[]>;
  roleIdsByCommunity: Map<string, string[]>;
  channelMemberships: Set<string>;
  timeoutsByCommunity: Map<string, Date>;
}

/**
 * canViewChannel (plus the instance owner bypass) as a filter over the
 * channel's community memberships. The same rule written twice:
 * test/channel-viewers.e2e-spec.ts compares them on a real database, so
 * change both together.
 */
export function viewerWhere(
  channel: ChannelPermissionRow,
): Prisma.MembershipWhereInput {
  const { communityId, isPrivate, overwrites } = channel;
  const view = RbacActions.READ_CHANNEL;
  const everyone = overwrites.find(
    (o) => o.targetType === OverwriteTarget.EVERYONE,
  );
  const hiddenFromEveryone =
    !!everyone?.deny.includes(view) && !everyone.allow.includes(view);
  const rows = (target: OverwriteTarget, side: 'allow' | 'deny') =>
    overwrites.filter((o) => o.targetType === target && o[side].includes(view));
  const roleIds = (side: 'allow' | 'deny') =>
    rows(OverwriteTarget.ROLE, side).flatMap((o) => o.roleId ?? []);
  const userIds = (side: 'allow' | 'deny') =>
    rows(OverwriteTarget.MEMBER, side).flatMap((o) => o.userId ?? []);
  const holds = (ids: string[]) => ({
    communityId,
    isInstanceRole: false,
    roleId: { in: ids },
  });

  const [allowRoles, denyRoles] = [roleIds('allow'), roleIds('deny')];
  const [allowUsers, denyUsers] = [userIds('allow'), userIds('deny')];

  // What the overwrites say, as conditions that must all hold
  const conditions: Prisma.MembershipWhereInput[] = [];
  if (hiddenFromEveryone || denyRoles.length > 0 || denyUsers.length > 0) {
    // EVERYONE and ROLE layers: any role's allow beats any role's deny
    const byRole: Prisma.MembershipWhereInput[] = [
      { user: { UserRoles: { some: holds(allowRoles) } } },
    ];
    if (!hiddenFromEveryone) {
      byRole.push({ user: { UserRoles: { none: holds(denyRoles) } } });
    }
    // MEMBER layer, last: its allow wins, then its deny
    conditions.push({
      OR: [
        { userId: { in: allowUsers } },
        { AND: [{ userId: { notIn: denyUsers } }, { OR: byRole }] },
      ],
    });
  }
  // Privacy: overwrites never open a private channel to someone not listed
  if (isPrivate) {
    conditions.push({
      user: { ChannelMembership: { some: { channelId: channel.id } } },
    });
  }

  if (conditions.length === 0) return { communityId };
  return {
    communityId,
    OR: [{ user: { role: InstanceRole.OWNER } }, { AND: conditions }],
  };
}

/**
 * Channel VISIBILITY: the one place that answers "which channels can this
 * user see" and "who can see this channel". Every listing, search, mention
 * resolution, unread count, notification, file access check and socket room
 * join uses it, so a hidden channel's name, id and content never reach a
 * user who can't view it. Per-request permission checks go through
 * PermissionsService; both evaluate the same pure functions
 * (channel-permissions.util), so they can't disagree.
 *
 * The instance OWNER sees every channel (same bypass as RbacGuard).
 *
 * A test (channel-visibility.boundary.spec.ts) fails if `isPrivate` or
 * ChannelMembership-based visibility is checked outside the roles module.
 */
@Injectable()
export class ChannelAccessService {
  constructor(
    private readonly databaseService: DatabaseService,
    private readonly permissionsService: PermissionsService,
  ) {}

  /**
   * The moderation rank rule every voice-moderation endpoint enforces
   * (server mute, remove from the call): the actor strictly outranks the
   * target in the channel's community, and the instance owner is above the
   * rule on either side (an owner may act on anyone, but is never a target
   * for someone else).
   *
   * Endpoints behind RbacGuard have already checked the action; this only
   * answers the rank question, and a channel that doesn't exist is a 404.
   */
  async assertMayModerateParticipant(
    actor: { id: string; role: string },
    channelId: string,
    targetId: string,
    verb = 'server mute',
  ): Promise<void> {
    const channel = await this.databaseService.channel.findUnique({
      where: { id: channelId },
      select: { communityId: true },
    });
    if (!channel) throw new NotFoundException('Channel not found');
    if (actor.role === InstanceRole.OWNER) return;
    if (
      !(await this.rankAllowsModeration(
        actor.id,
        channel.communityId,
        targetId,
      ))
    ) {
      throw new ForbiddenException(`You can only ${verb} someone you outrank`);
    }
  }

  /**
   * The subset of `targetIds` whose actor may moderate in this channel: holds
   * MUTE_PARTICIPANT here (channel overwrites and privacy included, as
   * RbacGuard resolves it) and passes the rank rule above. Used by the voice
   * presence GET's per-user `canModerate`, so it never includes the actor.
   */
  async moderatableParticipantIds(
    actor: { id: string; role: string },
    channelId: string,
    targetIds: string[],
  ): Promise<Set<string>> {
    const moderatable = new Set<string>();
    const candidates = targetIds.filter((id) => id !== actor.id);
    if (candidates.length === 0) return moderatable;

    const channel = await this.databaseService.channel.findUnique({
      where: { id: channelId },
      select: { communityId: true },
    });
    if (!channel) return moderatable;

    const isOwner = actor.role === InstanceRole.OWNER;
    if (
      !isOwner &&
      !(await this.permissionsService.verifyActionsForUserAndResource(
        actor.id,
        channelId,
        RbacResourceType.CHANNEL,
        [RbacActions.MUTE_PARTICIPANT],
      ))
    ) {
      return moderatable;
    }

    // An owner is above the rank rule in both directions, including towards
    // another owner; everyone else never moderates an instance owner.
    if (isOwner) {
      for (const id of candidates) moderatable.add(id);
      return moderatable;
    }

    const targets = await this.databaseService.user.findMany({
      where: { id: { in: candidates } },
      select: { id: true, role: true },
    });
    const instanceOwners = new Set(
      targets
        .filter((target) => target.role === InstanceRole.OWNER)
        .map((target) => target.id),
    );
    const ranking = candidates.filter((id) => !instanceOwners.has(id));
    const outranks = await this.permissionsService.outranksMany(
      actor.id,
      ranking,
      channel.communityId,
    );
    for (const id of ranking) {
      if (outranks.get(id)) moderatable.add(id);
    }
    return moderatable;
  }

  /** Whether the actor strictly outranks the target, never the instance owner. */
  private async rankAllowsModeration(
    actorId: string,
    communityId: string,
    targetId: string,
  ): Promise<boolean> {
    const target = await this.databaseService.user.findUnique({
      where: { id: targetId },
      select: { role: true },
    });
    if (target?.role === InstanceRole.OWNER) return false;
    return this.permissionsService.outranks(actorId, targetId, communityId);
  }

  /** Ids of the channels the user can see in the given communities. */
  async visibleChannelIds(
    userId: string,
    communityIds: string | string[],
  ): Promise<string[]> {
    const ids = Array.isArray(communityIds) ? communityIds : [communityIds];
    if (ids.length === 0) return [];
    const [channels, ctx] = await Promise.all([
      this.loadChannels(ids),
      this.loadUserContext(userId, ids),
    ]);
    return channels
      .filter((c) => ctx.isOwner || canViewChannel(this.inputFor(ctx, c)))
      .map((c) => c.id);
  }

  /**
   * What the user may reach right now, read from the database (no cache):
   * which of the given communities they belong to, and the channels they can
   * see in those. Whoever joins sockets to rooms calls this after the join
   * and leaves what is gone, so a change that committed meanwhile can't
   * leave a socket in a room the user lost.
   */
  async currentAccess(
    userId: string,
    communityIds: string[],
  ): Promise<{ communityIds: Set<string>; channelIds: Set<string> }> {
    if (communityIds.length === 0) {
      return { communityIds: new Set(), channelIds: new Set() };
    }
    const memberships = await this.databaseService.membership.findMany({
      where: { userId, communityId: { in: communityIds } },
      select: { communityId: true },
    });
    const member = memberships.map((m) => m.communityId);
    const visible = await this.visibleChannelIds(userId, member);
    return { communityIds: new Set(member), channelIds: new Set(visible) };
  }

  /** Whether the user can see this channel (false if it doesn't exist). */
  async canViewChannel(userId: string, channelId: string): Promise<boolean> {
    const channel = await this.databaseService.channel.findUnique({
      where: { id: channelId },
      select: CHANNEL_PERMISSION_SELECT,
    });
    if (!channel) return false;
    const ctx = await this.loadUserContext(userId, [channel.communityId]);
    return ctx.isOwner || canViewChannel(this.inputFor(ctx, channel));
  }

  /**
   * Users who can see the channel: community members passing the view gate,
   * plus instance owners among them. For notifications and room sync.
   */
  async viewerUserIds(channelId: string): Promise<string[]> {
    const viewers = await this.viewersFilter(channelId);
    if (!viewers) return [];
    const members = await this.databaseService.membership.findMany({
      where: viewers.where,
      select: { userId: true },
    });
    return members.map((m) => m.userId);
  }

  /**
   * The channel's viewers as a membership filter, for listing them in pages
   * without loading the community. Null if the channel doesn't exist.
   */
  async viewersFilter(channelId: string): Promise<{
    communityId: string;
    where: Prisma.MembershipWhereInput;
  } | null> {
    const channel = await this.databaseService.channel.findUnique({
      where: { id: channelId },
      select: CHANNEL_PERMISSION_SELECT,
    });
    if (!channel) return null;
    return {
      communityId: channel.communityId,
      where: viewerWhere(channel),
    };
  }

  /**
   * Who belongs in the channel's socket room: `everyone` when the whole
   * community sees it, otherwise its viewers and the members to remove.
   */
  async roomPlan(channelId: string): Promise<
    | { everyone: true; communityId: string }
    | {
        everyone: false;
        communityId: string;
        viewers: string[];
        nonViewers: string[];
      }
    | null
  > {
    const channel = await this.databaseService.channel.findUnique({
      where: { id: channelId },
      select: CHANNEL_PERMISSION_SELECT,
    });
    if (!channel) return null;
    if (isVisibleToWholeCommunity(channel)) {
      return { everyone: true, communityId: channel.communityId };
    }
    const [members, viewers] = await Promise.all([
      this.databaseService.membership.findMany({
        where: { communityId: channel.communityId },
        select: { userId: true },
      }),
      this.viewerUserIds(channelId),
    ]);
    const viewerSet = new Set(viewers);
    return {
      everyone: false,
      communityId: channel.communityId,
      viewers,
      nonViewers: members.map((m) => m.userId).filter((u) => !viewerSet.has(u)),
    };
  }

  /**
   * Socket room for events about this channel (created, updated, deleted,
   * reordered): the community room when everyone can see it, otherwise the
   * channel room, whose sockets are exactly its viewers.
   */
  audienceRoom(channel: ChannelPermissionRow): string {
    return isVisibleToWholeCommunity(channel)
      ? RoomName.community(channel.communityId)
      : RoomName.channel(channel.id);
  }

  /** audienceRoom for a channel id (the community room if it doesn't exist). */
  async audienceRoomFor(
    channelId: string,
    db: Pick<Prisma.TransactionClient, 'channel'> = this.databaseService,
  ): Promise<string> {
    const channel = await db.channel.findUnique({
      where: { id: channelId },
      select: CHANNEL_PERMISSION_SELECT,
    });
    if (!channel) return RoomName.channel(channelId);
    return this.audienceRoom(channel);
  }

  /**
   * The subset of `candidateIds` who can see the channel. For a channel the
   * whole community sees this is a membership lookup of just the candidates
   * (cheap at any community size); otherwise it intersects with the viewers.
   */
  async filterViewers(
    channelId: string,
    candidateIds: string[],
  ): Promise<string[]> {
    if (candidateIds.length === 0) return [];
    const channel = await this.databaseService.channel.findUnique({
      where: { id: channelId },
      select: CHANNEL_PERMISSION_SELECT,
    });
    if (!channel) return [];
    if (isVisibleToWholeCommunity(channel)) {
      const members = await this.databaseService.membership.findMany({
        where: {
          communityId: channel.communityId,
          userId: { in: candidateIds },
        },
        select: { userId: true },
      });
      const memberSet = new Set(members.map((m) => m.userId));
      return candidateIds.filter((id) => memberSet.has(id));
    }
    const viewers = new Set(await this.viewerUserIds(channelId));
    return candidateIds.filter((id) => viewers.has(id));
  }

  /** Which of `userIds` are on the channel's (private) member list. */
  async channelMemberIds(
    channelId: string,
    userIds: string[],
  ): Promise<string[]> {
    const rows = await this.databaseService.channelMembership.findMany({
      where: { channelId, userId: { in: userIds } },
      select: { userId: true },
    });
    return rows.map((r) => r.userId);
  }

  /** Whether every community member sees the channel (false if missing). */
  async isVisibleToWholeCommunity(channelId: string): Promise<boolean> {
    const channel = await this.databaseService.channel.findUnique({
      where: { id: channelId },
      select: CHANNEL_PERMISSION_SELECT,
    });
    return !!channel && isVisibleToWholeCommunity(channel);
  }

  /** Channels whose events may go to the whole community room. */
  async publicChannelIds(communityId: string): Promise<Set<string>> {
    const channels = await this.loadChannels([communityId]);
    return new Set(
      channels.filter((c) => isVisibleToWholeCommunity(c)).map((c) => c.id),
    );
  }

  /** Compact capabilities for every channel the user can see in a community. */
  async communityCapabilities(
    userId: string,
    communityId: string,
  ): Promise<ChannelCapabilitiesResult[]> {
    const [channels, ctx, roles] = await Promise.all([
      this.loadChannels([communityId]),
      this.loadUserContext(userId, [communityId]),
      this.loadRoles(communityId),
    ]);
    return channels
      .map((c) => this.capabilitiesFor(ctx, c, roles))
      .filter((c) => c.view);
  }

  /** Compact capabilities for one channel (the guard has checked view). */
  async channelCapabilities(
    userId: string,
    channelId: string,
  ): Promise<ChannelCapabilitiesResult | null> {
    const channel = await this.databaseService.channel.findUnique({
      where: { id: channelId },
      select: CHANNEL_PERMISSION_SELECT,
    });
    if (!channel) return null;
    const [ctx, roles] = await Promise.all([
      this.loadUserContext(userId, [channel.communityId]),
      this.loadRoles(channel.communityId),
    ]);
    return this.capabilitiesFor(ctx, channel, roles);
  }

  // ---------------------------------------------------------------------

  // `restricted` ignores role and member denies of READ_CHANNEL (the API can't store them yet)
  private capabilitiesFor(
    ctx: UserContext,
    channel: ChannelPermissionRow,
    roles: PostingRole[],
  ): ChannelCapabilitiesResult {
    const posting = () => postingRoleNames(roles, channel.overwrites);
    if (ctx.isOwner) {
      return {
        channelId: channel.id,
        ...ALL_CAPABILITIES,
        timedOutUntil: null,
        postingRoleNames: posting(),
        restricted: !isVisibleToWholeCommunity(channel),
      };
    }
    const caps = toCapabilities(this.inputFor(ctx, channel));
    return {
      channelId: channel.id,
      ...caps,
      timedOutUntil: ctx.timeoutsByCommunity.get(channel.communityId) ?? null,
      // Nothing about a channel the user can't see
      postingRoleNames: caps.view ? posting() : [],
      restricted: !isVisibleToWholeCommunity(channel),
    };
  }

  /** The community's roles, for postingRoleNames. */
  private async loadRoles(communityId: string): Promise<PostingRole[]> {
    const roles = await this.databaseService.role.findMany({
      where: { communityId },
      select: { id: true, name: true, position: true, actions: true },
    });
    return roles ?? [];
  }

  private inputFor(
    ctx: UserContext,
    channel: ChannelPermissionRow,
  ): ChannelPermissionInput {
    return {
      userId: ctx.userId,
      baseActions: ctx.actionsByCommunity.get(channel.communityId) ?? [],
      roleIds: ctx.roleIdsByCommunity.get(channel.communityId) ?? [],
      isCommunityMember: ctx.memberOf.has(channel.communityId),
      isPrivate: channel.isPrivate,
      hasChannelMembership: ctx.channelMemberships.has(channel.id),
      overwrites: channel.overwrites,
      timedOut: ctx.timeoutsByCommunity.has(channel.communityId),
    };
  }

  private loadChannels(
    communityIds: string[],
  ): Promise<ChannelPermissionRow[]> {
    return this.databaseService.channel.findMany({
      where: { communityId: { in: communityIds } },
      select: CHANNEL_PERMISSION_SELECT,
    });
  }

  private async loadUserContext(
    userId: string,
    communityIds: string[],
  ): Promise<UserContext> {
    const [user, memberships, userRoles, channelMemberships, timeouts] =
      await Promise.all([
        this.databaseService.user.findUnique({
          where: { id: userId },
          select: { role: true },
        }),
        this.databaseService.membership.findMany({
          where: { userId, communityId: { in: communityIds } },
          select: { communityId: true },
        }),
        this.databaseService.userRoles.findMany({
          where: {
            userId,
            communityId: { in: communityIds },
            isInstanceRole: false,
          },
          select: {
            communityId: true,
            roleId: true,
            role: { select: { actions: true } },
          },
        }),
        this.databaseService.channelMembership.findMany({
          where: { userId, channel: { communityId: { in: communityIds } } },
          select: { channelId: true },
        }),
        this.databaseService.communityTimeout.findMany({
          where: {
            userId,
            communityId: { in: communityIds },
            expiresAt: { gt: new Date() },
          },
          select: { communityId: true, expiresAt: true },
        }),
      ]);

    const actionsByCommunity = new Map<string, RbacActions[]>();
    const roleIdsByCommunity = new Map<string, string[]>();
    for (const ur of userRoles) {
      if (!ur.communityId) continue;
      actionsByCommunity.set(ur.communityId, [
        ...(actionsByCommunity.get(ur.communityId) ?? []),
        ...ur.role.actions,
      ]);
      roleIdsByCommunity.set(ur.communityId, [
        ...(roleIdsByCommunity.get(ur.communityId) ?? []),
        ur.roleId,
      ]);
    }

    return {
      userId,
      isOwner: user?.role === InstanceRole.OWNER,
      memberOf: new Set(memberships.map((m) => m.communityId)),
      actionsByCommunity,
      roleIdsByCommunity,
      channelMemberships: new Set(channelMemberships.map((m) => m.channelId)),
      timeoutsByCommunity: new Map(
        timeouts.map((t) => [t.communityId, t.expiresAt]),
      ),
    };
  }
}
