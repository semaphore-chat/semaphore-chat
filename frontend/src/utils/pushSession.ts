/**
 * Ties this browser's push subscription to the signed-in account: which
 * account it was last synced to the backend for, and letting it go when that
 * account's session ends.
 */
import { pushNotificationsControllerUnsubscribe } from "../api-client/sdk.gen";
import { isPushSupported, getCurrentPushSubscription } from "./pushSubscription";
import { swDbSet, swDbDelete, SW_DB_KEYS } from "./swDb";
import { logger } from "./logger";

/** The longest each step of releasing the subscription may hold up a sign-out. */
export const PUSH_RELEASE_TIMEOUT_MS = 1500;

/** Record that the backend has this endpoint for `userId`. */
export async function recordPushSync(endpoint: string, userId: string | null): Promise<void> {
  await swDbSet(SW_DB_KEYS.lastSyncedEndpoint, endpoint);
  await swDbSet(SW_DB_KEYS.lastSyncedUserId, userId);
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
export async function releasePushSubscription(
  { tellServer = false }: { tellServer?: boolean } = {},
): Promise<void> {
  if (!isPushSupported()) return;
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
    await bounded(subscription.unsubscribe());
  }
  await bounded(forgetPushSync());
}
