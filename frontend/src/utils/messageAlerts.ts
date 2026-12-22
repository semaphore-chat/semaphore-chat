/**
 * The alert for one message notification: sound plus OS notification, once, whichever of the socket event and the
 * push gets here first. Both are tagged with the notification id.
 */
import { clearNotificationsByTag, isNotificationPermissionGranted, showNotification } from './notifications';
import { closeWorkerAlerts, hasPushSubscription, isShownByWorker, showThroughWorker } from './osAlerts';
import { isAndroid, isElectron } from './platform';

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

/** The longest another tab's alert is waited for. */
const LOCK_WAIT_MS = 5000;
/** The longest the app's sound is waited for before the OS one is used. */
const SOUND_WAIT_MS = 1000;

/** Runs `work` while no other tab is raising the same alert, so that tab's is found and not sounded again. */
async function onceAcrossTabs(tag: string, work: () => Promise<void>): Promise<void> {
  if (typeof navigator.locks?.request !== 'function') return work();
  let started = false;
  try {
    const signal = AbortSignal.timeout?.(LOCK_WAIT_MS);
    await navigator.locks.request(`semaphore:alert:${tag}`, { signal }, () => {
      started = true;
      return work();
    });
  } catch (error) {
    // Refused or waited out: better an alert twice than none. Never the work twice.
    if (started) throw error;
    await work();
  }
}

/** Plays the app's sound, and says whether it did. One that is slow to start is stopped: the OS sounds instead. */
async function playedSound(sound?: () => Promise<boolean>, stop?: () => void): Promise<boolean> {
  if (!sound) return false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const late = new Promise<boolean>((resolve) => {
    timer = setTimeout(() => {
      stop?.();
      resolve(false);
    }, SOUND_WAIT_MS);
  });
  try {
    return await Promise.race([sound(), late]);
  } finally {
    clearTimeout(timer);
  }
}

export async function raiseMessageAlert(alert: {
  title: string;
  body: string;
  icon?: string;
  data: MessageAlertData;
  /** Show an OS notification (the caller's option and the browser's permission). */
  desktop: boolean;
  playSound?: () => Promise<boolean>;
  stopSound?: () => void;
  /** Sounds are off, or Do Not Disturb is unknown: the OS notification only, without sound. */
  quiet?: boolean;
  /** For an alert the worker does not handle the click of. */
  onClick: () => void;
}): Promise<void> {
  const { title, body, icon, data, stopSound, quiet = false, onClick } = alert;
  const playSound = quiet ? undefined : alert.playSound;
  const tag = data.notificationId;
  if (!alert.desktop || !isNotificationPermissionGranted()) {
    dropMessageAlert(tag);
    void playSound?.();
    return;
  }

  await onceAcrossTabs(tag, async () => {
    if (!pending.has(tag)) return;
    // A push (or another tab) got here first, and made its noise: leave it, with its actions
    if (!isElectron() && (await isShownByWorker(tag))) return;
    const android = !isElectron() && isAndroid();
    // There the push is the OS alert: one raised here first would be silent or be replaced without a new alert.
    // The server holds the push back while the user is active, so the app still sounds.
    if (android && (await hasPushSubscription())) {
      void playSound?.();
      return;
    }
    // The app plays its own sound, so the OS notification makes none, unless the app's did not play. On Android
    // without push the OS one is left to sound, as only that vibrates.
    const silent = quiet || (!android && (await playedSound(playSound, stopSound)));
    const options = { body, icon, tag, data, silent };
    const entry = { data, notification: null as Notification | null };
    raised.set(tag, entry);
    if (isElectron() || !(await showThroughWorker(title, options))) {
      entry.notification = await showNotification({ title, ...options, onClick });
      // Android has no page notification: without the worker's, only the app can alert
      if (android && !entry.notification) void playSound?.();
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
