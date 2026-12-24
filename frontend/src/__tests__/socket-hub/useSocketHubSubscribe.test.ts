/**
 * #1475: the server answers SUBSCRIBE_ALL once the socket is in its rooms. Re-reading before that can miss a message
 * sent in between, so the hub re-reads on the answer, or after a while if none comes.
 */
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { renderHook, act } from '@testing-library/react';
import { QueryClient } from '@tanstack/react-query';
import { ClientEvents } from '@semaphore-chat/shared';
import { useSocketHub, SUBSCRIBE_ANSWER_TIMEOUT_MS } from '../../socket-hub/useSocketHub';
import { handleFirstConnect, handleReconnect, markReconnectGap } from '../../socket-hub/handlers/reconnectHandlers';
import { createEventBus } from '../../socket-hub/emitter';
import { createMockSocket } from '../test-utils/mockSocket';
import { createTestWrapper } from '../test-utils/wrappers';

vi.mock('../../socket-hub/handlers/reconnectHandlers', () => ({
  handleReconnect: vi.fn(),
  handleFirstConnect: vi.fn(),
  markReconnectGap: vi.fn(),
}));

describe('useSocketHub: re-reading after the subscribe', () => {
  let socket: ReturnType<typeof createMockSocket>;

  beforeEach(() => {
    vi.useFakeTimers();
    vi.clearAllMocks();
    socket = createMockSocket();
  });
  afterEach(() => vi.useRealTimers());

  const render = () =>
    renderHook(() => useSocketHub(createEventBus()), {
      wrapper: createTestWrapper({ queryClient: new QueryClient(), socket }),
    });

  /** The answer callbacks of every subscribe so far. */
  const answers = () =>
    socket.emit.mock.calls
      .filter(([event]) => event === ClientEvents.SUBSCRIBE_ALL)
      .map(([, answer]) => answer as (result: { ok: boolean }) => void);

  const reconnect = () =>
    act(async () => {
      await socket.simulateEvent('connect');
    });

  it('catches up on the first connection only once the server answers', () => {
    render();
    expect(handleFirstConnect).not.toHaveBeenCalled();

    act(() => answers()[0]({ ok: true }));

    expect(handleFirstConnect).toHaveBeenCalledTimes(1);
    expect(handleReconnect).not.toHaveBeenCalled();
  });

  it('records the gap at once on a reconnect, and re-reads on the answer, once', async () => {
    render();
    act(() => answers()[0]({ ok: true }));
    vi.mocked(markReconnectGap).mockClear();

    await reconnect();
    expect(markReconnectGap).toHaveBeenCalledTimes(1);
    expect(handleReconnect).not.toHaveBeenCalled();

    act(() => answers()[1]({ ok: true }));
    act(() => void vi.advanceTimersByTime(SUBSCRIBE_ANSWER_TIMEOUT_MS * 2));
    expect(handleReconnect).toHaveBeenCalledTimes(1);
  });

  it('re-reads when the server could not join every room', async () => {
    render();
    await reconnect();

    act(() => answers()[1]({ ok: false }));

    expect(handleReconnect).toHaveBeenCalledTimes(1);
  });

  it('re-reads anyway after 5 seconds without an answer, and ignores a later one', async () => {
    render();
    await reconnect();

    act(() => void vi.advanceTimersByTime(SUBSCRIBE_ANSWER_TIMEOUT_MS - 1));
    expect(handleReconnect).not.toHaveBeenCalled();
    act(() => void vi.advanceTimersByTime(1));
    expect(handleReconnect).toHaveBeenCalledTimes(1);

    act(() => answers()[1]({ ok: true }));
    expect(handleReconnect).toHaveBeenCalledTimes(1);
    expect(SUBSCRIBE_ANSWER_TIMEOUT_MS).toBe(5000);
  });

  it('ignores the answer for an earlier connection', async () => {
    render();
    await reconnect();
    await reconnect();

    act(() => answers()[1]({ ok: true }));
    expect(handleReconnect).not.toHaveBeenCalled();

    act(() => answers()[2]({ ok: true }));
    expect(handleReconnect).toHaveBeenCalledTimes(1);
  });

  it('does not re-read while disconnected', async () => {
    render();
    await reconnect();
    socket.connected = false;

    act(() => void vi.advanceTimersByTime(SUBSCRIBE_ANSWER_TIMEOUT_MS));

    expect(handleReconnect).not.toHaveBeenCalled();
  });

  it('forgets the pending re-read on unmount', async () => {
    const { unmount } = render();
    await reconnect();
    unmount();

    act(() => void vi.advanceTimersByTime(SUBSCRIBE_ANSWER_TIMEOUT_MS));
    act(() => answers()[1]({ ok: true }));

    expect(handleReconnect).not.toHaveBeenCalled();
  });
});
