// @vitest-environment node
/** Repair: my other devices get the seals they lack, once per connection. */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { e2ee } from '@semaphore-chat/shared';
import * as crypto from '../../../e2ee/crypto';
import { own, todo } from '../../../e2ee/rules';
import type { DeviceEngine, EngineDeps } from '../../../e2ee/device/engine';
import {
  Browser,
  eventually,
  FakeServer,
  listed,
  makeKeys,
  removal,
  stored,
  until,
  USER,
  waiting,
  yes,
} from './fakes';

const b64 = e2ee.bytesToBase64Url;
const BROKEN = { ok: false, status: 503, code: null } as const;
const REFUSED = { ok: false, status: 403, code: 'FORBIDDEN' } as const;

let server: FakeServer;
let browsers: Browser[];
/** The id of the first browser's socket. */
let socket: string | null;

function browser(): Browser {
  const made = new Browser(server);
  browsers.push(made);
  return made;
}

beforeEach(() => {
  server = new FakeServer();
  browsers = [];
  socket = null;
});

afterEach(async () => {
  server.after.clear();
  server.faults.clear();
  await Promise.all(browsers.map((one) => one.close()));
});

const settle = () => new Promise((resolve) => setTimeout(resolve, 60));

function connect(engine: DeviceEngine, id = 'one'): void {
  socket = id;
  engine.reconnected();
}

/** A gate a call's answer waits at. */
function gate() {
  let open!: () => void;
  const passed = new Promise<void>((resolve) => (open = resolve));
  return { open, passed };
}

/** A further device, listed by a yes of the first one, without older messages. */
async function join(a: DeviceEngine, history = false) {
  const of = browser();
  const session = server.signIn();
  const engine = of.tab(session);
  await until(engine, waiting);
  await eventually(() => [...server.devices.values()].some((row) => row.status === 'waiting'));
  a.nudge();
  const id = (await until(a, (s) => s.waiting.length === 1)).waiting[0].id;
  await yes(a, id, history);
  await until(engine, listed);
  return { of, engine, id, session };
}

/** A first device, not yet connected, and `others` more. */
async function devices(others = 1, deps: Partial<EngineDeps> = {}) {
  const one = browser();
  const session = server.signIn();
  const a = one.tab(session, { socket: () => socket, historyBatch: 3, ...deps });
  await until(a, listed);
  const rest = [];
  for (let i = 0; i < others; i++) rest.push(await join(a));
  return { one, a, session, rest };
}

const sealedTo = (device: string) => server.keys.filter((key) => key.seals.has(device)).length;
const askedFor = (device: string) => server.asked.filter((id) => id === device).length;

/** Runs `act` while repair seals its first key. */
function whileSealing(engine: DeviceEngine, act: () => void) {
  const inner = engine as unknown as { sealFor: (...args: unknown[]) => Promise<unknown> };
  const seal = inner.sealFor.bind(engine);
  let first = true;
  inner.sealFor = async (...args) => {
    const sealed = await seal(...args);
    if (first) {
      first = false;
      act();
    }
    return sealed;
  };
}

async function opens(of: Browser, device: string, ref: string): Promise<boolean> {
  const keys = (await stored(of)).keys!;
  const key = server.keys.find((item) => item.ref === ref)!;
  const header = await e2ee.readHeaderOuter(e2ee.base64UrlToBytes(key.header)!);
  if ('outcome' in header) throw new Error(header.reason);
  const sealed = e2ee.base64UrlToBytes(key.seals.get(device) ?? '')!;
  return !('outcome' in (await crypto.openSeal(sealed, header, keys.sign.deviceId, keys.seal)));
}

describe('repair', () => {
  it('gives another device the seals it lacks, without a tap and storing nothing', async () => {
    const { one, a, rest: [b] } = await devices();
    const refs = await makeKeys(one, 2);
    connect(a);
    await eventually(() => sealedTo(b.id) === 2);
    expect(await opens(b.of, b.id, refs[0])).toBe(true);
    const { record, state } = await stored(one);
    expect(record.history ?? {}).toEqual({});
    expect(todo(state)).toEqual([]);
  });

  it('reads a page in parts of a hundred', async () => {
    const { one, a, rest: [b] } = await devices(1, { historyBatch: undefined });
    await makeKeys(one, 101);
    connect(a);
    await eventually(() => sealedTo(b.id) === 101);
    expect([server.count('keys'), server.count('postSeals')]).toEqual([2, 1]);
  });

  it('gives a device nothing of keys written before it was on the list', async () => {
    const { one, a } = await devices(0);
    const before = await makeKeys(one, 1);
    const b = await join(a);
    const after = await makeKeys(one, 1);
    server.keys.reverse();
    connect(a);
    await eventually(() => sealedTo(b.id) === 1);
    await settle();
    expect(server.keys.find((key) => key.ref === after[0])!.seals.has(b.id)).toBe(true);
    expect(server.keys.find((key) => key.ref === before[0])!.seals.has(b.id)).toBe(false);
  });

  it('covers one page on a connection, and the next one on the next', async () => {
    const { one, a, rest: [b] } = await devices();
    await makeKeys(one, 8);
    connect(a);
    await eventually(() => sealedTo(b.id) === 3);
    a.nudge();
    await settle();
    expect([askedFor(b.id), sealedTo(b.id)]).toEqual([1, 3]);
    connect(a, 'two');
    await eventually(() => sealedTo(b.id) === 6);
    await settle();
    expect(askedFor(b.id)).toBe(2);
  });

  it('starts afresh in a new session', async () => {
    const first = server.signIn();
    let session = first;
    const one = browser();
    const a = one.tab(first, {
      socket: () => socket,
      historyBatch: 3,
      session: () => session,
      api: server.api(() => session),
    });
    await until(a, listed);
    const b = await join(a);
    await makeKeys(one, 8);
    connect(a);
    await eventually(() => sealedTo(b.id) === 3);
    session = server.signIn();
    server.sessions.delete(first);
    a.nudge();
    await until(a, listed);
    await eventually(() => server.count('register') >= 3);
    a.nudge();
    await eventually(() => sealedTo(b.id) === 6);
  });

  it('asks nothing without a socket, or before my list was read on its connection', async () => {
    const { one, a, rest: [b] } = await devices();
    await makeKeys(one, 2);
    a.nudge();
    await settle();
    expect(server.count('missingKeys')).toBe(0);
    // Connected, and my list not read since: something else wakes the engine
    socket = 'early';
    a.recordsChanged('chat');
    await settle();
    expect(server.count('missingKeys')).toBe(0);
    // Connected, and my list can't be read on it
    server.faults.set('me', Array.from({ length: 4 }, () => BROKEN));
    connect(a);
    await settle();
    expect(server.count('missingKeys')).toBe(0);
    a.nudge();
    await eventually(() => sealedTo(b.id) === 2);
  });

  it('asks nothing on a device that is not listed', async () => {
    await devices(0);
    const two = browser();
    const b = two.tab(server.signIn(), { socket: () => 'one' });
    await until(b, waiting);
    b.reconnected();
    await settle();
    expect(server.count('missingKeys')).toBe(0);
  });

  it('is never for the recovery key', async () => {
    const { one, a, rest: [b] } = await devices();
    const keys = (await stored(one)).keys!;
    const list = server.newest()!;
    const recovery = (await crypto.generateDeviceKeys()).keys;
    const entry = await crypto.writeEntry(keys.sign, {
      kind: 'add',
      user: list.user,
      generation: list.generation,
      number: list.head.number + 1,
      previous: list.head.hash,
      subject: { sign: recovery.sign.public, seal: recovery.seal.public, role: 2 },
      consent: await crypto.signConsent(recovery.sign, list.user, list.identity, 2, recovery.seal.public),
    });
    const next = await e2ee.continueList(list, entry);
    if ('outcome' in next) throw new Error(next.reason);
    server.lists.get(USER)!.splice(-1, 1, next);
    a.nudge();
    await until(a, (s) => s.devices.some((item) => item.role === 'recovery'));
    // What the rules have sent to a new recovery key by a task is not repair's
    await eventually(async () => todo((await stored(one)).state).every((task) => task.do.type !== 'seal_history'));
    server.asked.length = 0;
    await makeKeys(one, 2);
    connect(a);
    await eventually(() => sealedTo(b.id) === 2);
    await settle();
    expect(server.asked).toEqual([b.id]);
    expect(sealedTo(e2ee.bytesToUuid(recovery.sign.deviceId)!)).toBe(0);
  });

  it('makes a seal again that did not open and was deleted', async () => {
    const { one, a, rest: [b] } = await devices();
    const [first, second] = await makeKeys(one, 2);
    const keys = (await stored(one)).keys!;
    const list = server.newest()!;
    for (const key of server.keys) {
      const header = await e2ee.readHeaderOuter(e2ee.base64UrlToBytes(key.header)!);
      if ('outcome' in header) throw new Error(header.reason);
      const opened = await crypto.openSeal(
        e2ee.base64UrlToBytes(key.seals.values().next().value!)!,
        header,
        keys.sign.deviceId,
        keys.seal,
      );
      if ('outcome' in opened) throw new Error(opened.outcome);
      const sealed = await crypto.sealKey(header, opened, list, e2ee.uuidToBytes(b.id) as e2ee.DeviceId);
      if (!sealed.ok) throw new Error(sealed.error);
      key.seals.set(b.id, b64(sealed.value));
    }
    // The first key's seal for it is the one made for the second
    const bad = server.keys.find((key) => key.ref === second)!.seals.get(b.id)!;
    server.keys.find((key) => key.ref === first)!.seals.set(b.id, bad);
    b.engine.badSeal(first, bad);
    await eventually(() => sealedTo(b.id) === 1);
    connect(a);
    await eventually(() => sealedTo(b.id) === 2);
    expect(await opens(b.of, b.id, first)).toBe(true);
  });

  it('posts nothing for a device that leaves while its page is read', async () => {
    const { one, a, rest: [b] } = await devices();
    await makeKeys(one, 2);
    server.after.set('keys', async () => {
      server.after.clear();
      await (await removal(server, one, b.id))();
      a.nudge();
    });
    connect(a);
    await until(a, (s) => s.devices.length === 1);
    await settle();
    expect([server.count('postSeals'), sealedTo(b.id)]).toEqual([0, 0]);
  });

  it('reads the page again when my list moves while it is read', async () => {
    const { one, a, rest: [b, c] } = await devices(2);
    await makeKeys(one, 2);
    server.after.set('keys', async () => {
      server.after.clear();
      await (await removal(server, one, c.id))();
      a.nudge();
    });
    connect(a);
    await eventually(() => sealedTo(b.id) === 2);
    expect([askedFor(b.id), server.count('postSeals')]).toEqual([2, 1]);
  });

  it('goes on to the next device when one is refused', async () => {
    const { one, a, rest: [b, c] } = await devices(2);
    await makeKeys(one, 2);
    server.faults.set('missingKeys', [REFUSED]);
    connect(a);
    await eventually(() => sealedTo(c.id) === 2);
    a.nudge();
    await settle();
    expect([askedFor(b.id), sealedTo(b.id)]).toEqual([1, 0]);
    connect(a, 'two');
    await eventually(() => sealedTo(b.id) === 2);
  });

  it.each(['missingKeys', 'keys', 'postSeals'])(
    'gives a device up on this connection when %s fails after every pause',
    async (call) => {
      const { one, a, rest: [b, c] } = await devices(2, { pauses: [1, 1] });
      await makeKeys(one, 2);
      // The first device, the second, then the first one's two further tries
      server.faults.set(call, [BROKEN, BROKEN, BROKEN, BROKEN]);
      connect(a);
      await eventually(() => sealedTo(c.id) === 2);
      a.nudge();
      await settle();
      expect([askedFor(b.id), sealedTo(b.id), askedFor(c.id)]).toEqual([3, 0, 2]);
    },
  );

  it('goes to a device that has not failed before one that has', async () => {
    const { one, a, rest: [b, c] } = await devices(2, { pauses: [200] });
    await makeKeys(one, 2);
    server.faults.set('missingKeys', [BROKEN]);
    connect(a);
    await eventually(() => sealedTo(b.id) === 2 && sealedTo(c.id) === 2);
    expect(server.asked).toEqual([b.id, c.id, b.id]);
  });

  it('reads my list again after a refusal', async () => {
    const { one, a } = await devices();
    await makeKeys(one, 2);
    server.faults.set('missingKeys', [REFUSED]);
    const reads = server.count('me');
    connect(a);
    // One for the connection, one for the refusal
    await eventually(() => server.count('me') === reads + 2);
  });

  it('asks nothing for a device whose removal is waiting for the server', async () => {
    const { one, a, rest: [b, c] } = await devices(2, { pauses: [60_000] });
    await makeKeys(one, 2);
    server.faults.set('addEntries', Array.from({ length: 20 }, () => BROKEN));
    void a.remove([b.id]);
    await eventually(async () => own((await stored(one)).state).removing.length === 1);
    connect(a);
    await eventually(() => sealedTo(c.id) === 2);
    await settle();
    expect(server.asked).toEqual([c.id]);
  });

  it('asks nothing for a device I said no to', async () => {
    const { one, a, session, rest: [b, c] } = await devices(2);
    await makeKeys(one, 2);
    await a.stop();
    // No room to note a further removal: the no is all that holds this device back
    const { record } = await stored(one);
    const state = JSON.parse(record.state);
    state.own.removing = Array.from({ length: 1024 }, (_, i) => ({ device: b.id, generation: i + 100 }));
    await one.store.put(USER, JSON.stringify(state), record.saves, record.saves);
    const again = one.tab(session, { socket: () => socket, historyBatch: 3 });
    await until(again, listed);
    await again.no(b.id);
    expect(own((await stored(one)).state).refused).toEqual([b.id]);
    connect(again);
    await eventually(() => sealedTo(c.id) === 2);
    await settle();
    expect(server.asked).toEqual([c.id]);
  });

  it('forgets which devices it was through with when its state is deleted', async () => {
    const { one, a, rest: [b] } = await devices();
    await makeKeys(one, 2);
    connect(a);
    await eventually(() => sealedTo(b.id) === 2);
    const inner = a as unknown as {
      commands: (() => Promise<unknown>)[];
      deleteState(): Promise<unknown>;
      wake(): void;
    };
    const first = (await stored(one)).keys!.sign.deviceId;
    inner.commands.push(() => inner.deleteState());
    inner.wake();
    await until(a, waiting);
    await eventually(() => [...server.devices.values()].some((row) => row.status === 'waiting'));
    expect((await stored(one)).keys!.sign.deviceId).not.toEqual(first);
    b.engine.nudge();
    const id = (await until(b.engine, (s) => s.waiting.length === 1)).waiting[0].id;
    await yes(b.engine, id, false);
    a.nudge();
    await until(a, listed);
    // The same connection and session as before: the other device is asked for again
    await eventually(() => askedFor(b.id) === 2);
  });

  it.each([
    ['a sign-out', (a: DeviceEngine) => a.signOut('delete')],
    ['a removal', (a: DeviceEngine, device: string) => a.remove([device])],
  ] as const)('posts nothing once %s is tapped while it seals', async (_name, tap) => {
    const { one, a, rest: [b] } = await devices();
    await makeKeys(one, 2);
    let answer: Promise<unknown> | undefined;
    whileSealing(a, () => (answer = tap(a, b.id)));
    connect(a);
    await eventually(() => answer !== undefined);
    expect(await answer).toEqual({ type: 'done' });
    await settle();
    expect([server.count('postSeals'), sealedTo(b.id)]).toEqual([0, 0]);
  });

  it('gives nothing once another device has started over while a page is read', async () => {
    const { one, a, rest: [b] } = await devices();
    await makeKeys(one, 2);
    const third = browser().tab(server.signIn());
    await until(third, waiting);
    server.after.set('keys', async () => {
      server.after.clear();
      expect(await third.startOver({ password: 'right' })).toEqual({ type: 'done' });
      a.nudge();
    });
    connect(a);
    await until(third, listed);
    await settle();
    expect([server.count('postSeals'), sealedTo(b.id)]).toEqual([0, 0]);
  });

  it.each([
    ['halted', (a: DeviceEngine): void => a.halt()],
    ['stopped', (a: DeviceEngine): void => void a.stop()],
  ] as const)('posts nothing once %s while it seals', async (_name, end) => {
    const { one, a } = await devices();
    await makeKeys(one, 2);
    whileSealing(a, () => end(a));
    connect(a);
    await eventually(() => server.count('keys') === 1);
    await settle();
    expect(server.count('postSeals')).toBe(0);
  });

  it('posts nothing while my list is to be read again, and comes back to the page after', async () => {
    const { one, a, rest: [b] } = await devices();
    await makeKeys(one, 2);
    const calls: string[] = [];
    whileSealing(a, () => {
      calls.length = 0;
      a.nudge();
    });
    server.after.set('me', async () => void calls.push('me'));
    server.after.set('postSeals', async () => void calls.push('postSeals'));
    connect(a);
    await eventually(() => sealedTo(b.id) === 2);
    expect(calls.slice(0, 2)).toEqual(['me', 'postSeals']);
  });

  it('reads no further keys once halted while it seals', async () => {
    const { one, a } = await devices(1, { historyBatch: undefined });
    await makeKeys(one, 101);
    whileSealing(a, () => a.halt());
    connect(a);
    await eventually(() => server.count('keys') === 1);
    await new Promise((resolve) => setTimeout(resolve, 500));
    expect([server.count('keys'), server.count('postSeals')]).toEqual([1, 0]);
  });

  it('waits no longer than an hour, whatever a 429 asks', async () => {
    const { one, a } = await devices();
    await makeKeys(one, 2);
    server.faults.set('missingKeys', [{ ok: false, status: 429, code: null, retryAfterMs: 30 * 86_400_000 }]);
    const { repair } = a as unknown as { repair: { resumes(): number } };
    connect(a);
    await eventually(() => repair.resumes() > 0);
    expect(repair.resumes()).toBeLessThanOrEqual(Date.now() + 3_600_000);
  });

  it('gives no timer more than it can hold', async () => {
    const timers = vi.spyOn(globalThis, 'setTimeout');
    const { a } = await devices(0, { pauses: [30 * 86_400_000] });
    server.faults.set('me', [BROKEN]);
    a.nudge();
    await eventually(() => timers.mock.calls.some(([, ms]) => (ms ?? 0) >= 2 ** 31 - 1));
    await settle();
    expect(timers.mock.calls.every(([, ms]) => (ms ?? 0) <= 2 ** 31 - 1)).toBe(true);
    timers.mockRestore();
  });

  it('waits as long as a 429 asks, whatever is new', async () => {
    const { one, a, rest: [b] } = await devices();
    await makeKeys(one, 2);
    server.faults.set('missingKeys', [{ ok: false, status: 429, code: null, retryAfterMs: 300 }]);
    const from = Date.now();
    connect(a);
    await eventually(() => server.count('missingKeys') === 1);
    a.nudge();
    connect(a, 'two');
    await eventually(() => sealedTo(b.id) === 2);
    expect(Date.now() - from).toBeGreaterThanOrEqual(295);
    expect(askedFor(b.id)).toBe(2);
  });

  it('waits while older messages a person asked for are left to send', async () => {
    const { one, a, rest: [c] } = await devices(1, { pauses: [1] });
    await makeKeys(one, 2);
    server.faults.set('postSeals', [BROKEN, BROKEN]);
    const b = await join(a, true);
    await eventually(() => server.count('postSeals') === 2);
    connect(a);
    // The task is tried anew on the new connection, and fails again
    server.faults.set('postSeals', [BROKEN, BROKEN]);
    await eventually(() => server.count('postSeals') === 4);
    await settle();
    expect([askedFor(c.id), sealedTo(c.id), sealedTo(b.id)]).toEqual([0, 0, 0]);
  });

  it('lets go of its page for a tap, and comes back to it', async () => {
    const { one, a, rest: [b] } = await devices();
    await makeKeys(one, 2);
    const held = gate();
    server.after.set('keys', () => {
      server.after.clear();
      return held.passed;
    });
    connect(a);
    await eventually(() => server.count('keys') === 1);
    // Answered while repair's request is still out; this one changes nothing and cuts no call
    expect(await a.startOver(null)).toEqual({ type: 'stale' });
    await eventually(() => sealedTo(b.id) === 2);
    expect([askedFor(b.id), server.count('postSeals')]).toEqual([2, 1]);
    held.open();
    await settle();
    expect(server.count('postSeals')).toBe(1);
  });

  it('holds up no other work while it fails or gets no answer', async () => {
    const { one, a, rest: [b] } = await devices(1, { pauses: [60_000] });
    await makeKeys(one, 2);
    server.after.set('missingKeys', () => new Promise(() => {}));
    connect(a);
    await eventually(() => server.count('missingKeys') === 1);
    // Reading the list, and letting a further device in
    const c = await join(a);
    server.after.clear();
    server.faults.set('missingKeys', [BROKEN]);
    connect(a, 'two');
    await eventually(() => askedFor(b.id) === 2);
    const reads = server.count('me');
    a.nudge();
    await eventually(() => server.count('me') > reads);
    expect(c.id).not.toBe(b.id);
    expect(sealedTo(b.id)).toBe(0);
  });
});
