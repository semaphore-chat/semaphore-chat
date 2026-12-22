/**
 * Ties this browser's push subscription to the signed-in account: which
 * account it was last synced to the backend for, which users have push turned
 * on here (kept across sessions, so usePushResync can give it back), and
 * letting the subscription and the notifications on screen go when the session
 * or the account they belong to leaves. The rules about whose they are all
 * live here.
 */
import {
  pushNotificationsControllerGetStatus,
  pushNotificationsControllerUnsubscribe,
} from "../api-client/sdk.gen";
import { isPushSupported, getCurrentPushSubscription } from "./pushSubscription";
import { swDbGet, swDbSet, swDbDelete, SW_DB_KEYS } from "./swDb";
import { logger } from "./logger";

/** The longest each step of releasing the subscription may hold up a sign-out. */
export const PUSH_RELEASE_TIMEOUT_MS = 1500;

/** Web Lock that keeps two tabs from syncing and releasing at once. */
export const PUSH_LOCK_NAME = "semaphore:push-subscription";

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

/** The user the subscription was last synced for, or null when not recorded. */
const recordedOwner = () => swDbGet<string>(SW_DB_KEYS.lastSyncedUserId);

/**
 * Whether this browser's subscription may be posted for `userId` as it is: it
 * is recorded as theirs, or has no recorded user and they have push turned on
 * here. One recorded for someone else never is.
 */
export async function mayClaimPushSubscription(userId: string | null): Promise<boolean> {
  if (!userId) return false;
  const owner = await recordedOwner();
  return owner ? owner === userId : isPushWanted(userId);
}

/**
 * The browser's subscription, when `userId` (signed in now) may have it. One
 * that is someone else's is dropped, with what is on screen, so their
 * notifications stop coming here. One with no recorded user (from before users
 * were recorded) is theirs only if the server already has a subscription for
 * them; it throws, changing nothing, when the server can't say.
 */
export async function claimPushSubscription(userId: string): Promise<PushSubscription | null> {
  const subscription = await getCurrentPushSubscription();
  if (!subscription) return null;
  const owner = await recordedOwner();
  if (await mayClaimPushSubscription(userId)) return subscription;
  if (!owner) {
    const { data } = await pushNotificationsControllerGetStatus({ throwOnError: true });
    if (data.subscriptionCount > 0) return subscription;
  }
  await dropSubscription(subscription, owner);
  await bounded(closeNotifications());
  return null;
}

/**
 * Unsubscribe in the browser and forget the record, unless the subscription or
 * its recorded user changed meanwhile (another tab).
 */
async function dropSubscription(
  subscription: PushSubscription,
  owner: string | null,
): Promise<void> {
  const current = await bounded(getCurrentPushSubscription());
  if (current === undefined) return;
  if (current && current.endpoint !== subscription.endpoint) return;
  if ((await bounded(recordedOwner())) !== owner) return;
  // Still there: keep the record of whose it is
  if (current && (await bounded(current.unsubscribe())) === undefined) return;
  await bounded(forgetPushSync());
}

/** Close this origin's notifications that are still on screen. */
async function closeNotifications(): Promise<void> {
  const registration = await navigator.serviceWorker?.getRegistration();
  const shown = (await registration?.getNotifications()) ?? [];
  shown.forEach((notification) => notification.close());
}

/**
 * Close the notifications on screen as `leavingUserId` leaves this tab, unless
 * the subscription is someone else's by now (then they may be theirs).
 * Bounded, never throws.
 */
export async function closeShownNotifications(leavingUserId: string | null): Promise<void> {
  const owner = await bounded(recordedOwner());
  if (owner && leavingUserId && owner !== leavingUserId) return;
  await bounded(closeNotifications());
}

/**
 * Run `work` while no other tab is syncing or releasing. Waits only so long:
 * without the lock (or without Web Locks) it runs anyway.
 */
export async function withPushLock<T>(work: () => Promise<T>): Promise<T> {
  const locks = typeof navigator !== "undefined" ? navigator.locks : undefined;
  if (typeof locks?.request !== "function") return work();

  const abort = new AbortController();
  const timer = setTimeout(() => abort.abort(), PUSH_RELEASE_TIMEOUT_MS);
  let started = false;
  try {
    return await locks.request(PUSH_LOCK_NAME, { signal: abort.signal }, () => {
      started = true;
      clearTimeout(timer);
      return work();
    });
  } catch (err) {
    if (started) throw err;
    logger.warn("[Push] Going on without the cross-tab lock:", err);
    return work();
  } finally {
    clearTimeout(timer);
  }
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

/**
 * recordPushSync after a sync that took a while: only if the browser still has
 * that subscription and `userId` still wants push (another tab may have
 * changed either).
 * @returns Whether it was recorded
 */
export async function recordPushSyncIfCurrent(
  endpoint: string,
  userId: string,
): Promise<boolean> {
  const current = await getCurrentPushSubscription();
  if (current?.endpoint !== endpoint || !(await isPushWanted(userId))) return false;
  await recordPushSync(endpoint, userId);
  return true;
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

interface ReleaseOptions {
  /** Also remove it on the backend first, which needs a session that is still valid */
  tellServer?: boolean;
  /**
   * The user who is leaving (read before the tokens are cleared). A
   * subscription recorded for someone else is left alone. Null when unknown.
   */
  userId?: string | null;
}

/**
 * Stop push notifications to this browser and close those on screen. Best
 * effort and bounded: it never throws, and it works offline (the browser's own
 * unsubscribe needs no server).
 */
export function releasePushSubscription(options: ReleaseOptions = {}): Promise<void> {
  generation++;
  const released = isPushSupported() ? withPushLock(() => release(options)) : Promise.resolve();
  releasing = released;
  return released;
}

let releasing: Promise<void> = Promise.resolve();

/** Resolves once the latest release is over. */
export const pushReleased = (): Promise<void> => releasing;

async function release({ tellServer = false, userId = null }: ReleaseOptions): Promise<void> {
  const owner = (await bounded(recordedOwner())) ?? null;
  // Someone else signed in since: theirs, like what is on screen
  if (owner && userId && owner !== userId) return;

  const subscription = await bounded(getCurrentPushSubscription());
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
    await dropSubscription(subscription, owner);
  } else if (subscription === null) {
    await bounded(forgetPushSync());
  }
  await bounded(closeNotifications());
}
