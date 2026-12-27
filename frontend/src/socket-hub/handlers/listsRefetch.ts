import type { QueryClient, QueryKey } from '@tanstack/react-query';
import type { OperationName } from '../../utils/operationKey';

/** Quiet time after the last reconnect before the lists are refreshed. */
export const RECONNECT_LISTS_DELAY_MS = 2_000;
/** A connection that never stays up this long still refreshes this often. */
export const RECONNECT_LISTS_MAX_WAIT_MS = 10_000;

/**
 * What socket events keep current besides messages, threads and what `handleReconnect` refreshes itself (#1476).
 * A new cache handler's query belongs here too: its events are lost while the socket is down.
 */
const LIST_QUERY_IDS = new Set<string>([
  // Communities and channels (being removed from one shows as a 403 on its refetch)
  'communityControllerFindAllMine',
  'communityControllerFindOne',
  'channelsControllerFindAllForCommunity',
  'channelsControllerFindOne',
  'channelsControllerGetMentionableChannels',
  // Members, roles, permissions
  'membershipControllerFindAllForCommunity',
  'membershipControllerFindViewersForChannel',
  'membershipControllerFindOne',
  'rolesControllerGetCommunityRoles',
  'rolesControllerGetRoleStyles',
  'rolesControllerGetMyRolesForCommunity',
  'rolesControllerGetMyRolesForChannel',
  'rolesControllerGetMyInstanceRoles',
  'channelPermissionsControllerGetMyCommunityChannelPermissions',
  'channelPermissionsControllerGetMyChannelPermissions',
  'channelPermissionsControllerListChannelPermissions',
  'channelPermissionsControllerGetOverwrites',
  // Moderation
  'moderationControllerGetBanList',
  'moderationControllerGetModerationLogs',
  'moderationControllerGetTimeoutList',
  'moderationControllerGetTimeoutStatus',
  'moderationControllerGetPinnedMessages',
  // DMs, friends, blocks
  'directMessagesControllerFindUserDmGroups',
  'directMessagesControllerFindDmGroup',
  'friendsControllerGetFriends',
  'friendsControllerGetPendingRequests',
  'friendsControllerGetFriendshipStatus',
  'userControllerGetBlockedUsers',
  'userControllerIsUserBlocked',
  // Community assets
  'customEmojiControllerListCommunityEmojis',
  'soundboardControllerListCommunitySounds',
  'soundboardControllerGetEntranceSound',
  'aliasGroupsControllerGetCommunityAliasGroups',
  'aliasGroupsControllerGetAliasGroup',
  'webhooksControllerFindAllForChannel',
  // Own profile, and presence that events only patch
  'userControllerGetProfile',
  'presenceControllerGetUserPresence',
  'presenceControllerGetMultipleUserPresence',
] satisfies OperationName[]);

/**
 * One query per person on screen: refetching them all would run into the server's rate limit. They are only marked
 * stale, and are read again when something next shows that person.
 */
const STALE_ONLY_IDS = new Set<string>(['userControllerGetUserById'] satisfies OperationName[]);

const idOf = (queryKey: QueryKey): string => (queryKey[0] as { _id?: string } | undefined)?._id ?? '';

interface PendingRefetch {
  timer: ReturnType<typeof setTimeout>;
  /** When the first reconnect of the burst happened. */
  since: number;
}

const pending = new WeakMap<QueryClient, PendingRefetch>();

/** Drop a pending refresh (the session ended). */
export function cancelListsRefetch(queryClient: QueryClient): void {
  clearTimeout(pending.get(queryClient)?.timer);
  pending.delete(queryClient);
}

/** Refresh the cached lists once per burst of reconnects: mounted queries refetch, the others turn stale. */
export function scheduleListsRefetch(queryClient: QueryClient): void {
  // No list cached, no timer.
  const cached = queryClient
    .getQueryCache()
    .getAll()
    .some(({ queryKey }) => LIST_QUERY_IDS.has(idOf(queryKey)) || STALE_ONLY_IDS.has(idOf(queryKey)));
  if (!cached) return;
  const since = pending.get(queryClient)?.since ?? Date.now();
  cancelListsRefetch(queryClient);
  const delay = Math.max(0, Math.min(RECONNECT_LISTS_DELAY_MS, since + RECONNECT_LISTS_MAX_WAIT_MS - Date.now()));
  const timer = setTimeout(() => {
    pending.delete(queryClient);
    void queryClient.invalidateQueries({ predicate: (query) => LIST_QUERY_IDS.has(idOf(query.queryKey)) });
    void queryClient.invalidateQueries({
      predicate: (query) => STALE_ONLY_IDS.has(idOf(query.queryKey)),
      refetchType: 'none',
    });
  }, delay);
  pending.set(queryClient, { timer, since });
}
