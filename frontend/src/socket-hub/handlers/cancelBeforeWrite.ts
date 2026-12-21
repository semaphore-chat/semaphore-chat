import type { QueryClient, QueryKey } from '@tanstack/react-query';

/** Scheduled restarts, per client and query key, so a burst of events collapses into one refetch. */
const pendingRestarts = new WeakMap<QueryClient, Set<string>>();

/**
 * Restart a cancelled refetch of a loaded list once the event's write is done:
 * invalidating that exact query refetches it, so messages missed while
 * disconnected (the gap the refetch was fetching) land alongside the event.
 * Coalesced per query so rapid events collapse into one final refetch.
 */
function scheduleRestart(queryClient: QueryClient, queryKey: QueryKey): void {
  let keys = pendingRestarts.get(queryClient);
  if (!keys) {
    keys = new Set();
    pendingRestarts.set(queryClient, keys);
  }
  const key = JSON.stringify(queryKey);
  if (keys.has(key)) return;
  keys.add(key);
  queueMicrotask(() => {
    keys.delete(key);
    void queryClient.invalidateQueries({ queryKey, exact: true });
    // invalidateQueries refetches active queries only; a refetch that was
    // running on a query without an observer must still be started again.
    const query = queryClient.getQueryCache().find({ queryKey, exact: true });
    if (query && query.getObserversCount() === 0) {
      void queryClient.refetchQueries({ queryKey, exact: true, type: 'all' });
    }
  });
}

/**
 * Before a socket event writes into a cached list: cancel an in-flight fetch, so its answer (read before the event)
 * cannot overwrite the write.
 *
 * Not while nothing is cached yet. Cancelling a first load reverts the query to "pending" with no fetch running, and
 * nothing starts it again (message lists never go stale), so the chat showed "No messages yet." for good and later
 * events had no list to land in. Every write here leaves a missing list alone, so restart that load instead: its
 * answer then includes the event.
 *
 * Returns a callback for the caller to run once its write is done. When a refetch of a list that already had data
 * was cancelled, the callback invalidates that exact query again so the refetch restarts; a first load's reset
 * already restarted it.
 */
export async function cancelBeforeWrite(
  queryClient: QueryClient,
  queryKey: QueryKey,
): Promise<() => void> {
  if (queryClient.getQueryData(queryKey) === undefined) {
    void queryClient.resetQueries({ queryKey, exact: true });
    return () => undefined;
  }
  const state = queryClient.getQueryState(queryKey);
  // Loading one more page (scrolling back) is not a refetch: the reader asks for it again by scrolling, and a refetch
  // would read every loaded page.
  const wasRefetching = state !== undefined && state.fetchStatus !== 'idle' && !state.fetchMeta?.fetchMore;
  await queryClient.cancelQueries({ queryKey });
  if (!wasRefetching) return () => undefined;
  return () => scheduleRestart(queryClient, queryKey);
}
