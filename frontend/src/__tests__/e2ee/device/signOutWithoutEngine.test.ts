// @vitest-environment node
/** `e2eeSignOut` when no tab takes the tap: which keys are deleted anyway. */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { e2eeSignOut, startE2ee } from '../../../e2ee/device';
import { OFF_SNAPSHOT, type E2eeSnapshot } from '../../../e2ee/device/snapshot';

const made = vi.hoisted(() => ({ purge: vi.fn(async () => {}), snapshot: null as unknown }));
vi.mock('../../../e2ee/device/engine', () => ({
  DeviceEngine: class {
    start() {}
    subscribe() {
      return () => {};
    }
    stop = async () => {};
    signOut = async () => null;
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
afterEach(() => {
  stop();
  made.purge.mockClear();
});

describe('sign-out that no tab took', () => {
  it.each([
    ['delete', [device('a', true)], 1],
    ['ask', [device('a', true), device('b', false)], 1],
    ['ask', [device('a', true)], 0],
    ['ask', [], 0],
    ['keep', [device('a', true), device('b', false)], 0],
  ] as const)('%s with %j deletes %i time(s)', async (choice, devices, times) => {
    made.snapshot = snapshot(devices);
    stop = startE2ee('me');
    expect(await e2eeSignOut(choice)).toBeNull();
    expect(made.purge).toHaveBeenCalledTimes(times);
  });
});
