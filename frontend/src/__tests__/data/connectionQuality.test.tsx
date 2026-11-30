/**
 * The Lounge header's connection data: the quality the local participant reports (and reconnecting), and the
 * transport stats the panel polls while open. The room is a fake event emitter; getIceSummary is mocked, the
 * polling runs on fake timers.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, renderHook } from '@testing-library/react';

type Handler = (...args: never[]) => void;
interface Listeners {
  on(event: string, handler: Handler): void;
  off(event: string, handler: Handler): void;
  emit(event: string, ...args: unknown[]): void;
}
interface FakeRoom extends Listeners {
  state: string;
  localParticipant: Listeners & { connectionQuality: string };
}

const m = vi.hoisted(() => ({
  room: null as unknown,
  getIceSummary: vi.fn(),
}));

vi.mock('../../hooks/useVoiceConnection', () => ({
  useVoiceConnection: () => ({ state: { room: m.room }, actions: {} }),
}));
vi.mock('../../features/voice/iceSummary', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../../features/voice/iceSummary')>()),
  getIceSummary: (...args: unknown[]) => m.getIceSummary(...args),
}));

import {
  CONNECTION_STATS_UNKNOWN,
  describeConnectionStats,
  useConnectionQuality,
  useConnectionStats,
} from '../../data/connectionQuality';

function listeners(): Listeners {
  const handlers = new Map<string, Set<Handler>>();
  return {
    on(event, handler) {
      if (!handlers.has(event)) handlers.set(event, new Set());
      handlers.get(event)!.add(handler);
    },
    off(event, handler) {
      handlers.get(event)?.delete(handler);
    },
    emit(event, ...args) {
      handlers.get(event)?.forEach((handler) => (handler as (...a: unknown[]) => void)(...args));
    },
  };
}

function fakeRoom(quality = 'unknown', state = 'connected'): FakeRoom {
  const room = { state, ...listeners() } as FakeRoom;
  room.localParticipant = { connectionQuality: quality, ...listeners() };
  return room;
}

beforeEach(() => {
  vi.clearAllMocks();
  m.room = null;
});

describe('useConnectionQuality', () => {
  it.each([
    ['excellent', 3, 'Excellent'],
    ['good', 2, 'Good'],
    ['poor', 1, 'Poor'],
    ['lost', 0, 'Lost'],
    ['unknown', 0, 'Measuring…'],
  ])('shows %s quality as %s bars', (quality, bars, label) => {
    m.room = fakeRoom(quality);
    const { result } = renderHook(() => useConnectionQuality());
    expect(result.current).toEqual({ bars, label, tone: expect.any(String) });
  });

  it("follows the local participant's quality changes and ignores remote ones", () => {
    const room = fakeRoom('excellent');
    m.room = room;
    const { result } = renderHook(() => useConnectionQuality());
    act(() => room.emit('connectionQualityChanged', 'poor', { identity: 'someone-else' }));
    expect(result.current.bars).toBe(3);
    act(() => room.emit('connectionQualityChanged', 'poor', room.localParticipant));
    expect(result.current.label).toBe('Poor');
    // The participant's own event is heard too.
    act(() => room.localParticipant.emit('connectionQualityChanged', 'good', room.localParticipant));
    expect(result.current.label).toBe('Good');
  });

  it('says when it is reconnecting', () => {
    const room = fakeRoom('good');
    m.room = room;
    const { result } = renderHook(() => useConnectionQuality());
    act(() => room.emit('reconnecting'));
    expect(result.current).toMatchObject({ bars: 0, label: 'Reconnecting…', tone: 'warning' });
    act(() => room.emit('reconnected'));
    expect(result.current.label).toBe('Good');
  });

  it("starts from the room's own state: a room that is reconnecting shows it", () => {
    m.room = fakeRoom('good', 'reconnecting');
    const { result } = renderHook(() => useConnectionQuality());
    expect(result.current.label).toBe('Reconnecting…');
  });

  it('does not stay on "Reconnecting…" after the room disconnects', () => {
    const room = fakeRoom('good');
    m.room = room;
    const { result } = renderHook(() => useConnectionQuality());
    act(() => room.emit('reconnecting'));
    act(() => room.emit('disconnected'));
    expect(result.current.label).toBe('Good');
  });

  it('resets when the room swaps', () => {
    const room = fakeRoom('good');
    m.room = room;
    const { result, rerender } = renderHook(() => useConnectionQuality());
    act(() => room.emit('reconnecting'));
    expect(result.current.label).toBe('Reconnecting…');
    m.room = fakeRoom('excellent');
    rerender();
    expect(result.current.label).toBe('Excellent');
  });

  it('measures nothing with no room', () => {
    const { result } = renderHook(() => useConnectionQuality());
    expect(result.current).toMatchObject({ bars: 0, label: 'Measuring…', tone: 'unknown' });
  });
});

describe('describeConnectionStats', () => {
  const summary = (
    selected: { localType?: 'host' | 'srflx' | 'relay'; remoteType?: 'host' | 'srflx' | 'relay'; rttMs?: number } | null,
  ) => ({
    publisher: { selected, localCandidateTypes: [] },
    subscriber: null,
    turnOffered: false,
  });

  it('reads the ping from the selected pair and calls a host pair Direct', () => {
    expect(describeConnectionStats(summary({ localType: 'srflx', remoteType: 'host', rttMs: 42 }))).toEqual({
      pingMs: 42,
      route: 'Direct',
    });
  });

  it('calls a TURN candidate on either side Relay', () => {
    expect(describeConnectionStats(summary({ localType: 'relay', remoteType: 'host', rttMs: 68 }))).toEqual({
      pingMs: 68,
      route: 'Relay',
    });
    expect(describeConnectionStats(summary({ localType: 'host', remoteType: 'relay' }))).toEqual({
      pingMs: null,
      route: 'Relay',
    });
  });

  it('falls back to the subscriber transport, and is unknown with no selected pair', () => {
    expect(
      describeConnectionStats({
        publisher: null,
        subscriber: { selected: { localType: 'host', remoteType: 'host', rttMs: 12 }, localCandidateTypes: [] },
        turnOffered: false,
      }),
    ).toEqual({ pingMs: 12, route: 'Direct' });
    expect(describeConnectionStats(null)).toEqual({ pingMs: null, route: null });
    expect(describeConnectionStats(summary(null))).toEqual({ pingMs: null, route: null });
  });
});

describe('useConnectionStats', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  const direct = {
    publisher: {
      selected: { localType: 'srflx', remoteType: 'host', rttMs: 42 },
      localCandidateTypes: ['srflx', 'host'],
    },
    subscriber: null,
    turnOffered: true,
  };

  it('reads the stats on open and again every 2 s', async () => {
    const room = fakeRoom('good');
    m.room = room;
    m.getIceSummary.mockResolvedValue(direct);
    const { result } = renderHook(() => useConnectionStats(true));
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(m.getIceSummary).toHaveBeenCalledWith(room);
    expect(result.current).toEqual({ pingMs: 42, route: 'Direct' });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(2_000);
    });
    expect(m.getIceSummary).toHaveBeenCalledTimes(2);
  });

  it('reports a relayed route', async () => {
    m.room = fakeRoom('good');
    m.getIceSummary.mockResolvedValue({
      publisher: {
        selected: { localType: 'relay', remoteType: 'host', rttMs: 68 },
        localCandidateTypes: ['relay'],
      },
      subscriber: null,
      turnOffered: true,
    });
    const { result } = renderHook(() => useConnectionStats(true));
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(result.current).toEqual({ pingMs: 68, route: 'Relay' });
  });

  it('does not poll while closed, and starts when it opens', async () => {
    m.room = fakeRoom('good');
    m.getIceSummary.mockResolvedValue(direct);
    const { rerender } = renderHook(({ open }: { open: boolean }) => useConnectionStats(open), {
      initialProps: { open: false },
    });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(5_000);
    });
    expect(m.getIceSummary).not.toHaveBeenCalled();
    rerender({ open: true });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(m.getIceSummary).toHaveBeenCalledTimes(1);
  });

  it('stops polling when closed and when unmounted', async () => {
    m.room = fakeRoom('good');
    m.getIceSummary.mockResolvedValue(direct);
    const { rerender, unmount } = renderHook(({ open }: { open: boolean }) => useConnectionStats(open), {
      initialProps: { open: true },
    });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(2_000);
    });
    expect(m.getIceSummary).toHaveBeenCalledTimes(2);
    rerender({ open: false });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(5_000);
    });
    expect(m.getIceSummary).toHaveBeenCalledTimes(2);
    rerender({ open: true });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(m.getIceSummary).toHaveBeenCalledTimes(3);
    unmount();
    await act(async () => {
      await vi.advanceTimersByTimeAsync(5_000);
    });
    expect(m.getIceSummary).toHaveBeenCalledTimes(3);
  });

  it('does not start the next read until the previous one finishes', async () => {
    m.room = fakeRoom('good');
    let resolveRead!: (value: unknown) => void;
    m.getIceSummary.mockImplementation(
      () =>
        new Promise((resolve) => {
          resolveRead = resolve;
        }),
    );
    renderHook(() => useConnectionStats(true));
    await act(async () => {
      await vi.advanceTimersByTimeAsync(6_000);
    });
    // The read has been in flight for 6 s: no overlapping second call.
    expect(m.getIceSummary).toHaveBeenCalledTimes(1);
    await act(async () => {
      resolveRead(direct);
      await vi.advanceTimersByTimeAsync(0);
    });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(2_000);
    });
    expect(m.getIceSummary).toHaveBeenCalledTimes(2);
  });

  it('schedules nothing from a read that finishes after unmount', async () => {
    m.room = fakeRoom('good');
    let resolveRead!: (value: unknown) => void;
    m.getIceSummary.mockImplementation(
      () =>
        new Promise((resolve) => {
          resolveRead = resolve;
        }),
    );
    const { unmount } = renderHook(() => useConnectionStats(true));
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(m.getIceSummary).toHaveBeenCalledTimes(1);
    unmount();
    await act(async () => {
      resolveRead(direct);
      await vi.advanceTimersByTimeAsync(5_000);
    });
    expect(m.getIceSummary).toHaveBeenCalledTimes(1);
  });

  it("clears the previous room's stats when the room swaps, until the new read lands", async () => {
    const first = fakeRoom('good');
    m.room = first;
    m.getIceSummary.mockResolvedValue(direct);
    const { result, rerender } = renderHook(() => useConnectionStats(true));
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(result.current).toEqual({ pingMs: 42, route: 'Direct' });

    const second = fakeRoom('good');
    m.room = second;
    let resolveSecond!: (value: unknown) => void;
    m.getIceSummary.mockImplementation(
      () =>
        new Promise((resolve) => {
          resolveSecond = resolve;
        }),
    );
    rerender();
    expect(m.getIceSummary).toHaveBeenLastCalledWith(second);
    expect(result.current).toEqual(CONNECTION_STATS_UNKNOWN);

    await act(async () => {
      resolveSecond({
        publisher: {
          selected: { localType: 'relay', remoteType: 'host', rttMs: 68 },
          localCandidateTypes: ['relay'],
        },
        subscriber: null,
        turnOffered: true,
      });
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(result.current).toEqual({ pingMs: 68, route: 'Relay' });
  });
});
