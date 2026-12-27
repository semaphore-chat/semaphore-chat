// @vitest-environment node
/**
 * What happens around devices: older messages for a new one, starting over,
 * signing out and removing, against the checking fake server.
 */
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { e2ee } from '@semaphore-chat/shared';
import * as crypto from '../../../e2ee/crypto';
import { own } from '../../../e2ee/rules';
import type { DeviceEngine, EngineDeps } from '../../../e2ee/device/engine';
import type { E2eeSnapshot } from '../../../e2ee/device/snapshot';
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

const b64 = e2ee.bytesToBase64Url;
const BROKEN = { ok: false, status: 503, code: null } as const;
const OFFLINE = { ok: false, status: null, code: null } as const;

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
  server.faults.clear();
  await Promise.all(browsers.map((one) => one.close()));
});

const pair = () => pairOf(browser, server);

/** `count` sending keys written by the first browser's device, newest first on the server. */
async function makeKeys(writer: Browser, count: number): Promise<string[]> {
  const keys = (await stored(writer)).keys!;
  const list = server.newest()!;
  const user = e2ee.uuidToBytes(USER) as e2ee.UserId;
  const other = e2ee.uuidToBytes(OTHER_USER) as e2ee.UserId;
  const made: FakeServer['keys'] = [];
  for (let i = 0; i < count; i++) {
    const header = await crypto.createHeader(keys.sign, {
      user,
      chat: crypto.drawBytes(undefined, 16) as e2ee.ChatId,
      record: { number: 1, hash: new Uint8Array(32) as e2ee.Hash },
      members: [
        { user, head: list.head },
        { user: other, head: list.head },
      ],
      extension: new Uint8Array(),
    });
    if (!header.ok) throw new Error(header.error);
    const read = await e2ee.readHeaderOuter(header.value.header);
    if ('outcome' in read) throw new Error(read.reason);
    const sealed = await crypto.sealKey(read, header.value.key, list, keys.sign.deviceId);
    if (!sealed.ok) throw new Error(sealed.error);
    made.push({
      ref: b64(read.keyRef),
      header: b64(header.value.header),
      seals: new Map([[e2ee.bytesToUuid(keys.sign.deviceId)!, b64(sealed.value)]]),
    });
  }
  server.keys.push(...made);
  return made.map((key) => key.ref);
}

const sealedTo = (device: string) => server.keys.filter((key) => key.seals.has(device)).length;

/** The new device opens every key handed to it. */
async function opensAll(of: Browser, device: string): Promise<void> {
  const keys = (await stored(of)).keys!;
  for (const key of server.keys) {
    const header = await e2ee.readHeaderOuter(e2ee.base64UrlToBytes(key.header)!);
    if ('outcome' in header) throw new Error(header.reason);
    const opened = await crypto.openSeal(
      e2ee.base64UrlToBytes(key.seals.get(device)!)!,
      header,
      keys.sign.deviceId,
      keys.seal,
    );
    expect('outcome' in opened).toBe(false);
  }
}

/** A yes with the older messages, with keys already there and a small batch. */
async function withHistory(count: number, deps: Partial<EngineDeps> = {}) {
  const one = browser();
  const sessionA = server.signIn();
  const a = one.tab(sessionA, { historyBatch: 3, ...deps });
  await until(a, listed);
  const refs = await makeKeys(one, count);
  const two = browser();
  const sessionB = server.signIn();
  const b = two.tab(sessionB);
  await until(b, waiting);
  await eventually(() => [...server.devices.values()].some((row) => row.status === 'waiting'));
  a.nudge();
  const device = (await until(a, (s) => s.waiting.length === 1)).waiting[0].id;
  return { one, a, sessionA, two, b, sessionB, device, refs };
}

const notSending = (device: string) => (s: E2eeSnapshot) =>
  s.devices.some((item) => item.id === device && !item.sendingHistory);

describe('older messages for a new device', () => {
  it('seals every key to it, newest first, a part at a time', async () => {
    const { a, two, device, refs } = await withHistory(8);
    const sent: string[][] = [];
    const api = server.keys;
    server.after.set('postSeals', async () => {
      sent.push(api.filter((key) => key.seals.has(device)).map((key) => key.ref));
    });
    await yes(a, device, true);
    await eventually(() => sealedTo(device) === 8);
    await until(a, notSending(device));
    expect(sent.map((part) => part.length)).toEqual([3, 6, 8]);
    expect(sent[0]).toEqual(refs.slice(0, 3));
    await opensAll(two, device);
    expect((await stored(browsers[0])).record.history).toEqual({});
  });

  it('sends none without the switch, and all of them from the button later', async () => {
    const { a, device } = await withHistory(4);
    await yes(a, device, false);
    await until(a, (s) => s.devices.length === 2);
    await eventually(() => server.notes.has(device));
    expect([server.count('missingKeys'), sealedTo(device)]).toEqual([0, 0]);
    expect(await a.sendHistory(device)).toEqual({ type: 'none' });
    await eventually(() => sealedTo(device) === 4);
  });

  it('steps over keys this browser cannot open', async () => {
    const { a, device } = await withHistory(7);
    const mine = a.getSnapshot().deviceId!;
    // Sealed to some other device of mine only, which the server still lists first
    server.keys[1].seals = new Map([[mine, b64(new Uint8Array(81))]]);
    server.keys[3].seals = new Map([[mine, b64(new Uint8Array(81))]]);
    await yes(a, device, true);
    await eventually(() => sealedTo(device) === 5);
    await until(a, notSending(device));
  });

  it('goes on where it was after a reload', async () => {
    const { one, a, sessionA, device, refs } = await withHistory(8);
    server.after.set('postSeals', async () => {
      server.after.clear();
      server.faults.set('missingKeys', Array.from({ length: 4 }, () => BROKEN));
    });
    await yes(a, device, true);
    await eventually(() => server.count('missingKeys') === 5);
    expect((await one.record())!.history![device].before).toBe(refs[2]);
    await a.stop();
    const asked: (string | undefined)[] = [];
    const api = server.api(() => sessionA);
    one.tab(sessionA, {
      historyBatch: 3,
      api: {
        ...api,
        missingKeys: (target, before, limit) => {
          asked.push(before);
          return api.missingKeys(target, before, limit);
        },
      },
    });
    await eventually(() => sealedTo(device) === 8);
    expect(asked).toEqual([refs[2], refs[5]]);
  });

  it('starts again from the newest when the key it stopped at is gone', async () => {
    const { a, device, refs } = await withHistory(8);
    server.after.set('postSeals', async () => {
      server.after.clear();
      server.keys.splice(server.keys.findIndex((key) => key.ref === refs[2]), 1);
    });
    await yes(a, device, true);
    await eventually(() => sealedTo(device) === 7);
  });

  it('stops when the device is removed halfway', async () => {
    const { one, a, device } = await withHistory(8);
    server.after.set('postSeals', async () => {
      server.after.clear();
      await (
        await removal(server, one, device)
      )();
    });
    await yes(a, device, true);
    await eventually(() => server.count('postSeals') === 1);
    a.nudge();
    await eventually(() => server.newest()!.active.length === 1);
    await until(a, (s) => s.devices.length === 1);
    expect(sealedTo(device)).toBe(3);
    const posts = server.count('postSeals');
    a.nudge();
    await until(a, listed);
    expect([server.count('postSeals'), sealedTo(device)]).toEqual([posts, 3]);
  });

  it.each(['missingKeys', 'keys', 'postSeals'])('tries again when %s fails', async (call) => {
    const { a, device } = await withHistory(5);
    server.faults.set(call, [BROKEN, OFFLINE]);
    await yes(a, device, true);
    await eventually(() => sealedTo(device) === 5);
    expect(server.count(call)).toBeGreaterThanOrEqual(3);
  });

  it('is sent by the tab that does the work when another one is tapped', async () => {
    const { one, sessionA, a, device } = await withHistory(4);
    await yes(a, device, false);
    await eventually(() => server.notes.has(device));
    const channel = () => new BroadcastChannel('history-tabs');
    await a.stop();
    const leader = one.tab(sessionA, { channel });
    await until(leader, listed);
    const follower = one.tab(sessionA, { channel });
    await until(follower, (s) => s.phase === 'follower' && s.leader !== null);
    expect(await follower.sendHistory(device)).toEqual({ type: 'none' });
    await eventually(() => sealedTo(device) === 4);
    await follower.stop();
  });
});

/** Two listed devices. */
async function two() {
  const made = await pair();
  await yes(made.a, made.device, false);
  await until(made.a, (s) => s.devices.length === 2);
  await eventually(() => server.notes.has(made.device));
  made.b.nudge();
  await until(made.b, (s) => listed(s) && s.devices.length === 2);
  await eventually(async () => !own((await stored(made.second)).state).awaits_note);
  return made;
}

const activeIds = async () =>
  Promise.all(server.newest()!.active.map(async (one) => e2ee.bytesToUuid(await e2ee.deviceId(one.sign))!));

describe('signing out', () => {
  it('removes this browser, deletes its keys and leaves the session to the sign-out', async () => {
    const { a, b, second, device, sessionB } = await two();
    expect(await b.signOut('ask')).toEqual({ type: 'done' });
    expect(await activeIds()).not.toContain(device);
    expect(await second.record()).toBeNull();
    expect(server.count('endSession')).toBe(0);
    // The server ended it with the removal
    expect(server.sessions.has(sessionB)).toBe(false);
    a.nudge();
    await until(a, (s) => s.devices.length === 1);
  });

  it('asks on the last device, and changes nothing until answered', async () => {
    const one = browser();
    const engine = one.tab(server.signIn());
    await until(engine, listed);
    expect(await engine.signOut('ask')).toEqual({ type: 'last_device' });
    expect(await engine.signOut('keep')).toEqual({ type: 'sign_out' });
    expect((await one.record())!.keys).not.toBeNull();
    expect(server.newest()!.entries).toHaveLength(1);
    expect(await engine.signOut('delete')).toEqual({ type: 'done' });
    expect(await one.record()).toBeNull();
    expect(server.newest()!.active).toHaveLength(0);
  });

  it.each(['me', 'addEntries'])('goes on when %s fails, and deletes the keys', async (call) => {
    const { b, second, device } = await two();
    server.faults.set(call, [BROKEN]);
    expect(await b.signOut('ask')).toEqual({ type: 'done' });
    expect(await second.record()).toBeNull();
    expect(await activeIds()).toContain(device);
  });

  it('does not hang on a server that never answers', async () => {
    const { second, sessionB, b } = await two();
    await b.stop();
    const api = server.api(() => sessionB);
    let hang = false;
    const engine = second.tab(sessionB, {
      signOutServer: 30,
      api: {
        ...api,
        me: () => (hang ? new Promise(() => {}) : api.me()),
      },
    });
    await until(engine, listed);
    hang = true;
    // The loop itself is stuck in a read when the tap comes
    engine.nudge();
    expect(await engine.signOut('ask')).toEqual({ type: 'done' });
    expect(await second.record()).toBeNull();
  });

  it('is done by the tab that does the work when another one signs out', async () => {
    const { second, sessionB, b } = await two();
    await b.stop();
    const channel = () => new BroadcastChannel('sign-out-tabs');
    const leader = second.tab(sessionB, { channel });
    await until(leader, listed);
    const follower = second.tab(sessionB, { channel });
    await until(follower, (s) => s.phase === 'follower' && s.leader !== null);
    expect(await follower.signOut('ask')).toEqual({ type: 'done' });
    expect(await second.record()).toBeNull();
    await follower.stop();
  });

  it('purges a record whatever its number', async () => {
    const one = browser();
    const engine = one.tab(server.signIn());
    await until(engine, listed);
    await engine.stop();
    await one.store.purge(USER);
    expect(await one.record()).toBeNull();
  });
});

describe('removing another device', () => {
  it('takes it off the list first, then ends its session', async () => {
    const { a, sessionB, device } = await two();
    server.calls.length = 0;
    expect(await a.remove([device])).toEqual({ type: 'done' });
    expect(await activeIds()).not.toContain(device);
    expect(server.sessions.has(sessionB)).toBe(false);
    const order = server.calls.filter((call) => call === 'addEntries' || call === 'endSession');
    expect(order[0]).toBe('addEntries');
    await until(a, (s) => s.devices.length === 1);
  });

  it('removes several in one request', async () => {
    const { a, device } = await two();
    const third = browser();
    await until(third.tab(server.signIn()), waiting);
    await eventually(() => server.devices.size === 3);
    a.nudge();
    const other = (await until(a, (s) => s.waiting.length === 1)).waiting[0].id;
    await yes(a, other, false);
    await until(a, (s) => s.devices.length === 3);
    server.calls.length = 0;
    expect(await a.remove([device, other])).toEqual({ type: 'done' });
    expect(server.count('addEntries')).toBe(1);
    expect(server.newest()!.active).toHaveLength(1);
  });

  it.each(['me', 'addEntries'])('says so when %s fails, keeps the session, and does it later', async (call) => {
    const { a, sessionB, device } = await two();
    server.faults.set(call, [OFFLINE, OFFLINE, OFFLINE, OFFLINE, OFFLINE]);
    const answer = await a.remove([device]);
    expect(answer).toMatchObject({ type: 'refused' });
    if (call === 'addEntries') expect(server.sessions.has(sessionB)).toBe(true);
    server.faults.clear();
    a.nudge();
    await eventually(async () => !(await activeIds()).includes(device) && !server.sessions.has(sessionB));
  });

  it('keeps a removed device from coming back by itself', async () => {
    const { a, second, device } = await two();
    await a.remove([device]);
    expect((await second.record())!.keys).not.toBeNull();
  });
});

/** A browser that waits, with the only other device gone for good. */
async function lost() {
  const made = await pair();
  await made.a.stop();
  return made;
}

describe('starting over', () => {
  it('says whether anything is lost, and needs the proof', async () => {
    const { b } = await lost();
    expect(await b.startOver(null)).toEqual({ type: 'needs_proof', warn: false });
    server.sealed = true;
    expect(await b.startOver(null)).toEqual({ type: 'needs_proof', warn: true });
    expect(server.count('createList')).toBe(1);
  });

  it('makes new keys and a new list, and ends the other sessions', async () => {
    const { b, sessionA, sessionB, second, device } = await lost();
    const before = server.newest()!;
    expect(await b.startOver({ password: 'right' })).toEqual({ type: 'done' });
    const after = server.newest()!;
    expect(after.generation).toBeGreaterThan(before.generation);
    expect(after.active).toHaveLength(1);
    const snapshot = await until(b, listed);
    expect(snapshot.deviceId).not.toBe(device);
    expect(snapshot.startingOver).toBe(false);
    expect([server.sessions.has(sessionA), server.sessions.has(sessionB)]).toEqual([false, true]);
    expect((await second.record())!.oldKeys).toHaveLength(1);
    await eventually(async () => (await second.record())!.registered?.identity !== null);
  });

  it('after a wrong password says so, stays able to try again, also after a reload', async () => {
    const { b, second, sessionB } = await lost();
    expect(await b.startOver({ password: 'wrong' })).toEqual({ type: 'refused', status: 403, code: null });
    await until(b, (s) => s.startingOver);
    expect(server.lists.get(USER)).toHaveLength(1);
    await b.stop();
    const again = second.tab(sessionB);
    await until(again, (s) => s.phase === 'starting' && s.startingOver);
    expect(await again.startOver({ password: 'right' })).toEqual({ type: 'done' });
    await until(again, listed);
    expect(server.lists.get(USER)).toHaveLength(2);
  });

  it.each(['me', 'createList'])('can be tried again when %s fails', async (call) => {
    const { b } = await lost();
    server.faults.set(call, [BROKEN]);
    expect(await b.startOver({ password: 'right' })).toMatchObject({ type: 'refused', status: 503 });
    expect(await b.startOver({ password: 'right' })).toEqual({ type: 'done' });
    expect(server.lists.get(USER)).toHaveLength(2);
  });

  it('can be done twice, by two browsers one after the other', async () => {
    const { b } = await lost();
    await b.startOver({ password: 'right' });
    await until(b, listed);
    await b.stop();
    const third = browser();
    const engine: DeviceEngine = third.tab(server.signIn());
    await until(engine, waiting);
    expect(await engine.startOver({ password: 'right' })).toEqual({ type: 'done' });
    await until(engine, listed);
    const lists = server.lists.get(USER)!;
    expect(lists).toHaveLength(3);
    expect(lists[2].generation).toBeGreaterThan(lists[1].generation);
  });

  it('is done by the tab that does the work when another one asks', async () => {
    const { b, second, sessionB } = await lost();
    await b.stop();
    const channel = () => new BroadcastChannel('start-over-tabs');
    const leader = second.tab(sessionB, { channel });
    await until(leader, waiting);
    const follower = second.tab(sessionB, { channel });
    await until(follower, (s) => s.phase === 'follower' && s.leader !== null);
    expect(await follower.startOver({ password: 'right' })).toEqual({ type: 'done' });
    await until(leader, listed);
    await follower.stop();
  });
});
