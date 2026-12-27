import type { QueryClient } from "@tanstack/react-query";
import { byOperation } from './operationKey';

export function invalidateChannelQueries(queryClient: QueryClient) {
  queryClient.invalidateQueries({ queryKey: byOperation('channelsControllerFindAllForCommunity') });
  queryClient.invalidateQueries({ queryKey: byOperation('channelsControllerFindOne') });
  queryClient.invalidateQueries({ queryKey: byOperation('channelsControllerGetMentionableChannels') });
}

export function invalidateRoleQueries(queryClient: QueryClient) {
  queryClient.invalidateQueries({ queryKey: byOperation('rolesControllerGetCommunityRoles') });
  queryClient.invalidateQueries({ queryKey: byOperation('rolesControllerGetUsersForRole') });
}

export function invalidateAllRoleQueries(queryClient: QueryClient) {
  invalidateRoleQueries(queryClient);
  queryClient.invalidateQueries({ queryKey: byOperation('rolesControllerGetMyRolesForCommunity') });
  queryClient.invalidateQueries({ queryKey: byOperation('rolesControllerGetMyRolesForChannel') });
  queryClient.invalidateQueries({ queryKey: byOperation('rolesControllerGetMyInstanceRoles') });
  queryClient.invalidateQueries({ queryKey: byOperation('rolesControllerGetUserRolesForCommunity') });
  queryClient.invalidateQueries({ queryKey: byOperation('rolesControllerGetUserRolesForChannel') });
  queryClient.invalidateQueries({ queryKey: byOperation('rolesControllerGetUserInstanceRoles') });
  // Membership responses now include roles, so invalidate when roles change
  invalidateViewerQueries(queryClient);
  queryClient.invalidateQueries({ queryKey: byOperation('membershipControllerFindAllForCommunity') });
  // ...and so does one member's entry (their profile's "Roles").
  queryClient.invalidateQueries({ queryKey: byOperation('membershipControllerFindOne') });
}

export function invalidateMemberQueries(queryClient: QueryClient) {
  invalidateViewerQueries(queryClient);
  queryClient.invalidateQueries({ queryKey: byOperation('membershipControllerFindAllForCommunity') });
  queryClient.invalidateQueries({ queryKey: byOperation('membershipControllerFindAllForUser') });
  queryClient.invalidateQueries({ queryKey: byOperation('membershipControllerFindMyMemberships') });
  queryClient.invalidateQueries({ queryKey: byOperation('membershipControllerFindOne') });
  queryClient.invalidateQueries({ queryKey: byOperation('membershipControllerSearchCommunityMembers') });
  // Add member searches the people not in the community
  queryClient.invalidateQueries({ queryKey: byOperation('userControllerSearchUsers') });
}

export function invalidateCommunityQueries(queryClient: QueryClient) {
  queryClient.invalidateQueries({ queryKey: byOperation('communityControllerFindAll') });
  queryClient.invalidateQueries({ queryKey: byOperation('communityControllerFindAllMine') });
  queryClient.invalidateQueries({ queryKey: byOperation('communityControllerFindOne') });
  queryClient.invalidateQueries({ queryKey: byOperation('communityControllerFindAllWithStats') });
  queryClient.invalidateQueries({ queryKey: byOperation('communityControllerFindOneWithStats') });
}

export function invalidateInstanceRoleQueries(queryClient: QueryClient) {
  queryClient.invalidateQueries({ queryKey: byOperation('rolesControllerGetInstanceRoles') });
  queryClient.invalidateQueries({ queryKey: byOperation('rolesControllerGetInstanceRoleUsers') });
}

export function invalidateInviteQueries(queryClient: QueryClient) {
  queryClient.invalidateQueries({ queryKey: byOperation('inviteControllerGetInvites') });
  queryClient.invalidateQueries({ queryKey: byOperation('inviteControllerGetInvite') });
  queryClient.invalidateQueries({ queryKey: byOperation('inviteControllerGetCustomLink') });
}

export function invalidateViewerQueries(queryClient: QueryClient) {
  queryClient.invalidateQueries({ queryKey: byOperation('membershipControllerFindViewersForChannel') });
}

export function invalidateChannelMembershipQueries(queryClient: QueryClient) {
  invalidateViewerQueries(queryClient);
  queryClient.invalidateQueries({ queryKey: byOperation('channelMembershipControllerFindAllForChannel') });
  queryClient.invalidateQueries({ queryKey: byOperation('channelMembershipControllerFindAllForUser') });
  queryClient.invalidateQueries({ queryKey: byOperation('channelMembershipControllerFindMyChannelMemberships') });
  queryClient.invalidateQueries({ queryKey: byOperation('channelMembershipControllerFindOne') });
}

export function invalidateModerationQueries(queryClient: QueryClient) {
  queryClient.invalidateQueries({ queryKey: byOperation('moderationControllerGetBanList') });
  queryClient.invalidateQueries({ queryKey: byOperation('moderationControllerGetModerationLogs') });
}

export function invalidateTimeoutQueries(queryClient: QueryClient) {
  queryClient.invalidateQueries({ queryKey: byOperation('moderationControllerGetTimeoutList') });
  queryClient.invalidateQueries({ queryKey: byOperation('moderationControllerGetTimeoutStatus') });
  queryClient.invalidateQueries({ queryKey: byOperation('moderationControllerGetModerationLogs') });
}

/**
 * Roles, members or bans changed, so who set a timeout may rank differently: the statuses that are timed out now are
 * read again (only their `canLift` can move). One still on its first read may have been answered before the change.
 */
export function invalidateTimedOutStatuses(queryClient: QueryClient, communityId: string) {
  void queryClient.invalidateQueries({
    queryKey: byOperation('moderationControllerGetTimeoutStatus'),
    predicate: ({ queryKey, state }) => {
      const key = queryKey[0] as { path?: { communityId?: string } } | undefined;
      if (key?.path?.communityId !== communityId) return false;
      const status = state.data as { isTimedOut?: boolean; expiresAt?: string } | undefined;
      if (status === undefined) return state.fetchStatus === 'fetching';
      return status.isTimedOut === true && !(status.expiresAt !== undefined && Date.parse(status.expiresAt) <= Date.now());
    },
  });
}

export function invalidateAliasGroupQueries(queryClient: QueryClient) {
  queryClient.invalidateQueries({ queryKey: byOperation('aliasGroupsControllerGetCommunityAliasGroups') });
  queryClient.invalidateQueries({ queryKey: byOperation('aliasGroupsControllerGetAliasGroup') });
}

export function invalidateClipQueries(queryClient: QueryClient) {
  queryClient.invalidateQueries({ queryKey: byOperation('livekitControllerGetMyClips') });
  queryClient.invalidateQueries({ queryKey: byOperation('livekitControllerGetUserPublicClips') });
}

export function invalidateFriendQueries(queryClient: QueryClient) {
  queryClient.invalidateQueries({ queryKey: byOperation('friendsControllerGetFriends') });
  queryClient.invalidateQueries({ queryKey: byOperation('friendsControllerGetPendingRequests') });
  queryClient.invalidateQueries({ queryKey: byOperation('friendsControllerGetFriendshipStatus') });
}

/** The people you blocked, and whether you blocked one person. */
export function invalidateBlockedQueries(queryClient: QueryClient) {
  queryClient.invalidateQueries({ queryKey: byOperation('userControllerGetBlockedUsers') });
  queryClient.invalidateQueries({ queryKey: byOperation('userControllerIsUserBlocked') });
}

export function invalidateDmGroupQueries(queryClient: QueryClient) {
  queryClient.invalidateQueries({ queryKey: byOperation('directMessagesControllerFindUserDmGroups') });
  queryClient.invalidateQueries({ queryKey: byOperation('directMessagesControllerFindDmGroup') });
}
