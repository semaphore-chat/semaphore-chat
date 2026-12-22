/**
 * Keeping loaded channel and DM lists right across socket gaps (#839).
 *
 * A loaded list is never refetched by TanStack (useMessages makes it static): after a reconnect it is re-read here,
 * from the live edge down to the oldest loaded row, and merged by id. Socket events never cancel that read, or a
 * first load: they are written at once, recorded in a journal, and applied again on top of the answer. So every
 * update given to `writeFromEvent` must be safe to apply twice.
 */
import type { Query, QueryClient, QueryKey } from '@tanstack/react-query';
import { isDetachedFromLiveEdge, type MessagesInfiniteData, type MessagesPage } from '../utils/messageCacheUpdaters';
import { MESSAGE_MAX_PAGES } from '../utils/messageQueryKeys';
import { fetchMessagesPage, messageListFromKey, type MessageList } from '../utils/messagePages';
import { anchorsOf, mergeResync, serverIdsOf, type Anchors } from '../utils/mergeResync';
import { getHttpStatus } from '../utils/httpError';
import { logger } from '../utils/logger';

// Writes go to differently shaped caches (lists and thread replies).
// eslint-disable-next-line @typescript-eslint/no-explicit-any
type Update = (old: any) => any;

interface Run {
  abort: AbortController;
  journal: Update[];
  /** The server rows cached when the run started (see mergeResync). */
  known: Set<string>;
  /** The quick retries are used up: the run goes on only while the list has observers. */
  slow?: boolean;
  /** The read was started over once, after a follow-up page came back empty. */
  restarted?: boolean;
}

interface ListSync {
  /** Set while the list is stale since a reconnect. */
  anchors?: Anchors;
  /** The resync in progress. */
  run?: Run;
  /** Writes made during a first load or whole-list TanStack fetch. */
  fetchJournal?: Update[];
}

/** Waits before the second and third attempt at a failing read. */
const RETRY_DELAYS_MS = [2000, 10000];
/** The wait between later attempts, made while the list is on screen. */
const SLOW_RETRY_MS = 30_000;

const clients = new WeakMap<QueryClient, Map<string, ListSync>>();

const replay = <T>(data: T, journal: Update[]): T => journal.reduce((value, update) => update(value), data);

function stopRun(sync: ListSync): void {
  sync.run?.abort.abort();
  sync.run = undefined;
}

function recordsFor(queryClient: QueryClient): Map<string, ListSync> {
  const existing = clients.get(queryClient);
  if (existing) return existing;
  const records = new Map<string, ListSync>();
  clients.set(queryClient, records);
  queryClient.getQueryCache().subscribe((event) => {
    const { queryHash, queryKey, state } = event.query;
    const sync = records.get(queryHash);
    if (!sync) return;
    // Also queryClient.clear() at sign-out.
    if (event.type === 'removed') {
      stopRun(sync);
      records.delete(queryHash);
      return;
    }
    // Nobody is waiting any more: opening the list starts a new read at once.
    if (event.type === 'observerRemoved' && sync.run?.slow && !event.query.getObserversCount()) stopRun(sync);
    if (event.type !== 'updated') return;
    // Reset ("jump to present"): what is loaded next comes from the live edge.
    if (state.data === undefined) {
      stopRun(sync);
      sync.anchors = undefined;
    }
    if (sync.fetchJournal && state.fetchStatus === 'idle') {
      // Cleared first: the write below comes back through here.
      const journal = sync.fetchJournal;
      sync.fetchJournal = undefined;
      if (state.data !== undefined) queryClient.setQueryData(queryKey, (old: unknown) => replay(old, journal));
    }
  });
  return records;
}

function syncFor(queryClient: QueryClient, query: Query): ListSync {
  const records = recordsFor(queryClient);
  const sync = records.get(query.queryHash) ?? {};
  records.set(query.queryHash, sync);
  return sync;
}

/** A socket event's write into a cached message list (or thread). */
export async function writeFromEvent<T>(
  queryClient: QueryClient,
  queryKey: QueryKey,
  update: (old: T | undefined) => T | undefined,
): Promise<void> {
  const query = queryClient.getQueryCache().find({ queryKey, exact: true });
  if (query) {
    const { data, fetchStatus, fetchMeta } = query.state;
    // A failed or cancelled first load: nothing to write into, and the new load includes the event.
    if (data === undefined && fetchStatus === 'idle') {
      void queryClient.resetQueries({ queryKey, exact: true });
      return;
    }
    const sync = syncFor(queryClient, query);
    sync.run?.journal.push(update);
    if (fetchStatus !== 'idle') {
      // A page load writes back the pages it captured when it started: cancel it.
      if (data !== undefined && fetchMeta?.fetchMore) await queryClient.cancelQueries({ queryKey, exact: true });
      else (sync.fetchJournal ??= []).push(update);
    }
  }
  queryClient.setQueryData<T>(queryKey, update);
}

/**
 * Records that a loaded list may have a gap. An earlier record is kept: after a second disconnect, the rows from
 * between the two are already across a gap. A read in progress is dropped: its pages may predate this gap.
 */
export function markStale(queryClient: QueryClient, query: Query): void {
  const data = query.state.data as MessagesInfiniteData | undefined;
  if (!data) return;
  const sync = syncFor(queryClient, query);
  stopRun(sync);
  sync.anchors ??= anchorsOf(data);
}

/**
 * Read from the live edge down to the oldest anchor, adding to `pages`: after a failure it goes on from the last page
 * read. False if the run was stopped.
 */
async function readPages(
  list: MessageList,
  anchors: Anchors,
  sync: ListSync,
  run: Run,
  pages: MessagesPage[],
): Promise<boolean> {
  // 4 extra pages let about 100 missed messages arrive without the reader losing their place.
  const maxPages = Math.min(MESSAGE_MAX_PAGES, Math.ceil(anchors.ids.size / 25) + 4);
  for (;;) {
    const pageParam = pages[pages.length - 1]?.continuationToken ?? '';
    const page = await fetchMessagesPage({ ...list, pageParam, signal: run.abort.signal });
    if (sync.run !== run) return false;
    // The token is a message id. If that message has been deleted, the server answers with an empty last page, the
    // same as at the end of the history: start over once to tell them apart.
    if (pageParam && !page.messages.length && !page.continuationToken && !run.restarted) {
      run.restarted = true;
      pages.length = 0;
      continue;
    }
    pages.push(page);
    const last = page.messages[page.messages.length - 1];
    if (
      !page.continuationToken ||
      anchors.ids.size === 0 ||
      pages.length >= maxPages ||
      page.messages.some((m) => m.id === anchors.oldestId) ||
      (last && Date.parse(last.sentAt) < anchors.oldestSentAt)
    ) {
      return true;
    }
  }
}

/** Resolves false if aborted first. */
function pause(ms: number, signal: AbortSignal): Promise<boolean> {
  return new Promise((resolve) => {
    const onAbort = () => {
      clearTimeout(timer);
      resolve(false);
    };
    const timer = setTimeout(() => {
      signal.removeEventListener('abort', onAbort);
      resolve(true);
    }, ms);
    signal.addEventListener('abort', onAbort, { once: true });
  });
}

async function resync(queryClient: QueryClient, query: Query, sync: ListSync, run: Run, anchors: Anchors) {
  const { queryKey } = query;
  const list = messageListFromKey(queryKey);
  if (!list) return;
  const pages: MessagesPage[] = [];
  let attempt = 0;
  let readBefore = 0;
  for (;;) {
    try {
      if (!(await readPages(list, anchors, sync, run, pages))) return;
      break;
    } catch (error) {
      if (sync.run !== run) return;
      const status = getHttpStatus(error);
      if (status === 403 || status === 404) {
        // The reload shows the "gone / no access" screen.
        void queryClient.resetQueries({ queryKey, exact: true });
        return;
      }
      // Progress since the last failure: a long read under a rate limit, not a read that does not work.
      if (pages.length > readBefore) attempt = 0;
      readBefore = pages.length;
      if (attempt === RETRY_DELAYS_MS.length) {
        logger.warn('Could not fetch missed messages:', error);
        run.slow = true;
      }
      if (attempt >= RETRY_DELAYS_MS.length && !query.getObserversCount()) {
        // `anchors` stays: the next open or reconnect tries again.
        sync.run = undefined;
        return;
      }
      if (!(await pause(RETRY_DELAYS_MS[attempt] ?? SLOW_RETRY_MS, run.abort.signal))) return;
      attempt++;
    }
  }

  // It would otherwise write back its old pages.
  if (query.state.fetchStatus !== 'idle') {
    await queryClient.cancelQueries({ queryKey, exact: true });
    if (sync.run !== run) return;
  }
  const cached = queryClient.getQueryData<MessagesInfiniteData>(queryKey);
  sync.run = undefined;
  sync.anchors = undefined;
  if (!cached || isDetachedFromLiveEdge(cached)) return;
  queryClient.setQueryData<MessagesInfiniteData>(queryKey, replay(mergeResync(cached, anchors, pages, run.known), run.journal));
}

/** Re-read a loaded list and merge the answer in. Replaces a read already running. */
export function startResync(queryClient: QueryClient, query: Query): void {
  const data = query.state.data as MessagesInfiniteData | undefined;
  if (!data) return;
  // The window no longer reaches the live edge: there is nothing to join up with.
  if (isDetachedFromLiveEdge(data)) {
    void queryClient.resetQueries({ queryKey: query.queryKey, exact: true });
    return;
  }
  markStale(queryClient, query);
  const sync = syncFor(queryClient, query);
  stopRun(sync);
  const run: Run = { abort: new AbortController(), journal: [], known: serverIdsOf(data) };
  sync.run = run;
  void resync(queryClient, query, sync, run, sync.anchors!);
}

/** For a list being opened: resync it if it went stale while nobody viewed it, or its last resync failed. */
export function resyncIfStale(queryClient: QueryClient, queryKey: QueryKey): void {
  const query = queryClient.getQueryCache().find({ queryKey, exact: true });
  if (!query || query.state.data === undefined) return;
  const sync = syncFor(queryClient, query);
  if (!sync.run && (sync.anchors || query.state.isInvalidated)) startResync(queryClient, query);
}

/** "Try again": refetch what failed. A loaded message list is static, so it is resynced instead. */
export function retryFailedQueries(queryClient: QueryClient): void {
  for (const query of queryClient.getQueryCache().findAll({ type: 'active' })) {
    if (query.state.status === 'error' && messageListFromKey(query.queryKey)) startResync(queryClient, query);
  }
  void queryClient.refetchQueries({ type: 'active', predicate: (query) => query.state.status === 'error' });
}
