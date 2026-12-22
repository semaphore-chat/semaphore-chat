/**
 * usePushResync
 *
 * Startup sync of this browser's push subscription, run once when the
 * signed-in tree mounts (so also after signing in without a reload):
 *
 * - A user who has push turned on here gets the subscription posted, or a new
 *   one created (the last one is dropped when a session ends). Never prompts:
 *   it needs the permission already granted.
 * - It is posted on every start, changed or not: the server drops a
 *   subscription when its session ends, and subscribing is an upsert.
 * - A subscription left by another user is dropped (see claimPushSubscription).
 * - One made for another server key is replaced.
 */

import { useEffect, useRef } from 'react';
import { logger } from '../utils/logger';
import {
  pushNotificationsControllerGetVapidPublicKey,
  pushNotificationsControllerSubscribe,
} from '../api-client/sdk.gen';
import {
  isPushSupported,
  hasNotificationPermission,
  subscribeToPush,
  usesServerKey,
  extractSubscriptionData,
} from '../utils/pushSubscription';
import { swDbSet, swDbDelete, SW_DB_KEYS } from '../utils/swDb';
import {
  claimPushSubscription,
  isPushWanted,
  pushGeneration,
  pushReleased,
  recordPushSyncIfCurrent,
  rememberPushWanted,
  withPushLock,
} from '../utils/pushSession';
import { getAccessTokenUserId } from '../utils/tokenService';

async function syncPush(): Promise<void> {
  const userId = getAccessTokenUserId();
  if (!userId) return;
  // A session that just ended may still be letting its subscription go
  await pushReleased();
  const generation = pushGeneration();
  await withPushLock(() => syncFor(userId, () => generation !== pushGeneration()));
}

async function syncFor(userId: string, stale: () => boolean): Promise<void> {
  // First, permission or not: someone else's subscription must go
  let subscription = await claimPushSubscription(userId);
  if (!hasNotificationPermission()) return;
  if (subscription) {
    // Before the post: it must be remembered even if the server is unreachable
    await rememberPushWanted(userId);
  } else if (!(await isPushWanted(userId))) {
    return;
  }

  const { data: vapid } = await pushNotificationsControllerGetVapidPublicKey({ throwOnError: true });
  if (!vapid.enabled || !vapid.publicKey || stale()) return;

  // The server's key changed: a subscription for the old one can't be sent to
  if (subscription && !usesServerKey(subscription, vapid.publicKey)) {
    await subscription.unsubscribe();
    subscription = null;
  }

  let created: PushSubscription | null = null;
  try {
    if (!subscription) subscription = created = await subscribeToPush(vapid.publicKey);
    if (stale()) return void (await created?.unsubscribe());
    await pushNotificationsControllerSubscribe({
      body: extractSubscriptionData(subscription),
      throwOnError: true,
    });
  } catch (err) {
    // Like the settings switch: don't keep one the server never got
    await created?.unsubscribe();
    throw err;
  }
  if (stale()) return void (await created?.unsubscribe());

  await swDbSet(SW_DB_KEYS.applicationServerKey, vapid.publicKey);
  if (!(await recordPushSyncIfCurrent(subscription.endpoint, userId))) {
    return void (await created?.unsubscribe());
  }
  await swDbDelete(SW_DB_KEYS.pendingEndpoint);
}

export function usePushResync(): void {
  const ran = useRef(false);

  useEffect(() => {
    if (ran.current) return;
    ran.current = true;

    if (!isPushSupported()) return;

    // Best effort: the settings switch still works by hand
    void syncPush().catch((err) => logger.warn('[usePushResync] Push sync failed:', err));
  }, []);
}
