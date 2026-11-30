/**
 * The DM call's ring (`dmCallRing`): 30 s from the server's call-started event, a decline ends it for that member,
 * the call's end (or the 30 s) for everyone. The feed reads the socket hub's events.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, renderHook } from '@testing-library/react';
import { ServerEvents } from '@semaphore-chat/shared';
import { SocketHubContext } from '../../socket-hub/SocketHubContext';
import { createEventBus } from '../../socket-hub/emitter';
import {
  DM_CALL_RING_MS,
  declineDmCallRing,
  endDmCallRing,
  getDmCallRing,
  resetDmCallRings,
  startDmCallRing,
  useDmCallRing,
  useDmCallRingFeed,
} from '../../data/dmCallRing';

beforeEach(() => {
  vi.useFakeTimers();
  resetDmCallRings();
});

afterEach(() => {
  resetDmCallRings();
  vi.useRealTimers();
});

describe('dmCallRing', () => {
  it('rings for 30 s from the start, then stops', () => {
    expect(getDmCallRing('dm-1').ringing).toBe(false);
    startDmCallRing('dm-1');
    expect(getDmCallRing('dm-1').ringing).toBe(true);
    vi.advanceTimersByTime(DM_CALL_RING_MS - 1);
    expect(getDmCallRing('dm-1').ringing).toBe(true);
    vi.advanceTimersByTime(1);
    expect(getDmCallRing('dm-1').ringing).toBe(false);
    expect(DM_CALL_RING_MS).toBe(30_000);
  });

  it('a decline marks that member only; another DM is untouched', () => {
    startDmCallRing('dm-1');
    startDmCallRing('dm-2');
    declineDmCallRing('dm-1', 'u-b');
    expect(getDmCallRing('dm-1')).toMatchObject({ ringing: true });
    expect([...getDmCallRing('dm-1').declined]).toEqual(['u-b']);
    expect(getDmCallRing('dm-2').declined.size).toBe(0);
  });

  it('a decline for a call that is not ringing changes nothing', () => {
    declineDmCallRing('dm-1', 'u-b');
    expect(getDmCallRing('dm-1')).toMatchObject({ ringing: false });
    expect(getDmCallRing('dm-1').declined.size).toBe(0);
  });

  it('the call ending stops the ring at once, and its timer with it', () => {
    startDmCallRing('dm-1');
    endDmCallRing('dm-1');
    expect(getDmCallRing('dm-1').ringing).toBe(false);
    expect(vi.getTimerCount()).toBe(0);
  });

  it('a new call restarts the 30 s and forgets the last declines', () => {
    startDmCallRing('dm-1');
    declineDmCallRing('dm-1', 'u-b');
    vi.advanceTimersByTime(20_000);
    startDmCallRing('dm-1');
    expect(getDmCallRing('dm-1').declined.size).toBe(0);
    vi.advanceTimersByTime(20_000);
    expect(getDmCallRing('dm-1').ringing).toBe(true);
    vi.advanceTimersByTime(10_000);
    expect(getDmCallRing('dm-1').ringing).toBe(false);
  });

  it('the hook follows the store, and the feed reads the server events', () => {
    const bus = createEventBus();
    const wrapper = ({ children }: { children: React.ReactNode }) => (
      <SocketHubContext value={bus}>{children}</SocketHubContext>
    );
    const { result } = renderHook(
      () => {
        useDmCallRingFeed();
        return useDmCallRing('dm-1');
      },
      { wrapper },
    );
    expect(result.current.ringing).toBe(false);
    act(() => bus.emit(ServerEvents.DM_VOICE_CALL_STARTED, { dmGroupId: 'dm-1', startedBy: 'u-a', starter: { id: 'u-a', username: 'a', displayName: null, avatarUrl: null } }));
    expect(result.current.ringing).toBe(true);
    act(() => bus.emit(ServerEvents.DM_VOICE_CALL_DECLINED, { dmGroupId: 'dm-1', userId: 'u-b', isGroup: true }));
    expect(result.current.declined.has('u-b')).toBe(true);
    act(() => bus.emit(ServerEvents.DM_VOICE_CALL_ENDED, { dmGroupId: 'dm-1' }));
    expect(result.current.ringing).toBe(false);
    act(() => bus.emit(ServerEvents.DM_VOICE_CALL_STARTED, { dmGroupId: 'dm-1', startedBy: 'u-a', starter: { id: 'u-a', username: 'a', displayName: null, avatarUrl: null } }));
    act(() => vi.advanceTimersByTime(DM_CALL_RING_MS));
    expect(result.current.ringing).toBe(false);
  });
});
