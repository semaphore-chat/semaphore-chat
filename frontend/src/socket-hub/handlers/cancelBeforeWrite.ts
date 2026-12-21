import type { Query, QueryClient, QueryKey, Updater } from '@tanstack/react-query';

/** A refetch cancelled by events starts again this long after the last one... */
export const RESTART_QUIET_MS = 1000;
/** ...and at most this long after the first one, however busy the conversation is. */
export const RESTART_MAX_WAIT_MS = 5000;

interface Restart {
  timer?: ReturnType<typeof setTimeout>;
  deadline: number;
  /** A running fetch was cancelled: fetch again even if nobody views the list any more. */
  fetchUnviewed: boolean;
  /** Set while the restarted fetch runs: the event writes to apply again on top of its answer. */
  replay?: Array<() => void>;
}

/** Restarts per client, by query hash. */
const restarts = new WeakMap<QueryClient, Map<string, Restart>>();

function restartsFor(queryClient: QueryClient): Map<string, Restart> {
  const byHash = restarts.get(queryClient);
  if (byHash) return byHash;
  const created = new Map<string, Restart>();
  restarts.set(queryClient, created);
  // A removed query (also by queryClient.clear()) takes its timer with it.
  queryClient.getQueryCache().subscribe((event) => {
    if (event.type !== 'removed') return;
    clearTimeout(created.get(event.query.queryHash)?.timer);
    created.delete(event.query.queryHash);
  });
  return created;
}

async function runRestart(queryClient: QueryClient, query: Query, restart: Restart): Promise<void> {
  const byHash = restartsFor(queryClient);
  const { queryKey, queryHash } = query;
  if (!restart.fetchUnviewed && query.getObserversCount() === 0) {
    // Only marked stale: whoever opens it fetches it.
    byHash.delete(queryHash);
    return;
  }
  const replay: Array<() => void> = [];
  restart.replay = replay;
  await queryClient.refetchQueries({ queryKey, exact: true, type: 'all' });
  if (byHash.get(queryHash) !== restart) return;
  byHash.delete(queryHash);
  // A failed fetch left the writes in place, and the list marked stale.
  if (query.state.status !== 'error') replay.forEach((write) => write());
}

function scheduleRestart(queryClient: QueryClient, query: Query, fetchUnviewed: boolean): void {
  const byHash = restartsFor(queryClient);
  const restart = byHash.get(query.queryHash) ?? {
    deadline: Date.now() + RESTART_MAX_WAIT_MS,
    fetchUnviewed: false,
  };
  byHash.set(query.queryHash, restart);
  restart.fetchUnviewed ||= fetchUnviewed;
  clearTimeout(restart.timer);
  restart.timer = setTimeout(
    () => void runRestart(queryClient, query, restart),
    Math.max(0, Math.min(RESTART_QUIET_MS, restart.deadline - Date.now())),
  );
}

/**
 * A socket event's write into a cached list.
 *
 * A fetch already running was answered before the event and would overwrite it, so it is cancelled, and restarted
 * once the events pause (RESTART_QUIET_MS) or after RESTART_MAX_WAIT_MS at the latest: it fetches what was missed
 * while disconnected. The restarted fetch is never cancelled by further events, so it completes even in a
 * conversation that never pauses; their writes show at once and are applied again on top of its answer, so nothing
 * newer is overwritten. Every `update` must therefore be safe to apply twice.
 *
 * A list already marked stale (a reconnect marks the ones nobody views) keeps that mark: writing would clear it, and
 * opening the list would never fetch.
 *
 * Not while nothing is cached yet. Cancelling a first load reverts the query to "pending" with no fetch running, and
 * nothing starts it again (message lists never go stale), so the chat showed "No messages yet." for good and later
 * events had no list to land in. Every write here leaves a missing list alone, so restart that load instead: its
 * answer then includes the event.
 */
export async function writeFromEvent<T>(
  queryClient: QueryClient,
  queryKey: QueryKey,
  update: Updater<T | undefined, T | undefined>,
): Promise<void> {
  const write = () => void queryClient.setQueryData<T>(queryKey, update);
  if (queryClient.getQueryData(queryKey) === undefined) {
    void queryClient.resetQueries({ queryKey, exact: true });
    write();
    return;
  }
  const query = queryClient.getQueryCache().find({ queryKey, exact: true });
  const replay = query && restarts.get(queryClient)?.get(query.queryHash)?.replay;
  if (replay) {
    replay.push(write);
    write();
    return;
  }
  const state = queryClient.getQueryState(queryKey);
  const wasStale = state?.isInvalidated === true;
  // Loading one more page (scrolling back) is not a refetch: the reader asks for it again by scrolling, and a refetch
  // would read every loaded page.
  const wasRefetching = state !== undefined && state.fetchStatus !== 'idle' && !state.fetchMeta?.fetchMore;
  await queryClient.cancelQueries({ queryKey });
  write();
  if (!query || (!wasStale && !wasRefetching)) return;
  void queryClient.invalidateQueries({ queryKey, exact: true, refetchType: 'none' });
  if (wasRefetching || query.getObserversCount() > 0) scheduleRestart(queryClient, query, wasRefetching);
}
