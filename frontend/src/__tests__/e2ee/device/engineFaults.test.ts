// @vitest-environment node
/** The engine when the browser or the server does not do what it should. */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { e2ee } from '@semaphore-chat/shared';
import * as crypto from '../../../e2ee/crypto';
import { DeviceStore } from '../../../e2ee/device/store';
import { apply, own, todo } from '../../../e2ee/rules';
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
const pair = () => pairOf(browser, server);
const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
const down = { ok: false, status: 503, code: null } as const;

beforeEach(() => {
  server = new FakeServer();
  browsers = [];
});

afterEach(async () => {
  server.after.clear();
  vi.restoreAllMocks();
  await Promise.race([Promise.all(browsers.map((one) => one.close())), wait(500)]);
});

describe('the browser’s storage question', () => {
  it('holds nothing while it is not answered, and stop ends', async () => {
    const engine = browser().tab(server.signIn(), { persist: () => new Promise(() => {}) });
    await until(engine, listed);
    await engine.stop();
  });

  it('keeps the answer that comes later, and asks again on a later start until then', async () => {
    const one = browser();
    const session = server.signIn();
    const never = vi.fn(() => new Promise<boolean>(() => {}));
    const first = one.tab(session, { persist: never });
    await until(first, listed);
    await first.stop();
    let answer!: (value: boolean) => void;
    const later = vi.fn(() => new Promise<boolean>((resolve) => (answer = resolve)));
    const second = one.tab(session, { persist: later });
    await until(second, listed);
    expect(second.getSnapshot().lastingStorage).toBeNull();
    answer(true);
    await until(second, (s) => s.lastingStorage === true);
    await eventually(async () => (await one.record())!.lasting === true);
    expect([never.mock.calls.length, later.mock.calls.length]).toEqual([1, 1]);
  });
});

describe('a connection to the store', () => {
  const connection = (of: Browser) => (of.store as unknown as { db: Promise<IDBDatabase> }).db;

  it('is opened again after the browser closed it', async () => {
    const one = browser();
    const engine = one.tab(server.signIn());
    await until(engine, listed);
    (await connection(one)).close();
    engine.nudge();
    await wait(50);
    engine.nudge();
    await until(engine, listed);
    await wait(30);
    expect(engine.getSnapshot().phase).toBe('listed');
  });

  it('is forgotten at its close event', async () => {
    const one = browser();
    await one.store.load(USER);
    const db = await connection(one);
    db.onclose!(new Event('close'));
    expect(connection(one)).toBeNull();
    db.close();
  });

  it('is closed when it opens after the time limit', async () => {
    const request = {} as { onsuccess: () => void; result: unknown };
    const close = vi.fn();
    const store = new DeviceStore(() => ({ open: () => request }) as never, 5);
    expect((await store.load(USER)).kind).toBe('unreadable');
    request.result = { close };
    request.onsuccess();
    expect(close).toHaveBeenCalledOnce();
  });

  it('gives up on a transaction that never ends', async () => {
    const db = {
      close: vi.fn(),
      transaction: () => ({ objectStore: () => ({ get: () => ({}) }), abort: vi.fn() }),
    };
    const request = { result: db } as { onsuccess?: () => void; result: unknown };
    const open = vi.fn(() => {
      queueMicrotask(() => request.onsuccess!());
      return request;
    });
    const store = new DeviceStore(() => ({ open }) as never, 5);
    expect((await store.load(USER)).kind).toBe('unreadable');
    await expect(store.put(USER, 'text', 1, 0)).rejects.toThrow('timed out');
    expect(open).toHaveBeenCalledTimes(2);
  });

  it('calls keys that load too late unreadable, not damaged', async () => {
    const one = browser();
    const engine = one.tab(server.signIn());
    await until(engine, listed);
    await engine.stop();
    const slow = new DeviceStore(() => one.factory, 200);
    vi.spyOn(globalThis.crypto.subtle, 'digest').mockImplementation(() => new Promise(() => {}));
    expect((await slow.load(USER)).kind).toBe('unreadable');
  });
});

describe('new keys', () => {
  it('are used without reading the store again, at the first start', async () => {
    const one = browser();
    const real = one.store.load.bind(one.store);
    let loads = 0;
    vi.spyOn(one.store, 'load').mockImplementation(async (user) =>
      ++loads === 2 ? { kind: 'unreadable' } : real(user),
    );
    await until(one.tab(server.signIn()), listed);
  });

  it('are the ones registered when the read after replacing them fails', async () => {
    const both = await pair();
    await yes(both.a, both.device, false);
    await eventually(() => server.newest()!.entries.length === 2);
    both.b.nudge();
    await until(both.b, listed);
    await eventually(async () => !own((await stored(both.second)).state).awaits_note);
    await both.b.stop();
    const record = (await both.second.record())!;
    const state = JSON.parse(record.state);
    state.own.status = 'waiting';
    state.todo = [];
    await both.second.store.patch(USER, { state: JSON.stringify(state) } as never);
    await (await removal(server, both.first, both.device))();

    const put = both.second.store.put.bind(both.second.store);
    const load = both.second.store.load.bind(both.second.store);
    let failNext = false;
    vi.spyOn(both.second.store, 'put').mockImplementation(async (...args) => {
      await put(...args);
      if (args[4]?.keys) failNext = true;
    });
    vi.spyOn(both.second.store, 'load').mockImplementation(async (user) => {
      if (!failNext) return load(user);
      failNext = false;
      return { kind: 'unreadable' };
    });
    const sent: string[] = [];
    const session = server.signIn();
    const api = server.api(() => session);
    const engine = both.second.tab(session, {
      api: {
        ...api,
        register: async (body) => {
          const sign = e2ee.base64UrlToBytes(body.signKey) as e2ee.SignKey;
          sent.push(e2ee.bytesToUuid(await e2ee.deviceId(sign))!);
          return api.register(body);
        },
      },
    });
    await until(engine, (s) => waiting(s) && s.deviceId !== both.device);
    await eventually(() => sent.length > 0);
    await wait(30);
    expect(sent).not.toContain(both.device);
    const after = await load(USER);
    if (after.kind !== 'ok') throw new Error(after.kind);
    expect(after.record.registered!.device).toBe(engine.getSnapshot().deviceId);
  });

  it('are not put over keys somebody else wrote meanwhile', async () => {
    const one = browser();
    const session = server.signIn();
    const engine = one.tab(session);
    await until(engine, listed);
    await engine.stop();
    const other = await crypto.generateDeviceKeys();
    const record = (await one.record())!;
    const state = JSON.parse(record.state);
    state.own.status = 'stopped';
    state.todo = [{ id: state.next_task++, do: { type: 'new_keys', keep_old: true } }];
    await one.store.patch(USER, { state: JSON.stringify(state) } as never);
    const put = one.store.put.bind(one.store);
    let done = false;
    vi.spyOn(one.store, 'put').mockImplementation(async (user, text, number, before, patch) => {
      if (patch?.keys && !done) {
        done = true;
        const now = JSON.parse((await one.record())!.state);
        now.own.device = e2ee.bytesToUuid(other.keys.sign.deviceId);
        now.own.seal = e2ee.bytesToBase64Url(other.keys.seal.public);
        now.own.status = 'unstarted';
        now.todo = [];
        now.saves += 1;
        await put(user, JSON.stringify(now), now.saves, now.saves - 1, {
          keys: other.stored,
          oldKeys: [record.keys!],
          registered: null,
        });
      }
      return put(user, text, number, before, patch);
    });
    one.tab(session);
    await eventually(() => done);
    await wait(100);
    const after = (await one.record())!;
    const kept = [after.keys, ...after.oldKeys].map((keys) => keys!.sign.public);
    expect(kept).toContainEqual(new Uint8Array(other.keys.sign.public));
  });
});

describe('what the server gives and can not be read', () => {
  it('a note is asked for again only when something is new', async () => {
    const { a, b, device } = await pair();
    // The good note must not be read yet
    server.told.clear();
    await yes(a, device, false);
    await eventually(() => server.notes.has(device));
    const good = server.notes.get(device)!;
    for (const bad of ['***', 'AAAA']) {
      server.notes.set(device, bad);
      const before = server.count('getNote');
      b.nudge();
      await eventually(() => server.count('getNote') > before);
      await wait(50);
      expect(server.count('getNote')).toBe(before + 1);
    }
    server.notes.set(device, good);
    const before = server.count('getNote');
    b.nudge();
    await eventually(() => server.count('getNote') > before);
  });

  it('a device row is left out and the rest goes on', async () => {
    const { a, device } = await pair();
    const row = server.devices.get(device)!;
    const bad = { ...row, id: '99999999-9999-4999-8999-999999999999', consent: '***' };
    server.devices.set(bad.id, bad);
    a.nudge();
    await wait(50);
    expect(await yes(a, device, false)).toEqual({ type: 'none' });
    await eventually(() => server.newest()!.entries.length === 2);
  });

  it('a list goes to the rules as a bad list, without a loop', async () => {
    const { a, first } = await pair();
    vi.spyOn(server.newest()!, 'bytes', 'get').mockReturnValue(new Uint8Array([1, 2, 3]));
    const before = server.count('me');
    a.nudge();
    await eventually(() => server.count('me') > before);
    await wait(50);
    expect(server.count('me') - before).toBeLessThan(3);
    await eventually(async () => own((await stored(first)).state).status === 'listed');
  });

  it('an answer that throws every time ends after the pauses', async () => {
    const session = server.signIn();
    const api = server.api(() => session);
    const me = vi.fn(async () => ({ ok: true, value: {} }) as never);
    browser().tab(session, { api: { ...api, me } });
    await eventually(() => me.mock.calls.length >= 4);
    await wait(50);
    const count = me.mock.calls.length;
    await wait(50);
    expect(me.mock.calls.length).toBe(count);
  });

  it('a task that throws every time ends after the pauses', async () => {
    const { a, b, device } = await pair();
    // The good note must not be read yet
    server.told.clear();
    await yes(a, device, false);
    await eventually(() => server.notes.has(device));
    server.after.set('getNote', async () => {
      throw new Error('broken');
    });
    const before = server.count('getNote');
    b.nudge();
    await eventually(() => server.count('getNote') >= before + 4);
    await wait(50);
    expect(server.count('getNote')).toBe(before + 4);
  });
});

describe('the yes', () => {
  it('is not carried out when that session was ended meanwhile', async () => {
    const { a, first, sessionB, device } = await pair();
    server.faults.set('me', [{ ok: false, status: null, code: null }]);
    server.sessions.delete(sessionB);
    await yes(a, device, false);
    await eventually(async () => !(device in own((await stored(first)).state).adding));
    await wait(30);
    expect(server.newest()!.entries).toHaveLength(1);
    expect(server.count('addEntries')).toBe(0);
    await until(a, (s) => s.waiting.length === 0);
  });

  it('is not carried out for a device that is not waiting anymore', async () => {
    const { a, first, device } = await pair();
    server.devices.get(device)!.status = 'removed';
    await yes(a, device, false);
    await eventually(async () => !(device in own((await stored(first)).state).adding));
    expect(server.count('addEntries')).toBe(0);
  });

  it('waits for the sessions when they can not be read', async () => {
    const { a, device } = await pair();
    server.faults.set('sessions', [down]);
    await yes(a, device, false);
    await until(a, (s) => s.devices.length === 2);
  });

  it('is bound to the seal key that was shown', async () => {
    const { a, device } = await pair();
    server.devices.get(device)!.sealKey = e2ee.bytesToBase64Url(
      (await crypto.generateDeviceKeys()).keys.seal.public,
    );
    await yes(a, device, false);
    await wait(100);
    expect(server.newest()!.entries).toHaveLength(1);
  });
});

describe('a task that can not be done now', () => {
  it('holds no task that does not wait for it', async () => {
    const { a, first, device } = await pair();
    await until(browser().tab(server.signIn()), waiting);
    await eventually(() => server.devices.size === 3);
    a.nudge();
    const asked = await until(a, (s) => s.waiting.length === 2);
    const third = asked.waiting.find((item) => item.id !== device)!.id;
    server.faults.set('endSession', Array.from({ length: 50 }, () => down));
    await a.no(device);
    await yes(a, third, false);
    await eventually(() => server.newest()!.entries.length === 2);
    expect(todo((await stored(first)).state).map((task) => task.do.type)).toContain('end_session');
  });

  it.each([1, 2, 3, 4, 5, 6, 7, 8])(
    'is tried again although its time comes between two looks at the clock (%i)',
    async (pause) => {
      let time = 1_800_000_000_000;
      vi.spyOn(Date, 'now').mockImplementation(() => ++time);
      server.faults.set('me', [down]);
      browser().tab(server.signIn(), { pauses: [pause, pause, pause] });
      await wait(100);
      expect(server.count('me')).toBeGreaterThan(1);
    },
  );
});

describe('a list started between reading and registering', () => {
  it('leaves the slower browser waiting', async () => {
    const other = browser();
    const second = server.signIn();
    server.after.set('me', async () => {
      server.after.delete('me');
      await until(other.tab(second), listed);
    });
    await until(browser().tab(server.signIn()), waiting);
    expect(server.count('createList')).toBe(1);
  });
});

describe('stopping in the middle', () => {
  async function stopAfter(call: string, tab: () => ReturnType<Browser['tab']>) {
    let closing: Promise<void> | undefined;
    server.after.set(call, async () => {
      server.after.delete(call);
      closing = engine.stop();
    });
    const engine = tab();
    await eventually(() => closing !== undefined);
    await closing;
  }

  it('of starting a list sends no list', async () => {
    const one = browser();
    await stopAfter('register', () => one.tab(server.signIn()));
    expect(server.count('createList')).toBe(0);
  });

  it('of adding a device sends no entry', async () => {
    const { a, first, sessionA, device } = await pair();
    await a.stop();
    let closing: Promise<void> | undefined;
    const engine = first.tab(sessionA);
    await until(engine, (s) => s.waiting.length === 1);
    server.after.set('sessions', async () => {
      server.after.delete('sessions');
      closing = engine.stop();
    });
    void yes(engine, device, false);
    await eventually(() => closing !== undefined);
    await closing;
    expect(server.count('addEntries')).toBe(0);
  });
});

describe('what the engine can not do', () => {
  it('a lock request that fails stops it, and taps are answered', async () => {
    const engine = browser().tab(server.signIn(), {
      locks: { request: () => Promise.reject(new DOMException('no', 'SecurityError')) } as never,
    });
    await until(engine, (s) => s.phase === 'stopped');
    expect(await yes(engine, 'x', true)).toBeNull();
    expect(server.calls).toEqual([]);
  });

  it('a channel that can not be made leaves it running', async () => {
    const engine = browser().tab(server.signIn(), {
      channel: () => {
        throw new Error('no channel');
      },
    });
    await until(engine, listed);
  });

  it('a tap that runs into an error is answered with null', async () => {
    const { a, first, device } = await pair();
    vi.spyOn(first.store, 'put').mockRejectedValue(new Error('quota'));
    expect(await yes(a, device, false)).toBeNull();
  });
});

describe('a friend whose lists could not be read', () => {
  it('is read again at the next reconnect', async () => {
    const one = browser();
    const session = server.signIn();
    const first = one.tab(session);
    await until(first, listed);
    await first.stop();
    const record = (await one.record())!;
    const before = (await stored(one)).state;
    await apply(before, { type: 'bad_list', user: OTHER_USER, too_new: false }).save(
      (text, number) => one.store.put(USER, text, number, record.saves),
    );
    const engine = one.tab(session);
    await until(engine, listed);
    server.faults.set('lists', [down]);
    engine.listChanged(OTHER_USER);
    await eventually(() => server.count('lists') === 1);
    await wait(30);
    engine.nudge();
    await eventually(() => server.count('lists') === 2);
  });
});

describe('a note stored long after the device was added', () => {
  it('is read when the server says so, also after the last try', async () => {
    let letGo!: () => void;
    const held = new Promise<void>((resolve) => (letGo = resolve));
    server.after.set('addEntries', () => held);
    const both = await pair();
    await yes(both.a, both.device, false);
    await eventually(() => server.newest()!.entries.length === 2);
    both.b.nudge();
    await until(both.b, listed);
    await eventually(() => server.count('getNote') >= 4);
    await wait(30);
    const asked = server.count('getNote');
    await wait(30);
    expect(server.count('getNote')).toBe(asked);
    letGo();
    await eventually(async () => !own((await stored(both.second)).state).awaits_note);
  });
});

describe('a note that would be too long', () => {
  it('is cut to its limit and still written and read', () => {
    const id = (n: number) => {
      const bytes = new Uint8Array(16);
      new DataView(bytes.buffer).setUint32(0, n);
      return bytes as e2ee.UserId;
    };
    const hash = new Uint8Array(32) as e2ee.Hash;
    const people = Array.from({ length: 1000 }, (_, n) => ({
      user: id(n),
      lists: [{ generation: 1, identity: hash, number: 1, hash }],
    }));
    const json = e2ee.encodeHandoverJson({ chats: [], people, leftOut: 0 });
    expect(json.length).toBeLessThanOrEqual(60_000);
    const read = e2ee.decodeHandoverJson(json);
    if ('outcome' in read) throw new Error(read.reason);
    expect(read.handover.people.length).toBeGreaterThan(100);
  });
});
