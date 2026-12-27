/**
 * 2.5: what a header says.
 */
import type { HeaderFact } from './facts';
import {
  chatHolds,
  clonePoint,
  listActiveAt,
  listAppActive,
  listContains,
  listNames,
  personNewest,
} from './model';
import { chatEntry, meet, task } from './state';
import { heard } from './person';
import {
  mapGet,
  mapKeysSorted,
  type Id,
  type Point,
  type StateData,
} from './types';

/** 2.5, `Header`, steps 1 to 5. */
export function header(state: StateData, fact: HeaderFact): void {
  const person = mapGet(state.people, fact.user);
  if (person === undefined) return;
  const named = person.lists.some((list) => listNames(list, fact.device));
  const ownHead = mapGet(fact.heads, fact.user);
  if (ownHead === undefined) return;
  if (!named || fact.record.number === 0) return;
  if (fact.user !== state.own.user) meet(state, fact.user);
  // A device that is not active on the list gone by counts for its record, not for heads.
  // One on an accepted list of a later generation is not left behind.
  const newest = personNewest(person);
  const current =
    newest !== null &&
    (listAppActive(newest, fact.device) ||
      person.lists.some(
        (list) =>
          list.generation > newest.generation &&
          listAppActive(list, fact.device),
      ));
  // Step 2: the writer's own head. The record is taken before this step can end.
  const list = person.lists.find((item) => listContains(item, ownHead));
  if (list === undefined) {
    chatEntry(state, fact.chat, fact.with);
    namedRecord(state, fact.chat, fact.record);
    if (current) heard(state, fact.user, ownHead, fact.user);
    return;
  }
  // Step 3.
  const activeEntry = listActiveAt(list, ownHead.number).get(fact.device);
  const app = activeEntry !== undefined && activeEntry.role === 'app';
  if (!app) return;
  // Step 4.
  chatEntry(state, fact.chat, fact.with);
  namedRecord(state, fact.chat, fact.record);
  // Step 5: both heads.
  if (current) {
    for (const user of mapKeysSorted(fact.heads)) {
      const head = mapGet(fact.heads, user);
      if (head !== undefined) heard(state, user, head, fact.user);
    }
  }
}

/** Step 4, for a header and for the note alike: the chat was shown to be encrypted. */
export function namedRecord(state: StateData, chatId: Id, record: Point): void {
  const entry = mapGet(state.chats, chatId);
  if (entry === undefined) return;
  if (chatHolds(entry, record)) return;
  entry.was_on = true;
  entry.let_go = false;
  if (
    record.number > entry.records.length &&
    (entry.named === null || record.number > entry.named.number)
  ) {
    entry.named = clonePoint(record);
  }
  task(state, { type: 'fetch_records', chat: chatId });
}
