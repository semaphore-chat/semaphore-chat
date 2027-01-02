// @vitest-environment node
import { afterAll, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { e2ee } from '@semaphore-chat/shared';
import {
  clearOpened,
  configureOpener,
  isRemovedDevice,
  openMessages,
  OPEN_WAIT_MS,
  subscribeOpenedLate,
  subscribeRemovedDevices,
} from '../../../e2ee/chat/opener';
import { refOf, sealedFileId } from '../../../e2ee/chat/files';
import { openKeyOf } from '../../../e2ee/chat/keyCache';
import { load as loadState } from '../../../e2ee/rules';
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
    expect(theirs.sealedState).toMatchObject({ state: 'open', keyRef: key.ref, revision: 0 });
    expect(theirs.sealedState!.device).toBe(e2ee.bytesToUuid(key.writer.deviceId));
    expect(theirs.sealed).toBeDefined();
    expect(world.deps.headers.mock.calls).toEqual(
      expect.arrayContaining([[CHAT, OTHER_USER, [world.keys.get(key.ref)!.header], false]]),
    );
    await open(await world.row(key, 'again'));
    expect(world.deps.headers).toHaveBeenCalledTimes(2);
  });

  it('tells a header it can’t check yet each time its key is asked for', async () => {
    const other = await world.makeKey();
    const row = await world.row(other, 'x');
    const loaded = await world.deps.load(USER);
    if (loaded.kind !== 'ok') throw new Error(loaded.kind);
    // A browser that has no list of the writer yet
    const lists = Object.fromEntries(Object.entries(loaded.record.lists ?? {}).filter(([user]) => user !== OTHER_USER));
    configureOpener({ load: async () => ({ ...loaded, record: { ...loaded.record, lists } }) });
    const header = [CHAT, OTHER_USER, [world.keys.get(other.ref)!.header], true];
    expect(state((await open(row))[0])).toBe('waiting');
    expect(state((await open(row))[0])).toBe('waiting');
    expect(world.deps.headers.mock.calls).toEqual([header, header]);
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

  it('shows the files its content names, keeps their refs on the row, and forgets them once removed', async () => {
    const named = {
      id: '55555555-5555-4555-8555-555555555555',
      key: e2ee.bytesToBase64Url(new Uint8Array(32)),
      hash: e2ee.bytesToBase64Url(new Uint8Array(32)),
      name: 'notes.pdf',
      mime: 'application/pdf',
      size: 12,
    };
    const sealed = await world.row(key, 'see this', { files: [named] });
    const [row] = await open(sealed);
    const id = sealedFileId(row.id, named.id);
    expect(row.attachments).toEqual([expect.objectContaining({ id, filename: 'notes.pdf', size: 12 })]);
    expect(row.sealedFiles).toEqual([named]);
    expect(refOf(id)).toEqual(named);
    await open({ ...sealed, sealed: undefined, deletedAt: new Date().toISOString() });
    expect(refOf(id)).toBeUndefined();
    await open(sealed);
    expect(refOf(id)).toEqual(named);
    // Sign-out
    clearOpened();
    expect(refOf(id)).toBeUndefined();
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
    // The request and the one more
    world.deps.keys.mockResolvedValueOnce(null).mockResolvedValueOnce(null);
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

  const quote = (id: string) => ({
    id,
    authorId: USER,
    spans: [{ type: 'PLAINTEXT' as never, text: 'words of the server' }],
    sentAt: new Date().toISOString(),
    deletedAt: null,
    webhook: null,
  });

  it('takes a quote from the sealed content alone: the id, and no words or author of the server', async () => {
    const quoted = crypto.randomUUID();
    const [same, otherId, unnamed, none] = await open(
      await world.row(key, 'a', { replyToId: quoted, replyTo: quote(quoted), replyInside: quoted }),
      await world.row(key, 'b', { replyToId: quoted, replyTo: quote('other'), replyInside: quoted }),
      await world.row(key, 'c', { replyToId: null, replyTo: quote('q') }),
      await world.row(key, 'd', { replyToId: quoted, replyTo: quote(quoted) }),
    );
    for (const row of [same, otherId]) {
      expect(row.replyTo).toMatchObject({ id: quoted, authorId: null, spans: [] });
      expect(row.replyToId).toBe(quoted);
    }
    for (const row of [unnamed, none]) expect([row.replyTo, row.replyToId]).toEqual([null, null]);
  });

  it('shows no file, preview, webhook or channel that only the server names', async () => {
    const extra = {
      attachments: [{ id: 'f', filename: 'x.png' }] as never,
      pendingAttachments: 2,
      linkPreviews: [{ url: 'https://example.org' }],
      webhook: { id: 'w', name: 'Someone' },
    };
    const sealedKey = world.keys.get(key.ref)!;
    world.keys.set(key.ref, { ...sealedKey, seals: [] });
    const [waiting] = await open(await world.row(key, 'x', extra));
    world.keys.set(key.ref, sealedKey);
    useWorld(world);
    const [shown] = await open(await world.row(key, 'x', extra));
    for (const row of [waiting, shown]) {
      expect(row).toMatchObject({ attachments: [], pendingAttachments: 0, linkPreviews: null, webhook: null });
    }
    expect([waiting.sealedState?.state, shown.sealedState?.state]).toEqual(['waiting', 'open']);
  });

  it('gives a readable row of a message opened before as it was opened', async () => {
    const row = await world.row(key, 'true words');
    await open(row);
    const forged = { ...row, sealed: undefined, revision: undefined, authorId: USER };
    const [again] = await open({ ...forged, spans: [{ type: 'PLAINTEXT' as never, text: 'forged' }] });
    expect([textOf(again), again.authorId, again.sealedState?.state]).toEqual(['true words', OTHER_USER, 'open']);
    // Another chat's page is not given it
    const readable = createMessage({ id: row.id, directMessageGroupId: CHAT_2, channelId: null });
    await expect(openMessages(CHAT_2, [readable])).resolves.toEqual([readable]);
    // A removed one keeps no text
    await open({ ...forged, spans: [], deletedAt: new Date().toISOString() });
    expect(openedOf(row.id)).toBeUndefined();
  });

  it('opens with a key that opened before, whatever was counted for it', async () => {
    await open(await world.row(key, 'first'));
    world.deps.load.mockImplementation(async (user) => {
      const loaded = await world.mine.store.load(user);
      if (loaded.kind !== 'ok') return loaded;
      const stored = JSON.parse(loaded.record.state);
      stored.own.bad_seals[key.ref] = 4;
      const read = loadState(stored) as never as { state?: typeof loaded.state };
      return { ...loaded, state: read.state ?? (read as never) };
    });
    const [after] = await open(await world.row(key, 'second'));
    world.deps.load.mockImplementation((user) => world.mine.store.load(user));
    expect([after.sealedState?.state, textOf(after)]).toEqual(['open', 'second']);
  });

  it('keeps no key that was opened after sign-out', async () => {
    let answer!: () => void;
    const held = new Promise<void>((resolve) => (answer = resolve));
    const keys = world.deps.keys.getMockImplementation()!;
    world.deps.keys.mockImplementationOnce(async (refs) => {
      await held;
      return keys(refs);
    });
    const opening = open(await world.row(key, 'x'));
    await vi.waitFor(() => expect(world.deps.keys).toHaveBeenCalled());
    clearOpened();
    answer();
    await opening;
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(openKeyOf(key.ref)).toBeUndefined();
  });

  it('reads the record again after a read that failed', async () => {
    configureOpener({ saves: () => 5 });
    world.deps.load.mockRejectedValueOnce(new Error('store'));
    const row = await world.row(key, 'x');
    expect((await open(row))[0].sealedState?.state).toBe('waiting');
    expect(textOf((await open(row))[0])).toBe('x');
  });

  it('refuses a header the server gives under another ref, and keeps nothing under it', async () => {
    const other = await world.makeKey();
    const stored = world.keys.get(other.ref)!;
    world.keys.set(other.ref, { ...world.keys.get(key.ref)!, ref: other.ref });
    const [row] = await open(await world.row(other, 'x'));
    world.keys.set(other.ref, stored);
    expect(row.sealedState?.state).toBe('damaged');
    expect(openKeyOf(other.ref)).toBeUndefined();
    expect(world.deps.headers).not.toHaveBeenCalled();
  });

  it('reports no seal of an older device of mine', async () => {
    const k = await world.makeKey();
    const stored = world.keys.get(k.ref)!;
    const bytes = e2ee.base64UrlToBytes(stored.seals[0].sealed)!;
    bytes[bytes.length - 1] ^= 1;
    world.keys.set(k.ref, { ...stored, seals: [{ ...stored.seals[0], sealed: e2ee.bytesToBase64Url(bytes) }] });
    world.deps.load.mockImplementation(async (user) => {
      const mine = await world.mine.store.load(user);
      const other = await world.theirs.store.load(OTHER_USER);
      if (mine.kind !== 'ok' || other.kind !== 'ok') throw new Error('x');
      // The pair the seal is for is an older one here
      return { ...mine, keys: other.keys, record: { ...mine.record, oldKeys: [mine.record.keys!] } };
    });
    const [row] = await open(await world.row(k, 'x'));
    world.deps.load.mockImplementation((user) => world.mine.store.load(user));
    expect(row.sealedState?.state).toBe('waiting');
    expect(world.deps.badSeal).not.toHaveBeenCalled();
  });

  it('asks once more for keys when a request fails', async () => {
    world.deps.keys.mockRejectedValueOnce(new Error('429'));
    const [row] = await open(await world.row(key, 'x'));
    expect(textOf(row)).toBe('x');
    expect(world.deps.keys).toHaveBeenCalledTimes(2);
  }, 10_000);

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

  it('marks every message of a device once a list removes it, also one opened before', async () => {
    const earlier = await world.row(key, 'earlier');
    const [first] = await open(earlier);
    expect(isRemovedDevice(OTHER_USER, first.sealedState!.device)).toBe(false);
    const marks = vi.fn();
    const unsubscribe = subscribeRemovedDevices(marks);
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
    world.deps.load.mockImplementation(async (user) => {
      const loaded = await world.mine.store.load(user);
      if (loaded.kind !== 'ok') return loaded;
      const stored = { generation: next.generation, entries: e2ee.bytesToBase64Url(next.bytes) };
      return { ...loaded, record: { ...loaded.record, lists: { ...loaded.record.lists, [OTHER_USER]: [stored] } } };
    });
    const [shown] = await open(await world.row(key, 'x'));
    const [again] = await open(earlier);
    for (const row of [shown, again]) {
      expect(row.sealedState?.state).toBe('open');
      expect(isRemovedDevice(OTHER_USER, row.sealedState!.device)).toBe(true);
    }
    expect(marks).toHaveBeenCalledTimes(1);
    clearOpened();
    expect(isRemovedDevice(OTHER_USER, shown.sealedState!.device)).toBe(false);
    unsubscribe();
    world.deps.load.mockImplementation((user) => world.mine.store.load(user));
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
