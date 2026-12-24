/// <reference lib="webworker" />
import {
  precacheAndRoute,
  cleanupOutdatedCaches,
  createHandlerBoundToURL,
} from 'workbox-precaching';
import { clientsClaim } from 'workbox-core';
import { registerRoute, NavigationRoute } from 'workbox-routing';
import { CacheFirst } from 'workbox-strategies';
import { ExpirationPlugin } from 'workbox-expiration';
import { swDbGet, swDbSet, SW_DB_KEYS } from './utils/swDb';
import { askPageToOpen } from './utils/notificationOpen';
import {
  buildCallRingOptions,
  buildMissedCallNotification,
  isStaleCancel,
  buildNotificationOptions,
  classifyPush,
  getDeclineRequest,
  getMarkReadRequest,
  handleFriendRequestPush,
  shouldShowRing,
  getNavigationHash,
  supportsNotificationActions,
  type PushNotificationData,
} from './utils/swPush';

declare let self: ServiceWorkerGlobalScope;

// Use the precache manifest that Workbox will inject
precacheAndRoute(self.__WB_MANIFEST);

// Clean up old caches
cleanupOutdatedCaches();

// Offline app-shell fallback: serve the precached SPA entry (index.html) for
// all navigation requests so the app boots offline. HashRouter then resolves
// the in-app route client-side. The negative lookahead keeps API and asset
// requests off the navigation handler.
const navigationHandler = createHandlerBoundToURL('index.html');
registerRoute(
  new NavigationRoute(navigationHandler, {
    denylist: [/^\/api(\/|$)/, /^\/socket\.io(\/|$)/],
  }),
);

// Claim uncontrolled clients on activate, but DON'T skipWaiting() at the top
// level — that would silently swap the SW mid-session (e.g. during a call).
// Instead we wait for an explicit SKIP_WAITING message from the app (the
// "Update available → Reload" toast) so updates only apply on user consent.
clientsClaim();

// Apply a pending update only when the app asks (the update banner → updateSW(true)).
self.addEventListener('message', (event: ExtendableMessageEvent) => {
  if ((event.data as { type?: string } | null)?.type === 'SKIP_WAITING') {
    event.waitUntil(self.skipWaiting());
  }
});

// Cache images
registerRoute(
  /\.(?:png|jpg|jpeg|svg|gif|webp)$/i,
  new CacheFirst({
    cacheName: 'image-cache',
    plugins: [
      new ExpirationPlugin({
        maxEntries: 100,
        maxAgeSeconds: 60 * 60 * 24 * 30, // 30 days
      }),
    ],
  })
);

// Cache fonts
registerRoute(
  /\.(?:woff|woff2|ttf|eot)$/i,
  new CacheFirst({
    cacheName: 'font-cache',
    plugins: [
      new ExpirationPlugin({
        maxEntries: 20,
        maxAgeSeconds: 60 * 60 * 24 * 365, // 1 year
      }),
    ],
  })
);

/**
 * Convert a base64url VAPID public key into the Uint8Array that
 * PushManager.subscribe expects. Mirrors utils/pushSubscription.ts (the SW
 * can't import that module — it references `window`).
 */
function urlBase64ToUint8Array(base64String: string): Uint8Array<ArrayBuffer> {
  const padding = '='.repeat((4 - (base64String.length % 4)) % 4);
  const base64 = (base64String + padding).replace(/-/g, '+').replace(/_/g, '/');
  const rawData = self.atob(base64);
  const outputArray = new Uint8Array(rawData.length);
  for (let i = 0; i < rawData.length; ++i) {
    outputArray[i] = rawData.charCodeAt(i);
  }
  return outputArray;
}

/**
 * Set or clear the app-icon badge flag (Badging API, Chromium-only).
 * Always resolves — feature-detected and error-swallowed so badge support
 * can never break notification delivery or click handling.
 */
function setBadgeFlag(on: boolean): Promise<void> {
  const nav = self.navigator as Navigator & {
    setAppBadge?: () => Promise<void>;
    clearAppBadge?: () => Promise<void>;
  };
  const fn = on ? nav.setAppBadge : nav.clearAppBadge;
  if (typeof fn !== 'function') {
    return Promise.resolve();
  }
  return fn.call(nav).catch(() => {});
}

/** Whether a window of the app is visible (it then rings in-app). */
function hasVisibleClient(): Promise<boolean> {
  return self.clients
    .matchAll({ type: 'window', includeUncontrolled: true })
    .then((clients) =>
      clients.some((c) => (c as WindowClient).visibilityState === 'visible'),
    )
    .catch(() => false);
}

// Handle push notifications
self.addEventListener('push', (event: PushEvent) => {
  if (!event.data) {
    console.log('[SW] Push event with no data');
    return;
  }

  let classified: ReturnType<typeof classifyPush>;
  try {
    classified = classifyPush(event.data.json());
  } catch {
    console.error('[SW] Failed to parse push data');
    return;
  }
  if (!classified) {
    console.error('[SW] Push data is not a notification');
    return;
  }

  // In SW scope the global `Notification` constructor exists but isn't in
  // the `webworker` lib types under that name in all contexts — cast as needed.
  const supportsActions = supportsNotificationActions(Notification as unknown);

  if (classified.kind === 'ring') {
    const ring = classified.payload;
    event.waitUntil(
      hasVisibleClient().then((visible) => {
        if (!shouldShowRing(ring, Date.now(), visible)) return;
        return self.registration.showNotification(
          ring.title,
          buildCallRingOptions(ring, supportsActions),
        );
      }),
    );
    return;
  }

  if (classified.kind === 'cancel') {
    const cancel = classified.payload;
    // Stop the ring. An `ended` call leaves "Missed call from X" in its
    // place; `declined`/`answered` close it and show nothing.
    event.waitUntil(
      self.registration
        .getNotifications({ tag: cancel.tag })
        .then((open) => {
          // A late cancel of an earlier call changes nothing
          if (isStaleCancel(cancel, open.map((n) => n.data))) return;
          open.forEach((notification) => notification.close());
          const missed = buildMissedCallNotification(cancel);
          if (!missed) return;
          return self.registration.showNotification(
            missed.title,
            missed.options,
          );
        }),
    );
    return;
  }

  if (classified.kind === 'friendRequest') {
    event.waitUntil(
      handleFriendRequestPush(classified.payload, {
        hasVisibleClient,
        show: (title, options) =>
          self.registration.showNotification(title, options),
        setBadge: () => setBadgeFlag(true),
      }),
    );
    return;
  }

  const data = classified.payload;
  const options = buildNotificationOptions(data, supportsActions);

  event.waitUntil(
    Promise.all([
      self.registration.showNotification(data.title, options),
      // Flag the app icon (Badging API, Chromium-only). Count-less form: the
      // SW doesn't know the total unread count; the app sets the exact count
      // via useAppBadge whenever it's running.
      setBadgeFlag(true),
    ]),
  );
});

// Handle notification click
self.addEventListener('notificationclick', (event: NotificationEvent) => {
  event.notification.close();

  const data = event.notification.data as PushNotificationData['data'];

  if (event.action === 'decline') {
    // Best-effort decline of a ringing DM call, without opening a window.
    // The token in the ring payload is the auth.
    const request = getDeclineRequest(data);
    if (request) {
      event.waitUntil(fetch(request.url, request.init).catch(() => {}));
    }
    return;
  }

  if (event.action === 'mark-read') {
    // Best-effort: mark the notification read server-side without opening or
    // focusing any window. Deliberately does NOT clear the SW-set badge flag
    // — other unread notifications may still exist, and the app corrects the
    // badge to the exact count on next launch (see useAppBadge).
    const request = getMarkReadRequest(data);
    if (request) {
      event.waitUntil(fetch(request.url, request.init).catch(() => {}));
    }
    return;
  }

  // Determine the path to navigate to (app uses HashRouter, so paths must be under /#/)
  const hash = getNavigationHash(data);
  const targetUrl = new URL(`/${hash}`, self.location.origin).href;

  // Focus an existing same-origin window or open a new one. The app-icon badge is left
  // alone: other messages or friend requests may still count, and the app (useAppBadge)
  // knows the exact number.
  event.waitUntil(
    self.clients.matchAll({ type: 'window', includeUncontrolled: true }).then(async (clients) => {
      const existing = clients.find(
        (c) => new URL(c.url).origin === self.location.origin,
      );
      if (existing) {
        try {
          await existing.focus();
          if (!(await askPageToOpen(existing, hash))) {
            // Only the hash differs from a page of the app's, so this reloads nothing (nor drops a call)
            await (existing as WindowClient).navigate(targetUrl);
          }
          return;
        } catch {
          // navigate() fails on some mobile browsers — fall through to openWindow
        }
      }
      return self.clients.openWindow(targetUrl);
    }),
  );
});

/**
 * Best-effort re-subscription when the browser rotates/expires the push
 * subscription. The SW has no reliable access to the user's JWT (we
 * deliberately never store auth tokens in the SW for a self-hosted app), so
 * the new subscription reaches the backend on the next app startup, which
 * always posts it (see usePushResync).
 *
 * Here we do two things, both best-effort and error-swallowed:
 *   1. Re-subscribe with the VAPID key stashed in IndexedDB at subscribe time,
 *      so a valid subscription exists as early as possible.
 *   2. Record the new endpoint as "pending" in IndexedDB and clear the
 *      "last synced" endpoint, which no longer holds.
 */
self.addEventListener('pushsubscriptionchange', (rawEvent: Event) => {
  // `pushsubscriptionchange` isn't in the TS SW event map; it's an
  // ExtendableEvent at runtime (has waitUntil).
  const event = rawEvent as ExtendableEvent;
  event.waitUntil(
    (async () => {
      try {
        const vapidKey = await swDbGet<string>(
          SW_DB_KEYS.applicationServerKey,
        );
        if (!vapidKey) {
          return;
        }

        const newSub = await self.registration.pushManager.subscribe({
          userVisibleOnly: true,
          applicationServerKey: urlBase64ToUint8Array(vapidKey),
        });

        // The backend doesn't have this endpoint until the app next starts.
        await swDbSet(SW_DB_KEYS.pendingEndpoint, newSub.endpoint);
        await swDbSet(SW_DB_KEYS.lastSyncedEndpoint, null);
      } catch (err) {
        console.error('[SW] pushsubscriptionchange re-subscribe failed', err);
      }
    })(),
  );
});
