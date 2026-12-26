import type { QueryClient } from '@tanstack/react-query';
import type { ServerEvents } from '@semaphore-chat/shared';
import type { SocketEventHandler } from './types';
import { invalidateTimedOutStatuses, invalidateViewerQueries } from '../../utils/queryInvalidation';
import { refreshForReader } from './roleStylesCache';
import { byOperation } from '../../utils/operationKey';

/**
 * The current user left a community (in this tab or another session): drop it, no toast. The community's own
 * queries are fetched again, so a tab still on one of its screens turns to "You're not a member of this community"
 * (no navigation from here, as for a kick or a deletion). The server has removed the user from its voice rooms; a
 * call there ends here too.
 */
export const handleMemberLeftCommunity: SocketEventHandler<typeof ServerEvents.MEMBER_LEFT_COMMUNITY> = (
  payload,
  queryClient: QueryClient,
  call,
) => {
  // They may have set someone's timeout.
  invalidateTimedOutStatuses(queryClient, payload.communityId);
  queryClient.invalidateQueries({
    queryKey: byOperation('communityControllerFindAllMine'),
  });
  queryClient.invalidateQueries({
    queryKey: byOperation('communityControllerFindOne', { path: { id: payload.communityId } }),
  });
  queryClient.invalidateQueries({
    queryKey: byOperation('channelsControllerFindAllForCommunity', { path: { communityId: payload.communityId } }),
  });
  if (call?.activeChannelCommunityId === payload.communityId) call.leaveCall();
};

export const handleMemberAddedToCommunity: SocketEventHandler<typeof ServerEvents.MEMBER_ADDED_TO_COMMUNITY> = (
  payload,
  queryClient: QueryClient,
) => {
  queryClient.invalidateQueries({
    queryKey: byOperation('communityControllerFindAllMine'),
  });
  // Someone who rejoins may still hold the styles and online list from before.
  refreshForReader(queryClient, payload.communityId, payload.userId);
};

// =============================================================================
// Channel Reorder
// =============================================================================

export const handleChannelsReordered: SocketEventHandler<typeof ServerEvents.CHANNELS_REORDERED> = (
  _payload,
  queryClient: QueryClient,
) => {
  queryClient.invalidateQueries({
    queryKey: byOperation('channelsControllerFindAllForCommunity'),
  });
};

// =============================================================================
// Channel Lifecycle
// =============================================================================

export const handleChannelCreated: SocketEventHandler<typeof ServerEvents.CHANNEL_CREATED> = (
  _payload,
  queryClient: QueryClient,
) => {
  queryClient.invalidateQueries({
    queryKey: byOperation('channelsControllerFindAllForCommunity'),
  });
};

export const handleChannelUpdated: SocketEventHandler<typeof ServerEvents.CHANNEL_UPDATED> = (
  payload,
  queryClient: QueryClient,
) => {
  queryClient.invalidateQueries({
    queryKey: byOperation('channelsControllerFindAllForCommunity'),
  });
  // The channel's own query too: a call in it follows its bitrate
  queryClient.invalidateQueries({
    queryKey: byOperation('channelsControllerFindOne', { path: { id: payload.channel.id } }),
  });
};

export const handleChannelDeleted: SocketEventHandler<typeof ServerEvents.CHANNEL_DELETED> = (
  _payload,
  queryClient: QueryClient,
) => {
  queryClient.invalidateQueries({
    queryKey: byOperation('channelsControllerFindAllForCommunity'),
  });
};

/**
 * A channel's overwrites (or privacy) changed: refetch the channel list (it
 * may appear or disappear), the single-channel query (it carries `preset`,
 * which the composer needs for the "read-only" notice copy) and the
 * effective channel permissions.
 */
export const handleChannelPermissionsUpdated: SocketEventHandler<
  typeof ServerEvents.CHANNEL_PERMISSIONS_UPDATED
> = (payload, queryClient: QueryClient) => {
  queryClient.invalidateQueries({
    queryKey: byOperation('channelsControllerFindAllForCommunity'),
  });
  // Who sees the channel may have changed
  invalidateViewerQueries(queryClient);
  // Overrides carry MUTE_PARTICIPANT, so each person's `canModerate` may have flipped
  queryClient.invalidateQueries({
    queryKey: byOperation('voicePresenceControllerGetChannelPresence', { path: { channelId: payload.channelId } }),
  });
  // Only the changed channel's detail query (keys match on a subset)
  queryClient.invalidateQueries({
    queryKey: byOperation('channelsControllerFindOne', { path: { id: payload.channelId } }),
  });
  invalidateChannelPermissionQueries(queryClient);
};

/** Effective channel permissions depend on roles, overwrites and timeouts. */
export function invalidateChannelPermissionQueries(queryClient: QueryClient) {
  queryClient.invalidateQueries({
    queryKey: byOperation('channelPermissionsControllerGetMyCommunityChannelPermissions'),
  });
  queryClient.invalidateQueries({
    queryKey: byOperation('channelPermissionsControllerGetMyChannelPermissions'),
  });
  queryClient.invalidateQueries({
    queryKey: byOperation('channelPermissionsControllerListChannelPermissions'),
  });
  queryClient.invalidateQueries({
    queryKey: byOperation('channelPermissionsControllerGetOverwrites'),
  });
}

// =============================================================================
// Private Channel Membership
// =============================================================================

/**
 * A private channel was added to (or removed from) the user's list. The channel
 * must appear or disappear now, without waiting for a reload.
 */
function invalidatePrivateChannelQueries(
  communityId: string,
  queryClient: QueryClient,
) {
  queryClient.invalidateQueries({
    queryKey: byOperation('channelsControllerFindAllForCommunity', { path: { communityId } }),
  });
  queryClient.invalidateQueries({
    queryKey: byOperation('channelsControllerGetMentionableChannels'),
  });
  // Membership can carry a preset and its own overwrites; effective
  // permissions (and who may post in it) changed with the membership.
  invalidateChannelPermissionQueries(queryClient);
}

export const handlePrivateChannelAdded: SocketEventHandler<
  typeof ServerEvents.PRIVATE_CHANNEL_ADDED
> = (payload, queryClient: QueryClient) => {
  invalidatePrivateChannelQueries(payload.communityId, queryClient);
};

export const handlePrivateChannelRemoved: SocketEventHandler<
  typeof ServerEvents.PRIVATE_CHANNEL_REMOVED
> = (payload, queryClient: QueryClient) => {
  invalidatePrivateChannelQueries(payload.communityId, queryClient);
};

// =============================================================================
// Community Lifecycle
// =============================================================================

export const handleCommunityUpdated: SocketEventHandler<typeof ServerEvents.COMMUNITY_UPDATED> = (
  _payload,
  queryClient: QueryClient,
) => {
  queryClient.invalidateQueries({ queryKey: byOperation('communityControllerFindOne') });
  queryClient.invalidateQueries({ queryKey: byOperation('communityControllerFindAllMine') });
};

export const handleCommunityDeleted: SocketEventHandler<typeof ServerEvents.COMMUNITY_DELETED> = (
  payload,
  queryClient: QueryClient,
  call,
) => {
  queryClient.invalidateQueries({ queryKey: byOperation('communityControllerFindAllMine') });
  // The server deletes the community's records but not the LiveKit room: a call in one of its channels would keep
  // going. Leave it (the call bar's Leave), as the deleting tab does before it navigates away.
  if (call?.activeChannelCommunityId === payload.communityId) call.leaveCall();
};
