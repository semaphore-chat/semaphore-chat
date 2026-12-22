import {
  ConflictException,
  ForbiddenException,
  Injectable,
  Logger,
  NotFoundException,
} from '@nestjs/common';
import { EventEmitter2 } from '@nestjs/event-emitter';
import { CreateChannelDto } from './dto/create-channel.dto';
import { UpdateChannelDto } from './dto/update-channel.dto';
import { DatabaseService } from '@/database/database.service';
import { UserEntity } from '@/user/dto/user-response.dto';
import { ChannelType, InstanceRole, Prisma } from '@prisma/client';
import { WebsocketService } from '@/websocket/websocket.service';
import { ServerEvents } from '@semaphore-chat/shared';
import { isPrismaError } from '@/common/utils/prisma.utils';
import {
  BULK_DELETE_TRANSACTION,
  deleteChannelMessages,
  lockForDelete,
  releaseMessageFiles,
} from '@/common/utils/file-release.utils';
import { RoomEvents } from '@/rooms/room-subscription.events';
import { RoomName } from '@/common/utils/room-name.util';
import { lockChannel, lockMembershipShared } from './channel-lock.util';
import { ChannelAccessService } from '@/roles/channel-access.service';
import { PermissionsService } from '@/roles/permissions.service';
import {
  announceChannelChange,
  assertHoldsManagePermissions,
  assertMayStillChangePrivacy,
  assertPrivacyChangeRespectsRanks,
  keepActorListed,
  prepareHiding,
  toSharedChannel,
} from './channel-privacy.util';

export const GENERAL_CHANNEL_NAME = 'general';

@Injectable()
export class ChannelsService {
  private readonly logger = new Logger(ChannelsService.name);

  constructor(
    private readonly databaseService: DatabaseService,
    private readonly websocketService: WebsocketService,
    private readonly eventEmitter: EventEmitter2,
    private readonly channelAccessService: ChannelAccessService,
    private readonly permissionsService: PermissionsService,
  ) {}

  /** What the shared privacy rules (channel-privacy.util) work with. */
  private get privacyServices() {
    return {
      permissionsService: this.permissionsService,
      channelAccessService: this.channelAccessService,
    };
  }

  async create(createChannelDto: CreateChannelDto, user: UserEntity) {
    try {
      // Use a transaction to create the channel and the membership
      const result = await this.databaseService.$transaction(async (prisma) => {
        // Get max position for this channel type in the community
        const maxPosition = await prisma.channel.aggregate({
          where: {
            communityId: createChannelDto.communityId,
            type: createChannelDto.type,
          },
          _max: { position: true },
        });

        const newPosition = (maxPosition._max.position ?? -1) + 1;

        const channel = await prisma.channel.create({
          data: {
            ...createChannelDto,
            position: newPosition,
          },
        });
        // channel-visibility: the creator's member-list row is written under
        // the membership lock, so a removal that overlaps the request either
        // finds the row and deletes it, or makes this request stop here
        if (await lockMembershipShared(prisma, user.id, channel.communityId)) {
          await prisma.channelMembership.create({
            data: {
              userId: user.id,
              channelId: channel.id,
            },
          });
        } else if (user.role !== InstanceRole.OWNER) {
          // As the RBAC guard would have refused; the throw rolls back the
          // channel too
          throw new ForbiddenException(
            'You are not a member of this community',
          );
        }
        // An instance owner may act without a membership: no row, as in update()
        return channel;
      });
      // Domain event: the RoomSubscriptionHandler joins the viewers' sockets
      this.eventEmitter.emit(RoomEvents.CHANNEL_CREATED, {
        channelId: result.id,
        communityId: result.communityId,
      });

      // Tell whoever can see it: the community, or (hidden channel) the
      // creator, its only viewer so far.
      const audience = await this.channelAccessService.audienceRoomFor(
        result.id,
      );
      this.websocketService.sendToRoom(
        audience === RoomName.community(result.communityId)
          ? audience
          : RoomName.user(user.id),
        ServerEvents.CHANNEL_CREATED,
        {
          communityId: result.communityId,
          channel: toSharedChannel(result),
        },
      );

      return result;
    } catch (error) {
      if (isPrismaError(error, 'P2002')) {
        this.logger.warn(
          'Channel already exists with the same name in this community',
        );
        throw new ConflictException(
          'Channel with this name already exists in the community',
        );
      }
      this.logger.error('Error creating channel', error);
      throw error;
    }
  }

  /** The community's channels that `userId` can see. */
  async findAll(communityId: string, userId: string) {
    const visibleIds = await this.channelAccessService.visibleChannelIds(
      userId,
      communityId,
    );
    const visible = new Set(visibleIds);
    const channels = await this.findAllUnfiltered(communityId);
    return channels.filter((c) => visible.has(c.id));
  }

  /** Every channel, hidden ones included: internal use only, never returned. */
  private findAllUnfiltered(
    communityId: string,
    tx?: Prisma.TransactionClient,
  ) {
    const client = tx ?? this.databaseService;
    return client.channel.findMany({
      where: { communityId },
      orderBy: [
        { type: 'asc' }, // TEXT before VOICE (alphabetically)
        { position: 'asc' },
        { createdAt: 'asc' }, // Tiebreaker for existing channels with position 0
      ],
      take: 500,
    });
  }

  async findOne(id: string) {
    const channel = await this.databaseService.channel.findUnique({
      where: { id },
    });

    if (!channel) {
      throw new NotFoundException('Channel not found');
    }

    return channel;
  }

  async update(
    id: string,
    updateChannelDto: UpdateChannelDto,
    actor: { id: string; role: InstanceRole },
  ) {
    try {
      const before = await this.databaseService.channel.findUnique({
        where: { id },
        // channel-visibility: compared below to detect a privacy toggle
        select: { isPrivate: true, communityId: true },
      });

      // Changing who can see a channel is a permission change: it needs
      // MANAGE_CHANNEL_PERMISSIONS (like an EVERYONE overwrite), on top of
      // the UPDATE_CHANNEL + view the guard already checked.
      if (
        before &&
        // channel-visibility: detects a privacy toggle (both lines)
        updateChannelDto.isPrivate !== undefined &&
        updateChannelDto.isPrivate !== before.isPrivate && // channel-visibility: same check
        actor.role !== InstanceRole.OWNER
      ) {
        await assertHoldsManagePermissions(
          this.privacyServices,
          actor.id,
          before.communityId,
        );
        // Public -> private is an @everyone view deny: it must not lock out
        // anyone ranked at or above the actor (peers included) unless they
        // are on the channel's member list already. Holders of the top
        // role are exempt. Checked here to refuse early, and again in
        // the transaction.
        await assertPrivacyChangeRespectsRanks(this.privacyServices, {
          toPrivate: updateChannelDto.isPrivate, // channel-visibility: direction
          channelId: id,
          communityId: before.communityId,
          actorId: actor.id,
        });
      }

      const { channel: updated, visibilityChanged } =
        await this.databaseService.$transaction(async (tx) => {
          // channel-visibility: the row is locked so a concurrent visibility change waits
          const locked =
            // channel-visibility: only a request that sets the flag locks
            updateChannelDto.isPrivate !== undefined
              ? await lockChannel(tx, id, 'UPDATE')
              : null;
          if (
            locked &&
            before &&
            locked.isPrivate !== before.isPrivate && // channel-visibility: same check
            locked.isPrivate !== updateChannelDto.isPrivate // channel-visibility: same check
          ) {
            // The rights check above ran against an outdated state
            throw new ConflictException('The channel just changed. Try again.');
          }

          // The rights and rank checks above again, under the lock: the actor
          // or someone ranked above them may have changed meanwhile
          if (
            locked &&
            // channel-visibility: this request toggles privacy
            locked.isPrivate !== updateChannelDto.isPrivate &&
            before &&
            actor.role !== InstanceRole.OWNER
          ) {
            await lockMembershipShared(tx, actor.id, before.communityId);
            await assertMayStillChangePrivacy(
              this.privacyServices,
              tx,
              actor.id,
              id,
            );
            await assertPrivacyChangeRespectsRanks(
              this.privacyServices,
              {
                toPrivate: !!updateChannelDto.isPrivate, // channel-visibility: direction
                channelId: id,
                communityId: before.communityId,
                actorId: actor.id,
              },
              tx,
            );
          }

          const hiding =
            // channel-visibility: public -> private
            !!locked && !locked.isPrivate && !!updateChannelDto.isPrivate;
          // Judged while still public
          const actorSees =
            hiding &&
            (await prepareHiding(this.privacyServices, tx, id, actor.id));

          const channel = await tx.channel.update({
            where: { id },
            data: updateChannelDto,
          });
          // channel-visibility: keeps the actor on the member list after hiding it
          if (actorSees) {
            await keepActorListed(tx, id, channel.communityId, actor.id);
          }
          return {
            channel,
            visibilityChanged:
              // channel-visibility: a change made by this request
              !!locked && locked.isPrivate !== channel.isPrivate,
          };
        });

      // The community is told to refetch after a privacy change: the id is
      // all non-viewers get. Whoever can see the channel gets the update.
      await announceChannelChange(
        {
          channelAccessService: this.channelAccessService,
          websocketService: this.websocketService,
          eventEmitter: this.eventEmitter,
        },
        {
          channelId: id,
          communityId: updated.communityId,
          resync: visibilityChanged,
          permissionsTo: visibilityChanged ? 'community' : null,
          updated,
        },
      );

      return updated;
    } catch (error) {
      if (isPrismaError(error, 'P2002')) {
        this.logger.warn(
          'Channel already exists with the same name in this community',
        );
        throw new ConflictException(
          'Channel with this name already exists in the community',
        );
      }
      this.logger.error('Error updating channel', error);
      throw error;
    }
  }

  async remove(id: string) {
    const channel = await this.databaseService.channel.findUnique({
      where: { id },
    });

    if (!channel) {
      throw new NotFoundException('Channel not found');
    }

    if (channel.name === GENERAL_CHANNEL_NAME) {
      throw new ForbiddenException(
        "The general channel can't be deleted: new members are added to it.",
      );
    }

    // Most messages go first, in batches; nothing below refuses any more
    await deleteChannelMessages(this.databaseService, id);

    const audience = await this.databaseService.$transaction(async (tx) => {
      // Messages and uploads landing now wait for the delete
      const doomed = Prisma.sql`m."channelId" = ${id}`;
      await lockForDelete(tx, doomed, {
        lockChannels: () => lockChannel(tx, id, 'UPDATE'),
      });
      // Delete records that depend on channel messages
      await tx.notification.deleteMany({
        where: { channelId: id },
      });

      await tx.channelNotificationOverride.deleteMany({
        where: { channelId: id },
      });

      await tx.readReceipt.deleteMany({
        where: { channelId: id },
      });

      await tx.webhook.deleteMany({
        where: { channelId: id },
      });

      await tx.threadSubscriber.deleteMany({
        where: { parentMessage: { channelId: id } },
      });

      await tx.channelMembership.deleteMany({
        where: { channelId: id },
      });

      // The messages' files would cascade with them; release them first
      await releaseMessageFiles(tx, doomed);

      await tx.message.deleteMany({
        where: { channelId: id },
      });

      // Read while the channel is still there, and can't change visibility.
      // Through `tx`: waiting sends may hold every other connection.
      const room = await this.channelAccessService.audienceRoomFor(id, tx);

      await tx.channel.delete({
        where: { id },
      });
      return room;
    }, BULK_DELETE_TRANSACTION);

    // Only once it is really gone. The sockets are still in their rooms (they
    // leave on the domain event below), and only whoever could see the channel
    // learns about it.
    this.websocketService.sendToRoom(audience, ServerEvents.CHANNEL_DELETED, {
      communityId: channel.communityId,
      channelId: id,
    });

    // Emit domain event — the RoomSubscriptionHandler will remove sockets and,
    // for a voice channel, close its LiveKit room and clear its voice presence
    this.eventEmitter.emit(RoomEvents.CHANNEL_DELETED, {
      channelId: id,
      type: channel.type,
    });
  }

  async createDefaultGeneralChannel(
    communityId: string,
    userId: string,
    tx?: Prisma.TransactionClient,
  ) {
    const prisma = tx || this.databaseService;

    try {
      const channel = await prisma.channel.create({
        data: {
          name: GENERAL_CHANNEL_NAME,
          communityId,
          type: ChannelType.TEXT,
          // channel-visibility: a write (the default channel is public)
          isPrivate: false,
        },
      });

      await prisma.channelMembership.create({
        data: {
          userId,
          channelId: channel.id,
        },
      });

      return channel;
    } catch (error) {
      this.logger.error('Error creating default general channel', error);
      throw error;
    }
  }

  /**
   * Put a community member on the public general channel's list, in a
   * transaction of its own. Call it after the membership has committed (a
   * sign-up's transaction can't be used: an error here would abort it).
   */
  async addUserToGeneralChannel(communityId: string, userId: string) {
    try {
      await this.databaseService.$transaction(async (tx) => {
        const general = await tx.channel.findFirst({
          where: { communityId, name: GENERAL_CHANNEL_NAME },
          select: { id: true },
        });
        // channel-visibility: locked so a concurrent visibility change waits
        const locked = general
          ? await lockChannel(tx, general.id, 'SHARE')
          : null;
        // channel-visibility: new members only join a public general
        if (!general || !locked || locked.isPrivate) {
          this.logger.warn(
            `No public general channel found for community ${communityId}`,
          );
          return;
        }

        // Locked so a concurrent removal of the member waits
        if (!(await lockMembershipShared(tx, userId, communityId))) {
          this.logger.debug(
            `User ${userId} is not a member of community ${communityId}`,
          );
          return;
        }

        // channel-visibility: writes the member's row on the public general channel
        await tx.channelMembership.createMany({
          data: [{ userId, channelId: general.id }],
          skipDuplicates: true,
        });

        this.logger.debug(
          `Added user ${userId} to general channel in community ${communityId}`,
        );
      });
    } catch (error) {
      this.logger.error('Error adding user to general channel', error);
      throw error;
    }
  }

  async findMentionableChannels(communityId: string, userId: string) {
    const visibleIds = await this.channelAccessService.visibleChannelIds(
      userId,
      communityId,
    );
    return this.databaseService.channel.findMany({
      where: { communityId, id: { in: visibleIds } },
      orderBy: { name: 'asc' },
    });
  }

  async moveChannelUp(channelId: string, communityId: string, userId: string) {
    await this.databaseService.$transaction(async (prisma) => {
      await this.normalizePositions(prisma, communityId);

      const channel = await prisma.channel.findUnique({
        where: { id: channelId },
      });

      // The guard checked the community in the body: the channel must be in it
      if (!channel || channel.communityId !== communityId) {
        throw new NotFoundException('Channel not found');
      }

      // Find the channel above with the same type and lower position
      const channelAbove = await prisma.channel.findFirst({
        where: {
          communityId,
          type: channel.type,
          position: { lt: channel.position },
        },
        orderBy: { position: 'desc' },
      });

      if (!channelAbove) {
        // Already at the top
        return;
      }

      // Swap positions
      await prisma.channel.update({
        where: { id: channel.id },
        data: { position: channelAbove.position },
      });
      await prisma.channel.update({
        where: { id: channelAbove.id },
        data: { position: channel.position },
      });

      await this.broadcastReorder(communityId, prisma);
    });
    return this.findAll(communityId, userId);
  }

  async moveChannelDown(
    channelId: string,
    communityId: string,
    userId: string,
  ) {
    await this.databaseService.$transaction(async (prisma) => {
      await this.normalizePositions(prisma, communityId);

      const channel = await prisma.channel.findUnique({
        where: { id: channelId },
      });

      // The guard checked the community in the body: the channel must be in it
      if (!channel || channel.communityId !== communityId) {
        throw new NotFoundException('Channel not found');
      }

      // Find the channel below with the same type and higher position
      const channelBelow = await prisma.channel.findFirst({
        where: {
          communityId,
          type: channel.type,
          position: { gt: channel.position },
        },
        orderBy: { position: 'asc' },
      });

      if (!channelBelow) {
        // Already at the bottom
        return;
      }

      // Swap positions
      await prisma.channel.update({
        where: { id: channel.id },
        data: { position: channelBelow.position },
      });
      await prisma.channel.update({
        where: { id: channelBelow.id },
        data: { position: channel.position },
      });

      await this.broadcastReorder(communityId, prisma);
    });
    return this.findAll(communityId, userId);
  }

  /**
   * CHANNELS_REORDERED goes to the whole community room, so it carries only
   * the channels everyone there can see (clients refetch their own list).
   */
  private async broadcastReorder(
    communityId: string,
    tx: Prisma.TransactionClient,
  ) {
    const [channels, publicIds] = await Promise.all([
      this.findAllUnfiltered(communityId, tx),
      this.channelAccessService.publicChannelIds(communityId),
    ]);
    this.websocketService.sendToRoom(
      RoomName.community(communityId),
      ServerEvents.CHANNELS_REORDERED,
      {
        communityId,
        channels: channels
          .filter((c) => publicIds.has(c.id))
          .map((c) => toSharedChannel(c)),
      },
    );
  }

  /**
   * Normalize channel positions for a community.
   * This ensures each channel has a unique position within its type,
   * handling legacy channels that may have position 0.
   */
  private async normalizePositions(
    prisma: Prisma.TransactionClient,
    communityId: string,
  ) {
    // Get all channels grouped by type, ordered by position then createdAt
    for (const type of [ChannelType.TEXT, ChannelType.VOICE]) {
      const channels = await prisma.channel.findMany({
        where: { communityId, type },
        orderBy: [{ position: 'asc' }, { createdAt: 'asc' }],
      });

      // Check if normalization is needed (duplicate positions)
      const positions = channels.map((c) => c.position);
      const hasDuplicates = positions.length !== new Set(positions).size;

      if (hasDuplicates) {
        // Reassign sequential positions
        for (let i = 0; i < channels.length; i++) {
          if (channels[i].position !== i) {
            await prisma.channel.update({
              where: { id: channels[i].id },
              data: { position: i },
            });
          }
        }
      }
    }
  }
}
