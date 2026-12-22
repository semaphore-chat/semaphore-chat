import {
  Injectable,
  Logger,
  NotFoundException,
  ConflictException,
  ForbiddenException,
} from '@nestjs/common';
import { EventEmitter2 } from '@nestjs/event-emitter';
import { CreateChannelMembershipDto } from './dto/create-channel-membership.dto';
import { ChannelMembershipResponseDto } from './dto/channel-membership-response.dto';
import { DatabaseService } from '@/database/database.service';
import { PUBLIC_USER_SELECT } from '@/common/constants/user-select.constant';
import {
  lockChannel,
  lockMembershipShared,
} from '@/channels/channel-lock.util';
import { RoomEvents } from '@/rooms/room-subscription.events';
import { PermissionsService } from '@/roles/permissions.service';
import { ChannelAccessService } from '@/roles/channel-access.service';
import { InstanceRole, ModerationAction, RbacActions } from '@prisma/client';

@Injectable()
export class ChannelMembershipService {
  private readonly logger = new Logger(ChannelMembershipService.name);

  constructor(
    private readonly databaseService: DatabaseService,
    private readonly eventEmitter: EventEmitter2,
    private readonly permissionsService: PermissionsService,
    private readonly channelAccessService: ChannelAccessService,
  ) {}

  async create(
    createChannelMembershipDto: CreateChannelMembershipDto,
    addedById?: string,
  ): Promise<ChannelMembershipResponseDto> {
    const { userId, channelId } = createChannelMembershipDto;

    // Check if channel exists and get its details
    const channel = await this.databaseService.channel.findUnique({
      where: { id: channelId },
      include: { community: true },
    });

    if (!channel) {
      throw new NotFoundException('Channel not found');
    }

    // Only allow adding members to private channels
    if (!channel.isPrivate) {
      throw new ForbiddenException(
        'Cannot manage membership for public channels - users automatically join public channels when they join the community',
      );
    }

    // Check if user exists (existence check only — avoid fetching sensitive fields)
    const user = await this.databaseService.user.findUnique({
      where: { id: userId },
      select: { id: true },
    });

    if (!user) {
      throw new NotFoundException('User not found');
    }

    // The last checks and the insert share one transaction, with the channel
    // and the membership locked (shared) so a concurrent visibility change or
    // member removal waits for the insert, or the checks see its result
    const channelMembership = await this.databaseService.$transaction(
      async (tx) => {
        const locked = await lockChannel(tx, channelId, 'SHARE');
        if (!locked) {
          throw new NotFoundException('Channel not found');
        }
        if (!locked.isPrivate) {
          throw new ForbiddenException(
            'Cannot manage membership for public channels - users automatically join public channels when they join the community',
          );
        }

        // Users in id order
        const lock = new Map<string, boolean>();
        for (const id of [...new Set([userId, addedById ?? userId])].sort()) {
          lock.set(id, await lockMembershipShared(tx, id, channel.communityId));
        }

        // The guard's check again: the person adding may have been removed
        if (
          addedById &&
          !(await this.channelAccessService.stillAllows(
            tx,
            addedById,
            channelId,
            [RbacActions.CREATE_MEMBER],
          ))
        ) {
          throw new ForbiddenException("You can't add members to this channel");
        }

        // Check if user is a member of the community
        if (!lock.get(userId)) {
          throw new ForbiddenException(
            'User must be a member of the community before being added to a private channel',
          );
        }

        // Check if membership already exists
        const existingMembership = await tx.channelMembership.findUnique({
          where: { userId_channelId: { userId, channelId } },
        });
        if (existingMembership) {
          throw new ConflictException(
            'User is already a member of this channel',
          );
        }

        return tx.channelMembership.create({
          data: { userId, channelId, addedBy: addedById },
          include: { user: { select: PUBLIC_USER_SELECT } },
        });
      },
    );

    // Emit domain event — the RoomSubscriptionHandler will join sockets
    this.eventEmitter.emit(RoomEvents.CHANNEL_MEMBERSHIP_CREATED, {
      userId,
      channelId,
      communityId: channel.communityId,
    });

    this.logger.log(
      `Added user ${userId} to private channel ${channelId}${addedById ? ` by ${addedById}` : ''}`,
    );

    return new ChannelMembershipResponseDto(channelMembership);
  }

  async findAllForChannel(
    channelId: string,
  ): Promise<ChannelMembershipResponseDto[]> {
    // Check if channel exists and is private
    const channel = await this.databaseService.channel.findUnique({
      where: { id: channelId },
    });

    if (!channel) {
      throw new NotFoundException('Channel not found');
    }

    if (!channel.isPrivate) {
      throw new ForbiddenException(
        'This endpoint is only for private channels. Public channel members are managed automatically through community membership.',
      );
    }

    const memberships = await this.databaseService.channelMembership.findMany({
      where: { channelId },
      include: {
        user: { select: PUBLIC_USER_SELECT },
      },
    });

    return memberships.map(
      (membership) => new ChannelMembershipResponseDto(membership),
    );
  }

  async findAllForUser(
    userId: string,
  ): Promise<ChannelMembershipResponseDto[]> {
    const memberships = await this.databaseService.channelMembership.findMany({
      where: {
        userId,
        channel: {
          isPrivate: true,
        },
      },
      include: {
        channel: {
          select: {
            id: true,
            name: true,
            communityId: true,
            isPrivate: true,
          },
        },
      },
    });

    return memberships.map(
      (membership) => new ChannelMembershipResponseDto(membership),
    );
  }

  async findOne(
    userId: string,
    channelId: string,
  ): Promise<ChannelMembershipResponseDto> {
    const membership = await this.databaseService.channelMembership.findUnique({
      where: {
        userId_channelId: {
          userId,
          channelId,
        },
      },
      include: {
        channel: true,
      },
    });

    if (!membership) {
      throw new NotFoundException('Channel membership not found');
    }

    // Only return memberships for private channels
    if (!membership.channel.isPrivate) {
      throw new ForbiddenException(
        'This endpoint is only for private channels',
      );
    }

    return new ChannelMembershipResponseDto(membership);
  }

  /**
   * Removal of someone else from a private channel (DELETE_MEMBER): kick's rank
   * rule and a log entry. Removing yourself is leaving.
   */
  async removeByActor(
    actor: { id: string; role: string },
    userId: string,
    channelId: string,
  ): Promise<void> {
    const channel = await this.databaseService.channel.findUnique({
      where: { id: channelId },
      select: { communityId: true },
    });
    if (!channel || actor.id === userId) {
      return this.remove(userId, channelId);
    }
    if (
      actor.role !== InstanceRole.OWNER &&
      !(await this.permissionsService.outranks(
        actor.id,
        userId,
        channel.communityId,
      ))
    ) {
      throw new ForbiddenException(
        'Cannot remove a user with equal or higher role',
      );
    }

    await this.remove(userId, channelId);

    await this.databaseService.moderationLog.create({
      data: {
        communityId: channel.communityId,
        moderatorId: actor.id,
        action: ModerationAction.KICK_USER,
        targetUserId: userId,
        metadata: { channelId },
      },
    });
  }

  async remove(userId: string, channelId: string): Promise<void> {
    // Check if channel exists and is private
    const channel = await this.databaseService.channel.findUnique({
      where: { id: channelId },
    });

    if (!channel) {
      throw new NotFoundException('Channel not found');
    }

    if (!channel.isPrivate) {
      throw new ForbiddenException(
        'Cannot remove users from public channels - users automatically leave public channels when they leave the community',
      );
    }

    // Check if membership exists
    const membership = await this.databaseService.channelMembership.findUnique({
      where: {
        userId_channelId: {
          userId,
          channelId,
        },
      },
    });

    if (!membership) {
      throw new NotFoundException('Channel membership not found');
    }

    // Remove the membership, and the thread subscriptions in the channel
    // (no reply notifications once access is gone)
    await this.databaseService.$transaction(async (tx) => {
      // A permission save or role change checking who can see the channel
      // waits for this removal, or this waits for it
      await lockChannel(tx, channelId, 'SHARE');
      await tx.channelMembership.delete({
        where: {
          userId_channelId: {
            userId,
            channelId,
          },
        },
      });
      await tx.threadSubscriber.deleteMany({
        where: { userId, parentMessage: { channelId } },
      });
    });

    // Emit domain event — the RoomSubscriptionHandler will remove sockets
    this.eventEmitter.emit(RoomEvents.CHANNEL_MEMBERSHIP_REMOVED, {
      userId,
      channelId,
      communityId: channel.communityId,
    });

    this.logger.log(`Removed user ${userId} from private channel ${channelId}`);
  }
}
