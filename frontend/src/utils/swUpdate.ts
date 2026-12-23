/**
 * Owns the service worker's registration and its updates.
 *
 * `startServiceWorker` runs from main.tsx, outside the React tree, so a small
 * module-level store bridges the "an update is waiting" signal into React
 * (UpdateToast, the new shell's banner). A browser only looks for a new worker
 * on a navigation, and a hash change is not one, so this also asks: hourly,
 * when the tab becomes visible and after a socket reconnect, at most once in
 * 10 minutes. It holds:
 *   - the `updateSW` callback returned by registerSW (calling it with `true`
 *     posts SKIP_WAITING to the waiting SW and reloads once it activates),
 *   - an `updateAvailable` flag set from registerSW's `onNeedRefresh`,
 *   - a `deferred` flag the voice layer raises while the user is in a call so
 *     we never reload mid-call.
 *
 * UpdateToast subscribes via useSyncExternalStore and shows only when an update
 * is available AND not deferred.
 */

type UpdateSWFn = (reloadPage?: boolean) => Promise<void>;
type Listener = () => void;
type RegisterSW = typeof import('virtual:pwa-register').registerSW;

const CHECK_EVERY_MS = 60 * 60 * 1000;
const CHECK_GAP_MS = 10 * 60 * 1000;

let registration: ServiceWorkerRegistration | null = null;
let lastCheck = 0;
let stopChecking: (() => void) | null = null;

let updateSW: UpdateSWFn | null = null;
let updateAvailable = false;
let deferred = false;
const listeners = new Set<Listener>();

function notify(): void {
  listeners.forEach((listener) => listener());
}

/** What applying the waiting update calls (vite-plugin-pwa's `updateSW`). */
export function setUpdateSW(fn: UpdateSWFn): void {
  updateSW = fn;
}

/** Registers the service worker through vite-plugin-pwa's `registerSW` and keeps looking for a new one. */
export function startServiceWorker(registerSW: RegisterSW): void {
  const update = registerSW({
    immediate: true,
    onNeedRefresh() {
      setUpdateAvailable(true);
    },
    onRegisteredSW(_url, registered) {
      if (registered) watch(registered);
    },
  });
  setUpdateSW(update);
}

/** Asks the server for a newer worker, unless it was asked in the last 10 minutes. */
export function checkForUpdate(): void {
  if (!registration || Date.now() - lastCheck < CHECK_GAP_MS) return;
  lastCheck = Date.now();
  // Offline or mid-deploy: the next trigger asks again
  void registration.update().catch(() => undefined);
}

function watch(registered: ServiceWorkerRegistration): void {
  stopChecking?.();
  registration = registered;
  // Registering just looked
  lastCheck = Date.now();
  const timer = setInterval(checkForUpdate, CHECK_EVERY_MS);
  const onVisible = () => {
    if (document.visibilityState === 'visible') checkForUpdate();
  };
  document.addEventListener('visibilitychange', onVisible);
  stopChecking = () => {
    clearInterval(timer);
    document.removeEventListener('visibilitychange', onVisible);
  };
}

/** Mark that a new service worker is waiting (registerSW onNeedRefresh). */
export function setUpdateAvailable(value: boolean): void {
  if (updateAvailable === value) return;
  updateAvailable = value;
  notify();
}

/**
 * Defer the update prompt (e.g. while in a voice call). When cleared, a
 * previously-suppressed prompt reappears without needing a fresh SW event.
 */
export function setUpdateDeferred(value: boolean): void {
  if (deferred === value) return;
  deferred = value;
  notify();
}

export function isUpdateAvailable(): boolean {
  return updateAvailable;
}

export function isUpdateDeferred(): boolean {
  return deferred;
}

/** True only when an update is waiting and it isn't currently deferred. */
export function shouldShowUpdate(): boolean {
  return updateAvailable && !deferred;
}

/**
 * Apply the waiting update: triggers skipWaiting + reload. Rejects if
 * the worker isn't registered yet (e.g. Electron, or before
 * registration) so callers can reset their pending UI state.
 */
export async function applyUpdate(): Promise<void> {
  if (!updateSW) {
    throw new Error('Service worker update callback not registered');
  }
  await updateSW(true);
}

/** Subscribe to store changes. Returns an unsubscribe fn. */
export function subscribeSwUpdate(listener: Listener): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** Test-only: reset all module state. */
export function _resetSwUpdateForTests(): void {
  stopChecking?.();
  stopChecking = null;
  registration = null;
  updateSW = null;
  updateAvailable = false;
  deferred = false;
  listeners.clear();
}
