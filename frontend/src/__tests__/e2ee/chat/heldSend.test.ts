// @vitest-environment node
/** A send whose files go first, through the real engine and rules: what was seen at Send decides. */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Socket } from 'socket.io-client';
import { e2ee } from '@semaphore-chat/shared';
import { createHeader } from '../../../e2ee/crypto';
import type { DeviceEngine } from '../../../e2ee/device/engine';
import { setE2eeNeed } from '../../../e2ee/device/need';
import { acceptRestarts, clearDmSends, configureDmSend, noteDmSend, sendDm } from '../../../data/chat/dmSend';
import { SpanType } from '../../../types/message.type';
import { Browser, FakeServer, listed, OTHER_USER, until, USER } from '../device/fakes';

const CHAT = '33333333-3333-4333-8333-333333333333';
const NONCE = '99999999-9999-4999-8999-999999999999';

const h = vi.hoisted(() => ({ engine: null as unknown }));
const engine = () => h.engine as DeviceEngine;
vi.mock('../../../e2ee/device', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  getE2eeSnapshot: () => engine().getSnapshot(),
  subscribeE2ee: (listener: () => void) => engine().subscribe(listener),
  e2eeSend: (request: Parameters<DeviceEngine['send']>[0]) => engine().send(request),
  e2eeOpenChat: vi.fn(),
  e2eeDrop: vi.fn(),
}));
vi.mock('../../../e2ee/chat/opener', () => ({ openMessages: async (_chat: string, rows: unknown[]) => rows }));
vi.mock('../../../api-client/sdk.gen', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  messagesControllerCreateDirectMessage: vi.fn(async ({ body }) => ({
    data: { id: 'row-1', sealed: body.sealed },
    response: new Response(null, { status: 201 }),
  })),
}));
vi.mock('../../../utils/tokenService', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  getAccessTokenUserId: () => '11111111-1111-4111-8111-111111111111',
}));

let server: FakeServer;
let browsers: Browser[];

beforeEach(() => {
  server = new FakeServer();
  server.dm(CHAT);
  browsers = [];
  clearDmSends();
  setE2eeNeed('engine');
  configureDmSend(async () => ({ isGroup: false, other: OTHER_USER }));
});
afterEach(async () => {
  server.after.clear();
  await Promise.all(browsers.map((one) => one.close()));
});

function tab(browser: Browser, session: string, user = USER): DeviceEngine {
  const api = browser.server.api(() => session);
  return browser.tab(session, {
    userId: user,
    channel: () => new BroadcastChannel(`held-${user}`),
    api: { ...api, postKey: async () => ({ ok: true, value: {} as never }) },
  });
}

/** An encrypted chat between my device and the other person's. */
async function encryptedChat() {
  const theirs = new Browser(server);
  const mine = new Browser(server);
  browsers.push(theirs, mine);
  await until(tab(theirs, server.signIn(OTHER_USER), OTHER_USER), listed);
  const session = server.signIn();
  const a = tab(mine, session);
  await until(a, listed);
  await a.setEncryption(CHAT, OTHER_USER, true);
  await until(a, (s) => s.chats[CHAT]?.mode === 'encrypted' && s.chats[CHAT].turning === null);
  h.engine = a;
  return { a, theirs, mine, session };
}

/** The other person's devices are others now, and this device took them. */
async function startOver(theirs: Browser, a: DeviceEngine) {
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
  await until(a, (s) => !!s.chats[CHAT].offers?.length);
  await a.useServerDevices(a.getSnapshot().chats[CHAT].offers![0]);
  await until(a, (s) => s.chats[CHAT].seen.restarts[OTHER_USER] === 1);
}

const key = e2ee.bytesToBase64Url(new Uint8Array(32).fill(1));
const files = [{ id: '77777777-7777-4777-8777-777777777777', key, hash: key, name: 'n', mime: 'image/png', size: 1 }];
const socket = { connected: true } as Socket;
const send = () =>
  sendDm(socket, { directMessageGroupId: CHAT, spans: [{ type: SpanType.PLAINTEXT, text: 'x' }], clientNonce: NONCE, files });

describe('a send noted at Send', () => {
  it('asks about a person who started over while the files went up, until "Send" accepts it', async () => {
    const { a, theirs } = await encryptedChat();
    noteDmSend(CHAT, NONCE);
    await startOver(theirs, a);
    const held = await send();
    expect(held).toMatchObject({ success: false, error: { blocked: { why: 'started_over', user: OTHER_USER, count: 1 } } });
    acceptRestarts(NONCE, OTHER_USER, 1);
    expect(await send()).toMatchObject({ success: true, messageId: 'row-1' });
  });

  it('goes where nothing changed since', async () => {
    await encryptedChat();
    noteDmSend(CHAT, NONCE);
    expect(await send()).toMatchObject({ success: true, messageId: 'row-1' });
  });

  it('is told by a following tab’s leader that it takes files', async () => {
    const { mine, session } = await encryptedChat();
    const follower = tab(mine, session);
    await until(follower, (s) => s.phase === 'follower' && !!s.leader);
    expect(follower.getSnapshot().leader!.sendsFiles).toBe(true);
  });
});
