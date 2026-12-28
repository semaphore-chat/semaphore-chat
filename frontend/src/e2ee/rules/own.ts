/**
 * This device: where its own list leaves it (2.4, "Stand" and "Stop"), its
 * taps and leaving (2.7), and the handover note (2.5).
 */
import type { ConsentFact, Entry, Note, NoteFact } from './facts';
import {
  chatEntry,
  claimedMe,
  dropTasks,
  isRemoving,
  mine,
  personEntry,
  readableKeys,
  removingFrom,
  room,
  task,
  tell,
  vouches,
} from './state';
import { modeOf } from './chat';
import { namedRecord } from './header';
import { claim, contradiction, olderNamed } from './person';
import {
  cloneHead,
  clonePoint,
  cloneRemoving,
  headAfter,
  listActive,
  listContains,
  listHead,
  listNames,
  personNewest,
  recordPoint,
} from './model';
import { MAX_BAD_KEYS, MAX_LISTS, MAX_REFUSED, MAX_REMOVING } from './limits';
import {
  BAD_SEAL_TRIES,
  bump,
  compareCodePoints,
  mapDelete,
  mapGet,
  mapSet,
  mapSize,
  newStringMap,
  sameValue,
  type Action,
  type Answer,
  type Head,
  type Id,
  type KeyUse,
  type List,
  type Mark,
  type Point,
  type StateData,
} from './types';

const DAY = 24 * 60 * 60;

export type Ask = 'ask' | 'doubt' | 'full' | 'no';

/** The generation of a new first entry. A server time more than a day ahead of the device's clock is not believed. */
function generation(highest: number, now: number, clock: number): number | null {
  const time = now > clock + DAY ? clock : now;
  if (!Number.isInteger(highest) || highest < 0 || highest > 0xffffffff) {
    return null;
  }
  const time32 = time > 0xffffffff ? 0xffffffff : time;
  if (highest === 0xffffffff) return null;
  return Math.max(highest + 1, time32);
}

function beingRemoved(
  state: StateData,
  device: Id,
  list: List,
  active: Map<string, Entry>,
): void {
  if (
    active.has(device) &&
    device !== state.own.device &&
    !removingFrom(state, device, list.generation) &&
    state.own.removing.length < MAX_REMOVING
  ) {
    state.own.removing.push({ device, generation: list.generation });
  }
}

/** The table "Stand". */
export function stand(
  state: StateData,
  before: List | null,
  held: readonly List[],
  over: boolean,
  none: boolean,
  now: number,
  clock: number,
): void {
  const list = mine(state);
  // What was being removed when this list came.
  const taken = state.own.removing.map(cloneRemoving);
  let activeForList: Map<string, Entry> | null = null;
  if (list !== null) {
    activeForList = listActive(list);
    for (const entry of list.entries) {
      const isNew = !held.some((old) =>
        old.entries.some((other) => other.hash === entry.hash),
      );
      if (
        entry.kind === 'add' &&
        isNew &&
        isRemoving(state, entry.by)
      ) {
        beingRemoved(state, entry.device, list, activeForList);
      }
    }
    const letIn = !(
      state.own.status === 'unstarted' || state.own.status === 'waiting'
    );
    const active = activeForList;
    const gone: Id[] = [];
    const ownPerson = mapGet(state.people, state.own.user);
    if (ownPerson !== undefined) {
      const older = Math.max(0, ownPerson.lists.length - 1);
      for (let i = 0; i < older; i++) {
        const other = ownPerson.lists[i];
        if (other.generation !== list.generation) continue;
        const judged = before !== null && sameValue(before, other);
        const inHeld = held.some((item) => sameValue(item, other));
        if (!(judged || !inHeld)) continue;
        for (const entry of other.entries) {
          if (entry.kind !== 'remove') continue;
          if (!(active.has(entry.by) && !isRemoving(state, entry.by))) {
            continue;
          }
          gone.push(entry.device);
        }
      }
    }
    for (const device of gone) {
      if (!letIn) continue;
      beingRemoved(state, device, list, active);
    }
    state.own.removing = state.own.removing.filter(
      (removing) =>
        removing.generation !== list.generation ||
        !listNames(list, removing.device) ||
        active.has(removing.device),
    );
  }
  const me = state.own.device;
  const entry =
    list === null ? undefined : activeForList?.get(me);
  const active = entry !== undefined && entry.seal === state.own.seal;
  const removed =
    entry === undefined && list !== null && listNames(list, me);
  const status = state.own.status;
  if (status === 'unstarted') {
    const leaving: Action = { type: 'new_keys', keep_old: false };
    if (state.todo.some((item) => sameValue(item.do, leaving))) return;
    if (
      state.own.starting !== null &&
      list !== null &&
      list.generation >= state.own.starting
    ) {
      state.own.starting = null;
      const started =
        list.entries.length > 0 && list.entries[0].device === me;
      if (active && started) {
        state.own.status = 'listed';
      } else {
        stop(state);
      }
    }
    if (state.own.status !== 'unstarted' || state.own.starting !== null) return;
    if (removed) {
      task(state, { type: 'new_keys', keep_old: false });
    } else if (none && list === null) {
      task(state, { type: 'register', identity: null });
      const starting = state.todo.some(
        (item) => item.do.type === 'start_list' && !item.do.proof,
      );
      if (!starting) {
        const next = generation(0, now, clock);
        if (next !== null) {
          task(state, { type: 'start_list', generation: next, proof: false });
        }
      }
    } else if (active) {
      state.own.status = 'listed';
    } else if (list !== null) {
      state.own.status = 'waiting';
      register(state, list);
    }
  } else if (status === 'waiting') {
    if (entry !== undefined && active) {
      state.own.status = 'listed';
      const adder =
        list === null
          ? undefined
          : list.entries.find((item) => item.device === entry.by);
      const byApp = adder === undefined || adder.role === 'app';
      // A list this device started itself has no handover note.
      if (byApp && entry.by !== me) {
        state.own.awaits_note = true;
        task(state, { type: 'fetch_note' });
      } else if (entry.by !== me) {
        // Let in by the recovery key: no note comes, so chats may be unknown.
        leaveUnknown(state);
      }
      dropTasks(state, (action) => action.type === 'register');
    } else if (removed) {
      leaveUnknown(state);
      state.own.status = 'unstarted';
      task(state, { type: 'new_keys', keep_old: false });
    } else if (list !== null) {
      // Again at every fetch: the server may have lost the request.
      dropTasks(state, (action) => action.type === 'register');
      register(state, list);
    }
  } else if (status === 'listed') {
    let byRemoving = false;
    if (removed && list !== null) {
      for (let i = list.entries.length - 1; i >= 0; i--) {
        const item = list.entries[i];
        if (item.device === me) {
          byRemoving = taken.some(
            (removing) =>
              removing.device === item.by &&
              removing.generation === list.generation,
          );
          break;
        }
      }
    }
    if (over) {
      stop(state);
    } else if (byRemoving) {
      // The keys stay: the device that says so is one this person is removing.
      const person = personEntry(state, state.own.user);
      person.restarts = bump(person.restarts);
      person.claims_over = true;
      stop(state);
    } else if (removed) {
      leave(state, false);
    } else if (list !== null) {
      stillListed(state, before, list);
    }
  }
}

function register(state: StateData, list: List): void {
  task(state, {
    type: 'register',
    identity: list.entries.length === 0 ? null : list.entries[0].hash,
  });
}

/** The last row of "Stand": what the new entries of my list ask of a listed device. */
function stillListed(
  state: StateData,
  before: List | null,
  list: List,
): void {
  if (state.own.awaits_note) task(state, { type: 'fetch_note' });
  const active = listActive(list);
  if (before !== null && before.generation === list.generation) {
    const start = before.entries.length;
    for (let i = start; i < list.entries.length; i++) {
      const entry = list.entries[i];
      const device = entry.device;
      const here = active.has(device);
      if (entry.kind === 'add' && entry.by === state.own.device && here) {
        if (entry.role === 'app') {
          const history = mapGet(state.own.adding, device) === true;
          // A device without its own note has none to hand on: `takeNote`
          // asks for this one.
          if (!state.own.awaits_note) {
            task(state, { type: 'write_note', device });
          }
          if (history) task(state, { type: 'seal_history', device });
        } else {
          task(state, { type: 'seal_history', device });
        }
      } else if (
        entry.kind === 'add' &&
        device !== state.own.device &&
        here
      ) {
        tell(state, { type: 'device_added', device, by: entry.by });
      }
    }
  }
  const adding = newStringMap<boolean>();
  for (const key of Object.keys(state.own.adding)) {
    if (!listNames(list, key)) mapSet(adding, key, state.own.adding[key]);
  }
  state.own.adding = adding;
  dropTasks(state, (action) => {
    if (action.type === 'seal_history') return !active.has(action.device);
    if (action.type === 'write_note') return !active.has(action.device);
    return false;
  });
}

/** "Stop": the list was started over elsewhere, or my devices don't agree about it. */
export function stop(state: StateData): void {
  state.own.status = 'stopped';
  state.own.adding = newStringMap<boolean>();
  dropTasks(state, (action) => {
    if (action.type === 'seal_history' || action.type === 'write_note') {
      return true;
    }
    return action.type === 'new_keys' && action.keep_old;
  });
  dropPendingOff(state);
}

/** A pending turn-on stays: it holds what the person thinks is going to be encrypted. */
function dropPendingOff(state: StateData): void {
  for (const key of Object.keys(state.chats)) {
    const chat = state.chats[key];
    if (chat.turning !== null && !chat.turning.on) {
      chat.turning = null;
    }
  }
}

export function leave(state: StateData, tellServer: boolean): void {
  state.own.status = 'removed';
  state.todo = [];
  if (tellServer) task(state, { type: 'remove_self' });
  task(state, { type: 'delete_keys' });
  task(state, { type: 'end_session', device: state.own.device });
  task(state, { type: 'delete_state' });
}

/** 2.7, `Keys`. */
export function keysMade(state: StateData, device: Id, seal: Mark): void {
  state.own.device = device;
  state.own.seal = seal;
  const asked = state.todo.some((item) => item.do.type === 'new_keys');
  if (state.own.status !== 'stopped' || asked) {
    state.own.status = 'unstarted';
  }
  // What this device does not know stays unknown under new keys.
  if (state.own.awaits_note) leaveUnknown(state);
  state.own.awaits_note = false;
  state.own.adding = newStringMap<boolean>();
  state.own.bad_seals = newStringMap<number>();
  state.keys = newStringMap<KeyUse>();
  dropTasks(
    state,
    (action) =>
      action.type === 'new_keys' ||
      action.type === 'register' ||
      action.type === 'fetch_note' ||
      action.type === 'start_list',
  );
  task(state, { type: 'fetch_lists', user: state.own.user });
  dropPendingOff(state);
}

/** Whether the app may ask its person about a waiting device. */
export function askAbout(
  state: StateData,
  device: Id,
  consent: ConsentFact,
): Ask {
  if (state.own.status === 'listed' && claimedMe(state)) {
    return 'doubt';
  }
  const list = mine(state);
  if (list === null) return 'no';
  const fits =
    consent.device === device &&
    list.entries.length > 0 &&
    list.entries[0].hash === consent.identity;
  if (!vouches(state) || listNames(list, device) || !fits) return 'no';
  return room(state, list) !== null ? 'full' : 'ask';
}

/** 2.7, `TapYes`. */
export function tapYes(
  state: StateData,
  device: Id,
  consent: ConsentFact,
  history: boolean,
): Answer {
  const asked = askAbout(state, device, consent);
  if (asked === 'doubt') return { type: 'doubt' };
  if (asked === 'no') return { type: 'none' };
  if (
    asked === 'full' &&
    mapGet(state.own.adding, device) === undefined
  ) {
    const list = mine(state);
    const why = list === null ? null : room(state, list);
    if (why === 'list_full') return { type: 'list_full' };
    if (why === 'pick_device_to_remove') {
      return { type: 'pick_device_to_remove' };
    }
    return { type: 'none' };
  }
  state.own.refused = state.own.refused.filter((other) => other !== device);
  mapSet(state.own.adding, device, history);
  return { type: 'none' };
}

/** 2.7, `TapNo`: also takes back a yes given here, and is remembered. */
export function tapNo(state: StateData, device: Id): void {
  if (device === state.own.device) return;
  mapDelete(state.own.adding, device);
  state.own.refused = [...state.own.refused.filter((other) => other !== device), device].slice(-MAX_REFUSED);
  task(state, { type: 'end_session', device });
}

/** The devices this person said no to, against my list: after every event. */
export function refusals(state: StateData): void {
  const list = mine(state);
  if (list === null) return;
  const active = listActive(list);
  const apps = state.own.refused.filter((device) => active.get(device)?.role === 'app');
  // Off the list: there is nothing left to do
  state.own.refused = state.own.refused.filter((device) => active.has(device) || !listNames(list, device));
  if (!readableKeys(state)) return;
  // Once: one that is being removed already changes nothing
  for (const device of apps) tapRemove(state, device);
}

/** 2.7, `TapRemove`: also while my own list is in doubt. */
export function tapRemove(state: StateData, device: Id): Answer {
  if (device === state.own.device) return { type: 'none' };
  const list = mine(state);
  const active =
    list !== null && listActive(list).has(device);
  mapDelete(state.own.adding, device);
  if (!readableKeys(state)) {
    task(state, { type: 'end_session', device });
    return { type: 'session_only' };
  }
  if (active) {
    if (
      isRemoving(state, device) ||
      state.own.removing.length >= MAX_REMOVING
    ) {
      return { type: 'none' };
    }
    const current = mine(state);
    if (current !== null) {
      state.own.removing.push({
        device,
        generation: current.generation,
      });
    }
  }
  task(state, { type: 'end_session', device });
  return { type: 'none' };
}

export function tapSendHistory(state: StateData, device: Id): void {
  if (!vouches(state)) return;
  const list = mine(state);
  if (list !== null && listActive(list).has(device)) {
    task(state, { type: 'seal_history', device });
  }
}

/** 2.7, `TapSignOut`. */
export function tapSignOut(state: StateData): Answer {
  const listed = state.own.status === 'listed';
  const list = mine(state);
  let last = false;
  if (list !== null) {
    const apps: Entry[] = [];
    for (const entry of listActive(list).values()) {
      if (entry.role === 'app') apps.push(entry);
    }
    last =
      apps.length === 1 && apps[0].device === state.own.device;
  }
  if (listed && last) return { type: 'last_device' };
  leave(state, listed);
  return { type: 'none' };
}

/** 2.7, `TapStartOver`. */
export function tapStartOver(
  state: StateData,
  proven: boolean,
  sealed: boolean,
  now: number,
  clock: number,
): Answer {
  if (!proven) return { type: 'needs_proof', warn: sealed };
  const makingKeys = state.todo.some(
    (item) => item.do.type === 'new_keys',
  );
  if (state.own.starting !== null && !makingKeys) {
    return { type: 'none' };
  }
  if (now > clock + DAY) return { type: 'clock_wrong' };
  const user = state.own.user;
  const person = personEntry(state, user);
  let highest = 0;
  const limit = clock + DAY;
  for (const list of person.lists) {
    if (list.generation <= limit && list.generation > highest) {
      highest = list.generation;
    }
  }
  const next = generation(highest, now, clock);
  if (next === null) return { type: 'no_next_generation' };
  state.own.starting = next;
  if (state.own.status === 'waiting') leaveUnknown(state);
  state.own.status = 'unstarted';
  state.own.adding = newStringMap<boolean>();
  task(state, { type: 'new_keys', keep_old: true });
  return { type: 'none' };
}

/**
 * `cancel_start_over`: nothing unless a start is under way. New keys not made yet are not made
 * while the ones here are on the list, which has to be fetched either way.
 */
export function cancelStartOver(state: StateData): void {
  if (state.own.starting === null) return;
  state.own.starting = null;
  const list = mine(state);
  const entry =
    list === null ? undefined : listActive(list).get(state.own.device);
  if (entry !== undefined && entry.seal === state.own.seal) {
    dropTasks(
      state,
      (action) => action.type === 'new_keys' && action.keep_old,
    );
  }
  task(state, { type: 'fetch_lists', user: state.own.user });
}

export function tapMakeRecovery(
  state: StateData,
  device: Id,
  native: boolean,
): Answer {
  if (!native) return { type: 'recovery_needs_app' };
  const list = mine(state);
  if (list !== null && vouches(state) && !listNames(list, device)) {
    let old: Id | null = null;
    for (const entry of listActive(list).values()) {
      if (entry.role === 'recovery') {
        old = entry.device;
        break;
      }
    }
    return { type: 'add_recovery', old, new: device };
  }
  return { type: 'none' };
}

export function recovery(
  state: StateData,
  device: Id,
  consent: ConsentFact,
): Answer {
  const status = state.own.status;
  const list = mine(state);
  let usable = false;
  if (
    (status === 'waiting' || status === 'listed') &&
    !state.own.unreadable &&
    list !== null
  ) {
    const entry = listActive(list).get(device);
    const fits =
      consent.device === device &&
      list.entries.length > 0 &&
      list.entries[0].hash === consent.identity;
    usable =
      entry !== undefined && entry.role === 'recovery' && fits;
  }
  return usable
    ? { type: 'use_recovery', add: status === 'waiting' }
    : { type: 'recovery_replaced' };
}

/** 2.7, `BadSeal`. Past the limit of counted keys, another one's seal is not deleted. */
export function badSeal(state: StateData, key: Mark): void {
  const existing = mapGet(state.own.bad_seals, key);
  if (
    existing === undefined &&
    mapSize(state.own.bad_seals) >= MAX_BAD_KEYS
  ) {
    return;
  }
  const tries = bump(existing === undefined ? 0 : existing);
  mapSet(state.own.bad_seals, key, tries);
  if (tries <= BAD_SEAL_TRIES) {
    task(state, { type: 'delete_own_seal', key });
  }
}

/**
 * What is written into the handover note: chats and people in the order of
 * contact, newest first, so that a note that is full leaves out the oldest.
 */
export function note(state: StateData): Note {
  const chats: [Id, Id, Point][] = [];
  let leftOut = state.own.left_out;
  const met = (user: Id): number => mapGet(state.people, user)?.met ?? 0;
  const byContact = (a: number, b: number, x: Id, y: Id): number =>
    b - a || compareCodePoints(x, y);
  const chatIds = Object.keys(state.chats).sort((x, y) =>
    byContact(met(state.chats[x].with), met(state.chats[y].with), x, y),
  );
  for (const id of chatIds) {
    const chat = state.chats[id];
    const newest =
      chat.records.length === 0
        ? null
        : recordPoint(chat.records[chat.records.length - 1]);
    let point: Point | null = null;
    if (
      newest !== null &&
      chat.named !== null &&
      chat.named.number > newest.number
    ) {
      point = clonePoint(chat.named);
    } else if (newest !== null) {
      point = clonePoint(newest);
    } else if (chat.named !== null) {
      point = clonePoint(chat.named);
    }
    if (point === null) {
      // Encrypted, with no record to name it by: counted as left out.
      if (modeOf(state, chat).type !== 'readable') leftOut = bump(leftOut);
      continue;
    }
    chats.push([id, chat.with, point]);
  }
  const people: [Id, Head, Head[]][] = [];
  const users = Object.keys(state.people).sort((x, y) =>
    byContact(met(x), met(y), x, y),
  );
  for (const user of users) {
    const person = state.people[user];
    const newest = personNewest(person);
    if (newest === null) continue;
    const newestHead = listHead(newest);
    let claimed: Head | null = null;
    for (const claim of person.claims) {
      const head = claim.head;
      if (
        claimed === null ||
        head.generation > claimed.generation ||
        (head.generation === claimed.generation &&
          head.number >= claimed.number)
      ) {
        claimed = head;
      }
    }
    const claimedHead = claimed === null ? null : cloneHead(claimed);
    const others =
      claimedHead !== null
        ? person.lists.map(listHead)
        : person.lists.slice(0, -1).map(listHead);
    people.push([
      user,
      claimedHead ?? cloneHead(newestHead),
      others,
    ]);
  }
  return { chats, people, left_out: leftOut };
}

function keepNewest(heads: Head[]): void {
  const over = Math.max(0, heads.length - MAX_LISTS);
  if (over > 0) heads.splice(0, over);
}

/** At least one chat is unknown to this device, until a note says otherwise. */
function leaveUnknown(state: StateData): void {
  state.own.left_out = Math.max(state.own.left_out, 1);
}

/** The app devices this one let in that are still on my list. */
function letIn(state: StateData): Id[] {
  const list = mine(state);
  if (list === null) return [];
  const me = state.own.device;
  return [...listActive(list).values()]
    .filter((e) => e.by === me && e.role === 'app')
    .map((e) => e.device)
    .sort(compareCodePoints);
}

/**
 * Whether a device let in here waits for a note that this one can't write yet,
 * for want of its own. Signing out would leave it waiting, so the keys stay.
 */
export function noteOwed(state: StateData): boolean {
  return (
    state.own.status === 'listed' &&
    state.own.awaits_note &&
    letIn(state).length > 0
  );
}

/** 2.5, `Note`: a doubt travels in it. */
export function takeNote(state: StateData, noteFact: NoteFact): void {
  if (!state.own.awaits_note) return;
  state.own.awaits_note = false;
  state.own.left_out = noteFact.left_out;
  dropTasks(state, (action) => action.type === 'fetch_note');
  // The notes that waited for this one.
  if (state.own.status === 'listed') {
    for (const device of letIn(state)) {
      task(state, { type: 'write_note', device });
    }
  }
  for (const [chatId, withId, record] of noteFact.chats) {
    if (record.number !== 0) {
      chatEntry(state, chatId, withId);
      namedRecord(state, chatId, record);
    }
  }
  for (const [user, head, older] of noteFact.people) {
    if (user === state.own.user) continue;
    const person = personEntry(state, user);
    for (const old of older) person.wanted.push(cloneHead(old));
    keepNewest(person.wanted);
    const newest = personNewest(person);
    if (newest !== null && listContains(newest, head)) continue;
    const earlier =
      newest !== null && head.generation < newest.generation;
    if (newest !== null && !headAfter(head, listHead(newest))) {
      person.wanted.push(cloneHead(head));
      keepNewest(person.wanted);
      if (earlier) {
        olderNamed(state, user);
      } else {
        contradiction(state, user, head, state.own.user);
      }
    } else {
      claim(state, user, head, state.own.user);
    }
    task(state, { type: 'fetch_lists', user });
  }
}
