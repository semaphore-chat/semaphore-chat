/**
 * 2.2 and 2.6: what a chat is, and what its records change. What a chat is,
 * is computed from facts; only a tap on this device makes a chat readable
 * that was ever shown to be encrypted, and every doubt ends at encrypted.
 */
import type { RecordFact } from './facts';
import {
  mine,
  chatEntry,
  counts,
  dropTasks,
  readableKeys,
  task,
  tell,
} from './state';
import {
  chatEncrypt,
  cloneRecord,
  cloneTurning,
  recordPoint,
} from './model';
import { MAX_RECORDS } from './limits';
import {
  mapGet,
  sameValue,
  type Answer,
  type Chat,
  type Id,
  type Point,
  type Record,
  type Rest,
  type StateData,
  type Turning,
} from './types';

/** What a chat is. */
export type Mode =
  | { readonly type: 'readable' }
  | { readonly type: 'encrypted' }
  | {
      readonly type: 'asked';
      readonly user: Id;
      readonly device: Id;
    };

export function modeOf(state: StateData, chat: Chat): Mode {
  if (chat.let_go || !chat.was_on) return { type: 'readable' };
  if (chat.named !== null || chat.rest !== null) return { type: 'encrypted' };
  for (let i = chat.records.length - 1; i >= 0; i--) {
    const record = chat.records[i];
    if (!counts(state, record)) continue;
    if (record.kind === 'off') {
      return { type: 'asked', user: record.user, device: record.device };
    }
    return { type: 'encrypted' };
  }
  return { type: 'encrypted' };
}

/** 2.2, `mode`. */
export function mode(state: StateData, chatId: Id): Mode {
  const chat = mapGet(state.chats, chatId);
  return chat === undefined ? { type: 'readable' } : modeOf(state, chat);
}

/**
 * A device that waits for a yes or for its note, that is starting a list, or
 * that has chats it was never told of, knows nothing about a chat it has not
 * seen on: it may not be readable. Records that never turned it on say nothing
 * either.
 */
export function finishing(state: StateData, chat: Chat): boolean {
  return (
    (state.own.awaits_note ||
      state.own.status === 'waiting' ||
      state.own.left_out > 0 ||
      // A person's very first device has no list to know of yet.
      (state.own.status === 'unstarted' && mine(state) !== null)) &&
    !chat.was_on &&
    !chat.let_go
  );
}

/** 2.6, `Records`. */
export function records(
  state: StateData,
  id: Id,
  withId: Id,
  factChain: readonly RecordFact[],
  inputRest: Rest | null,
): void {
  let chain: Record[] = factChain.map((fact) => cloneRecord(fact));
  const entry = chatEntry(state, id, withId);
  const length = chain.length;
  dropTasks(state, (action) => {
    if (action.type === 'fetch_records') return action.chat === id;
    if (action.type === 'hand_back_records') {
      return action.chat === id && action.from !== length;
    }
    return false;
  });
  let rest = inputRest;
  // Step 1.
  if (
    chain.some((record, index) => record.number !== index + 1) ||
    chain.length > MAX_RECORDS
  ) {
    chain = [];
    rest = 'unchecked';
  }
  // Step 2.
  const held = entry.records.length;
  let fork = false;
  const shared = Math.min(held, chain.length);
  for (let i = 0; i < shared; i++) {
    if (entry.records[i].hash !== chain[i].hash) {
      fork = true;
      break;
    }
  }
  const short = chain.length < held;
  let told = false;
  let handBack: boolean | null = null;
  if (fork || (short && rest !== null)) {
    if (rest === null) {
      entry.records = chain.map(cloneRecord);
      told = true;
    }
    entry.rest = rest;
    chatEncrypt(entry);
  } else {
    for (let i = held; i < chain.length; i++) {
      const record = cloneRecord(chain[i]);
      entry.records.push(record);
      if (record.kind === 'on') chatEncrypt(entry);
    }
    entry.rest = rest;
    if (rest !== null) chatEncrypt(entry);
    handBack = short && !(entry.turning !== null && entry.turning.instead);
  }
  // Step 3.
  if (entry.named !== null && entry.named.number <= entry.records.length) {
    entry.named = null;
  }
  if (told) tell(state, { type: 'settings_changed', chat: id });
  if (handBack === true) {
    task(state, { type: 'hand_back_records', chat: id, from: length });
  } else if (handBack === false) {
    dropTasks(
      state,
      (action) =>
        action.type === 'hand_back_records' && action.chat === id,
    );
  }
  // Step 4.
  pendingTurn(state, id, chain, rest);
}

/** The table of the pending turn, judged on the server's chain, not on the one kept. */
function pendingTurn(
  state: StateData,
  id: Id,
  chain: readonly Record[],
  rest: Rest | null,
): void {
  const chat = mapGet(state.chats, id);
  if (chat === undefined || chat.turning === null) return;
  const turning = chat.turning;
  const at =
    turning.after === null ? 0 : turning.after.number;
  let lastIsOn = false;
  for (let i = chain.length - 1; i >= 0; i--) {
    if (chain[i].kind !== 'other') {
      lastIsOn = chain[i].kind === 'on';
      break;
    }
  }
  const last = chain.length === 0 ? null : recordPoint(chain[chain.length - 1]);
  const again: Turning = {
    on: turning.on,
    after: last,
    instead: turning.instead,
  };
  let failed = false;
  const turningOnValue = turning.on;
  let next: Turning | null;
  if (chain.length < at) {
    if (turning.instead && rest === null) {
      next = { on: true, after: last, instead: true };
    } else {
      next = cloneTurning(turning);
    }
  } else if (
    at > 0 &&
    turning.after !== null &&
    chain[at - 1].hash !== turning.after.hash
  ) {
    if (turning.on) {
      next = !lastIsOn || rest !== null ? again : null;
    } else {
      failed = true;
      next = null;
    }
  } else if (chain.length === at) {
    next = cloneTurning(turning);
  } else if (turning.on) {
    if (lastIsOn) {
      next = null;
    } else if (rest === null) {
      next = again;
    } else {
      next = cloneTurning(turning);
    }
  } else {
    const record = chain[at];
    const byThisDevice =
      record.user === state.own.user &&
      record.device === state.own.device &&
      record.kind === 'off';
    const onAfter = chain
      .slice(at)
      .some((item) => item.kind === 'on');
    if (byThisDevice && rest === null && !onAfter) {
      chat.let_go = true;
      chat.named = null;
    } else {
      failed = modeOf(state, chat).type === 'encrypted';
    }
    next = null;
  }
  const current = mapGet(state.chats, id);
  if (current !== undefined) {
    // Done means on, also when the chain kept here is not the server's.
    if (turningOnValue && next === null) chatEncrypt(current);
    current.turning = next;
  }
  if (failed) tell(state, { type: 'could_not_turn_off', chat: id });
}

/** 2.6, `TapTurn`. "Turn it on" is kept whatever this device's state is. */
export function tapTurn(
  state: StateData,
  chatId: Id,
  withId: Id,
  on: boolean,
): void {
  chatEntry(state, chatId, withId);
  if (!on && (!readableKeys(state) || mode(state, chatId).type !== 'encrypted')) {
    return;
  }
  const entry = mapGet(state.chats, chatId);
  if (entry === undefined) return;
  entry.turning = {
    on,
    after:
      entry.records.length === 0
        ? null
        : recordPoint(entry.records[entry.records.length - 1]),
    instead: false,
  };
}

export function tapCancelTurn(state: StateData, chatId: Id, withId: Id): void {
  chatEntry(state, chatId, withId).turning = null;
}

/** 2.6, `TapWriteReadable`: only for what was on the screen. */
export function tapWriteReadable(
  state: StateData,
  chatId: Id,
  withId: Id,
  record: Point | null,
): Answer {
  const entry = chatEntry(state, chatId, withId);
  const asked = mode(state, chatId).type === 'asked';
  let answers: boolean;
  if (record !== null) {
    const last =
      entry.records.length === 0
        ? null
        : recordPoint(entry.records[entry.records.length - 1]);
    answers = asked && last !== null && sameValue(last, record);
  } else {
    answers = finishing(state, entry);
  }
  // A screen from before "Turn on" was tapped does not take it back.
  if (answers && !entry.turning?.on) {
    entry.let_go = true;
    entry.turning = null;
    return { type: 'none' };
  }
  task(state, { type: 'fetch_records', chat: chatId });
  return { type: 'stale' };
}

