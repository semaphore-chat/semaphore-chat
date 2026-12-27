/**
 * The plain JSON shapes the rules save and take, the helpers that keep them
 * safe when a key is an id somebody else chose, and the events and answers.
 */
import type {
  ConsentFact,
  Entry,
  HeaderFact,
  ListFact,
  NoteFact,
  RecordFact,
} from './facts';
import type { Seen } from './outgoing';

/** A user, device, chat or message id, as it is written in JSON. */
export type Id = string;

/** A hash or public key, as it is written in JSON. */
export type Mark = string;

/** The form the state is saved in. Raised when a saved state would be read wrongly. */
export const STATE_VERSION = 3;

/** The largest number in a saved state: what every implementation can hold exactly. */
export const MAX_NUMBER = 9007199254740991;

/** The most often a bad seal of one key is deleted to be made again. */
export const BAD_SEAL_TRIES = 3;

/** A map with keys from other people: always made with a null prototype. */
export type StringMap<T> = { [key: string]: T };

export function newStringMap<T>(): StringMap<T> {
  return Object.create(null) as StringMap<T>;
}

export function mapGet<T>(map: StringMap<T>, key: string): T | undefined {
  return Object.prototype.hasOwnProperty.call(map, key) ? map[key] : undefined;
}

export function mapHas(map: StringMap<unknown>, key: string): boolean {
  return Object.prototype.hasOwnProperty.call(map, key);
}

export function mapSet<T>(map: StringMap<T>, key: string, value: T): void {
  Object.defineProperty(map, key, {
    value,
    writable: true,
    enumerable: true,
    configurable: true,
  });
}

export function mapDelete<T>(map: StringMap<T>, key: string): void {
  if (Object.prototype.hasOwnProperty.call(map, key)) {
    delete map[key];
  }
}

export function compareCodePoints(a: string, b: string): number {
  let i = 0;
  let j = 0;
  while (i < a.length && j < b.length) {
    const ac = a.codePointAt(i) ?? 0;
    const bc = b.codePointAt(j) ?? 0;
    if (ac !== bc) return ac < bc ? -1 : 1;
    i += ac > 0xffff ? 2 : 1;
    j += bc > 0xffff ? 2 : 1;
  }
  if (i < a.length) return 1;
  if (j < b.length) return -1;
  return 0;
}

export function mapKeysSorted<T>(map: StringMap<T>): string[] {
  return Object.keys(map).sort(compareCodePoints);
}

export function mapSize(map: StringMap<unknown>): number {
  return Object.keys(map).length;
}

export function cloneNumberMap(map: StringMap<number>): StringMap<number> {
  const out = newStringMap<number>();
  for (const key of Object.keys(map)) mapSet(out, key, map[key]);
  return out;
}

export function cloneBoolMap(map: StringMap<boolean>): StringMap<boolean> {
  const out = newStringMap<boolean>();
  for (const key of Object.keys(map)) mapSet(out, key, map[key]);
  return out;
}

export function sameValue(a: unknown, b: unknown): boolean {
  if (a === b) return true;
  if (typeof a !== 'object' || a === null || typeof b !== 'object' || b === null) {
    return false;
  }
  if (Array.isArray(a) || Array.isArray(b)) {
    if (!Array.isArray(a) || !Array.isArray(b) || a.length !== b.length) return false;
    for (let i = 0; i < a.length; i++) {
      if (!sameValue(a[i], b[i])) return false;
    }
    return true;
  }
  const left = a as { [key: string]: unknown };
  const right = b as { [key: string]: unknown };
  const keys = Object.keys(left);
  if (keys.length !== Object.keys(right).length) return false;
  for (const key of keys) {
    if (!Object.prototype.hasOwnProperty.call(right, key)) return false;
    if (!sameValue(left[key], right[key])) return false;
  }
  return true;
}

export function bump(number: number): number {
  return Math.min(number + 1, MAX_NUMBER);
}

export type Status = 'unstarted' | 'waiting' | 'listed' | 'stopped' | 'removed';

export interface Own {
  user: Id;
  device: Id;
  seal: Mark;
  status: Status;
  unreadable: boolean;
  awaits_note: boolean;
  /** How many chats the note this device took did not fit. */
  left_out: number;
  starting: number | null;
  removing: Removing[];
  adding: StringMap<boolean>;
  /**
   * Devices this person said no to, the oldest first. One that an accepted list of mine names as
   * active is removed, until the list shows that, a yes is given here or the list is started over
   * without it.
   */
  refused: Id[];
  bad_seals: StringMap<number>;
}

export interface Removing {
  device: Id;
  generation: number;
}

export type StoppedBy = 'started_over' | 'forked';

export interface List {
  generation: number;
  entries: Entry[];
}

export interface Head {
  generation: number;
  number: number;
  hash: Mark;
}

export interface Claim {
  head: Head;
  by: Id;
}

export interface Person {
  lists: List[];
  restarts: number;
  claims: Claim[];
  claims_over: boolean;
  contradicted: Claim[];
  wanted: Head[];
  offered: List | null;
  too_new: boolean;
  /** When there was last contact: the higher, the later. 0 for never. */
  met: number;
}

export type RecordKind = 'on' | 'off' | 'other';

export interface Record {
  number: number;
  hash: Mark;
  kind: RecordKind;
  user: Id;
  device: Id;
  generation: number;
  bytes: string;
}

export interface Point {
  number: number;
  hash: Mark;
}

export type Rest = 'unchecked' | 'too_new';

export interface Turning {
  on: boolean;
  after: Point | null;
  instead: boolean;
}

export interface Chat {
  with: Id;
  records: Record[];
  named: Point | null;
  was_on: boolean;
  let_go: boolean;
  rest: Rest | null;
  turning: Turning | null;
}

export interface Draft {
  chat: Id;
  encrypted: boolean;
  seen: StringMap<number>;
  rounds: number;
}

export interface KeyUse {
  key: Mark;
  record: Point;
  heads: StringMap<Head>;
  uses: number;
  made_at: number;
  stale: boolean;
}

export type Tell =
  | { readonly type: 'started_over'; readonly user: Id; readonly count: number }
  | { readonly type: 'settings_changed'; readonly chat: Id }
  | {
      readonly type: 'could_not_turn_on';
      readonly chat: Id;
      readonly why: string;
    }
  | { readonly type: 'could_not_turn_off'; readonly chat: Id }
  | { readonly type: 'own_devices_questioned'; readonly by: Id }
  | {
      readonly type: 'device_added';
      readonly device: Id;
      readonly by: Id;
    };

export type Action =
  | { readonly type: 'fetch_lists'; readonly user: Id }
  | { readonly type: 'fetch_records'; readonly chat: Id }
  | { readonly type: 'register'; readonly identity: Mark | null }
  | {
      readonly type: 'start_list';
      readonly generation: number;
      readonly proof: boolean;
    }
  | { readonly type: 'new_keys'; readonly keep_old: boolean }
  | { readonly type: 'fetch_note' }
  | { readonly type: 'add_entry'; readonly device: Id }
  | { readonly type: 'write_note'; readonly device: Id }
  | { readonly type: 'seal_history'; readonly device: Id }
  | { readonly type: 'remove_entry'; readonly device: Id }
  | {
      readonly type: 'hand_back_entries';
      readonly user: Id;
      readonly head: Head;
      readonly from: number;
    }
  | {
      readonly type: 'hand_back_list';
      readonly head: Head;
      readonly proof: boolean;
    }
  | {
      readonly type: 'hand_back_records';
      readonly chat: Id;
      readonly from: number;
    }
  | {
      readonly type: 'sign_record';
      readonly chat: Id;
      readonly on: boolean;
      readonly after: Point | null;
    }
  | { readonly type: 'end_session'; readonly device: Id }
  | { readonly type: 'remove_self' }
  | { readonly type: 'delete_keys' }
  | { readonly type: 'delete_state' }
  | { readonly type: 'delete_own_seal'; readonly key: Mark }
  | { readonly type: 'tell'; readonly what: Tell };

export interface Task {
  id: number;
  do: Action;
}

/** The open shape of a state. Only the rules see it: see handle.ts. */
export interface StateData {
  v: number;
  saves: number;
  next_task: number;
  /** The highest `met` given out. */
  contacts: number;
  own: Own;
  people: StringMap<Person>;
  chats: StringMap<Chat>;
  outbox: StringMap<Draft>;
  keys: StringMap<KeyUse>;
  todo: Task[];
}

export function actionRank(action: Action): number {
  switch (action.type) {
    case 'remove_self':
      return 0;
    case 'delete_keys':
      return 1;
    case 'end_session':
      return 2;
    case 'delete_state':
      return 3;
    case 'new_keys':
      return 4;
    case 'start_list':
      return 5;
    case 'register':
      return 6;
    case 'fetch_note':
      return 7;
    case 'hand_back_list':
      return 8;
    case 'hand_back_entries':
      return 9;
    case 'fetch_lists':
      return 10;
    case 'remove_entry':
      return 11;
    case 'hand_back_records':
      return 12;
    case 'fetch_records':
      return 13;
    case 'sign_record':
      return 14;
    case 'add_entry':
      return 15;
    case 'write_note':
      return 16;
    case 'seal_history':
      return 17;
    case 'delete_own_seal':
      return 18;
    case 'tell':
      return 19;
    default:
      return unreachable(action);
  }
}

export function actionLeaving(action: Action): boolean {
  return actionRank(action) <= 3;
}

export function unreachable(value: never): never {
  throw new Error(`unreachable ${String(value)}`);
}

export type Refusal = 'stale' | 'encrypted';

/** Something that happened. A network error is not an event: the task stays. */
export type Event =
  | {
      readonly type: 'lists';
      readonly user: Id;
      readonly lists: readonly ListFact[];
      readonly now: number;
      readonly clock: number;
    }
  | { readonly type: 'bad_list'; readonly user: Id; readonly too_new: boolean }
  | { readonly type: 'header'; readonly header: HeaderFact }
  | { readonly type: 'note'; readonly note: NoteFact }
  | {
      readonly type: 'records';
      readonly chat: Id;
      readonly with: Id;
      readonly chain: readonly RecordFact[];
      readonly rest: Rest | null;
    }
  | {
      readonly type: 'tap_turn';
      readonly chat: Id;
      readonly with: Id;
      readonly on: boolean;
    }
  | { readonly type: 'tap_cancel_turn'; readonly chat: Id; readonly with: Id }
  | {
      readonly type: 'tap_write_readable';
      readonly chat: Id;
      readonly with: Id;
      readonly record: Point | null;
    }
  | { readonly type: 'keys'; readonly device: Id; readonly seal: Mark }
  | { readonly type: 'keys_readable'; readonly readable: boolean }
  | {
      readonly type: 'tap_yes';
      readonly device: Id;
      readonly consent_for: ConsentFact;
      readonly history: boolean;
    }
  | { readonly type: 'tap_no'; readonly device: Id }
  | { readonly type: 'tap_remove'; readonly device: Id }
  | { readonly type: 'tap_send_history'; readonly device: Id }
  | { readonly type: 'tap_sign_out' }
  | { readonly type: 'tap_sign_out_keep' }
  | { readonly type: 'tap_sign_out_delete' }
  | { readonly type: 'tap_that_was_me' }
  /** Give up a start-over whose list the server has not shown. */
  | { readonly type: 'cancel_start_over' }
  | {
      readonly type: 'tap_start_over';
      readonly proven: boolean;
      readonly sealed: boolean;
      readonly now: number;
      readonly clock: number;
    }
  | {
      readonly type: 'tap_make_recovery';
      readonly device: Id;
      readonly native: boolean;
    }
  | {
      readonly type: 'recovery';
      readonly device: Id;
      readonly consent_for: ConsentFact;
    }
  | { readonly type: 'bad_seal'; readonly key: Mark }
  | { readonly type: 'did'; readonly id: number }
  | { readonly type: 'failed'; readonly id: number; readonly why: string }
  | {
      readonly type: 'write';
      readonly message: Id;
      readonly chat: Id;
      readonly with: Id;
      readonly seen: Seen;
    }
  | { readonly type: 'tap_send'; readonly message: Id; readonly seen: Seen }
  | { readonly type: 'tap_retry'; readonly message: Id }
  | {
      readonly type: 'tap_use_server_devices';
      readonly user: Id;
      readonly head: Head | null;
      readonly claims: readonly Head[];
      readonly claims_over: boolean;
      readonly offered: Head | null;
      readonly message: Id | null;
    }
  | { readonly type: 'refused'; readonly message: Id; readonly why: Refusal }
  | { readonly type: 'done'; readonly message: Id };

/** The immediate answer to a tap. Not saved: the tap can be done again. */
export type Answer =
  | { readonly type: 'none' }
  | { readonly type: 'stale' }
  /** The chat is held with somebody else than the one named: nothing changed. */
  | { readonly type: 'other_person' }
  | { readonly type: 'last_device' }
  | { readonly type: 'sign_out' }
  | { readonly type: 'session_only' }
  | { readonly type: 'doubt' }
  | { readonly type: 'list_full' }
  | { readonly type: 'pick_device_to_remove' }
  | { readonly type: 'needs_proof'; readonly warn: boolean }
  | { readonly type: 'no_next_generation' }
  | { readonly type: 'clock_wrong' }
  | { readonly type: 'recovery_needs_app' }
  | { readonly type: 'recovery_replaced' }
  | {
      readonly type: 'add_recovery';
      readonly old: Id | null;
      readonly new: Id;
    }
  | { readonly type: 'use_recovery'; readonly add: boolean };
