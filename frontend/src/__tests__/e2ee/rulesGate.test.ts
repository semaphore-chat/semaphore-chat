// @vitest-environment node
/** The last question before posting: `stillGood` and `release` (3.3). */
import { describe, expect, it } from 'vitest';
import * as rules from '../../e2ee/rules';
import {
  data,
  entry,
  keyMade,
  listOf,
  lists,
  mine,
  patsEntries,
  pats,
  planOf,
  planned,
  ready,
  step,
  on,
  write,
} from './rulesSetup';

function refused(state: rules.State, plan: rules.Plan) {
  expect(rules.stillGood(state, plan, 2000)).toBe(false);
  const result = rules.release(state, plan, 2000);
  expect(result.ok).toBe(false);
  // The plan comes back and is not used up.
  if (!result.ok) expect(result.plan).toBe(plan);
  expect(plan.message()).toBe('m');
}

describe('stillGood and release', () => {
  it('numbers every save', async () => {
    let state = rules.newState('me', 'd1', 's-d1');
    const seen: [number, number][] = [];
    for (let i = 0; i < 2; i++) {
      const result = await rules
        .apply(state, { type: 'tap_that_was_me' })
        .save(async (_text, number, stored) => {
          seen.push([number, stored]);
        });
      if (!result.ok) throw result.error;
      state = result.state;
    }
    expect(seen).toEqual([
      [1, 0],
      [2, 1],
    ]);
    expect(data(state).saves).toBe(2);
  });

  it('releases a new key after it is recorded', async () => {
    const p = await planned();
    expect(p.plan.key()).toBeNull();
    expect(p.plan.sealTo()).toHaveLength(4);
    expect(rules.stillGood(p.state, p.plan, 2000)).toBe(true);
    expect(rules.release(p.state, p.plan, 2000).ok).toBe(false);
    const state = await keyMade(p.state, p.plan, 'k1');
    const result = rules.release(state, p.plan, 2000);
    if (!result.ok) throw new Error('refused');
    expect([result.release.message(), result.release.key()]).toEqual(['m', 'k1']);
  });

  it('keeps a plan over unrelated events', async () => {
    const p = await planned();
    let state = await keyMade(p.state, p.plan, 'k1');
    state = await write(state, 'other');
    state = await step(state, { type: 'tap_no', device: 'd9' });
    expect(rules.release(state, p.plan, 2000).ok).toBe(true);
  });

  it('releases a key that this plan used up', async () => {
    const p = await planned();
    const state = await keyMade(p.state, p.plan, 'k1');
    data(state).keys.c.uses = rules.KEY_USES - 1;
    const last = await planOf(state);
    expect(last.plan.key()).toBe('k1');
    expect(rules.release(last.state, last.plan, 2000).ok).toBe(true);
  });

  it('refuses a plan for a key that went stale, and one whose message is done', async () => {
    const p = await planned();
    const again = await planOf(await keyMade(p.state, p.plan, 'k1'));
    let state = await step(again.state, { type: 'refused', message: 'm', why: 'stale' });
    expect(rules.stillGood(state, again.plan, 2000)).toBe(false);
    state = await step(state, { type: 'done', message: 'm' });
    expect(rules.release(state, p.plan, 2000).ok).toBe(false);
  });

  it('refuses a new-key plan once the recorded key is stale', async () => {
    const p = await planned();
    let state = await keyMade(p.state, p.plan, 'k1');
    state = await write(state, 'n');
    state = await step(state, { type: 'refused', message: 'n', why: 'stale' });
    expect(rules.stillGood(state, p.plan, 2000)).toBe(true);
    expect(rules.release(state, p.plan, 2000).ok).toBe(false);
  });

  it('refuses a plan whose draft changed', async () => {
    const p = await planned();
    let state = await keyMade(p.state, p.plan, 'k1');
    state = await step(state, {
      type: 'tap_send',
      message: 'm',
      seen: { encrypted: true, restarts: { someone: 1 } },
    });
    refused(state, p.plan);
  });

  it('refuses a readable plan once the chat is encrypted', async () => {
    let state = rules.newState('me', 'd1', 's-d1');
    state = await lists(await lists(state, 'me', mine()), 'pat', pats());
    const p = await planOf(await write(state));
    expect(p.plan.sealed()).toBe(false);
    expect(rules.stillGood(p.state, p.plan, 2000)).toBe(true);
    state = await step(p.state, {
      type: 'records',
      chat: 'c',
      with: 'pat',
      chain: [on()],
      rest: null,
    });
    refused(state, p.plan);
  });

  it('refuses a plan made before a device was removed', async () => {
    const p = await planned();
    let state = await keyMade(p.state, p.plan, 'k');
    expect(rules.stillGood(state, p.plan, 2000)).toBe(true);
    state = await lists(
      state,
      'pat',
      listOf(20, [...patsEntries(), entry('x', 'remove', 'p2', 'p1')]),
    );
    refused(state, p.plan);
  });

  it('refuses a plan when only a head changed', async () => {
    const p = await planned();
    const again = await planOf(await keyMade(p.state, p.plan, 'k'));
    const state = await lists(
      again.state,
      'pat',
      listOf(20, [...patsEntries(), entry('g3', 'add', 'p3', 'p1')]),
    );
    refused(state, again.plan);
  });

  it('refuses a new-key plan while only a key for other heads is recorded', async () => {
    const p = await planned();
    let state = await keyMade(p.state, p.plan, 'k1');
    state = await lists(
      state,
      'pat',
      listOf(20, [...patsEntries(), entry('g3', 'add', 'p3', 'p1')]),
    );
    const next = await planOf(state);
    expect(next.plan.key()).toBeNull();
    expect(rules.stillGood(next.state, next.plan, 2000)).toBe(true);
    expect(rules.release(next.state, next.plan, 2000).ok).toBe(false);
  });

  it('lets a release be read more than once, as in Rust', async () => {
    const p = await planned();
    const state = await keyMade(p.state, p.plan, 'k1');
    const result = rules.release(state, p.plan, 2000);
    if (!result.ok) throw new Error('refused');
    expect(result.release.key()).toBe('k1');
    expect(result.release.key()).toBe('k1');
    expect(() => rules.release(state, p.plan, 2000)).toThrow('used up');
  });

  it('leaves the state usable', async () => {
    const state = await ready();
    expect(rules.mode(state, 'c').type).toBe('encrypted');
    expect(rules.mode(state, 'c').type).toBe('encrypted');
  });
});
