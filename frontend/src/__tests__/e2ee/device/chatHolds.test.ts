// @vitest-environment node
/**
 * What the chat half holds to when tabs, the store or the server misbehave: who
 * a chat is with, when it counts as read, what waits for what, and the limits.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { e2ee } from '@semaphore-chat/shared';
import {
  createHeader,
  generateDeviceKeys,
  signConsent,
  writeEntry,
  writeFirstEntry,
  type DeviceKeys,
} from '../../../e2ee/crypto';
import type { DeviceApi, Reply } from '../../../e2ee/device/api';
import {
  boundedApi,
  handBackRecords,
  signRecord,
  type ChatHost,
} from '../../../e2ee/device/chatTasks';
import { MAX_OPEN_CHATS, type DeviceEngine, type EngineDeps } from '../../../e2ee/device/engine';
import { ListBook } from '../../../e2ee/device/lists';
import { chat as chatOf, load, person as personOf, todo, type State } from '../../../e2ee/rules';
import { lists, mine as myList, on as onRecord, pats, step } from '../rulesSetup';
import * as rules from '../../../e2ee/rules';
import {
  Browser,
  eventually,
  FakeServer,
  listed,
  OTHER_USER,
  stored,
  until,
  USER,
  yes,
} from './fakes';

const CHAT = '33333333-3333-4333-8333-333333333333';
const CHAT_2 = '44444444-4444-4444-8444-444444444444';
const STRANGER = '55555555-5555-4555-8555-555555555555';
const uid = (id: string) => e2ee.uuidToBytes(id) as e2ee.UserId;
const b64 = e2ee.bytesToBase64Url;
const NO_ANSWER = { ok: false, status: null, code: null } as const;
const failing = (status: number, times: number) =>
  Array.from({ length: times }, () => ({ ok: false, status, code: null }) as const);

let server: FakeServer;
let browsers: Browser[];
let channels: BroadcastChannel[];

beforeEach(() => {
  server = new FakeServer();
  server.dm(CHAT);
  server.dm(CHAT_2);
  browsers = [];
  channels = [];
});

afterEach(async () => {
  server.after.clear();
  vi.restoreAllMocks();
  await Promise.all(browsers.map((one) => one.close()));
  for (const channel of channels) channel.close();
});

function browser(): Browser {
  const made = new Browser(server);
  browsers.push(made);
  return made;
}
const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
const channelFor = (name: string) => () => {
  const channel = new BroadcastChannel(name);
  channels.push(channel);
  return channel;
};
function gate() {
  let open!: () => void;
  const shut = new Promise<void>((resolve) => (open = resolve));
  return { shut, open };
}

async function person(user: string) {
  const one = browser();
  const engine = one.tab(server.signIn(user), { userId: user });
  await until(engine, listed);
  return { one, engine };
}

/** My listed device and the other person's; `api` changes what mine is answered. */
async function both(deps: Partial<EngineDeps> = {}, api?: (real: DeviceApi) => Partial<DeviceApi>) {
  const other = await person(OTHER_USER);
  const mine = browser();
  const session = server.signIn();
  const real = server.api(() => session);
  const a = mine.tab(session, { ...deps, ...(api ? { api: { ...real, ...api(real) } } : {}) });
  await until(a, listed);
  return { mine, session, a, theirs: other.one, b: other.engine };
}

const view = (engine: DeviceEngine, chat = CHAT) => engine.getSnapshot().chats[chat];
const held = async (of: Browser, chat = CHAT) => chatOf((await stored(of)).state, chat);

async function turnOn(engine: DeviceEngine) {
  await engine.setEncryption(CHAT, OTHER_USER, true);
  await eventually(() => view(engine)?.mode === 'encrypted' && view(engine)?.turning === null);
}

function headOf(user: string) {
  const list = server.newest(user)!;
  return { generation: list.generation, number: list.head.number, hash: list.head.hash };
}

/** A header about `chat`, written by `user` with `keys`. */
async function headerWith(
  keys: DeviceKeys,
  user: string,
  chat: string,
  members: [string, string],
  unknownHead = false,
) {
  const head = (of: string) => {
    const known = headOf(of);
    return unknownHead && of === user
      ? { ...known, number: known.number + 1, hash: new Uint8Array(32).fill(9) as e2ee.Hash }
      : known;
  };
  const made = await createHeader(keys.sign, {
    user: uid(user),
    chat: e2ee.uuidToBytes(chat) as e2ee.ChatId,
    record: { number: 1, hash: new Uint8Array(32).fill(3) as e2ee.Hash },
    members: [
      { user: uid(members[0]), head: head(members[0]) },
      { user: uid(members[1]), head: head(members[1]) },
    ],
    extension: new Uint8Array(),
  });
  if (!made.ok) throw new Error(made.error);
  return made.value.header;
}

async function headerBy(of: Browser, user: string, chat: string, other = USER) {
  const loaded = await of.store.load(user);
  if (loaded.kind !== 'ok') throw new Error(loaded.kind);
  return b64(await headerWith(loaded.keys!, user, chat, [other, user]));
}

/** A second device of the other person, let in by their first. */
async function secondDevice(first: DeviceEngine) {
  const second = browser().tab(server.signIn(OTHER_USER), { userId: OTHER_USER });
  await until(second, (s) => s.phase === 'waiting');
  await eventually(() => [...server.devices.values()].some((row) => row.status === 'waiting'));
  first.nudge();
  const asked = await until(first, (s) => s.waiting.length === 1);
  await yes(first, asked.waiting[0].id, false);
  await until(second, listed);
  return second;
}

describe('who a chat is with', () => {
  /** A made-up person and device, shown as the other one of CHAT. */
  async function tied() {
    const all = await both();
    const mallory = await person(STRANGER);
    all.a.headers(CHAT, STRANGER, [await headerBy(mallory.one, STRANGER, CHAT)]);
    await eventually(() => view(all.a)?.mode === 'encrypted');
    return { ...all, mallory };
  }

  it('drops a header of another person than the app names', async () => {
    const { a, mine } = await both();
    const mallory = await person(STRANGER);
    const before = server.count('lists');
    a.headers(CHAT, OTHER_USER, [await headerBy(mallory.one, STRANGER, CHAT)]);
    await a.cancelTurn(CHAT_2, OTHER_USER);
    expect(await held(mine)).toBeNull();
    expect(server.count('lists')).toBe(before);
  });

  it('drops a header of another chat than the app names', async () => {
    const { a, mine, theirs } = await both();
    a.headers(CHAT, OTHER_USER, [await headerBy(theirs, OTHER_USER, CHAT_2)]);
    await a.cancelTurn(STRANGER, OTHER_USER);
    expect(await held(mine, CHAT_2)).toBeNull();
    expect(await held(mine)).toBeNull();
  });

  it('asks the server nothing about a writer who is not one of the two', async () => {
    const { a, theirs } = await both();
    const bytes = e2ee.base64UrlToBytes(await headerBy(theirs, OTHER_USER, CHAT))!;
    const outer = await e2ee.readHeaderOuter(bytes);
    if ('outcome' in outer) throw new Error('unread');
    const at = bytes.findIndex((_, i) => outer.user.every((byte, j) => bytes[i + j] === byte));
    bytes.set(uid(STRANGER), at);
    const before = server.count('lists');
    a.headers(CHAT, OTHER_USER, [b64(bytes)]);
    await a.cancelTurn(CHAT_2, OTHER_USER);
    expect(server.count('lists')).toBe(before);
  });

  it('says other_person to a tap that names somebody else, and changes nothing', async () => {
    const { a, mine } = await tied();
    const before = await held(mine);
    expect(before!.with).toBe(STRANGER);
    expect(view(a)!.with).toBe(STRANGER);
    const other = { type: 'other_person' };
    expect(await a.setEncryption(CHAT, OTHER_USER, false)).toEqual(other);
    expect(await a.cancelTurn(CHAT, OTHER_USER)).toEqual(other);
    expect(await a.writeReadable(CHAT, OTHER_USER, null)).toEqual(other);
    expect(await held(mine)).toEqual(before);
  });

  it('does not read a chat opened with somebody else', async () => {
    const { a } = await tied();
    await wait(30);
    const before = server.count('records');
    a.openChat(CHAT, OTHER_USER);
    await wait(60);
    expect(view(a)!.with).toBe(STRANGER);
    expect(server.count('records')).toBe(before);
  });
});

describe('a header that can not be taken yet', () => {
  it('waits by itself while others are taken', async () => {
    const { a, theirs, mine } = await both({}, (real) => ({
      lists: async (id) => (id === STRANGER ? { ok: false, status: 500, code: null } : real.lists(id)),
    }));
    const mallory = await person(STRANGER);
    server.dm(CHAT_2, USER, STRANGER);
    a.headers(CHAT_2, STRANGER, [await headerBy(mallory.one, STRANGER, CHAT_2)]);
    a.headers(CHAT, OTHER_USER, [await headerBy(theirs, OTHER_USER, CHAT)]);
    await eventually(async () => (await held(mine))?.was_on === true);
    a.nudge();
    await wait(30);
    expect(await held(mine, CHAT_2)).toBeNull();
  });

  it('stays while the store can not be written', async () => {
    const { a, theirs, mine } = await both({ pauses: [5, 5, 5, 5, 5] });
    const good = await headerBy(theirs, OTHER_USER, CHAT);
    a.openChat(CHAT_2, OTHER_USER);
    await eventually(() => view(a, CHAT_2)?.checked === true);
    const put = vi.spyOn(mine.store, 'put').mockRejectedValue(new Error('quota'));
    a.headers(CHAT, OTHER_USER, [good]);
    await eventually(() => put.mock.calls.length >= 3);
    await wait(20);
    put.mockRestore();
    a.nudge();
    await eventually(async () => (await held(mine))?.was_on === true);
  });

  it('is one of no more than 500', async () => {
    const { a } = await both();
    a.headers(CHAT, OTHER_USER, Array.from({ length: 600 }, (_, i) => `h${i}`));
    expect((a as unknown as { headerQueue: unknown[] }).headerQueue).toHaveLength(500);
  });
});

describe('the writer of a header', () => {
  /** Puts `entry` after the other person's list on the server. */
  async function extend(entry: (list: e2ee.DeviceList) => Promise<Uint8Array>) {
    const list = server.newest(OTHER_USER)!;
    const next = await e2ee.continueList(list, await entry(list));
    if ('outcome' in next) throw new Error(next.reason);
    server.lists.get(OTHER_USER)!.splice(-1, 1, next);
  }

  const base = (list: e2ee.DeviceList) => ({
    user: uid(OTHER_USER),
    generation: list.generation,
    number: list.head.number + 1,
    previous: list.head.hash,
  });

  /** The other person's list with a second device of `role`, and that device's keys. */
  async function added(theirs: Browser, role: 1 | 2) {
    const first = (await theirs.store.load(OTHER_USER)) as Extract<
      Awaited<ReturnType<Browser['store']['load']>>,
      { kind: 'ok' }
    >;
    const keys = (await generateDeviceKeys()).keys;
    const subject = { sign: keys.sign.public, seal: keys.seal.public, role };
    await extend(async (list) =>
      writeEntry(first.keys!.sign, {
        ...base(list),
        kind: 'add',
        subject,
        consent: await signConsent(keys.sign, uid(OTHER_USER), list.identity, role, subject.seal),
      }),
    );
    return { first: first.keys!, keys, subject };
  }

  async function refused(a: DeviceEngine, mine: Browser, header: Uint8Array) {
    const before = server.count('lists');
    a.headers(CHAT, OTHER_USER, [b64(header)]);
    await eventually(() => server.count('lists') > before);
    await a.cancelTurn(CHAT_2, OTHER_USER);
    await wait(30);
    const { state } = await stored(mine);
    expect(chatOf(state, CHAT)?.was_on ?? false).toBe(false);
    // Nor did the rules hear of the writer
    expect(personOf(state, OTHER_USER)?.met ?? 0).toBe(0);
  }

  it('can not be a recovery key, whose head is known or not', async () => {
    const { a, theirs, mine } = await both();
    const { keys } = await added(theirs, 2);
    await refused(a, mine, await headerWith(keys, OTHER_USER, CHAT, [USER, OTHER_USER], true));
    await refused(a, mine, await headerWith(keys, OTHER_USER, CHAT, [USER, OTHER_USER]));
  });

  it('can not be a device removed before the head the header names', async () => {
    const { a, theirs, mine } = await both();
    const { first, keys, subject } = await added(theirs, 1);
    await extend((list) => writeEntry(first.sign, { ...base(list), kind: 'remove', subject }));
    await refused(a, mine, await headerWith(keys, OTHER_USER, CHAT, [USER, OTHER_USER]));
  });

  it('is checked against the lists kept, without asking again after a restart', async () => {
    const { a, theirs, mine, session } = await both();
    await turnOn(a);
    await a.stop();
    const again = mine.tab(session);
    await until(again, listed);
    server.faults.set('lists', failing(503, 50));
    const before = server.count('lists');
    again.headers(CHAT_2, OTHER_USER, [await headerBy(theirs, OTHER_USER, CHAT_2)]);
    await eventually(async () => (await held(mine, CHAT_2))?.was_on === true);
    expect(server.count('lists')).toBe(before);
  });
});

describe('read since this connection began', () => {
  async function opened() {
    const all = await both();
    all.a.openChat(CHAT, OTHER_USER);
    await eventually(() => view(all.a)?.checked === true);
    return all;
  }

  it('is not so while a change is still to be read', async () => {
    const { a } = await opened();
    const read = gate();
    server.after.set('records', () => read.shut);
    a.recordsChanged(CHAT);
    await eventually(() => view(a)?.checked === false);
    read.open();
    await eventually(() => view(a)?.checked === true);
  });

  it('is not so after a reconnect until read again', async () => {
    const { a } = await opened();
    const read = gate();
    const before = server.count('records');
    server.after.set('records', () => read.shut);
    a.reconnected();
    await eventually(() => server.count('records') === before + 1);
    expect(view(a)!.checked).toBe(false);
    read.open();
    await eventually(() => view(a)?.checked === true);
  });

  it('is not so by an answer from before a reconnect', async () => {
    const { a } = await opened();
    const first = gate();
    const second = gate();
    server.after.set('records', () => first.shut);
    const before = server.count('records');
    a.recordsChanged(CHAT);
    await eventually(() => server.count('records') === before + 1);
    a.reconnected();
    server.after.set('records', () => second.shut);
    first.open();
    await eventually(() => server.count('records') === before + 2);
    expect(view(a)!.checked).toBe(false);
    second.open();
    await eventually(() => view(a)?.checked === true);
  });

  it('is not so by an answer from before a newer change', async () => {
    const { a } = await both();
    const first = gate();
    const second = gate();
    server.after.set('records', () => first.shut);
    a.openChat(CHAT, OTHER_USER);
    await eventually(() => server.count('records') === 1);
    a.recordsChanged(CHAT);
    server.after.set('records', () => second.shut);
    first.open();
    await eventually(() => server.count('records') === 2);
    await wait(30);
    expect(view(a)?.checked ?? false).toBe(false);
    second.open();
    await eventually(() => view(a)?.checked === true);
  });

  it('is not so while the answer could not be stored', async () => {
    const { a, mine } = await both({ pauses: [5] });
    await turnOn(a);
    a.recordsChanged(CHAT);
    await eventually(() => view(a)?.checked === true);
    const later = gate();
    let put: ReturnType<typeof vi.spyOn> | undefined;
    // The store fails from the moment the next records are answered
    server.after.set('records', async () => {
      put = vi.spyOn(mine.store, 'put').mockRejectedValue(new Error('quota'));
    });
    server.records.delete(CHAT);
    a.recordsChanged(CHAT);
    await eventually(() => (put?.mock.calls.length ?? 0) >= 3);
    server.after.set('records', () => later.shut);
    put!.mockRestore();
    a.nudge();
    await wait(60);
    expect(view(a)!.checked).toBe(false);
    later.open();
  });

  it('is tried again when the chat is opened again after the pauses ran out', async () => {
    const { a } = await both();
    server.faults.set('records', failing(503, 4));
    a.openChat(CHAT, OTHER_USER);
    await eventually(() => server.count('records') === 4);
    await wait(30);
    a.openChat(CHAT, OTHER_USER);
    await eventually(() => view(a)?.checked === true);
  });

  it('is not asked again by opening a chat that was read', async () => {
    const { a } = await opened();
    const before = server.count('records');
    a.openChat(CHAT, OTHER_USER);
    await wait(40);
    expect(server.count('records')).toBe(before);
  });
});

describe('open chats and other tabs', () => {
  async function tabs() {
    const channel = channelFor(`semaphore-e2ee:holds-${server.signIn()}`);
    const all = await both({ channel });
    const follower = async () => {
      const tab = all.mine.tab(all.session, { channel });
      await until(tab, (s) => s.phase === 'follower' && s.leader?.phase === 'listed');
      return tab;
    };
    return { ...all, f: await follower(), follower };
  }

  it('leave a chat read, and ask nothing, when another tab connects', async () => {
    const { a, f } = await tabs();
    a.openChat(CHAT, OTHER_USER);
    f.openChat(CHAT, OTHER_USER);
    await eventually(() => view(a)?.checked === true);
    await wait(60);
    const before = server.calls.length;
    f.reconnected();
    f.recordsChanged(CHAT);
    await wait(60);
    expect(server.calls.slice(before)).toEqual([]);
    expect(view(a)!.checked).toBe(true);
  });

  it('are read again for "Try again" in a following tab', async () => {
    const { a, f } = await tabs();
    a.openChat(CHAT, OTHER_USER);
    await eventually(() => view(a)?.checked === true);
    await wait(60);
    const before = server.count('records');
    f.again();
    await eventually(() => server.count('records') > before);
  });

  it('keeps a chat’s view the same object while nothing of it changes, in both tabs', async () => {
    const { a, f } = await tabs();
    a.openChat(CHAT, OTHER_USER);
    await eventually(() => view(a)?.checked === true && !!f.getSnapshot().leader!.chats[CHAT]?.checked);
    await wait(60);
    const [mine, followed] = [view(a), f.getSnapshot().leader!.chats[CHAT]];
    const chats = a.getSnapshot().chats;
    await a.setEncryption(CHAT_2, OTHER_USER, true);
    await eventually(() => view(a, CHAT_2)?.mode === 'encrypted');
    await eventually(() => f.getSnapshot().leader!.chats[CHAT_2]?.mode === 'encrypted');
    expect(a.getSnapshot().chats).not.toBe(chats);
    expect(view(a)).toBe(mine);
    expect(f.getSnapshot().leader!.chats[CHAT]).toBe(followed);
  });

  it('answers a tap with an offer that was taken already, from a following tab, as stale', async () => {
    const { a, f, theirs } = await tabs();
    await turnOn(a);
    const loaded = await theirs.store.load(OTHER_USER);
    if (loaded.kind !== 'ok') throw new Error(loaded.kind);
    // A header of theirs names a list further on than the server shows
    a.headers(CHAT, OTHER_USER, [b64(await headerWith(loaded.keys!, OTHER_USER, CHAT, [OTHER_USER, USER], true))]);
    await eventually(() => !!view(a)?.offers?.length);
    const offer = view(a)!.offers![0];
    expect(await f.useServerDevices(offer)).toEqual({ type: 'none' });
    expect(await f.useServerDevices(offer)).toEqual({ type: 'stale' });
  });

  it('are read by the next leader, whichever tab had them open', async () => {
    const { a, f, follower } = await tabs();
    const g = await follower();
    g.openChat(CHAT, OTHER_USER);
    await eventually(() => view(a)?.checked === true);
    await a.stop();
    await until(f, listed);
    await eventually(() => view(f)?.checked === true);
  });

  it('are no more than a tab remembers', async () => {
    const { a } = await both();
    for (let i = 0; i <= MAX_OPEN_CHATS; i++) {
      a.openChat(`66666666-6666-4666-8666-${String(i).padStart(12, '0')}`, OTHER_USER);
    }
    expect((a as unknown as { opened: Map<string, string> }).opened.size).toBe(MAX_OPEN_CHATS);
  });

  /** A follower beside a lock that a leader of other code holds. */
  async function besideAnother(answer: object | null) {
    const name = 'semaphore-e2ee:holds-other';
    const one = browser();
    const lead = gate();
    void one.locks.request(`semaphore-e2ee:${USER}`, {}, () => lead.shut);
    const b = one.tab(server.signIn(), { tapTimeout: 40, channel: channelFor(name) });
    await until(b, (s) => s.phase === 'follower');
    const leader = channelFor(name)();
    const heard: { tap: { what: string } }[] = [];
    leader.onmessage = (event: MessageEvent) => {
      if (event.data.type !== 'tap') return;
      heard.push(event.data);
      if (answer) leader.postMessage({ type: 'answer', request: (event.data as { request: string }).request, answer });
    };
    return { one, b, heard, leader, release: lead.open };
  }

  it('are told again after a leader that did not know what was asked', async () => {
    const { b, heard, release } = await besideAnother({ type: 'stale' });
    b.headers(CHAT, OTHER_USER, ['h']);
    await until(b, (s) => s.unanswered);
    release();
    await until(b, listed);
    expect(heard).toHaveLength(1);
    // Taken by this tab itself
    await eventually(() => (b as unknown as { headerQueue: unknown[] }).headerQueue.length === 0);
    expect((b as unknown as { unheard: Map<string, unknown> }).unheard.size).toBe(0);
  });

  it('are told again when said again while being told', async () => {
    const { b, heard, leader } = await besideAnother(null);
    b.openChat(CHAT, OTHER_USER);
    await eventually(() => heard.length === 1);
    b.openChat(CHAT, OTHER_USER);
    const { request } = heard[0] as unknown as { request: string };
    leader.postMessage({ type: 'answer', request, answer: { type: 'none' } });
    await eventually(() => heard.length === 2);
  });

  it('fill in what a leader’s snapshot lacks', async () => {
    const { b, leader } = await besideAnother(null);
    leader.postMessage({ type: 'snapshot', snapshot: { phase: 'listed' } });
    await until(b, (s) => s.leader?.phase === 'listed');
    expect(b.getSnapshot().leader!.chats).toEqual({});
  });

  it('give no answer to a tap that is not known', async () => {
    const name = 'semaphore-e2ee:holds-unknown';
    const { a } = await both({ channel: channelFor(name) });
    const other = channelFor(name)();
    const answers: string[] = [];
    other.onmessage = (event: MessageEvent) => {
      if (event.data.type === 'answer') answers.push(event.data.request);
    };
    const until_ = Date.now() + 1000;
    other.postMessage({ type: 'tap', request: 'new', tap: { what: 'send' }, until: until_ });
    other.postMessage({ type: 'tap', request: 'known', tap: { what: 'dismiss', id: 1 }, until: until_ });
    await eventually(() => answers.length > 0);
    expect([a.getSnapshot().phase, answers]).toEqual(['listed', ['known']]);
  });

  it('keep no more than 200 notes nobody heard', async () => {
    const { b } = await besideAnother(null);
    for (let i = 0; i < 300; i++) b.headers(CHAT, OTHER_USER, [`h${i}`]);
    expect((b as unknown as { unheard: Map<string, unknown> }).unheard.size).toBe(200);
  });

  it('are kept by the tab that leads next', async () => {
    const { mine, session, a, theirs } = await both();
    await a.stop();
    const lead = gate();
    void mine.locks.request(`semaphore-e2ee:${USER}`, {}, () => lead.shut);
    const b = mine.tab(session, { tapTimeout: 40 });
    await until(b, (s_) => s_.phase === 'follower');
    b.headers(CHAT, OTHER_USER, [await headerBy(theirs, OTHER_USER, CHAT)]);
    await until(b, (s_) => s_.unanswered);
    lead.open();
    await eventually(async () => (await held(mine))?.was_on === true);
  });
});

describe('posting to a chat', () => {
  it('is not without pause when the server’s answers go up and down', async () => {
    const { a } = await both({ pauses: [50, 100, 200] });
    for (const on of [true, false, true]) {
      await a.setEncryption(CHAT, OTHER_USER, on);
      await eventually(() => view(a)?.turning === null && view(a)?.mode === (on ? 'encrypted' : 'readable'));
    }
    const all = server.records.get(CHAT)!.map((record) => record.bytes);
    let n = 0;
    server.reorder = () => all.slice(0, n++ % 3);
    const before = server.count('postRecords');
    a.recordsChanged(CHAT);
    await wait(600);
    expect(server.count('postRecords') - before).toBeLessThan(8);
  });

  /** A list of the other person that the server has lost the end of, and a chat that is on. */
  async function shortList(api: (real: DeviceApi) => Partial<DeviceApi>, deps: Partial<EngineDeps> = {}) {
    const all = await both({ callTimeout: 30, tapTimeout: 500, ...deps }, api);
    await turnOn(all.a);
    const short = server.newest(OTHER_USER)!;
    const second = await secondDevice(all.b);
    all.a.listChanged(OTHER_USER);
    await eventually(
      async () => (await all.mine.record())!.lists![OTHER_USER][0].entries.length > b64(short.bytes).length,
    );
    await Promise.all([all.b.stop(), second.stop()]);
    const lose = () => {
      server.lists.set(OTHER_USER, [short]);
      all.a.listChanged(OTHER_USER);
    };
    return { ...all, short, lose };
  }

  it.each(['refused', 'hung', 'control'])(
    'gives records back, and takes taps, while entries are %s',
    async (how) => {
      let bad = false;
      const { a, lose } = await shortList((real) => ({
        addEntries: (user, body) => {
          if (!bad || how === 'control') return real.addEntries(user, body);
          if (how === 'hung') return new Promise<Reply<never>>(() => {});
          return Promise.resolve({ ok: false, status: 404, code: null });
        },
      }));
      bad = true;
      lose();
      await wait(100);
      expect(await a.cancelTurn(CHAT_2, OTHER_USER)).toEqual({ type: 'none' });
      server.records.delete(CHAT);
      a.recordsChanged(CHAT);
      await eventually(() => server.records.get(CHAT)?.length === 1);
    },
  );

  it('gives a person’s entries back before the records', async () => {
    const { a, lose } = await shortList(() => ({}), { pauses: [20, 40, 80] });
    server.faults.set('addEntries', failing(503, 2));
    server.records.delete(CHAT);
    const before = server.calls.length;
    lose();
    a.recordsChanged(CHAT);
    await eventually(() => server.records.get(CHAT)?.length === 1);
    const calls = server.calls.slice(before);
    expect(calls.filter((call) => call === 'addEntries')).toHaveLength(3);
    expect(calls.indexOf('postRecords')).toBeGreaterThan(calls.lastIndexOf('addEntries'));
  });

  it('asks for no entries of a generation older than the server’s newest', async () => {
    const { a, mine, short } = await shortList(() => ({}));
    // They have started over, and the older list stays short
    const keys = (await generateDeviceKeys()).keys;
    const entry = await writeFirstEntry(keys.sign, uid(OTHER_USER), short.generation + 1, keys.seal.public);
    const fresh = (await e2ee.readList(uid(OTHER_USER), entry)) as e2ee.DeviceList;
    server.lists.set(OTHER_USER, [short, fresh]);
    const before = server.count('addEntries');
    a.listChanged(OTHER_USER);
    await eventually(async () =>
      todo((await stored(mine)).state).some((task) => task.do.type === 'hand_back_entries'),
    );
    await wait(60);
    expect(server.count('addEntries')).toBe(before);
  });

  it('reads a person’s lists again for a signer it does not know', async () => {
    const { a, b } = await both();
    await turnOn(a);
    const second = await secondDevice(b);
    second.openChat(CHAT, USER);
    await eventually(() => view(second)?.mode === 'encrypted');
    await second.setEncryption(CHAT, USER, false);
    await eventually(() => server.records.get(CHAT)?.length === 2);
    a.recordsChanged(CHAT);
    await eventually(() => view(a)?.mode === 'asked');
  });

  it('keeps only times that are times, of records that are held', async () => {
    const { a } = await both();
    await turnOn(a);
    const bytes = server.records.get(CHAT)![0].bytes;
    const times = () => (a as unknown as { times: Map<string, Map<string, string>> }).times.get(CHAT)!;
    server.records.get(CHAT)![0].time = 'soon'.repeat(1000);
    server.reorder = (records) => [...records, 'junk'];
    a.recordsChanged(CHAT);
    await eventually(() => view(a)?.checked === true);
    expect([...times().keys()]).toEqual([bytes]);
    expect(view(a)!.lines[0].at).toBe(new Date(1_700_000_000_000).toISOString());
  });

  it('takes an answer without records as no answer', async () => {
    const { a } = await both();
    server.faults.set('records', [{ ok: true, value: {} } as never]);
    const before = server.count('me');
    a.openChat(CHAT, OTHER_USER);
    await eventually(() => view(a)?.checked === true);
    expect([server.count('records'), server.count('me')]).toEqual([2, before]);
  });

  it('shows an off of a device that no longer counts as ignored', async () => {
    const { a } = await both();
    await turnOn(a);
    const state = JSON.parse((a as unknown as { text: string }).text) as {
      chats: Record<string, { records: Record<string, unknown>[] }>;
    };
    const [first] = state.chats[CHAT].records;
    state.chats[CHAT].records.push({ ...first, number: 2, kind: 'off', device: STRANGER, hash: 'x', bytes: 'x' });
    const loaded = load(state);
    if (!loaded.ok) throw new Error(loaded.error);
    const views = (a as unknown as { chatViews(s: State): Record<string, { lines: { kind: string }[] }> }).chatViews(
      loaded.state,
    );
    expect(views[CHAT].lines.map((line) => line.kind)).toEqual(['on', 'off_ignored']);
  });

  it('keeps nothing of a chat in memory after leaving', async () => {
    const { a, b } = await both();
    await turnOn(a);
    void b;
    a.openChat(CHAT, OTHER_USER);
    expect(await a.signOut('delete')).toEqual({ type: 'done' });
    const inner = a as unknown as {
      book: ListBook;
      checkedChats: Set<string>;
      opened: Map<string, string>;
    };
    expect([inner.book.of(OTHER_USER), inner.checkedChats.size, inner.opened.size]).toEqual([[], 0, 0]);
  });
});

describe('the order of tasks', () => {
  /** The first task of the given ones that can be done. */
  async function next(tasks: object[]) {
    const { a } = await both();
    const state = JSON.parse((a as unknown as { text: string }).text) as { todo: object[]; next_task: number };
    await a.stop();
    state.todo = tasks.map((todo_, at) => ({ id: at + 1, do: todo_ }));
    state.next_task = tasks.length + 1;
    const loaded = load(state);
    if (!loaded.ok) throw new Error(loaded.error);
    const engine = a as unknown as { state: State; nextTask(): { do: { type: string } } | null };
    engine.state = loaded.state;
    return engine.nextTask()?.do.type;
  }

  it.each([
    ['hand_back_records', { type: 'register', identity: null }],
    ['hand_back_records', { type: 'new_keys', keep_old: true }],
    ['sign_record', { type: 'register', identity: null }],
    ['sign_record', { type: 'new_keys', keep_old: true }],
  ])('%s waits for %o', async (type, first) => {
    const second =
      type === 'sign_record'
        ? { type, chat: CHAT, on: true, after: null }
        : { type, chat: CHAT, from: 0 };
    expect(await next([second, first])).toBe(first.type);
  });
});

describe('a device that is not listed', () => {
  /** A host whose device waits for a yes and holds one record. */
  async function host() {
    let state = await lists(rules.newState('me', 'd9', 's-d9'), 'me', myList());
    state = await lists(state, 'pat', pats());
    state = await step(state, { type: 'records', chat: 'c', with: 'pat', chain: [onRecord()], rest: null });
    const post = vi.fn();
    const records = vi.fn(async () => NO_ANSWER);
    const made = {
      userId: 'me',
      api: { postRecords: post, records },
      state: () => state,
      keys: () => ({}),
      withUser: () => 'pat',
      stamp: () => () => true,
    } as unknown as ChatHost;
    return { made, post, records };
  }

  it('posts no records back', async () => {
    const { made, post } = await host();
    expect(await handBackRecords(made, { type: 'hand_back_records', chat: 'c', from: 0 })).toBe('wait');
    expect(post).not.toHaveBeenCalled();
  });

  it('signs nothing on a record it does not hold, and reads first', async () => {
    const { made, post, records } = await host();
    const action = { type: 'sign_record', chat: 'c', on: false, after: { number: 5, hash: 'AAAA' } } as const;
    expect(await signRecord(made, action)).toBe('retry');
    expect([records.mock.calls.length, post.mock.calls.length]).toEqual([1, 0]);
  });
});

describe('a refusal that carries records', () => {
  it.each([[{ records: 'text' }], [{ records: [1, 2] }], [{}], [undefined]])(
    'is as no answer when they are not: %o',
    async (body) => {
      const { a } = await both();
      server.faults.set('postRecords', [
        { ok: false, status: 409, code: 'E2EE_CHANGE_STALE', body } as never,
      ]);
      const before = server.count('me');
      await turnOn(a);
      expect([server.count('postRecords'), server.count('me')]).toEqual([2, before]);
    },
  );
});

describe('calls to the server', () => {
  it('are each given up as not answered, the long ones later', async () => {
    const never = () => new Promise<never>(() => {});
    const names = Object.keys(server.api(() => 's'));
    const api = boundedApi(Object.fromEntries(names.map((name) => [name, never])) as unknown as DeviceApi, 20);
    const took = new Map<string, number>();
    const from = Date.now();
    await Promise.all(
      names.map(async (name) => {
        const call = api[name as keyof DeviceApi] as () => Promise<Reply<unknown>>;
        expect(await call()).toEqual(NO_ANSWER);
        took.set(name, Date.now() - from);
      }),
    );
    expect(took.get('me')!).toBeLessThan(45);
    expect(took.get('lists')!).toBeLessThan(45);
    expect(took.get('createList')!).toBeGreaterThanOrEqual(55);
  });

  it('do not stop taps when my own lists get no answer', async () => {
    let hang = false;
    const { a } = await both({ callTimeout: 30, tapTimeout: 500 }, (real) => ({
      me: () => (hang ? new Promise<never>(() => {}) : real.me()),
    }));
    hang = true;
    a.nudge();
    await wait(10);
    expect(await a.cancelTurn(CHAT, OTHER_USER)).toEqual({ type: 'none' });
  });
});

describe('the bytes of the lists', () => {
  it('are cut to what was accepted', async () => {
    const { a, b } = await both();
    await turnOn(a);
    const one = server.newest(OTHER_USER)!;
    await secondDevice(b);
    const book = new ListBook();
    book.add(OTHER_USER, [server.newest(OTHER_USER)!]);
    const found = await book.accepted(OTHER_USER, {
      [OTHER_USER]: { lists: [{ generation: one.generation, entries: [{ hash: b64(one.head.hash) }] }] },
    });
    expect(found.map((list) => list.entries.length)).toEqual([1]);
  });
});
