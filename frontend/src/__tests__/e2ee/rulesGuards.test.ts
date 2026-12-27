// @vitest-environment node
/**
 * What the types of the rules promise at run time: a change uses its state up,
 * bad values are refused before anything happens, and plans, releases and
 * facts are made only by the module.
 */
import { describe, expect, it } from 'vitest';
import { e2ee } from '@semaphore-chat/shared';
import * as crypto from '../../e2ee/crypto';
import { signLabeled } from '../../e2ee/crypto/keys';
import * as rules from '../../e2ee/rules';
import { consentFactForTest, headerFactForTest } from './rulesFacts';
import {
  data,
  keyMade,
  mine,
  on,
  people,
  planOf,
  planned,
  ready,
  saved,
  step,
  write,
} from './rulesSetup';

const HEAD = { generation: 10, number: 2, hash: 'a2' };
const SEALS = { author_known: true, sealed: true, too_new: false, damaged: false };
const consent = () => consentFactForTest({ device: 'd2', identity: 'f1' });
const NOTHING: rules.Event = { type: 'tap_sign_out_keep' };

/** Everything that takes a state, with good values otherwise. */
function uses(plan: rules.Plan): [string, (state: rules.State) => unknown][] {
  return [
    ['apply', (s) => rules.apply(s, NOTHING)],
    ['outgoing', (s) => rules.outgoing(s, 'm', 2000)],
    ['keyMade', (s) => rules.keyMade(s, plan, 'k')],
    ['stillGood', (s) => rules.stillGood(s, plan, 2000)],
    ['release', (s) => rules.release(s, plan, 2000)],
    ['own', (s) => rules.own(s)],
    ['chat', (s) => rules.chat(s, 'c')],
    ['person', (s) => rules.person(s, 'me')],
    ['draft', (s) => rules.draft(s, 'm')],
    ['todo', (s) => rules.todo(s)],
    ['stoppedBy', (s) => rules.stoppedBy(s)],
    ['addedBy', (s) => rules.addedBy(s, 'd1')],
    ['counts', (s) => rules.counts(s, on())],
    ['mode', (s) => rules.mode(s, 'c')],
    ['seen', (s) => rules.seen(s, 'c', 'pat')],
    ['askAbout', (s) => rules.askAbout(s, 'd2', consent())],
    ['note', (s) => rules.note(s)],
    ['nobodyCanRead', (s) => rules.nobodyCanRead(s, 'me')],
    ['mayHandOver', (s) => rules.mayHandOver(s, HEAD, 'd2')],
    ['mayRepair', (s) => rules.mayRepair(s, HEAD, 'd2')],
    ['isAppDevice', (s) => rules.isAppDevice(s, 'me', 'd1')],
    ['isAppDeviceAt', (s) => rules.isAppDeviceAt(s, 'me', HEAD, 'd1')],
    ['opening', (s) => rules.opening(s, 'k', SEALS)],
  ];
}

describe('a state', () => {
  it('is an empty frozen object', async () => {
    const state = await ready();
    expect(Object.isFrozen(state)).toBe(true);
    expect(Reflect.ownKeys(state)).toEqual([]);
  });

  const changes: [string, (s: rules.State, plan: rules.Plan) => unknown][] = [
    ['apply', (s) => rules.apply(s, NOTHING)],
    ['outgoing', (s) => rules.outgoing(s, 'm', 2000)],
    ['keyMade', (s, plan) => rules.keyMade(s, plan, 'k')],
  ];

  it.each(changes)('is used up by %s, before the save', async (_name, change) => {
    const p = await planned();
    change(p.state, p.plan);
    for (const [name, use] of uses(p.plan)) {
      expect(() => use(p.state), name).toThrow('used up');
    }
    await expect(
      rules.readRecords(
        p.state,
        new Uint8Array(16) as e2ee.ChatId,
        new Uint8Array(16) as e2ee.UserId,
        new Uint8Array(16) as e2ee.UserId,
        [],
        [],
      ),
    ).rejects.toThrow('used up');
  });

  it('stays used when the save failed, and the same unsaved saves it', async () => {
    const p = await planned();
    const header = headerFactForTest({
      chat: 'c',
      with: 'pat',
      user: 'pat',
      device: 'p1',
      heads: { me: HEAD, pat: { generation: 20, number: 2, hash: 'g2' } },
      record: { number: 1, hash: 'r1' },
    });
    const unsaved = rules.apply(p.state, { type: 'header', header });
    const failed = await unsaved.save(async () => {
      throw new Error('disk full');
    });
    expect(failed.ok).toBe(false);
    expect(() => rules.release(p.state, p.plan, 2001)).toThrow('used up');
    const result = await saved(unsaved);
    expect(rules.own(result.state).status).toBe('listed');
  });

  it('cannot be made by hand', () => {
    const forged = Object.freeze({}) as rules.State;
    expect(() => rules.own(forged)).toThrow(TypeError);
  });
});

describe('bad values', () => {
  const numbers: [string, unknown][] = [
    ['a fraction', 1766800000.123],
    ['negative', -5],
    ['NaN', NaN],
    ['too large', 2 ** 53],
    ['text', '1'],
    ['null', null],
    ['missing', undefined],
  ];

  it.each(numbers)('refuses a time that is %s, and keeps the state', async (_name, value) => {
    const p = await planned();
    const now = value as number;
    const bad = [
      () => rules.apply(p.state, { type: 'lists', user: 'me', lists: [], now, clock: 1 }),
      () => rules.apply(p.state, { type: 'lists', user: 'me', lists: [], now: 1, clock: now }),
      () =>
        rules.apply(p.state, {
          type: 'tap_start_over',
          proven: true,
          sealed: true,
          now: 0xffffffff,
          clock: now,
        }),
      () => rules.apply(p.state, { type: 'did', id: now }),
      () => rules.outgoing(p.state, 'm', now),
      () => rules.stillGood(p.state, p.plan, now),
      () => rules.release(p.state, p.plan, now),
    ];
    for (const call of bad) expect(call).toThrow(TypeError);
    expect(rules.stillGood(p.state, p.plan, 2000)).toBe(true);
  });

  it('takes the largest whole number', async () => {
    const state = await ready();
    expect(() => rules.apply(state, { type: 'did', id: rules.MAX_NUMBER })).not.toThrow();
  });

  it('refuses undefined and non-strings, and keeps the state', async () => {
    const state = await write(await ready());
    const events: unknown[] = [
      { type: 'records', chat: 'c', with: 'pat', chain: [on()], rest: undefined },
      { type: 'records', chat: 'c', with: 'pat', chain: [on()], rest: 'other' },
      { type: 'failed', id: 1, why: undefined },
      { type: 'failed', id: 1, why: null },
      { type: 'tap_retry', message: 1 },
      { type: 'bad_seal', key: undefined },
      { type: 'tap_write_readable', chat: 'c', with: 'pat', record: undefined },
      { type: 'keys_readable', readable: 'yes' },
      { type: 'write', message: 'm', chat: 'c', with: 'pat', seen: { encrypted: true, restarts: { pat: NaN } } },
      { type: 'refused', message: 'm', why: undefined },
      { type: 'no such event' },
    ];
    for (const event of events) {
      expect(() => rules.apply(state, event as rules.Event)).toThrow(TypeError);
    }
    expect(() => rules.outgoing(state, undefined as unknown as string, 1)).toThrow(TypeError);
    expect(() => rules.newState('me', 'd1', 1 as unknown as string)).toThrow(TypeError);
    expect(rules.draft(state, 'm')).not.toBeNull();
  });

  it('never puts a text that would not load again', async () => {
    for (const spoil of [-1, 1.5, NaN]) {
      const state = await people();
      data(state).own.starting = spoil;
      let puts = 0;
      const unsaved = rules.apply(state, NOTHING);
      await expect(
        unsaved.save(async () => {
          puts++;
        }),
      ).rejects.toThrow('would not load again');
      expect(puts).toBe(0);
    }
  });
});

describe('made only by the module', () => {
  it('refuses the constructors of a plan, a release and an unsaved state', async () => {
    const p = await planned();
    const state = await keyMade(p.state, p.plan, 'k');
    const unsaved = rules.apply(await ready(), NOTHING);
    const release = rules.release(state, p.plan, 2000);
    if (!release.ok) throw new Error('refused');
    for (const made of [p.plan, release.release, unsaved]) {
      const Made = made.constructor as new (...args: unknown[]) => unknown;
      expect(() => new Made({ message: 'm', sealing: null, used: false }, 'k')).toThrow(TypeError);
    }
  });

  it('freezes facts all the way down', () => {
    const fact = mine() as unknown as { entries: { device: string }[] };
    expect(Object.isFrozen(fact)).toBe(true);
    expect(Object.isFrozen(fact.entries[0])).toBe(true);
    expect(() => {
      fact.entries[0].device = 'x';
    }).toThrow(TypeError);
  });

  it('refuses a fact made by hand or of another kind', async () => {
    const state = await ready();
    const copy = { ...(mine() as unknown as object) } as rules.ListFact;
    expect(() =>
      rules.apply(state, { type: 'lists', user: 'me', lists: [copy], now: 1, clock: 1 }),
    ).toThrow('not a list fact');
    expect(() =>
      rules.apply(state, {
        type: 'records',
        chat: 'c',
        with: 'pat',
        chain: [mine() as unknown as rules.RecordFact],
        rest: null,
      }),
    ).toThrow('not a record fact');
    const forged = { device: 'd2', identity: 'f1' } as unknown as rules.ConsentFact;
    expect(() => rules.askAbout(state, 'd2', forged)).toThrow('not a consent fact');
    expect(() => rules.listFactHead(copy)).toThrow('not a list fact');
    await expect(step(state, NOTHING)).resolves.toBeDefined();
  });

  it('reads the bytes of a consent before its first wait', async () => {
    const user = new Uint8Array(16).fill(1) as e2ee.UserId;
    const identity = new Uint8Array(32).fill(2) as e2ee.Hash;
    const seal = new Uint8Array(32).fill(9) as e2ee.SealKey;
    const good = await crypto.signingKeyFromSeed(new Uint8Array(32).fill(5));
    const other = await crypto.signingKeyFromSeed(new Uint8Array(32).fill(6));
    const signature = await signLabeled(
      good,
      'join',
      e2ee.concat(user, identity, new Uint8Array([1, 1]), good.public, seal),
    );
    const sign = good.public.slice() as e2ee.SignKey;
    const first = new Uint8Array(32).fill(3) as e2ee.Hash;
    const list = { user, identity, entries: [{ hash: first }] } as unknown as e2ee.DeviceList;
    const asked = rules.consentFactOf(list, 'app', sign, seal, signature);
    sign.set(other.public);
    identity.fill(7);
    expect(await asked).toEqual({
      device: e2ee.bytesToUuid(await e2ee.deviceId(good.public)),
      identity: e2ee.bytesToBase64Url(new Uint8Array(32).fill(3)),
    });
  });

  it('gives a plan of a readable message no key', async () => {
    const p = await planOf(await write(await people()));
    expect([p.plan.sealed(), p.plan.key()]).toEqual([false, null]);
  });
});
