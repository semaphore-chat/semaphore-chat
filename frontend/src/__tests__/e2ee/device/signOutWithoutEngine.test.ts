// @vitest-environment node
/** `e2eeSignOut` when no tab takes the tap: only chosen keys are deleted anyway. */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { e2eeSignOut, PURGE_MS, startE2ee } from '../../../e2ee/device';
import { OFF_SNAPSHOT, type E2eeSnapshot } from '../../../e2ee/device/snapshot';

const made = vi.hoisted(() => ({
  purge: vi.fn(async (_user: string) => {}),
  halt: vi.fn(),
  snapshot: null as unknown,
}));
vi.mock('../../../e2ee/device/engine', () => ({
  DeviceEngine: class {
    start() {}
    subscribe() {
      return () => {};
    }
    stop = async () => {};
    signOut = async () => null;
    halt = made.halt;
    userId = 'me';
    getSnapshot = () => made.snapshot;
  },
}));
vi.mock('../../../e2ee/device/store', () => ({
  DeviceStore: class {
    purge = made.purge;
  },
}));
vi.mock('../../../e2ee/device/api', () => ({
  deviceApi: () => ({}),
  tokenSession: () => ({ user: 'me', session: 's' }),
}));

const device = (id: string, thisDevice: boolean) => ({
  id,
  thisDevice,
  role: 'app' as const,
  addedBy: id,
  removing: false,
  sendingHistory: false,
  sessionId: null,
});
const snapshot = (devices: E2eeSnapshot['devices']): E2eeSnapshot => ({ ...OFF_SNAPSHOT, phase: 'listed', devices });

let stop: () => void;
beforeEach(() => {
  made.snapshot = snapshot([device('a', true), device('b', false)]);
  made.purge.mockReset().mockResolvedValue(undefined);
  made.halt.mockReset();
  stop = startE2ee('me');
});
afterEach(() => {
  stop();
  vi.useRealTimers();
});

describe('sign-out that no tab took', () => {
  it.each(['check', 'ask', 'keep'] as const)('%s deletes nothing, whatever this tab has heard', async (choice) => {
    expect(await e2eeSignOut(choice)).toBeNull();
    expect(made.purge).not.toHaveBeenCalled();
    expect(made.halt).not.toHaveBeenCalled();
  });

  it('delete stops the engine first, then deletes the record', async () => {
    expect(await e2eeSignOut('delete')).toEqual({ type: 'done' });
    expect(made.purge).toHaveBeenCalledWith('me');
    expect(made.halt.mock.invocationCallOrder[0]).toBeLessThan(made.purge.mock.invocationCallOrder[0]);
  });

  it('says when the keys could not be deleted', async () => {
    made.purge.mockRejectedValue(new Error('no'));
    expect(await e2eeSignOut('delete')).toEqual({ type: 'keys_kept' });
  });

  it('does not wait long for a store that does not answer', async () => {
    vi.useFakeTimers();
    made.purge.mockImplementation(() => new Promise(() => {}));
    const answer = e2eeSignOut('delete');
    await vi.advanceTimersByTimeAsync(PURGE_MS);
    expect(await answer).toEqual({ type: 'keys_kept' });
  });
});
