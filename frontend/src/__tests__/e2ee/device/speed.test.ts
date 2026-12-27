// @vitest-environment node
/**
 * What one tap costs with much stored: 100 chats and the lists of 200 people.
 * Measured by hand, not in CI: `E2EE_SPEED=1`.
 */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { e2ee } from '@semaphore-chat/shared';
import { generateDeviceKeys, signConsent, writeEntry, writeFirstEntry } from '../../../e2ee/crypto';
import { Browser, FakeServer, listed, until, USER } from './fakes';

// The send's request answers at once: what is left is the device's own work
vi.mock('../../../api-client/sdk.gen', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  messagesControllerCreateDirectMessage: async () => ({ data: { id: 'row' }, response: new Response(null, { status: 201 }) }),
}));
vi.mock('../../../utils/tokenService', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  getAccessTokenUserId: () => '11111111-1111-4111-8111-111111111111',
}));

const uid = (id: string) => e2ee.uuidToBytes(id) as e2ee.UserId;
const id = (kind: string, n: number) => `${kind}-4666-8666-${String(n).padStart(12, '0')}`;
const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

/** A list of `user` with `entries` entries: devices added and removed again. */
async function listOf(user: string, entries: number) {
  const first = await generateDeviceKeys();
  let bytes = await writeFirstEntry(first.keys.sign, uid(user), 1, first.keys.seal.public);
  let list = (await e2ee.readList(uid(user), bytes)) as e2ee.DeviceList;
  let added: { sign: e2ee.SignKey; seal: e2ee.SealKey } | null = null;
  while (list.entries.length < entries) {
    const base = { user: uid(user), generation: 1, number: list.head.number + 1, previous: list.head.hash };
    if (added) {
      bytes = await writeEntry(first.keys.sign, { ...base, kind: 'remove', subject: { ...added, role: 1 } });
      added = null;
    } else {
      const made = await generateDeviceKeys();
      added = { sign: made.keys.sign.public, seal: made.keys.seal.public };
      const consent = await signConsent(made.keys.sign, uid(user), list.identity, 1, added.seal);
      bytes = await writeEntry(first.keys.sign, { ...base, kind: 'add', subject: { ...added, role: 1 }, consent });
    }
    const next = await e2ee.continueList(list, bytes);
    if ('outcome' in next) throw new Error(next.reason);
    list = next;
  }
  return list;
}

const browsers: Browser[] = [];
afterEach(async () => {
  await Promise.all(browsers.splice(0).map((browser) => browser.close()));
});

describe('speed', () => {
  it.runIf(import.meta.env.E2EE_SPEED)('one tap with 100 chats and 200 people of 20 entries', async () => {
    const server = new FakeServer();
    const browser = new Browser(server);
    browsers.push(browser);
    const a = browser.tab(server.signIn());
    await until(a, listed);
    const chats = Array.from({ length: 100 }, (_, i) => [id('66666666-6666', i), id('77777777-7777', i)]);
    for (let i = 0; i < 200; i++) server.lists.set(id('77777777-7777', i), [await listOf(id('77777777-7777', i), 20)]);
    for (const [chat, user] of chats) {
      server.dm(chat, USER, user);
      a.openChat(chat, user);
      expect(await a.setEncryption(chat, user, true)).toEqual({ type: 'none' });
    }
    const end = Date.now() + 300_000;
    while (Object.values(a.getSnapshot().chats).filter((c) => c.mode === 'encrypted').length < 100) {
      if (Date.now() > end) throw new Error('slow');
      await wait(20);
    }
    await wait(100);
    const inner = a as unknown as { host: { readPerson(user: string): Promise<boolean> } };
    for (let i = 100; i < 200; i++) await inner.host.readPerson(id('77777777-7777', i));
    await wait(200);
    const times: number[] = [];
    for (let i = 0; i < 40; i++) {
      const from = performance.now();
      await a.cancelTurn(chats[i % 100][0], chats[i % 100][1]);
      times.push(performance.now() - from);
      await wait(20);
    }
    times.sort((x, y) => x - y);
    // A readable send: three saves (the write, the gate's answer, done)
    const plain = id('66666666-6666', 500);
    const friend = id('77777777-7777', 0);
    server.dm(plain, USER, friend);
    const sends: number[] = [];
    for (let i = 0; i < 40; i++) {
      const from = performance.now();
      const answer = await a.send({
        chat: plain, with: friend, id: id('99999999-9999', i), spans: [], replyToId: null,
        pendingAttachments: 0, seen: { encrypted: false, restarts: {} }, retry: false, edit: null,
      });
      expect(answer?.type).toBe('sent');
      sends.push(performance.now() - from);
      await wait(20);
    }
    sends.sort((x, y) => x - y);
    console.warn(`speed: readable send median ${sends[20].toFixed(2)} ms, min ${sends[0].toFixed(2)} ms, max ${sends[39].toFixed(2)} ms`);
    const record = (await browser.record())!;
    console.warn(
      `speed: tap median ${times[20].toFixed(2)} ms, min ${times[0].toFixed(2)} ms; state ${Math.round(record.state.length / 1024)} KB, lists ${Math.round(JSON.stringify(record.lists).length / 1024)} KB, people ${Object.keys(record.lists!).length}`,
    );
  }, 600_000);
});
