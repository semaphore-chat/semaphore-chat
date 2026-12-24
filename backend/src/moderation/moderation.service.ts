import {
  Injectable,
  Logger,
  ForbiddenException,
  NotFoundException,
  ConflictException,
} from '@nestjs/common';
import { EventEmitter2 } from '@nestjs/event-emitter';
import { InjectQueue } from '@nestjs/bullmq';
import { Queue } from 'bullmq';
import {
  TIMEOUT_EXPIRY_QUEUE,
  timeoutExpiryJobId,
} from '@/jobs/jobs.constants';
import { TimeoutExpiryJobData } from '@/jobs/jobs.types';
import { DatabaseService } from '@/database/database.service';
import { CommunityRolesService } from '@/roles/community-roles.service';
import { MembershipService } from '@/membership/membership.service';
import { WebsocketService } from '@/websocket/websocket.service';
import { ServerEvents } from '@semaphore-chat/shared';
import { RoomEvents } from '@/rooms/room-subscription.events';
import { RoomName } from '@/common/utils/room-name.util';
import {
  MESSAGE_INCLUDE_WITH_REPLY,
  toMessageDto,
} from '@/messages/message.mapper';
import {
  NotificationsService,
  REMOVED_NOTIFICATION_SELECT,
} from '@/notifications/notifications.service';
import { PinnedMessageDto } from './dto/moderation-response.dto';
import { PUBLIC_USER_SELECT } from '@/common/constants/user-select.constant';
import {
  ModerationAction,
  Prisma,
  CommunityBan,
  CommunityTimeout,
  InstanceRole,
  RbacActions,
} from '@prisma/client';
import { RbacResourceType } from '@/auth/rbac-resource.decorator';
import { PermissionsCacheService } from '@/roles/permissions-cache.service';
import { PermissionsService } from '@/roles/permissions.service';
import { removeCommunityMemberData } from '@/membership/member-removal.util';
import {
  lockCommunityShared,
  lockMembershipForRemoval,
  lockUserForMembership,
} from '@/channels/channel-lock.util';

@Injectable()
export class ModerationService {
  private readonly logger = new Logger(ModerationService.name);

  constructor(
    private readonly databaseService: DatabaseService,
    private readonly communityRolesService: CommunityRolesService,
    private readonly membershipService: MembershipService,
    private readonly websocketService: WebsocketService,
    private readonly eventEmitter: EventEmitter2,
    private readonly permissionsCacheService: PermissionsCacheService,
    private readonly permissionsService: PermissionsService,
    private readonly notificationsService: NotificationsService,
    @InjectQueue(TIMEOUT_EXPIRY_QUEUE)
    private readonly timeoutExpiryQueue: Queue<TimeoutExpiryJobData>,
  ) {}

  /**
   * Get the user's best (lowest) role position in a community.
   * Lower position = higher rank (Community Admin = 10, Member = 100).
   * Users with no roles rank below everyone.
   */
  private async getUserBestRolePosition(
    userId: string,
    communityId: string,
  ): Promise<number> {
    const userRoles = await this.communityRolesService.getUserRolesForCommunity(
      userId,
      communityId,
    );

    if (userRoles.roles.length === 0) {
      return Number.MAX_SAFE_INTEGER;
    }

    return Math.min(...userRoles.roles.map((role) => role.position));
  }

  /**
   * Check if moderator can moderate target user based on role position hierarchy.
   * Lower position = higher rank; moderator must strictly outrank target.
   * Nobody outranks the instance owner.
   */
  private async canModerate(
    moderatorId: string,
    targetUserId: string,
    communityId: string,
  ): Promise<boolean> {
    const owners = await this.permissionsService.instanceOwnerIds([
      targetUserId,
    ]);
    if (owners.has(targetUserId)) return false;
    const moderatorPosition = await this.getUserBestRolePosition(
      moderatorId,
      communityId,
    );
    const targetPosition = await this.getUserBestRolePosition(
      targetUserId,
      communityId,
    );

    // Lower position = higher rank; moderator must strictly outrank target.
    return (
      moderatorPosition !== Number.MAX_SAFE_INTEGER &&
      moderatorPosition < targetPosition
    );
  }

  /**
   * Ban, kick and timeout share the rank rule (as unban, lifting a timeout and
   * membership removal do). The instance owner is above it, as above every
   * RBAC check — but nobody moderates themselves: without the bypass the rank
   * equality already refuses it, and with it the owner is still a member of the
   * community like anyone.
   */
  private async assertMayModerate(
    moderatorId: string,
    targetUserId: string,
    communityId: string,
    moderatorRole: string | undefined,
    message: string,
  ): Promise<void> {
    if (moderatorRole === InstanceRole.OWNER && targetUserId !== moderatorId) {
      return;
    }
    if (!(await this.canModerate(moderatorId, targetUserId, communityId))) {
      throw new ForbiddenException(message);
    }
  }

  /**
   * Create a moderation log entry
   */
  private async createModerationLog(params: {
    communityId: string;
    moderatorId: string;
    action: ModerationAction;
    targetUserId?: string;
    targetMessageId?: string;
    reason?: string;
    metadata?: Prisma.InputJsonValue;
  }): Promise<void> {
    await this.databaseService.moderationLog.create({
      data: {
        communityId: params.communityId,
        moderatorId: params.moderatorId,
        action: params.action,
        targetUserId: params.targetUserId,
        targetMessageId: params.targetMessageId,
        reason: params.reason,
        metadata: params.metadata,
      },
    });
  }

  // =========================================
  // BAN METHODS
  // =========================================

  async banUser(
    communityId: string,
    userId: string,
    moderatorId: string,
    reason?: string,
    expiresAt?: Date,
    moderatorRole?: string,
  ): Promise<void> {
    // Check role hierarchy
    await this.assertMayModerate(
      moderatorId,
      userId,
      communityId,
      moderatorRole,
      'Cannot ban a user with equal or higher role',
    );

    // Someone who already left can be banned too: only the user must exist
    const user = await this.databaseService.user.findUnique({
      where: { id: userId },
      select: { id: true },
    });
    if (!user) {
      throw new NotFoundException('User not found');
    }

    const removed = await this.databaseService.$transaction(async (tx) => {
      if (!(await lockCommunityShared(tx, communityId))) {
        throw new NotFoundException('Community not found');
      }
      // A join of this user waits until the ban commits, or has committed
      await lockUserForMembership(tx, userId);

      // A temporary ban that ran out doesn't count
      const existingBan = await tx.communityBan.findUnique({
        where: { communityId_userId: { communityId, userId } },
        select: { active: true, expiresAt: true },
      });
      if (
        existingBan?.active &&
        (!existingBan.expiresAt || existingBan.expiresAt > new Date())
      ) {
        throw new ConflictException('User is already banned');
      }

      // Locked so a leave or kick under way finishes first: the ban stands
      // whether or not there is still a membership to remove
      const isMember = await lockMembershipForRemoval(tx, userId, communityId);

      // Create or update ban record
      await tx.communityBan.upsert({
        where: { communityId_userId: { communityId, userId } },
        create: {
          communityId,
          userId,
          moderatorId,
          reason,
          expiresAt,
          active: true,
        },
        // Nulls, not undefined: the old ban's reason and expiry must not stay
        update: {
          moderatorId,
          reason: reason ?? null,
          expiresAt: expiresAt ?? null,
          active: true,
          createdAt: new Date(),
        },
      });

      // Remove user from community (kick), if they are still in it
      if (isMember) {
        await this.removeMemberInternal(tx, userId, communityId);
      }

      // Log the action within the transaction
      await tx.moderationLog.create({
        data: {
          communityId,
          moderatorId,
          action: ModerationAction.BAN_USER,
          targetUserId: userId,
          reason,
          metadata: { expiresAt: expiresAt?.toISOString() },
        },
      });
      return isMember;
    });

    // removeMemberInternal removed role assignments via a raw
    // tx.userRoles.deleteMany (bypasses CommunityRolesService, so it doesn't
    // self-bump) — invalidate the banned user's cached permissions now
    // that the transaction committed.
    await this.permissionsCacheService.bumpUserEpoch(userId);

    // Emit to user's personal room BEFORE removing from community rooms
    // so the banned user receives the event
    const banPayload = {
      communityId,
      userId,
      moderatorId,
      reason,
      expiresAt: expiresAt?.toISOString(),
    };
    // Only to someone the ban removed: anyone else never needs to hear a
    // moderator's reason text
    if (removed) {
      this.websocketService.sendToRoom(
        RoomName.user(userId),
        ServerEvents.USER_BANNED,
        banPayload,
      );
    }

    // Remove user's sockets from community rooms before the community-wide
    // event, so the banned user cannot receive it a second time.
    await this.eventEmitter.emitAsync(RoomEvents.MODERATION_USER_BANNED, {
      userId,
      communityId,
    });

    this.logger.log(
      `User ${userId} banned from community ${communityId} by ${moderatorId}`,
    );

    // Emit WebSocket event to community (for other members). Who banned them
    // and why stay with the target and the moderation log.
    this.websocketService.sendToRoom(
      RoomName.community(communityId),
      ServerEvents.USER_BANNED,
      { communityId, userId, expiresAt: banPayload.expiresAt },
    );
  }

  /**
   * Why `viewerId` may not lift a ban or timeout `setById` put on `userId`, or
   * null when they may: nobody lifts their own, or one set by a higher role
   * (the instance owner is above both).
   */
  private async liftRefusal(
    communityId: string,
    userId: string,
    setById: string | null,
    viewerId: string,
    viewerRole: string | undefined,
  ): Promise<'own' | 'higher' | null> {
    if (viewerRole === InstanceRole.OWNER) return null;
    if (userId === viewerId) return 'own';
    if (
      setById &&
      setById !== viewerId &&
      (await this.getUserBestRolePosition(setById, communityId)) <
        (await this.getUserBestRolePosition(viewerId, communityId))
    ) {
      return 'higher';
    }
    return null;
  }

  async unbanUser(
    communityId: string,
    userId: string,
    moderatorId: string,
    reason?: string,
    moderatorRole?: string,
  ): Promise<void> {
    const ban = await this.databaseService.communityBan.findUnique({
      where: { communityId_userId: { communityId, userId } },
    });

    if (!ban || !ban.active) {
      throw new NotFoundException('User is not banned');
    }

    // The same rule as lifting a timeout
    const refusal = await this.liftRefusal(
      communityId,
      userId,
      ban.moderatorId,
      moderatorId,
      moderatorRole,
    );
    if (refusal === 'own') {
      throw new ForbiddenException('You cannot lift your own ban');
    }
    if (refusal === 'higher') {
      throw new ForbiddenException('Cannot lift a ban set by a higher role');
    }

    await this.databaseService.communityBan.update({
      where: { communityId_userId: { communityId, userId } },
      data: { active: false },
    });

    // Log the action
    await this.createModerationLog({
      communityId,
      moderatorId,
      action: ModerationAction.UNBAN_USER,
      targetUserId: userId,
      reason,
    });

    this.logger.log(
      `User ${userId} unbanned from community ${communityId} by ${moderatorId}`,
    );

    // The ban list and moderation log changed for everyone who can see them
    // (the same community-wide audience as USER_BANNED). Who lifted it is in
    // the log, for those who may read it.
    this.websocketService.sendToRoom(
      RoomName.community(communityId),
      ServerEvents.USER_UNBANNED,
      { communityId, userId },
    );
  }

  async isUserBanned(communityId: string, userId: string): Promise<boolean> {
    const ban = await this.databaseService.communityBan.findUnique({
      where: { communityId_userId: { communityId, userId } },
    });

    if (!ban || !ban.active) {
      return false;
    }

    // Check if ban has expired
    if (ban.expiresAt && ban.expiresAt < new Date()) {
      await this.deactivateExpiredBan(ban.id);
      return false;
    }

    return true;
  }

  /**
   * Deactivate a ban only if it is still expired: a moderator may have renewed
   * it meanwhile (same row).
   */
  private async deactivateExpiredBan(id: string): Promise<void> {
    await this.databaseService.communityBan.updateMany({
      where: { id, expiresAt: { lt: new Date() } },
      data: { active: false },
    });
  }

  async getBanList(communityId: string) {
    const bans = await this.databaseService.communityBan.findMany({
      where: { communityId, active: true },
      orderBy: { createdAt: 'desc' },
    });

    // Filter out expired bans and auto-expire them
    const activeBans: CommunityBan[] = [];
    for (const ban of bans) {
      if (ban.expiresAt && ban.expiresAt < new Date()) {
        await this.deactivateExpiredBan(ban.id);
      } else {
        activeBans.push(ban);
      }
    }

    // Enrich with user data
    const userIds = [
      ...new Set(
        activeBans
          .flatMap((b) => [b.userId, b.moderatorId])
          .filter((id): id is string => id != null),
      ),
    ];
    const users = await this.databaseService.user.findMany({
      where: { id: { in: userIds } },
      select: PUBLIC_USER_SELECT,
    });
    const userMap = new Map(users.map((u) => [u.id, u]));

    return activeBans.map((ban) => ({
      ...ban,
      user: userMap.get(ban.userId) ?? null,
      moderator: ban.moderatorId
        ? (userMap.get(ban.moderatorId) ?? null)
        : null,
    }));
  }

  // =========================================
  // KICK METHODS
  // =========================================

  async kickUser(
    communityId: string,
    userId: string,
    moderatorId: string,
    reason?: string,
    moderatorRole?: string,
  ): Promise<void> {
    // Check role hierarchy
    await this.assertMayModerate(
      moderatorId,
      userId,
      communityId,
      moderatorRole,
      'Cannot kick a user with equal or higher role',
    );

    // Check if user is member
    const isMember = await this.membershipService.isMember(userId, communityId);
    if (!isMember) {
      throw new NotFoundException('User is not a member of this community');
    }

    await this.databaseService.$transaction(async (tx) => {
      if (!(await lockCommunityShared(tx, communityId))) {
        throw new NotFoundException('Community not found');
      }
      await this.removeMemberInternal(tx, userId, communityId);

      // Log the action within the transaction
      await tx.moderationLog.create({
        data: {
          communityId,
          moderatorId,
          action: ModerationAction.KICK_USER,
          targetUserId: userId,
          reason,
        },
      });
    });

    // removeMemberInternal removed role assignments via a raw
    // tx.userRoles.deleteMany (bypasses CommunityRolesService, so it doesn't
    // self-bump) — invalidate the kicked user's cached permissions now
    // that the transaction committed.
    await this.permissionsCacheService.bumpUserEpoch(userId);

    // Emit to user's personal room BEFORE removing from community rooms
    // so the kicked user receives the event
    const kickPayload = {
      communityId,
      userId,
      moderatorId,
      reason,
    };
    this.websocketService.sendToRoom(
      RoomName.user(userId),
      ServerEvents.USER_KICKED,
      kickPayload,
    );

    // Remove user's sockets from community rooms before the community-wide
    // event, so the kicked user cannot receive it a second time.
    await this.eventEmitter.emitAsync(RoomEvents.MODERATION_USER_KICKED, {
      userId,
      communityId,
    });

    this.logger.log(
      `User ${userId} kicked from community ${communityId} by ${moderatorId}`,
    );

    // Emit WebSocket event to community (for other members). Who kicked them
    // and why stay with the target and the moderation log.
    this.websocketService.sendToRoom(
      RoomName.community(communityId),
      ServerEvents.USER_KICKED,
      { communityId, userId },
    );
  }

  /**
   * Internal method to remove a member (used by both kick and ban)
   */
  private async removeMemberInternal(
    tx: Parameters<Parameters<typeof this.databaseService.$transaction>[0]>[0],
    userId: string,
    communityId: string,
  ): Promise<void> {
    await removeCommunityMemberData(tx, userId, communityId);
  }

  // =========================================
  // TIMEOUT METHODS
  // =========================================

  async timeoutUser(
    communityId: string,
    userId: string,
    moderatorId: string,
    durationSeconds: number,
    reason?: string,
    moderatorRole?: string,
  ): Promise<void> {
    // Check role hierarchy
    await this.assertMayModerate(
      moderatorId,
      userId,
      communityId,
      moderatorRole,
      'Cannot timeout a user with equal or higher role',
    );

    // Check if user is member
    const isMember = await this.membershipService.isMember(userId, communityId);
    if (!isMember) {
      throw new NotFoundException('User is not a member of this community');
    }

    const expiresAt = new Date(Date.now() + durationSeconds * 1000);

    // A timeout being replaced has an expiry job to cancel
    const previous = await this.databaseService.communityTimeout.findUnique({
      where: { communityId_userId: { communityId, userId } },
      select: { expiresAt: true },
    });

    // Create or update timeout
    await this.databaseService.communityTimeout.upsert({
      where: { communityId_userId: { communityId, userId } },
      create: {
        communityId,
        userId,
        moderatorId,
        reason,
        expiresAt,
      },
      update: {
        moderatorId,
        reason,
        expiresAt,
        createdAt: new Date(),
      },
    });

    // Log the action
    await this.createModerationLog({
      communityId,
      moderatorId,
      action: ModerationAction.TIMEOUT_USER,
      targetUserId: userId,
      reason,
      metadata: { durationSeconds, expiresAt: expiresAt.toISOString() },
    });

    this.logger.log(
      `User ${userId} timed out for ${durationSeconds}s in community ${communityId} by ${moderatorId}`,
    );

    // The target hears who timed them out and why; the community only that
    // they are (the moderation log keeps the rest)
    const timeoutPayload = {
      communityId,
      userId,
      durationSeconds,
      expiresAt: expiresAt.toISOString(),
    };
    this.websocketService.sendToRoom(
      RoomName.user(userId),
      ServerEvents.USER_TIMED_OUT,
      { ...timeoutPayload, moderatorId, reason },
    );
    this.websocketService.sendToRoom(
      RoomName.community(communityId),
      ServerEvents.USER_TIMED_OUT,
      timeoutPayload,
    );

    // Voice: make them listen-only right away in any call they're in
    await this.eventEmitter.emitAsync(RoomEvents.MODERATION_TIMEOUT_CHANGED, {
      userId,
      communityId,
    });

    // ...and give their voice back when it ends, even if they stay connected
    if (previous && previous.expiresAt.getTime() !== expiresAt.getTime()) {
      await this.cancelTimeoutExpiry(communityId, userId, previous.expiresAt);
    }
    await this.scheduleTimeoutExpiry(
      communityId,
      userId,
      expiresAt,
      moderatorId,
    );
  }

  /**
   * Queue the delayed job that restores a connected user's voice grants when
   * their timeout ends (TimeoutExpiryProcessor). The id is deterministic per
   * user, community and expiry, so a duplicate add is a no-op. Best effort:
   * the timeout itself is already applied, and a rejoin restores voice too.
   */
  private async scheduleTimeoutExpiry(
    communityId: string,
    userId: string,
    expiresAt: Date,
    moderatorId: string,
  ): Promise<void> {
    try {
      await this.timeoutExpiryQueue.add(
        'expire',
        {
          userId,
          communityId,
          expiresAt: expiresAt.toISOString(),
          moderatorId,
        },
        {
          jobId: timeoutExpiryJobId(communityId, userId, expiresAt),
          delay: Math.max(0, expiresAt.getTime() - Date.now()),
        },
      );
    } catch (error) {
      this.logger.error(
        `Failed to schedule timeout expiry of ${userId} in community ${communityId}`,
        error,
      );
    }
  }

  /** Drop the expiry job of a timeout that was lifted or replaced (best effort). */
  private async cancelTimeoutExpiry(
    communityId: string,
    userId: string,
    expiresAt: Date,
  ): Promise<void> {
    try {
      await this.timeoutExpiryQueue.remove(
        timeoutExpiryJobId(communityId, userId, expiresAt),
      );
    } catch (error) {
      this.logger.warn(
        `Failed to cancel timeout expiry job of ${userId} in community ${communityId}: ${
          error instanceof Error ? error.message : String(error)
        }`,
      );
    }
  }

  async removeTimeout(
    communityId: string,
    userId: string,
    moderatorId: string,
    reason?: string,
    moderatorRole?: string,
  ): Promise<void> {
    const timeout = await this.databaseService.communityTimeout.findUnique({
      where: { communityId_userId: { communityId, userId } },
    });

    if (!timeout) {
      throw new NotFoundException('User is not timed out');
    }

    // Serving a timeout, or set by a higher rank: not yours to lift
    const refusal = await this.liftRefusal(
      communityId,
      userId,
      timeout.moderatorId,
      moderatorId,
      moderatorRole,
    );
    if (refusal === 'own') {
      throw new ForbiddenException('You cannot lift your own timeout');
    }
    if (refusal === 'higher') {
      throw new ForbiddenException(
        'Cannot lift a timeout set by a higher role',
      );
    }

    await this.databaseService.communityTimeout.delete({
      where: { communityId_userId: { communityId, userId } },
    });

    // Log the action
    await this.createModerationLog({
      communityId,
      moderatorId,
      action: ModerationAction.REMOVE_TIMEOUT,
      targetUserId: userId,
      reason,
    });

    this.logger.log(
      `Timeout removed for user ${userId} in community ${communityId} by ${moderatorId}`,
    );

    // The target hears who lifted it and why; the community only that it is
    this.websocketService.sendToRoom(
      RoomName.user(userId),
      ServerEvents.TIMEOUT_REMOVED,
      { communityId, userId, moderatorId, reason },
    );
    this.websocketService.sendToRoom(
      RoomName.community(communityId),
      ServerEvents.TIMEOUT_REMOVED,
      { communityId, userId },
    );

    // Voice: restore what they may publish in any call they're in
    await this.eventEmitter.emitAsync(RoomEvents.MODERATION_TIMEOUT_CHANGED, {
      userId,
      communityId,
    });
    await this.cancelTimeoutExpiry(communityId, userId, timeout.expiresAt);
  }

  /**
   * Delete a timeout only if it is still expired: another request may have
   * deleted it already, or a moderator renewed it (same row).
   */
  private async deleteExpiredTimeout(id: string): Promise<void> {
    await this.databaseService.communityTimeout.deleteMany({
      where: { id, expiresAt: { lt: new Date() } },
    });
  }

  /** The timeout in force, if any. An expired one is cleaned up on the way. */
  private async activeTimeout(
    communityId: string,
    userId: string,
  ): Promise<CommunityTimeout | null> {
    const timeout = await this.databaseService.communityTimeout.findUnique({
      where: { communityId_userId: { communityId, userId } },
    });

    if (!timeout) return null;

    // Check if timeout has expired
    if (timeout.expiresAt < new Date()) {
      // Auto-clean expired timeout
      await this.deleteExpiredTimeout(timeout.id);
      return null;
    }

    return timeout;
  }

  async isUserTimedOut(
    communityId: string,
    userId: string,
  ): Promise<{ isTimedOut: boolean; expiresAt?: Date }> {
    const timeout = await this.activeTimeout(communityId, userId);
    if (!timeout) return { isTimedOut: false };
    return { isTimedOut: true, expiresAt: timeout.expiresAt };
  }

  /**
   * `isUserTimedOut`, plus, for a viewer with TIMEOUT_USER, whether they may
   * lift it (see liftRefusal).
   */
  async getTimeoutStatus(
    communityId: string,
    userId: string,
    viewerId: string,
    viewerRole?: string,
  ): Promise<{ isTimedOut: boolean; expiresAt?: Date; canLift?: boolean }> {
    const timeout = await this.activeTimeout(communityId, userId);
    if (!timeout) return { isTimedOut: false };
    // `canLift` hints at the setter's rank: only for those who could lift it
    const mayTimeOut =
      viewerRole === InstanceRole.OWNER ||
      (await this.permissionsService.verifyActionsForUserAndResource(
        viewerId,
        communityId,
        RbacResourceType.COMMUNITY,
        [RbacActions.TIMEOUT_USER],
      ));
    if (!mayTimeOut) {
      return { isTimedOut: true, expiresAt: timeout.expiresAt };
    }
    const refusal = await this.liftRefusal(
      communityId,
      userId,
      timeout.moderatorId,
      viewerId,
      viewerRole,
    );
    return {
      isTimedOut: true,
      expiresAt: timeout.expiresAt,
      canLift: refusal === null,
    };
  }

  async getTimeoutList(communityId: string) {
    const timeouts = await this.databaseService.communityTimeout.findMany({
      where: { communityId },
      orderBy: { createdAt: 'desc' },
    });

    // Filter out and auto-clean expired timeouts
    const activeTimeouts: CommunityTimeout[] = [];
    for (const timeout of timeouts) {
      if (timeout.expiresAt < new Date()) {
        await this.deleteExpiredTimeout(timeout.id);
      } else {
        activeTimeouts.push(timeout);
      }
    }

    // Enrich with user data
    const userIds = [
      ...new Set(
        activeTimeouts
          .flatMap((t) => [t.userId, t.moderatorId])
          .filter((id): id is string => id != null),
      ),
    ];
    const users = await this.databaseService.user.findMany({
      where: { id: { in: userIds } },
      select: PUBLIC_USER_SELECT,
    });
    const userMap = new Map(users.map((u) => [u.id, u]));

    return activeTimeouts.map((timeout) => ({
      ...timeout,
      user: userMap.get(timeout.userId) ?? null,
      moderator: timeout.moderatorId
        ? (userMap.get(timeout.moderatorId) ?? null)
        : null,
    }));
  }

  // =========================================
  // MESSAGE PINNING METHODS
  // =========================================

  async pinMessage(
    messageId: string,
    moderatorId: string,
    reason?: string,
  ): Promise<void> {
    const message = await this.databaseService.message.findUnique({
      where: { id: messageId },
      include: { channel: true },
    });

    // A message a moderator deleted keeps its row
    if (!message || message.deletedAt) {
      throw new NotFoundException('Message not found');
    }

    if (!message.channel) {
      throw new ForbiddenException('Cannot pin direct messages');
    }

    if (message.pinned) {
      throw new ConflictException('Message is already pinned');
    }

    // Conditional, so two requests can't both pass the check above
    const { count } = await this.databaseService.message.updateMany({
      where: { id: messageId, pinned: false, deletedAt: null },
      data: {
        pinned: true,
        pinnedAt: new Date(),
        pinnedBy: moderatorId,
      },
    });
    if (count === 0) {
      throw new ConflictException('Message is already pinned');
    }

    // Sent before the log is written, so events keep the order of the updates
    this.websocketService.sendToRoom(
      message.channelId!,
      ServerEvents.MESSAGE_PINNED,
      {
        messageId,
        // Non-null: the `!message.channel` check above already rejected
        // DM messages, so a channel message always has a channelId.
        channelId: message.channelId!,
        pinnedBy: moderatorId,
        pinnedAt: new Date().toISOString(),
      },
    );

    // Log the action
    await this.createModerationLog({
      communityId: message.channel.communityId,
      moderatorId,
      action: ModerationAction.PIN_MESSAGE,
      targetMessageId: messageId,
      reason,
    });

    this.logger.log(`Message ${messageId} pinned by ${moderatorId}`);
  }

  async unpinMessage(
    messageId: string,
    moderatorId: string,
    reason?: string,
  ): Promise<void> {
    const message = await this.databaseService.message.findUnique({
      where: { id: messageId },
      include: { channel: true },
    });

    if (!message) {
      throw new NotFoundException('Message not found');
    }

    if (!message.channel) {
      throw new ForbiddenException('Cannot unpin direct messages');
    }

    if (!message.pinned) {
      throw new ConflictException('Message is not pinned');
    }

    // Conditional, so two requests can't both pass the check above
    const { count } = await this.databaseService.message.updateMany({
      where: { id: messageId, pinned: true },
      data: {
        pinned: false,
        pinnedAt: null,
        pinnedBy: null,
      },
    });
    if (count === 0) {
      throw new ConflictException('Message is not pinned');
    }

    // Sent before the log is written, so events keep the order of the updates
    this.websocketService.sendToRoom(
      message.channelId!,
      ServerEvents.MESSAGE_UNPINNED,
      {
        messageId,
        // Non-null: the `!message.channel` check above already rejected
        // DM messages, so a channel message always has a channelId.
        channelId: message.channelId!,
        unpinnedBy: moderatorId,
      },
    );

    // Log the action
    await this.createModerationLog({
      communityId: message.channel.communityId,
      moderatorId,
      action: ModerationAction.UNPIN_MESSAGE,
      targetMessageId: messageId,
      reason,
    });

    this.logger.log(`Message ${messageId} unpinned by ${moderatorId}`);
  }

  async getPinnedMessages(channelId: string): Promise<PinnedMessageDto[]> {
    // Note: Deleted messages should have pinned set to false when deleted.
    const messages = await this.databaseService.message.findMany({
      where: {
        channelId,
        pinned: true,
      },
      orderBy: { pinnedAt: 'asc' },
      include: MESSAGE_INCLUDE_WITH_REPLY,
    });

    // Filter out deleted messages in memory (handles both null and undefined)
    const activeMessages = messages.filter((m) => !m.deletedAt);

    if (activeMessages.length === 0) {
      return [];
    }

    // Fetch authors for enrichment
    const authorIds = new Set<string>();
    activeMessages.forEach((message) => {
      if (message.authorId) authorIds.add(message.authorId);
    });

    const authors = await this.databaseService.user.findMany({
      where: { id: { in: Array.from(authorIds) } },
      select: {
        id: true,
        username: true,
        displayName: true,
        avatarUrl: true,
      },
    });

    const authorMap = new Map(authors.map((author) => [author.id, author]));

    return activeMessages.map((message) => ({
      ...toMessageDto(message),
      author: message.authorId
        ? (authorMap.get(message.authorId) ?? null)
        : null,
    }));
  }

  // =========================================
  // MESSAGE DELETION METHODS
  // =========================================

  async deleteMessageAsMod(
    messageId: string,
    moderatorId: string,
    reason?: string,
  ): Promise<void> {
    const message = await this.databaseService.message.findUnique({
      where: { id: messageId },
      include: { channel: true },
    });

    if (!message) {
      throw new NotFoundException('Message not found');
    }

    if (!message.channel) {
      throw new ForbiddenException(
        'Cannot delete direct messages as moderator',
      );
    }

    if (message.deletedAt) {
      throw new ConflictException('Message is already deleted');
    }

    // Soft delete the message. Its notifications go, as with a delete.
    const lost = await this.databaseService.$transaction(async (tx) => {
      await tx.message.update({
        where: { id: messageId },
        data: {
          deletedAt: new Date(),
          deletedBy: moderatorId,
          deletedByReason: reason,
        },
      });
      const rows = await tx.notification.findMany({
        where: { messageId },
        select: REMOVED_NOTIFICATION_SELECT,
      });
      await tx.notification.deleteMany({ where: { messageId } });
      return rows;
    });
    this.notificationsService.announceRemoved(lost);

    // Log the action
    await this.createModerationLog({
      communityId: message.channel.communityId,
      moderatorId,
      action: ModerationAction.DELETE_MESSAGE,
      targetMessageId: messageId,
      reason,
      metadata: { authorId: message.authorId },
    });

    this.logger.log(`Message ${messageId} deleted by moderator ${moderatorId}`);

    // Emit WebSocket event to channel so clients remove the message in real-time
    this.websocketService.sendToRoom(
      message.channelId!,
      ServerEvents.DELETE_MESSAGE,
      {
        messageId,
        channelId: message.channelId,
        directMessageGroupId: null,
        removal: 'soft',
      },
    );
  }

  // =========================================
  // MODERATION LOGS
  // =========================================

  async getModerationLogs(
    communityId: string,
    options?: {
      limit?: number;
      offset?: number;
      action?: ModerationAction;
    },
  ) {
    const { limit = 50, offset = 0, action } = options ?? {};

    const where: { communityId: string; action?: ModerationAction } = {
      communityId,
    };
    if (action) {
      where.action = action;
    }

    const [logs, total] = await Promise.all([
      this.databaseService.moderationLog.findMany({
        where,
        orderBy: { createdAt: 'desc' },
        skip: offset,
        take: limit,
      }),
      this.databaseService.moderationLog.count({ where }),
    ]);

    // Enrich with user data
    const userIds = [
      ...new Set(
        logs
          .flatMap((l) => [l.moderatorId, l.targetUserId])
          .filter((id): id is string => id != null),
      ),
    ];
    const users = await this.databaseService.user.findMany({
      where: { id: { in: userIds } },
      select: PUBLIC_USER_SELECT,
    });
    const userMap = new Map(users.map((u) => [u.id, u]));

    const enrichedLogs = logs.map((log) => ({
      ...log,
      moderator: log.moderatorId
        ? (userMap.get(log.moderatorId) ?? null)
        : null,
      targetUser: log.targetUserId
        ? (userMap.get(log.targetUserId) ?? null)
        : null,
    }));

    return { logs: enrichedLogs, total };
  }

  // =========================================
  // HELPER METHODS
  // =========================================

  /**
   * Get community ID from channel ID (for controllers)
   */
  async getCommunityIdFromChannel(channelId: string): Promise<string> {
    const channel = await this.databaseService.channel.findUnique({
      where: { id: channelId },
      select: { communityId: true },
    });

    if (!channel) {
      throw new NotFoundException('Channel not found');
    }

    return channel.communityId;
  }

  /**
   * Get community ID from message ID (for controllers)
   */
  async getCommunityIdFromMessage(messageId: string): Promise<string> {
    const message = await this.databaseService.message.findUnique({
      where: { id: messageId },
      include: { channel: true },
    });

    if (!message || !message.channel) {
      throw new NotFoundException('Message not found or is a direct message');
    }

    return message.channel.communityId;
  }
}
