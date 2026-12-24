/**
 * Two tabs, one service worker: applying an update in one must not reload another that is in a call. Each "tab" is
 * its own copy of the module; they share the fake BroadcastChannel.
 */
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';

class FakeChannel {
  static open: FakeChannel[] = [];
  onmessage: ((event: { data: unknown }) => void) | null = null;
  constructor(public name: string) {
    FakeChannel.open.push(this);
  }
  postMessage(data: unknown) {
    for (const other of FakeChannel.open) {
      if (other !== this && other.name === this.name) queueMicrotask(() => other.onmessage?.({ data }));
    }
  }
  close() {
    FakeChannel.open = FakeChannel.open.filter((c) => c !== this);
  }
}

async function tab() {
  vi.resetModules();
  const store = await import('../../utils/swUpdate');
  const updateSW = vi.fn(() => Promise.resolve());
  const reload = vi.fn();
  let options: Record<string, () => void> = {};
  store.startServiceWorker(
    ((given: Record<string, () => void>) => {
      options = given;
      return updateSW;
    }) as never,
    reload,
  );
  options.onNeedRefresh();
  return { store, updateSW, reload, controllerChanged: () => options.onNeedReload() };
}

async function apply(t: Awaited<ReturnType<typeof tab>>) {
  const result = t.store.applyUpdate();
  await vi.advanceTimersByTimeAsync(1000);
  return result;
}

beforeEach(() => {
  vi.useFakeTimers();
  FakeChannel.open = [];
  vi.stubGlobal('BroadcastChannel', FakeChannel);
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe('applying an update with another tab in a call', () => {
  it('holds the update, and applies it once the call has ended', async () => {
    const inCall = await tab();
    const other = await tab();
    inCall.store.setUpdateDeferred(true);

    expect(await apply(other)).toBe('held');
    expect(other.updateSW).not.toHaveBeenCalled();
    expect(other.store.isUpdateHeld()).toBe(true);

    inCall.store.setUpdateDeferred(false);
    expect(await apply(other)).toBe('applied');
    expect(other.updateSW).toHaveBeenCalledWith(true);
    expect(other.store.isUpdateHeld()).toBe(false);
  });

  it('holds the update while another tab is uploading, and applies it once the upload is over', async () => {
    const uploading = await tab();
    const other = await tab();
    uploading.store.setUpdateUploading(true);

    expect(await apply(other)).toBe('held');
    expect(other.updateSW).not.toHaveBeenCalled();

    uploading.store.setUpdateUploading(false);
    expect(await apply(other)).toBe('applied');
  });

  it('applies when no other tab is in a call', async () => {
    await tab();
    const other = await tab();
    expect(await apply(other)).toBe('applied');
    expect(other.updateSW).toHaveBeenCalledWith(true);
  });

  it('applies where BroadcastChannel does not exist', async () => {
    vi.stubGlobal('BroadcastChannel', undefined);
    const only = await tab();
    expect(await only.store.applyUpdate()).toBe('applied');
    expect(only.updateSW).toHaveBeenCalledWith(true);
  });
});

describe('the new worker taking over (another tab applied it)', () => {
  it('reloads a tab that is not in a call, once', async () => {
    const idle = await tab();
    idle.controllerChanged();
    expect(idle.reload).toHaveBeenCalledTimes(1);
  });

  it('never reloads a tab in a call: after it, the prompt comes back and Reload reloads', async () => {
    const inCall = await tab();
    inCall.store.setUpdateDeferred(true);
    inCall.controllerChanged();
    expect(inCall.reload).not.toHaveBeenCalled();

    inCall.store.setUpdateDeferred(false);
    expect(inCall.reload).not.toHaveBeenCalled();
    expect(inCall.store.shouldShowUpdate()).toBe(true);
    expect(await apply(inCall)).toBe('applied');
    expect(inCall.reload).toHaveBeenCalledTimes(1);
    expect(inCall.updateSW).not.toHaveBeenCalled();
  });

  it('never reloads a tab that is uploading: after it, the prompt comes back and Reload reloads', async () => {
    const uploading = await tab();
    uploading.store.setUpdateUploading(true);
    uploading.controllerChanged();
    expect(uploading.reload).not.toHaveBeenCalled();
    expect(uploading.store.shouldShowUpdate()).toBe(false);

    uploading.store.setUpdateUploading(false);
    expect(uploading.store.shouldShowUpdate()).toBe(true);
    expect(await apply(uploading)).toBe('applied');
    expect(uploading.reload).toHaveBeenCalledTimes(1);
  });

  it('stays held until both the call and the upload are over', async () => {
    const busy = await tab();
    const other = await tab();
    busy.store.setUpdateDeferred(true);
    busy.store.setUpdateUploading(true);

    busy.store.setUpdateDeferred(false);
    expect(busy.store.shouldShowUpdate()).toBe(false);
    expect(await apply(other)).toBe('held');

    busy.store.setUpdateUploading(false);
    expect(busy.store.shouldShowUpdate()).toBe(true);
    expect(await apply(other)).toBe('applied');
  });
});
