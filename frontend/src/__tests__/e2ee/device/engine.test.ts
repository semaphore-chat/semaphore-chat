// @vitest-environment node
/** The device engine against a checking fake server and a fake IndexedDB. */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { QueryClient } from '@tanstack/react-query';
import { e2ee } from '@semaphore-chat/shared';
import * as crypto from '../../../e2ee/crypto';
import { StaleStateError } from '../../../e2ee/device/store';
import { own, todo } from '../../../e2ee/rules';
import { Browser, eventually, FakeServer, OTHER_USER, until, USER } from './fakes';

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

const listed = (snapshot: { phase: string }) => snapshot.phase === 'listed';
const waiting = (snapshot: { phase: string }) => snapshot.phase === 'waiting';

/** A first device that started the list, and a second that waits for it. */
async function pair() {
  const first = browser();
  const a = first.tab(server.signIn());
  await until(a, listed);
  const second = browser();
  const sessionB = server.signIn();
  const b = second.tab(sessionB);
  await until(b, waiting);
  await eventually(() => [...server.devices.values()].some((row) => row.status === 'waiting'));
  a.nudge();
  const asked = await until(a, (s) => s.waiting.length === 1);
  return { first, a, second, b, sessionB, device: asked.waiting[0].id };
}

async function stored(of: Browser) {
  const loaded = await of.store.load(USER);
  if (loaded.kind !== 'ok') throw new Error(loaded.kind);
  return loaded;
}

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
    expect(await a.yes(device, true)).toEqual({ type: 'none' });
    await until(a, (s) => s.devices.length === 2);
    await eventually(() => server.notes.has(device));
    b.nudge();
    await until(b, (s) => listed(s) && s.devices.length === 2);
    await eventually(async () => !own((await stored(second)).state).awaits_note);
  });

  it('waits for the note, without holding anything else up', async () => {
    const { a, b, second, device } = await pair();
    server.faults.set('putNote', [{ ok: false, status: 503, code: null }]);
    await a.yes(device, false);
    await eventually(() => server.newest()!.entries.length === 2);
    b.nudge();
    await until(b, (s) => listed(s));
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

  it('reads again when the list moved on while adding', async () => {
    const { a, device } = await pair();
    server.faults.set('addEntries', [{ ok: false, status: 409, code: 'CONFLICT' }]);
    await a.yes(device, false);
    await until(a, (s) => s.devices.length === 2);
    expect(server.count('addEntries')).toBe(2);
  });

  it('does not repeat an add the server refuses', async () => {
    const { a, first, device } = await pair();
    server.faults.set('addEntries', [{ ok: false, status: 400, code: null }]);
    await a.yes(device, false);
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
    await both.a.yes(both.device, false);
    await eventually(() => server.newest()!.entries.length === 2);
    both.b.nudge();
    await until(both.b, listed);
    const keys = (await stored(both.first)).keys!;
    const list = server.newest()!;
    const gone = server.devices.get(both.device)!;
    const entry = await crypto.writeEntry(keys.sign, {
      kind: 'remove',
      user: list.user,
      generation: list.generation,
      number: list.head.number + 1,
      previous: list.head.hash,
      subject: {
        sign: e2ee.base64UrlToBytes(gone.signKey) as e2ee.SignKey,
        seal: e2ee.base64UrlToBytes(gone.sealKey) as e2ee.SealKey,
        role: 1,
      },
    });
    return { ...both, entry, list, gone };
  }

  it('removed elsewhere, then signed in again: new keys that wait, and no second sign-out', async () => {
    const { b, second, sessionB, entry, list, device } = await removed();
    await b.stop();
    const next = await e2ee.continueList(list, entry);
    if ('outcome' in next) throw new Error(next.reason);
    server.lists.get(USER)!.splice(-1, 1, next);
    server.sessions.delete(sessionB);

    const session = server.signIn();
    const again = second.tab(session);
    const snapshot = await until(again, (s) => waiting(s) && s.deviceId !== device);
    await eventually(() => server.devices.get(snapshot.deviceId!)?.sessionId === session);
    expect(server.sessions.has(session)).toBe(true);
    expect(server.count('endSession')).toBe(0);
  });

  it('removed while its session lives: deletes the keys and ends that session only', async () => {
    const { b, second, sessionB, entry, list } = await removed();
    const next = await e2ee.continueList(list, entry);
    if ('outcome' in next) throw new Error(next.reason);
    server.lists.get(USER)!.splice(-1, 1, next);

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

describe('a tab closed in the middle', () => {
  it.each(['register', 'createList'])('after the server took %s', async (call) => {
    const one = browser();
    const session = server.signIn();
    let closing: Promise<void> | undefined;
    server.after.set(call, async () => {
      server.after.delete(call);
      closing = engine.stop();
    });
    const engine = one.tab(session);
    await eventually(() => closing !== undefined);
    await closing;
    const keys = (await one.record())!.keys!;

    const again = one.tab(session);
    await until(again, listed);
    await eventually(async () =>
      todo((await stored(one)).state).every((task) => task.do.type === 'tell'),
    );
    expect((await one.record())!.keys!.sign.public).toEqual(keys.sign.public);
    expect(server.newest()!.entries).toHaveLength(1);
  });

  it.each(['addEntries', 'putNote'])('after the server took %s', async (call) => {
    const { a, b, first, device } = await pair();
    let closing: Promise<void> | undefined;
    server.after.set(call, async () => {
      server.after.delete(call);
      closing = a.stop();
    });
    await a.yes(device, false).catch(() => {});
    await eventually(() => closing !== undefined);
    await closing;
    const again = first.tab([...server.sessions.keys()][0]);
    await until(again, (s) => s.devices.length === 2);
    await eventually(() => server.notes.has(device));
    b.nudge();
    await until(b, listed);
    expect(server.newest()!.entries).toHaveLength(2);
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
    expect(await b.yes('nothing', true)).toBeNull();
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
    expect(await engine.yes('x', true)).toBeNull();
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
    const put = vi.spyOn(one.store, 'put').mockRejectedValueOnce(new Error('quota'));
    const engine = one.tab(server.signIn());
    await until(engine, listed);
    expect(put.mock.calls[0]).toEqual(put.mock.calls[1]);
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
