// @vitest-environment node
/** The chat half of the engine: records, hand-backs, headers, other tabs. */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { e2ee } from '@semaphore-chat/shared';
import { createHeader } from '../../../e2ee/crypto';
import * as chatTasks from '../../../e2ee/device/chatTasks';
import { MAX_HELD_HEADERS, type DeviceEngine, type EngineDeps } from '../../../e2ee/device/engine';
import type { E2eeSnapshot } from '../../../e2ee/device/snapshot';
import { DeviceStore } from '../../../e2ee/device/store';
import { apply, chat as chatOf, person, todo } from '../../../e2ee/rules';
import {
  Browser,
  eventually,
  FakeServer,
  listed,
  OTHER_USER,
  pairOf,
  stored,
  until,
  USER,
} from './fakes';

const CHAT = '33333333-3333-4333-8333-333333333333';
const CHAT_2 = '44444444-4444-4444-8444-444444444444';
const STRANGER = '55555555-5555-4555-8555-555555555555';

let server: FakeServer;
let browsers: Browser[];
let channels: BroadcastChannel[];

function browser(): Browser {
  const made = new Browser(server);
  browsers.push(made);
  return made;
}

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

const channelFor = (name: string) => () => {
  const channel = new BroadcastChannel(name);
  channels.push(channel);
  return channel;
};

/** A listed device of the other person. */
async function friend() {
  const theirs = browser();
  const engine = theirs.tab(server.signIn(OTHER_USER), { userId: OTHER_USER });
  await until(engine, listed);
  return { theirs, engine };
}

/** My listed device, and the other person's. */
async function both(deps: Partial<EngineDeps> = {}) {
  const other = await friend();
  const mine = browser();
  const session = server.signIn();
  const a = mine.tab(session, deps);
  await until(a, listed);
  return { mine, session, a, ...other };
}

const view = (engine: DeviceEngine, chat = CHAT) => engine.getSnapshot().chats[chat];
const viewIs = (engine: DeviceEngine, pass: (chat: NonNullable<ReturnType<typeof view>>) => boolean, chat = CHAT) =>
  until(engine, (s: E2eeSnapshot) => s.chats[chat] !== undefined && pass(s.chats[chat]));
const encrypted = (engine: DeviceEngine) => viewIs(engine, (c) => c.mode === 'encrypted' && c.turning === null);
const serverRecords = (chat = CHAT) => server.records.get(chat)?.length ?? 0;

/** Turn on as my device, and wait until it is. */
async function turnedOn(engine: DeviceEngine) {
  expect(await engine.setEncryption(CHAT, OTHER_USER, true)).toEqual({ type: 'none' });
  await encrypted(engine);
}

/** A head as a header names it; the generation is that of the list. */
type Named = Pick<e2ee.Head, 'number' | 'hash'>;

interface HeaderOf {
  /** The writer’s own head, and mine, where not those of the lists the server has. */
  theirs: Named;
  mine: Named;
  forged: boolean;
  /** Whose device writes it. */
  writer: string;
}

/** A header about `chat`, of the other person's device unless `writer` says otherwise. */
async function headerFrom(theirs: Browser, chat: string, more: Partial<HeaderOf> = {}): Promise<string> {
  const writer = more.writer ?? OTHER_USER;
  const loaded = await theirs.store.load(writer);
  if (loaded.kind !== 'ok') throw new Error(loaded.kind);
  const member = (user: string, named?: Named) => {
    const list = server.newest(user)!;
    const { number, hash } = named ?? list.head;
    return { user: e2ee.uuidToBytes(user) as e2ee.UserId, head: { generation: list.generation, number, hash } };
  };
  const made = await createHeader(loaded.keys!.sign, {
    user: e2ee.uuidToBytes(writer) as e2ee.UserId,
    chat: e2ee.uuidToBytes(chat) as e2ee.ChatId,
    record: { number: 1, hash: new Uint8Array(32).fill(3) as e2ee.Hash },
    members: [member(USER, more.mine), member(OTHER_USER, more.theirs)],
    extension: new Uint8Array(),
  });
  if (!made.ok) throw new Error(made.error);
  const bytes = made.value.header;
  if (more.forged) bytes[bytes.length - 1] ^= 1;
  return e2ee.bytesToBase64Url(bytes);
}

describe('turning on and off', () => {
  it('signs and posts an on, then an off, and keeps the accepted lists’ bytes', async () => {
    const { a, mine } = await both();
    await turnedOn(a);
    expect(serverRecords()).toBe(1);
    expect(view(a)).toMatchObject({
      mode: 'encrypted',
      finishing: false,
      checked: true,
      asked: null,
      nobodyCanRead: false,
      seen: { encrypted: true },
      lines: [{ number: 1, kind: 'on', user: USER, at: new Date(1_700_000_000_000).toISOString() }],
    });
    const record = (await mine.record())!;
    for (const user of [USER, OTHER_USER]) {
      expect(record.lists![user]).toEqual([
        { generation: server.newest(user)!.generation, entries: e2ee.bytesToBase64Url(server.newest(user)!.bytes) },
      ]);
    }
    expect(a.getSnapshot().saves).toBe(record.saves);

    expect(await a.setEncryption(CHAT, OTHER_USER, false)).toEqual({ type: 'none' });
    await viewIs(a, (c) => c.mode === 'readable' && c.turning === null);
    expect(serverRecords()).toBe(2);
    expect(view(a)!.lines.map((line) => line.kind)).toEqual(['on', 'off']);
  });

  it('asks the other side when encryption is turned off, and only for the record on screen', async () => {
    const { a, engine: b } = await both();
    await turnedOn(a);
    b.openChat(CHAT, USER);
    await viewIs(b, (c) => c.mode === 'encrypted');
    await a.setEncryption(CHAT, OTHER_USER, false);
    await viewIs(a, (c) => c.mode === 'readable' && c.turning === null);
    b.recordsChanged(CHAT);
    await viewIs(b, (c) => c.mode === 'asked');
    const { record, user } = view(b)!.asked!;
    expect(user).toBe(USER);
    expect(record.number).toBe(2);
    expect(await b.writeReadable(CHAT, USER, { ...record, number: 1 })).toEqual({ type: 'stale' });
    expect(view(b)!.mode).toBe('asked');
    expect(await b.writeReadable(CHAT, USER, record)).toEqual({ type: 'none' });
    await viewIs(b, (c) => c.mode === 'readable');
  });

  it('can be cancelled while the server does not answer', async () => {
    const { a } = await both();
    server.faults.set('postRecords', Array.from({ length: 50 }, () => ({ ok: false, status: 503, code: null }) as const));
    await a.setEncryption(CHAT, OTHER_USER, true);
    await viewIs(a, (c) => c.turning === 'on' && c.mode === 'readable');
    expect(view(a)!.seen.encrypted).toBe(true);
    expect(await a.cancelTurn(CHAT, OTHER_USER)).toEqual({ type: 'none' });
    await viewIs(a, (c) => c.turning === null);
    server.faults.clear();
    a.nudge();
    await a.setEncryption(CHAT_2, OTHER_USER, true);
    await viewIs(a, (c) => c.mode === 'encrypted', CHAT_2);
    expect([serverRecords(), serverRecords(CHAT_2)]).toEqual([0, 1]);
  });

  it('takes the other person’s on when theirs came first', async () => {
    const { a, engine: b } = await both();
    await b.setEncryption(CHAT, USER, true);
    await encrypted(b);
    await a.setEncryption(CHAT, OTHER_USER, true);
    await encrypted(a);
    expect(serverRecords()).toBe(1);
    expect(view(a)!.lines).toMatchObject([{ kind: 'on', user: OTHER_USER }]);
  });

  it('says it could not when the other person has no device', async () => {
    const one = browser();
    const a = one.tab(server.signIn());
    await until(a, listed);
    await a.setEncryption(CHAT, OTHER_USER, true);
    await until(a, (s) => s.tells.some((tell) => tell.what.type === 'could_not_turn_on'));
    expect(a.getSnapshot().tells.map((tell) => tell.what)).toEqual([
      { type: 'could_not_turn_on', chat: CHAT, why: 'E2EE_PEOPLE_NOT_READY' },
    ]);
    expect(view(a)).toMatchObject({ mode: 'readable', turning: null });
  });

  const limit = (message: string) =>
    ({ ok: false, status: 429, code: null, body: { message } }) as const;

  it('gives up at the limit of a day, and waits out the limit of a second', async () => {
    const { a } = await both();
    server.faults.set('postRecords', [limit('ThrottlerException: Too Many Requests')]);
    await turnedOn(a);
    server.faults.set('postRecords', [{ ...limit('Too many encryption changes in this chat today'), code: 'E2EE_CHANGE_LIMIT' }]);
    await a.setEncryption(CHAT, OTHER_USER, false);
    await until(a, (s) => s.tells.some((tell) => tell.what.type === 'could_not_turn_off'));
    expect(serverRecords()).toBe(1);
    expect(view(a)).toMatchObject({ mode: 'encrypted', turning: null });
  });

  it('registers again when the server says the session is not this device', async () => {
    const { a } = await both();
    server.faults.set('postRecords', [
      { ok: false, status: 400, code: 'E2EE_SESSION_NOT_ON_DEVICE' },
    ]);
    const before = server.count('register');
    await turnedOn(a);
    expect(server.count('register')).toBe(before + 1);
  });
});

describe('a server that lost something', () => {
  it('gets the records back', async () => {
    const { a } = await both();
    await turnedOn(a);
    const held = server.records.get(CHAT)!.map((one) => one.bytes);
    server.records.delete(CHAT);
    a.recordsChanged(CHAT);
    await eventually(() => server.records.get(CHAT)?.length === 1);
    expect(server.records.get(CHAT)!.map((one) => one.bytes)).toEqual(held);
    expect(view(a)!.mode).toBe('encrypted');
  });

  it('gets a new on instead, when it does not know the signer of the old one', async () => {
    const { a } = await both();
    await turnedOn(a);
    server.records.delete(CHAT);
    server.faults.set('postRecords', [{ ok: false, status: 409, code: 'E2EE_SIGNER_UNKNOWN' }]);
    a.recordsChanged(CHAT);
    await eventually(() => serverRecords() === 1 && server.count('postRecords') === 3);
    await encrypted(a);
  });

  it('gets my list back, and its last entries', async () => {
    const all = await pairOf(browser, server);
    const { a, b, device } = all;
    await a.yes(device, a.getSnapshot().waiting[0].consent, false);
    await eventually(() => server.notes.has(device));
    b.nudge();
    await until(b, (s) => listed(s) && s.devices.length === 2);
    await until(a, (s) => s.devices.length === 2);
    const full = server.newest()!;
    const short = await e2ee.readList(full.user, full.entries[0].bytes);
    if ('outcome' in short) throw new Error(short.reason);

    server.lists.set(USER, [short]);
    a.nudge();
    await eventually(() => server.newest()?.entries.length === 2);
    expect(e2ee.equal(server.newest()!.bytes, full.bytes)).toBe(true);

    server.lists.delete(USER);
    a.nudge();
    await eventually(() => server.newest() !== undefined);
    expect(e2ee.equal(server.newest()!.bytes, full.bytes)).toBe(true);
  });
});

describe('a server that sends the records out of order', () => {
  it('leaves the chat encrypted, and sends nothing back', async () => {
    const { a, engine: b } = await both();
    await turnedOn(a);
    await a.setEncryption(CHAT, OTHER_USER, false);
    await viewIs(a, (c) => c.mode === 'readable' && c.turning === null);
    server.reorder = (records) => [...records].reverse();
    b.openChat(CHAT, USER);
    await viewIs(b, (c) => c.mode === 'encrypted' && c.checked);
    expect(view(b)!.lines).toEqual([]);
    expect(serverRecords()).toBe(2);
  });
});

describe('a slow or hung server', () => {
  it('holds up neither taps nor other chats, and the chat is read later', async () => {
    const { a } = await both({ callTimeout: 30 });
    await turnedOn(a);
    server.after.set('records', () => new Promise(() => {}));
    a.recordsChanged(CHAT);
    a.recordsChanged(CHAT_2);
    await eventually(() => server.count('records') >= 2);
    expect(await a.cancelTurn(CHAT_2, OTHER_USER)).toEqual({ type: 'none' });
    expect(view(a)!.checked).toBe(false);
    server.after.clear();
    a.reconnected();
    a.openChat(CHAT, OTHER_USER);
    await viewIs(a, (c) => c.checked);
  });

  it('reads again what changed while it was being read', async () => {
    const { a, engine: b } = await both();
    await turnedOn(a);
    let release!: () => void;
    const held = new Promise<void>((resolve) => (release = resolve));
    server.after.set('records', () => held);
    b.openChat(CHAT, USER);
    await eventually(() => server.count('records') === 1);
    b.recordsChanged(CHAT);
    server.after.clear();
    release();
    await eventually(() => server.count('records') === 2);
  });

  it('forgets what was checked on a new connection', async () => {
    const { a } = await both();
    await turnedOn(a);
    const before = server.count('records');
    a.openChat(CHAT, OTHER_USER);
    a.reconnected();
    // The open chat is read again by itself
    await eventually(() => server.count('records') === before + 1);
    await viewIs(a, (c) => c.checked);
  });
});

describe('a stop between saving and posting', () => {
  /** A tab that turns on and is closed at `where`; the next tab has to finish it. */
  async function stoppedAt(where: 'before' | 'after') {
    const all = await both();
    const { mine, a, session } = all;
    let stopping: Promise<void> | undefined;
    if (where === 'before') {
      server.faults.set('postRecords', Array.from({ length: 50 }, () => ({ ok: false, status: null, code: null }) as const));
      await a.setEncryption(CHAT, OTHER_USER, true);
      await eventually(() => server.count('postRecords') >= 1);
      await a.stop();
      expect(serverRecords()).toBe(0);
      server.faults.clear();
    } else {
      server.after.set('postRecords', async () => {
        stopping = a.stop();
      });
      await a.setEncryption(CHAT, OTHER_USER, true);
      await eventually(() => stopping !== undefined);
      await stopping;
      server.after.clear();
    }
    const again = mine.tab(session);
    await encrypted(again);
    expect(serverRecords()).toBe(1);
    expect(todo((await stored(mine)).state).filter((task) => task.do.type === 'sign_record')).toEqual([]);
  }

  it('before the server has the record', () => stoppedAt('before'));
  it('after it has, before this device knows', () => stoppedAt('after'));
});

describe('a store that can’t be written', () => {
  it('posts nothing, and the engine reads the store again before the next tap', async () => {
    const { mine, a } = await both({ pauses: [20, 20, 20] });
    const put = vi.spyOn(mine.store, 'put').mockRejectedValue(new Error('quota'));
    expect(await a.setEncryption(CHAT, OTHER_USER, true)).toBeNull();
    expect(serverRecords()).toBe(0);
    put.mockRestore();
    // Asked at once, while the engine has nothing loaded
    expect(await a.setEncryption(CHAT, OTHER_USER, true)).toEqual({ type: 'none' });
    await encrypted(a);
    expect(serverRecords()).toBe(1);
  });

  it('after the post, keeps the task until it can be written', async () => {
    const { mine, a } = await both();
    const real = mine.store.put.bind(mine.store);
    let broken = false;
    vi.spyOn(mine.store, 'put').mockImplementation((...args) =>
      broken ? Promise.reject(new Error('quota')) : real(...args),
    );
    server.after.set('postRecords', async () => {
      broken = true;
    });
    await a.setEncryption(CHAT, OTHER_USER, true);
    await eventually(() => serverRecords() === 1 && broken);
    server.after.clear();
    broken = false;
    a.nudge();
    await encrypted(a);
    expect(serverRecords()).toBe(1);
  });
});

describe('a device that waits for a yes', () => {
  it('can’t tell about an unknown chat until the person says to write without encryption', async () => {
    await friend();
    const { b } = await pairOf(browser, server);
    b.openChat(CHAT, OTHER_USER);
    await viewIs(b, (c) => c.checked);
    expect(view(b)).toMatchObject({ mode: 'readable', finishing: true });
    expect(await b.writeReadable(CHAT, OTHER_USER, null)).toEqual({ type: 'none' });
    await viewIs(b, (c) => !c.finishing);
  });

  it('can tell once it is the person’s first device', async () => {
    const { a } = await both();
    a.openChat(CHAT, OTHER_USER);
    await viewIs(a, (c) => c.checked);
    expect(view(a)!.finishing).toBe(false);
    expect(await a.writeReadable(CHAT, OTHER_USER, null)).toEqual({ type: 'stale' });
  });
});

describe('a bad seal', () => {
  it('is deleted on the server, for this device', async () => {
    const { mine, a, session } = await both();
    await a.stop();
    const ref = e2ee.bytesToBase64Url(new Uint8Array(32).fill(7));
    const device = (await stored(mine)).keys!.sign.deviceId;
    const id = e2ee.bytesToUuid(device)!;
    server.keys.push({ ref, header: '', seals: new Map([[id, 'x']]) });
    const loaded = await stored(mine);
    const saved = await apply(loaded.state, { type: 'bad_seal', key: ref }).save((text, number, was) =>
      mine.store.put(USER, text, number, was),
    );
    expect(saved.ok).toBe(true);
    mine.tab(session);
    await eventually(() => server.keys[0].seals.size === 0);
    await eventually(async () =>
      todo((await stored(mine)).state).every((task) => task.do.type !== 'delete_own_seal'),
    );
  });
});

describe('headers from a tab', () => {
  const headerOf = (theirs: Browser, chat: string, { unknownHead = false, forged = false } = {}) => {
    const head = server.newest(OTHER_USER)!.head;
    const unknown = { number: head.number + 1, hash: new Uint8Array(32).fill(9) as e2ee.Hash };
    return headerFrom(theirs, chat, { forged, ...(unknownHead ? { theirs: unknown } : {}) });
  };

  it.each([
    ['whose writer’s head it has', false],
    ['whose writer’s head is on no list yet', true],
  ])('takes one %s as showing the chat is encrypted', async (_name, unknownHead) => {
    const { a, theirs, mine } = await both();
    a.headers(CHAT, OTHER_USER, [await headerOf(theirs, CHAT, { unknownHead })]);
    await viewIs(a, (c) => c.mode === 'encrypted');
    // It asks for the records the header names
    await eventually(() => server.count('records') >= 1);
    expect(chatOf((await stored(mine)).state, CHAT)!.was_on).toBe(true);
  });

  it.each([
    ['', false],
    [' with an unknown head', true],
  ])('changes nothing for a forged one%s', async (_name, unknownHead) => {
    const { a, theirs, mine } = await both();
    a.headers(CHAT_2, OTHER_USER, [await headerOf(theirs, CHAT_2, { forged: true, unknownHead }), 'not a header']);
    a.headers(CHAT, OTHER_USER, [await headerOf(theirs, CHAT)]);
    await viewIs(a, (c) => c.mode === 'encrypted');
    const { state } = await stored(mine);
    expect(chatOf(state, CHAT_2)).toBeNull();
  });

  it('does not take one about a chat this device has with someone else', async () => {
    const { a, theirs, mine } = await both();
    await a.cancelTurn(CHAT_2, STRANGER);
    a.headers(CHAT_2, OTHER_USER, [await headerOf(theirs, CHAT_2)]);
    a.headers(CHAT, OTHER_USER, [await headerOf(theirs, CHAT)]);
    await viewIs(a, (c) => c.mode === 'encrypted');
    expect(chatOf((await stored(mine)).state, CHAT_2)!.was_on).toBe(false);
  });

  it('learns nothing of a person from a forged one', async () => {
    const { a, theirs, mine } = await both();
    const before = (await stored(mine)).record.state;
    a.headers(CHAT, OTHER_USER, [await headerOf(theirs, CHAT, { forged: true })]);
    await eventually(() => server.count('lists') >= 1);
    // A tap is taken after it
    await a.cancelTurn(CHAT_2, STRANGER);
    const { state } = await stored(mine);
    expect(person(state, OTHER_USER)).toBeNull();
    expect(chatOf(state, CHAT)).toBeNull();
    expect(before).not.toContain(OTHER_USER);
  });
});

describe('a header whose writer’s head is not known yet', () => {
  /** A head of mine that no list here has: it counts once the writer’s own head is known. */
  const AHEAD = (number: number) => ({ number: number + 1, hash: new Uint8Array(32).fill(9) as e2ee.Hash });

  /**
   * The other person added a device, and the server still serves the list from before it. `header` names
   * their newest head, and one of mine that is ahead of my list; `publish` gives the server the new list.
   */
  async function ahead(deps: Partial<EngineDeps> = {}) {
    const all = await both(deps);
    const { a, theirs, engine: b, mine } = all;
    a.headers(CHAT, OTHER_USER, [await headerFrom(theirs, CHAT)]);
    await viewIs(a, (c) => c.mode === 'encrypted');
    const old = server.newest(OTHER_USER)!;

    const second = browser();
    const added = second.tab(server.signIn(OTHER_USER), { userId: OTHER_USER });
    await until(added, (s) => s.phase === 'waiting');
    await eventually(() => [...server.devices.values()].some((row) => row.status === 'waiting'));
    b.nudge();
    const asked = await until(b, (s) => s.waiting.length === 1);
    await b.yes(asked.waiting[0].id, asked.waiting[0].consent, false);
    await eventually(() => server.newest(OTHER_USER)!.head.number === old.head.number + 1);
    const grown = server.newest(OTHER_USER)!;
    // Their running devices would hand the newer list back
    await b.stop();
    await added.stop();
    server.lists.set(OTHER_USER, [old]);

    const header = (more: Partial<HeaderOf> = {}) =>
      headerFrom(theirs, CHAT, { theirs: grown.head, mine: AHEAD(server.newest(USER)!.head.number), ...more });
    const publish = () => server.lists.set(OTHER_USER, [grown]);
    const claims = async () => person((await stored(mine)).state, USER)?.claims.length ?? 0;
    return { ...all, header, publish, claims };
  }

  /** Every read of lists and records that the header asked for is over. */
  async function settled(a: DeviceEngine, reads: number) {
    await eventually(() => server.count('lists') > reads);
    await a.cancelTurn(CHAT_2, STRANGER);
  }

  it('is given again once their lists were read, and what it names for me counts', async () => {
    const { a, header, publish, claims } = await ahead();
    const reads = server.count('lists');
    a.headers(CHAT, OTHER_USER, [await header()]);
    await settled(a, reads);
    expect(await claims()).toBe(0);
    publish();
    a.listChanged(OTHER_USER);
    await eventually(async () => (await claims()) === 1);
  });

  /** The headers the rules of `engine` are told of from now on. */
  function heard(engine: DeviceEngine) {
    const change = vi.spyOn(engine as unknown as { change(event: { type: string }): unknown }, 'change');
    return () => change.mock.calls.filter(([event]) => event.type === 'header').length;
  }
  const held = (engine: DeviceEngine) => [
    ...(engine as unknown as { heldHeaders: Map<string, unknown> }).heldHeaders.keys(),
  ];

  it('is done once their head is known', async () => {
    const { a, header, publish, claims } = await ahead();
    const told = heard(a);
    const reads = server.count('lists');
    a.headers(CHAT, OTHER_USER, [await header()]);
    await settled(a, reads);
    // Lists that still lack the head
    a.listChanged(OTHER_USER);
    await settled(a, reads + 1);
    expect([told(), held(a).length]).toEqual([1, 1]);

    publish();
    a.listChanged(OTHER_USER);
    await eventually(async () => (await claims()) === 1);
    expect([told(), held(a).length]).toEqual([2, 0]);
    const again = server.count('lists');
    a.listChanged(OTHER_USER);
    await settled(a, again);
    expect(told()).toBe(2);
  });

  it.each([
    ['its own chat', CHAT, OTHER_USER],
    ['a chat with someone else', CHAT_2, STRANGER],
  ])('is given again before a send in %s, when it could not be stored after the lists', async (_name, into, to) => {
    server.dm(CHAT_2, USER, to === STRANGER ? STRANGER : OTHER_USER);
    const { a, header, publish, claims, mine } = await ahead();
    const reads = server.count('lists');
    a.headers(CHAT, OTHER_USER, [await header()]);
    await settled(a, reads);

    const mark = e2ee.bytesToBase64Url(new Uint8Array(32).fill(9));
    const real = mine.store.put.bind(mine.store);
    let refused = 0;
    const put = vi.spyOn(mine.store, 'put').mockImplementation((...args) => {
      if (!args[1].includes(mark)) return real(...args);
      refused += 1;
      return Promise.reject(new Error('quota'));
    });
    publish();
    a.listChanged(OTHER_USER);
    await eventually(() => refused >= 3);
    // A tap is taken once the store was read again
    await a.cancelTurn(CHAT_2, STRANGER);
    put.mockRestore();
    expect([await claims(), held(a).length]).toEqual([0, 1]);

    await a.send({
      chat: into,
      with: to,
      id: '66666666-6666-4666-8666-666666666666',
      spans: [{ type: 'PLAINTEXT' as never, text: 'hello' }],
      replyToId: null,
      pendingAttachments: 0,
      seen: { encrypted: true, restarts: {} },
      retry: false,
      edit: null,
    });
    expect([await claims(), held(a).length]).toEqual([1, 0]);
  });

  const queued = (engine: DeviceEngine) => (engine as unknown as { headerQueue: unknown[] }).headerQueue;
  /** Every header told to `engine` was taken off its queue. */
  async function taken(engine: DeviceEngine) {
    await eventually(() => queued(engine).length === 0);
    await engine.cancelTurn(CHAT_2, STRANGER);
  }

  it('is not checked in full, told to the rules or stored while their head is unknown', async () => {
    const { a, header } = await ahead();
    const one = await header();
    const reads = server.count('lists');
    a.headers(CHAT, OTHER_USER, [one], true);
    await settled(a, reads);
    const full = vi.spyOn(chatTasks, 'takeHeader');
    const told = heard(a);
    const again = server.count('lists');
    a.listChanged(OTHER_USER);
    await settled(a, again);
    // Its key asked for once more
    a.headers(CHAT, OTHER_USER, [one], true);
    await taken(a);
    expect([full.mock.calls.length, told(), held(a).length]).toEqual([0, 0, 1]);
  });

  it('that was refused is not asked about again when it is told again', async () => {
    const { a, header } = await ahead();
    const forged = await header({ forged: true });
    const reads = server.count('lists');
    a.headers(CHAT, OTHER_USER, [forged], true);
    await settled(a, reads);
    await taken(a);
    const after = server.count('lists');
    a.headers(CHAT, OTHER_USER, [forged], true);
    await taken(a);
    expect(server.count('lists')).toBe(after);
  });

  it('is dropped when the second look refuses it', async () => {
    const { a, header, publish, claims } = await ahead();
    const one = await header();
    const reads = server.count('lists');
    a.headers(CHAT, OTHER_USER, [one]);
    await settled(a, reads);
    const entry = (a as unknown as { heldHeaders: Map<string, { told: { header: string } }> }).heldHeaders.get(one)!;
    entry.told = { ...entry.told, header: await header({ forged: true }) };
    publish();
    a.listChanged(OTHER_USER);
    await eventually(() => held(a).length === 0);
    expect(await claims()).toBe(0);
  });

  it('is told to a new leading tab by the tab that read it', async () => {
    const channel = channelFor('semaphore-e2ee:test-held-leader');
    const { a, mine, session, header, publish, claims } = await ahead({ channel });
    const follower = mine.tab(session, { channel });
    await until(follower, (s) => s.phase === 'follower' && s.leader?.phase === 'listed');
    follower.headers(CHAT, OTHER_USER, [await header()], true);
    await eventually(() => held(a).length === 1);
    await a.stop();
    await eventually(() => held(follower).length === 1);
    publish();
    follower.listChanged(OTHER_USER);
    await eventually(async () => (await claims()) === 1);
  });

  it('of my own other device is given again once my list was read', async () => {
    await friend();
    const { first, a, b, second, sessionB, device } = await pairOf(browser, server);
    await a.yes(device, a.getSnapshot().waiting[0].consent, false);
    b.nudge();
    await until(b, listed);
    await b.stop();

    const old = server.newest()!;
    const added = browser().tab(server.signIn());
    const { deviceId } = await until(added, (s) => s.phase === 'waiting' && s.deviceId !== null);
    await eventually(() => server.devices.get(deviceId!)?.status === 'waiting');
    a.nudge();
    const asked = await until(a, (s) => s.waiting.length === 1);
    await a.yes(asked.waiting[0].id, asked.waiting[0].consent, false);
    await eventually(() => server.newest()!.head.number === old.head.number + 1);
    const grown = server.newest()!;
    await a.stop();
    await added.stop();
    server.lists.set(USER, [old]);

    const again = second.tab(sessionB);
    await until(again, listed);
    const told = heard(again);
    const header = await headerFrom(first, CHAT, {
      writer: USER,
      mine: grown.head,
      theirs: AHEAD(server.newest(OTHER_USER)!.head.number),
    });
    again.headers(CHAT, OTHER_USER, [header]);
    await eventually(() => held(again).length === 1);
    server.lists.set(USER, [grown]);
    again.listChanged(USER);
    await eventually(() => held(again).length === 0);
    expect(told()).toBe(2);
    expect(person((await stored(second)).state, OTHER_USER)!.claims).toHaveLength(1);
  });

  it('is forgotten at sign-out', async () => {
    const { a, header } = await ahead();
    a.headers(CHAT, OTHER_USER, [await header()]);
    await eventually(() => held(a).length === 1);
    expect(await a.signOut('delete')).toEqual({ type: 'done' });
    await eventually(() => held(a).length === 0);
  });

  it(`is kept with at most ${MAX_HELD_HEADERS - 1} others, the oldest dropped`, async () => {
    const { a, header } = await ahead();
    const headers: string[] = [];
    for (let at = 0; at <= MAX_HELD_HEADERS; at++) {
      headers.push(await header());
    }
    a.headers(CHAT, OTHER_USER, headers);
    await vi.waitFor(() => expect(held(a)).toContain(headers[MAX_HELD_HEADERS]), { timeout: 20_000 });
    expect(held(a)).toEqual(headers.slice(1));
  }, 30_000);
});

describe('other tabs', () => {
  const tabs = async (deps: Partial<EngineDeps> = {}) => {
    const channel = channelFor(`semaphore-e2ee:test-${server.signIn()}`);
    const all = await both({ channel });
    const b = all.mine.tab(all.session, { channel, ...deps });
    await until(b, (s) => s.phase === 'follower' && s.leader?.phase === 'listed');
    return { ...all, b };
  };
  const followed = (engine: DeviceEngine) => engine.getSnapshot().leader?.chats[CHAT];

  it('hand a turn to the one that does the work, and see the chat', async () => {
    const { b, a } = await tabs();
    expect(await b.setEncryption(CHAT, OTHER_USER, true)).toEqual({ type: 'none' });
    await until(b, () => followed(b)?.mode === 'encrypted');
    expect(serverRecords()).toBe(1);
    expect(b.getSnapshot().saves).toBe(0);
    expect(b.getSnapshot().leader!.saves).toBe(a.getSnapshot().saves);
  });

  it('finish a turn the leader was closed over', async () => {
    const { b, a } = await tabs();
    server.faults.set('postRecords', Array.from({ length: 50 }, () => ({ ok: false, status: null, code: null }) as const));
    await b.setEncryption(CHAT, OTHER_USER, true);
    await eventually(() => server.count('postRecords') >= 1);
    await a.stop();
    server.faults.clear();
    await encrypted(b);
    expect(serverRecords()).toBe(1);
  });

  it('keep what a silent leader did not hear, and do it once they lead', async () => {
    const { mine, session, a } = await both();
    await turnedOn(a);
    await a.stop();
    let release!: () => void;
    const held = new Promise<void>((resolve) => (release = resolve));
    void mine.locks.request(`semaphore-e2ee:${USER}`, {}, () => held);
    const b = mine.tab(session, { tapTimeout: 40 });
    await until(b, (s) => s.phase === 'follower');
    const before = server.count('records');
    b.openChat(CHAT, OTHER_USER);
    await until(b, (s) => s.unanswered);
    release();
    await viewIs(b, (c) => c.checked);
    expect(server.count('records')).toBe(before + 1);
    expect(b.getSnapshot().unanswered).toBe(false);
  });

  it('tell a leader again when it speaks, or when they are looked at', async () => {
    const name = `semaphore-e2ee:test-silent`;
    const one = browser();
    void one.locks.request(`semaphore-e2ee:${USER}`, {}, () => new Promise<void>(() => {}));
    const b = one.tab(server.signIn(), { tapTimeout: 40, channel: channelFor(name) });
    await until(b, (s) => s.phase === 'follower');
    const leader = channelFor(name)();
    const heard: string[] = [];
    let answers = false;
    leader.onmessage = (event: MessageEvent) => {
      if (event.data.type !== 'tap') return;
      heard.push(event.data.tap.what);
      if (answers) leader.postMessage({ type: 'answer', request: event.data.request, answer: { type: 'none' } });
    };
    b.openChat(CHAT, OTHER_USER);
    await until(b, (s) => s.unanswered);
    b.resume();
    await eventually(() => heard.length === 2);
    await until(b, (s) => s.unanswered);
    answers = true;
    // A leader says something whenever its state moves
    await eventually(() => {
      leader.postMessage({ type: 'snapshot', snapshot: b.getSnapshot() });
      return !b.getSnapshot().unanswered;
    });
    const told = heard.length;
    expect(new Set(heard)).toEqual(new Set(['open_chat']));
    // What was heard is not said again
    b.resume();
    b.headers(CHAT, OTHER_USER, ['x']);
    await eventually(() => heard.length > told);
    expect(heard.slice(told)).toEqual(['headers']);
  });
});

describe('what a browser keeps', () => {
  it('is nothing without a database, and none is made by asking', async () => {
    const one = browser();
    const opened = vi.spyOn(one.factory, 'open');
    expect(await one.store.keepsChats(USER)).toBe(false);
    expect(opened).not.toHaveBeenCalled();
  });

  it('is nothing for a device that has no list and no chat', async () => {
    const one = browser();
    server.faults.set('me', Array.from({ length: 50 }, () => ({ ok: false, status: 503, code: null }) as const));
    const engine = one.tab(server.signIn());
    await eventually(async () => (await one.record()) !== null);
    await engine.stop();
    expect(await one.store.keepsChats(USER)).toBe(false);
  });

  it('is something for a listed device, a waiting one and a record it can’t read', async () => {
    const { first, second } = await pairOf(browser, server);
    expect(await first.store.keepsChats(USER)).toBe(true);
    expect(await second.store.keepsChats(USER)).toBe(true);
    const bad = browser();
    await bad.store.put(USER, 'not json', 1, 0);
    expect(await new DeviceStore(() => bad.factory).keepsChats(USER)).toBe(true);
  });
});
