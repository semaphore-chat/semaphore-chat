/**
 * OS notifications raised through the service worker's registration: the same kind of notification as a web push,
 * so a shared tag makes one of the two (and of several tabs'). `new Notification()` is another kind to Chromium,
 * which never merges it with a push. Their clicks are the worker's (sw-custom.ts).
 */

/** Null where there is no service worker to use (plain http, private window, dev). */
async function registration(): Promise<ServiceWorkerRegistration | null> {
  try {
    return (await navigator.serviceWorker?.getRegistration()) ?? null;
  } catch {
    return null;
  }
}

/** False when there is no registration to use: raise the alert from the page then. */
export async function showThroughWorker(title: string, options: NotificationOptions): Promise<boolean> {
  try {
    const worker = await registration();
    if (!worker?.showNotification) return false;
    await worker.showNotification(title, options);
    return true;
  } catch {
    return false;
  }
}

/** Whether a notification with `tag` is on screen on the registration (a push's, or another tab's). */
export async function isShownByWorker(tag: string): Promise<boolean> {
  try {
    const open = await (await registration())?.getNotifications?.({ tag });
    return !!open?.some((n) => n.tag === tag);
  } catch {
    return false;
  }
}

/** Whether this browser is subscribed to web push. */
export async function hasPushSubscription(): Promise<boolean> {
  try {
    return !!(await (await registration())?.pushManager?.getSubscription());
  } catch {
    return false;
  }
}

/** Closes the notifications on the registration that `matches` picks. */
export async function closeWorkerAlerts(matches: (notification: Notification) => boolean): Promise<void> {
  try {
    const open = (await (await registration())?.getNotifications?.()) ?? [];
    open.filter(matches).forEach((n) => n.close());
  } catch {
    // Best effort: an alert that stays is taken down by a click.
  }
}
