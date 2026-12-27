/** A device of `me` in a chat with `pat`, as the hand-written rules tests use it. */
import * as rules from '../../e2ee/rules';
import { stateDataForTest } from '../../e2ee/rules/testing';
import { listFactForTest, recordFactForTest } from './rulesFacts';

export const entry = (
  hash: string,
  kind: rules.EntryKind,
  device: string,
  by: string,
): rules.Entry => ({ hash, kind, role: 'app', device, seal: `s-${device}`, by });

export const mineEntries = () => [entry('f1', 'first', 'd1', 'd1'), entry('a2', 'add', 'd2', 'd1')];
export const patsEntries = () => [entry('g1', 'first', 'p1', 'p1'), entry('g2', 'add', 'p2', 'p1')];

export const listOf = (generation: number, entries: rules.Entry[]) =>
  listFactForTest({ generation, entries });
export const mine = () => listOf(10, mineEntries());
export const pats = () => listOf(20, patsEntries());

export const on = () =>
  recordFactForTest({
    number: 1,
    hash: 'r1',
    kind: 'on',
    user: 'pat',
    device: 'p1',
    generation: 20,
    bytes: 'r1',
  });

export const data = stateDataForTest;

export async function saved<T>(unsaved: rules.Unsaved<T>) {
  const result = await unsaved.save(async () => {});
  if (!result.ok) throw result.error;
  return result;
}

export const step = async (state: rules.State, event: rules.Event) =>
  (await saved(rules.apply(state, event))).state;

export const lists = (state: rules.State, user: string, fact: rules.ListFact) =>
  step(state, { type: 'lists', user, lists: [fact], now: 1000, clock: 1000 });

export async function people() {
  const state = rules.newState('me', 'd1', 's-d1');
  return lists(await lists(state, 'me', mine()), 'pat', pats());
}

export async function ready() {
  return step(await people(), {
    type: 'records',
    chat: 'c',
    with: 'pat',
    chain: [on()],
    rest: null,
  });
}

export const write = (state: rules.State, message = 'm') =>
  step(state, {
    type: 'write',
    message,
    chat: 'c',
    with: 'pat',
    seen: rules.seen(state, 'c', 'pat'),
  });

export async function planOf(state: rules.State, message = 'm', now = 2000) {
  const result = await saved(rules.outgoing(state, message, now));
  if (result.value.kind !== 'send') throw new Error(JSON.stringify(result.value));
  return { state: result.state, plan: result.value.plan };
}

export const keyMade = async (state: rules.State, plan: rules.Plan, key: string) =>
  (await saved(rules.keyMade(state, plan, key))).state;

/** A ready chat with a message `m` and a plan for a new key. */
export async function planned() {
  return planOf(await write(await ready()));
}
