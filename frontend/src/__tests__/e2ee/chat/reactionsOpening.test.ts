// @vitest-environment node
/** Sealed reaction sets as rows and live events bring them: what is taken, what shows, and what a later one changes. */
import { afterAll, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { QueryClient, type InfiniteData } from '@tanstack/react-query';
import { e2ee } from '@semaphore-chat/shared';
import { sealMessage } from '../../../e2ee/crypto';
import { clearOpened, openMessages } from '../../../e2ee/chat/opener';
import { bindOpening, retryWaiting } from '../../../e2ee/chat/live';
import { startResync } from '../../../socket-hub/messageSync';
import { applyChange, mergeSets, needsSets, shownReactions, withPending, withoutPending } from '../../../e2ee/chat/reactions';
import { handleSealedReactionChanged } from '../../../socket-hub/handlers/messageHandlers';
import { mergeRow } from '../../../e2ee/chat/rows';
import { messageQueryKeyForContext } from '../../../utils/messageQueryKeys';
import type { Message } from '../../../types/message.type';
import { createMessage } from '../../test-utils';
import { messagesControllerFindAllForGroup } from '../../../api-client/sdk.gen';
import { fetchMessagesPage } from '../../../utils/messagePages';
import { CHAT, CHAT_2, makeWorld, OTHER_USER, useWorld, USER, type Key, type World } from './sealedFixture';

vi.mock('../../../api-client/sdk.gen', async (importOriginal) => ({
  ...(await importOriginal<object>()),
  messagesControllerFindAllForGroup: vi.fn(),
}));

const MESSAGE = '99999999-9999-4999-8999-999999999999';
const ELSE = '88888888-8888-4888-8888-888888888888';
const STRANGER = '77777777-7777-4777-8777-777777777777';

let world: World;
let mine: Key;
let theirs: Key;
let client: QueryClient;
const listKey = messageQueryKeyForContext({ directMessageGroupId: CHAT })!;

beforeAll(async () => {
  world = await makeWorld();
  useWorld(world);
  mine = await world.makeKey(USER);
  theirs = await world.makeKey();
});
afterAll(() => world.close());
beforeEach(() => {
  useWorld(world);
  client = new QueryClient();
});

async function set(key: Key, emoji: string[], revision = 0, message = MESSAGE, userId = key.author) {
  const sealed = await sealMessage(key.writer, key.header, key.key, e2ee.uuidToBytes(message) as e2ee.MessageId, revision, {
    kind: 'reactions',
    emoji,
  });
  if (!sealed.ok) throw new Error(sealed.error);
  return { userId, sealed: e2ee.bytesToBase64Url(sealed.value), revision };
}

const row = (sealedReactions: Message['sealedReactions'], over: Partial<Message> = {}) =>
  createMessage({ id: MESSAGE, channelId: null, directMessageGroupId: CHAT, sealedReactions, ...over });
const open = async (message: Message, chat = CHAT) => (await openMessages(chat, [message]))[0];
const shown = (message: Message) => shownReactions(message).map((one) => `${one.emoji}:${one.userIds.join('+')}`);

const load = (message: Message) => client.setQueryData(listKey, { pages: [{ messages: [message] }], pageParams: [''] });
const held = () => client.getQueryData<InfiniteData<{ messages: Message[] }>>(listKey)!.pages[0].messages[0];
const event = (reaction: { userId: string; sealed: string; revision: number }, messageId = MESSAGE) =>
  handleSealedReactionChanged({ messageId, directMessageGroupId: CHAT, ...reaction }, client);

describe('a row’s sealed sets', () => {
  it('opens both people’s, beside the readable ones of a readable message', async () => {
    const message = row([await set(mine, ['👍', '🎉']), await set(theirs, ['👍'])], {
      reactions: [{ emoji: '👍', userIds: [OTHER_USER] }],
    });
    const opened = await open(message);
    expect(shown(opened)).toEqual([`👍:${OTHER_USER}+${USER}`, `🎉:${USER}`]);
    // The readable ones stay as the server sent them
    expect(opened.reactions).toEqual(message.reactions);
    expect(opened.spans).toEqual(message.spans);
  });

  it.each<[string, () => Promise<NonNullable<Message['sealedReactions']>[number]>]>([
    ['said to be a third person’s', () => set(theirs, ['👍'], 0, MESSAGE, STRANGER)],
    ['shown as mine but written by the other', () => set(theirs, ['👍'], 0, MESSAGE, USER)],
    ['made for another message', () => set(theirs, ['👍'], 0, ELSE)],
    ['said to be at another revision', async () => ({ ...(await set(theirs, ['👍'], 1)), revision: 2 })],
    [
      'damaged',
      async () => {
        const one = await set(theirs, ['👍']);
        const bytes = e2ee.base64UrlToBytes(one.sealed)!;
        bytes[bytes.length - 1] ^= 1;
        return { ...one, sealed: e2ee.bytesToBase64Url(bytes) };
      },
    ],
  ])('shows nothing for one %s', async (_name, make) => {
    const opened = await open(row([await make()]));
    expect(shownReactions(opened)).toEqual([]);
    expect(opened.openedReactions?.[0].state).toBe('damaged');
  });

  it('shows nothing for one brought to another chat', async () => {
    const opened = await open(row([await set(theirs, ['👍'])], { directMessageGroupId: CHAT_2 }), CHAT_2);
    expect(shownReactions(opened)).toEqual([]);
  });

  it('is tried again where its key had not come', async () => {
    const stop = bindOpening(client);
    useWorld(world);
    world.deps.keys.mockResolvedValueOnce([]);
    const waiting = await open(row([await set(theirs, ['👍'])]));
    expect(waiting.openedReactions?.[0].state).toBe('waiting');
    load(waiting);
    await retryWaiting();
    await vi.waitFor(() => expect(shown(held())).toEqual([`👍:${OTHER_USER}`]));
    stop();
  });

  it('keeps the higher revision, whatever the server answers later', async () => {
    const newer = await open(row([await set(theirs, ['🎉'], 1)]));
    const older = await open(row([await set(theirs, ['👍'], 0)]));
    // Neither read again nor put in its place
    expect(shown(older)).toEqual([`🎉:${OTHER_USER}`]);
    expect(shown(mergeRow(newer, row([await set(theirs, ['👍'], 0)])))).toEqual([`🎉:${OTHER_USER}`]);
    // A page read after a reconnect that has none of it takes nothing away
    expect(shown(mergeRow(newer, row(undefined)))).toEqual([`🎉:${OTHER_USER}`]);
  });

  it('is gone from a removed message', async () => {
    const opened = await open(row([await set(theirs, ['👍'])]));
    const removed = mergeRow(opened, row(undefined, { deletedAt: '2026-12-31T00:00:00Z' }));
    expect(removed.openedReactions).toBeUndefined();
  });
});

describe('after a reconnect', () => {
  it('a page read again brings the sets opened, and keeps the higher of what is held', async () => {
    const opened = await open(row([await set(theirs, ['🎉'], 1), await set(mine, ['👍'])]));
    vi.mocked(messagesControllerFindAllForGroup).mockResolvedValue({
      data: { messages: [row([await set(theirs, ['👍'], 0), await set(mine, ['❤️'], 1)])] },
    } as never);
    const page = await fetchMessagesPage({ type: 'dm', id: CHAT, pageParam: '', signal: new AbortController().signal });
    // Theirs is older than the one held, mine is newer
    expect(shown(page.messages[0])).toEqual([`🎉:${OTHER_USER}`, `❤️:${USER}`]);
    expect(shown(mergeRow(opened, page.messages[0]))).toEqual([`🎉:${OTHER_USER}`, `❤️:${USER}`]);
  });
});

describe('a page read again that shows a lower revision than held', () => {
  it('takes the server’s set, and leaves what an event brought during the read', async () => {
    const held_ = await open(row([await set(theirs, ['🎉'], 3), await set(mine, ['👍'], 1)]));
    load({ ...held_, sentAt: new Date().toISOString() });
    let answer!: () => void;
    const page = { data: { messages: [row([await set(theirs, ['👍'], 1), await set(mine, ['👍'], 1)], { sentAt: held().sentAt })] } };
    vi.mocked(messagesControllerFindAllForGroup).mockReturnValueOnce(
      new Promise((resolve) => (answer = () => resolve(page as never))) as never,
    );
    startResync(client, client.getQueryCache().find({ queryKey: listKey })!);
    await event(await set(mine, ['❤️'], 2));
    answer();
    await vi.waitFor(() => expect(shown(held())).toEqual([`👍:${OTHER_USER}`, `❤️:${USER}`]));
    expect(held().sealedReactions!.map((one) => one.revision)).toEqual([1, 2]);
    // And a late event older than what was taken changes nothing
    await event(await set(theirs, ['😂'], 0));
    expect(shown(held())).toEqual([`👍:${OTHER_USER}`, `❤️:${USER}`]);
  });
});

describe('a waiting set that turns out not to open', () => {
  it.each(['damaged', 'too_new'] as const)('is marked %s and not read again at a save', async (state) => {
    const message = row(undefined, { openedReactions: [{ userId: USER, revision: 0, emoji: [], state: 'waiting' }] });
    const read = mergeSets(
      { ...message, sealedReactions: [await set(mine, ['👍'])] },
      { openedReactions: [{ userId: USER, revision: 0, emoji: [], state }] },
    );
    expect(read.openedReactions![0].state).toBe(state);
    expect(needsSets(read)).toBe(false);
  });
});

describe('a copy of a row from before a change was done', () => {
  it('does not bring the pending change back', async () => {
    const change = { id: 'p', userId: USER, emoji: '👍', add: true };
    const done = row(undefined);
    const copy = withPending(done, change);
    expect(mergeRow(done, copy).pendingReactions).toBeUndefined();
    expect(mergeRow(copy, done).pendingReactions).toEqual([change]);
  });
});

describe('SEALED_REACTION_CHANGED', () => {
  it('writes the person’s set into the loaded message, and only a higher one after it', async () => {
    load(row(undefined));
    await event(await set(theirs, ['👍']));
    expect(shown(held())).toEqual([`👍:${OTHER_USER}`]);
    await event(await set(theirs, ['🎉'], 2));
    expect(shown(held())).toEqual([`🎉:${OTHER_USER}`]);
    await event(await set(theirs, ['❤️'], 1));
    expect(shown(held())).toEqual([`🎉:${OTHER_USER}`]);
    await event(await set(theirs, [], 3));
    expect(shown(held())).toEqual([]);
  });

  it('is ignored for a message that is not in the list', async () => {
    load(row(undefined));
    const before = held();
    await event(await set(theirs, ['👍'], 0, ELSE), ELSE);
    expect(held()).toBe(before);
  });

  it('writes nothing after a sign-out', async () => {
    load(row(undefined));
    const under = event(await set(theirs, ['👍']));
    // What sign-out does to the opener
    clearOpened();
    await under;
    expect(held().openedReactions ?? []).toEqual([]);
  });
});

describe('shownReactions and applyChange', () => {
  it('is the message’s own list where there is nothing sealed or under way', () => {
    const message = row(undefined, { reactions: [{ emoji: '👍', userIds: [USER] }] });
    expect(shownReactions(message)).toBe(message.reactions);
  });

  it('lays a change under way over the rest, and takes it off again', () => {
    const message = row(undefined, { reactions: [{ emoji: '👍', userIds: [OTHER_USER] }] });
    const change = { id: 'p', userId: USER, emoji: '👍', add: true };
    const pending = withPending(withPending(message, change), change);
    expect(shown(pending)).toEqual([`👍:${OTHER_USER}+${USER}`]);
    expect(pending.pendingReactions).toHaveLength(1);
    expect(shown(mergeRow(pending, message))).toEqual(shown(pending));
    expect(shown(withoutPending(pending, 'p'))).toEqual([`👍:${OTHER_USER}`]);
  });

  it('changes nothing twice and takes no twenty-first', () => {
    expect(applyChange(['a'], 'a', true)).toBe('same');
    expect(applyChange([], 'a', false)).toBe('same');
    expect(applyChange(['a', 'b'], 'a', false)).toEqual(['b']);
    const full = Array.from({ length: e2ee.MAX_REACTIONS }, (_, i) => `${i}`);
    expect(applyChange(full, 'a', true)).toBe('full');
    expect(applyChange(full, '0', false)).toHaveLength(e2ee.MAX_REACTIONS - 1);
  });

  it('keeps an opened set while a newer one only waits', () => {
    const message = row(undefined, { openedReactions: [{ userId: USER, revision: 0, emoji: ['a'], state: 'open' }] });
    const waits = { openedReactions: [{ userId: USER, revision: 1, emoji: [], state: 'waiting' as const }] };
    expect(mergeSets(message, waits)).toBe(message);
  });
});
