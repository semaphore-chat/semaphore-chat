/** What the screens may read of this browser's device. Nothing secret is in it. */
import type { Answer, Tell } from '../rules';

export type E2eePhase =
  /** The engine does not run: the server has encrypted chats off, or nobody is signed in. */
  | 'off'
  | 'starting'
  /** For a yes on another device. */
  | 'waiting'
  | 'listed'
  /** See `why`. */
  | 'stopped'
  /** The store of this browser can't be used; see `why`. No keys are made. */
  | 'unreadable'
  /** Another tab does the work; see `leader`. */
  | 'follower';

export type E2eeWhy =
  | 'started_over'
  | 'forked'
  | 'removed'
  | 'no_web_locks'
  | 'damaged'
  | 'too_new'
  | 'unreadable';

export interface E2eeDevice {
  readonly id: string;
  readonly role: 'app' | 'recovery';
  readonly thisDevice: boolean;
  readonly addedBy: string;
  readonly removing: boolean;
  /** Older messages are on their way to it. */
  readonly sendingHistory: boolean;
  /** The session this device is signed in with, for its name; null if none. */
  readonly sessionId: string | null;
}

export interface E2eeWaiting {
  readonly id: string;
  /** `full`: another device has to go first; `doubt`: my own devices don't agree. */
  readonly ask: 'ask' | 'doubt' | 'full';
  readonly lastUsedAt: string | null;
  readonly sessionId: string | null;
  /** The consent the question is about: a yes is for this one only. A public signature. */
  readonly consent: string;
}

export interface E2eeTell {
  readonly id: number;
  readonly what: Tell;
}

/** The answer to a tap: the rules', or how carrying it out went. */
export type TapAnswer =
  | Answer
  | { readonly type: 'done' }
  /** Signing out: older messages are not all sent yet, so the person is asked first. */
  | { readonly type: 'sending_history' }
  /** The keys the person chose to delete could not be deleted. */
  | { readonly type: 'keys_kept' }
  /** The server said no, or did not answer (`status` null). */
  | { readonly type: 'refused'; readonly status: number | null; readonly code: string | null };

export interface E2eeSnapshot {
  readonly phase: E2eePhase;
  readonly why: E2eeWhy | null;
  readonly deviceId: string | null;
  readonly devices: readonly E2eeDevice[];
  readonly waiting: readonly E2eeWaiting[];
  readonly tells: readonly E2eeTell[];
  /** New keys are made and the new list is not stored yet. */
  readonly startingOver: boolean;
  /** Whether the browser promised to keep the keys; null while unknown. */
  readonly lastingStorage: boolean | null;
  /** In a follower: what the tab that does the work last said. */
  readonly leader: E2eeSnapshot | null;
}

export const OFF_SNAPSHOT: E2eeSnapshot = Object.freeze({
  phase: 'off',
  why: null,
  deviceId: null,
  devices: [],
  waiting: [],
  tells: [],
  startingOver: false,
  lastingStorage: null,
  leader: null,
});
