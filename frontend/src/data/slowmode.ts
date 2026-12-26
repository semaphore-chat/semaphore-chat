/**
 * Slow mode: how long until this person may send in a channel again.
 *
 * The server counts from the reader's last message in the channel, threads included, and refuses an
 * early one with `SLOWMODE` and the time left. This mirrors core's slowmode.rs (`native/crates/semaphore-core/src/commands/slowmode.rs`):
 * the pure functions remember when our own sends were delivered and what a refusal said; a send in
 * flight holds the channel too, and a thread reply counts against its parent channel. The module store is one per signed-in session (cleared on sign-out),
 * and `useSlowmodeWait` reads the line while it counts down, ticking only while there is a wait.
 */
import { useEffect, useState, useSyncExternalStore } from 'react';
import { ErrorCode } from '@semaphore-chat/shared';
import { SendFailedError, SendUnansweredError } from '../utils/sendAck';
import { formatTimeLeft } from '../utils/format';

/** What is known about one channel's wait. */
export interface SlowmodeMark {
  /** When the newest message sent from here was sent, by this device's clock. */
  sentAt: number | null;
  /** Until when the server said to wait. */
  toldUntil: number | null;
  /** When that refusal arrived, by this device's clock. */
  toldAt: number | null;
}

export interface SlowmodeState {
  marks: Readonly<Record<string, SlowmodeMark>>;
  /** Channel sends still in flight, by channel id. */
  pending: Readonly<Record<string, number>>;
}

export const EMPTY_SLOWMODE_STATE: SlowmodeState = { marks: {}, pending: {} };

function refusalFields(error: unknown): { errorCode?: string; retryAfterMs?: number } {
  if (!error || typeof error !== 'object') return {};
  const raw = error as { errorCode?: unknown; retryAfterMs?: unknown };
  return {
    ...(typeof raw.errorCode === 'string' ? { errorCode: raw.errorCode } : {}),
    ...(typeof raw.retryAfterMs === 'number' ? { retryAfterMs: raw.retryAfterMs } : {}),
  };
}

/**
 * A delivery: the newest sent time wins, and it replaces an earlier refusal. A time later than `now` is left
 * over from before the clock moved back, and does not win.
 */
export function slowmodeDelivered(
  state: SlowmodeState,
  channelId: string | null | undefined,
  sentAt: number,
  now: number,
): SlowmodeState {
  if (!channelId) return state;
  const previous = state.marks[channelId]?.sentAt;
  const nextSent = previous == null || previous > now ? sentAt : Math.max(previous, sentAt);
  return {
    ...state,
    marks: {
      ...state.marks,
      [channelId]: { sentAt: nextSent, toldUntil: null, toldAt: null },
    },
  };
}

/** A send found later counts from when it was sent, held between the first attempt and now. */
export function slowmodeFoundLater(
  state: SlowmodeState,
  channelId: string | null | undefined,
  sentAt: number,
  firstAttemptAt: number,
  now: number,
): SlowmodeState {
  if (!channelId) return state;
  const first = Math.min(firstAttemptAt, now);
  const clamped = Math.min(Math.max(sentAt, first), now);
  return slowmodeDelivered(state, channelId, clamped, now);
}

/** A refusal with `SLOWMODE` and `retryAfterMs` holds the channel until then. */
export function slowmodeRefused(
  state: SlowmodeState,
  channelId: string | null | undefined,
  error: unknown,
  now: number,
): SlowmodeState {
  if (!channelId) return state;
  const { errorCode, retryAfterMs } = refusalFields(error);
  if (errorCode !== ErrorCode.SLOWMODE || retryAfterMs === undefined || !Number.isFinite(retryAfterMs)) return state;
  const previous = state.marks[channelId] ?? { sentAt: null, toldUntil: null, toldAt: null };
  return {
    ...state,
    marks: {
      ...state.marks,
      [channelId]: { ...previous, toldUntil: now + Math.max(0, retryAfterMs), toldAt: now },
    },
  };
}

export function slowmodeSendStarted(state: SlowmodeState, channelId: string | null | undefined): SlowmodeState {
  if (!channelId) return state;
  return {
    ...state,
    pending: { ...state.pending, [channelId]: (state.pending[channelId] ?? 0) + 1 },
  };
}

export function slowmodeSendEnded(state: SlowmodeState, channelId: string | null | undefined): SlowmodeState {
  if (!channelId) return state;
  const count = state.pending[channelId] ?? 0;
  if (count <= 1) {
    const { [channelId]: _ended, ...rest } = state.pending;
    return { ...state, pending: rest };
  }
  return { ...state, pending: { ...state.pending, [channelId]: count - 1 } };
}

export interface SlowmodeSendResult {
  success: boolean;
  error?: unknown;
}

/**
 * Ends a send's hold and records its outcome (delivery or refusal). `sentAt` is when a delivered message was
 * sent: earlier than `now` when an unanswered attempt may have stored it.
 */
export function slowmodeSendSettled(
  state: SlowmodeState,
  channelId: string | null | undefined,
  result: SlowmodeSendResult,
  now: number,
  sentAt: number = now,
): SlowmodeState {
  if (!channelId) return state;
  const ended = slowmodeSendEnded(state, channelId);
  return result.success
    ? slowmodeDelivered(ended, channelId, sentAt, now)
    : slowmodeRefused(ended, channelId, result.error, now);
}

/** What is left of the server's refusal. */
function toldLeftMs(mark: SlowmodeMark | undefined, now: number): number {
  if (mark?.toldUntil == null || (mark.toldAt ?? 0) > now) return 0;
  return Math.max(0, mark.toldUntil - now);
}

/** Milliseconds until this person may send in the channel, 0 when they may. */
export function slowmodeLeftMs(
  state: SlowmodeState,
  channelId: string | null | undefined,
  slowmodeSeconds: number,
  now: number,
): number {
  if (!channelId) return 0;
  const gap = Number.isFinite(slowmodeSeconds) ? Math.max(0, slowmodeSeconds) * 1000 : 0;
  // No slow mode (or turned off since): nothing to wait for.
  if (gap === 0) return 0;
  const pending = (state.pending[channelId] ?? 0) > 0;
  const mark = state.marks[channelId];
  // A time recorded later than now is from before the clock moved back: ignored.
  const afterSend = mark?.sentAt == null || mark.sentAt > now ? 0 : Math.max(0, mark.sentAt + gap - now);
  // Capped: the limit may have been lowered since the server said.
  const told = Math.min(toldLeftMs(mark, now), gap);
  return Math.max(afterSend, told, pending ? gap : 0);
}

/** "Slow mode: you can send again in 42 s" (core's wording). */
export function slowmodeLine(leftMs: number): string {
  return `Slow mode: you can send again in ${formatTimeLeft(leftMs)}`;
}

/** The line to show while this person may not send in the channel yet, `null` when they may. */
export function slowmodeWait(
  state: SlowmodeState,
  channelId: string | null | undefined,
  slowmodeSeconds: number,
  now: number,
): string | null {
  const left = slowmodeLeftMs(state, channelId, slowmodeSeconds, now);
  return left > 0 ? slowmodeLine(left) : null;
}

// ---------------------------------------------------------------------------------------------------------------
// The signed-in session's store. A send is held and recorded by the two hooks every send goes through
// (`useSendMessage`, `useSendThreadReply`) and nowhere else.

let current: SlowmodeState = EMPTY_SLOWMODE_STATE;
/** Moves on each clear, so a send's late answer cannot leave a wait for the next account. */
let session = 0;
const listeners = new Set<() => void>();
const knownGaps = new Map<string, number>();
/** Sends whose last attempt got no answer: client nonce to when the first such attempt started. */
const unansweredSends = new Map<string, number>();

function publish(next: SlowmodeState): void {
  if (next === current) return;
  current = next;
  listeners.forEach((listener) => listener());
}

function subscribeSlowmode(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

function slowmodeSnapshot(): SlowmodeState {
  return current;
}

/** Clear the session's slow-mode waits (sign-out, and the sandbox between stories). */
export function clearSlowmode(): void {
  session += 1;
  knownGaps.clear();
  unansweredSends.clear();
  publish(EMPTY_SLOWMODE_STATE);
}

/**
 * Holds the channel while a send is in flight (`null`, a DM: nothing). Call the returned function once, with the
 * server's answer: it ends the hold and records the delivery or the refusal. The nonce ties a retry to an attempt
 * that went unanswered: the server may answer it with the message it stored then, which counts from then.
 */
export function beginSlowmodeSend(
  channelId: string | null | undefined,
  clientNonce?: string | null,
): (result: SlowmodeSendResult) => void {
  if (!channelId) return () => {};
  const startedIn = session;
  const startedAt = Date.now();
  publish(slowmodeSendStarted(current, channelId));
  return (result) => {
    if (startedIn !== session) return;
    const now = Date.now();
    let sentAt = now;
    if (clientNonce) {
      const unansweredAt = unansweredSends.get(clientNonce);
      if (result.success) sentAt = unansweredAt ?? now;
      if (result.error instanceof SendUnansweredError) unansweredSends.set(clientNonce, unansweredAt ?? startedAt);
      // Any answer settles it. A send that never left (no connection) changes nothing.
      else if (result.success || result.error instanceof SendFailedError) unansweredSends.delete(clientNonce);
    }
    publish(slowmodeSendSettled(current, channelId, result, now, sentAt));
  };
}

/** Whether a send's last attempt got no answer: its retry is not held, the server looks the nonce up first. */
export function isUnansweredSend(clientNonce: string | null | undefined): boolean {
  return !!clientNonce && unansweredSends.has(clientNonce);
}

/**
 * The one delivery the send hooks cannot see: the answer was lost, and the message is found saved under its
 * nonce. It counts from when it was sent.
 */
export function recordSlowmodeSavedSend(
  channelId: string | null | undefined,
  savedSentAt: string,
  firstAttemptAt: string,
): void {
  const now = Date.now();
  publish(slowmodeFoundLater(current, channelId, Date.parse(savedSentAt), Date.parse(firstAttemptAt), now));
}

/** The line at this moment (the guard on a send or a retry), using the last gap a composer saw. */
export function slowmodeWaitNow(channelId: string | null | undefined, now = Date.now()): string | null {
  if (!channelId) return null;
  const gap = knownGaps.get(channelId);
  if (gap !== undefined) return slowmodeWait(current, channelId, gap, now);
  // Its gap has not been seen: a server refusal still holds until its told time.
  const left = toldLeftMs(current.marks[channelId], now);
  return left > 0 ? slowmodeLine(left) : null;
}

/** Whether a send to the channel is waiting for the server's answer. */
export function useSlowmodePending(channelId: string | null | undefined): boolean {
  return useSyncExternalStore(
    subscribeSlowmode,
    () => !!channelId && (current.pending[channelId] ?? 0) > 0,
    () => false,
  );
}

/**
 * The slow-mode line while the channel is held, `null` when it is not. It reads again each second
 * only while there is a wait (no timer otherwise).
 */
export function useSlowmodeWait(channelId: string | null | undefined, slowmodeSeconds: number): string | null {
  const snapshot = useSyncExternalStore(subscribeSlowmode, slowmodeSnapshot, () => EMPTY_SLOWMODE_STATE);
  const [, tick] = useState(0);
  const channel = channelId ?? null;
  const gap = Number.isFinite(slowmodeSeconds) ? Math.max(0, slowmodeSeconds) : 0;

  // Kept for reads outside a render: a send's guard, and a retry.
  useEffect(() => {
    if (channel !== null) knownGaps.set(channel, gap);
  }, [channel, gap]);

  const now = Date.now();
  const left = channel === null ? 0 : slowmodeLeftMs(snapshot, channel, gap, now);
  const active = left > 0;

  useEffect(() => {
    if (!active) return;
    const timer = setInterval(() => tick((n) => n + 1), 1000);
    return () => clearInterval(timer);
  }, [active]);

  return active ? slowmodeLine(left) : null;
}
