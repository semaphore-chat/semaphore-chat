/** What the screens may read of this browser's device. Nothing secret is in it. */
import type { SendAnswer } from '../chat/outbox';
import type { Answer, DevicesOffer, Point, Seen, Tell } from '../rules';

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

/** A line in a chat: that encryption was turned on or off. */
export interface RecordLine {
  readonly number: number;
  /** `off_ignored`: a device that is no longer in use tried to turn it off. */
  readonly kind: 'on' | 'off' | 'off_ignored';
  readonly user: string;
  readonly device: string;
  /** The server's word, only for placing the line; the order is by `number`. */
  readonly at: string | null;
}

/** What the screens may know of a chat. No text, no key. */
export interface ChatView {
  /** Who this device holds the chat with: a screen for anyone else stops. */
  readonly with: string;
  readonly mode: 'readable' | 'encrypted' | 'asked';
  /** While `asked`: who turned it off, and the record the question is about. */
  readonly asked: { readonly user: string; readonly device: string; readonly record: Point } | null;
  readonly turning: 'on' | 'off' | null;
  /** This device can't tell yet whether the chat is encrypted. */
  readonly finishing: boolean;
  /** What a send from a screen drawn with this view carries. */
  readonly seen: Seen;
  readonly lines: readonly RecordLine[];
  /** How often each of the two started over, where they did. */
  readonly restarts: readonly { readonly user: string; readonly count: number }[];
  readonly nobodyCanRead: boolean;
  /** The records were read since this connection began. */
  readonly checked: boolean;
  /** A list or a record of this chat is from a newer version: nothing is written here. */
  readonly tooNew?: boolean;
  /** Whose devices can be taken as the server has them now, with what a tap has to say back. */
  readonly offers?: readonly DevicesOffer[];
}

/** The answer to a tap: the rules', or how carrying it out went. */
export type TapAnswer =
  | Answer
  | SendAnswer
  | { readonly type: 'done' }
  /** Signing out: older messages are not all sent yet, so the person is asked first. */
  | { readonly type: 'sending_history' }
  /** No: taken, and a list read after it does not name the device. */
  | { readonly type: 'unlisted' }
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
  /** The tab that does the work takes messages with files. Absent from the snapshot of an older version. */
  readonly sendsFiles?: boolean;
  /** The tab that does the work takes reactions. Absent from the snapshot of an older version. */
  readonly reacts?: boolean;
  /** In a follower: what the tab that does the work last said. */
  readonly leader: E2eeSnapshot | null;
  /** Only the chats the state knows. */
  readonly chats: Readonly<Record<string, ChatView>>;
  /** A chat this device knows nothing of may be encrypted all the same. */
  readonly finishingUnknown: boolean;
  /** The number of the stored state: a follower reads the record again when it moves. */
  readonly saves: number;
  /** In a follower: the tab that does the work did not answer; asked again when it can. */
  readonly unanswered: boolean;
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
  chats: {},
  finishingUnknown: false,
  saves: 0,
  unanswered: false,
});
