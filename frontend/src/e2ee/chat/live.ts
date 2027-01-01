/**
 * The opener in the running app: writes what was opened late into the cache, tries waiting rows again, and tells
 * the opener who the other person of a DM is.
 */
import type { QueryClient } from '@tanstack/react-query';
import { directMessagesControllerFindUserDmGroupsOptions, instanceControllerGetPublicSettingsOptions } from '../../api-client/@tanstack/react-query.gen';
import { applyToMessage } from '../../socket-hub/messageSync';
import type { Message } from '../../types/message.type';
import { logger } from '../../utils/logger';
import { messageListFromKey } from '../../utils/messagePages';
import type { OperationName } from '../../utils/operationKey';
import { getAccessTokenUserId } from '../../utils/tokenService';
import { configureDmSend, type DmKind } from '../../data/chat/dmSend';
import { subscribeE2ee, getE2eeSnapshot } from '../device';
import {
  configureOpener,
  openerGeneration,
  openMessages,
  refreshRemovedDevices,
  subscribeOpenedLate,
} from './opener';
import { hasOpened } from './openedStore';
import { mergeSets, needsSets } from './reactions';
import { applyOpened } from './rows';

/** Saves come in bursts: what they make possible is asked for once. */
export const RETRY_JOIN_MS = 250;

let client: QueryClient | null = null;
/** Reads of the DM list made for an id it lacked: one for each per connection. */
const askedFor = new Map<string, ReturnType<typeof readGroups>>();

const readGroups = (queryClient: QueryClient) =>
  queryClient.fetchQuery({ ...directMessagesControllerFindUserDmGroupsOptions(), staleTime: 0 });

async function kindOf(queryClient: QueryClient, dm: string): Promise<DmKind | null> {
  const options = directMessagesControllerFindUserDmGroupsOptions();
  let groups = await queryClient.ensureQueryData(options);
  // A DM made since the list was read
  if (!groups.some((group) => group.id === dm)) {
    let read = askedFor.get(dm);
    if (!read) {
      read = readGroups(queryClient);
      askedFor.set(dm, read);
      read.catch(() => askedFor.delete(dm));
    }
    groups = await read;
  }
  const group = groups.find((one) => one.id === dm);
  if (!group) return null;
  const me = getAccessTokenUserId();
  const others = group.members.filter((member) => member.user.id !== me);
  return { isGroup: group.isGroup, other: others.length === 1 ? others[0].user.id : null, others: others.length };
}

const toReadAgain = (row: Message, messageId?: string) => {
  const state = row.sealedState?.state;
  return !!row.pendingSealed || state === 'waiting' || !!(messageId && state && state !== 'open');
};

/** The loaded DM rows that are not open, or wait for a newer revision; by DM and then by message. */
function waitingRows(queryClient: QueryClient, only?: string, messageId?: string): Map<string, Map<string, Message>> {
  const found = new Map<string, Map<string, Message>>();
  for (const query of queryClient.getQueryCache().getAll()) {
    const list = messageListFromKey(query.queryKey);
    const id = (query.queryKey[0] as { _id?: OperationName } | undefined)?._id;
    if (list?.type !== 'dm' && id !== 'messagesControllerFindAroundForGroup') continue;
    const pages = (query.state.data as { pages?: { messages: Message[] }[] } | undefined)?.pages ?? [];
    for (const row of pages.flatMap((page) => page.messages)) {
      const dm = row.directMessageGroupId;
      if (!dm || (only && dm !== only) || (messageId && row.id !== messageId) || row.deletedAt) continue;
      // Damaged and too new stay so until the person asks
      if (!toReadAgain(row, messageId) && !needsSets(row)) continue;
      const rows = found.get(dm) ?? new Map<string, Message>();
      found.set(dm, rows.set(row.id, row));
    }
  }
  return found;
}

/** A write now would cancel a page of the DM being loaded: resolves once none is. */
function pagesIn(queryClient: QueryClient, dm: string): Promise<void> | void {
  const cache = queryClient.getQueryCache();
  const loading = () =>
    cache.getAll().some((query) => {
      const { fetchStatus, fetchMeta } = query.state;
      if (fetchStatus === 'idle' || !fetchMeta?.fetchMore) return false;
      const list = messageListFromKey(query.queryKey);
      const { _id, path } = (query.queryKey[0] ?? {}) as { _id?: OperationName; path?: { groupId?: string } };
      return list?.type === 'dm'
        ? list.id === dm
        : _id === 'messagesControllerFindAroundForGroup' && path?.groupId === dm;
    });
  if (!loading()) return;
  return new Promise((resolve) => {
    const unsubscribe = cache.subscribe(() => {
      if (loading()) return;
      unsubscribe();
      resolve();
    });
  });
}

async function write(queryClient: QueryClient, dm: string, opened: Message[]): Promise<void> {
  const session = openerGeneration();
  // Nothing loading: written at once
  const wait = pagesIn(queryClient, dm);
  if (wait) await wait;
  if (session !== openerGeneration()) return;
  for (const message of opened) {
    const state = message.sealedState?.state;
    const read = !!state && state !== 'waiting';
    if (!read && !message.openedReactions) continue;
    void applyToMessage(queryClient, { id: message.id, directMessageGroupId: dm }, (row) =>
      mergeSets(read ? applyOpened(row, message) : row, { openedReactions: message.openedReactions }),
    );
  }
}

/** Open again what is not open: after something changed, or when the person taps Try again. */
export async function retryWaiting(dm?: string, messageId?: string): Promise<void> {
  const queryClient = client;
  if (!queryClient) return;
  await Promise.all(
    [...waitingRows(queryClient, dm, messageId)].map(async ([chat, rows]) => {
      // A row whose reactions alone wait keeps its text
      const again = [...rows.values()].map((row) =>
        toReadAgain(row, messageId)
          ? { ...row, ...(row.pendingSealed ?? {}), spans: [], sealedState: undefined, pendingSealed: undefined }
          : row,
      );
      void write(queryClient, chat, await openMessages(chat, again));
    }),
  );
}

/** A new connection: an id the DM list lacks is asked for again, and waiting rows are tried. */
export function newConnection(): Promise<void> {
  askedFor.clear();
  return retryWaiting();
}

/**
 * Binds the opener to the app's cache. Waiting rows are tried again when the stored state or what this device is
 * changes (a list, a listing, a seal's arrival all save it), never on a timer.
 */
export function bindOpening(queryClient: QueryClient): () => void {
  client = queryClient;
  configureOpener({ member: async (dm) => (await kindOf(queryClient, dm))?.other ?? null });
  configureDmSend(
    (dm) => kindOf(queryClient, dm),
    // Settings that never came are asked for again
    () =>
      void queryClient.refetchQueries(
        {
          queryKey: instanceControllerGetPublicSettingsOptions().queryKey,
          predicate: (query) => query.state.data === undefined,
        },
        { cancelRefetch: false },
      ),
  );
  const unsubscribeLate = subscribeOpenedLate((dm, opened) => void write(queryClient, dm, opened));

  const mark = () => {
    const snapshot = getE2eeSnapshot();
    const seen = snapshot.leader ?? snapshot;
    return `${seen.phase} ${seen.saves}`;
  };
  let last = mark();
  let running = false;
  let again = false;
  const retry = async () => {
    if (running) {
      again = true;
      return;
    }
    running = true;
    try {
      do {
        again = false;
        if (hasOpened()) await refreshRemovedDevices();
        await retryWaiting();
      } while (again);
    } catch (error) {
      logger.warn('[e2ee] waiting messages could not be tried again', (error as Error)?.name);
    } finally {
      running = false;
    }
  };
  let joined: ReturnType<typeof setTimeout> | undefined;
  const unsubscribe = subscribeE2ee(() => {
    const now = mark();
    if (now === last) return;
    last = now;
    joined ??= setTimeout(() => {
      joined = undefined;
      void retry();
    }, RETRY_JOIN_MS);
  });
  return () => {
    clearTimeout(joined);
    askedFor.clear();
    unsubscribe();
    unsubscribeLate();
    configureOpener();
    configureDmSend(null);
    client = null;
  };
}
