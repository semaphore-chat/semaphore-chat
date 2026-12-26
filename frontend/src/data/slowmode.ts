/**
 * Slow mode: how long until this person may send in a channel again.
 *
 * The server counts from the reader's last message in the channel, threads included, and refuses an
 * early one with `SLOWMODE` and the time left. This mirrors core's slowmode.rs (`native/crates/semaphore-core/src/commands/slowmode.rs`):
 * the pure functions remember when our own sends were delivered and what a refusal said; a send in
 * flight holds the channel too. The module store is one per signed-in session (cleared on sign-out),
 * and `useSlowmodeWait` reads the line while it counts down, ticking only while there is a wait.
 */
import { useEffect, useState, useSyncExternalStore } from 'react';
import { ErrorCode } from '@semaphore-chat/shared';
import { formatTimeLeft } from '../utils/format';
import type { ChatTarget } from './chat/chatTarget';

/** What is known about one channel's wait. */
export interface SlowmodeMark {
  /** When the newest message sent from here was sent, by this device's clock. */
  sentAt: number | null;
  /** Until when the server said to wait. */
  toldUntil: number | null;
}

export interface SlowmodeState {
  marks: Readonly<Record<string, SlowmodeMark>>;
  /** Channel sends still in flight, by channel id. */
  pending: Readonly<Record<string, number>>;
}

export const EMPTY_SLOWMODE_STATE: SlowmodeState = { marks: {}, pending: {} };

export type SlowmodeTarget =
  | ChatTarget
  | { kind: 'thread'; channelId: string };

/** The channel a send counts against: its own, or a thread's parent's. `null` in a DM. */
export function slowmodeChannelFor(target: SlowmodeTarget | null | undefined): string | null {
  if (!target || target.kind === 'dm') return null;
  return target.channelId;
}

function refusalFields(error: unknown): { errorCode?: string; retryAfterMs?: number } {
  if (!error || typeof error !== 'object') return {};
  const raw = error as { errorCode?: unknown; retryAfterMs?: unknown };
  return {
    ...(typeof raw.errorCode === 'string' ? { errorCode: raw.errorCode } : {}),
    ...(typeof raw.retryAfterMs === 'number' ? { retryAfterMs: raw.retryAfterMs } : {}),
  };
}

/** A delivery: the newest sent time wins, and it replaces an earlier refusal. */
export function slowmodeDelivered(
  state: SlowmodeState,
  channelId: string | null | undefined,
  sentAt: number,
): SlowmodeState {
  if (!channelId) return state;
  const previous = state.marks[channelId];
  const nextSent = previous?.sentAt == null ? sentAt : Math.max(previous.sentAt, sentAt);
  return {
    ...state,
    marks: {
      ...state.marks,
      [channelId]: { sentAt: nextSent, toldUntil: null },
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
  return slowmodeDelivered(state, channelId, clamped);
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
  const previous = state.marks[channelId] ?? { sentAt: null, toldUntil: null };
  return {
    ...state,
    marks: {
      ...state.marks,
      [channelId]: { ...previous, toldUntil: now + Math.max(0, retryAfterMs) },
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

/** Ends a send's hold and records its outcome (delivery or refusal). */
export function slowmodeSendSettled(
  state: SlowmodeState,
  channelId: string | null | undefined,
  result: SlowmodeSendResult,
  now: number,
): SlowmodeState {
  if (!channelId) return state;
  const ended = slowmodeSendEnded(state, channelId);
  return result.success
    ? slowmodeDelivered(ended, channelId, now)
    : slowmodeRefused(ended, channelId, result.error, now);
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
  const afterSend = mark?.sentAt == null ? 0 : Math.max(0, mark.sentAt + gap - now);
  // Capped: the limit may have been lowered since the server said.
  const told = mark?.toldUntil == null ? 0 : Math.min(Math.max(0, mark.toldUntil - now), gap);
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
// The signed-in session's store

let current: SlowmodeState = EMPTY_SLOWMODE_STATE;
const listeners = new Set<() => void>();
const knownGaps = new Map<string, number>();
const recordedResults = new WeakSet<object>();

function publish(next: SlowmodeState): void {
  if (next === current) return;
  current = next;
  listeners.forEach((listener) => listener());
}

export function subscribeSlowmode(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function slowmodeSnapshot(): SlowmodeState {
  return current;
}

/** Clear the session's slow-mode waits (sign-out, and the sandbox between stories). */
export function clearSlowmode(): void {
  knownGaps.clear();
  publish(EMPTY_SLOWMODE_STATE);
}

/** The composer sees the channel's gap: remember it for sends outside a mounted composer (a retry). */
export function rememberSlowmodeGap(channelId: string, slowmodeSeconds: number): void {
  knownGaps.set(channelId, Number.isFinite(slowmodeSeconds) ? Math.max(0, slowmodeSeconds) : 0);
}

function recordDelivered(channelId: string | null | undefined, sentAt: number): void {
  if (!channelId) return;
  publish(slowmodeDelivered(current, channelId, sentAt));
}

function recordRefused(channelId: string | null | undefined, error: unknown, now: number): void {
  if (!channelId) return;
  publish(slowmodeRefused(current, channelId, error, now));
}

export function beginSlowmodeSend(channelId: string | null | undefined): void {
  if (!channelId) return;
  publish(slowmodeSendStarted(current, channelId));
}

export function endSlowmodeSend(channelId: string | null | undefined): void {
  if (!channelId) return;
  publish(slowmodeSendEnded(current, channelId));
}

/** Records a send result once per result object, whichever send layer sees it first. */
export function recordSlowmodeResult(
  channelId: string | null | undefined,
  result: SlowmodeSendResult | null | undefined,
  now = Date.now(),
): void {
  if (!channelId || !result || typeof result !== 'object') return;
  if (recordedResults.has(result)) return;
  recordedResults.add(result);
  if (result.success) recordDelivered(channelId, now);
  else recordRefused(channelId, result.error, now);
}

/** Ends a send's hold and records its result once. */
export function finishSlowmodeSend(
  channelId: string | null | undefined,
  result: SlowmodeSendResult,
  now = Date.now(),
): void {
  endSlowmodeSend(channelId);
  recordSlowmodeResult(channelId, result, now);
}

/** Marks an outcome already recorded from its send result, so a wrapper does not record it twice. */
export function markSlowmodeRecorded(outcome: object): void {
  recordedResults.add(outcome);
}

export interface SlowmodeThreadOutcome {
  clear: boolean;
  error?: string;
  retryAfterMs?: number;
}

/** A thread reply's outcome, for a wrapper that also covers mocked sends: recorded once, delivered or refused. */
export function recordSlowmodeThreadOutcome(
  channelId: string | null | undefined,
  outcome: SlowmodeThreadOutcome,
  now = Date.now(),
): void {
  if (!channelId || recordedResults.has(outcome)) return;
  recordedResults.add(outcome);
  if (outcome.retryAfterMs !== undefined) {
    recordRefused(channelId, { errorCode: ErrorCode.SLOWMODE, retryAfterMs: outcome.retryAfterMs }, now);
  } else if (outcome.clear && !outcome.error) {
    recordDelivered(channelId, now);
  }
}

/** The line now for a channel outside a composer (a retry's guard), using the last gap the composer saw. */
export function slowmodeWaitNow(channelId: string | null | undefined, now = Date.now()): string | null {
  if (!channelId) return null;
  const gap = knownGaps.get(channelId);
  if (gap !== undefined) return slowmodeWait(current, channelId, gap, now);
  // Its gap has not been seen: a server refusal still holds until its told time.
  const toldUntil = current.marks[channelId]?.toldUntil;
  const left = toldUntil == null ? 0 : Math.max(0, toldUntil - now);
  return left > 0 ? slowmodeLine(left) : null;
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

  useEffect(() => {
    if (channel !== null) rememberSlowmodeGap(channel, gap);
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
