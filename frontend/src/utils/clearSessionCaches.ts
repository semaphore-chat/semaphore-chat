import type { QueryClient } from "@tanstack/react-query";
import { abortAllAttachmentSends } from "./attachmentSend";
import { clearOpened } from "../e2ee/chat/opener";
import { clearDmSends } from "../data/chat/dmSend";
import { clearSlowmode } from "../data/slowmode";
import { cancelNotificationsRefetch } from "../socket-hub/handlers/notificationsRefetch";
import { cancelListsRefetch } from "../socket-hub/handlers/listsRefetch";

/**
 * Drop everything the TanStack Query client holds about the signed-out
 * account (profile, communities, DMs, unread counts, cached messages), so the
 * next account signed in on this tab never sees it, even briefly.
 *
 * Part of endLocalSession(); call that, not this, to end a session.
 * `clear()` removes every query, and removing a query cancels its in-flight
 * fetch silently (query-core 5.x: `QueryCache.remove` -> `Query.destroy` ->
 * `cancel({ silent: true })`), so a late response can't repopulate the cache
 * and imperative `fetchQuery` callers aren't rejected with CancelledError.
 * Pending attachment uploads are aborted and dropped too.
 */
export function clearSessionCaches(queryClient: QueryClient): void {
  // Opened text, files and sending keys, and whatever is still being opened.
  clearOpened();
  clearDmSends();
  queryClient.clear();
  // A refetch still waiting for its burst to end belongs to the account too.
  cancelNotificationsRefetch(queryClient);
  cancelListsRefetch(queryClient);
  removeRetiredStorage();
  // In-flight uploads and their pending tiles belong to the account too.
  abortAllAttachmentSends();
  // Slow-mode waits belong to the account too.
  clearSlowmode();
}

/** What earlier versions kept in localStorage: profiles (`user_<id>`) and the community last opened. */
function removeRetiredStorage(): void {
  try {
    Object.keys(localStorage)
      .filter((key) => key.startsWith("user_") || key === "semaphore:lastCommunityId")
      .forEach((key) => localStorage.removeItem(key));
  } catch {
    // Storage unavailable: nothing was saved
  }
}

/**
 * After the signed-in screens have unmounted: drop every query no mounted
 * component observes. A signed-in screen that re-rendered between the
 * sign-out's clear() and its unmount rebuilt its query (and may have fired a
 * token-less fetch); this removes it, and cancels that fetch. Queries the
 * now-mounted screens (the login page's public settings) observe are kept.
 */
export function removeUnobservedQueries(queryClient: QueryClient): void {
  const cache = queryClient.getQueryCache();
  for (const query of cache.getAll()) {
    if (query.getObserversCount() === 0) cache.remove(query);
  }
  queryClient.getMutationCache().clear();
}
