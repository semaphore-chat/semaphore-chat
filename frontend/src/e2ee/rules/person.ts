/**
 * 2.4: a person's lists.
 */
import type { ListFact } from './facts';
import {
  cloneHead,
  cloneList,
  headAfter,
  listContains,
  listHead,
  listNames,
  personKnows,
  personNewest,
  personReplace,
  personSettle,
  personKeep,
} from './model';
import { MAX_CLAIMS } from './limits';
import { stand, stop } from './own';
import {
  dropTasks,
  personEntry,
  task,
  tell,
} from './state';
import {
  bump,
  compareCodePoints,
  mapGet,
  sameValue,
  type Action,
  type Id,
  type List,
  type StateData,
} from './types';

export function heard(
  state: StateData,
  user: Id,
  head: { generation: number; number: number; hash: string },
  by: Id,
): void {
  const person = personEntry(state, user);
  const newest = personNewest(person);
  if (
    newest !== null &&
    (listContains(newest, head) || newest.generation > head.generation)
  ) {
    return;
  }
  if (newest === null || headAfter(head, listHead(newest))) {
    claim(state, user, head, by);
  } else if (!contradiction(state, user, head, by)) {
    return;
  }
  task(state, { type: 'fetch_lists', user });
}

/** Keep the claim. One more than there is room for is not kept, and holds on its own. */
export function claim(
  state: StateData,
  user: Id,
  head: { generation: number; number: number; hash: string },
  by: Id,
): void {
  const me = state.own.user;
  const person = personEntry(state, user);
  const existing = person.claims.find((item) => sameValue(item.head, head));
  if (existing !== undefined) {
    if (by === me) existing.by = me;
    return;
  }
  if (person.claims.length >= MAX_CLAIMS) {
    person.claims_over = true;
    return;
  }
  person.claims.push({ head: cloneHead(head), by });
}

/**
 * A named head that the list here contradicts: another branch, which is
 * doubt that only the button ends. Each counts once, and holds what waits.
 */
export function contradiction(
  state: StateData,
  user: Id,
  head: { generation: number; number: number; hash: string },
  by: Id,
): boolean {
  const me = state.own.user;
  const mine = user === me;
  const byMe = by === me;
  const person = personEntry(state, user);
  const known = person.contradicted.some(
    (item) =>
      sameValue(item.head, head) &&
      (!mine || item.by === me || !byMe),
  );
  if (known) return false;
  person.contradicted.push({ head: cloneHead(head), by });
  const over = Math.max(0, person.contradicted.length - MAX_CLAIMS);
  if (over > 0) person.contradicted.splice(0, over);
  person.restarts = bump(person.restarts);
  person.claims_over = true;
  if (!mine) {
    // Doubt for a friend's list: no line and no stop.
  } else if (byMe) {
    if (state.own.status === 'listed') stop(state);
  } else {
    tell(state, { type: 'own_devices_questioned', by });
  }
  return true;
}

/** A friend's list was named that is of an earlier generation than the one gone by. */
export function olderNamed(state: StateData, user: Id): void {
  const person = personEntry(state, user);
  person.restarts = bump(person.restarts);
  line(state, user);
}

/** The line "started over". */
export function line(state: StateData, user: Id): void {
  const count = personEntry(state, user).restarts;
  tell(state, { type: 'started_over', user, count });
}

/** 2.4, `Lists`, steps 1 to 8. */
export function lists(
  state: StateData,
  user: Id,
  factLists: readonly ListFact[],
  now: number,
  clock: number,
): void {
  const mine = user === state.own.user;
  const status = state.own.status;
  const starting = state.own.starting;
  const device = state.own.device;
  dropTasks(
    state,
    (action) => action.type === 'fetch_lists' && action.user === user,
  );
  let server = factLists
    .map((fact) => cloneList(fact))
    .filter((list) => list.entries.length > 0);
  server.sort((a, b) =>
    a.generation < b.generation ? -1 : a.generation > b.generation ? 1 : 0,
  );
  const person = personEntry(state, user);
  const before = personNewest(person);
  const beforeValue = before === null ? null : cloneList(before);
  const accepted = person.lists.length;
  const held = person.lists.map(cloneList);
  let ownStart = false;
  let over = false;
  if (server.length > 0) {
    person.too_new = false;
  }
  if (server.length === 0) {
    if (person.lists.length > 0) {
      person.offered = { generation: 0, entries: [] };
    }
  } else if (person.lists.length === 0) {
    person.lists = server.map(cloneList);
    personKeep(person);
  } else {
    const top = cloneList(server[server.length - 1]);
    const known = cloneList(person.lists[person.lists.length - 1]);
    person.offered = null;
    const started = server.find(
      (list) =>
        mine &&
        starting !== null &&
        list.generation === starting &&
        list.entries[0].device === device,
    );
    if (started !== undefined) {
      const startedList = cloneList(started);
      personReplace(person, startedList);
      over = true;
      ownStart = true;
      server = server.filter((list) => !sameValue(list, startedList));
      server.push(startedList);
    } else if (top.generation < known.generation) {
      const onNoList = status === 'unstarted' || status === 'waiting';
      if (mine && onNoList && starting === null) {
        personReplace(person, top);
        over = true;
      } else {
        person.offered = cloneList(top);
      }
    } else if (
      top.generation === known.generation &&
      listContains(top, listHead(known))
    ) {
      person.lists[person.lists.length - 1] = cloneList(top);
    } else if (!listContains(known, listHead(top))) {
      personReplace(person, top);
      over = true;
    }
    // Step 3: the server's other lists.
    const newest = personNewest(person);
    const newestValue = newest === null ? null : cloneList(newest);
    const offered = person.offered !== null;
    const rest = offered
      ? server
      : server.filter((list) => !sameValue(list, newestValue));
    for (const incoming of rest) {
      const older = Math.max(0, person.lists.length - 1);
      let hit = -1;
      for (let i = 0; i < older; i++) {
        if (listContains(incoming, listHead(person.lists[i]))) {
          hit = i;
          break;
        }
      }
      if (hit >= 0) {
        person.lists[hit] = cloneList(incoming);
      } else if (
        person.wanted.some((head) => listContains(incoming, head)) &&
        !personKnows(person, listHead(incoming))
      ) {
        person.lists.splice(older, 0, cloneList(incoming));
      }
    }
    personKeep(person);
  }
  // Another branch of a generation that was here already is doubt.
  const newest = personNewest(person);
  const branched =
    over &&
    !ownStart &&
    newest !== null &&
    held.some(
      (old) =>
        old.generation === newest.generation &&
        !listContains(newest, listHead(old)) &&
        !listContains(old, listHead(newest)),
    );
  // A start-over of this device that the server shows: what was in doubt about the lists
  // before it, and what was being removed from them, ends here and not at the tap. That is
  // also so when it takes the list after the start was canceled.
  if (
    mine &&
    newest !== null &&
    newest.entries[0]?.device === device &&
    (starting === newest.generation ||
      (beforeValue !== null && newest.generation > beforeValue.generation))
  ) {
    person.claims = person.claims.filter(
      (claim) => claim.head.generation > newest.generation,
    );
    person.claims_over = false;
    state.own.removing = [];
  }
  if (branched) person.claims_over = true;
  const startedOver =
    !mine &&
    over &&
    (newest === null ? null : newest.generation) !==
      (beforeValue === null ? null : beforeValue.generation);
  const settled = personSettle(person, mine);
  const changedBefore =
    beforeValue !== null && newest !== null
      ? !sameValue(beforeValue, newest)
      : beforeValue !== newest;
  const changed = changedBefore || person.lists.length !== accepted;
  // A list started over without a refused device ends the No.
  const startedAnew =
    newest !== null &&
    ((newest.entries[0]?.device === device && starting === newest.generation) ||
      (beforeValue !== null && newest.generation > beforeValue.generation));
  if (mine && startedAnew) {
    state.own.refused = state.own.refused.filter((other) => listNames(newest, other));
  }
  if (mine && server.length > 0) {
    dropTasks(state, (action) => action.type === 'start_list' && !action.proof);
  }
  handBack(state, user, server);
  for (const item of settled.contradicted) {
    contradiction(state, user, item.head, item.by);
  }
  if (startedOver) {
    line(state, user);
  } else if (settled.older && beforeValue === null) {
    olderNamed(state, user);
  }
  if (changed) {
    const chats = Object.keys(state.chats).sort(compareCodePoints);
    for (const chatId of chats) {
      const entry = mapGet(state.chats, chatId);
      if (
        entry !== undefined &&
        entry.rest !== null &&
        (mine || entry.with === user)
      ) {
        task(state, { type: 'fetch_records', chat: chatId });
      }
    }
  }
  if (mine) {
    stand(state, beforeValue, held, over, server.length === 0, now, clock);
  }
}

/** Step 5: what the server lacks of the accepted lists. */
function handBack(state: StateData, user: Id, server: readonly List[]): void {
  const mine = user === state.own.user;
  let top = 0;
  for (const list of server) {
    if (list.generation > top) top = list.generation;
  }
  const person = mapGet(state.people, user);
  if (person === undefined) return;
  const wanted: Action[] = [];
  for (const list of person.lists) {
    let theirs: List | undefined;
    for (let i = server.length - 1; i >= 0; i--) {
      if (server[i].generation === list.generation) {
        theirs = server[i];
        break;
      }
    }
    if (theirs === undefined) {
      const above = list.generation > top;
      if (
        mine &&
        state.own.status === 'listed' &&
        listNames(list, state.own.device)
      ) {
        wanted.push({
          type: 'hand_back_list',
          head: listHead(list),
          proof: server.length > 0 && above,
        });
      }
    } else if (
      listContains(list, listHead(theirs)) &&
      theirs.entries.length < list.entries.length
    ) {
      wanted.push({
        type: 'hand_back_entries',
        user,
        head: listHead(list),
        from: theirs.entries.length,
      });
    }
  }
  dropTasks(state, (action) => {
    let ours = false;
    if (action.type === 'hand_back_entries') {
      ours = action.user === user;
    } else if (action.type === 'hand_back_list') {
      ours = mine;
    }
    return ours && !wanted.some((item) => sameValue(item, action));
  });
  for (const action of wanted) task(state, action);
}

/** 2.4, `BadList`. */
export function badList(state: StateData, user: Id, tooNew: boolean): void {
  personEntry(state, user).too_new = tooNew;
  dropTasks(
    state,
    (action) => action.type === 'fetch_lists' && action.user === user,
  );
}
