/**
 * Changing a channel's privacy, shared by the two ways of doing it: PATCH
 * /channels/:id (ChannelsService) and PUT /channels/:id/overwrites
 * (ChannelPermissionsService), which saves it together with the overwrites.
 */
import { ForbiddenException } from '@nestjs/common';
import { EventEmitter2 } from '@nestjs/event-emitter';
import { Channel, Prisma, RbacActions } from '@prisma/client';
import { Channel as SharedChannel, ServerEvents } from '@semaphore-chat/shared';
import { RoomName } from '@/common/utils/room-name.util';
import { RoomEvents } from '@/rooms/room-subscription.events';
import { ChannelAccessService } from '@/roles/channel-access.service';
import { OverwriteInput } from '@/roles/channel-permissions.util';
import { PermissionsService } from '@/roles/permissions.service';
import { WebsocketService } from '@/websocket/websocket.service';
import { lockMembershipShared } from './channel-lock.util';

export interface PrivacyServices {
  permissionsService: PermissionsService;
  channelAccessService: ChannelAccessService;
}

export interface PrivacyChange {
  toPrivate: boolean;
  channelId: string;
  communityId: string;
  actorId: string;
  /** The EVERYONE and ROLE rows saved with it; stored ones otherwise. */
  overwrites?: Omit<OverwriteInput, 'userId'>[];
}

/**
 * Who can see a channel is a permission: changing its privacy needs
 * MANAGE_CHANNEL_PERMISSIONS in the community.
 */
export async function assertHoldsManagePermissions(
  { permissionsService }: PrivacyServices,
  actorId: string,
  communityId: string,
): Promise<void> {
  const held = await permissionsService.getCommunityActions(
    actorId,
    communityId,
  );
  if (!held.includes(RbacActions.MANAGE_CHANNEL_PERMISSIONS)) {
    throw new ForbiddenException(
      'Changing channel privacy requires the manage channel permissions permission',
    );
  }
}

/**
 * What both ways require of someone who is not the instance owner, inside the
 * transaction and judged on what is stored before it writes anything: they may
 * still update and manage the channel. The caller has locked the channel and
 * their membership.
 */
export async function assertMayStillChangePrivacy(
  { channelAccessService }: PrivacyServices,
  tx: Prisma.TransactionClient,
  actorId: string,
  channelId: string,
): Promise<void> {
  if (
    !(await channelAccessService.stillAllows(tx, actorId, channelId, [
      RbacActions.UPDATE_CHANNEL,
      RbacActions.MANAGE_CHANNEL_PERMISSIONS,
    ]))
  ) {
    throw new ForbiddenException(
      "You can't change the privacy of this channel",
    );
  }
}

/**
 * The rank rules of a privacy change, from what is stored to what the save
 * would make it. Holders of the top role are exempt.
 */
export function assertPrivacyChangeRespectsRanks(
  services: PrivacyServices,
  change: PrivacyChange,
  tx?: Prisma.TransactionClient,
): Promise<void> {
  return change.toPrivate
    ? assertPrivatizingKeepsHigherRanks(services, change, tx)
    : assertPublishingRespectsHigherRanks(services, change, tx);
}

async function assertPrivatizingKeepsHigherRanks(
  { permissionsService, channelAccessService }: PrivacyServices,
  { channelId, communityId, actorId, overwrites }: PrivacyChange,
  tx?: Prisma.TransactionClient,
): Promise<void> {
  const { best, isTop } = await permissionsService.getRank(
    actorId,
    communityId,
    tx,
  );
  if (isTop) return;
  const higher = await permissionsService.usersRankedAtOrAbove(
    communityId,
    best,
    actorId,
    tx,
  );
  const userIds = [...higher.keys()];
  // Who sees it now and would not once private (the member list and roles
  // allowed View keep it)
  const before = await channelAccessService.viewersAmong(
    channelId,
    userIds,
    {},
    tx,
  );
  const after = await channelAccessService.viewersAmong(
    channelId,
    userIds,
    { private: true, ...(overwrites ? { overwrites } : {}) },
    tx,
  );
  if ([...before].some((u) => !after.has(u))) {
    throw new ForbiddenException(
      'Making this channel private would hide it from members ranked at or above you. Ask an admin to do it.',
    );
  }
}

/**
 * Private -> public opens the channel's history to the whole community: it
 * must not happen over anyone on the member list ranked at or above the actor
 * (peers included).
 */
async function assertPublishingRespectsHigherRanks(
  { permissionsService, channelAccessService }: PrivacyServices,
  { channelId, communityId, actorId }: PrivacyChange,
  tx?: Prisma.TransactionClient,
): Promise<void> {
  const { best, isTop } = await permissionsService.getRank(
    actorId,
    communityId,
    tx,
  );
  if (isTop) return;
  const higher = await permissionsService.usersRankedAtOrAbove(
    communityId,
    best,
    actorId,
    tx,
  );
  const userIds = [...higher.keys()];
  // On the member list, or seeing it through a role. An instance owner sees
  // every channel anyway, so only their listing counts.
  const [onList, viewers, owners] = await Promise.all([
    channelAccessService.channelMemberIds(channelId, userIds, tx),
    channelAccessService.viewersAmong(channelId, userIds, {}, tx),
    permissionsService.instanceOwnerIds(userIds, tx),
  ]);
  if (onList.length > 0 || [...viewers].some((u) => !owners.has(u))) {
    throw new ForbiddenException(
      'Making this channel public would expose it over members ranked at or above you; ask an admin',
    );
  }
}

/**
 * Before a public channel is written private, with the channel locked: drops
 * the list rows of those who can't see it now, so the list that decides from
 * here on holds nobody new.
 * @returns Whether the actor sees it now, and so stays on the list
 */
export async function prepareHiding(
  { channelAccessService }: PrivacyServices,
  tx: Prisma.TransactionClient,
  channelId: string,
  actorId: string,
): Promise<boolean> {
  await channelAccessService.dropHiddenListRows(tx, channelId);
  const sees = await channelAccessService.viewersAmong(
    channelId,
    [actorId],
    {},
    tx,
  );
  return sees.has(actorId);
}

/** After the write: the actor stays on the list of what they just hid. */
export async function keepActorListed(
  tx: Prisma.TransactionClient,
  channelId: string,
  communityId: string,
  actorId: string,
): Promise<void> {
  // An instance owner may act without a membership: no row
  if (await lockMembershipShared(tx, actorId, communityId)) {
    // channel-visibility: writes the actor's own membership row
    await tx.channelMembership.upsert({
      where: { userId_channelId: { userId: actorId, channelId } },
      create: { userId: actorId, channelId, addedBy: actorId },
      update: {},
    });
  }
}

/** A channel row as it goes out on the socket. */
export function toSharedChannel(channel: Channel): SharedChannel {
  return {
    id: channel.id,
    name: channel.name,
    communityId: channel.communityId,
    type: channel.type,
    // channel-visibility: copies the field to the wire, decides nothing
    isPrivate: channel.isPrivate,
    createdAt: channel.createdAt.toISOString(),
    position: channel.position,
    slowmodeSeconds: channel.slowmodeSeconds,
    voiceBitrateKbps: channel.voiceBitrateKbps,
    preset: channel.preset,
  };
}

export interface ChannelChange {
  channelId: string;
  communityId: string;
  /** Who can see it, or what they may do there, may have changed. */
  resync: boolean;
  /**
   * Who is told the permissions changed: the whole community (ids only) when
   * someone may have lost or gained the channel, else those who see it.
   */
  permissionsTo: 'community' | 'audience' | null;
  /** The channel row, if it was itself changed. */
  updated: Channel | null;
}

/** Everything that follows a committed change to a channel. */
export async function announceChannelChange(
  services: {
    channelAccessService: ChannelAccessService;
    websocketService: WebsocketService;
    eventEmitter: EventEmitter2;
  },
  { channelId, communityId, resync, permissionsTo, updated }: ChannelChange,
): Promise<void> {
  const { channelAccessService, websocketService, eventEmitter } = services;
  // Resync who is in the channel's socket room first (awaited, so users who
  // lost access are out before anything below is sent)
  if (resync) {
    await eventEmitter.emitAsync(RoomEvents.CHANNEL_VISIBILITY_CHANGED, {
      channelId,
      communityId,
    });
  }
  if (permissionsTo) {
    websocketService.sendToRoom(
      permissionsTo === 'community'
        ? RoomName.community(communityId)
        : await channelAccessService.audienceRoomFor(channelId),
      ServerEvents.CHANNEL_PERMISSIONS_UPDATED,
      { communityId, channelId },
    );
  }
  if (updated) {
    websocketService.sendToRoom(
      await channelAccessService.audienceRoomFor(channelId),
      ServerEvents.CHANNEL_UPDATED,
      { communityId, channel: toSharedChannel(updated) },
    );
  }
}
