// @vitest-environment node
/** The device engine against a checking fake server and a fake IndexedDB. */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { QueryClient } from '@tanstack/react-query';
import { e2ee } from '@semaphore-chat/shared';
import * as crypto from '../../../e2ee/crypto';
import { StaleStateError } from '../../../e2ee/device/store';
import { own } from '../../../e2ee/rules';
import {
  Browser,
  eventually,
  FakeServer,
  listed,
  OTHER_USER,
  pairOf,
  removal,
  stored,
  until,
  USER,
  waiting,
  yes,
} from './fakes';

let server: FakeServer;
let browsers: Browser[];

function browser(): Browser {
  const made = new Browser(server);
  browsers.push(made);
  return made;
}

beforeEach(() => {
  server = new FakeServer();
  browsers = [];
});

afterEach(async () => {
  server.after.clear();
  await Promise.all(browsers.map((one) => one.close()));
});

const pair = () => pairOf(browser, server);

describe('a first device', () => {
  it('makes keys, registers once before it starts the list, and asks for lasting storage once', async () => {
    const one = browser();
    const session = server.signIn();
    const engine = one.tab(session);
    const snapshot = await until(engine, listed);
    expect(snapshot.devices).toMatchObject([{ thisDevice: true, role: 'app' }]);
    expect(server.calls.filter((call) => call === 'register' || call === 'createList')).toEqual([
      'register',
      'createList',
    ]);
    const record = (await one.record())!;
    expect(record.keys!.sign.key.extractable).toBe(false);
    expect(record.registered).toMatchObject({ session });
    await engine.stop();

    const again = one.tab(session);
    await until(again, listed);
    expect(again.getSnapshot()).toMatchObject({ deviceId: snapshot.deviceId, lastingStorage: false });
    expect([one.persisted, server.count('register'), server.count('createList')]).toEqual([1, 1, 1]);
  });

  it('waits when another device started the list at the same moment', async () => {
    const other = browser();
    const winner = other.tab(server.signIn());
    const loser = browser();
    const engine = loser.tab(server.signIn());
    await until(winner, (s) => s.phase === 'listed' || s.phase === 'waiting');
    await until(engine, (s) => s.phase === 'listed' || s.phase === 'waiting');
    expect([winner.getSnapshot().phase, engine.getSnapshot().phase].sort()).toEqual([
      'listed',
      'waiting',
    ]);
    expect(server.newest()!.entries).toHaveLength(1);
  });
});

describe('the tap', () => {
  it('yes adds the waiting device, which takes the note', async () => {
    const { a, b, second, device } = await pair();
    expect(await yes(a, device, true)).toEqual({ type: 'none' });
    await until(a, (s) => s.devices.length === 2);
    await eventually(() => server.notes.has(device));
    b.nudge();
    await until(b, (s) => listed(s) && s.devices.length === 2);
    await eventually(async () => !own((await stored(second)).state).awaits_note);
  });

  it('the note carries on how many chats this device’s own note left out', async () => {
    const { first, a, sessionA, second, b, device } = await pair();
    await a.stop();
    const state = JSON.parse((await first.record())!.state);
    state.own.left_out = 3;
    state.saves += 1;
    await first.store.put(USER, JSON.stringify(state), state.saves, state.saves - 1);
    const again = first.tab(sessionA);
    await until(again, (s) => s.waiting.length === 1);
    await yes(again, device, true);
    await eventually(() => server.notes.has(device));
    b.nudge();
    await eventually(async () => own((await stored(second)).state).left_out === 3);
  });

  /** The second device, its own note withheld, has said yes to a third. */
  async function letInWithoutNote() {
    const all = await pair();
    const { a, b, second, device } = all;
    const absent = { ok: false, status: 404, code: null } as const;
    server.faults.set('getNote', Array.from({ length: 200 }, () => absent));
    await yes(a, device, false);
    await eventually(() => server.notes.has(device));
    b.nudge();
    await until(b, (s) => listed(s) && s.devices.length === 2);
    const third = browser();
    const c = third.tab(server.signIn());
    await until(c, waiting);
    await eventually(() => server.devices.size === 3);
    b.nudge();
    const asked = await until(b, (s) => s.waiting.length === 1);
    const newest = asked.waiting[0].id;
    await yes(b, newest, false);
    await eventually(() => server.newest()!.entries.length === 3);
    await until(b, (s) => s.devices.length === 3);
    c.nudge();
    await until(c, listed);
    expect(own((await stored(second)).state).awaits_note).toBe(true);
    return { ...all, third, c, newest };
  }

  it('a device without its own note writes one for the next only once it has it', async () => {
    const { b, second, third, c, newest } = await letInWithoutNote();
    expect(server.notes.has(newest)).toBe(false);
    c.nudge();
    expect(own((await stored(third)).state).awaits_note).toBe(true);
    server.faults.clear();
    b.nudge();
    await eventually(async () => !own((await stored(second)).state).awaits_note);
    await eventually(() => server.notes.has(newest));
    c.nudge();
    await eventually(async () => !own((await stored(third)).state).awaits_note);
  });

  it('signing out keeps the keys while a note this device owes waits for its own', async () => {
    const { b, second, newest } = await letInWithoutNote();
    expect(await b.signOut('ask')).toMatchObject({ type: 'refused' });
    expect((await second.record())!.keys).not.toBeNull();
    expect(server.notes.has(newest)).toBe(false);
    server.faults.clear();
    b.nudge();
    await eventually(() => server.notes.has(newest));
    expect(await b.signOut('ask')).toEqual({ type: 'done' });
  });

  it('takes a note that comes after a 503, while a no to a third device goes through', async () => {
    const { a, b, second, device } = await pair();
    const third = browser();
    const sessionC = server.signIn();
    await until(third.tab(sessionC), waiting);
    await eventually(() => server.devices.size === 3);
    a.nudge();
    const asked = await until(a, (s) => s.waiting.length === 2);
    const other = asked.waiting.find((item) => item.id !== device)!.id;
    server.faults.set('putNote', [{ ok: false, status: 503, code: null }]);
    await yes(a, device, false);
    await eventually(() => server.newest()!.entries.length === 2);
    b.nudge();
    await until(b, (s) => listed(s));
    await a.no(other);
    await eventually(() => !server.sessions.has(sessionC));
    await eventually(() => server.notes.has(device));
    b.nudge();
    await eventually(async () => !own((await stored(second)).state).awaits_note);
    expect(server.count('putNote')).toBe(2);
  });

  it('no ends the waiting device’s session, and it is not asked about again', async () => {
    const { a, sessionB, device } = await pair();
    await a.no(device);
    await eventually(() => !server.sessions.has(sessionB));
    a.nudge();
    await until(a, (s) => s.waiting.length === 0);
    expect(server.newest()!.entries).toHaveLength(1);
  });

  it('no after the device was added takes it off the list again', async () => {
    const { a, sessionB, device } = await pair();
    await yes(a, device, false);
    await until(a, (s) => s.devices.length === 2);
    server.keepSessions = true;
    expect(await a.no(device)).toEqual({ type: 'none' });
    expect(server.newest()!.active).toHaveLength(1);
    expect(server.sessions.has(sessionB)).toBe(false);
    // Off the list: a second no reads again and changes nothing
    const reads = server.count('me');
    expect(await a.no(device)).toEqual({ type: 'none' });
    expect(server.count('me')).toBeGreaterThan(reads);
    expect(server.newest()!.active).toHaveLength(1);
  });

  it('no to a device a list read after it does not name says so', async () => {
    const { a, device } = await pair();
    const reads = server.count('me');
    expect(await a.no(device)).toEqual({ type: 'unlisted' });
    expect(server.count('me')).toBeGreaterThan(reads);
  });

  /** Two listed devices; a third waits and is let in by the second, unheard by the first. */
  async function letInElsewhere() {
    const made = await pair();
    const { a, b, device } = made;
    await yes(a, device, false);
    await until(a, (s) => s.devices.length === 2);
    b.nudge();
    await until(b, (s) => listed(s) && s.devices.length === 2);
    const session = server.signIn();
    await until(browser().tab(session), waiting);
    await eventually(() => server.devices.size === 3);
    a.nudge();
    b.nudge();
    const newest = (await until(a, (s) => s.waiting.length === 1)).waiting[0].id;
    await until(b, (s) => s.waiting.length === 1);
    await yes(b, newest, false);
    await eventually(() => server.newest()!.active.length === 3);
    return { ...made, session, newest };
  }

  it('no takes off the list a device another one let in meanwhile', async () => {
    const { a, session, newest } = await letInElsewhere();
    expect(await a.no(newest)).toEqual({ type: 'none' });
    expect(server.newest()!.active).toHaveLength(2);
    expect(server.sessions.has(session)).toBe(false);
  });

  it('a no that could not be carried out is carried out later, after a restart too', async () => {
    const { a, first, sessionA, newest } = await letInElsewhere();
    server.faults.set('addEntries', Array.from({ length: 50 }, () => ({ ok: false, status: 503, code: null }) as const));
    expect(await a.no(newest)).toMatchObject({ type: 'refused' });
    expect(own((await stored(first)).state).refused).toEqual([newest]);
    await a.stop();
    server.faults.clear();
    first.tab(sessionA);
    await eventually(() => server.newest()!.active.length === 2);
  });

  it('a no given before the list could be read is carried out when it is', async () => {
    const { a, newest } = await letInElsewhere();
    server.faults.set('me', [{ ok: false, status: 503, code: null }]);
    expect(await a.no(newest)).toEqual({ type: 'none' });
    a.nudge();
    await eventually(() => server.newest()!.active.length === 2);
  });

  it('no says only the session ended from a browser that cannot remove', async () => {
    const { b, sessionA } = await pair();
    await b.startOver(null);
    const [listedRow] = [...server.devices.values()].filter((row) => row.status === 'listed');
    server.sessions.set(sessionA, USER);
    expect(await b.no(listedRow.id)).toEqual({ type: 'session_only' });
    expect(server.sessions.has(sessionA)).toBe(false);
    expect(server.newest()!.active).toHaveLength(1);
  });

  /** A yes whose entry gets no answer, sent to the server or not, and is not tried again by itself. */
  async function unanswered(sent: boolean) {
    const made = await pair();
    await made.a.stop();
    const api = server.api(() => made.sessionA);
    let lose = true;
    const engine = made.first.tab(made.sessionA, {
      pauses: [100_000],
      api: {
        ...api,
        addEntries: async (user, body) => {
          if (!lose) return api.addEntries(user, body);
          lose = false;
          if (sent) await api.addEntries(user, body);
          return { ok: false, status: null, code: null };
        },
      },
    });
    await until(engine, (s) => s.waiting.length === 1);
    await yes(engine, made.device, false);
    await eventually(() => !lose && server.newest()!.entries.length === (sent ? 2 : 1));
    return { ...made, engine };
  }

  it('no takes off the list a device whose entry got through unheard', async () => {
    const { engine, device, sessionB } = await unanswered(true);
    server.keepSessions = true;
    expect(await engine.no(device)).toEqual({ type: 'none' });
    expect(server.newest()!.active).toHaveLength(1);
    expect(server.sessions.has(sessionB)).toBe(false);
  });

  it.each([true, false])('no takes back an entry that did not get through (list read: %s)', async (read) => {
    const { engine, device, sessionB } = await unanswered(false);
    if (!read) server.faults.set('me', [{ ok: false, status: 503, code: null }]);
    expect(await engine.no(device)).toEqual({ type: read ? 'unlisted' : 'none' });
    // A failed read holds the tasks up until something is new
    engine.nudge();
    await eventually(() => !server.sessions.has(sessionB));
    await until(engine, (s) => s.waiting.length === 0);
    expect(server.newest()!.entries).toHaveLength(1);
  });

  it('reads again when the list moved on while adding', async () => {
    const { a, device } = await pair();
    server.faults.set('addEntries', [{ ok: false, status: 409, code: 'CONFLICT' }]);
    await yes(a, device, false);
    await until(a, (s) => s.devices.length === 2);
    expect(server.count('addEntries')).toBe(2);
  });

  it('does not repeat an add the server refuses', async () => {
    const { a, first, device } = await pair();
    server.faults.set('addEntries', [{ ok: false, status: 400, code: null }]);
    await yes(a, device, false);
    await eventually(() => server.count('addEntries') === 1);
    await eventually(async () => !(device in own((await stored(first)).state).adding));
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(server.count('addEntries')).toBe(1);
  });
});

describe('a waiting device', () => {
  it('consents again when the list was replaced', async () => {
    const { b, second } = await pair();
    const before = own((await stored(second)).state).device;
    const consent = server.devices.get(before)!.consent;
    // Started over elsewhere: a list of a higher generation
    const other = await crypto.generateDeviceKeys();
    const user = e2ee.uuidToBytes(USER) as e2ee.UserId;
    const entry = await crypto.writeFirstEntry(
      other.keys.sign,
      user,
      server.newest()!.generation + 10,
      other.keys.seal.public,
    );
    const next = await e2ee.readList(user, entry);
    if ('outcome' in next) throw new Error(next.reason);
    server.lists.get(USER)!.push(next);
    b.nudge();
    await eventually(() => server.devices.get(before)!.consent !== consent);
    expect(b.getSnapshot()).toMatchObject({ phase: 'waiting', deviceId: before });
  });
});

describe('sessions', () => {
  it('registers the same keys again after a new sign-in, without a question', async () => {
    const one = browser();
    const session = server.signIn();
    const engine = one.tab(session);
    const before = await until(engine, listed);
    await engine.stop();
    server.sessions.delete(session);
    const next = server.signIn();
    const again = one.tab(next);
    await until(again, listed);
    await eventually(async () => (await one.record())!.registered!.session === next);
    expect(again.getSnapshot()).toMatchObject({ deviceId: before.deviceId, waiting: [] });
    expect([server.count('register'), server.count('createList'), server.count('endSession')]).toEqual(
      [2, 1, 0],
    );
  });

  /** A list made by `a` that then removes the device of `b`. */
  async function removed() {
    const both = await pair();
    await yes(both.a, both.device, false);
    await eventually(() => server.newest()!.entries.length === 2);
    both.b.nudge();
    await until(both.b, listed);
    const publish = await removal(server, both.first, both.device);
    return { ...both, publish };
  }

  it('removed elsewhere, then signed in again: new keys that wait, and no second sign-out', async () => {
    const { b, second, sessionB, publish, device } = await removed();
    await b.stop();
    await publish();
    server.sessions.delete(sessionB);

    const session = server.signIn();
    const again = second.tab(session);
    const snapshot = await until(again, (s) => waiting(s) && s.deviceId !== device);
    await eventually(() => server.devices.get(snapshot.deviceId!)?.sessionId === session);
    expect(server.sessions.has(session)).toBe(true);
    expect(server.count('endSession')).toBe(0);
  });

  it('removed while its session lives: deletes the keys and ends that session only', async () => {
    const { b, second, sessionB, publish } = await removed();
    await publish();

    b.nudge();
    await until(b, (s) => s.phase === 'stopped' && s.why === 'removed');
    await eventually(async () => (await second.store.load(USER)).kind === 'none');
    expect(server.sessions.has(sessionB)).toBe(false);
    expect(server.sessions.size).toBe(1);
    expect(server.count('endSession')).toBe(1);
  });

  it('gives another user nothing of the first one’s, and signing out leaves the store', async () => {
    const one = browser();
    const engine = one.tab(server.signIn());
    const mine = await until(engine, listed);
    await engine.stop();

    const { clearSessionCaches } = await import('../../../utils/clearSessionCaches');
    clearSessionCaches(new QueryClient());
    expect((await one.record())!.keys).not.toBeNull();

    const session = server.signIn(OTHER_USER);
    const other = one.tab(session, { userId: OTHER_USER });
    const theirs = await until(other, listed);
    expect(theirs.deviceId).not.toBe(mine.deviceId);
    expect(theirs.devices).toHaveLength(1);
    expect((await one.record())!.keys).not.toBeNull();
  });
});

describe('two tabs', () => {
  it('one writes, the other follows and takes over', async () => {
    const one = browser();
    const session = server.signIn();
    const channel = () => new BroadcastChannel(`test-${session}`);
    const a = one.tab(session, { channel });
    await until(a, listed);
    const b = one.tab(session, { channel });
    await until(b, (s) => s.phase === 'follower' && s.leader?.phase === 'listed');
    const calls = server.calls.length;
    b.nudge();
    expect(await yes(b, 'nothing', true)).toEqual({ type: 'stale' });
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(server.calls.length).toBe(calls);
    await a.stop();
    await until(b, listed);
    expect(server.count('createList')).toBe(1);
  });

  it('a put with another stored number is rejected', async () => {
    const one = browser();
    await one.store.put(USER, 'first', 1, 0);
    await expect(one.store.put(USER, 'second', 1, 0)).rejects.toBeInstanceOf(StaleStateError);
    await one.store.put(USER, 'second', 2, 1);
  });

  it('does nothing without Web Locks', async () => {
    const one = browser();
    const engine = one.tab(server.signIn(), { locks: null });
    await until(engine, (s) => s.phase === 'stopped' && s.why === 'no_web_locks');
    expect(server.calls).toEqual([]);
    expect((await one.store.load(USER)).kind).toBe('none');
  });
});

describe('the store', () => {
  /** Put `change` over the stored record. */
  async function spoil(one: Browser, change: object): Promise<void> {
    await one.store.patch(USER, change as never);
  }

  async function started() {
    const one = browser();
    const session = server.signIn();
    const engine = one.tab(session);
    await until(engine, listed);
    await engine.stop();
    server.calls = [];
    return { one, session };
  }

  it.each([
    ['damaged', { state: 'not json' }],
    ['damaged', { keys: { version: 1 } }],
    ['damaged', { keys: null }],
    ['too_new', { format: 2 }],
    ['too_new', { state: '{"v":99}' }],
  ])('says %s and makes no keys (%j)', async (why, change) => {
    const { one, session } = await started();
    await spoil(one, change);
    const engine = one.tab(session);
    await until(engine, (s) => s.phase === 'unreadable' && s.why === why);
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(server.calls).toEqual([]);
    expect(await yes(engine, 'x', true)).toBeNull();
  });

  it('tries again when it can not be read, and keeps the keys', async () => {
    const { one, session } = await started();
    const before = (await one.record())!.keys!.sign.public;
    const load = vi.spyOn(one.store, 'load').mockResolvedValue({ kind: 'unreadable' });
    const engine = one.tab(session);
    await until(engine, (s) => s.phase === 'unreadable' && s.why === 'unreadable');
    await eventually(() => load.mock.calls.length === 4);
    await new Promise((resolve) => setTimeout(resolve, 20));
    // Bounded: only something new tries again
    expect(load.mock.calls.length).toBe(4);
    load.mockRestore();
    engine.nudge();
    await until(engine, listed);
    expect((await one.record())!.keys!.sign.public).toEqual(before);
  });

  it('answers each of the four', async () => {
    const one = browser();
    expect((await one.store.load(USER)).kind).toBe('none');
    const broken = new Browser(server);
    const opened = vi.spyOn(broken.factory, 'open').mockImplementation(() => {
      throw new Error('blocked');
    });
    expect((await broken.store.load(USER)).kind).toBe('unreadable');
    opened.mockRestore();
    await new Promise<void>((resolve) => {
      const request = broken.factory.open('semaphore-e2ee', 9);
      request.onsuccess = () => {
        request.result.close();
        resolve();
      };
    });
    expect((await broken.store.load(USER)).kind).toBe('too_new');
  });

  it('saves again after a put that failed, before anything is sent', async () => {
    const one = browser();
    const real = one.store.put.bind(one.store);
    const sentBefore: number[] = [];
    const put = vi.spyOn(one.store, 'put').mockImplementation(async (...args) => {
      sentBefore.push(server.calls.length);
      if (sentBefore.length === 1) throw new Error('quota');
      await real(...args);
    });
    await until(one.tab(server.signIn()), listed);
    expect(put.mock.calls[0]).toEqual(put.mock.calls[1]);
    expect(sentBefore.slice(0, 2)).toEqual([0, 0]);
  });

  it('loads again and applies the event again when something else wrote', async () => {
    const one = browser();
    const session = server.signIn();
    const engine = one.tab(session);
    await until(engine, listed);
    const record = (await one.record())!;
    const state = JSON.parse(record.state) as { saves: number };
    state.saves += 1;
    await one.store.put(USER, JSON.stringify(state), state.saves, record.saves);
    const put = vi.spyOn(one.store, 'put');
    engine.nudge();
    await eventually(() => put.mock.calls.length >= 2);
    await eventually(async () => (await one.record())!.saves === state.saves + 1);
  });
});

describe('retries', () => {
  it('tries again after no answer, a bounded number of times, and again after a restart', async () => {
    const one = browser();
    const session = server.signIn();
    server.faults.set(
      'createList',
      Array.from({ length: 4 }, () => ({ ok: false, status: null, code: null }) as const),
    );
    const engine = one.tab(session);
    await eventually(() => server.count('createList') === 4);
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(server.count('createList')).toBe(4);
    expect(engine.getSnapshot().phase).toBe('starting');
    await engine.stop();
    await until(one.tab(session), listed);
    expect(server.count('createList')).toBe(5);
  });

  it.each([429, 500])('goes on after a %i', async (status) => {
    server.faults.set('me', [{ ok: false, status, code: null }]);
    server.faults.set('register', [{ ok: false, status, code: null }]);
    await until(browser().tab(server.signIn()), listed);
    expect(server.count('register')).toBe(2);
  });

  it('gives a refusal to the rules and does not repeat it', async () => {
    server.faults.set('createList', [{ ok: false, status: 400, code: null }]);
    const engine = browser().tab(server.signIn());
    await eventually(() => server.count('createList') === 1);
    await new Promise((resolve) => setTimeout(resolve, 30));
    expect(server.count('createList')).toBe(1);
    expect(engine.getSnapshot().phase).toBe('starting');
    engine.nudge();
    await until(engine, listed);
  });
});
