/**
 * 2.8 and 3.3: the one gate every send goes through, the plan it gives, the
 * keys it uses, who a key may be sealed to, and what is shown for a sealed row.
 */
import { finishing, mode, modeOf } from './chat';
import { checkNumber, checkText } from './checks';
import { readState, takeState, type State } from './handle';
import { line } from './person';
import {
  chatEncrypt,
  cloneDraft,
  cloneHeadsMap,
  clonePoint,
  headAfter,
  listActive,
  listActiveAt,
  listAppActive,
  listContains,
  listHead,
  personClaimed,
  personNewest,
  personReplace,
  recordPoint,
} from './model';
import {
  chatEntry,
  meet,
  cloneState,
  isRemoving,
  personEntry,
  removingActive,
  task,
  vouches,
} from './state';
import { makeUnsaved, type Unsaved } from './save';
import {
  BAD_SEAL_TRIES,
  MAX_NUMBER,
  bump,
  cloneNumberMap,
  compareCodePoints,
  mapDelete,
  mapGet,
  mapSet,
  newStringMap,
  sameValue,
  type Answer,
  type Draft,
  type Head,
  type Id,
  type KeyUse,
  type Mark,
  type Point,
  type Refusal,
  type StateData,
  type StringMap,
} from './types';

/** The most messages, edits and reactions one key encrypts. */
export const KEY_USES = 5000;
/** How long a key is used: 30 days, in seconds. */
export const KEY_SECONDS = 30 * 24 * 60 * 60;
/** How often a refused send is tried before the person is told. */
export const STALE_ROUNDS = 3;

/** What a screen was drawn with. */
export interface Seen {
  encrypted: boolean;
  restarts: StringMap<number>;
}

/** Why nothing is sent now. The draft stays. */
export type Blocked =
  | { readonly why: 'no_draft' }
  | { readonly why: 'finishing_setup' }
  | { readonly why: 'turning_on' }
  | { readonly why: 'no_keys' }
  | { readonly why: 'waiting' }
  | { readonly why: 'stopped' }
  | { readonly why: 'removed' }
  | { readonly why: 'removing' }
  | { readonly why: 'too_new'; readonly user: Id }
  | { readonly why: 'started_over'; readonly user: Id }
  | { readonly why: 'checking'; readonly user: Id }
  | { readonly why: 'server_lost'; readonly user: Id }
  | { readonly why: 'no_record' }
  | { readonly why: 'no_list'; readonly user: Id }
  | { readonly why: 'could_not_send' };

interface Sealing {
  key: Mark | null;
  record: Point;
  heads: StringMap<Head>;
  sealTo: [Id, Id][];
}

interface PlanState {
  message: Id;
  draft: Draft;
  sealing: Sealing | null;
  now: number;
  used: boolean;
}

/** Only this module has it, so only the gate makes a plan or a release. */
const MADE = Symbol('made');

function onlyHere(made: symbol): void {
  if (made !== MADE) throw new TypeError('only the gate makes this');
}

/** A plan the gate gave: it cannot be made or copied by hand. */
class Plan {
  readonly #state: PlanState;

  constructor(made: symbol, state: PlanState) {
    onlyHere(made);
    this.#state = state;
  }

  static stateOf(plan: Plan): PlanState {
    return plan.#state;
  }

  message(): string {
    return livePlan(this).message;
  }

  /** Whether it goes sealed; else readable. */
  sealed(): boolean {
    return livePlan(this).sealing !== null;
  }

  /** The key made before, to use again; null if a sealed plan needs a new one. */
  key(): string | null {
    const state = livePlan(this);
    return state.sealing === null ? null : state.sealing.key;
  }

  /** The record and heads a new key's header names. */
  record(): Point | null {
    const state = livePlan(this);
    return state.sealing === null ? null : clonePoint(state.sealing.record);
  }

  heads(): StringMap<Head> | null {
    const state = livePlan(this);
    return state.sealing === null
      ? null
      : cloneHeadsMap(state.sealing.heads);
  }

  /** (user, device) a new key is sealed to. */
  sealTo(): readonly (readonly [Id, Id])[] {
    const state = livePlan(this);
    return state.sealing === null
      ? []
      : state.sealing.sealTo.map(([user, device]) => [user, device] as const);
  }
}

/** The leave to post one message, made only from a plan the gate still agrees with. */
class Release {
  readonly #message: Id;
  readonly #key: Mark | null;

  constructor(made: symbol, message: Id, key: Mark | null) {
    onlyHere(made);
    this.#message = message;
    this.#key = key;
  }

  message(): string {
    return this.#message;
  }

  /** The key to seal with; null for a readable message. */
  key(): string | null {
    return this.#key;
  }
}

export type { Plan, Release };

function livePlan(plan: Plan): PlanState {
  const state = Plan.stateOf(plan);
  if (state.used) throw new TypeError('plan is used up');
  return state;
}

/** The gate's answer. */
export type Gate =
  | { readonly kind: 'send'; readonly plan: Plan }
  | { readonly kind: 'blocked'; readonly blocked: Blocked };

/** What a device does with a sealed row before showing it. */
export type Opening = 'open' | 'waiting' | 'too_new' | 'damaged';

/** What the readers found for a row. */
export interface Seals {
  author_known: boolean;
  /** There is a seal of the key for this device, and it opens. */
  sealed: boolean;
  too_new: boolean;
  damaged: boolean;
}

export type ReleaseResult =
  | { readonly ok: true; readonly release: Release }
  | { readonly ok: false; readonly plan: Plan };

function restartsOf(state: StateData, user: Id): number {
  const person = mapGet(state.people, user);
  return person === undefined ? 0 : person.restarts;
}

function membersOf(state: StateData, withId: Id): [Id, Id] {
  const members: [Id, Id] = [state.own.user, withId];
  members.sort(compareCodePoints);
  return members;
}

function isTurningOn(state: StateData, chatId: Id): boolean {
  const chat = mapGet(state.chats, chatId);
  return chat !== undefined && chat.turning !== null && chat.turning.on;
}

/** What the screen of a chat is drawn with. */
export function seen(state: StateData, chatId: Id, withId: Id): Seen {
  const restarts = newStringMap<number>();
  for (const user of membersOf(state, withId)) {
    mapSet(restarts, user, restartsOf(state, user));
  }
  return {
    encrypted:
      mode(state, chatId).type !== 'readable' || isTurningOn(state, chatId),
    restarts,
  };
}

/** 2.8, `Write`. */
export function writeEvent(
  state: StateData,
  message: Id,
  chatId: Id,
  withId: Id,
  seenValue: Seen,
): void {
  if (mapGet(state.outbox, message) !== undefined) return;
  chatEntry(state, chatId, withId);
  meet(state, withId);
  const encrypted =
    seenValue.encrypted ||
    mode(state, chatId).type !== 'readable' ||
    isTurningOn(state, chatId);
  mapSet(state.outbox, message, {
    chat: chatId,
    encrypted,
    seen: cloneNumberMap(seenValue.restarts),
    rounds: 0,
  });
}

/** 2.8, `TapRetry`. */
export function retryEvent(state: StateData, message: Id): void {
  const draft = mapGet(state.outbox, message);
  if (draft === undefined) return;
  draft.rounds = 0;
  const chatId = draft.chat;
  task(state, { type: 'fetch_lists', user: state.own.user });
  const chat = mapGet(state.chats, chatId);
  if (chat !== undefined) {
    task(state, { type: 'fetch_lists', user: chat.with });
  }
  task(state, { type: 'fetch_records', chat: chatId });
}

/** 2.8, `TapSend`: `seen` is what was on the screen. */
export function tapSendEvent(state: StateData, message: Id, seenValue: Seen): void {
  const draft = mapGet(state.outbox, message);
  if (draft !== undefined) {
    draft.seen = cloneNumberMap(seenValue.restarts);
    retryEvent(state, message);
  }
}

/** What "Use the devices the server has now" is about: a tap says it back, exactly as it was shown. */
export interface DevicesOffer {
  readonly user: Id;
  readonly head: Head | null;
  readonly claims: readonly Head[];
  readonly claims_over: boolean;
  readonly offered: Head | null;
}

/** Null: there is nothing of this person's to use. */
export function devicesOffer(state: StateData, user: Id): DevicesOffer | null {
  const person = mapGet(state.people, user);
  if (person === undefined) return null;
  const newest = personNewest(person);
  const offered = person.offered === null ? null : listHead(person.offered);
  const claims = person.claims.map((claim) => ({ ...claim.head }));
  const usable =
    claims.length > 0 ||
    person.claims_over ||
    (user !== state.own.user && offered !== null && offered.number > 0);
  if (!usable) return null;
  return { user, head: newest === null ? null : listHead(newest), claims, claims_over: person.claims_over, offered };
}

/** 2.8, `TapUseServerDevices`: only for what was on the screen. */
export function tapUseServerDevicesEvent(
  state: StateData,
  user: Id,
  head: Head | null,
  claims: readonly Head[],
  claimsOver: boolean,
  offered: Head | null,
  message: Id | null,
): Answer {
  const mine = user === state.own.user;
  const person = personEntry(state, user);
  const newest = personNewest(person);
  const goneBy = newest === null ? null : listHead(newest);
  const theirs = person.offered === null ? null : listHead(person.offered);
  const held = person.claims.map((claim) => claim.head);
  const usable =
    claims.length > 0 ||
    claimsOver ||
    (!mine && offered !== null && offered.number > 0);
  const same =
    sameValue(held, claims) &&
    person.claims_over === claimsOver &&
    sameValue(theirs, offered) &&
    sameValue(goneBy, head);
  if (!same || !usable) return { type: 'stale' };
  person.claims = [];
  person.claims_over = false;
  if (mine) {
    if (state.own.status === 'stopped') {
      task(state, { type: 'new_keys', keep_old: true });
    }
  } else {
    const taken = person.offered;
    person.offered = null;
    if (taken !== null && taken.entries.length > 0) {
      personReplace(person, taken);
    } else {
      person.restarts = bump(person.restarts);
    }
    line(state, user);
  }
  const restarts = restartsOf(state, user);
  if (message !== null) {
    const draft = mapGet(state.outbox, message);
    if (draft !== undefined) {
      mapSet(draft.seen, user, restarts);
      draft.rounds = 0;
    }
  }
  return { type: 'none' };
}

/** 2.8, `Refused`. A server that says "encrypted" has shown the chat to be. */
export function refusedEvent(
  state: StateData,
  message: Id,
  why: Refusal,
): void {
  const draft = mapGet(state.outbox, message);
  if (draft === undefined) return;
  const rounds = draft.rounds;
  const chat = draft.chat;
  retryEvent(state, message);
  const again = mapGet(state.outbox, message);
  if (again !== undefined) again.rounds = bump(rounds);
  if (why === 'stale') {
    const key = mapGet(state.keys, chat);
    if (key !== undefined) key.stale = true;
  }
  if (why === 'encrypted') {
    const entry = mapGet(state.chats, chat);
    if (entry !== undefined) chatEncrypt(entry);
  }
}

export function doneEvent(state: StateData, message: Id): void {
  mapDelete(state.outbox, message);
}

type GateResult =
  | { readonly ok: true; readonly draft: Draft; readonly sealing: Sealing | null }
  | { readonly ok: false; readonly blocked: Blocked };

function blocked(why: Blocked): GateResult {
  return { ok: false, blocked: why };
}

function gate(state: StateData, message: Id, now: number): GateResult {
  const draft = mapGet(state.outbox, message);
  if (draft === undefined) return blocked({ why: 'no_draft' });
  const chat = mapGet(state.chats, draft.chat);
  if (chat === undefined) return blocked({ why: 'no_draft' });
  const members = membersOf(state, chat.with);
  const tried = draft.rounds >= STALE_ROUNDS;
  if (modeOf(state, chat).type === 'readable') {
    if (isTurningOn(state, draft.chat)) return blocked({ why: 'turning_on' });
    if (!draft.encrypted && finishing(state, chat)) {
      return blocked({ why: 'finishing_setup' });
    }
    if (!draft.encrypted) {
      return tried
        ? blocked({ why: 'could_not_send' })
        : { ok: true, draft: cloneDraft(draft), sealing: null };
    }
  }
  if (state.own.unreadable) return blocked({ why: 'no_keys' });
  if (state.own.status !== 'listed') {
    if (state.own.status === 'unstarted' || state.own.status === 'waiting') {
      return blocked({ why: 'waiting' });
    }
    if (state.own.status === 'stopped') return blocked({ why: 'stopped' });
    return blocked({ why: 'removed' });
  }
  if (removingActive(state).length > 0) return blocked({ why: 'removing' });
  const person = (user: Id) =>
    mapGet(state.people, user);
  const first = (test: (user: Id) => boolean): Id | null => {
    for (const user of members) {
      if (test(user)) return user;
    }
    return null;
  };
  let found = first((user) => {
    const entry = person(user);
    return (
      (entry !== undefined && entry.too_new) || chat.rest === 'too_new'
    );
  });
  if (found !== null) return blocked({ why: 'too_new', user: found });
  found = first((user) => {
    const seenValue = mapGet(draft.seen, user);
    return restartsOf(state, user) !== (seenValue === undefined ? 0 : seenValue);
  });
  if (found !== null) return blocked({ why: 'started_over', user: found });
  found = first((user) => {
    const entry = person(user);
    return entry !== undefined && personClaimed(entry);
  });
  if (found !== null) return blocked({ why: 'checking', user: found });
  found = first((user) => {
    const entry = person(user);
    return entry !== undefined && entry.offered !== null;
  });
  if (found !== null) return blocked({ why: 'server_lost', user: found });
  if (chat.records.length === 0) return blocked({ why: 'no_record' });
  const record = recordPoint(chat.records[chat.records.length - 1]);
  const heads = newStringMap<Head>();
  const sealTo: [Id, Id][] = [];
  for (const user of members) {
    const entry = person(user);
    const list = entry === undefined ? null : personNewest(entry);
    if (list === null) return blocked({ why: 'no_list', user });
    mapSet(heads, user, listHead(list));
    for (const device of listActive(list).keys()) {
      sealTo.push([user, device]);
    }
  }
  if (tried) return blocked({ why: 'could_not_send' });
  const heldKey = mapGet(state.keys, draft.chat);
  const useKey =
    heldKey !== undefined &&
    !heldKey.stale &&
    sameValue(heldKey.record, record) &&
    sameValue(heldKey.heads, heads) &&
    heldKey.uses < KEY_USES &&
    now >= heldKey.made_at &&
    now - heldKey.made_at < KEY_SECONDS
      ? heldKey.key
      : null;
  return {
    ok: true,
    draft: cloneDraft(draft),
    sealing: { key: useKey, record, heads, sealTo },
  };
}

/** The one gate. Asked at the moment of sending, every time. */
export function outgoing(
  state: State,
  message: Id,
  now: number,
): Unsaved<Gate> {
  readState(state);
  checkText(message, 'message');
  checkNumber(now, 'now');
  const working = cloneState(takeState(state));
  const result = gate(working, message, now);
  let answer: Gate;
  if (result.ok) {
    if (result.sealing !== null && result.sealing.key !== null) {
      const key = mapGet(working.keys, result.draft.chat);
      if (key !== undefined) key.uses = bump(key.uses);
    }
    const plan = new Plan(MADE, {
      message,
      draft: result.draft,
      sealing: result.sealing,
      now,
      used: false,
    });
    answer = { kind: 'send', plan };
  } else {
    answer = { kind: 'blocked', blocked: result.blocked };
  }
  return makeUnsaved(working, answer);
}

/** The new key of a plan was uploaded, or is about to be. */
export function keyMade(
  state: State,
  plan: Plan,
  key: Mark,
): Unsaved<null> {
  readState(state);
  const planState = livePlan(plan);
  checkText(key, 'key');
  const working = cloneState(takeState(state));
  if (planState.sealing !== null) {
    const use: KeyUse = {
      key,
      record: clonePoint(planState.sealing.record),
      heads: cloneHeadsMap(planState.sealing.heads),
      uses: 1,
      made_at: Math.min(planState.now, MAX_NUMBER),
      stale: false,
    };
    mapSet(working.keys, planState.draft.chat, use);
  }
  return makeUnsaved(working, null);
}

function stillGoodFor(state: StateData, planState: PlanState, now: number): boolean {
  const result = gate(state, planState.message, now);
  if (!result.ok) return false;
  if (!sameValue(result.draft, planState.draft)) return false;
  if (planState.sealing === null) return result.sealing === null;
  if (result.sealing === null) return false;
  const ours = planState.sealing;
  let sameKey = true;
  if (ours.key !== null) {
    const held = mapGet(state.keys, result.draft.chat);
    sameKey =
      held !== undefined && held.key === ours.key && !held.stale;
  }
  return (
    sameKey &&
    sameValue(ours.record, result.sealing.record) &&
    sameValue(ours.heads, result.sealing.heads)
  );
}

/** Whether the gate still says what the plan says. */
export function stillGood(state: State, plan: Plan, now: number): boolean {
  const data = readState(state);
  const planState = livePlan(plan);
  checkNumber(now, 'now');
  return stillGoodFor(data, planState, now);
}

/** The last question before posting. The plan comes back if the answer is no. */
export function release(
  state: State,
  plan: Plan,
  now: number,
): ReleaseResult {
  const data = readState(state);
  const planState = livePlan(plan);
  checkNumber(now, 'now');
  if (!stillGoodFor(data, planState, now)) return { ok: false, plan };
  let key: Mark | null;
  if (planState.sealing === null) {
    key = null;
  } else {
    const held = mapGet(data.keys, planState.draft.chat);
    if (
      held === undefined ||
      held.stale ||
      !sameValue(held.record, planState.sealing.record) ||
      !sameValue(held.heads, planState.sealing.heads)
    ) {
      return { ok: false, plan };
    }
    key = held.key;
  }
  planState.used = true;
  return { ok: true, release: new Release(MADE, planState.message, key) };
}

/** No device and no recovery key of this person is active. */
export function nobodyCanRead(state: StateData, user: Id): boolean {
  const person = mapGet(state.people, user);
  if (person === undefined) return true;
  const list = personNewest(person);
  if (list === null) return true;
  return listActive(list).size === 0;
}

/** Whether an older key, with `ownHead` for me in its header, may be sealed to `target`. */
export function mayHandOver(
  state: StateData,
  ownHead: Head,
  target: Id,
): boolean {
  const person = mapGet(state.people, state.own.user);
  if (person === undefined) return false;
  const list = personNewest(person);
  if (list === null) return false;
  if (!vouches(state)) return false;
  if (isRemoving(state, target)) return false;
  if (!listActive(list).has(target)) return false;
  return (
    !headAfter(ownHead, listHead(list)) ||
    person.lists.some((item) => listContains(item, ownHead))
  );
}

/** Whether this device may seal such a key to `target` by itself. */
export function mayRepair(
  state: StateData,
  ownHead: Head,
  target: Id,
): boolean {
  if (!mayHandOver(state, ownHead, target)) return false;
  const person = mapGet(state.people, state.own.user);
  if (person === undefined) return false;
  return person.lists.some(
    (list) =>
      listContains(list, ownHead) &&
      listActiveAt(list, ownHead.number).has(target),
  );
}

/** Whether this is an active app device of `user`, on the newest list accepted. */
export function isAppDevice(
  state: StateData,
  user: Id,
  device: Id,
): boolean {
  const person = mapGet(state.people, user);
  if (person === undefined) return false;
  const list = personNewest(person);
  if (list === null) return false;
  return listAppActive(list, device);
}

/** Whether it was an active app device at `head`, on an accepted list. */
export function isAppDeviceAt(
  state: StateData,
  user: Id,
  head: Head,
  device: Id,
): boolean {
  const person = mapGet(state.people, user);
  if (person === undefined) return false;
  for (const list of person.lists) {
    if (!listContains(list, head)) continue;
    const entry = listActiveAt(list, head.number).get(device);
    return entry !== undefined && entry.role === 'app';
  }
  return false;
}

/** What to show for a sealed row with the key `key`. */
export function opening(
  state: StateData,
  key: Mark,
  found: Seals,
): Opening {
  if (found.too_new) return 'too_new';
  // A seal that opens wins over the count, and a key that is not counted has
  // no tries used.
  const tries = mapGet(state.own.bad_seals, key);
  if (!found.sealed && tries !== undefined && tries > BAD_SEAL_TRIES) {
    return 'damaged';
  }
  if (
    state.own.unreadable ||
    !(state.own.status === 'listed' || state.own.status === 'stopped') ||
    !found.author_known ||
    !found.sealed
  ) {
    return 'waiting';
  }
  return found.damaged ? 'damaged' : 'open';
}
