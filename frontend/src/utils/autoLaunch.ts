/**
 * When the sign-in page must not start the provider sign-in by itself. Kept in sessionStorage
 * (this tab), because the sign-in leaves the page and comes back: a signed-out, failed or
 * abandoned attempt must not start again, or it loops.
 */
const KEY = 'semaphore:signin:no-auto-launch';

/** False when the browser stores nothing: then nothing may start by itself. */
export function blockAutoLaunch(): boolean {
  try {
    sessionStorage.setItem(KEY, '1');
    return true;
  } catch {
    return false;
  }
}

export function autoLaunchBlocked(): boolean {
  try {
    return sessionStorage.getItem(KEY) !== null;
  } catch {
    return true;
  }
}

/** A sign-in succeeded. */
export function allowAutoLaunch(): void {
  try {
    sessionStorage.removeItem(KEY);
  } catch {
    // Nothing was stored.
  }
}
