/** When the running app tries again: after saves, and on a new connection. */
import { createElement, type ReactNode } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { renderHook } from '@testing-library/react';
import * as opener from '../../../e2ee/chat/opener';
import { bindOpening, newConnection, RETRY_JOIN_MS } from '../../../e2ee/chat/live';
import { keepOpened, clearOpenedStore } from '../../../e2ee/chat/openedStore';
import { useE2eeOpening } from '../../../hooks/useE2eeOpening';
import { dmMessagesQueryKey } from '../../../utils/messageQueryKeys';
import { createMessage } from '../../test-utils';

const device = vi.hoisted(() => ({ saves: 0, listener: () => {} }));
vi.mock('../../../e2ee/device', async (importOriginal) => ({
  ...(await importOriginal<object>()),
  subscribeE2ee: (listener: () => void) => {
    device.listener = listener;
    return () => {};
  },
  getE2eeSnapshot: () => ({ phase: 'leader', saves: device.saves }),
}));
const socket = vi.hoisted(() => ({ on: vi.fn(), off: vi.fn() }));
vi.mock('../../../hooks/useSocket', () => ({ useSocket: () => socket }));
vi.mock('../../../e2ee/chat/opener', async (importOriginal) => ({
  ...(await importOriginal<object>()),
  openMessages: vi.fn(async (_dm: string, rows: unknown[]) => rows),
  refreshRemovedDevices: vi.fn(async () => {}),
}));

let client: QueryClient;
const waiting = createMessage({
  directMessageGroupId: 'd',
  channelId: null,
  spans: [],
  sealed: 'b',
  sealedState: { state: 'waiting', keyRef: null, revision: 0, device: null },
});

beforeEach(() => {
  vi.useFakeTimers();
  vi.mocked(opener.openMessages).mockClear();
  vi.mocked(opener.refreshRemovedDevices).mockClear();
  clearOpenedStore();
  client = new QueryClient();
  client.setQueryData(dmMessagesQueryKey('d'), { pages: [{ messages: [waiting] }], pageParams: [''] });
});
afterEach(() => vi.useRealTimers());

const save = () => {
  device.saves += 1;
  device.listener();
};

describe('trying again', () => {
  it('asks once for a burst of saves', async () => {
    const unbind = bindOpening(client);
    save();
    save();
    save();
    await vi.advanceTimersByTimeAsync(RETRY_JOIN_MS);
    expect(opener.openMessages).toHaveBeenCalledTimes(1);
    expect(opener.refreshRemovedDevices).not.toHaveBeenCalled();
    unbind();
  });

  it('reads the lists again for the marks, when something is open', async () => {
    keepOpened('m', { revision: 0 } as never);
    const unbind = bindOpening(client);
    save();
    await vi.advanceTimersByTimeAsync(RETRY_JOIN_MS);
    expect(opener.refreshRemovedDevices).toHaveBeenCalledTimes(1);
    unbind();
  });

  it('goes on trying after a try that threw', async () => {
    const unbind = bindOpening(client);
    vi.mocked(opener.openMessages).mockRejectedValueOnce(new Error('x'));
    save();
    await vi.advanceTimersByTimeAsync(RETRY_JOIN_MS);
    save();
    await vi.advanceTimersByTimeAsync(RETRY_JOIN_MS);
    expect(opener.openMessages).toHaveBeenCalledTimes(2);
    unbind();
  });

  it('tries at once on a new connection', async () => {
    const wrapper = ({ children }: { children: ReactNode }) => createElement(QueryClientProvider, { client }, children);
    const { unmount } = renderHook(() => useE2eeOpening(), { wrapper });
    const connect = socket.on.mock.calls.find(([name]) => name === 'connect')![1] as () => void;
    connect();
    await vi.advanceTimersByTimeAsync(0);
    expect(opener.openMessages).toHaveBeenCalledTimes(1);
    await newConnection();
    unmount();
  });
});
