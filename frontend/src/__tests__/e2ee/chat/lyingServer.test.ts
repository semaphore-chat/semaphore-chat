/**
 * The gate, the rules and the keys against a server that does not do as it should: whatever it says, the typed
 * words leave in no request body and no socket payload.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Socket } from 'socket.io-client';
import type { DeviceEngine } from '../../../e2ee/device/engine';
import { setE2eeNeed } from '../../../e2ee/device/need';
import { clearDmSends, configureDmSend, editDm, guardDm, sendDm, type DmKind } from '../../../data/chat/dmSend';
import { SpanType } from '../../../types/message.type';
import { createMessage } from '../../test-utils';
import { Browser, FakeServer, listed, OTHER_USER, until, USER, waiting } from '../device/fakes';
import { expectNoWords, WORD } from './noWords';

const CHAT = '33333333-3333-4333-8333-333333333333';
const STRANGER = '55555555-5555-4555-8555-555555555555';

const h = vi.hoisted(() => ({
  engine: null as unknown,
  post: vi.fn(),
  update: vi.fn(),
}));
const engine = () => h.engine as DeviceEngine;
vi.mock('../../../api-client/sdk.gen', async (o) => ({
  ...(await o<Record<string, unknown>>()),
  messagesControllerCreateDirectMessage: h.post,
  messagesControllerUpdate: h.update,
}));
vi.mock('../../../e2ee/device', async (o) => ({
  ...(await o<Record<string, unknown>>()),
  getE2eeSnapshot: () => engine().getSnapshot(),
  subscribeE2ee: (l: () => void) => engine().subscribe(l),
  e2eeSend: (request: never) => engine().send(request),
  e2eeOpenChat: (chat: string, other: string) => engine().openChat(chat, other),
  e2eeDrop: (message: string) => void engine().drop(message),
}));
vi.mock('../../../utils/tokenService', async (o) => ({
  ...(await o<Record<string, unknown>>()),
  getAccessTokenUserId: () => '11111111-1111-4111-8111-111111111111',
}));

let server: FakeServer;
let browsers: Browser[];
/** Every body that left, keys and messages, whatever the server then answered. */
let bodies: unknown[];
const emit = vi.fn((_e: string, _p: unknown, ack: (v: unknown) => void) => ack({ ok: true, messageId: 's' }));
const socket = { connected: true, emit } as unknown as Socket;

const stored = () => ({ data: { id: 'row-1' }, response: new Response(null, { status: 201 }) });
const refused = (status: number, errorCode: string) => ({
  error: { errorCode },
  response: new Response(null, { status }),
});

beforeEach(() => {
  clearDmSends();
  localStorage.clear();
  emit.mockClear();
  server = new FakeServer();
  server.dm(CHAT);
  browsers = [];
  bodies = [];
  h.post.mockReset().mockImplementation(async ({ body }) => (bodies.push(body), stored()));
  h.update.mockReset().mockImplementation(async ({ body }) => (bodies.push(body), stored()));
  kind({ isGroup: false, other: OTHER_USER });
  setE2eeNeed('engine');
});

afterEach(async () => {
  expectNoWords(bodies, emit.mock.calls);
  server.after.clear();
  await Promise.all(browsers.map((one) => one.close()));
});

const kind = (one: DmKind) => configureDmSend(async () => one);

function tab(browser: Browser, session: string, user = USER): DeviceEngine {
  const api = browser.server.api(() => session);
  return browser.tab(session, {
    userId: user,
    api: {
      ...api,
      postKey: async (body) => {
        bodies.push(body);
        return { ok: true, value: {} as never };
      },
    },
  });
}

function browser() {
  const one = new Browser(server);
  browsers.push(one);
  return one;
}

/** My listed device and the other person's, with the chat turned on. */
async function encryptedChat() {
  const theirs = tab(browser(), server.signIn(OTHER_USER), OTHER_USER);
  await until(theirs, listed);
  const mine = browser();
  const a = tab(mine, server.signIn());
  await until(a, listed);
  await a.setEncryption(CHAT, OTHER_USER, true);
  await until(a, (s) => s.chats[CHAT]?.mode === 'encrypted' && s.chats[CHAT].turning === null);
  h.engine = a;
  return { a, mine };
}

/** A second device of mine that nobody has said yes to. */
async function newDevice() {
  await encryptedChat();
  const second = browser();
  const b = tab(second, server.signIn());
  await until(b, waiting);
  h.engine = b;
  return { b, second };
}

let next = 0;
const payload = () => ({
  directMessageGroupId: CHAT,
  spans: [{ type: SpanType.PLAINTEXT, text: WORD }],
  clientNonce: `99999999-9999-4999-8999-${String(++next).padStart(12, '0')}`,
  attachments: [],
});
const readableEdit = () =>
  editDm({
    message: createMessage({ id: '88888888-8888-4888-8888-888888888888', channelId: null, directMessageGroupId: CHAT }),
    spans: payload().spans,
    attachments: [],
  });
const sentSealed = () => h.post.mock.calls.every(([call]) => typeof call.body.sealed === 'string');
const file = () => Promise.resolve(guardDm(CHAT)).then(() => 'goes', () => 'held');

describe('a chat this device knows as encrypted', () => {
  it('records hidden: still sealed', async () => {
    const { a } = await encryptedChat();
    server.records.delete(CHAT);
    a.reconnected();
    await sendDm(socket, payload());
    expect(sentSealed()).toBe(true);
    expect((await readableEdit()).type).toBe('failed');
    expect(await file()).toBe('held');
  });

  it('said to be a group: the gate anyway', async () => {
    await encryptedChat();
    kind({ isGroup: true, other: null, others: 3 });
    expect((await sendDm(socket, payload())).success).toBe(true);
    expect(sentSealed()).toBe(true);
    expect(emit).not.toHaveBeenCalled();
    expect(await file()).toBe('held');
  });

  it('said to have another member: sealed to the one the device holds', async () => {
    await encryptedChat();
    kind({ isGroup: false, other: STRANGER });
    expect((await sendDm(socket, payload())).success).toBe(true);
    expect(sentSealed()).toBe(true);
  });

  it('said to have lost its records: nothing readable', async () => {
    await encryptedChat();
    h.post.mockImplementation(async ({ body }) => (bodies.push(body), refused(403, 'CHAT_NOT_ENCRYPTED')));
    expect((await sendDm(socket, payload())).success).toBe(false);
    expect(sentSealed()).toBe(true);
  });

  it('the setting said off by the key route: nothing readable', async () => {
    const { a } = await encryptedChat();
    h.post.mockImplementation(async ({ body }) => (bodies.push(body), refused(403, 'E2EE_OFF')));
    a.reconnected();
    expect((await sendDm(socket, payload())).success).toBe(false);
    expect(sentSealed()).toBe(true);
  });

  it('records sent in another order: nothing readable', async () => {
    const { a } = await encryptedChat();
    server.reorder = (records) => [...records, ...records];
    a.reconnected();
    await sendDm(socket, payload());
    expect(sentSealed()).toBe(true);
    expect(await file()).toBe('held');
  });
});

describe('a new device that waits for its yes', () => {
  beforeEach(async () => {
    await newDevice();
    server.records.delete(CHAT);
  });

  it('records hidden: nothing leaves', async () => {
    expect(await sendDm(socket, payload())).toMatchObject({
      success: false,
      error: { blocked: { why: 'finishing_setup' } },
    });
    expect((await readableEdit()).type).toBe('failed');
    expect(await file()).toBe('held');
    expect(h.post).not.toHaveBeenCalled();
  });

  it('records hidden and the chat said to be a group: nothing leaves', async () => {
    kind({ isGroup: true, other: OTHER_USER, others: 1 });
    expect((await sendDm(socket, payload())).success).toBe(false);
    expect((await readableEdit()).type).toBe('failed');
    expect(await file()).toBe('held');
    expect(h.post).not.toHaveBeenCalled();
    expect(emit).not.toHaveBeenCalled();
  });

  it('stays closed although the server says encryption is off', async () => {
    const second = browsers[browsers.length - 1];
    expect(await second.store.keepsChats(USER)).toBe(true);
    expect((await sendDm(socket, payload())).success).toBe(false);
  });
});

/** An honest server: a readable message into a chat with a record is refused. */
function honest() {
  const messages: { sealed: boolean; afterRecord: boolean }[] = [];
  h.post.mockImplementation(async ({ body }) => {
    const on = (server.records.get(CHAT)?.length ?? 0) > 0;
    const sealed = typeof body.sealed === 'string';
    if (on && !sealed) return refused(403, 'CHAT_ENCRYPTED');
    messages.push({ sealed, afterRecord: on });
    return stored();
  });
  return messages;
}

describe('the other person turns encryption on while a message is on its way', () => {
  it.each(['me', 'lists', 'records', 'the post'])('at %s: exactly one message, none readable after the record', async (step) => {
    const theirs = tab(browser(), server.signIn(OTHER_USER), OTHER_USER);
    await until(theirs, listed);
    const a = tab(browser(), server.signIn());
    await until(a, listed);
    h.engine = a;
    const messages = honest();
    let flipped = false;
    const flip = async () => {
      if (flipped) return;
      flipped = true;
      server.after.clear();
      await theirs.setEncryption(CHAT, USER, true);
      await until(theirs, (s) => s.chats[CHAT]?.mode === 'encrypted' && s.chats[CHAT].turning === null);
    };
    if (step === 'the post') {
      const post = h.post.getMockImplementation()!;
      h.post.mockImplementationOnce(async (call) => (await flip(), post(call)));
    } else {
      server.after.set(step, flip);
      if (step !== 'records') a.nudge();
      a.reconnected();
    }
    // What was typed is compared by the flags here: it may rightly be stored before the record
    const result = await sendDm(socket, { ...payload(), spans: [{ type: SpanType.PLAINTEXT, text: 'melon' }] });
    expect(flipped).toBe(true);
    expect(messages.filter((one) => !one.sealed && one.afterRecord)).toEqual([]);
    expect(messages.length).toBe(result.success ? 1 : 0);
    expect(result.success).toBe(true);
  });
});
