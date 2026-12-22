/**
 * Ties this browser's push subscription to the signed-in account: which
 * account it was last synced to the backend for, which users have push turned
 * on here (kept across sessions, so usePushResync can give it back), and
 * letting the subscription go when a session ends.
 */
import { pushNotificationsControllerUnsubscribe } from "../api-client/sdk.gen";
import { isPushSupported, getCurrentPushSubscription } from "./pushSubscription";
import { swDbGet, swDbSet, swDbDelete, SW_DB_KEYS } from "./swDb";
import { logger } from "./logger";

/** The longest each step of releasing the subscription may hold up a sign-out. */
export const PUSH_RELEASE_TIMEOUT_MS = 1500;

/** How many users this browser remembers as wanting push (oldest dropped). */
const MAX_WANTED_USERS = 10;

async function wantedUserIds(): Promise<string[]> {
  return (await swDbGet<string[]>(SW_DB_KEYS.wantedUserIds)) ?? [];
}

/** Whether `userId` has push turned on in this browser. */
export async function isPushWanted(userId: string): Promise<boolean> {
  return (await wantedUserIds()).includes(userId);
}

export async function rememberPushWanted(userId: string): Promise<void> {
  const others = (await wantedUserIds()).filter((id) => id !== userId);
  await swDbSet(SW_DB_KEYS.wantedUserIds, [...others, userId].slice(-MAX_WANTED_USERS));
}

// Bumped when push is released or turned off, so work started before knows
let generation = 0;
export const pushGeneration = (): number => generation;

/** `userId` turned push off: don't bring it back. */
export async function forgetPushWanted(userId: string): Promise<void> {
  generation++;
  const others = (await wantedUserIds()).filter((id) => id !== userId);
  await swDbSet(SW_DB_KEYS.wantedUserIds, others);
}

/**
 * Whether this browser's subscription may be posted for `userId`: it is not
 * known to be someone else's, or they have push turned on here anyway. One
 * with no recorded user predates the record and counts as theirs.
 */
export async function mayClaimPushSubscription(userId: string | null): Promise<boolean> {
  const owner = await swDbGet<string>(SW_DB_KEYS.lastSyncedUserId);
  return !owner || owner === userId || (userId !== null && (await isPushWanted(userId)));
}

const syncListeners = new Set<() => void>();

/** Hear of a subscription being synced (for the settings switch). */
export function onPushSynced(listener: () => void): () => void {
  syncListeners.add(listener);
  return () => {
    syncListeners.delete(listener);
  };
}

/** Record that the backend has this endpoint for `userId`. */
export async function recordPushSync(endpoint: string, userId: string | null): Promise<void> {
  await swDbSet(SW_DB_KEYS.lastSyncedEndpoint, endpoint);
  await swDbSet(SW_DB_KEYS.lastSyncedUserId, userId);
  if (userId) await rememberPushWanted(userId);
  syncListeners.forEach((listener) => listener());
}

/** Forget what was synced, so nothing stale is taken as up to date. */
export async function forgetPushSync(): Promise<void> {
  await swDbDelete(SW_DB_KEYS.lastSyncedEndpoint);
  await swDbDelete(SW_DB_KEYS.lastSyncedUserId);
  await swDbDelete(SW_DB_KEYS.pendingEndpoint);
}

/** `work`'s result, or undefined when it fails or takes too long. */
async function bounded<T>(work: Promise<T>, onTimeout?: () => void): Promise<T | undefined> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const timedOut = new Promise<undefined>((resolve) => {
    timer = setTimeout(() => {
      onTimeout?.();
      resolve(undefined);
    }, PUSH_RELEASE_TIMEOUT_MS);
  });
  try {
    return await Promise.race([work, timedOut]);
  } catch (err) {
    logger.warn("[Push] Could not release the subscription:", err);
    return undefined;
  } finally {
    clearTimeout(timer);
  }
}

/**
 * Stop push notifications to this browser. Best effort and bounded: it never
 * throws, and it works offline (the browser's own unsubscribe needs no server).
 * @param options.tellServer - Also remove it on the backend first, which
 *   needs a session that is still valid
 */
export function releasePushSubscription(
  options: { tellServer?: boolean } = {},
): Promise<void> {
  generation++;
  const released = release(options);
  releasing = released;
  return released;
}

let releasing: Promise<void> = Promise.resolve();

/** Resolves once the latest release is over. */
export const pushReleased = (): Promise<void> => releasing;

async function release({ tellServer = false }: { tellServer?: boolean }): Promise<void> {
  if (!isPushSupported()) return;
  const subscription = await bounded(getCurrentPushSubscription());
  if (subscription === undefined) return;
  if (subscription) {
    if (tellServer) {
      // Aborted on timeout: it must not go out later, under another session
      const abort = new AbortController();
      await bounded(
        pushNotificationsControllerUnsubscribe({
          body: { endpoint: subscription.endpoint },
          signal: abort.signal,
        }),
        () => abort.abort(),
      );
    }
    // Still there: keep the record of whose it is
    if ((await bounded(subscription.unsubscribe())) === undefined) return;
  }
  await bounded(forgetPushSync());
}
