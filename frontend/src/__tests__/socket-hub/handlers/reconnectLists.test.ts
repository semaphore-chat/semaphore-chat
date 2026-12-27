/** After a socket reconnect, the lists socket events keep current are refreshed, once per burst (#1476). */
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { QueryClient, QueryObserver } from '@tanstack/react-query';
import { handleReconnect } from '../../../socket-hub/handlers/reconnectHandlers';
import { RECONNECT_LISTS_DELAY_MS, RECONNECT_LISTS_MAX_WAIT_MS } from '../../../socket-hub/handlers/listsRefetch';
import { clearSessionCaches } from '../../../utils/clearSessionCaches';

const key = (_id: string) => [{ _id }];

const LISTS = [
  'communityControllerFindAllMine',
  'communityControllerFindOne',
  'channelsControllerFindAllForCommunity',
  'channelsControllerFindOne',
  'channelsControllerGetMentionableChannels',
  'membershipControllerFindAllForCommunity',
  'membershipControllerFindOne',
  'rolesControllerGetCommunityRoles',
  'rolesControllerGetMyRolesForCommunity',
  'rolesControllerGetMyRolesForChannel',
  'rolesControllerGetMyInstanceRoles',
  'channelPermissionsControllerGetMyCommunityChannelPermissions',
  'channelPermissionsControllerGetOverwrites',
  'moderationControllerGetBanList',
  'moderationControllerGetModerationLogs',
  'moderationControllerGetTimeoutList',
  'moderationControllerGetTimeoutStatus',
  'moderationControllerGetPinnedMessages',
  'directMessagesControllerFindUserDmGroups',
  'directMessagesControllerFindDmGroup',
  'friendsControllerGetFriends',
  'friendsControllerGetPendingRequests',
  'friendsControllerGetFriendshipStatus',
  'userControllerGetBlockedUsers',
  'userControllerIsUserBlocked',
  'customEmojiControllerListCommunityEmojis',
  'soundboardControllerListCommunitySounds',
  'soundboardControllerGetEntranceSound',
  'aliasGroupsControllerGetCommunityAliasGroups',
  'aliasGroupsControllerGetAliasGroup',
  'webhooksControllerFindAllForChannel',
  'userControllerGetProfile',
  'presenceControllerGetUserPresence',
  'presenceControllerGetMultipleUserPresence',
];

describe('handleReconnect and the lists', () => {
  let queryClient: QueryClient;
  const unsubscribes: Array<() => void> = [];

  /** A query on screen, with its data in and a long stale time; returns its fetch function. */
  const mount = (_id: string) => {
    const queryFn = vi.fn().mockResolvedValue(['fresh']);
    queryClient.setQueryData(key(_id), ['cached']);
    const observer = new QueryObserver(queryClient, { queryKey: key(_id), queryFn, staleTime: Infinity });
    unsubscribes.push(observer.subscribe(() => undefined));
    return queryFn;
  };

  beforeEach(() => {
    vi.useFakeTimers();
    queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  });

  afterEach(() => {
    unsubscribes.splice(0).forEach((unsubscribe) => unsubscribe());
    queryClient.clear();
    vi.useRealTimers();
  });

  it.each(LISTS)('refetches a mounted %s', async (_id) => {
    const queryFn = mount(_id);

    handleReconnect(queryClient);
    await vi.advanceTimersByTimeAsync(RECONNECT_LISTS_DELAY_MS);

    expect(queryFn).toHaveBeenCalledTimes(1);
  });

  it('only marks an unmounted list stale, and creates no query', async () => {
    queryClient.setQueryData(key('friendsControllerGetFriends'), []);

    handleReconnect(queryClient);
    const queries = queryClient.getQueryCache().getAll().length;
    await vi.advanceTimersByTimeAsync(RECONNECT_LISTS_DELAY_MS);

    expect(queryClient.getQueryState(key('friendsControllerGetFriends'))?.isInvalidated).toBe(true);
    expect(queryClient.getQueryCache().getAll()).toHaveLength(queries);
  });

  it('marks user lookups stale without refetching them', async () => {
    const queryFn = mount('userControllerGetUserById');

    handleReconnect(queryClient);
    await vi.advanceTimersByTimeAsync(RECONNECT_LISTS_DELAY_MS);

    expect(queryFn).not.toHaveBeenCalled();
    expect(queryClient.getQueryState(key('userControllerGetUserById'))?.isInvalidated).toBe(true);
  });

  it('gives several quick reconnects one round', async () => {
    const queryFn = mount('channelsControllerFindAllForCommunity');

    for (let i = 0; i < 4; i++) {
      handleReconnect(queryClient);
      await vi.advanceTimersByTimeAsync(RECONNECT_LISTS_DELAY_MS / 2);
    }
    expect(queryFn).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(RECONNECT_LISTS_DELAY_MS * 3);

    expect(queryFn).toHaveBeenCalledTimes(1);
  });

  it('still refreshes a connection that keeps dropping', async () => {
    const queryFn = mount('channelsControllerFindAllForCommunity');

    for (let waited = 0; waited < RECONNECT_LISTS_MAX_WAIT_MS; waited += 1_000) {
      handleReconnect(queryClient);
      await vi.advanceTimersByTimeAsync(1_000);
    }

    expect(queryFn).toHaveBeenCalledTimes(1);
  });

  it('starts no timer with no list cached', () => {
    handleReconnect(queryClient);

    expect(vi.getTimerCount()).toBe(0);
  });

  it('drops a pending round when the session ends', async () => {
    queryClient.setQueryData(key('friendsControllerGetFriends'), []);
    handleReconnect(queryClient);
    clearSessionCaches(queryClient);
    const queryFn = mount('friendsControllerGetFriends');
    await vi.advanceTimersByTimeAsync(RECONNECT_LISTS_MAX_WAIT_MS);

    expect(queryFn).not.toHaveBeenCalled();
  });
});
