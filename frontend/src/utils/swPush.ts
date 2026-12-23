/**
 * Pure decision logic for the push notification / notificationclick handlers
 * in `sw-custom.ts`. Extracted so it's unit-testable under Vitest — this
 * module must stay import-safe from both the service worker (no DOM/window
 * globals, no workbox imports) and a plain Node/jsdom test runner.
 */

import type {
  DmCallCancelPushPayload,
  DmCallRingPushPayload,
  FriendRequestPushPayload,
} from '@semaphore-chat/shared';
import { swDbGet, SW_DB_KEYS } from './swDb';

// Push notification types
export interface PushNotificationData {
  title: string;
  body: string;
  icon?: string;
  badge?: string;
  tag?: string;
  data?: {
    notificationId?: string;
    channelId?: string | null;
    communityId?: string | null;
    directMessageGroupId?: string | null;
    /** Set for a thread reply (or a mention in one): a click opens the thread. */
    parentMessageId?: string | null;
    type?: string;
    markReadToken?: string;
    v?: number;
    friendshipId?: string;
  };
}

/** The DM call push payload version this service worker understands. */
export const SUPPORTED_DM_CALL_PUSH_VERSION = 1;

/** The friend request push payload version this service worker understands. */
export const SUPPORTED_FRIEND_REQUEST_PUSH_VERSION = 1;

/**
 * A ring whose `expiresAt` passed more than this long ago is not shown: the
 * push service already drops it after its 30 s TTL, so this only guards
 * against a delayed delivery, with room for a skewed device clock.
 */
export const RING_CLOCK_SKEW_MS = 30_000;

export type ClassifiedPush =
  | { kind: 'ring'; payload: DmCallRingPushPayload }
  | { kind: 'cancel'; payload: DmCallCancelPushPayload }
  | { kind: 'friendRequest'; payload: FriendRequestPushPayload }
  | { kind: 'notification'; payload: PushNotificationData };

/**
 * What a decoded push is. DM call pushes (`DM_CALL_RING`, `DM_CALL_CANCEL`)
 * of a version this worker knows get their own handling; anything else,
 * including a call push of a newer version, is shown as a plain
 * notification, which is what an older worker does with it.
 */
export function classifyPush(raw: unknown): ClassifiedPush | null {
  if (!raw || typeof raw !== 'object') return null;
  const payload = raw as PushNotificationData;
  if (typeof payload.title !== 'string') return null;
  const data = payload.data;
  const known =
    typeof data?.v === 'number' && data.v <= SUPPORTED_DM_CALL_PUSH_VERSION;
  const groupId = data?.directMessageGroupId;
  if (known && typeof groupId === 'string' && groupId !== '') {
    if (data?.type === 'DM_CALL_RING') {
      return { kind: 'ring', payload: raw as DmCallRingPushPayload };
    }
    if (data?.type === 'DM_CALL_CANCEL') {
      return { kind: 'cancel', payload: raw as DmCallCancelPushPayload };
    }
  }
  if (
    data?.type === 'FRIEND_REQUEST' &&
    typeof data.v === 'number' &&
    data.v <= SUPPORTED_FRIEND_REQUEST_PUSH_VERSION &&
    typeof data.friendshipId === 'string'
  ) {
    return { kind: 'friendRequest', payload: raw as FriendRequestPushPayload };
  }
  return { kind: 'notification', payload };
}

/**
 * Whether to show a friend request push. Not when a window of the app is
 * visible (it alerts over the socket if it is unfocused), and not when the
 * app has already seen the request end.
 */
export function shouldShowFriendRequest(
  payload: FriendRequestPushPayload,
  hasVisibleClient: boolean,
  endedIds: readonly string[] | null,
): boolean {
  return !hasVisibleClient && !endedIds?.includes(payload.data.friendshipId);
}

/** Notification options for a friend request: silent, and no vibration (the two together throw). */
export function buildFriendRequestOptions(payload: FriendRequestPushPayload): NotificationOptions {
  return {
    body: payload.body,
    icon: '/pwa-192x192.png',
    badge: '/pwa-192x192.png',
    tag: payload.tag,
    data: payload.data,
    silent: true,
  };
}

/** The worker's handling of a friend request push. */
export async function handleFriendRequestPush(
  payload: FriendRequestPushPayload,
  worker: {
    hasVisibleClient: () => Promise<boolean>;
    show: (title: string, options: NotificationOptions) => Promise<unknown>;
    setBadge: () => Promise<unknown>;
  },
): Promise<void> {
  const [visible, ended] = await Promise.all([
    worker.hasVisibleClient(),
    swDbGet<string[]>(SW_DB_KEYS.endedFriendRequests),
  ]);
  if (!shouldShowFriendRequest(payload, visible, ended)) return;
  await Promise.all([
    worker.show(payload.title, buildFriendRequestOptions(payload)),
    worker.setBadge(),
  ]);
}

/**
 * Whether to show a ring as an OS notification. Not when a window of the
 * app is visible (the app rings in-app over the socket), and not when it is
 * long past its ring window.
 */
export function shouldShowRing(
  payload: DmCallRingPushPayload,
  now: number,
  hasVisibleClient: boolean,
): boolean {
  if (hasVisibleClient) return false;
  const expiresAt = payload.data.expiresAt;
  if (typeof expiresAt === 'number' && now > expiresAt + RING_CLOCK_SKEW_MS) {
    return false;
  }
  return true;
}

/** Notification options for an incoming DM call: Join and Decline. */
export function buildCallRingOptions(
  payload: DmCallRingPushPayload,
  supportsActions: boolean,
): NotificationOptions & {
  vibrate: number[];
  renotify: boolean;
  actions?: { action: string; title: string }[];
} {
  const options: NotificationOptions & {
    vibrate: number[];
    renotify: boolean;
    actions?: { action: string; title: string }[];
  } = {
    body: payload.body,
    icon: '/pwa-192x192.png',
    badge: '/pwa-192x192.png',
    tag: payload.tag,
    data: payload.data,
    // Ring-like; a repeat with the same tag alerts again
    vibrate: [500, 250, 500, 250, 500, 250, 500],
    renotify: true,
    requireInteraction: true,
  };
  if (supportsActions) {
    options.actions = [
      { action: 'join', title: 'Join' },
      ...(payload.data.declineToken
        ? [{ action: 'decline', title: 'Decline' }]
        : []),
    ];
  }
  return options;
}

/**
 * The "Missed call" notification an `ended` cancel leaves in place of the
 * ring, or null for `declined`/`answered`, which only close the ring.
 */
export function buildMissedCallNotification(
  payload: DmCallCancelPushPayload,
): { title: string; options: NotificationOptions } | null {
  if (payload.data.reason !== 'ended') return null;
  return {
    title: payload.title,
    options: {
      body: payload.body,
      icon: '/pwa-192x192.png',
      badge: '/pwa-192x192.png',
      tag: payload.tag,
      data: payload.data,
      requireInteraction: false,
    },
  };
}

/**
 * Whether a cancel is about an earlier call than the one a notification of its
 * DM shows: that ring stays. Without both starts (an older server) it is not.
 */
export function isStaleCancel(
  payload: DmCallCancelPushPayload,
  shownData: readonly unknown[],
): boolean {
  const cancelled = payload.data.startedAt;
  if (typeof cancelled !== 'number') return false;
  return shownData.some((data) => {
    const shown = (data as { startedAt?: unknown } | null | undefined)
      ?.startedAt;
    return typeof shown === 'number' && shown > cancelled;
  });
}

/**
 * How long a ring's decline token stays valid: the server signs it for 60 s
 * (`DM_DECLINE_TOKEN_TTL_SECONDS`). A press after that would only be a 401,
 * so the worker closes the notification without posting.
 */
export const DECLINE_TOKEN_TTL_MS = 60_000;

/**
 * The fetch for a ring's Decline button, or null without a token. The token
 * is the auth (the worker holds no session).
 */
export function getDeclineRequest(
  data: unknown,
  now: number = Date.now(),
): { url: string; init: RequestInit } | null {
  const payload = data as
    | { declineToken?: unknown; startedAt?: unknown }
    | null
    | undefined;
  const token = payload?.declineToken;
  if (typeof token !== 'string' || token === '') {
    return null;
  }
  const startedAt = payload?.startedAt;
  if (
    typeof startedAt === 'number' &&
    now > startedAt + DECLINE_TOKEN_TTL_MS
  ) {
    return null;
  }
  return {
    url: '/api/voice-presence/push/decline',
    init: {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ token }),
    },
  };
}

/**
 * Determine the in-app hash to navigate to when a notification body is
 * clicked (app uses HashRouter, so paths must be under /#/).
 */
export function getNavigationHash(data: PushNotificationData['data']): string {
  if (data?.type === 'FRIEND_REQUEST') {
    return '#/friends?tab=pending';
  } else if (data?.communityId && data?.channelId) {
    const thread = data.parentMessageId
      ? `?highlight=${data.parentMessageId}&thread=${data.parentMessageId}`
      : '';
    return `#/community/${data.communityId}/channel/${data.channelId}${thread}`;
  } else if (data?.directMessageGroupId) {
    return `#/direct-messages/${data.directMessageGroupId}`;
  }
  return '#/';
}

/**
 * Feature-detect notification action button support (Chromium yes, iOS
 * Safari no). Takes the `Notification` constructor as a parameter so it's
 * testable without a DOM global — the SW passes the real global. Must not
 * throw when passed `undefined` (e.g. an environment with no `Notification`).
 */
export function supportsNotificationActions(notificationCtor: unknown): boolean {
  // The real `Notification` global is a constructor (typeof 'function');
  // accept plain objects too for test doubles.
  if (
    !notificationCtor ||
    (typeof notificationCtor !== 'function' &&
      typeof notificationCtor !== 'object')
  ) {
    return false;
  }
  const maxActions = (notificationCtor as { maxActions?: unknown }).maxActions;
  return typeof maxActions === 'number' && maxActions > 0;
}

/**
 * Build the options object passed to `registration.showNotification`. Adds
 * the "Mark as read" action only when the platform supports actions and the
 * payload carries a `markReadToken` (i.e. the backend authorized the action).
 */
export function buildNotificationOptions(
  data: PushNotificationData,
  supportsActions: boolean,
): NotificationOptions & {
  vibrate: number[];
  actions?: { action: string; title: string }[];
} {
  // `vibrate` and `actions` are non-standard (but widely supported)
  // notification options missing from the TS lib's NotificationOptions.
  const options: NotificationOptions & {
    vibrate: number[];
    actions?: { action: string; title: string }[];
  } = {
    body: data.body,
    icon: data.icon || '/pwa-192x192.png',
    badge: data.badge || '/pwa-192x192.png',
    tag: data.tag,
    data: data.data,
    vibrate: [200, 100, 200],
    requireInteraction: false,
  };

  if (supportsActions && data.data?.markReadToken) {
    options.actions = [{ action: 'mark-read', title: 'Mark as read' }];
  }

  return options;
}

/**
 * Build the fetch request for the "Mark as read" notification action.
 * Returns `null` when the payload carries no `markReadToken` (nothing to
 * authorize the call with). Same-origin relative URL — the SW only ever
 * serves the web origin, where /api is proxied.
 */
export function getMarkReadRequest(
  data: PushNotificationData['data'],
): { url: string; init: RequestInit } | null {
  const token = data?.markReadToken;
  if (!token) {
    return null;
  }
  return {
    url: '/api/notifications/push/mark-read',
    init: {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ token }),
    },
  };
}
