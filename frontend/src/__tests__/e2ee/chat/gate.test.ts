/** Which way a write to a DM goes where something is not as usual: the engine as mocks. */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Socket } from 'socket.io-client';
import { setE2eeNeed } from '../../../e2ee/device/need';
import { clearDmSends, configureDmSend, editDm, guardDm, sendDm, type DmKind } from '../../../data/chat/dmSend';
import { allowWithoutEngine } from '../../../e2ee/chat/withoutEngine';
import { createMessage, createTestQueryClient } from '../../test-utils';
import { clearSessionCaches } from '../../../utils/clearSessionCaches';
import { expectNoWords, WORD } from './noWords';

const CHAT = 'chat-1';
const h = vi.hoisted(() => ({
  snapshot: null as unknown,
  listeners: new Set<() => void>(),
  me: 'me',
  send: vi.fn(),
  records: vi.fn(),
  update: vi.fn(),
}));
vi.mock('../../../api-client/sdk.gen', async (o) => ({
  ...(await o<Record<string, unknown>>()),
  e2EeRecordsControllerGetRecords: h.records,
  messagesControllerUpdate: h.update,
}));
vi.mock('../../../e2ee/device', async (o) => ({
  ...(await o<Record<string, unknown>>()),
  getE2eeSnapshot: () => h.snapshot,
  subscribeE2ee: (l: () => void) => (h.listeners.add(l), () => h.listeners.delete(l)),
  e2eeSend: h.send,
  e2eeDrop: vi.fn(),
  e2eeOpenChat: vi.fn(),
}));
vi.mock('../../../utils/tokenService', async (o) => ({
  ...(await o<Record<string, unknown>>()),
  getAccessTokenUserId: () => h.me,
}));

const snap = (more: object = {}) => ({
  phase: 'listed',
  why: null,
  leader: null,
  chats: {},
  finishingUnknown: false,
  ...more,
});
const say = (s: object) => {
  h.snapshot = s;
  for (const l of [...h.listeners]) l();
};
const view = (mode: string, more: object = {}) => ({
  with: 'them',
  mode,
  turning: null,
  finishing: false,
  checked: true,
  seen: { encrypted: mode !== 'readable', restarts: {} },
  ...more,
});
const encrypted = () => snap({ chats: { [CHAT]: view('encrypted') } });
const waiting = () => snap({ phase: 'waiting', finishingUnknown: true });
const unreadable = () => snap({ phase: 'unreadable' });

const emit = vi.fn((_e: string, _p: unknown, ack: (v: unknown) => void) => ack({ ok: true, messageId: 's' }));
const socket = { connected: true, emit } as unknown as Socket;

/** A socket without a connection, which `connect` gives back. */
function dropped() {
  let connect = () => {};
  const one = {
    connected: false,
    emit,
    once: (_: string, f: () => void) => {
      connect = () => {
        one.connected = true;
        f();
      };
    },
    off: () => {},
  };
  return { socket: one as unknown as Socket, connect: () => connect(), state: one };
}

const payload = (n = 'n1') => ({
  directMessageGroupId: CHAT,
  spans: [{ type: 'PLAINTEXT' as never, text: WORD }],
  clientNonce: n,
  attachments: [],
});
const message = () => createMessage({ id: 'm1', channelId: null, directMessageGroupId: CHAT, authorId: 'me' });
const edit = () => editDm({ message: message(), spans: payload().spans, attachments: [] });
const kind = (one: DmKind | null) => configureDmSend(async () => one);
const two = { isGroup: false, other: 'them' };
const group = (others?: number): DmKind => ({ isGroup: true, other: others === 1 ? 'them' : null, others });
const records = (list: string[]) =>
  h.records.mockResolvedValue({ data: { records: list }, response: new Response(null, { status: 200 }) });
const recordsAnswer = (status: number, errorCode: string) =>
  h.records.mockResolvedValue({ error: { errorCode }, response: new Response(null, { status }) });
const left = () => [emit.mock.calls.map((call) => call[1]), h.update.mock.calls, h.send.mock.calls];

beforeEach(() => {
  clearDmSends();
  localStorage.clear();
  emit.mockClear();
  h.me = 'me';
  h.listeners.clear();
  h.send.mockReset().mockResolvedValue({ type: 'sent', message: { id: 's2' } });
  h.update.mockReset().mockResolvedValue({ data: { id: 'm1' }, response: new Response(null, { status: 200 }) });
  h.records.mockReset();
  records([]);
  h.snapshot = snap();
  kind(two);
});
afterEach(() => {
  vi.useRealTimers();
});

describe('a socket that is not connected', () => {
  it('is waited for first, and the way is decided after', async () => {
    setE2eeNeed('none');
    const down = dropped();
    const sent = sendDm(down.socket, payload());
    setE2eeNeed('engine');
    say(encrypted());
    down.connect();
    await sent;
    expectNoWords(emit.mock.calls);
    expect(h.send.mock.calls[0][0].seen.encrypted).toBe(true);
  });

  it('with encrypted chats off: sends once it connects', async () => {
    setE2eeNeed('none');
    const down = dropped();
    const sent = sendDm(down.socket, payload());
    expect(emit).not.toHaveBeenCalled();
    down.connect();
    expect((await sent).success).toBe(true);
    expect(emit.mock.calls.map((call) => call[1])).toEqual([payload()]);
  });

  it('that never connects: says so', async () => {
    vi.useFakeTimers();
    setE2eeNeed('none');
    const sent = sendDm(dropped().socket, payload());
    await vi.advanceTimersByTimeAsync(6_000);
    expect((await sent).error?.name).toBe('SocketNotConnectedError');
    expect(emit).not.toHaveBeenCalled();
  });

  it('that drops while the records are read is waited for again, and they are read again', async () => {
    setE2eeNeed('engine');
    h.snapshot = unreadable();
    allowWithoutEngine('me', CHAT);
    const down = dropped();
    down.state.connected = true;
    h.records.mockImplementationOnce(async () => {
      down.state.connected = false;
      return { data: { records: [] }, response: new Response(null, { status: 200 }) };
    });
    const sent = sendDm(down.socket, payload());
    await vi.waitFor(() => expect(h.records).toHaveBeenCalled());
    await new Promise((resolve) => setTimeout(resolve, 10));
    expect(emit).not.toHaveBeenCalled();
    records(['x']);
    down.connect();
    expect((await sent).success).toBe(false);
    expectNoWords(emit.mock.calls);
  });
});

describe('with no engine, after the person chose to write readable', () => {
  beforeEach(() => {
    setE2eeNeed('engine');
    h.snapshot = unreadable();
    allowWithoutEngine('me', CHAT);
  });

  it('a chat without records goes', async () => {
    expect((await sendDm(socket, payload())).success).toBe(true);
    expect(emit).toHaveBeenCalledTimes(1);
  });

  it('records stop it, and the choice is asked for again', async () => {
    records(['x']);
    expect(await sendDm(socket, payload('a'))).toMatchObject({ success: false, error: { blocked: { why: 'no_keys' } } });
    records([]);
    expect(await sendDm(socket, payload('b'))).toMatchObject({ success: false, error: { blocked: { why: 'no_keys' } } });
    expectNoWords(left());
  });

  it('records stop it without Web Locks too, and the choice is dropped', async () => {
    h.snapshot = snap({ why: 'no_web_locks', phase: 'stopped' });
    records(['x']);
    expect(await sendDm(socket, payload('a'))).toMatchObject({ error: { blocked: { why: 'too_old' } } });
    records([]);
    expect(await sendDm(socket, payload('b'))).toMatchObject({ error: { blocked: { why: 'finishing_setup' } } });
    expectNoWords(left());
  });

  it('a server with the setting off that has no list of mine has no records', async () => {
    recordsAnswer(403, 'E2EE_OFF');
    expect((await sendDm(socket, payload())).success).toBe(true);
  });

  it('records that can’t be read stop it', async () => {
    recordsAnswer(503, 'INTERNAL');
    expect((await sendDm(socket, payload())).success).toBe(false);
    expectNoWords(left());
  });
});

describe.each([
  ['a waiting device', waiting, 'finishing', undefined],
  ['a browser whose store can’t be read', unreadable, 'no engine', 'no_keys'],
])('a chat the server calls a group, on %s', (_name, state, _how, blocked) => {
  beforeEach(() => {
    setE2eeNeed('engine');
    h.snapshot = state();
    h.send.mockResolvedValue({ type: 'blocked', blocked: { why: 'finishing_setup' }, encrypted: false });
  });

  it.each([
    ['send', async () => (await sendDm(socket, payload())).success],
    ['edit', async () => (await edit()).type === 'saved'],
    ['file', async () => guardDm(CHAT)!.then(() => true, () => false)],
  ])('%s: with one other member it is a chat of two', async (_what, go) => {
    kind(group(1));
    expect(await go()).toBe(false);
    expect(emit).not.toHaveBeenCalled();
    expect(h.update).not.toHaveBeenCalled();
    if (blocked) expect(h.send).not.toHaveBeenCalled();
  });

  it.each([0, undefined])('send: with %s others nothing goes', async (others) => {
    kind(group(others));
    expect((await sendDm(socket, payload())).success).toBe(false);
    expectNoWords(left());
  });

  it('with two others it posts as a group does', async () => {
    kind(group(2));
    expect((await sendDm(socket, payload())).success).toBe(true);
    expect((await edit()).type).toBe('saved');
    await expect(Promise.resolve(guardDm(CHAT))).resolves.toBeUndefined();
    expect(emit).toHaveBeenCalledTimes(1);
    expect(h.update).toHaveBeenCalledTimes(1);
  });
});

describe('a group on a device that knows its chats', () => {
  it('posts as a group does, whoever is left in it', async () => {
    setE2eeNeed('engine');
    kind(group(1));
    expect((await sendDm(socket, payload())).success).toBe(true);
    expect((await edit()).type).toBe('saved');
    expect(emit).toHaveBeenCalledTimes(1);
    expect(h.send).not.toHaveBeenCalled();
  });
});

describe('before anything else than text goes in', () => {
  beforeEach(() => setE2eeNeed('engine'));
  const held = async (ms = 11_000) => {
    vi.useFakeTimers();
    const out = Promise.resolve(guardDm(CHAT, 'Clips no.')).then(
      () => 'goes',
      (error: Error) => error.message,
    );
    await vi.advanceTimersByTimeAsync(ms);
    return out;
  };

  it('an unreadable DM list: plain words', async () => {
    configureDmSend(async () => {
      throw new Error('500');
    });
    expect(await held()).toBe("Couldn't send.");
  });

  it('a chat of two without its other member', async () => {
    kind({ isGroup: false, other: null });
    expect(await held()).toBe("Couldn't send.");
  });

  it('records that are never read', async () => {
    expect(await held()).toBe("Couldn't send.");
  });

  it('records read meanwhile: goes', async () => {
    vi.useFakeTimers();
    const out = Promise.resolve(guardDm(CHAT)).then(() => 'goes');
    await vi.advanceTimersByTimeAsync(100);
    say(snap({ chats: { [CHAT]: view('readable') } }));
    expect(await out).toBe('goes');
  });

  it('nothing known about the need: plain words', async () => {
    setE2eeNeed('unknown');
    expect(await held()).toBe("Couldn't send.");
  });

  it('no engine and no choice: plain words', async () => {
    h.snapshot = unreadable();
    expect(await held()).toBe("Couldn't send.");
  });

  it.each([
    ['an encrypted chat', () => encrypted()],
    ['an encrypted chat with no engine', () => snap({ why: 'no_web_locks', phase: 'stopped' })],
  ])('%s: the words about it', async (_name, state) => {
    h.snapshot = state();
    records(['x']);
    expect(await held()).toBe('Clips no.');
  });
});

describe('who wrote it', () => {
  beforeEach(() => {
    setE2eeNeed('engine');
    h.snapshot = snap({ phase: 'starting' });
  });

  it.each([
    ['another account signs in', () => ((h.me = 'them'), clearDmSends())],
    ['the token becomes another account’s', () => (h.me = 'them')],
    ['the session is cleared', () => clearDmSends()],
  ])('nothing that waits leaves once %s', async (_name, change) => {
    const sent = sendDm(socket, payload());
    const saved = edit();
    const file = Promise.resolve(guardDm(CHAT)).then(() => 'goes', () => 'held');
    change();
    say(snap({ chats: { [CHAT]: view('readable') } }));
    expect((await sent).success).toBe(false);
    expect((await saved).type).toBe('failed');
    expect(await file).toBe('held');
    expect(left()).toEqual([[], [], []]);
  });
});

describe('a lookup that never answers', () => {
  beforeEach(() => {
    setE2eeNeed('engine');
    configureDmSend(() => new Promise(() => {}));
  });

  it('ends the send, the edit and the check', async () => {
    vi.useFakeTimers();
    const all = Promise.all([
      sendDm(socket, payload()).then((r) => r.success),
      edit().then((r) => r.type),
      Promise.resolve(guardDm(CHAT)).then(() => 'goes', () => 'held'),
    ]);
    const first = Promise.race([all, new Promise((x) => setTimeout(() => x('pending'), 60_000))]);
    await vi.advanceTimersByTimeAsync(60_001);
    expect(await first).toEqual([false, 'failed', 'held']);
    expect(left()).toEqual([[], [], []]);
  });

  it('holds up a chat the device knows for a second only', async () => {
    vi.useFakeTimers();
    h.snapshot = snap({ chats: { [CHAT]: view('readable') } });
    const sent = sendDm(socket, payload());
    await vi.advanceTimersByTimeAsync(1_001);
    expect((await sent).success).toBe(true);
    expect(h.send.mock.calls[0][0]).toMatchObject({ with: 'them' });
  });
});

describe('a refusal of a readable message', () => {
  beforeEach(() => setE2eeNeed('engine'));
  const failed = (encrypted: boolean) =>
    h.send.mockResolvedValue({
      type: 'post_failed',
      status: 404,
      code: 'QUOTE_NOT_FOUND',
      message: 'The message you reply to is gone.',
      encrypted,
    });

  it('says what the server said', async () => {
    failed(false);
    expect((await sendDm(socket, payload())).error?.message).toBe('The message you reply to is gone.');
  });

  it('of one that was to go encrypted stays plain', async () => {
    failed(true);
    expect((await sendDm(socket, payload())).error?.message).toBe("Couldn't send.");
  });
});

describe('a readable edit where no gate runs', () => {
  it('has no time limit of its own', async () => {
    setE2eeNeed('none');
    await edit();
    expect(h.update.mock.calls[0][0].signal).toBeUndefined();
  });
});

describe('while the need is unknown', () => {
  it('asks again for as long as something waits', async () => {
    vi.useFakeTimers();
    setE2eeNeed('unknown');
    const ask = vi.fn();
    configureDmSend(async () => two, ask);
    const sent = sendDm(socket, payload());
    await vi.advanceTimersByTimeAsync(7_000);
    expect(ask.mock.calls.length).toBeGreaterThanOrEqual(3);
    setE2eeNeed('none');
    say(snap());
    expect((await sent).success).toBe(true);
    const asked = ask.mock.calls.length;
    await vi.advanceTimersByTimeAsync(10_000);
    expect(ask.mock.calls.length).toBe(asked);
  });
});

describe('a message that was to go encrypted', () => {
  beforeEach(() => {
    setE2eeNeed('engine');
    h.send.mockResolvedValue({ type: 'post_failed', status: 500, code: null, message: null, encrypted: false });
  });

  it('is remembered when its chat turns encrypted while it waits unsent', async () => {
    await sendDm(socket, payload());
    say(encrypted());
    setE2eeNeed('none');
    say(snap());
    expect((await sendDm(socket, payload())).success).toBe(false);
    expect(emit).not.toHaveBeenCalled();
  });

  it('does not go where no engine runs, whatever was chosen for the chat', async () => {
    h.snapshot = encrypted();
    await sendDm(socket, payload());
    h.snapshot = unreadable();
    allowWithoutEngine('me', CHAT);
    expect((await sendDm(socket, payload())).success).toBe(false);
    expect(emit).not.toHaveBeenCalled();
  });
});

describe('signing out', () => {
  it('stops what waits, although the token still reads the same', async () => {
    setE2eeNeed('engine');
    h.snapshot = snap({ phase: 'starting' });
    const sent = sendDm(socket, payload());
    clearSessionCaches(createTestQueryClient());
    say(snap());
    expect((await sent).success).toBe(false);
    expect(left()).toEqual([[], [], []]);
  });
});
