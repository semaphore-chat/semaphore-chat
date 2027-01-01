/**
 * Keeping loaded channel and DM lists and threads right across socket gaps (#839).
 *
 * A loaded one is never refetched by TanStack (useMessages and useThreadReplies make it static): after a reconnect it
 * is re-read here and merged by id, a message list from the live edge down to the oldest loaded row, a thread from its
 * start to where it was loaded. Socket events never cancel that read, or a first load: they are written at once,
 * recorded in a journal, and applied again on top of the answer. So every update given to `writeFromEvent` must be
 * safe to apply twice.
 */
import type { Query, QueryClient, QueryKey } from '@tanstack/react-query';
import type { ThreadRepliesResponseDto } from '../api-client/types.gen';
import {
  deleteMessageFromInfinite,
  findMessageInInfinite,
  isDetachedFromLiveEdge,
  updateMessageInInfinite,
  type MessagesInfiniteData,
  type MessagesPage,
} from '../utils/messageCacheUpdaters';
import { MESSAGE_MAX_PAGES, messageQueryKeyForContext } from '../utils/messageQueryKeys';
import {
  messagesControllerFindOneQueryKey,
  moderationControllerGetPinnedMessagesQueryKey,
} from '../api-client/@tanstack/react-query.gen';
import type { Message } from '../types/message.type';
import {
  fetchMessagesPage,
  fetchThreadPage,
  messageListFromKey,
  threadFromKey,
  type MessageList,
  type ThreadList,
} from '../utils/messagePages';
import { anchorsOf, mergeResync, mergeThreadResync, serverIdsOf, type Anchors } from '../utils/mergeResync';
import { getHttpStatus } from '../utils/httpError';
import { logger } from '../utils/logger';
import { byOperation } from '../utils/operationKey';
import { mergeRow } from '../e2ee/chat/rows';
import { forgetFiles } from '../e2ee/chat/files';
import { dropOpened } from '../e2ee/chat/openedStore';
import { takeServerSets } from '../e2ee/chat/opener';

// Writes go to differently shaped caches (lists and thread replies).
// eslint-disable-next-line @typescript-eslint/no-explicit-any
type Update = (old: any) => any;

interface Run {
  abort: AbortController;
  journal: Update[];
  /** The quick retries are used up: the run goes on only while the list has observers. */
  slow?: boolean;
}

interface ListSync {
  /** Set while the list is stale since a reconnect (what `ListKind.anchorsOf` gave then). */
  anchors?: unknown;
  /** The resync in progress. */
  run?: Run;
  /** Writes made during a first load or whole-list TanStack fetch. */
  fetchJournal?: Update[];
}

/** One read of a list, from its newest end (messages) or its start (a thread). */
interface Read {
  /** The pages read so far. */
  pages: unknown[];
  /** Reads one more page: true when no more are needed. */
  next(signal: AbortSignal): Promise<boolean>;
  /** The list as cached now with the answer merged in; undefined if it has changed so that it must be read again. */
  merge(cached: unknown): unknown;
}

/** What differs between a message list (pages) and a thread (one flat entry). */
interface ListKind {
  /** What to remember of the data as it was before the gap. */
  anchorsOf(data: unknown): unknown;
  /** The data cannot be joined up with a new read: reset it. */
  detached(data: unknown): boolean;
  /** `data` is what is cached as the read starts. */
  begin(data: unknown, anchors: unknown): Read;
}

/**
 * The next page of a read. A continuation token is a message id: if that message has been deleted, the server answers
 * with an empty last page, the same as at the end of the list. The read starts over once to tell them apart.
 */
function pageReader<Page extends { continuationToken?: string }>(
  fetchPage: (token: string, signal: AbortSignal) => Promise<Page>,
  isEmpty: (page: Page) => boolean,
  done: (page: Page, pages: Page[]) => boolean,
) {
  const pages: Page[] = [];
  let restarted = false;
  return {
    pages,
    async next(signal: AbortSignal): Promise<boolean> {
      const token = pages[pages.length - 1]?.continuationToken ?? '';
      const page = await fetchPage(token, signal);
      if (token && isEmpty(page) && !page.continuationToken && !restarted) {
        restarted = true;
        pages.length = 0;
        return false;
      }
      pages.push(page);
      return !page.continuationToken || done(page, pages);
    },
  };
}

const messageKind = (list: MessageList): ListKind => ({
  anchorsOf: (data) => anchorsOf(data as MessagesInfiniteData),
  // The window no longer reaches the live edge.
  detached: (data) => isDetachedFromLiveEdge(data as MessagesInfiniteData),
  begin(data, anchorData) {
    const anchors = anchorData as Anchors;
    const known = serverIdsOf(data as MessagesInfiniteData);
    // 4 extra pages let about 100 missed messages arrive without the reader losing their place.
    const maxPages = Math.min(MESSAGE_MAX_PAGES, Math.ceil(anchors.ids.size / 25) + 4);
    const reader = pageReader<MessagesPage>(
      (pageParam, signal) => fetchMessagesPage({ ...list, pageParam, signal }),
      (page) => !page.messages.length,
      (page, pages) => {
        const last = page.messages[page.messages.length - 1];
        return (
          anchors.ids.size === 0 ||
          pages.length >= maxPages ||
          page.messages.some((m) => m.id === anchors.oldestId) ||
          (!!last && Date.parse(last.sentAt) < anchors.oldestSentAt)
        );
      },
    );
    return { ...reader, merge: (cached) => mergeResync(cached as MessagesInfiniteData, anchors, reader.pages, known) };
  },
});

/** A thread is not read past this many pages. */
const THREAD_MAX_PAGES = 20;

const threadKind = (thread: ThreadList): ListKind => ({
  anchorsOf: () => true,
  detached: () => false,
  begin(data) {
    // Read as far as was loaded: to the reply the next page starts after, or to the end.
    const { replies, continuationToken: loadedTo } = data as ThreadRepliesResponseDto;
    const tokenReply = replies.find((reply) => reply.id === loadedTo);
    const until = tokenReply ? Date.parse(tokenReply.sentAt) : Infinity;
    const reader = pageReader<ThreadRepliesResponseDto>(
      (continuationToken, signal) => fetchThreadPage({ ...thread, continuationToken, signal }),
      (page) => !page.replies.length,
      (page, pages) => {
        const last = page.replies[page.replies.length - 1];
        return pages.length >= THREAD_MAX_PAGES || (!!last && Date.parse(last.sentAt) >= until);
      },
    );
    return {
      ...reader,
      // A next page that was loaded meanwhile is not in this read: read again, further.
      merge: (cached) => {
        const now = cached as ThreadRepliesResponseDto;
        return now.continuationToken === loadedTo ? mergeThreadResync(now, reader.pages) : undefined;
      },
    };
  },
});

function kindOf(queryKey: QueryKey): ListKind | undefined {
  const list = messageListFromKey(queryKey);
  if (list) return messageKind(list);
  const thread = threadFromKey(queryKey);
  return thread && threadKind(thread);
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
  // A write that changes nothing is skipped: it would still make the data look freshly fetched.
  const current = queryClient.getQueryData<T>(queryKey);
  if (current !== undefined && update(current) === current) return;
  queryClient.setQueryData<T>(queryKey, update);
}

/** A message and where it is. */
export interface MessageRef {
  id: string;
  channelId?: string | null;
  directMessageGroupId?: string | null;
  /** Set for a thread reply. */
  parentMessageId?: string | null;
}

/**
 * Applies one change of a message (an event, the reader's own action, an upload's result, a reaction) to every loaded
 * cache that holds it: the conversation's list, the windows around jumped-to messages, its thread's replies, the copy
 * fetched by id and the pins. `change` returns the message as it is now, or null when it is deleted. It must be safe
 * to apply twice. A cache that was not loaded stays that way.
 */
export async function applyToMessage(
  queryClient: QueryClient,
  ref: MessageRef,
  change: ((message: Message) => Message) | null,
): Promise<void> {
  const inPages = (old: MessagesInfiniteData | undefined) => {
    const found = findMessageInInfinite(old, ref.id);
    if (!found) return old;
    return change ? updateMessageInInfinite(old, change(found)) : deleteMessageFromInfinite(old, ref.id);
  };
  const writes: Promise<void>[] = [];
  const listKey = messageQueryKeyForContext(ref);
  if (listKey) writes.push(writeFromEvent<MessagesInfiniteData>(queryClient, listKey, inPages));

  const loaded = (filter: QueryKey) =>
    queryClient
      .getQueryCache()
      .findAll({ queryKey: filter })
      // A failed first load holds nothing, and writing to it would start it again.
      .filter(({ state }) => state.data !== undefined || state.fetchStatus !== 'idle');

  const around = ref.channelId
    ? byOperation('messagesControllerFindAroundForChannel', { path: { channelId: ref.channelId } })
    : byOperation('messagesControllerFindAroundForGroup', { path: { groupId: ref.directMessageGroupId } });
  if (listKey) {
    for (const { queryKey } of loaded(around)) {
      writes.push(writeFromEvent<MessagesInfiniteData>(queryClient, queryKey, inPages));
    }
  }

  // A delete does not say whether the message was a reply, or to what: every thread is looked at.
  if (ref.parentMessageId || !change) {
    for (const { queryKey } of loaded(byOperation('threadsControllerGetReplies'))) {
      const thread = threadFromKey(queryKey);
      // Not a later page's entry.
      if (!thread || (ref.parentMessageId && thread.parentMessageId !== ref.parentMessageId)) continue;
      writes.push(
        writeFromEvent<ThreadRepliesResponseDto>(queryClient, queryKey, (old) => {
          if (!old?.replies.some((reply) => reply.id === ref.id)) return old;
          const replies = change
            ? old.replies.map((reply) => (reply.id === ref.id ? (change(reply) as typeof reply) : reply))
            : old.replies.filter((reply) => reply.id !== ref.id);
          return { ...old, replies };
        }),
      );
    }
  }

  const byId = messagesControllerFindOneQueryKey({ path: { id: ref.id } });
  if (queryClient.getQueryData(byId) !== undefined) {
    if (change) {
      writes.push(writeFromEvent<Message>(queryClient, byId, (old) => (old ? change(old) : old)));
    } else {
      void queryClient.invalidateQueries({ queryKey: byId });
    }
  }

  // The pinned list has its own shape: read it again if it shows this message.
  if (ref.channelId) {
    const pins = moderationControllerGetPinnedMessagesQueryKey({ path: { channelId: ref.channelId } });
    if (queryClient.getQueryData<{ id: string }[]>(pins)?.some((pin) => pin.id === ref.id)) {
      void queryClient.invalidateQueries({ queryKey: pins });
    }
  }
  await Promise.all(writes);
}

/** A message as the server has it now, keeping the row's client id (its React key). */
export const replacedBy =
  (next: Message) =>
  (old: Message): Message => {
    const merged = mergeRow(old, next);
    return old.clientId && !merged.clientId ? { ...merged, clientId: old.clientId } : merged;
  };

/**
 * Records that a loaded list may have a gap. An earlier record is kept: after a second disconnect, the rows from
 * between the two are already across a gap. A read in progress is dropped: its pages may predate this gap.
 */
export function markStale(queryClient: QueryClient, query: Query): void {
  const data = query.state.data;
  const kind = kindOf(query.queryKey);
  if (data === undefined || !kind) return;
  const sync = syncFor(queryClient, query);
  stopRun(sync);
  sync.anchors ??= kind.anchorsOf(data);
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

/**
 * Reads until the list has all it needs, retrying a failing read: after a failure it goes on from the last page read.
 * False if the run was stopped or given up.
 */
async function readAll(queryClient: QueryClient, query: Query, sync: ListSync, run: Run, read: Read): Promise<boolean> {
  const { queryKey } = query;
  let attempt = 0;
  let readBefore = 0;
  for (;;) {
    try {
      const done = await read.next(run.abort.signal);
      if (sync.run !== run) return false;
      if (done) return true;
    } catch (error) {
      if (sync.run !== run) return false;
      const status = getHttpStatus(error);
      if (status === 403 || status === 404) {
        // The reload shows the "gone / no access" screen.
        void queryClient.resetQueries({ queryKey, exact: true });
        return false;
      }
      // Progress since the last failure: a long read under a rate limit, not a read that does not work.
      if (read.pages.length > readBefore) attempt = 0;
      readBefore = read.pages.length;
      if (attempt === RETRY_DELAYS_MS.length) {
        logger.warn('Could not fetch missed messages:', error);
        run.slow = true;
      }
      if (attempt >= RETRY_DELAYS_MS.length && !query.getObserversCount()) {
        // `anchors` stays: the next open or reconnect tries again.
        sync.run = undefined;
        return false;
      }
      if (!(await pause(RETRY_DELAYS_MS[attempt] ?? SLOW_RETRY_MS, run.abort.signal))) return false;
      attempt++;
    }
  }
}

async function resync(queryClient: QueryClient, query: Query, kind: ListKind, sync: ListSync, run: Run) {
  const { queryKey } = query;
  for (;;) {
    const before = query.state.data;
    const read = kind.begin(before, sync.anchors);
    if (!(await readAll(queryClient, query, sync, run, read))) return;

    const list = messageListFromKey(queryKey);
    let forget: ((message: Message) => Message) | undefined;
    if (list?.type === 'dm') {
      const pages = read.pages as MessagesPage[];
      const taking = takeServerSets(
        list.id,
        pages.flatMap((page) => page.messages),
        (before as MessagesInfiniteData).pages.flatMap((page) => page.messages),
      );
      if (taking) {
        const taken = await taking;
        if (sync.run !== run) return;
        for (const page of pages) page.messages = page.messages.map((row) => taken.read.get(row.id) ?? row);
        forget = taken.forget;
      }
    }

    // It would otherwise write back its old pages.
    if (query.state.fetchStatus !== 'idle') {
      await queryClient.cancelQueries({ queryKey, exact: true });
      if (sync.run !== run) return;
    }
    const cached = queryClient.getQueryData(queryKey);
    const usable = cached !== undefined && !kind.detached(cached);
    let held = cached;
    if (usable && forget) {
      const { pages } = cached as MessagesInfiniteData;
      held = { ...(cached as MessagesInfiniteData), pages: pages.map((page) => ({ ...page, messages: page.messages.map(forget) })) };
    }
    const merged = usable ? read.merge(held) : undefined;
    if (usable && merged === undefined) continue;
    sync.run = undefined;
    sync.anchors = undefined;
    if (usable) {
      queryClient.setQueryData(queryKey, replay(merged, run.journal));
      if (messageListFromKey(queryKey)) {
        // Removed during the gap: no opened text or file stays
        const kept = serverIdsOf(merged as MessagesInfiniteData);
        for (const id of serverIdsOf(cached as MessagesInfiniteData)) {
          if (kept.has(id)) continue;
          dropOpened(id);
          forgetFiles(id);
        }
      }
    }
    return;
  }
}

/** Re-read a loaded list and merge the answer in. Replaces a read already running. */
export function startResync(queryClient: QueryClient, query: Query): void {
  const data = query.state.data;
  const kind = kindOf(query.queryKey);
  if (data === undefined || !kind) return;
  // There is nothing to join up with.
  if (kind.detached(data)) {
    void queryClient.resetQueries({ queryKey: query.queryKey, exact: true });
    return;
  }
  markStale(queryClient, query);
  const sync = syncFor(queryClient, query);
  const run: Run = { abort: new AbortController(), journal: [] };
  sync.run = run;
  void resync(queryClient, query, kind, sync, run);
}

/**
 * For a list being opened: resync it if it went stale while nobody viewed it, or its last resync failed, or (with
 * `maxAgeMs`) its data is older than that.
 */
export function resyncIfStale(queryClient: QueryClient, queryKey: QueryKey, maxAgeMs = Infinity): void {
  const query = queryClient.getQueryCache().find({ queryKey, exact: true });
  if (!query || query.state.data === undefined) return;
  const sync = syncFor(queryClient, query);
  if (sync.run) return;
  const old = Date.now() - query.state.dataUpdatedAt > maxAgeMs;
  if (sync.anchors || query.state.isInvalidated || old) startResync(queryClient, query);
}

/** "Try again": refetch what failed. A loaded message list or thread is static, so it is resynced instead. */
export function retryFailedQueries(queryClient: QueryClient): void {
  for (const query of queryClient.getQueryCache().findAll({ type: 'active' })) {
    if (query.state.status === 'error' && kindOf(query.queryKey)) startResync(queryClient, query);
  }
  void queryClient.refetchQueries({ type: 'active', predicate: (query) => query.state.status === 'error' });
}
