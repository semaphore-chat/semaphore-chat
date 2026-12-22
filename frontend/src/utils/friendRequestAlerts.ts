/**
 * The friend request alerts this tab has on screen (#1251), and the question to the app's other tabs whether one of
 * them has focus. Outside React, so a reload for another account can take the alerts down too.
 */
import { friendRequestPushTag } from '@semaphore-chat/shared';
import type { FriendRequestPushPayload } from '@semaphore-chat/shared';
import { clearNotificationsByTag, showNotification } from './notifications';
import { isElectron } from './platform';
import { buildFriendRequestOptions, SUPPORTED_FRIEND_REQUEST_PUSH_VERSION } from './swPush';

export const FRIEND_REQUEST_TAG_PREFIX = friendRequestPushTag('');
const BODY = 'Sent you a friend request';

/** By friendship id. `notification` is null when it is closed by tag: Electron, or raised through the worker. */
const raised = new Map<string, { at: number; notification: Notification | null }>();

/** The alerts raised here, with when each was. */
export const raisedFriendRequestAlerts = (): [string, number][] => [...raised].map(([id, alert]) => [id, alert.at]);

/** Closes the friend request notifications on the service worker's registration that `matches` picks. */
export async function closeRegistrationAlerts(matches: (notification: Notification) => boolean): Promise<void> {
  try {
    const registration = await navigator.serviceWorker?.getRegistration();
    const open = (await registration?.getNotifications?.()) ?? [];
    open.filter((n) => n.tag.startsWith(FRIEND_REQUEST_TAG_PREFIX) && matches(n)).forEach((n) => n.close());
  } catch {
    // Best effort: an alert that stays is taken down by a click.
  }
}

/**
 * On the web the alert goes through the service worker's registration when there is one: the same kind of
 * notification as the push, so the shared tag makes one of the two (and of several tabs'). Its click is the
 * worker's. False when there is no registration to use.
 */
async function showThroughWorker(payload: FriendRequestPushPayload): Promise<boolean> {
  try {
    const registration = await navigator.serviceWorker?.getRegistration();
    if (!registration?.showNotification) return false;
    await registration.showNotification(payload.title, buildFriendRequestOptions(payload));
    return true;
  } catch {
    return false;
  }
}

export async function raiseFriendRequestAlert(request: {
  friendshipId: string;
  senderId: string;
  name: string;
  /** For an alert the worker does not handle the click of. */
  onClick: () => void;
}): Promise<void> {
  const { friendshipId, senderId, name } = request;
  const tag = friendRequestPushTag(friendshipId);
  // `sentAt` on this device's clock, to compare with when the pending list was fetched
  const alert = { at: Date.now(), notification: null as Notification | null };
  raised.set(friendshipId, alert);

  const shown =
    !isElectron() &&
    (await showThroughWorker({
      title: name,
      body: BODY,
      tag,
      data: {
        type: 'FRIEND_REQUEST',
        v: SUPPORTED_FRIEND_REQUEST_PUSH_VERSION,
        friendshipId,
        senderId,
        senderName: name,
        sentAt: alert.at,
      },
    }));
  if (!shown) {
    alert.notification = await showNotification({
      title: name,
      body: BODY,
      tag,
      silent: true,
      onClick: request.onClick,
    });
  }
  // Ended or closed while it was being shown
  if (!raised.has(friendshipId)) {
    alert.notification?.close();
    clearNotificationsByTag(tag);
    await closeRegistrationAlerts((n) => n.tag === tag);
  }
}

/** Takes down the alert for one request, whoever raised it. */
export function closeFriendRequestAlert(friendshipId: string): void {
  const tag = friendRequestPushTag(friendshipId);
  raised.get(friendshipId)?.notification?.close();
  raised.delete(friendshipId);
  clearNotificationsByTag(tag);
  void closeRegistrationAlerts((n) => n.tag === tag);
}

/** Takes down everything raised here as its account leaves. The requests have not ended: nothing is remembered. */
export async function closeRaisedFriendRequestAlerts(): Promise<void> {
  if (raised.size === 0) return;
  const tags = new Set<string>();
  for (const [friendshipId, alert] of raised) {
    const tag = friendRequestPushTag(friendshipId);
    alert.notification?.close();
    clearNotificationsByTag(tag);
    tags.add(tag);
  }
  raised.clear();
  await closeRegistrationAlerts((n) => tags.has(n.tag));
}

const FOCUS_CHANNEL = 'semaphore:window-focus';
/** The longest the question to the other tabs holds an alert back. */
export const OTHER_WINDOW_WAIT_MS = 250;

/** Answers the other tabs' question while this one has focus. Returns how to stop. */
export function answerWindowFocusQueries(): () => void {
  if (typeof BroadcastChannel === 'undefined') return () => {};
  const channel = new BroadcastChannel(FOCUS_CHANNEL);
  channel.onmessage = (event: MessageEvent<{ type?: string }>) => {
    if (event.data?.type === 'ask' && document.hasFocus()) channel.postMessage({ type: 'focused' });
  };
  return () => channel.close();
}

/** Whether another tab of the app has focus. No answer in time means no. */
export function isAnotherWindowFocused(): Promise<boolean> {
  if (typeof BroadcastChannel === 'undefined') return Promise.resolve(false);
  return new Promise((resolve) => {
    const channel = new BroadcastChannel(FOCUS_CHANNEL);
    const done = (focused: boolean) => {
      clearTimeout(timer);
      channel.close();
      resolve(focused);
    };
    const timer = setTimeout(() => done(false), OTHER_WINDOW_WAIT_MS);
    channel.onmessage = (event: MessageEvent<{ type?: string }>) => {
      if (event.data?.type === 'focused') done(true);
    };
    channel.postMessage({ type: 'ask' });
  });
}
