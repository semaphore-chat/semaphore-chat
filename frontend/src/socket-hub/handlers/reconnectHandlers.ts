import type { QueryClient, InfiniteData, Query } from '@tanstack/react-query';
import {
  readReceiptsControllerGetUnreadCountsQueryKey,
  notificationsControllerGetUnreadCountQueryKey,
  notificationsControllerGetNotificationsQueryKey,
  notificationsControllerGetChannelOverridesQueryKey,
  presenceControllerGetBulkPresenceQueryKey,
} from '../../api-client/@tanstack/react-query.gen';
import type { PaginatedMessagesResponseDto } from '../../api-client/types.gen';
import { checkForUpdate } from '../../utils/swUpdate';
import { isDetachedFromLiveEdge } from '../../utils/messageCacheUpdaters';
import { threadFromKey } from '../../utils/messagePages';
import { markStale, startResync } from '../messageSync';
import { scheduleListsRefetch } from './listsRefetch';
import { scheduleOnlineRefetch } from './roleStylesCache';

const MESSAGE_LIST_IDS = ['messagesControllerFindAllForChannel', 'messagesControllerFindAllForGroup'];

const loadedLists = (queryClient: QueryClient) => [
  ...MESSAGE_LIST_IDS.flatMap((_id) => queryClient.getQueryCache().findAll({ queryKey: [{ _id }] })),
  ...queryClient
    .getQueryCache()
    .findAll({ queryKey: [{ _id: 'threadsControllerGetReplies' }] })
    // Entries for later pages are one-off reads, not lists.
    .filter((query) => threadFromKey(query.queryKey)),
];

/**
 * Records what each loaded message list and thread held before this connection's events, so that the read made once
 * the server has joined the rooms covers everything since. Asks for nothing.
 */
export function markReconnectGap(queryClient: QueryClient): void {
  for (const query of loadedLists(queryClient)) markStale(queryClient, query);
}

/** Messages and threads after a gap (see messageSync.ts). */
function catchUpMessageLists(queryClient: QueryClient): void {
  for (const query of loadedLists(queryClient)) {
    const thread = !!threadFromKey(query.queryKey);
    const data = query.state.data as InfiniteData<PaginatedMessagesResponseDto> | undefined;
    // No data: a first load may have been answered before the socket rejoined its rooms. A detached window (newest
    // page evicted at MESSAGE_MAX_PAGES) no longer includes the live edge: reset it instead.
    if (!data || (!thread && isDetachedFromLiveEdge(data))) {
      void queryClient.resetQueries({ queryKey: query.queryKey, exact: true });
    } else {
      // Not a TanStack refetch: our own resync, at once for a list on screen, else when it is opened.
      markStale(queryClient, query);
      if (!thread) void queryClient.invalidateQueries({ queryKey: query.queryKey, exact: true, refetchType: 'none' });
      if (query.getObserversCount() > 0) startResync(queryClient, query);
    }
  }
}

/** Runs `then` now, or after the first load on its way: that one is not cancelled, so nothing appears any later. */
function afterFirstLoad(queryClient: QueryClient, query: Query, then: () => void): void {
  const loading = () => query.state.data === undefined && query.state.fetchStatus === 'fetching';
  if (!loading()) return then();
  const unsubscribe = queryClient.getQueryCache().subscribe((event) => {
    if (event.query !== query || (event.type !== 'removed' && loading())) return;
    unsubscribe();
    if (event.type !== 'removed') then();
  });
}

/** What a new or changed message shows up in, besides the message lists. */
const FIRST_CONNECT_IDS = [
  'readReceiptsControllerGetUnreadCounts',
  'readReceiptsControllerGetDmPeerReads',
  'notificationsControllerGetUnreadCount',
  'notificationsControllerGetNotifications',
  'directMessagesControllerFindUserDmGroups',
];

/**
 * The first connection. The page loads without waiting for the socket, so what was asked before the server joined the
 * rooms may miss a message: the messages, and the counts they move, are read once more. The rest is not, to keep
 * the first load cheap.
 */
export function handleFirstConnect(queryClient: QueryClient): void {
  for (const query of loadedLists(queryClient)) {
    afterFirstLoad(queryClient, query, () => {
      if (query.state.data === undefined) return;
      markStale(queryClient, query);
      if (query.getObserversCount() > 0) startResync(queryClient, query);
    });
  }
  for (const _id of FIRST_CONNECT_IDS) {
    for (const query of queryClient.getQueryCache().findAll({ queryKey: [{ _id }] })) {
      afterFirstLoad(queryClient, query, () => void queryClient.invalidateQueries({ queryKey: query.queryKey, exact: true }));
    }
  }
}

/**
 * Consolidated reconnect handler. After a socket reconnect, invalidate all
 * caches that may have missed updates during the disconnect gap.
 */
export function handleReconnect(queryClient: QueryClient): void {
  // A reconnect is the usual sign the server restarted, perhaps into a new version
  checkForUpdate();

  // The lists around the messages, friend requests with their badge and alerts included, once per burst of reconnects.
  scheduleListsRefetch(queryClient);

  catchUpMessageLists(queryClient);

  // Read receipts
  queryClient.invalidateQueries({
    queryKey: readReceiptsControllerGetUnreadCountsQueryKey(),
  });
  queryClient.invalidateQueries({
    queryKey: [{ _id: 'readReceiptsControllerGetDmPeerReads' }],
  });

  // Notifications
  queryClient.invalidateQueries({
    queryKey: notificationsControllerGetUnreadCountQueryKey(),
  });
  queryClient.invalidateQueries({
    queryKey: notificationsControllerGetNotificationsQueryKey(),
  });
  queryClient.invalidateQueries({
    queryKey: notificationsControllerGetChannelOverridesQueryKey(),
  });
  queryClient.invalidateQueries({
    queryKey: [{ _id: 'notificationsControllerGetChannelOverride' }],
  });
  queryClient.invalidateQueries({
    queryKey: [{ _id: 'notificationsControllerGetSettings' }],
  });

  // Online presence: USER_OFFLINE / USER_ONLINE missed during the gap would
  // otherwise show people in the wrong state until the 60 s stale time lapses.
  // One key serves every member list (bulk presence).
  queryClient.invalidateQueries({
    queryKey: presenceControllerGetBulkPresenceQueryKey(),
  });

  // The per-community online ids and count: the same events feed it, so events
  // missed during the gap would leave it wrong until its stale time lapses.
  queryClient.invalidateQueries({
    queryKey: [{ _id: 'presenceControllerGetCommunityPresence' }],
  });

  // The online members (#1285): every client reconnects at once after a restart, so after a random delay.
  scheduleOnlineRefetch(queryClient);

  // Voice presence (safety net for missed events during disconnect)
  queryClient.invalidateQueries({
    queryKey: [{ _id: 'voicePresenceControllerGetChannelPresence' }],
  });
  queryClient.invalidateQueries({
    queryKey: [{ _id: 'dmVoicePresenceControllerGetDmPresence' }],
  });
}
