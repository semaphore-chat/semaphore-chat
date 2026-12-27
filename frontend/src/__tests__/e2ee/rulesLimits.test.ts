// @vitest-environment node
/** Limits, ties and getters that no shared case reaches. */
import { describe, expect, it } from 'vitest';
import * as rules from '../../e2ee/rules';
import { headerFactForTest } from './rulesFacts';
import { data, entry, listOf, lists, mine, mineEntries, people, step } from './rulesSetup';

const OK = { author_known: true, sealed: true, too_new: false, damaged: false };
const head = (number: number, hash: string) => ({ generation: 20, number, hash });
const filled = (count: number) =>
  Array.from({ length: count }, (_, i) => ({ device: `x${i}`, generation: 10 }));

describe('limits', () => {
  it('caps a generation from the time at 32 bits', async () => {
    const time = 2 ** 40;
    const state = await step(rules.newState('me', 'd1', 's-d1'), {
      type: 'lists',
      user: 'me',
      lists: [],
      now: time,
      clock: time,
    });
    const start = rules.todo(state).map((task) => task.do).find((a) => a.type === 'start_list');
    expect(start).toMatchObject({ generation: 0xffffffff });
  });

  it('keeps at most 4096 entries in older lists', async () => {
    const state = await people();
    const long = (generation: number) => ({
      generation,
      entries: Array.from({ length: 3000 }, (_, i) =>
        entry(`${generation}-${i}`, 'add', `e${i}`, 'p1'),
      ),
    });
    data(state).people.pat.lists.unshift(long(1), long(2));
    const next = await lists(state, 'pat', listOf(30, [entry('n', 'first', 'p1', 'p1')]));
    expect(rules.person(next, 'pat')?.lists.map((l) => l.generation)).toEqual([2, 20, 30]);
  });

  it('keeps at most 16 contradicted heads', async () => {
    let state = await people();
    for (let i = 0; i < 17; i++) {
      state = await step(state, {
        type: 'header',
        header: headerFactForTest({
          chat: 'c',
          with: 'pat',
          user: 'me',
          device: 'd1',
          heads: { me: { generation: 10, number: 2, hash: 'a2' }, pat: head(2, `bad${i}`) },
          record: { number: 1, hash: 'r1' },
        }),
      });
    }
    const contradicted = rules.person(state, 'pat')?.contradicted ?? [];
    expect(contradicted.map((c) => c.head.hash)).toEqual(
      Array.from({ length: 16 }, (_, i) => `bad${i + 1}`),
    );
  });

  it('takes no more than 1024 removals from a tap', async () => {
    const state = await people();
    data(state).own.removing = filled(1024);
    const next = await step(state, { type: 'tap_remove', device: 'd2' });
    expect(rules.own(next).removing).toHaveLength(1024);
    expect(rules.todo(next).some((task) => task.do.type === 'end_session')).toBe(false);
  });

  it.each([
    [1022, true],
    [1023, false],
  ])('with %i other removals, takes what a removed device added: %s', async (count, taken) => {
    const state = await people();
    data(state).own.removing = [{ device: 'd2', generation: 10 }, ...filled(count)];
    const next = await lists(
      state,
      'me',
      listOf(10, [...mineEntries(), entry('a3', 'add', 'd3', 'd2')]),
    );
    expect(rules.own(next).removing.some((r) => r.device === 'd3')).toBe(taken);
  });

  it.each([
    [999, 'open'],
    [1000, 'damaged'],
  ])('with %i bad keys, shows a new one as %s', async (count, shown) => {
    const state = await people();
    for (let i = 0; i < count; i++) data(state).own.bad_seals[`k${i}`] = 1;
    expect(rules.opening(state, 'new', OK)).toBe(shown);
  });
});

describe('ties and order', () => {
  it('writes the last of two claims of one number into the note', async () => {
    const state = await people();
    data(state).people.pat.claims = [
      { head: head(3, 'one'), by: 'pat' },
      { head: head(3, 'two'), by: 'pat' },
    ];
    const found = rules.note(state).people.find(([user]) => user === 'pat');
    expect(found?.[1].hash).toBe('two');
  });

  it('orders ids by code point', async () => {
    let state = rules.newState('me', 'd1', 's-d1');
    for (const user of ['\u{10000}', '\uffff']) {
      state = await lists(state, user, mine());
    }
    expect(rules.note(state).people.map(([user]) => user)).toEqual(['\uffff', '\u{10000}']);
  });
});

describe('getters', () => {
  it.each([
    [true, 'forked'],
    [false, 'started_over'],
  ])('says why it stopped (more claims than kept: %s)', async (over, why) => {
    const state = await people();
    data(state).own.status = 'stopped';
    data(state).people.me.claims_over = over;
    expect(rules.stoppedBy(state)).toBe(why);
  });

  it('does not name a device as added by itself', async () => {
    const state = await people();
    expect(rules.addedBy(state, 'd1')).toEqual(['d2']);
  });
});
