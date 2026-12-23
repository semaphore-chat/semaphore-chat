import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import {
  _resetSwUpdateForTests,
  applyUpdate,
  checkForUpdate,
  setUpdateDeferred,
  shouldShowUpdate,
  startServiceWorker,
} from '../../utils/swUpdate';

const MINUTE = 60_000;

/** vite-plugin-pwa's registerSW, as far as the module uses it. */
function fakeRegister(reload?: () => void) {
  const update = vi.fn(() => Promise.resolve());
  const updateSW = vi.fn(() => Promise.resolve());
  let options: Record<string, (...args: unknown[]) => void> = {};
  const registerSW = vi.fn((given: unknown) => {
    options = given as typeof options;
    return updateSW;
  });
  startServiceWorker(registerSW as never, reload);
  options.onRegisteredSW?.('/sw.js', { update });
  return { update, updateSW, options: () => options };
}

function visibility(value: DocumentVisibilityState) {
  Object.defineProperty(document, 'visibilityState', { value, configurable: true });
  document.dispatchEvent(new Event('visibilitychange'));
}

beforeEach(() => vi.useFakeTimers());

afterEach(() => {
  _resetSwUpdateForTests();
  visibility('visible');
  vi.useRealTimers();
});

describe('looking for a new web version', () => {
  it('shows the prompt when a worker is waiting', () => {
    const { options } = fakeRegister();
    expect(shouldShowUpdate()).toBe(false);
    options().onNeedRefresh();
    expect(shouldShowUpdate()).toBe(true);
  });

  it('asks hourly', () => {
    const { update } = fakeRegister();
    vi.advanceTimersByTime(59 * MINUTE);
    expect(update).not.toHaveBeenCalled();
    vi.advanceTimersByTime(MINUTE);
    expect(update).toHaveBeenCalledTimes(1);
    vi.advanceTimersByTime(60 * MINUTE);
    expect(update).toHaveBeenCalledTimes(2);
  });

  it('asks when the tab becomes visible, at most once in 10 minutes', () => {
    const { update } = fakeRegister();
    vi.advanceTimersByTime(11 * MINUTE);
    visibility('hidden');
    expect(update).not.toHaveBeenCalled();
    visibility('visible');
    expect(update).toHaveBeenCalledTimes(1);
    vi.advanceTimersByTime(9 * MINUTE);
    visibility('visible');
    checkForUpdate();
    expect(update).toHaveBeenCalledTimes(1);
    vi.advanceTimersByTime(MINUTE);
    checkForUpdate();
    expect(update).toHaveBeenCalledTimes(2);
  });

  it('survives a check that fails (offline)', async () => {
    const { update } = fakeRegister();
    update.mockRejectedValueOnce(new Error('offline'));
    vi.advanceTimersByTime(60 * MINUTE);
    await vi.advanceTimersByTimeAsync(60 * MINUTE);
    expect(update).toHaveBeenCalledTimes(2);
  });

  it('does nothing without a registration', () => {
    expect(() => checkForUpdate()).not.toThrow();
  });
});

// A tab that had no worker when it loaded: the plugin's onNeedReload never runs there (workbox's isUpdate is false).
describe('a new worker taking control of a tab that loaded without one', () => {
  const serviceWorker = new EventTarget();
  const takeControl = () => serviceWorker.dispatchEvent(new Event('controllerchange'));

  beforeEach(() => {
    // One tab only: no question to other tabs to wait for
    vi.stubGlobal('BroadcastChannel', undefined);
    Object.defineProperty(navigator, 'serviceWorker', { value: serviceWorker, configurable: true });
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    _resetSwUpdateForTests();
    delete (navigator as { serviceWorker?: unknown }).serviceWorker;
  });

  function tab() {
    const reload = vi.fn();
    return { reload, ...fakeRegister(reload) };
  }

  it('reloads once after the update was accepted', async () => {
    const { reload, options } = tab();
    await applyUpdate();
    await applyUpdate();
    takeControl();
    expect(reload).toHaveBeenCalledTimes(1);
    takeControl();
    // Where the plugin calls it too
    options().onNeedReload();
    expect(reload).toHaveBeenCalledTimes(1);
  });

  it('does not reload without an accepted update', () => {
    const { reload } = tab();
    takeControl();
    expect(reload).not.toHaveBeenCalled();
  });

  it('waits for the user when a call started meanwhile', async () => {
    const { reload, updateSW } = tab();
    await applyUpdate();
    setUpdateDeferred(true);
    takeControl();
    expect(reload).not.toHaveBeenCalled();
    setUpdateDeferred(false);
    await applyUpdate();
    expect(reload).toHaveBeenCalledTimes(1);
    expect(updateSW).toHaveBeenCalledTimes(1);
  });
});
