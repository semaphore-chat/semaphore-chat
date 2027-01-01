// @vitest-environment node
/** Limits, ties and getters that no shared case reaches. */
import { describe, expect, it } from 'vitest';
import { e2ee } from '@semaphore-chat/shared';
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
    [999, 1000],
    [1000, 1000],
  ])('with %i bad keys, holds %i after a new one, which is not damaged', async (count, held) => {
    let state = await people();
    for (let i = 0; i < count; i++) data(state).own.bad_seals[`k${i}`] = 1;
    state = await step(state, { type: 'bad_seal', key: 'new' });
    expect(Object.keys(rules.own(state).bad_seals)).toHaveLength(held);
    expect(rules.opening(state, 'new', { ...OK, sealed: false })).toBe('waiting');
    expect(rules.opening(state, 'new', OK)).toBe('open');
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

  it('takes the server’s devices for exactly what was shown', async () => {
    const state = await people();
    data(state).own.status = 'stopped';
    data(state).people.me.claims_over = true;
    const offer = rules.devicesOffer(state, 'me')!;
    expect(offer).toMatchObject({ user: 'me', claims_over: true });
    const tap = async (from: typeof state, more: object) => {
      const saved = await rules
        .apply(from, { type: 'tap_use_server_devices', ...offer, ...more, message: null })
        .save(async () => {});
      if (!saved.ok) throw saved.error;
      return saved;
    };
    const stale = await tap(state, { claims_over: false });
    expect(stale.value.type).toBe('stale');
    expect((await tap(stale.state, {})).value.type).not.toBe('stale');
  });

  it('does not name a device as added by itself', async () => {
    const state = await people();
    expect(rules.addedBy(state, 'd1')).toEqual(['d2']);
  });
});

describe('a full note', () => {
  const uuid = (n: number) => `00000000-0000-4000-8000-${n.toString(16).padStart(12, '0')}`;
  const bytes = (n: number) => e2ee.uuidToBytes(uuid(n))!;
  const hash = new Uint8Array(32) as e2ee.Hash;

  /** The rules' note, through the writer of the format and its reader. */
  const carried = (state: rules.State) => {
    const note = rules.note(state);
    const json = e2ee.encodeHandoverJson({
      chats: note.chats.map(([chat, , point]) => ({
        chat: e2ee.uuidToBytes(chat) as e2ee.ChatId,
        number: point.number,
        hash,
      })),
      people: note.people.map(([user]) => ({
        user: e2ee.uuidToBytes(user) as e2ee.UserId,
        lists: [{ generation: 20, number: 1, hash }],
      })),
      leftOut: note.left_out,
    });
    const read = e2ee.decodeHandoverJson(json);
    if ('outcome' in read) throw new Error(read.reason);
    return read.handover;
  };

  it('keeps the people in contact last', async () => {
    const state = await people();
    const pat = data(state).people.pat;
    data(state).people = {};
    for (let i = 0; i < 1000; i++) data(state).people[uuid(i)] = { ...pat, met: i + 1 };
    const kept = carried(state).people.map((person) => person.user);
    expect(kept.length).toBeLessThan(1000);
    expect(kept).toEqual(kept.map((_, i) => bytes(999 - i)));
  });

  it('keeps the chats of the people in contact last, and counts the others', async () => {
    const state = await people();
    const pat = data(state).people.pat;
    for (let i = 0; i < 1000; i++) {
      data(state).people[uuid(i)] = { ...pat, met: i + 1 };
      data(state).chats[uuid(i)] = {
        with: uuid(i),
        records: [],
        named: { number: 1, hash: e2ee.bytesToBase64Url(hash) },
        was_on: true,
        let_go: false,
        rest: null,
        turning: null,
      };
    }
    data(state).own.left_out = 2;
    const read = carried(state);
    const kept = read.chats.map((chat) => chat.chat);
    expect(kept.length).toBeGreaterThan(300);
    expect(kept).toEqual(kept.map((_, i) => bytes(999 - i)));
    expect(read.leftOut).toBe(2 + 1000 - kept.length);
  });
});
