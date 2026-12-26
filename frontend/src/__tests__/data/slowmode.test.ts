/**
 * Slow mode's rules, ported from core's slowmode.rs tests, and the wait hook: a send holds the channel while
 * in flight and for the gap after, a refusal waits as long as the server says (never longer than the gap), a
 * delivery clears an earlier refusal, a DM never waits, and no timer runs while there is no wait.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, renderHook } from '@testing-library/react';
import {
  EMPTY_SLOWMODE_STATE,
  beginSlowmodeSend,
  isUnansweredSend,
  clearSlowmode,
  slowmodeDelivered,
  slowmodeFoundLater,
  slowmodeLine,
  slowmodeRefused,
  slowmodeSendEnded,
  slowmodeSendStarted,
  slowmodeSendSettled,
  slowmodeWait,
  slowmodeWaitNow,
  useSlowmodeWait,
  type SlowmodeState,
} from '../../data/slowmode';
import { SendUnansweredError } from '../../utils/sendAck';

const CHANNEL = 'ch-1';
const line = (left: string) => `Slow mode: you can send again in ${left}`;
const refusal = (retryAfterMs: number) => ({
  errorCode: 'SLOWMODE',
  message: 'Slowmode',
  retryable: true,
  retryAfterMs,
});
const wait = (state: SlowmodeState, seconds: number, now: number) => slowmodeWait(state, CHANNEL, seconds, now);

describe('slowmode pure rules', () => {
  it('a send holds the channel while in flight and for the gap after', () => {
    let state: SlowmodeState = EMPTY_SLOWMODE_STATE;
    expect(wait(state, 30, 0)).toBeNull();

    state = slowmodeSendStarted(state, CHANNEL);
    expect(wait(state, 30, 0)).toBe(line('30 s'));

    state = slowmodeSendSettled(state, CHANNEL, { success: true }, 0);
    expect(wait(state, 30, 0)).toBe(line('30 s'));
    expect(wait(state, 30, 12_000)).toBe(line('18 s'));
    expect(wait(state, 30, 30_000)).toBeNull();
  });

  it('a refusal waits as long as the server says', () => {
    const state = slowmodeRefused(EMPTY_SLOWMODE_STATE, CHANNEL, refusal(7_000), 0);
    expect(wait(state, 30, 0)).toBe(line('7 s'));
    expect(wait(state, 30, 7_000)).toBeNull();
  });

  it('another failure and no slow mode hold nothing', () => {
    const failed = slowmodeSendSettled(
      slowmodeSendStarted(EMPTY_SLOWMODE_STATE, CHANNEL),
      CHANNEL,
      { success: false, error: new Error('timed out') },
      0,
    );
    expect(wait(failed, 30, 0)).toBeNull();

    const free = slowmodeDelivered(EMPTY_SLOWMODE_STATE, CHANNEL, 0, 0);
    expect(wait(free, 0, 0)).toBeNull();
    const pendingFree = slowmodeSendStarted(EMPTY_SLOWMODE_STATE, CHANNEL);
    expect(wait(pendingFree, 0, 0)).toBeNull();
    const refusedFree = slowmodeRefused(EMPTY_SLOWMODE_STATE, CHANNEL, refusal(30_000), 0);
    expect(wait(refusedFree, 0, 0)).toBeNull();
  });

  it('an echo that beats the ack starts the wait too', () => {
    let state = slowmodeSendStarted(EMPTY_SLOWMODE_STATE, CHANNEL);
    state = slowmodeDelivered(state, CHANNEL, 0, 0);
    expect(wait(state, 30, 0)).toBe(line('30 s'));
    state = slowmodeSendSettled(state, CHANNEL, { success: true }, 0);
    expect(wait(state, 30, 0)).toBe(line('30 s'));
  });

  it('a retry of a refused send waits from now', () => {
    let state = slowmodeRefused(EMPTY_SLOWMODE_STATE, CHANNEL, refusal(7_000), 0);
    expect(wait(state, 30, 0)).toBe(line('7 s'));
    state = slowmodeDelivered(state, CHANNEL, 7_000, 7_000);
    expect(wait(state, 30, 7_000)).toBe(line('30 s'));
  });

  it('a send found later counts from when it was sent', () => {
    const now = 20_000;
    const first = 0;
    // A while into the wait.
    expect(wait(slowmodeFoundLater(EMPTY_SLOWMODE_STATE, CHANNEL, 5_000, first, now), 30, now)).toBe(line('15 s'));
    // The server's clock ahead of this device's: never more than the limit.
    expect(wait(slowmodeFoundLater(EMPTY_SLOWMODE_STATE, CHANNEL, 10_000_000, first, now), 30, now)).toBe(line('30 s'));
    // Behind: never before the first attempt.
    expect(wait(slowmodeFoundLater(EMPTY_SLOWMODE_STATE, CHANNEL, -5_000, first, now), 30, now)).toBe(line('10 s'));
  });

  it('a lowered limit shortens the server wait', () => {
    const state = slowmodeRefused(EMPTY_SLOWMODE_STATE, CHANNEL, refusal(25_000), 0);
    expect(wait(state, 30, 0)).toBe(line('25 s'));
    expect(wait(state, 5, 0)).toBe(line('5 s'));
  });

  it('a delivery replaces the server wait', () => {
    let state = slowmodeRefused(EMPTY_SLOWMODE_STATE, CHANNEL, refusal(30_000), 0);
    state = slowmodeDelivered(state, CHANNEL, 5_000, 5_000);
    expect(wait(state, 30, 5_000)).toBe(line('30 s'));
    expect(wait(state, 30, 25_000)).toBe(line('10 s'));
  });

  it('a reply in a thread counts against its parent channel', () => {
    // The web's thread composer knows its channel: the reply is held and recorded under that id
    // (`useSendThreadReply`; ChatComposerSlowmode.test.tsx).
    let state = slowmodeSendStarted(EMPTY_SLOWMODE_STATE, 'elsewhere');
    expect(slowmodeWait(state, 'elsewhere', 30, 0)).toBe(line('30 s'));
    state = slowmodeSendSettled(state, 'elsewhere', { success: true }, 0);
    expect(slowmodeWait(state, 'elsewhere', 30, 0)).toBe(line('30 s'));
  });

  it('one pending send holds the full gap over an older send', () => {
    let state = slowmodeDelivered(EMPTY_SLOWMODE_STATE, CHANNEL, 0, 0);
    expect(wait(state, 30, 25_000)).toBe(line('5 s'));
    state = slowmodeSendStarted(state, CHANNEL);
    expect(wait(state, 30, 25_000)).toBe(line('30 s'));
    state = slowmodeSendEnded(state, CHANNEL);
    expect(wait(state, 30, 25_000)).toBe(line('5 s'));
  });

  it('writes the line with the web formatTimeLeft', () => {
    expect(slowmodeLine(42_000)).toBe('Slow mode: you can send again in 42 s');
    expect(slowmodeLine(90_000)).toBe('Slow mode: you can send again in 2 min');
  });
});

describe('slowmode session store', () => {
  beforeEach(() => clearSlowmode());
  afterEach(() => {
    cleanup();
    vi.useRealTimers();
    clearSlowmode();
    vi.restoreAllMocks();
  });

  it('somebody else signing in waits for nothing', () => {
    beginSlowmodeSend(CHANNEL)({ success: true });
    const { result } = renderHook(() => useSlowmodeWait(CHANNEL, 30));
    expect(result.current).not.toBeNull();
    act(() => clearSlowmode());
    expect(result.current).toBeNull();
  });

  it('a late answer after sign-out leaves no wait', () => {
    const delivered = beginSlowmodeSend(CHANNEL);
    const refused = beginSlowmodeSend(CHANNEL);
    clearSlowmode();
    delivered({ success: true });
    refused({ success: false, error: refusal(30_000) });
    const { result } = renderHook(() => useSlowmodeWait(CHANNEL, 30));
    expect(result.current).toBeNull();
    expect(slowmodeWaitNow(CHANNEL)).toBeNull();
  });

  it('a delivery under the nonce of an unanswered attempt is dated from that attempt', () => {
    vi.useFakeTimers();
    vi.setSystemTime(0);
    beginSlowmodeSend(CHANNEL, 'n-1')({ success: false, error: new SendUnansweredError('lost') });
    expect(isUnansweredSend('n-1')).toBe(true);

    vi.setSystemTime(20_000);
    const { result } = renderHook(() => useSlowmodeWait(CHANNEL, 30));
    // The attempt that never left changes nothing.
    act(() => beginSlowmodeSend(CHANNEL, 'n-1')({ success: false, error: new Error('Socket not connected') }));
    expect(isUnansweredSend('n-1')).toBe(true);
    act(() => beginSlowmodeSend(CHANNEL, 'n-1')({ success: true }));
    expect(result.current).toBe(line('10 s'));
    expect(isUnansweredSend('n-1')).toBe(false);
  });

  it('marks recorded later than now are ignored after the clock moves back', () => {
    const sent = slowmodeDelivered(EMPTY_SLOWMODE_STATE, CHANNEL, 100_000, 100_000);
    expect(wait(sent, 30, 40_000)).toBeNull();
    const refused = slowmodeRefused(EMPTY_SLOWMODE_STATE, CHANNEL, refusal(20_000), 100_000);
    expect(wait(refused, 30, 40_000)).toBeNull();
    // Nor does the old mark outlive the next delivery.
    expect(wait(slowmodeDelivered(sent, CHANNEL, 40_000, 40_000), 30, 50_000)).toBe(line('20 s'));
  });

  it('no timer runs while there is no wait', () => {
    vi.useFakeTimers();
    const interval = vi.spyOn(globalThis, 'setInterval');
    const { result } = renderHook(() => useSlowmodeWait(CHANNEL, 30));
    expect(result.current).toBeNull();
    expect(interval).not.toHaveBeenCalled();
  });

  it('counts down each second and disappears at the end', async () => {
    vi.useFakeTimers();
    vi.setSystemTime(0);
    beginSlowmodeSend(CHANNEL)({ success: true });
    const { result } = renderHook(() => useSlowmodeWait(CHANNEL, 30));
    expect(result.current).toBe(line('30 s'));
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1_000);
    });
    expect(result.current).toBe(line('29 s'));
    await act(async () => {
      await vi.advanceTimersByTimeAsync(29_000);
    });
    expect(result.current).toBeNull();
  });

  it('a DM has no wait', () => {
    beginSlowmodeSend(null)({ success: false, error: refusal(30_000) });
    const { result } = renderHook(() => useSlowmodeWait(null, 30));
    expect(result.current).toBeNull();
  });
});
