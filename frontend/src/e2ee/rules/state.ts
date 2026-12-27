/**
 * The state itself: a new one, a deep copy, the plain helpers every rule
 * calls, and what is computed from the facts (2.2 and 3.1).
 */
import type { Entry } from './facts';
import {
  cloneChat,
  cloneDraft,
  cloneKeyUse,
  clonePerson,
  clonePoint,
  cloneRemoving,
  chatNew,
  listActive,
  listAppActive,
  personClaimed,
  personNewest,
} from './model';
import {
  MAX_ACTIVE_APPS,
  MAX_ADDING,
  MAX_ENTRIES,
} from './limits';
import {
  bump,
  cloneBoolMap,
  cloneNumberMap,
  mapGet,
  mapSet,
  newStringMap,
  sameValue,
  STATE_VERSION,
  type Action,
  type Chat,
  type Draft,
  type Head,
  type Id,
  type KeyUse,
  type List,
  type Mark,
  type Own,
  type Person,
  type Record,
  type StateData,
  type StoppedBy,
  type Task,
  type Tell,
} from './types';

export function newPerson(): Person {
  return {
    lists: [],
    restarts: 0,
    claims: [],
    claims_over: false,
    contradicted: [],
    wanted: [],
    offered: null,
    too_new: false,
    met: 0,
  };
}

export function newState(user: Id, device: Id, seal: Mark): StateData {
  return {
    v: STATE_VERSION,
    saves: 0,
    next_task: 1,
    contacts: 0,
    own: {
      user,
      device,
      seal,
      status: 'unstarted',
      unreadable: false,
      awaits_note: false,
      left_out: 0,
      starting: null,
      removing: [],
      adding: newStringMap<boolean>(),
      refused: [],
      bad_seals: newStringMap<number>(),
    },
    people: newStringMap<Person>(),
    chats: newStringMap<Chat>(),
    outbox: newStringMap<Draft>(),
    keys: newStringMap<KeyUse>(),
    todo: [],
  };
}

export function personEntry(state: StateData, user: Id): Person {
  const found = mapGet(state.people, user);
  if (found !== undefined) return found;
  const person = newPerson();
  mapSet(state.people, user, person);
  return person;
}

/** There is contact with `user` now: they come first in the order of contact. */
export function meet(state: StateData, user: Id): void {
  const person = personEntry(state, user);
  if (person.met !== 0 && person.met === state.contacts) return;
  state.contacts = bump(state.contacts);
  person.met = state.contacts;
}

export function chatEntry(state: StateData, chat: Id, withId: Id): Chat {
  const found = mapGet(state.chats, chat);
  if (found !== undefined) {
    if (found.with === '') found.with = withId;
    return found;
  }
  const entry = chatNew(withId);
  mapSet(state.chats, chat, entry);
  return entry;
}

export function task(state: StateData, action: Action): void {
  if (state.todo.some((item) => sameValue(item.do, action))) return;
  state.todo.push({ id: state.next_task, do: action });
  state.next_task = bump(state.next_task);
}

export function tell(state: StateData, what: Tell): void {
  task(state, { type: 'tell', what });
}

export function dropTasks(
  state: StateData,
  gone: (action: Action) => boolean,
): void {
  state.todo = state.todo.filter((item) => !gone(item.do));
}

export function mine(state: StateData): List | null {
  const person = mapGet(state.people, state.own.user);
  return person === undefined ? null : personNewest(person);
}

export function claimedMe(state: StateData): boolean {
  const person = mapGet(state.people, state.own.user);
  return person !== undefined && personClaimed(person);
}

export function readableKeys(state: StateData): boolean {
  return state.own.status === 'listed' && !state.own.unreadable;
}

export function vouches(state: StateData): boolean {
  return readableKeys(state) && !claimedMe(state);
}

export function removingFrom(
  state: StateData,
  device: Id,
  generation: number,
): boolean {
  return state.own.removing.some(
    (removing) =>
      removing.device === device && removing.generation === generation,
  );
}

export function isRemoving(state: StateData, device: Id): boolean {
  const list = mine(state);
  return list !== null && removingFrom(state, device, list.generation);
}

export function removingActive(state: StateData): Id[] {
  const list = mine(state);
  const active = list === null ? new Map<string, Entry>() : listActive(list);
  return state.own.removing
    .map((removing) => removing.device)
    .filter((device) => isRemoving(state, device) && active.has(device));
}

export function room(
  state: StateData,
  list: List,
): 'list_full' | 'pick_device_to_remove' | null {
  const active = listActive(list);
  if (list.entries.length + 1 + active.size + 1 > MAX_ENTRIES) {
    return 'list_full';
  }
  let apps = 0;
  for (const entry of active.values()) {
    if (entry.role === 'app') apps++;
  }
  if (apps >= MAX_ACTIVE_APPS || Object.keys(state.own.adding).length >= MAX_ADDING) {
    return 'pick_device_to_remove';
  }
  return null;
}

export function stoppedBy(state: StateData): StoppedBy | null {
  if (state.own.status !== 'stopped') return null;
  const person = mapGet(state.people, state.own.user);
  return person !== undefined && person.claims_over ? 'forked' : 'started_over';
}

export function addedBy(state: StateData, device: Id): Id[] {
  const list = mine(state);
  if (list === null) return [];
  const out: Id[] = [];
  for (const entry of listActive(list).values()) {
    if (entry.by === device && entry.device !== device) {
      out.push(entry.device);
    }
  }
  return out;
}

// What these give out is a copy: changing it changes nothing in the state.

export function own(state: StateData): Own {
  return cloneOwn(state.own);
}

export function chatOf(state: StateData, chat: Id): Chat | null {
  const found = mapGet(state.chats, chat);
  return found === undefined ? null : cloneChat(found);
}

export function personOf(state: StateData, user: Id): Person | null {
  const found = mapGet(state.people, user);
  return found === undefined ? null : clonePerson(found);
}

export function draftOf(state: StateData, message: Id): Draft | null {
  const found = mapGet(state.outbox, message);
  return found === undefined ? null : cloneDraft(found);
}

export function todo(state: StateData): readonly Task[] {
  return state.todo.map(cloneTask);
}

/** Whether a record counts (2.2). */
export function counts(state: StateData, record: Record): boolean {
  switch (record.kind) {
    case 'on':
      return true;
    case 'off': {
      const listed =
        record.user !== state.own.user || state.own.status === 'listed';
      if (!listed) return false;
      const person = mapGet(state.people, record.user);
      if (person === undefined || personClaimed(person)) return false;
      const newest = personNewest(person);
      return (
        newest !== null &&
        newest.generation === record.generation &&
        listAppActive(newest, record.device)
      );
    }
    case 'other':
      return false;
    default:
      return neverRecordKind(record.kind);
  }
}

function neverRecordKind(kind: never): never {
  throw new Error(`unknown record kind ${String(kind)}`);
}

export function cloneTell(what: Tell): Tell {
  switch (what.type) {
    case 'started_over':
      return { type: 'started_over', user: what.user, count: what.count };
    case 'settings_changed':
      return { type: 'settings_changed', chat: what.chat };
    case 'could_not_turn_on':
      return { type: 'could_not_turn_on', chat: what.chat, why: what.why };
    case 'could_not_turn_off':
      return { type: 'could_not_turn_off', chat: what.chat };
    case 'own_devices_questioned':
      return { type: 'own_devices_questioned', by: what.by };
    case 'device_added':
      return { type: 'device_added', device: what.device, by: what.by };
    default:
      return unreachableTell(what);
  }
}

function unreachableTell(what: never): never {
  throw new Error(`unreachable tell ${String(what)}`);
}

export function cloneAction(action: Action): Action {
  switch (action.type) {
    case 'fetch_lists':
      return { type: 'fetch_lists', user: action.user };
    case 'fetch_records':
      return { type: 'fetch_records', chat: action.chat };
    case 'register':
      return { type: 'register', identity: action.identity };
    case 'start_list':
      return {
        type: 'start_list',
        generation: action.generation,
        proof: action.proof,
      };
    case 'new_keys':
      return { type: 'new_keys', keep_old: action.keep_old };
    case 'fetch_note':
      return { type: 'fetch_note' };
    case 'add_entry':
      return { type: 'add_entry', device: action.device };
    case 'write_note':
      return { type: 'write_note', device: action.device };
    case 'seal_history':
      return { type: 'seal_history', device: action.device };
    case 'remove_entry':
      return { type: 'remove_entry', device: action.device };
    case 'hand_back_entries':
      return {
        type: 'hand_back_entries',
        user: action.user,
        head: cloneHeadValue(action.head),
        from: action.from,
      };
    case 'hand_back_list':
      return {
        type: 'hand_back_list',
        head: cloneHeadValue(action.head),
        proof: action.proof,
      };
    case 'hand_back_records':
      return {
        type: 'hand_back_records',
        chat: action.chat,
        from: action.from,
      };
    case 'sign_record':
      return {
        type: 'sign_record',
        chat: action.chat,
        on: action.on,
        after: action.after === null ? null : clonePoint(action.after),
      };
    case 'end_session':
      return { type: 'end_session', device: action.device };
    case 'remove_self':
      return { type: 'remove_self' };
    case 'delete_keys':
      return { type: 'delete_keys' };
    case 'delete_state':
      return { type: 'delete_state' };
    case 'delete_own_seal':
      return { type: 'delete_own_seal', key: action.key };
    case 'tell':
      return { type: 'tell', what: cloneTell(action.what) };
    default:
      return unreachableAction(action);
  }
}

function unreachableAction(action: never): never {
  throw new Error(`unreachable action ${String(action)}`);
}

function cloneHeadValue(head: Head): Head {
  return { generation: head.generation, number: head.number, hash: head.hash };
}

function cloneTask(item: Task): Task {
  return { id: item.id, do: cloneAction(item.do) };
}

function cloneOwn(value: Own): Own {
  return {
    user: value.user,
    device: value.device,
    seal: value.seal,
    status: value.status,
    unreadable: value.unreadable,
    awaits_note: value.awaits_note,
    left_out: value.left_out,
    starting: value.starting,
    removing: value.removing.map(cloneRemoving),
    adding: cloneBoolMap(value.adding),
    refused: [...value.refused],
    bad_seals: cloneNumberMap(value.bad_seals),
  };
}

export function cloneState(state: StateData): StateData {
  const people = newStringMap<Person>();
  for (const key of Object.keys(state.people)) {
    mapSet(people, key, clonePerson(state.people[key]));
  }
  const chats = newStringMap<Chat>();
  for (const key of Object.keys(state.chats)) {
    mapSet(chats, key, cloneChat(state.chats[key]));
  }
  const outbox = newStringMap<Draft>();
  for (const key of Object.keys(state.outbox)) {
    mapSet(outbox, key, cloneDraft(state.outbox[key]));
  }
  const keys = newStringMap<KeyUse>();
  for (const key of Object.keys(state.keys)) {
    mapSet(keys, key, cloneKeyUse(state.keys[key]));
  }
  return {
    v: state.v,
    saves: state.saves,
    next_task: state.next_task,
    contacts: state.contacts,
    own: cloneOwn(state.own),
    people,
    chats,
    outbox,
    keys,
    todo: state.todo.map(cloneTask),
  };
}

