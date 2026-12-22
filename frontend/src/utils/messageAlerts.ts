/**
 * The alert for one message notification: sound plus OS notification, once, whichever of the socket event and the
 * push gets here first. Both are tagged with the notification id.
 */
import { clearNotificationsByTag, isNotificationPermissionGranted, showNotification } from './notifications';
import { closeWorkerAlerts, isShownByWorker, showThroughWorker } from './osAlerts';
import { isElectron } from './platform';

export interface MessageAlertData extends Record<string, unknown> {
  notificationId: string;
  type?: string;
  channelId?: string | null;
  communityId?: string | null;
  directMessageGroupId?: string | null;
}

/** Arrived and not yet dealt with: reading one meanwhile drops it. */
const pending = new Map<string, MessageAlertData>();
/** Raised by this tab. `notification` is null when it is closed by tag: Electron, or raised through the worker. */
const raised = new Map<string, { data: MessageAlertData; notification: Notification | null }>();

export const expectMessageAlert = (data: MessageAlertData): void => {
  pending.set(data.notificationId, data);
};
export const isMessageAlertPending = (notificationId: string): boolean => pending.has(notificationId);
export const dropMessageAlert = (notificationId: string): void => {
  pending.delete(notificationId);
};

/** Runs `work` while no other tab is raising the same alert, so that tab's is found and not sounded again. */
async function onceAcrossTabs(tag: string, work: () => Promise<void>): Promise<void> {
  if (typeof navigator.locks?.request !== 'function') return work();
  await navigator.locks.request(`semaphore:alert:${tag}`, work);
}

export async function raiseMessageAlert(alert: {
  title: string;
  body: string;
  icon?: string;
  data: MessageAlertData;
  /** Show an OS notification (the caller's option and the browser's permission). */
  desktop: boolean;
  playSound?: () => void;
  /** For an alert the worker does not handle the click of. */
  onClick: () => void;
}): Promise<void> {
  const { title, body, icon, data, playSound, onClick } = alert;
  const tag = data.notificationId;
  if (!alert.desktop || !isNotificationPermissionGranted()) {
    dropMessageAlert(tag);
    playSound?.();
    return;
  }
  // The app plays its own sound, so the OS notification makes none. Before the first click or key press a browser
  // may refuse the app's: keep the OS one then.
  const silent = !!playSound && navigator.userActivation?.hasBeenActive !== false;
  const options = { body, icon, tag, data, silent };

  await onceAcrossTabs(tag, async () => {
    if (!pending.has(tag)) return;
    // A push (or another tab) got here first, and made its noise: leave it, with its actions
    if (!isElectron() && (await isShownByWorker(tag))) return;
    playSound?.();
    const entry = { data, notification: null as Notification | null };
    raised.set(tag, entry);
    if (isElectron() || !(await showThroughWorker(title, options))) {
      entry.notification = await showNotification({ title, ...options, onClick });
    }
    // Read while it was being shown
    if (!pending.has(tag)) closeMessageAlerts((d) => d.notificationId === tag);
  });
  dropMessageAlert(tag);
}

/** Takes down the message alerts `matches` picks, whoever raised them: they have been read. */
export function closeMessageAlerts(matches: (data: MessageAlertData) => boolean): void {
  for (const [id, data] of pending) {
    if (matches(data)) pending.delete(id);
  }
  for (const [id, { data, notification }] of raised) {
    if (!matches(data)) continue;
    notification?.close();
    clearNotificationsByTag(id);
    raised.delete(id);
  }
  void closeWorkerAlerts((n) => {
    const data = n.data as MessageAlertData | null | undefined;
    return !!data?.notificationId && matches(data);
  });
}
