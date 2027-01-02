// @vitest-environment node
/** A send through the engine: the real rules and keys, a fake server, and the routes as mocks. */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { e2ee } from '@semaphore-chat/shared';
import { createHeader } from '../../../e2ee/crypto';
import type { DeviceEngine } from '../../../e2ee/device/engine';
import type { SendRequest } from '../../../e2ee/chat/outbox';
import { SpanType } from '../../../types/message.type';
import { Browser, FakeServer, listed, OTHER_USER, until, USER } from '../device/fakes';
import { expectNoWords, WORD } from './noWords';
import { postDm } from '../../../e2ee/chat/post';
import { leaveWhileOff } from '../../../e2ee/chat/withoutEngine';

const CHAT = '33333333-3333-4333-8333-333333333333';

const sdk = vi.hoisted(() => ({
  messagesControllerCreateDirectMessage: vi.fn(),
  messagesControllerUpdate: vi.fn(),
}));
const account = vi.hoisted(() => ({ id: '11111111-1111-4111-8111-111111111111' }));
/** The rules' last yes, counted; `key` makes the next one be for that key. */
const lastYes = vi.hoisted(() => ({ asked: 0, key: null as string | null }));
vi.mock('../../../e2ee/rules', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../../e2ee/rules')>();
  return {
    ...actual,
    release: (...args: Parameters<typeof actual.release>) => {
      lastYes.asked += 1;
      const answer = actual.release(...args);
      const key = lastYes.key;
      lastYes.key = null;
      if (!answer.ok || key === null) return answer;
      return { ...answer, release: Object.assign(Object.create(answer.release), { key: () => key, message: () => args[1] }) };
    },
  };
});
vi.mock('../../../api-client/sdk.gen', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  ...sdk,
}));
vi.mock('../../../utils/tokenService', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  getAccessTokenUserId: () => account.id,
}));

const stored = (extra: object = {}) => ({ data: { id: 'row-1', ...extra }, response: new Response(null, { status: 201 }) });
const refused = (status: number, errorCode: string, headers: Record<string, string> = {}) => ({
  error: { errorCode },
  response: new Response(null, { status, headers }),
});

let server: FakeServer;
let browsers: Browser[];
/** Runs while a send's key is on its way: after the gate, before the last yes. */
let onPostKey: (() => Promise<void>) | null;
/** Every body that left: keys and messages. */
let bodies: unknown[];

const posts = () => sdk.messagesControllerCreateDirectMessage.mock.calls.map(([call]) => call.body);

beforeEach(() => {
  server = new FakeServer();
  server.dm(CHAT);
  browsers = [];
  bodies = [];
  onPostKey = null;
  account.id = USER;
  Object.assign(lastYes, { asked: 0, key: null });
  sdk.messagesControllerCreateDirectMessage.mockReset().mockImplementation(async ({ body }) => (bodies.push(body), stored()));
  sdk.messagesControllerUpdate.mockReset().mockImplementation(async ({ body }) => (bodies.push(body), stored()));
});

afterEach(async () => {
  server.after.clear();
  await Promise.all(browsers.map((one) => one.close()));
});

function tab(browser: Browser, session: string, user = USER): DeviceEngine {
  const api = browser.server.api(() => session);
  return browser.tab(session, {
    userId: user,
    channel: () => new BroadcastChannel(`outbox-${user}`),
    api: {
      ...api,
      postKey: async (body) => {
        bodies.push(body);
        await onPostKey?.();
        return { ok: true, value: {} as never };
      },
    },
  });
}

/** My listed device and the other person's. */
async function both() {
  const theirs = new Browser(server);
  const mine = new Browser(server);
  browsers.push(theirs, mine);
  await until(tab(theirs, server.signIn(OTHER_USER), OTHER_USER), listed);
  const session = server.signIn();
  const a = tab(mine, session);
  await until(a, listed);
  return { a, mine, session, theirs };
}

async function encryptedChat() {
  const all = await both();
  await all.a.setEncryption(CHAT, OTHER_USER, true);
  await until(all.a, (s) => s.chats[CHAT]?.mode === 'encrypted' && s.chats[CHAT].turning === null);
  return all;
}

let next = 0;
const request = (more: Partial<SendRequest> = {}): SendRequest => ({
  chat: CHAT,
  with: OTHER_USER,
  id: `99999999-9999-4999-8999-${String(++next).padStart(12, '0')}`,
  spans: [{ type: SpanType.PLAINTEXT, text: WORD }],
  replyToId: null,
  pendingAttachments: 0,
  seen: { encrypted: false, restarts: {} },
  retry: false,
  edit: null,
  ...more,
});

const edit = (sealed: boolean, revision = 0) => ({ message: '88888888-8888-4888-8888-888888888888', sealed, revision });

describe('a readable chat', () => {
  it('posts the words under the message’s own id', async () => {
    const { a } = await both();
    const one = request();
    expect(await a.send(one)).toMatchObject({ type: 'sent', message: { id: 'row-1' } });
    expect(posts()).toEqual([expect.objectContaining({ clientNonce: one.id, spans: one.spans })]);
  });

  it('posts nothing for a message that was to go encrypted', async () => {
    const { a } = await both();
    const answer = await a.send(request({ seen: { encrypted: true, restarts: {} } }));
    expect(answer).toMatchObject({ type: 'blocked', encrypted: true });
    expect(bodies).toEqual([]);
    expectNoWords(bodies);
  });

  it('is not written to for somebody else than the chat’s other member', async () => {
    const { a } = await encryptedChat();
    expect(await a.send(request({ with: '55555555-5555-4555-8555-555555555555' }))).toEqual({ type: 'other_person' });
    expect(bodies).toEqual([]);
  });
});

describe('an encrypted chat', () => {
  it('seals: no request holds the words', async () => {
    const { a } = await encryptedChat();
    expect(await a.send(request())).toMatchObject({ type: 'sent' });
    expect(posts()).toEqual([expect.objectContaining({ sealed: expect.any(String) })]);
    expect(posts()[0]).not.toHaveProperty('spans');
    expect(posts()[0]).not.toHaveProperty('attachments');
    expectNoWords(bodies);
    expect(bodies).toHaveLength(2); // the key, then the message
  });

  it('hears a held header before the last yes', async () => {
    const { a, theirs } = await encryptedChat();
    const loaded = await theirs.store.load(OTHER_USER);
    if (loaded.kind !== 'ok') throw new Error(loaded.kind);
    const head = (user: string) => {
      const list = server.newest(user)!;
      return { generation: list.generation, number: list.head.number, hash: list.head.hash };
    };
    const bytes = (user: string) => e2ee.uuidToBytes(user) as e2ee.UserId;
    // It names a list of mine further on than the one here
    const further = { ...head(USER), number: head(USER).number + 1, hash: new Uint8Array(32).fill(9) as e2ee.Hash };
    const made = await createHeader(loaded.keys!.sign, {
      user: bytes(OTHER_USER),
      chat: e2ee.uuidToBytes(CHAT) as e2ee.ChatId,
      record: { number: 1, hash: new Uint8Array(32).fill(3) as e2ee.Hash },
      members: [
        { user: bytes(OTHER_USER), head: head(OTHER_USER) },
        { user: bytes(USER), head: further },
      ],
      extension: new Uint8Array(),
    });
    if (!made.ok) throw new Error(made.error);
    const header = e2ee.bytesToBase64Url(made.value.header);
    const { generation, number, hash } = head(OTHER_USER);
    // Held, with its writer's head known by now
    onPostKey = async () => {
      (a as unknown as { heldHeaders: Map<string, unknown> }).heldHeaders.set(header, {
        told: { chat: CHAT, with: OTHER_USER, header },
        writer: OTHER_USER,
        head: { generation, number, hash: e2ee.bytesToBase64Url(hash) },
      });
    };
    expect(await a.send(request())).toMatchObject({ type: 'blocked' });
    expect(posts()).toEqual([]);
  });

  it('sends what a second tab hands over, sealed', async () => {
    const { mine, session } = await encryptedChat();
    const follower = tab(mine, session);
    await until(follower, (s) => s.phase === 'follower' && !!s.leader);
    expect(await follower.send(request())).toMatchObject({ type: 'sent' });
    expect(posts()).toHaveLength(1);
    expectNoWords(bodies);
  });

  const b64 = (byte: number) => e2ee.bytesToBase64Url(new Uint8Array(32).fill(byte));
  const file = (n: number, thumb: boolean): e2ee.MessageFileRef => ({
    id: `77777777-7777-4777-8777-00000000000${n}`,
    key: b64(1),
    hash: b64(2),
    name: 'holiday-plans.png',
    mime: 'image/png',
    size: 5,
    ...(thumb ? { thumb: { id: `66666666-6666-4666-8666-00000000000${n}`, key: b64(3), hash: b64(4), size: 2 } } : {}),
  });

  it('seals a message’s files and names them to the server by id alone', async () => {
    const { a } = await encryptedChat();
    const files = [file(1, true), file(2, false)];
    expect(await a.send(request({ files }))).toMatchObject({ type: 'sent' });
    expect(posts()).toEqual([
      expect.objectContaining({
        sealed: expect.any(String),
        attachments: [files[0].id, files[0].thumb!.id, files[1].id],
      }),
    ]);
    const sent = JSON.stringify(bodies);
    for (const hidden of ['holiday-plans', 'image/png', b64(1), b64(3)]) expect(sent).not.toContain(hidden);
    expectNoWords(bodies);
  });

  it('puts encrypted uploads into no readable message', async () => {
    const { a } = await both();
    const answer = await a.send(request({ files: [file(1, false)] }));
    expect(answer).toMatchObject({ type: 'blocked', blocked: { why: 'files' } });
    expect(posts()).toEqual([]);
  });

  it('takes no files that are still to be uploaded readable', async () => {
    const { a } = await encryptedChat();
    expect(await a.send(request({ pendingAttachments: 1 }))).toMatchObject({ type: 'blocked', blocked: { why: 'files' } });
    expect(posts()).toEqual([]);
  });

  it('refuses text past the limit, and posts nothing', async () => {
    const { a } = await encryptedChat();
    const long = request({ spans: [{ type: SpanType.PLAINTEXT, text: 'x'.repeat(200_000) }] });
    expect(await a.send(long)).toMatchObject({ type: 'blocked', blocked: { why: 'too_long' } });
    expect(posts()).toEqual([]);
  });

  it('seals an edit, and edits nothing that is readable', async () => {
    const { a } = await encryptedChat();
    expect(await a.send(request({ edit: edit(true) }))).toMatchObject({ type: 'sent' });
    expect(sdk.messagesControllerUpdate.mock.calls[0][0].body).toEqual({ sealed: expect.any(String) });
    expect(await a.send(request({ edit: edit(false) }))).toMatchObject({ type: 'blocked', blocked: { why: 'no_edit' } });
    expect(sdk.messagesControllerUpdate).toHaveBeenCalledTimes(1);
    expectNoWords(bodies);
  });

  it('hands back what is stored when another device edited first', async () => {
    const { a } = await encryptedChat();
    sdk.messagesControllerUpdate.mockResolvedValueOnce({
      error: { errorCode: 'E2EE_REVISION_STALE', sealed: 'theirs', revision: 3 },
      response: new Response(null, { status: 409 }),
    });
    expect(await a.send(request({ edit: edit(true) }))).toEqual({ type: 'conflict', sealed: 'theirs', revision: 3 });
    expect(sdk.messagesControllerUpdate).toHaveBeenCalledTimes(1);
  });
});

describe('after their devices changed under a message', () => {
  /** A header of theirs that names a list of theirs further on than the server shows. */
  async function claim(theirs: Browser, a: DeviceEngine) {
    const loaded = await theirs.store.load(OTHER_USER);
    if (loaded.kind !== 'ok') throw new Error(loaded.kind);
    const head = (user: string) => {
      const list = server.newest(user)!;
      return { generation: list.generation, number: list.head.number, hash: list.head.hash };
    };
    const bytes = (user: string) => e2ee.uuidToBytes(user) as e2ee.UserId;
    const further = { ...head(OTHER_USER), number: head(OTHER_USER).number + 1, hash: new Uint8Array(32).fill(9) as e2ee.Hash };
    const made = await createHeader(loaded.keys!.sign, {
      user: bytes(OTHER_USER),
      chat: e2ee.uuidToBytes(CHAT) as e2ee.ChatId,
      record: { number: 1, hash: new Uint8Array(32).fill(3) as e2ee.Hash },
      members: [
        { user: bytes(OTHER_USER), head: further },
        { user: bytes(USER), head: head(USER) },
      ],
      extension: new Uint8Array(),
    });
    if (!made.ok) throw new Error(made.error);
    a.headers(CHAT, OTHER_USER, [e2ee.bytesToBase64Url(made.value.header)]);
  }

  it('"Use them" under it is not asked about again when it is retried', async () => {
    const { a, theirs } = await encryptedChat();
    const one = request({ seen: { encrypted: true, restarts: {} } });
    await claim(theirs, a);
    await until(a, (s) => !!s.chats[CHAT].offers?.length);
    expect(await a.send(one)).toMatchObject({ type: 'blocked', blocked: { why: 'checking' } });
    expect(await a.useServerDevices(a.getSnapshot().chats[CHAT].offers![0], one.id)).toEqual({ type: 'none' });
    expect(await a.send({ ...one, retry: true })).toMatchObject({ type: 'sent' });
  });

  it('asks about them under another message, naming the restart', async () => {
    const { a, theirs } = await encryptedChat();
    await claim(theirs, a);
    await until(a, (s) => !!s.chats[CHAT].offers?.length);
    await a.useServerDevices(a.getSnapshot().chats[CHAT].offers![0]);
    const answer = await a.send(request({ seen: { encrypted: true, restarts: {} } }));
    expect(answer).toMatchObject({ type: 'blocked', blocked: { why: 'started_over', user: OTHER_USER, count: 1 } });
    expect(posts()).toEqual([]);
  });
});

describe('what the server answers', () => {
  it('a refusal as encrypted: never readable again', async () => {
    const { a } = await both();
    sdk.messagesControllerCreateDirectMessage.mockImplementationOnce(async () => refused(403, 'CHAT_ENCRYPTED'));
    const answer = await a.send(request());
    expect(answer).toMatchObject({ type: 'blocked', encrypted: true });
    expect(posts()).toHaveLength(1);
    const again = await a.send(request({ seen: { encrypted: true, restarts: {} }, retry: true }));
    expect(again).toMatchObject({ type: 'blocked' });
    expect(posts()).toHaveLength(1);
  });

  it('a stale key: a new one, and sealed again', async () => {
    const { a } = await encryptedChat();
    sdk.messagesControllerCreateDirectMessage.mockImplementationOnce(async () => refused(409, 'E2EE_KEY_STALE'));
    expect(await a.send(request())).toMatchObject({ type: 'sent' });
    expect(posts()).toHaveLength(2);
    expectNoWords(bodies);
  });

  it('nothing at all: once more on a new connection, under the same id', async () => {
    const { a } = await both();
    sdk.messagesControllerCreateDirectMessage.mockImplementationOnce(async () => {
      setTimeout(() => a.reconnected(), 20);
      throw new Error('offline');
    });
    const one = request();
    expect(await a.send(one)).toMatchObject({ type: 'sent' });
    // the mock that failed recorded no body
    expect(sdk.messagesControllerCreateDirectMessage.mock.calls.map(([call]) => call.body.clientNonce)).toEqual([one.id, one.id]);
  });

  it('too many requests: waits as told, once', async () => {
    const { a } = await both();
    sdk.messagesControllerCreateDirectMessage.mockImplementation(async () =>
      refused(429, 'TOO_MANY_REQUESTS', { 'retry-after': '0' }),
    );
    expect(await a.send(request())).toMatchObject({ type: 'post_failed', status: 429 });
    expect(sdk.messagesControllerCreateDirectMessage).toHaveBeenCalledTimes(2);
  });

  it('a block: said so, and nothing more is sent', async () => {
    const { a } = await both();
    sdk.messagesControllerCreateDirectMessage.mockImplementation(async () => refused(403, 'DM_BLOCKED'));
    expect(await a.send(request())).toMatchObject({ type: 'post_failed', code: 'DM_BLOCKED' });
    expect(sdk.messagesControllerCreateDirectMessage).toHaveBeenCalledTimes(1);
  });
});

describe('while encryption is being turned on', () => {
  it.each(['records', 'lists', 'postRecords'])('a send racing it, held at %s, never posts readable words', async (call) => {
    const { a } = await both();
    let sent: Promise<unknown> | undefined;
    server.after.set(call, async () => {
      server.after.delete(call);
      sent = a.send(request({ seen: { encrypted: true, restarts: {} } }));
    });
    // Turning on reads no records by itself
    if (call === 'records') a.openChat(CHAT, OTHER_USER);
    else await a.setEncryption(CHAT, OTHER_USER, true);
    await until(a, () => sent !== undefined);
    if (call === 'records') await a.setEncryption(CHAT, OTHER_USER, true);
    await until(a, (s) => s.chats[CHAT]?.mode === 'encrypted' && s.chats[CHAT].turning === null);
    expect(await sent).toBeDefined();
    expectNoWords(bodies);
  });
});

describe('an edit that got no answer', () => {
  const lost = () =>
    sdk.messagesControllerUpdate.mockImplementationOnce(async ({ body }) => {
      bodies.push(body);
      throw new Error('offline');
    });
  const sealedOf = () => sdk.messagesControllerUpdate.mock.calls.map(([call]) => call.body.sealed as string);
  const stale = (sealed: () => string, revision = 1) =>
    sdk.messagesControllerUpdate.mockImplementationOnce(async () => ({
      error: { errorCode: 'E2EE_REVISION_STALE', sealed: sealed(), revision },
      response: new Response(null, { status: 409 }),
    }));

  it('posts the same bytes again', async () => {
    const { a } = await encryptedChat();
    lost();
    sdk.messagesControllerUpdate.mockImplementationOnce(async () => {
      throw new Error('offline');
    });
    setTimeout(() => a.reconnected(), 100);
    expect(await a.send(request({ edit: edit(true) }))).toMatchObject({ type: 'post_failed' });
    expect(await a.send(request({ edit: edit(true) }))).toMatchObject({ type: 'sent' });
    const sent = sealedOf();
    expect(sent.length).toBeGreaterThanOrEqual(2);
    expect(new Set(sent).size).toBe(1);
  });

  it('is saved when what is stored are its own bytes', async () => {
    const { a } = await encryptedChat();
    lost();
    await a.send(request({ edit: edit(true) }));
    stale(() => sealedOf()[0]);
    expect(await a.send(request({ edit: edit(true) }))).toEqual({ type: 'saved', sealed: sealedOf()[0], revision: 1 });
  });

  it('with other words since: goes on top of its own earlier one', async () => {
    const { a } = await encryptedChat();
    lost();
    await a.send(request({ edit: edit(true) }));
    stale(() => sealedOf()[0]);
    const other = request({ edit: edit(true), spans: [{ type: SpanType.PLAINTEXT, text: 'melon' }] });
    expect(await a.send(other)).toMatchObject({ type: 'sent' });
    expect(sealedOf()).toHaveLength(3);
    expect(new Set(sealedOf()).size).toBe(3);
  });
});

describe('sends of one chat', () => {
  const slow = (ms: number) =>
    sdk.messagesControllerCreateDirectMessage.mockImplementation(async ({ body }) => {
      await new Promise((resolve) => setTimeout(resolve, ms));
      bodies.push(body);
      return stored();
    });

  it('go one after another, in the order written', async () => {
    const { a } = await both();
    let waits = 60;
    sdk.messagesControllerCreateDirectMessage.mockImplementation(async ({ body }) => {
      await new Promise((resolve) => setTimeout(resolve, (waits -= 20)));
      bodies.push(body);
      return stored();
    });
    const sent = [request(), request(), request()];
    await Promise.all(sent.map((one) => a.send(one)));
    expect((bodies as { clientNonce: string }[]).map((body) => body.clientNonce)).toEqual(sent.map((one) => one.id));
  });

  it.each(['the leading tab', 'a following tab'])('each has its time from its turn, in %s', async (where) => {
    const { mine, session } = await both();
    await Promise.all(browsers.map((one) => one.close()));
    const lead = mine.tab(session, { tapTimeout: 600, channel: () => new BroadcastChannel('turns') });
    await until(lead, listed);
    let from = lead;
    if (where === 'a following tab') {
      from = mine.tab(session, { tapTimeout: 600, channel: () => new BroadcastChannel('turns') });
      await until(from, (s) => s.phase === 'follower' && !!s.leader);
    }
    // Longer than a send's time in the leading tab, where nothing else ends the wait
    slow(where === 'the leading tab' ? 700 : 450);
    const all = await Promise.all([from.send(request()), from.send(request())]);
    expect(all.map((one) => one?.type)).toEqual(['sent', 'sent']);
  });
});

describe('a refusal of a readable message', () => {
  it('brings the server’s words; of a sealed one none', async () => {
    const { a } = await both();
    sdk.messagesControllerCreateDirectMessage.mockImplementation(async () => ({
      error: { errorCode: 'QUOTE_NOT_FOUND', message: 'That message is gone.' },
      response: new Response(null, { status: 404 }),
    }));
    expect(await a.send(request())).toMatchObject({ type: 'post_failed', message: 'That message is gone.' });
    await a.setEncryption(CHAT, OTHER_USER, true);
    await until(a, (s) => s.chats[CHAT]?.mode === 'encrypted' && s.chats[CHAT].turning === null);
    expect(await a.send(request())).toMatchObject({ type: 'post_failed', message: null });
  });
});

describe('right before the request', () => {
  it('nothing is written with the token of another account', async () => {
    const { a } = await both();
    account.id = OTHER_USER;
    expect(await a.send(request())).toMatchObject({ type: 'post_failed' });
    expect(sdk.messagesControllerCreateDirectMessage).not.toHaveBeenCalled();
  });

  it('a yes for another key than the message was made with is asked for again', async () => {
    const { a } = await encryptedChat();
    lastYes.key = 'another';
    expect(await a.send(request())).toMatchObject({ type: 'sent' });
    expect(lastYes.asked).toBe(2);
    expect(posts()).toHaveLength(1);
  });

  it('a leave for readable words takes no sealed body', () => {
    const body = { kind: 'sealed', bytes: 'x' } as const;
    expect(() => postDm(leaveWhileOff('m'), { user: USER, chat: CHAT, replyToId: null }, body)).toThrow(TypeError);
    expect(sdk.messagesControllerCreateDirectMessage).not.toHaveBeenCalled();
  });
});
