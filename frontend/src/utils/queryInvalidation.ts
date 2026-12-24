import type { QueryClient } from "@tanstack/react-query";

export function invalidateChannelQueries(queryClient: QueryClient) {
  queryClient.invalidateQueries({ queryKey: [{ _id: 'channelsControllerFindAllForCommunity' }] });
  queryClient.invalidateQueries({ queryKey: [{ _id: 'channelsControllerFindOne' }] });
  queryClient.invalidateQueries({ queryKey: [{ _id: 'channelsControllerGetMentionableChannels' }] });
}

export function invalidateRoleQueries(queryClient: QueryClient) {
  queryClient.invalidateQueries({ queryKey: [{ _id: 'rolesControllerGetCommunityRoles' }] });
  queryClient.invalidateQueries({ queryKey: [{ _id: 'rolesControllerGetUsersForRole' }] });
}

export function invalidateAllRoleQueries(queryClient: QueryClient) {
  invalidateRoleQueries(queryClient);
  queryClient.invalidateQueries({ queryKey: [{ _id: 'rolesControllerGetMyRolesForCommunity' }] });
  queryClient.invalidateQueries({ queryKey: [{ _id: 'rolesControllerGetMyRolesForChannel' }] });
  queryClient.invalidateQueries({ queryKey: [{ _id: 'rolesControllerGetMyInstanceRoles' }] });
  queryClient.invalidateQueries({ queryKey: [{ _id: 'rolesControllerGetUserRolesForCommunity' }] });
  queryClient.invalidateQueries({ queryKey: [{ _id: 'rolesControllerGetUserRolesForChannel' }] });
  queryClient.invalidateQueries({ queryKey: [{ _id: 'rolesControllerGetUserInstanceRoles' }] });
  // Membership responses now include roles, so invalidate when roles change
  invalidateViewerQueries(queryClient);
  queryClient.invalidateQueries({ queryKey: [{ _id: 'membershipControllerFindAllForCommunity' }] });
  // ...and so does one member's entry (their profile's "Roles").
  queryClient.invalidateQueries({ queryKey: [{ _id: 'membershipControllerFindOne' }] });
}

export function invalidateMemberQueries(queryClient: QueryClient) {
  invalidateViewerQueries(queryClient);
  queryClient.invalidateQueries({ queryKey: [{ _id: 'membershipControllerFindAllForCommunity' }] });
  queryClient.invalidateQueries({ queryKey: [{ _id: 'membershipControllerFindAllForUser' }] });
  queryClient.invalidateQueries({ queryKey: [{ _id: 'membershipControllerFindMyMemberships' }] });
  queryClient.invalidateQueries({ queryKey: [{ _id: 'membershipControllerFindOne' }] });
  queryClient.invalidateQueries({ queryKey: [{ _id: 'membershipControllerSearchCommunityMembers' }] });
  // Add member searches the people not in the community
  queryClient.invalidateQueries({ queryKey: [{ _id: 'userControllerSearchUsers' }] });
}

export function invalidateCommunityQueries(queryClient: QueryClient) {
  queryClient.invalidateQueries({ queryKey: [{ _id: 'communityControllerFindAll' }] });
  queryClient.invalidateQueries({ queryKey: [{ _id: 'communityControllerFindAllMine' }] });
  queryClient.invalidateQueries({ queryKey: [{ _id: 'communityControllerFindOne' }] });
  queryClient.invalidateQueries({ queryKey: [{ _id: 'communityControllerFindAllWithStats' }] });
  queryClient.invalidateQueries({ queryKey: [{ _id: 'communityControllerFindOneWithStats' }] });
}

export function invalidateInstanceRoleQueries(queryClient: QueryClient) {
  queryClient.invalidateQueries({ queryKey: [{ _id: 'rolesControllerGetInstanceRoles' }] });
  queryClient.invalidateQueries({ queryKey: [{ _id: 'rolesControllerGetInstanceRoleUsers' }] });
}

export function invalidateInviteQueries(queryClient: QueryClient) {
  queryClient.invalidateQueries({ queryKey: [{ _id: 'inviteControllerGetInvites' }] });
  queryClient.invalidateQueries({ queryKey: [{ _id: 'inviteControllerGetInvite' }] });
}

export function invalidateViewerQueries(queryClient: QueryClient) {
  queryClient.invalidateQueries({ queryKey: [{ _id: 'membershipControllerFindViewersForChannel' }] });
}

export function invalidateChannelMembershipQueries(queryClient: QueryClient) {
  invalidateViewerQueries(queryClient);
  queryClient.invalidateQueries({ queryKey: [{ _id: 'channelMembershipControllerFindAllForChannel' }] });
  queryClient.invalidateQueries({ queryKey: [{ _id: 'channelMembershipControllerFindAllForUser' }] });
  queryClient.invalidateQueries({ queryKey: [{ _id: 'channelMembershipControllerFindMyChannelMemberships' }] });
  queryClient.invalidateQueries({ queryKey: [{ _id: 'channelMembershipControllerFindOne' }] });
}

export function invalidateModerationQueries(queryClient: QueryClient) {
  queryClient.invalidateQueries({ queryKey: [{ _id: 'moderationControllerGetBanList' }] });
  queryClient.invalidateQueries({ queryKey: [{ _id: 'moderationControllerGetModerationLogs' }] });
}

export function invalidateTimeoutQueries(queryClient: QueryClient) {
  queryClient.invalidateQueries({ queryKey: [{ _id: 'moderationControllerGetTimeoutList' }] });
  queryClient.invalidateQueries({ queryKey: [{ _id: 'moderationControllerGetTimeoutStatus' }] });
  queryClient.invalidateQueries({ queryKey: [{ _id: 'moderationControllerGetModerationLogs' }] });
}

/**
 * Roles, members or bans changed, so who set a timeout may rank differently: the statuses that are timed out now are
 * read again (only their `canLift` can move). One still on its first read may have been answered before the change.
 */
export function invalidateTimedOutStatuses(queryClient: QueryClient, communityId: string) {
  void queryClient.invalidateQueries({
    predicate: ({ queryKey, state }) => {
      const key = queryKey[0] as { _id?: string; path?: { communityId?: string } } | undefined;
      if (key?._id !== 'moderationControllerGetTimeoutStatus' || key.path?.communityId !== communityId) return false;
      const status = state.data as { isTimedOut?: boolean; expiresAt?: string } | undefined;
      if (status === undefined) return state.fetchStatus === 'fetching';
      return status.isTimedOut === true && !(status.expiresAt !== undefined && Date.parse(status.expiresAt) <= Date.now());
    },
  });
}

export function invalidateAliasGroupQueries(queryClient: QueryClient) {
  queryClient.invalidateQueries({ queryKey: [{ _id: 'aliasGroupsControllerGetCommunityAliasGroups' }] });
  queryClient.invalidateQueries({ queryKey: [{ _id: 'aliasGroupsControllerGetAliasGroup' }] });
}

export function invalidateClipQueries(queryClient: QueryClient) {
  queryClient.invalidateQueries({ queryKey: [{ _id: 'livekitControllerGetMyClips' }] });
  queryClient.invalidateQueries({ queryKey: [{ _id: 'livekitControllerGetUserPublicClips' }] });
}

export function invalidateFriendQueries(queryClient: QueryClient) {
  queryClient.invalidateQueries({ queryKey: [{ _id: 'friendsControllerGetFriends' }] });
  queryClient.invalidateQueries({ queryKey: [{ _id: 'friendsControllerGetPendingRequests' }] });
  queryClient.invalidateQueries({ queryKey: [{ _id: 'friendsControllerGetFriendshipStatus' }] });
}

/** The people you blocked, and whether you blocked one person. */
export function invalidateBlockedQueries(queryClient: QueryClient) {
  queryClient.invalidateQueries({ queryKey: [{ _id: 'userControllerGetBlockedUsers' }] });
  queryClient.invalidateQueries({ queryKey: [{ _id: 'userControllerIsUserBlocked' }] });
}

export function invalidateDmGroupQueries(queryClient: QueryClient) {
  queryClient.invalidateQueries({ queryKey: [{ _id: 'directMessagesControllerFindUserDmGroups' }] });
  queryClient.invalidateQueries({ queryKey: [{ _id: 'directMessagesControllerFindDmGroup' }] });
}
