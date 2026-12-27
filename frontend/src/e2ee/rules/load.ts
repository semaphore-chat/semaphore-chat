/**
 * Reading a saved state: only the version and the shapes this build knows,
 * with numbers no larger than MAX_NUMBER. The fields are copied into the
 * plain state; a bad value is damaged, and a later version is too new.
 */
import type { Entry, EntryKind, Role } from './facts';
import {
  mapSet,
  newStringMap,
  MAX_NUMBER,
  STATE_VERSION,
  type Action,
  type Chat,
  type Claim,
  type Draft,
  type Head,
  type KeyUse,
  type List,
  type Own,
  type Person,
  type Point,
  type Record,
  type Removing,
  type Rest,
  type StateData,
  type Status,
  type Task,
  type Tell,
  type Turning,
} from './types';
import { makeHandle, type State } from './handle';

export type LoadError = 'tooNew' | 'damaged';

export type LoadResult =
  | { readonly ok: true; readonly state: State }
  | { readonly ok: false; readonly error: LoadError };

type DataResult =
  | { readonly ok: true; readonly data: StateData }
  | { readonly ok: false; readonly error: LoadError };

const DAMAGED = Symbol('damaged');

type UnknownObject = { [key: string]: unknown };

function damaged(): never {
  throw DAMAGED;
}

function objectOf(value: unknown): UnknownObject {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) {
    damaged();
  }
  return value as UnknownObject;
}

function field(object: UnknownObject, key: string): unknown {
  if (!Object.prototype.hasOwnProperty.call(object, key)) damaged();
  return object[key];
}

function parseString(value: unknown): string {
  if (typeof value !== 'string') damaged();
  return value;
}

function parseBool(value: unknown): boolean {
  if (typeof value !== 'boolean') damaged();
  return value;
}

function parseNumber(value: unknown): number {
  if (
    typeof value !== 'number' ||
    !Number.isInteger(value) ||
    value < 0 ||
    value > MAX_NUMBER
  ) {
    damaged();
  }
  return value === 0 ? 0 : value;
}

function parseEnum<T extends string>(
  value: unknown,
  values: readonly T[],
): T {
  if (typeof value !== 'string' || !values.includes(value as T)) damaged();
  return value as T;
}

function parseNullable<T>(
  value: unknown,
  parse: (raw: unknown) => T,
): T | null {
  return value === null ? null : parse(value);
}

function parseArray<T>(
  value: unknown,
  parse: (raw: unknown) => T,
): T[] {
  if (!Array.isArray(value)) damaged();
  return value.map(parse);
}

function parseMap<T>(
  value: unknown,
  parse: (raw: unknown) => T,
): { [key: string]: T } {
  const object = objectOf(value);
  const out = newStringMap<T>();
  for (const key of Object.keys(object)) {
    mapSet(out, key, parse(object[key]));
  }
  return out;
}

const STATUSES: readonly Status[] = [
  'unstarted',
  'waiting',
  'listed',
  'stopped',
  'removed',
];
const RECORD_KINDS: readonly ('on' | 'off' | 'other')[] = [
  'on',
  'off',
  'other',
];
const RESTS: readonly Rest[] = ['unchecked', 'too_new'];
const ENTRY_KINDS: readonly EntryKind[] = [
  'first',
  'add',
  'remove',
  'new_seal_key',
];
const ROLES: readonly Role[] = ['app', 'recovery'];

function parseHead(value: unknown): Head {
  const object = objectOf(value);
  return {
    generation: parseNumber(field(object, 'generation')),
    number: parseNumber(field(object, 'number')),
    hash: parseString(field(object, 'hash')),
  };
}

function parsePoint(value: unknown): Point {
  const object = objectOf(value);
  return {
    number: parseNumber(field(object, 'number')),
    hash: parseString(field(object, 'hash')),
  };
}

function parseEntry(value: unknown): Entry {
  const object = objectOf(value);
  return {
    hash: parseString(field(object, 'hash')),
    kind: parseEnum(field(object, 'kind'), ENTRY_KINDS),
    role: parseEnum(field(object, 'role'), ROLES),
    device: parseString(field(object, 'device')),
    seal: parseString(field(object, 'seal')),
    by: parseString(field(object, 'by')),
  };
}

function parseList(value: unknown): List {
  const object = objectOf(value);
  return {
    generation: parseNumber(field(object, 'generation')),
    entries: parseArray(field(object, 'entries'), parseEntry),
  };
}

function parseClaim(value: unknown): Claim {
  const object = objectOf(value);
  return {
    head: parseHead(field(object, 'head')),
    by: parseString(field(object, 'by')),
  };
}

function parsePerson(value: unknown): Person {
  const object = objectOf(value);
  return {
    lists: parseArray(field(object, 'lists'), parseList),
    restarts: parseNumber(field(object, 'restarts')),
    claims: parseArray(field(object, 'claims'), parseClaim),
    claims_over: parseBool(field(object, 'claims_over')),
    contradicted: parseArray(field(object, 'contradicted'), parseClaim),
    wanted: parseArray(field(object, 'wanted'), parseHead),
    offered: parseNullable(field(object, 'offered'), parseList),
    too_new: parseBool(field(object, 'too_new')),
    met: parseNumber(field(object, 'met')),
  };
}

function parseRemoving(value: unknown): Removing {
  const object = objectOf(value);
  return {
    device: parseString(field(object, 'device')),
    generation: parseNumber(field(object, 'generation')),
  };
}

function parseOwn(value: unknown): Own {
  const object = objectOf(value);
  return {
    user: parseString(field(object, 'user')),
    device: parseString(field(object, 'device')),
    seal: parseString(field(object, 'seal')),
    status: parseEnum(field(object, 'status'), STATUSES),
    unreadable: parseBool(field(object, 'unreadable')),
    awaits_note: parseBool(field(object, 'awaits_note')),
    left_out: parseNumber(field(object, 'left_out')),
    starting: parseNullable(field(object, 'starting'), parseNumber),
    removing: parseArray(field(object, 'removing'), parseRemoving),
    adding: parseMap(field(object, 'adding'), parseBool),
    // A state without it reads as none
    refused: Object.prototype.hasOwnProperty.call(object, 'refused')
      ? parseArray(object.refused, parseString)
      : [],
    bad_seals: parseMap(field(object, 'bad_seals'), parseNumber),
  };
}

function parseRecord(value: unknown): Record {
  const object = objectOf(value);
  return {
    number: parseNumber(field(object, 'number')),
    hash: parseString(field(object, 'hash')),
    kind: parseEnum(field(object, 'kind'), RECORD_KINDS),
    user: parseString(field(object, 'user')),
    device: parseString(field(object, 'device')),
    generation: parseNumber(field(object, 'generation')),
    bytes: parseString(field(object, 'bytes')),
  };
}

function parseTurning(value: unknown): Turning {
  const object = objectOf(value);
  return {
    on: parseBool(field(object, 'on')),
    after: parseNullable(field(object, 'after'), parsePoint),
    instead: parseBool(field(object, 'instead')),
  };
}

function parseChat(value: unknown): Chat {
  const object = objectOf(value);
  return {
    with: parseString(field(object, 'with')),
    records: parseArray(field(object, 'records'), parseRecord),
    named: parseNullable(field(object, 'named'), parsePoint),
    was_on: parseBool(field(object, 'was_on')),
    let_go: parseBool(field(object, 'let_go')),
    rest: parseNullable(field(object, 'rest'), (raw) =>
      parseEnum(raw, RESTS),
    ),
    turning: parseNullable(field(object, 'turning'), parseTurning),
  };
}

function parseDraft(value: unknown): Draft {
  const object = objectOf(value);
  return {
    chat: parseString(field(object, 'chat')),
    encrypted: parseBool(field(object, 'encrypted')),
    seen: parseMap(field(object, 'seen'), parseNumber),
    rounds: parseNumber(field(object, 'rounds')),
  };
}

function parseKeyUse(value: unknown): KeyUse {
  const object = objectOf(value);
  return {
    key: parseString(field(object, 'key')),
    record: parsePoint(field(object, 'record')),
    heads: parseMap(field(object, 'heads'), parseHead),
    uses: parseNumber(field(object, 'uses')),
    made_at: parseNumber(field(object, 'made_at')),
    stale: parseBool(field(object, 'stale')),
  };
}

function parseTell(value: unknown): Tell {
  const object = objectOf(value);
  const type = parseString(field(object, 'type'));
  switch (type) {
    case 'started_over':
      return {
        type: 'started_over',
        user: parseString(field(object, 'user')),
        count: parseNumber(field(object, 'count')),
      };
    case 'settings_changed':
      return {
        type: 'settings_changed',
        chat: parseString(field(object, 'chat')),
      };
    case 'could_not_turn_on':
      return {
        type: 'could_not_turn_on',
        chat: parseString(field(object, 'chat')),
        why: parseString(field(object, 'why')),
      };
    case 'could_not_turn_off':
      return {
        type: 'could_not_turn_off',
        chat: parseString(field(object, 'chat')),
      };
    case 'own_devices_questioned':
      return {
        type: 'own_devices_questioned',
        by: parseString(field(object, 'by')),
      };
    case 'device_added':
      return {
        type: 'device_added',
        device: parseString(field(object, 'device')),
        by: parseString(field(object, 'by')),
      };
    default:
      return damaged();
  }
}

function parseAction(value: unknown): Action {
  const object = objectOf(value);
  const type = parseString(field(object, 'type'));
  switch (type) {
    case 'fetch_lists':
      return { type: 'fetch_lists', user: parseString(field(object, 'user')) };
    case 'fetch_records':
      return {
        type: 'fetch_records',
        chat: parseString(field(object, 'chat')),
      };
    case 'register':
      return {
        type: 'register',
        identity: parseNullable(field(object, 'identity'), parseString),
      };
    case 'start_list':
      return {
        type: 'start_list',
        generation: parseNumber(field(object, 'generation')),
        proof: parseBool(field(object, 'proof')),
      };
    case 'new_keys':
      return {
        type: 'new_keys',
        keep_old: parseBool(field(object, 'keep_old')),
      };
    case 'fetch_note':
      return { type: 'fetch_note' };
    case 'add_entry':
      return {
        type: 'add_entry',
        device: parseString(field(object, 'device')),
      };
    case 'write_note':
      return {
        type: 'write_note',
        device: parseString(field(object, 'device')),
      };
    case 'seal_history':
      return {
        type: 'seal_history',
        device: parseString(field(object, 'device')),
      };
    case 'remove_entry':
      return {
        type: 'remove_entry',
        device: parseString(field(object, 'device')),
      };
    case 'hand_back_entries':
      return {
        type: 'hand_back_entries',
        user: parseString(field(object, 'user')),
        head: parseHead(field(object, 'head')),
        from: parseNumber(field(object, 'from')),
      };
    case 'hand_back_list':
      return {
        type: 'hand_back_list',
        head: parseHead(field(object, 'head')),
        proof: parseBool(field(object, 'proof')),
      };
    case 'hand_back_records':
      return {
        type: 'hand_back_records',
        chat: parseString(field(object, 'chat')),
        from: parseNumber(field(object, 'from')),
      };
    case 'sign_record':
      return {
        type: 'sign_record',
        chat: parseString(field(object, 'chat')),
        on: parseBool(field(object, 'on')),
        after: parseNullable(field(object, 'after'), parsePoint),
      };
    case 'end_session':
      return {
        type: 'end_session',
        device: parseString(field(object, 'device')),
      };
    case 'remove_self':
      return { type: 'remove_self' };
    case 'delete_keys':
      return { type: 'delete_keys' };
    case 'delete_state':
      return { type: 'delete_state' };
    case 'delete_own_seal':
      return {
        type: 'delete_own_seal',
        key: parseString(field(object, 'key')),
      };
    case 'tell':
      return { type: 'tell', what: parseTell(field(object, 'what')) };
    default:
      return damaged();
  }
}

function parseTask(value: unknown): Task {
  const object = objectOf(value);
  return {
    id: parseNumber(field(object, 'id')),
    do: parseAction(field(object, 'do')),
  };
}

function parseState(value: UnknownObject): StateData {
  return {
    v: parseNumber(field(value, 'v')),
    saves: parseNumber(field(value, 'saves')),
    next_task: parseNumber(field(value, 'next_task')),
    contacts: parseNumber(field(value, 'contacts')),
    own: parseOwn(field(value, 'own')),
    people: parseMap(field(value, 'people'), parsePerson) as {
      [key: string]: Person;
    },
    chats: parseMap(field(value, 'chats'), parseChat),
    outbox: parseMap(field(value, 'outbox'), parseDraft),
    keys: parseMap(field(value, 'keys'), parseKeyUse),
    todo: parseArray(field(value, 'todo'), parseTask),
  };
}

function numbersFit(value: unknown): boolean {
  if (typeof value === 'number') {
    return (
      Number.isInteger(value) && value >= 0 && value <= MAX_NUMBER
    );
  }
  if (Array.isArray(value)) return value.every(numbersFit);
  if (typeof value === 'object' && value !== null) {
    const object = value as UnknownObject;
    return Object.keys(object).every((key) => numbersFit(object[key]));
  }
  return true;
}

/** A state of the version before, with the fields it has no trace of. */
function upgraded(root: UnknownObject): UnknownObject {
  const own = objectOf(field(root, 'own'));
  const people = objectOf(field(root, 'people'));
  const met = newStringMap<unknown>();
  for (const key of Object.keys(people)) {
    mapSet(met, key, { ...objectOf(people[key]), met: 0 });
  }
  return {
    ...root,
    v: STATE_VERSION,
    contacts: 0,
    own: { ...own, left_out: 0 },
    people: met,
  };
}

export function load(value: unknown): LoadResult {
  const result = loadData(value);
  return result.ok ? { ok: true, state: makeHandle(result.data) } : result;
}

export function loadData(value: unknown): DataResult {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) {
    return { ok: false, error: 'damaged' };
  }
  const root = value as UnknownObject;
  const version = Object.prototype.hasOwnProperty.call(root, 'v')
    ? root.v
    : undefined;
  if (
    typeof version === 'number' &&
    Number.isInteger(version) &&
    version >= 0 &&
    version < 18446744073709551616
  ) {
    if (version > STATE_VERSION) return { ok: false, error: 'tooNew' };
    if (version !== STATE_VERSION && version !== STATE_VERSION - 1) {
      return { ok: false, error: 'damaged' };
    }
  } else {
    return { ok: false, error: 'damaged' };
  }
  if (!numbersFit(root)) return { ok: false, error: 'damaged' };
  try {
    const current = version === STATE_VERSION ? root : upgraded(root);
    return { ok: true, data: parseState(current) };
  } catch (error) {
    if (error === DAMAGED) return { ok: false, error: 'damaged' };
    throw error;
  }
}
