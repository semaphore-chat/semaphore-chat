import type { QueryClient, InfiniteData } from '@tanstack/react-query';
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

/**
 * Consolidated reconnect handler. After a socket reconnect, invalidate all
 * caches that may have missed updates during the disconnect gap.
 */
export function handleReconnect(queryClient: QueryClient): void {
  // A reconnect is the usual sign the server restarted, perhaps into a new version
  checkForUpdate();

  // The lists around the messages, friend requests with their badge and alerts included, once per burst of reconnects.
  scheduleListsRefetch(queryClient);

  // Messages (see messageSync.ts). A detached window (newest page evicted at
  // MESSAGE_MAX_PAGES) no longer includes the live edge: reset it instead.
  for (const _id of [
    'messagesControllerFindAllForChannel',
    'messagesControllerFindAllForGroup',
  ]) {
    for (const query of queryClient.getQueryCache().findAll({ queryKey: [{ _id }] })) {
      const data = query.state.data as
        | InfiniteData<PaginatedMessagesResponseDto>
        | undefined;
      // No data: a first load may have been answered before the socket rejoined its rooms.
      if (!data || isDetachedFromLiveEdge(data)) {
        void queryClient.resetQueries({ queryKey: query.queryKey, exact: true });
      } else {
        // Not a TanStack refetch: our own resync, at once for a list on screen, else when it is opened.
        markStale(queryClient, query);
        void queryClient.invalidateQueries({ queryKey: query.queryKey, exact: true, refetchType: 'none' });
        if (query.getObserversCount() > 0) startResync(queryClient, query);
      }
    }
  }

  // Threads: the same resync. (Entries for later pages are one-off reads, not lists.)
  for (const query of queryClient.getQueryCache().findAll({ queryKey: [{ _id: 'threadsControllerGetReplies' }] })) {
    if (!threadFromKey(query.queryKey)) continue;
    if (query.state.data === undefined) {
      void queryClient.resetQueries({ queryKey: query.queryKey, exact: true });
    } else {
      markStale(queryClient, query);
      if (query.getObserversCount() > 0) startResync(queryClient, query);
    }
  }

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
