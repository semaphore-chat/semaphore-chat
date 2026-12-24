/**
 * Owns the service worker's registration and its updates.
 *
 * `startServiceWorker` runs from main.tsx, outside the React tree, so a small
 * module-level store bridges the "an update is waiting" signal into React
 * (UpdateToast, the new shell's banner). A browser only looks for a new worker
 * on a navigation, and a hash change is not one, so this also asks: hourly,
 * when the tab becomes visible and after a socket reconnect, at most once in
 * 10 minutes.
 *
 * One worker serves every tab, so applying an update reloads them all. A tab is
 * never reloaded while it is busy, meaning in a call or with files still
 * uploading (utils/attachmentSend), which a reload would lose: the applying tab
 * first asks the others over a BroadcastChannel and holds the update if one is
 * busy, and a tab whose worker changes anyway (no BroadcastChannel, a call or an
 * upload started meanwhile) waits for the user. It holds:
 *   - the `updateSW` callback returned by registerSW (calling it with `true`
 *     posts SKIP_WAITING to the waiting SW and reloads once it activates),
 *   - an `updateAvailable` flag set from registerSW's `onNeedRefresh`,
 *   - a `deferred` flag the voice layer raises while the user is in a call, and
 *     an `uploading` flag raised while files are on their way up.
 *
 * UpdateToast subscribes via useSyncExternalStore and shows only when an update
 * is available AND the tab is not busy.
 */

type UpdateSWFn = (reloadPage?: boolean) => Promise<void>;
type Listener = () => void;

/** What both shells say when Reload is held back. */
export const UPDATE_HELD_TEXT = 'Another tab is in a call or uploading files. Reload after it finishes.';
type RegisterSW = typeof import('virtual:pwa-register').registerSW;

const CHECK_EVERY_MS = 60 * 60 * 1000;
const CHECK_GAP_MS = 10 * 60 * 1000;

let registration: ServiceWorkerRegistration | null = null;
let lastCheck = 0;
let stopChecking: (() => void) | null = null;

/** How long another tab has to say it is busy (in a call, or uploading). */
const ANSWER_MS = 500;
const ASK = 'any-call?';
const IN_CALL = 'in-a-call';

let channel: BroadcastChannel | null = null;
let reloadPage = (): void => window.location.reload();
/** The new worker already serves this page, which was busy: a plain reload applies it. */
let reloadPending = false;
let held = false;
/** A new worker reloads this page once. */
let reloaded = false;

let updateSW: UpdateSWFn | null = null;
let updateAvailable = false;
let deferred = false;
let uploading = false;
const listeners = new Set<Listener>();

function notify(): void {
  listeners.forEach((listener) => listener());
}

/** A reload now would end a call or lose files on their way up. */
const busy = (): boolean => deferred || uploading;

/** The new worker serves this page: reload it, or leave that to the user while busy. */
function takeOver(): void {
  if (busy()) reloadPending = true;
  else if (!reloaded) {
    reloaded = true;
    reloadPage();
  }
}

/** What applying the waiting update calls (vite-plugin-pwa's `updateSW`). */
export function setUpdateSW(fn: UpdateSWFn): void {
  updateSW = fn;
}

/** Registers the service worker through vite-plugin-pwa's `registerSW` and keeps looking for a new one. */
export function startServiceWorker(registerSW: RegisterSW, reload?: () => void): void {
  if (reload) reloadPage = reload;
  if (typeof BroadcastChannel === 'function') {
    channel = new BroadcastChannel('semaphore-update');
    channel.onmessage = (event: MessageEvent) => {
      if (event.data === ASK && busy()) channel?.postMessage(IN_CALL);
    };
  }
  const update = registerSW({
    immediate: true,
    onNeedRefresh() {
      setUpdateAvailable(true);
    },
    onNeedReload: takeOver,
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

/** Files are on their way up, which a reload would lose: hold the prompt, as for a call. */
export function setUpdateUploading(value: boolean): void {
  if (uploading === value) return;
  uploading = value;
  notify();
}

export function isUpdateAvailable(): boolean {
  return updateAvailable;
}

export function isUpdateDeferred(): boolean {
  return deferred;
}

/** True only when an update is waiting and this tab is not busy. */
export function shouldShowUpdate(): boolean {
  return updateAvailable && !busy();
}

/** Whether the last try to apply was held back because another tab is busy. */
export function isUpdateHeld(): boolean {
  return held;
}

/** Set by `applyUpdate`; exported for the stories. */
export function setUpdateHeld(value: boolean): void {
  if (held === value) return;
  held = value;
  notify();
}

/** Asks the other tabs whether one of them is busy. */
function callInAnotherTab(): Promise<boolean> {
  const asking = channel;
  if (!asking) return Promise.resolve(false);
  return new Promise((resolve) => {
    // A channel of its own, so the answer reaches this question only
    const answers = new BroadcastChannel(asking.name);
    const done = (inCall: boolean) => {
      clearTimeout(timer);
      answers.close();
      resolve(inCall);
    };
    const timer = setTimeout(done, ANSWER_MS, false);
    answers.onmessage = (event: MessageEvent) => {
      if (event.data === IN_CALL) done(true);
    };
    answers.postMessage(ASK);
  });
}

/**
 * Apply the waiting update: triggers skipWaiting + reload, unless another tab is
 * busy ('held'). Rejects if the worker isn't registered yet (e.g. Electron,
 * or before registration) so callers can reset their pending UI state.
 */
export async function applyUpdate(): Promise<'applied' | 'held'> {
  if (channel && (await callInAnotherTab())) {
    setUpdateHeld(true);
    return 'held';
  }
  setUpdateHeld(false);
  if (reloadPending) {
    reloadPage();
    return 'applied';
  }
  if (!updateSW) {
    throw new Error('Service worker update callback not registered');
  }
  // The plugin reloads only a tab that had a worker when it loaded, so watch for the new one here too. Added on an
  // accepted update only: the first worker taking control reloads nothing. The same listener is not added twice.
  navigator.serviceWorker?.addEventListener('controllerchange', takeOver, { once: true });
  await updateSW(true);
  return 'applied';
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
  uploading = false;
  reloadPending = false;
  held = false;
  reloaded = false;
  navigator.serviceWorker?.removeEventListener('controllerchange', takeOver);
  channel?.close();
  channel = null;
  reloadPage = () => window.location.reload();
  listeners.clear();
}
