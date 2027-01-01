// @vitest-environment node
/** My reactions in an encrypted chat, from the press to what the server holds: the real engine, rules and opener. */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { e2ee } from '@semaphore-chat/shared';
import type { DeviceEngine } from '../../../e2ee/device/engine';
import type { E2eeSnapshot } from '../../../e2ee/device/snapshot';
import { setE2eeNeed } from '../../../e2ee/device/need';
import { clearOpened, configureOpener, openMessages } from '../../../e2ee/chat/opener';
import { mergeSets, shownReactions } from '../../../e2ee/chat/reactions';
import { clearDmSends, configureDmSend, reactDm, reactsSealed } from '../../../data/chat/dmSend';
import { ChatEncryptedError } from '../../../e2ee/chat/post';
import * as words from '../../../data/chat/encryptionWords';
import { drafts } from '../../../e2ee/rules';
import type { Message, Reaction } from '../../../types/message.type';
import { logger } from '../../../utils/logger';
import { createMessage } from '../../test-utils';
import { Browser, FakeServer, listed, OTHER_USER, until, USER } from '../device/fakes';

const CHAT = '33333333-3333-4333-8333-333333333333';
const MESSAGE = '99999999-9999-4999-8999-999999999999';
const [THUMB, PARTY, HEART] = ['👍', '🎉', '❤️'];

const h = vi.hoisted(() => ({
  engine: null as unknown,
  /** Laid over what the engine says, to stand in a state that is hard to reach. */
  over: null as null | ((snapshot: unknown) => unknown),
  put: vi.fn(),
  reacted: vi.fn(),
  /** Run while a new sending key is being posted. */
  onKey: null as null | (() => Promise<void>),
}));
const engine = () => h.engine as DeviceEngine;
vi.mock('../../../e2ee/device', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  getE2eeSnapshot: () => (h.over ? h.over(engine().getSnapshot()) : engine().getSnapshot()),
  subscribeE2ee: (listener: () => void) => engine().subscribe(listener),
  e2eeReact: (request: Parameters<DeviceEngine['react']>[0]) => {
    h.reacted(request);
    return engine().react(request);
  },
  e2eeOpenChat: vi.fn(),
  e2eeHeaders: vi.fn(),
  e2eeBadSeal: vi.fn(),
}));
vi.mock('../../../api-client/sdk.gen', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  messagesControllerSetSealedReaction: h.put,
}));
vi.mock('../../../utils/tokenService', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  getAccessTokenUserId: () => '11111111-1111-4111-8111-111111111111',
}));

let server: FakeServer;
let browsers: Browser[];
/** The sealed sets the server holds, by person. */
let stored: Map<string, { sealed: string; revision: number }>;
/** The body of each PUT. */
let bodies: string[];
let logged: string;

const reply = (status: number, body: object) => ({
  ...(status < 300 ? { data: body } : { error: body }),
  response: new Response(null, { status }),
});

/** The server's part of `PUT /messages/:id/sealed-reaction`: the next revision, or what is stored. */
async function putRoute({ body }: { body: { sealed: string } }) {
  bodies.push(JSON.stringify(body));
  const bytes = e2ee.base64UrlToBytes(body.sealed)!;
  const user = e2ee.bytesToUuid(bytes.slice(19, 35))!;
  const held = stored.get(user);
  if (held?.sealed === body.sealed) return reply(200, { userId: user, ...held });
  if (e2ee.readU32BE(bytes, 67) !== (held ? held.revision + 1 : 0)) {
    return reply(409, { errorCode: 'E2EE_REVISION_STALE', sealed: held?.sealed ?? null, revision: held?.revision ?? 0 });
  }
  const next = { sealed: body.sealed, revision: e2ee.readU32BE(bytes, 67) };
  stored.set(user, next);
  return reply(200, { userId: user, ...next });
}

beforeEach(() => {
  server = new FakeServer();
  server.dm(CHAT);
  browsers = [];
  stored = new Map();
  bodies = [];
  logged = '';
  for (const level of ['warn', 'error', 'debug', 'dev'] as const) {
    if (level in logger) vi.spyOn(logger, level as 'warn').mockImplementation((...args) => void (logged += JSON.stringify(args)));
  }
  h.over = null;
  h.onKey = null;
  h.put.mockReset().mockImplementation(putRoute);
  h.reacted.mockReset();
  clearOpened();
  clearDmSends();
  setE2eeNeed('engine');
  configureDmSend(async () => ({ isGroup: false, other: OTHER_USER }));
});
afterEach(async () => {
  server.after.clear();
  await Promise.all(browsers.map((one) => one.close()));
  // No request body and no log holds a reaction
  for (const emoji of [THUMB, PARTY, HEART]) {
    expect(bodies.join('')).not.toContain(emoji);
    expect(logged).not.toContain(emoji);
  }
  vi.restoreAllMocks();
});

function tab(browser: Browser, session: string, user = USER): DeviceEngine {
  const api = browser.server.api(() => session);
  return browser.tab(session, {
    userId: user,
    channel: () => new BroadcastChannel(`react-${user}-${browsers.indexOf(browser)}`),
    api: {
      ...api,
      postKey: async ({ header, seals }) => {
        const outer = await e2ee.readHeaderOuter(e2ee.base64UrlToBytes(header)!);
        if ('outcome' in outer) throw new Error(outer.reason);
        server.keys.unshift({
          ref: e2ee.bytesToBase64Url(outer.keyRef),
          header,
          seals: new Map(seals.map((seal) => [seal.device, seal.sealed])),
        });
        await h.onKey?.();
        return { ok: true, value: {} as never };
      },
    },
  });
}

const encrypted = (s: E2eeSnapshot) => s.chats[CHAT]?.mode === 'encrypted' && s.chats[CHAT].turning === null;

/** An encrypted chat, this tab's opener reading as my first device. */
async function chat() {
  const theirs = new Browser(server);
  const mine = new Browser(server);
  browsers.push(theirs, mine);
  const b = tab(theirs, server.signIn(OTHER_USER), OTHER_USER);
  await until(b, listed);
  const session = server.signIn();
  const a = tab(mine, session);
  await until(a, listed);
  await a.setEncryption(CHAT, OTHER_USER, true);
  await until(a, encrypted);
  h.engine = a;
  configureOpener({
    me: () => USER,
    saves: () => 0,
    load: (user) => mine.store.load(user),
    keys: async (refs) =>
      server.keys
        .filter((key) => refs.includes(key.ref))
        .map((key) => ({ ref: key.ref, header: key.header, seals: [...key.seals].map(([device, sealed]) => ({ device, sealed })) })),
    member: async () => OTHER_USER,
    headers: () => {},
    badSeal: () => {},
  });
  return { a, b, mine, theirs, session };
}

/** A second device of mine, listed and holding the chat. */
async function secondDevice(a: DeviceEngine): Promise<DeviceEngine> {
  const browser = new Browser(server);
  browsers.push(browser);
  const second = tab(browser, server.signIn());
  await until(second, (s) => s.phase === 'waiting');
  await vi.waitFor(() => expect([...server.devices.values()].some((row) => row.status === 'waiting')).toBe(true));
  a.nudge();
  await until(a, (s) => s.waiting.length > 0);
  await a.yes(a.getSnapshot().waiting[0].id, a.getSnapshot().waiting[0].consent, false);
  await until(second, listed);
  second.openChat(CHAT, OTHER_USER);
  await until(second, encrypted);
  return second;
}

/** A row as the screen holds it, and the readable routes. */
function screen(over: Partial<Message> = {}) {
  let row: Message = createMessage({
    id: MESSAGE,
    channelId: null,
    directMessageGroupId: CHAT,
    authorId: OTHER_USER,
    reactions: [],
    ...over,
  });
  const seen: string[] = [];
  const shown = () => shownReactions(row).map((one) => `${one.emoji}:${one.userIds.length}`).join(' ');
  const mineOf = (reactions: Reaction[]) => {
    row = { ...row, reactions };
    return reactions;
  };
  const readable = {
    add: vi.fn(async (emoji: string) => mineOf([...row.reactions, { emoji, userIds: [USER] }])),
    remove: vi.fn(async (emoji: string) => mineOf(row.reactions.filter((one) => one.emoji !== emoji))),
  };
  const press = (emoji: string, add = true) =>
    reactDm({
      message: row,
      emoji,
      add,
      apply: (change) => {
        row = change(row);
        seen.push(shown());
      },
      readable: { add: () => readable.add(emoji), remove: () => readable.remove(emoji) },
    });
  const apply = (change: (row: Message) => Message) => {
    row = change(row);
    seen.push(shown());
  };
  return { press, shown, seen, readable, apply, row: () => row };
}

/** What the server's set of mine says, read as another tab would. */
async function storedSet() {
  const held = stored.get(USER)!;
  clearOpened();
  const row = createMessage({
    id: MESSAGE,
    channelId: null,
    directMessageGroupId: CHAT,
    sealedReactions: [{ userId: USER, ...held }],
  });
  const [opened] = await openMessages(CHAT, [row]);
  return { revision: held.revision, emoji: opened.openedReactions![0].emoji };
}

const react = (device: DeviceEngine, emoji: string[], revision = 0) =>
  device.react({
    chat: CHAT,
    with: OTHER_USER,
    id: crypto.randomUUID(),
    spans: [],
    replyToId: null,
    pendingAttachments: 0,
    seen: device.getSnapshot().chats[CHAT].seen,
    retry: false,
    edit: null,
    reaction: { message: MESSAGE, emoji, revision },
  });

describe('adding and taking back', () => {
  it('stores my whole set sealed, shown at once, the next one a revision higher', async () => {
    await chat();
    const s = screen();
    const first = s.press(THUMB);
    // Before anything was sealed
    expect(s.shown()).toBe(`${THUMB}:1`);
    expect(await first).toBeNull();
    expect(s.shown()).toBe(`${THUMB}:1`);
    expect(s.row().pendingReactions).toBeUndefined();
    expect(s.readable.add).not.toHaveBeenCalled();

    expect(await s.press(PARTY)).toBeNull();
    expect(await s.press(THUMB, false)).toBeNull();
    expect(s.shown()).toBe(`${PARTY}:1`);
    expect(await storedSet()).toEqual({ revision: 2, emoji: [PARTY] });
  });

  it('carries out quick presses in the order pressed, none lost', async () => {
    await chat();
    const s = screen();
    const all = [s.press(THUMB), s.press(PARTY), s.press(THUMB, false), s.press(HEART)];
    expect(await Promise.all(all)).toEqual([null, null, null, null]);
    expect(s.shown()).toBe(`${PARTY}:1 ${HEART}:1`);
    expect(await storedSet()).toEqual({ revision: 3, emoji: [PARTY, HEART] });
    expect(h.put).toHaveBeenCalledTimes(4);
  });

  it('keeps both where another device of mine stored meanwhile', async () => {
    const { a } = await chat();
    const second = await secondDevice(a);
    const s = screen();
    expect(await react(second, [PARTY])).toMatchObject({ type: 'reacted', revision: 0 });
    expect(await s.press(THUMB)).toBeNull();
    expect(s.shown()).toBe(`${PARTY}:1 ${THUMB}:1`);
    expect(await storedSet()).toEqual({ revision: 1, emoji: [PARTY, THUMB] });
  });

  it('applies a removal to what another device of mine added meanwhile', async () => {
    const { a } = await chat();
    const second = await secondDevice(a);
    const s = screen();
    await s.press(THUMB);
    await react(second, [THUMB, PARTY], 1);
    expect(await s.press(THUMB, false)).toBeNull();
    expect(await storedSet()).toEqual({ revision: 2, emoji: [PARTY] });
  });

  it('is done where the answer was lost and the change is stored already', async () => {
    const { a } = await chat();
    const s = screen();
    h.put.mockImplementationOnce(async (input) => {
      await putRoute(input);
      setTimeout(() => a.reconnected(), 0);
      return reply(500, {});
    });
    expect(await s.press(THUMB)).toBeNull();
    expect(h.put).toHaveBeenCalledTimes(2);
    expect(s.shown()).toBe(`${THUMB}:1`);
    expect(await storedSet()).toEqual({ revision: 0, emoji: [THUMB] });
  });

  it('counts me once where the event arrives before the answer', async () => {
    await chat();
    const s = screen();
    h.put.mockImplementationOnce(async (input) => {
      const answer = await putRoute(input);
      const [opened] = await openMessages(CHAT, [{ ...s.row(), sealedReactions: [{ userId: USER, ...stored.get(USER)! }] }]);
      s.apply((row) => mergeSets(row, opened));
      return answer;
    });
    expect(await s.press(THUMB)).toBeNull();
    expect(new Set(s.seen)).toEqual(new Set([`${THUMB}:1`]));
    expect(s.row().openedReactions).toHaveLength(1);
  });

  it('goes back where the post got no answer', async () => {
    await chat();
    const s = screen();
    h.put.mockResolvedValue(reply(500, {}));
    expect(await s.press(THUMB)).toBeNull();
    expect(s.shown()).toBe('');
    expect(s.seen[0]).toBe(`${THUMB}:1`);
  });

  it('goes back and says so where the server refuses, and leaves no draft', async () => {
    const { mine } = await chat();
    const s = screen();
    h.put.mockResolvedValue(reply(403, { errorCode: 'DM_BLOCKED' }));
    expect(await s.press(THUMB)).toBe(words.CANT_REACT);
    expect(s.shown()).toBe('');
    const loaded = await mine.store.load(USER);
    expect(loaded.kind === 'ok' && drafts(loaded.state)).toEqual([]);
  });

  it('says there is no room for a twenty-first', async () => {
    const { a } = await chat();
    await react(a, Array.from({ length: 20 }, (_, i) => `e${i}`));
    const s = screen({ sealedReactions: [{ userId: USER, ...stored.get(USER)! }] });
    h.put.mockClear();
    expect(await s.press(THUMB)).toBe(words.TOO_MANY_REACTIONS);
    expect(h.put).not.toHaveBeenCalled();
  });
});

describe('a stored set of mine that does not open', () => {
  /** A set of mine that the server holds, whose key this device can't get. */
  async function heldSet() {
    const context = await chat();
    await react(context.a, [PARTY]);
    const row = { userId: USER, ...stored.get(USER)! };
    h.put.mockClear();
    return { ...context, row };
  }

  it('refuses while the key is not here: sending would erase what is in it', async () => {
    const { row } = await heldSet();
    clearOpened();
    configureOpener({ keys: async () => null });
    const s = screen({ sealedReactions: [row] });
    expect(await s.press(THUMB)).toBe(words.CANT_REACT);
    expect(h.put).not.toHaveBeenCalled();
    expect(s.shown()).toBe('');
  });

  it('refuses one of a newer version', async () => {
    const { row } = await heldSet();
    const bytes = e2ee.base64UrlToBytes(row.sealed)!;
    bytes[0] = 9;
    const s = screen({ sealedReactions: [{ ...row, sealed: e2ee.bytesToBase64Url(bytes) }] });
    expect(await s.press(THUMB)).toBe(words.CANT_REACT);
    expect(h.put).not.toHaveBeenCalled();
  });

  it('starts from an empty set where it is damaged', async () => {
    const { row } = await heldSet();
    const bytes = e2ee.base64UrlToBytes(row.sealed)!;
    bytes[bytes.length - 1] ^= 1;
    const s = screen({ sealedReactions: [{ ...row, sealed: e2ee.bytesToBase64Url(bytes) }] });
    expect(await s.press(THUMB)).toBeNull();
    expect(await storedSet()).toEqual({ revision: 1, emoji: [THUMB] });
  });
});

describe('a set of mine whose key can’t be used', () => {
  it('refuses, and leaves what is stored as it is, where the key’s header is damaged', async () => {
    const { a } = await chat();
    await react(a, [PARTY]);
    const row = { userId: USER, ...stored.get(USER)! };
    h.put.mockClear();
    clearOpened();
    const key = server.keys[0];
    configureOpener({
      keys: async () => [{ ref: key.ref, header: key.header.slice(0, -8), seals: [] }],
    });
    const s = screen({ sealedReactions: [row] });
    expect(await s.press(THUMB)).toBe(words.CANT_REACT);
    expect(h.put).not.toHaveBeenCalled();
    expect(s.shown()).toBe('');
    expect(stored.get(USER)!.sealed).toBe(row.sealed);
  });
});

describe('a server that holds less than this tab, as after going back to a backup', () => {
  it('takes the older set the server holds, and applies the change to that', async () => {
    await chat();
    const s = screen();
    await s.press(PARTY);
    const old = stored.get(USER)!;
    await s.press(HEART);
    stored.set(USER, old);
    h.put.mockClear();
    const both = [s.press(THUMB), s.press(PARTY, false)];
    expect(await Promise.all(both)).toEqual([null, null]);
    expect(s.shown()).toBe(`${THUMB}:1`);
    expect(await storedSet()).toEqual({ revision: 2, emoji: [THUMB] });
  });

  it('starts anew where the server holds no set', async () => {
    await chat();
    const s = screen();
    await s.press(PARTY);
    await s.press(HEART);
    stored.delete(USER);
    expect(await s.press(THUMB)).toBeNull();
    expect(s.shown()).toBe(`${THUMB}:1`);
    expect(s.row().sealedReactions).toMatchObject([{ revision: 0 }]);
    expect(await storedSet()).toEqual({ revision: 0, emoji: [THUMB] });
  });
});

describe('the gate', () => {
  const nothingLeft = (s: ReturnType<typeof screen>) => {
    expect(h.put).not.toHaveBeenCalled();
    expect(s.readable.add).not.toHaveBeenCalled();
    expect(s.shown()).toBe('');
  };

  /** The other person turns it off, and my device hears of it. */
  async function turnOffElsewhere(a: DeviceEngine, b: DeviceEngine) {
    b.openChat(CHAT, USER);
    await until(b, encrypted);
    await b.setEncryption(CHAT, USER, false);
    await vi.waitFor(() => expect(server.records.get(CHAT)).toHaveLength(2));
    a.recordsChanged(CHAT);
    await until(a, (s) => s.chats[CHAT]?.mode === 'asked');
  }

  it('refuses where the other side turned it off, and answers nothing for me', async () => {
    const { a, b } = await chat();
    await turnOffElsewhere(a, b);
    const keys = server.keys.length;
    const s = screen();
    expect(await s.press(THUMB)).toBe(words.CANT_REACT);
    nothingLeft(s);
    expect(a.getSnapshot().chats[CHAT].mode).toBe('asked');
    // The leading tab says so too, asked by a tab that has not heard yet
    expect(await react(a, [THUMB])).toMatchObject({ type: 'blocked' });
    expect(h.put).not.toHaveBeenCalled();
    expect(server.keys).toHaveLength(keys);
  });

  it('posts nothing where it was turned off while the key was on its way', async () => {
    const { a, b } = await chat();
    h.onKey = async () => {
      h.onKey = null;
      await turnOffElsewhere(a, b);
    };
    const s = screen();
    expect(await s.press(THUMB)).toBe(words.CANT_REACT);
    nothingLeft(s);
  });

  it('takes nothing sealed back while encryption is being turned on again', async () => {
    const { a } = await chat();
    await react(a, [PARTY]);
    h.put.mockClear();
    h.over = (snapshot) => {
      const s = snapshot as E2eeSnapshot;
      return { ...s, chats: { [CHAT]: { ...a.getSnapshot().chats[CHAT], mode: 'readable', turning: 'on' } } };
    };
    const s = screen({ sealedReactions: [{ userId: USER, ...stored.get(USER)! }] });
    expect(await s.press(PARTY, false)).toBe(words.CANT_REACT);
    expect(h.put).not.toHaveBeenCalled();
    expect(h.reacted).not.toHaveBeenCalled();
  });

  it('refuses while encryption is being turned on', async () => {
    const { a } = await chat();
    h.over = (snapshot) => {
      const s = snapshot as E2eeSnapshot;
      return { ...s, chats: { [CHAT]: { ...a.getSnapshot().chats[CHAT], mode: 'readable', turning: 'on' } } };
    };
    const s = screen();
    expect(await s.press(THUMB)).toBe(words.CANT_REACT);
    nothingLeft(s);
    expect(h.reacted).not.toHaveBeenCalled();
  });

  it('refuses where the other person started over since the press', async () => {
    const { a } = await chat();
    const s = screen();
    // What the screen showed at the press is a count the engine no longer holds
    h.over = (snapshot) => {
      const seen = (snapshot as E2eeSnapshot).chats[CHAT];
      h.over = null;
      return { ...(snapshot as E2eeSnapshot), chats: { [CHAT]: { ...seen, seen: { encrypted: true, restarts: { [OTHER_USER]: 7 } } } } };
    };
    expect(await s.press(THUMB)).toBe(words.CANT_REACT);
    nothingLeft(s);
    expect(a.getSnapshot().chats[CHAT].mode).toBe('encrypted');
  });

  it('asks nothing of a leading tab that does not say it takes reactions', async () => {
    await chat();
    h.over = (snapshot) => {
      const { reacts: _reacts, ...older } = snapshot as E2eeSnapshot;
      return { ...(snapshot as E2eeSnapshot), phase: 'follower', leader: older, chats: {} };
    };
    const s = screen();
    expect(await s.press(THUMB)).toBe(words.RELOAD_FOR_REACTIONS);
    expect(h.reacted).not.toHaveBeenCalled();
    nothingLeft(s);
  });

  it('goes through a leading tab from a following one', async () => {
    const { mine, session } = await chat();
    const follower = tab(mine, session);
    await until(follower, (s) => s.phase === 'follower' && !!s.leader);
    expect(follower.getSnapshot().leader!.reacts).toBe(true);
    h.engine = follower;
    const s = screen();
    expect(await s.press(THUMB)).toBeNull();
    expect(h.put).toHaveBeenCalledTimes(1);
  });
});

describe('beside readable reactions', () => {
  const old: Partial<Message> = { reactions: [{ emoji: THUMB, userIds: [USER] }] };

  it('takes my old readable one back the readable way', async () => {
    await chat();
    const s = screen(old);
    expect(await s.press(THUMB, false)).toBeNull();
    expect(s.readable.remove).toHaveBeenCalledWith(THUMB);
    expect(h.put).not.toHaveBeenCalled();
    expect(s.shown()).toBe('');
  });

  /** Turned off by me: the chat is readable again. */
  async function turnedOff() {
    const context = await chat();
    await react(context.a, [PARTY]);
    await context.a.setEncryption(CHAT, OTHER_USER, false);
    await until(context.a, (s) => s.chats[CHAT]?.mode === 'readable' && s.chats[CHAT].turning === null);
    h.put.mockClear();
    return context;
  }

  it('after it was turned off, changes my sealed set and adds a new one readable', async () => {
    await turnedOff();
    const s = screen({ sealedReactions: [{ userId: USER, ...stored.get(USER)! }] });
    expect(reactsSealed(s.row())).toBe(true);
    expect(await s.press(THUMB)).toBeNull();
    expect(s.readable.add).toHaveBeenCalledWith(THUMB);
    expect(h.put).not.toHaveBeenCalled();
    expect(await s.press(PARTY, false)).toBeNull();
    expect(h.put).toHaveBeenCalledTimes(1);
    expect(await storedSet()).toEqual({ revision: 1, emoji: [] });
  });

  it('sends the change sealed where the server says the chat is encrypted by now', async () => {
    await chat();
    let told = false;
    h.over = (snapshot) => {
      const s = snapshot as E2eeSnapshot;
      return told ? s : { ...s, chats: {} };
    };
    const s = screen();
    s.readable.add.mockImplementationOnce(async () => {
      told = true;
      throw { errorCode: 'CHAT_ENCRYPTED' };
    });
    expect(await s.press(THUMB)).toBeNull();
    expect(await storedSet()).toEqual({ revision: 0, emoji: [THUMB] });
  });

  it('reads why and sends sealed where the server knows of the encryption before this device does', async () => {
    const theirs = new Browser(server);
    const mine = new Browser(server);
    browsers.push(theirs, mine);
    const b = tab(theirs, server.signIn(OTHER_USER), OTHER_USER);
    await until(b, listed);
    const a = tab(mine, server.signIn());
    await until(a, listed);
    a.openChat(CHAT, OTHER_USER);
    await until(a, (s) => s.chats[CHAT]?.mode === 'readable' && s.chats[CHAT].checked);
    // Turned on by the other person, which my device has not heard of
    await b.setEncryption(CHAT, USER, true);
    await until(b, encrypted);
    h.engine = a;
    const s = screen();
    s.readable.add.mockRejectedValueOnce({ errorCode: 'CHAT_ENCRYPTED' });
    expect(await s.press(THUMB)).toBeNull();
    expect(s.readable.add).toHaveBeenCalledTimes(1);
    expect(h.put).toHaveBeenCalledTimes(1);
  });

  it('takes an emoji that is both readable and in my sealed set out of both', async () => {
    await turnedOff();
    const s = screen({
      reactions: [{ emoji: PARTY, userIds: [USER] }],
      sealedReactions: [{ userId: USER, ...stored.get(USER)! }],
    });
    expect(await s.press(PARTY, false)).toBeNull();
    expect(s.readable.remove).toHaveBeenCalledWith(PARTY);
    expect(await storedSet()).toEqual({ revision: 1, emoji: [] });
  });

  it('takes back a readable reaction that was added by the press before', async () => {
    await turnedOff();
    const s = screen({ sealedReactions: [{ userId: USER, ...stored.get(USER)! }] });
    const both = [s.press(THUMB), s.press(THUMB, false)];
    expect(await Promise.all(both)).toEqual([null, null]);
    expect(s.readable.remove).toHaveBeenCalledWith(THUMB);
    expect(s.row().reactions).toEqual([]);
  });

  it('sends nothing where it could not be learned that the chat is readable', async () => {
    await chat();
    h.over = (snapshot) => ({ ...(snapshot as E2eeSnapshot), chats: {} });
    const s = screen();
    s.readable.add.mockRejectedValueOnce(new ChatEncryptedError("Couldn't send."));
    expect(await s.press(THUMB)).toBe(words.CANT_REACT);
    expect(h.put).not.toHaveBeenCalled();
    expect(s.shown()).toBe('');
  });
});
