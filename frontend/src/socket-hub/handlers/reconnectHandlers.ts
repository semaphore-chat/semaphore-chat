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
import { byOperation, type OperationName } from '../../utils/operationKey';
import { recheckClipJobs } from '../../data/replayClipJobs';

const MESSAGE_LIST_IDS: OperationName[] = ['messagesControllerFindAllForChannel', 'messagesControllerFindAllForGroup'];

const loadedLists = (queryClient: QueryClient) => [
  ...MESSAGE_LIST_IDS.flatMap((_id) => queryClient.getQueryCache().findAll({ queryKey: byOperation(_id) })),
  ...queryClient
    .getQueryCache()
    .findAll({ queryKey: byOperation('threadsControllerGetReplies') })
    // Entries for later pages are one-off reads, not lists.
    .filter((query) => threadFromKey(query.queryKey)),
];

/** A message list whose newest page was evicted (MESSAGE_MAX_PAGES): it no longer includes the live edge. */
const isHistory = (query: Query) =>
  !threadFromKey(query.queryKey) &&
  isDetachedFromLiveEdge(query.state.data as InfiniteData<PaginatedMessagesResponseDto> | undefined);

/**
 * On every connect, before its events land in the lists: records what each message list and thread held, so that the
 * read made once the server has joined the rooms covers everything since.
 *
 * After a gap, what no such read can mend is loaded anew here: history without its live edge, and a first load that
 * may hang on, or have been answered by, the connection that is gone.
 */
export function markReconnectGap(queryClient: QueryClient, reconnected: boolean): void {
  for (const query of loadedLists(queryClient)) {
    if (reconnected && (query.state.data === undefined || isHistory(query))) {
      void queryClient.resetQueries({ queryKey: query.queryKey, exact: true });
    } else {
      markStale(queryClient, query);
    }
  }
}

/**
 * Messages and threads once the server has joined the rooms (see messageSync.ts). Only a list that ends at the newest
 * message has anything to catch up: history stays as it is, so this never takes a reader away from what they read.
 */
function catchUpMessageLists(queryClient: QueryClient): void {
  for (const query of loadedLists(queryClient)) {
    afterFirstLoad(queryClient, query, () => {
      if (query.state.data === undefined || isHistory(query)) return;
      // Not a TanStack refetch: our own resync, at once for a list on screen, else when it is opened.
      markStale(queryClient, query);
      if (!threadFromKey(query.queryKey)) {
        void queryClient.invalidateQueries({ queryKey: query.queryKey, exact: true, refetchType: 'none' });
      }
      if (query.getObserversCount() > 0) startResync(queryClient, query);
    });
  }
}

/** Runs `then` now, or after the first load on its way: that one is not cancelled, so nothing appears any later. */
function afterFirstLoad(queryClient: QueryClient, query: Query, then: () => void): void {
  const loading = () => query.state.data === undefined && query.state.fetchStatus !== 'idle';
  if (!loading()) return then();
  const unsubscribe = queryClient.getQueryCache().subscribe((event) => {
    if (event.query !== query || (event.type !== 'removed' && loading())) return;
    unsubscribe();
    if (event.type !== 'removed') then();
  });
}

/** What a new or changed message shows up in, besides the message lists. */
const FIRST_CONNECT_IDS: OperationName[] = [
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
  catchUpMessageLists(queryClient);
  for (const _id of FIRST_CONNECT_IDS) {
    for (const query of queryClient.getQueryCache().findAll({ queryKey: byOperation(_id) })) {
      afterFirstLoad(queryClient, query, () => void queryClient.invalidateQueries({ queryKey: query.queryKey, exact: true }));
    }
  }
}

/**
 * Consolidated reconnect handler. Once a reconnected socket is in its rooms,
 * invalidate all caches that may have missed updates during the disconnect
 * gap. `markReconnectGap` has run when it connected.
 */
export function handleReconnect(queryClient: QueryClient): void {
  // A reconnect is the usual sign the server restarted, perhaps into a new version
  checkForUpdate();

  // The lists around the messages, friend requests with their badge and alerts included, once per burst of reconnects.
  scheduleListsRefetch(queryClient);

  catchUpMessageLists(queryClient);

  // A replay clip finished during the gap is not announced again
  recheckClipJobs();

  // Read receipts
  queryClient.invalidateQueries({
    queryKey: readReceiptsControllerGetUnreadCountsQueryKey(),
  });
  queryClient.invalidateQueries({
    queryKey: byOperation('readReceiptsControllerGetDmPeerReads'),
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
    queryKey: byOperation('notificationsControllerGetChannelOverride'),
  });
  queryClient.invalidateQueries({
    queryKey: byOperation('notificationsControllerGetSettings'),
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
    queryKey: byOperation('presenceControllerGetCommunityPresence'),
  });

  // The online members (#1285): every client reconnects at once after a restart, so after a random delay.
  scheduleOnlineRefetch(queryClient);

  // Voice presence (safety net for missed events during disconnect)
  queryClient.invalidateQueries({
    queryKey: byOperation('voicePresenceControllerGetChannelPresence'),
  });
  queryClient.invalidateQueries({
    queryKey: byOperation('dmVoicePresenceControllerGetDmPresence'),
  });
}
