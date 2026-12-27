// @vitest-environment node
import { afterAll, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { e2ee } from '@semaphore-chat/shared';
import { clearOpened, configureOpener, openMessages, OPEN_WAIT_MS, subscribeOpenedLate } from '../../../e2ee/chat/opener';
import { openedOf } from '../../../e2ee/chat/openedStore';
import { SEALED_STAND_IN } from '../../../e2ee/chat/rows';
import { logger } from '../../../utils/logger';
import { writeEntry } from '../../../e2ee/crypto';
import type { Message } from '../../../types/message.type';
import { createMessage } from '../../test-utils';
import { CHAT, CHAT_2, makeWorld, OTHER_USER, textOf, USER, useWorld, type Key, type World } from './sealedFixture';

let world: World;
let key: Key;

beforeAll(async () => {
  world = await makeWorld();
  useWorld(world);
  key = await world.makeKey();
});
afterAll(() => world.close());
beforeEach(() => useWorld(world));

const open = async (...rows: Message[]) => openMessages(CHAT, rows);
const state = (row: Message) => row.sealedState?.state;

describe('opening', () => {
  it('opens a message of the other person and one of mine, and tells the leading tab the header once', async () => {
    const own = await world.makeKey(USER);
    const [theirs, mine] = await open(await world.row(key, 'hello'), await world.row(own, 'me too'));
    expect([textOf(theirs), textOf(mine)]).toEqual(['hello', 'me too']);
    expect(theirs.sealedState).toMatchObject({ state: 'open', keyRef: key.ref, revision: 0, removedDevice: false });
    expect(theirs.sealedState!.device).toBe(e2ee.bytesToUuid(key.writer.deviceId));
    expect(theirs.sealed).toBeDefined();
    expect(world.deps.headers.mock.calls).toEqual(
      expect.arrayContaining([[CHAT, OTHER_USER, [world.keys.get(key.ref)!.header]]]),
    );
    await open(await world.row(key, 'again'));
    expect(world.deps.headers).toHaveBeenCalledTimes(2);
  });

  it('asks once for the keys of a page of 50 under 3 keys, and shares a request under way', async () => {
    const keys = [key, await world.makeKey(), await world.makeKey(USER)];
    const rows = await Promise.all(Array.from({ length: 50 }, (_, n) => world.row(keys[n % 3], `m${n}`)));
    const [first, second] = await Promise.all([openMessages(CHAT, rows), openMessages(CHAT, rows.slice(0, 3))]);
    expect(first.map(textOf)).toEqual(rows.map((_, n) => `m${n}`));
    expect(second.map(textOf)).toEqual(['m0', 'm1', 'm2']);
    expect(world.deps.keys).toHaveBeenCalledTimes(1);
    expect(world.deps.keys.mock.calls[0][0]).toHaveLength(3);
  });

  it('gives back readable rows as they are, without reading anything', async () => {
    const rows = [createMessage({ directMessageGroupId: CHAT, channelId: null })];
    await expect(openMessages(CHAT, rows)).resolves.toBe(rows);
    expect(world.deps.load).not.toHaveBeenCalled();
  });

  it.each([
    ['another message id', async () => ({ ...(await world.row(key, 'x')), id: crypto.randomUUID() })],
    ['another author', async () => ({ ...(await world.row(key, 'x')), authorId: USER })],
    ['another revision', async () => ({ ...(await world.row(key, 'x')), revision: 4 })],
    ['bytes that are none', async () => ({ ...(await world.row(key, 'x')), sealed: '!!' })],
    [
      'bytes changed on the way',
      async () => {
        const row = await world.row(key, 'x');
        const bytes = e2ee.base64UrlToBytes(row.sealed!)!;
        bytes[bytes.length - 1] ^= 1;
        return { ...row, sealed: e2ee.bytesToBase64Url(bytes) };
      },
    ],
  ])('shows %s as damaged, with no text, and opens the rest of the page', async (_name, make) => {
    const [bad, good] = await open(await make(), await world.row(key, 'fine'));
    expect(state(bad)).toBe('damaged');
    expect(bad.spans).toEqual([]);
    expect(textOf(good)).toBe('fine');
  });

  it('shows a message of another chat as damaged', async () => {
    const row = await world.row(key, 'x');
    const [shown] = await openMessages(CHAT_2, [{ ...row, directMessageGroupId: CHAT_2 }]);
    expect(state(shown)).toBe('damaged');
    expect(shown.spans).toEqual([]);
  });

  it('shows a newer format as too new', async () => {
    const row = await world.row(key, 'x');
    const bytes = e2ee.base64UrlToBytes(row.sealed!)!;
    bytes[0] = 9;
    const [shown] = await open({ ...row, sealed: e2ee.bytesToBase64Url(bytes) });
    expect(state(shown)).toBe('too_new');
  });

  /** A key whose seal is bad, and a report of it that fails: the opening of its rows throws. */
  async function breaking() {
    const other = await world.makeKey();
    const stored = world.keys.get(other.ref)!;
    const bytes = e2ee.base64UrlToBytes(stored.seals[0].sealed)!;
    bytes[bytes.length - 1] ^= 1;
    world.keys.set(other.ref, { ...stored, seals: [{ ...stored.seals[0], sealed: e2ee.bytesToBase64Url(bytes) }] });
    world.deps.badSeal.mockImplementationOnce(() => {
      throw new Error('broken');
    });
    return other;
  }

  it('keeps a page whole when a row makes the opening itself fail', async () => {
    const bad = await breaking();
    const [first, second] = await open(await world.row(bad, 'x'), await world.row(key, 'fine'));
    expect(first).toMatchObject({ spans: [], sealedState: { state: 'waiting' } });
    expect(textOf(second)).toBe('fine');
  });

  it('waits for a seal that is missing, and reports one that does not open only once', async () => {
    const other = await world.makeKey();
    const stored = world.keys.get(other.ref)!;
    world.keys.set(other.ref, { ...stored, seals: [] });
    const row = await world.row(other, 'x');
    expect(state((await open(row))[0])).toBe('waiting');
    expect(world.deps.badSeal).not.toHaveBeenCalled();

    const bytes = e2ee.base64UrlToBytes(stored.seals[0].sealed)!;
    bytes[bytes.length - 1] ^= 1;
    const bad = e2ee.bytesToBase64Url(bytes);
    world.keys.set(other.ref, { ...stored, seals: [{ device: stored.seals[0].device, sealed: bad }] });
    expect(state((await open(row))[0])).toBe('waiting');
    expect(state((await open(row))[0])).toBe('waiting');
    expect(world.deps.badSeal.mock.calls).toEqual([[other.ref, bad]]);

    // A seal made again is tried again
    world.keys.set(other.ref, stored);
    expect(textOf((await open(row))[0])).toBe('x');
  });

  it('waits while this browser has no record, and while the server does not answer', async () => {
    configureOpener({ load: async () => ({ kind: 'none' }) });
    const row = await world.row(key, 'x');
    expect(state((await open(row))[0])).toBe('waiting');
    useWorld(world);
    world.deps.keys.mockResolvedValueOnce(null);
    expect(state((await open(row))[0])).toBe('waiting');
    expect(textOf((await open(row))[0])).toBe('x');
  });

  it('opens nothing when the chat is held with someone else than the DM names', async () => {
    configureOpener({ member: async () => '55555555-5555-4555-8555-555555555555' });
    const [shown] = await open(await world.row(key, 'x'));
    expect(state(shown)).toBe('waiting');
    expect(shown.spans).toEqual([]);
    expect(world.deps.headers).not.toHaveBeenCalled();
  });

  it('keeps the newer revision when the server shows an older one again', async () => {
    const old = await world.row(key, 'first');
    const edited = await world.row(key, 'second', { id: old.id, revision: 1 });
    await open(edited);
    const [shown] = await open(old);
    expect(textOf(shown)).toBe('second');
    expect(shown.revision).toBe(1);
    expect(shown.sealed).toBe(edited.sealed);
  });

  it('shows a quote only where the sealed content and the server name the same message', async () => {
    const quoted = crypto.randomUUID();
    const preview = {
      id: quoted,
      authorId: USER,
      spans: [{ type: 'PLAINTEXT' as never, text: SEALED_STAND_IN }],
      sentAt: new Date().toISOString(),
      deletedAt: null,
      webhook: null,
    };
    const over = { replyToId: quoted, replyTo: preview };
    const [same, other, none] = await open(
      await world.row(key, 'a', { ...over, replyInside: quoted }),
      await world.row(key, 'b', { ...over, replyInside: crypto.randomUUID() }),
      await world.row(key, 'c', over),
    );
    expect(same.replyTo).toMatchObject({ id: quoted, spans: [] });
    expect(other.replyTo).toBeNull();
    expect(none.replyTo).toBeNull();
  });

  it('never leaves the stand-in text on a row, also on a removed one and in a quote by a readable one', async () => {
    const stand = [{ type: 'PLAINTEXT' as never, text: SEALED_STAND_IN }];
    const rows = await open(
      createMessage({ directMessageGroupId: CHAT, channelId: null, deletedAt: new Date().toISOString(), spans: stand }),
      createMessage({
        directMessageGroupId: CHAT,
        channelId: null,
        replyTo: { id: 'q', authorId: USER, spans: stand, sentAt: '', deletedAt: null, webhook: null },
      }),
      await world.row(key, 'x', { id: crypto.randomUUID(), authorId: USER }),
    );
    expect(JSON.stringify(rows)).not.toContain(SEALED_STAND_IN);
  });

  it('marks a message of a device that has since been removed', async () => {
    const list = world.server.newest(OTHER_USER)!;
    const writer = key.writer;
    const theirs = await world.theirs.store.load(OTHER_USER);
    if (theirs.kind !== 'ok') throw new Error(theirs.kind);
    const entry = await writeEntry(writer, {
      kind: 'remove',
      user: list.user,
      generation: list.generation,
      number: list.head.number + 1,
      previous: list.head.hash,
      subject: { sign: writer.public, seal: theirs.keys!.seal.public, role: 1 },
    });
    const next = await e2ee.continueList(list, entry);
    if ('outcome' in next) throw new Error(next.reason);
    world.deps.load.mockImplementationOnce(async (user) => {
      const loaded = await world.mine.store.load(user);
      if (loaded.kind !== 'ok') return loaded;
      const stored = { generation: next.generation, entries: e2ee.bytesToBase64Url(next.bytes) };
      return { ...loaded, record: { ...loaded.record, lists: { ...loaded.record.lists, [OTHER_USER]: [stored] } } };
    });
    const [shown] = await open(await world.row(key, 'x'));
    expect(shown.sealedState).toMatchObject({ state: 'open', removedDevice: true });
  });

  it('puts no opened text into a log or into storage', async () => {
    const calls: unknown[][] = [];
    for (const name of ['dev', 'warn', 'error'] as const) {
      vi.spyOn(logger, name).mockImplementation((...args: unknown[]) => void calls.push(args));
    }
    const consoles = (['log', 'warn', 'error', 'debug', 'info'] as const).map((name) =>
      vi.spyOn(console, name).mockImplementation((...args: unknown[]) => void calls.push(args)),
    );
    const secret = 'the very secret words';
    const bad = await breaking();
    await open(
      await world.row(key, secret),
      { ...(await world.row(key, secret)), authorId: USER },
      await world.row(bad, secret),
    );
    const record = JSON.stringify(await world.mine.record());
    expect(calls.length).toBeGreaterThan(0);
    expect(JSON.stringify(calls)).not.toContain(secret);
    expect(record).not.toContain(secret);
    for (const spy of consoles) spy.mockRestore();
    vi.restoreAllMocks();
  });
});

describe('the wait', () => {
  it('goes on with a waiting row after 1.5 s, and sends the opened one afterwards', async () => {
    let answer!: () => void;
    const held = new Promise<void>((resolve) => (answer = resolve));
    const keys = world.deps.keys.getMockImplementation()!;
    world.deps.keys.mockImplementationOnce(async (refs) => {
      await held;
      return keys(refs);
    });
    const late: Message[] = [];
    const stop = subscribeOpenedLate((_dm, rows) => late.push(...rows));
    const started = Date.now();
    const [shown] = await open(await world.row(key, 'slow'));
    expect(Date.now() - started).toBeGreaterThanOrEqual(OPEN_WAIT_MS - 50);
    expect(state(shown)).toBe('waiting');
    expect(shown.spans).toEqual([]);
    answer();
    await vi.waitFor(() => expect(late.map(textOf)).toEqual(['slow']));
    stop();
  });

  it('writes and keeps nothing for an opening that sign-out overtakes', async () => {
    let answer!: () => void;
    const held = new Promise<void>((resolve) => (answer = resolve));
    const keys = world.deps.keys.getMockImplementation()!;
    let asked = false;
    world.deps.keys.mockImplementationOnce(async (refs) => {
      asked = true;
      await held;
      return keys(refs);
    });
    const late = vi.fn();
    const stop = subscribeOpenedLate(late);
    const row = await world.row(key, 'gone');
    const under = open(row);
    await vi.waitFor(() => expect(asked).toBe(true));
    clearOpened();
    answer();
    const [shown] = await under;
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(shown.spans).toEqual([]);
    expect(late).not.toHaveBeenCalled();
    expect(openedOf(row.id)).toBeUndefined();
    expect(world.deps.headers).not.toHaveBeenCalled();
    stop();
  });

  it('drops what it held at sign-out', async () => {
    const row = await world.row(key, 'x');
    await open(row);
    expect(openedOf(row.id)).toBeDefined();
    clearOpened();
    expect(openedOf(row.id)).toBeUndefined();
    await open(row);
    expect(world.deps.keys).toHaveBeenCalledTimes(2);
  });
});
