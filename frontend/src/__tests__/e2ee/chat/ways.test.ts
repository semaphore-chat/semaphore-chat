// @vitest-environment node
/** Every way a message reaches the cache that this opener stands in front of. */
import { afterAll, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { InfiniteQueryObserver, QueryClient, type InfiniteData } from '@tanstack/react-query';
import {
  directMessagesControllerFindUserDmGroups,
  messagesControllerFindAllForGroup,
} from '../../../api-client/sdk.gen';
import {
  directMessagesControllerFindUserDmGroupsQueryKey,
  readReceiptsControllerGetUnreadCountsQueryKey,
  userControllerGetProfileQueryKey,
} from '../../../api-client/@tanstack/react-query.gen';
import { startResync } from '../../../socket-hub/messageSync';
import { bindOpening, newConnection, retryWaiting } from '../../../e2ee/chat/live';
import { configureOpener, openMessages, OPEN_WAIT_MS } from '../../../e2ee/chat/opener';
import { openedOf } from '../../../e2ee/chat/openedStore';
import { SEALED_STAND_IN } from '../../../e2ee/chat/rows';
import {
  handleDeleteMessage,
  handleNewMessage,
  handleReactionAdded,
  handleReactionRemoved,
  handleUpdateMessage,
} from '../../../socket-hub/handlers/messageHandlers';
import { clearSessionCaches } from '../../../utils/clearSessionCaches';
import { fetchMessagesPage } from '../../../utils/messagePages';
import { mergeResync, anchorsOf } from '../../../utils/mergeResync';
import { messageQueryKeyForContext } from '../../../utils/messageQueryKeys';
import { toDmConversation } from '../../../data/inbox';
import type { MessagesInfiniteData } from '../../../utils/messageCacheUpdaters';
import type { Message } from '../../../types/message.type';
import { createMessage } from '../../test-utils';
import { CHAT, CHAT_2, makeWorld, OTHER_USER, textOf, USER, useWorld, type Key, type World } from './sealedFixture';

vi.mock('../../../api-client/sdk.gen', async (importOriginal) => ({
  ...(await importOriginal<object>()),
  messagesControllerFindAllForGroup: vi.fn(),
  directMessagesControllerFindUserDmGroups: vi.fn(),
}));

let world: World;
let key: Key;
let client: QueryClient;
const listKey = messageQueryKeyForContext({ directMessageGroupId: CHAT })!;

beforeAll(async () => {
  world = await makeWorld();
  useWorld(world);
  key = await world.makeKey();
});
afterAll(() => world.close());
beforeEach(() => {
  useWorld(world);
  client = new QueryClient();
  client.setQueryData(listKey, { pages: [{ messages: [] }], pageParams: [''] });
});

const rows = () => client.getQueryData<InfiniteData<{ messages: Message[] }>>(listKey)!.pages[0].messages;
const arrive = (message: Message) => handleNewMessage({ message } as never, client);
const edit = (message: Message) => handleUpdateMessage({ message } as never, client);

/** The next key request is held until the returned function is called. */
function holdKeys() {
  let answer!: () => void;
  const held = new Promise<void>((resolve) => (answer = resolve));
  const keys = world.deps.keys.getMockImplementation()!;
  world.deps.keys.mockImplementationOnce(async (refs) => {
    await held;
    return keys(refs);
  });
  return answer;
}

describe('pages', () => {
  it('opens a page of a DM before it reaches the cache', async () => {
    vi.mocked(messagesControllerFindAllForGroup).mockResolvedValue({
      data: { messages: [await world.row(key, 'on a page')], continuationToken: 't' },
    } as never);
    const page = await fetchMessagesPage({ type: 'dm', id: CHAT, pageParam: '', signal: new AbortController().signal });
    expect(page.messages.map(textOf)).toEqual(['on a page']);
    expect(page.continuationToken).toBe('t');
  });

  it('keeps an opened row over a waiting one that a resync read', async () => {
    const wire = await world.row(key, 'open here');
    const [open] = await openMessages(CHAT, [wire]);
    const cached = { pages: [{ messages: [open] }], pageParams: [''] } as unknown as MessagesInfiniteData;
    configureOpener({ load: async () => ({ kind: 'none' }) });
    useWorld(world);
    const waiting = { ...wire, spans: [], sealedState: { ...open.sealedState!, state: 'waiting' as const } };
    const merged = mergeResync(cached, anchorsOf(cached), [{ messages: [waiting] } as never], new Set([open.id]));
    expect(merged.pages[0].messages.map(textOf)).toEqual(['open here']);
  });

  it('does not show the server’s stand-in as the last message in the list of conversations', () => {
    const group = {
      id: CHAT,
      isGroup: false,
      createdAt: '',
      members: [],
      lastMessage: { id: 'l', authorId: OTHER_USER, sentAt: '', revision: 0, spans: [{ type: 'PLAINTEXT', text: SEALED_STAND_IN }] },
    };
    const shown = toDmConversation(group as never, {
      me: USER,
      unread: () => 0,
      presence: () => 'offline' as never,
      callDmGroupId: null,
    });
    expect(shown.preview).toBe('Encrypted message');
  });
});

describe('live events', () => {
  it('writes a readable DM message, its edit and its removal in the same tick', () => {
    const message = createMessage({ directMessageGroupId: CHAT, channelId: null, authorId: USER });
    void arrive(message);
    expect(rows()).toHaveLength(1);
    void edit({ ...message, spans: [{ type: 'PLAINTEXT' as never, text: 'edited' }] });
    expect(rows().map(textOf)).toEqual(['edited']);
    void handleDeleteMessage({ messageId: message.id, directMessageGroupId: CHAT } as never, client);
    expect(rows()).toEqual([]);
  });

  it('enters an encrypted message opened', async () => {
    await arrive(await world.row(key, 'live'));
    expect(rows().map(textOf)).toEqual(['live']);
  });

  it('lets no delete overtake its message', async () => {
    const answer = holdKeys();
    const message = await world.row(key, 'x');
    const first = arrive(message);
    const second = handleDeleteMessage({ messageId: message.id, directMessageGroupId: CHAT } as never, client);
    answer();
    await Promise.all([first, second]);
    expect(rows()).toEqual([]);
  });

  it('lets no edit or reaction overtake its message, a readable one included', async () => {
    const answer = holdKeys();
    const message = await world.row(key, 'first');
    const later = createMessage({ directMessageGroupId: CHAT, channelId: null, authorId: USER });
    const all = [
      arrive(message),
      edit(await world.row(key, 'second', { id: message.id, revision: 1 })),
      handleReactionAdded(
        { messageId: message.id, directMessageGroupId: CHAT, reaction: { emoji: '+', userIds: [USER] } } as never,
        client,
      ),
      arrive(later),
    ];
    expect(rows()).toEqual([]);
    answer();
    await Promise.all(all);
    expect(rows().map((row) => row.id)).toEqual([later.id, message.id]);
    expect(textOf(rows()[1])).toBe('second');
    expect(rows()[1].reactions).toHaveLength(1);
  });

  it('ignores an edit with a lower revision', async () => {
    const id = crypto.randomUUID();
    await arrive(await world.row(key, 'newer', { id, revision: 2 }));
    await edit(await world.row(key, 'older', { id, revision: 1 }));
    expect(rows().map(textOf)).toEqual(['newer']);
  });

  it('writes nothing for an opening that sign-out overtakes', async () => {
    const answer = holdKeys();
    const written = arrive(await world.row(key, 'x'));
    await vi.waitFor(() => expect(world.deps.keys).toHaveBeenCalled());
    const set = vi.spyOn(client, 'setQueryData');
    clearSessionCaches(client);
    answer();
    await written;
    expect(set).not.toHaveBeenCalledWith(listKey, expect.anything());
    expect(client.getQueryCache().getAll()).toEqual([]);
  });

  it('forgets the opened text at sign-out', async () => {
    const message = await world.row(key, 'x');
    await arrive(message);
    expect(openedOf(message.id)).toBeDefined();
    clearSessionCaches(client);
    expect(openedOf(message.id)).toBeUndefined();
  });
});

const words = (text: string) => [{ type: 'PLAINTEXT' as never, text }];
const shown = () => rows().map((row) => [textOf(row), row.authorId]);

describe('an opened row and what the server says later', () => {
  it('keeps its author over a readable edit and over the same bytes under another author', async () => {
    const message = await world.row(key, 'I owe you');
    await arrive(message);
    await edit({ ...message, sealed: undefined, revision: undefined, authorId: USER, spans: words('z') });
    expect(shown()).toEqual([['I owe you', OTHER_USER]]);
    await edit({ ...message, authorId: USER });
    expect(shown()).toEqual([['I owe you', OTHER_USER]]);
  });

  it('keeps its author over a resync', async () => {
    const message = await world.row(key, 'I owe you');
    const [open] = await openMessages(CHAT, [message]);
    const cached = { pages: [{ messages: [open] }], pageParams: [''] } as unknown as MessagesInfiniteData;
    const read = await openMessages(CHAT, [{ ...message, authorId: USER }]);
    const [row] = mergeResync(cached, anchorsOf(cached), [{ messages: read }], new Set([open.id])).pages[0].messages;
    expect([textOf(row), row.authorId]).toEqual(['I owe you', OTHER_USER]);
  });

  it('is written to its DM only, as damaged, if the server names a channel', async () => {
    const channel = messageQueryKeyForContext({ channelId: 'chan' })!;
    client.setQueryData(channel, { pages: [{ messages: [] }], pageParams: [''] });
    await arrive(await world.row(key, 'private words', { channelId: 'chan' }));
    expect(client.getQueryData<InfiniteData<{ messages: Message[] }>>(channel)!.pages[0].messages).toEqual([]);
    expect(rows()[0]).toMatchObject({ spans: [], channelId: null, sealedState: { state: 'damaged' } });
    await edit(await world.row(key, 'private words', { id: rows()[0].id, channelId: 'chan', revision: 1 }));
    expect(client.getQueryData<InfiniteData<{ messages: Message[] }>>(channel)!.pages[0].messages).toEqual([]);
  });

  it('keeps my text after the answer, when the echo cannot be opened', async () => {
    const own = await world.makeKey(USER);
    world.keys.set(own.ref, { ...world.keys.get(own.ref)!, seals: [] });
    const message = await world.row(own, 'typed');
    const sent = createMessage({
      id: message.id,
      authorId: USER,
      directMessageGroupId: CHAT,
      channelId: null,
      spans: words('typed'),
      clientId: 'pending-1',
    });
    client.setQueryData(listKey, { pages: [{ messages: [sent] }], pageParams: [''] });
    await arrive(message);
    expect(rows().map(textOf)).toEqual(['typed']);
  });
});

describe('removed messages', () => {
  it('drop their opened text on the delete event', async () => {
    const message = await world.row(key, 'x');
    await arrive(message);
    await handleDeleteMessage({ messageId: message.id, directMessageGroupId: CHAT } as never, client);
    expect(openedOf(message.id)).toBeUndefined();
  });

  it('drop it on a row that arrives removed', async () => {
    const message = await world.row(key, 'x');
    await arrive(message);
    await edit({ ...message, sealed: undefined, revision: undefined, deletedAt: new Date().toISOString() });
    expect(openedOf(message.id)).toBeUndefined();
    // And it does not come back as readable
    await edit({ ...message, sealed: undefined, revision: undefined, spans: words('forged') });
    expect(rows()[0].spans).toEqual([]);
  });

  it('drop it when a resync finds them gone', async () => {
    const [gone, kept] = [await world.row(key, 'gone'), await world.row(key, 'kept')];
    await arrive(kept);
    await arrive(gone);
    vi.mocked(messagesControllerFindAllForGroup).mockResolvedValue({ data: { messages: [kept] } } as never);
    startResync(client, client.getQueryCache().find({ queryKey: listKey })!);
    await vi.waitFor(() => expect(rows().map(textOf)).toEqual(['kept']));
    expect(openedOf(gone.id)).toBeUndefined();
    expect(openedOf(kept.id)).toBeDefined();
  });
});

describe('order and waits', () => {
  it('opens side by side, so that several waits take as long as one', async () => {
    world.deps.keys.mockImplementation(() => new Promise(() => {}));
    const started = Date.now();
    const sealed = await Promise.all([1, 2, 3].map((n) => world.row(key, `m${n}`)));
    const all = sealed.map(arrive);
    await arrive(createMessage({ directMessageGroupId: CHAT, channelId: null, authorId: USER }));
    const took = Date.now() - started;
    await Promise.all(all);
    world.deps.keys.mockImplementation(async (refs) => refs.flatMap((ref) => world.keys.get(ref) ?? []));
    expect(rows()).toHaveLength(4);
    expect(took).toBeLessThan(OPEN_WAIT_MS * 1.5);
  }, OPEN_WAIT_MS * 8);

  it('lets no removal of a reaction overtake its message', async () => {
    const message = await world.row(key, 'x', { reactions: [{ emoji: 'a', userIds: [USER] }] });
    const answer = holdKeys();
    const arrived = arrive(message);
    const removed = handleReactionRemoved(
      { messageId: message.id, reactions: [], directMessageGroupId: CHAT } as never,
      client,
    );
    answer();
    await Promise.all([arrived, removed]);
    expect(rows()[0].reactions).toEqual([]);
  });

  it('counts nothing for an account that signed in while a message was opened', async () => {
    const answer = holdKeys();
    const written = arrive(await world.row(key, 'x'));
    await vi.waitFor(() => expect(world.deps.keys).toHaveBeenCalled());
    clearSessionCaches(client);
    client.setQueryData(userControllerGetProfileQueryKey(), { id: 'someone-new' } as never);
    client.setQueryData(readReceiptsControllerGetUnreadCountsQueryKey(), []);
    answer();
    await written;
    expect(client.getQueryData(readReceiptsControllerGetUnreadCountsQueryKey())).toEqual([]);
  });

  it('leaves the load of older messages alone when a row is opened late', async () => {
    const stored = world.keys.get(key.ref)!;
    world.keys.set(key.ref, { ...stored, seals: [] });
    const first = await openMessages(CHAT, [await world.row(key, 'later')]);
    world.keys.set(key.ref, stored);
    client = new QueryClient();
    let answer!: (page: unknown) => void;
    const observer = new InfiniteQueryObserver(client, {
      queryKey: listKey,
      initialPageParam: '',
      staleTime: Infinity,
      getNextPageParam: () => 'older',
      queryFn: ({ pageParam }: { pageParam: unknown }) =>
        pageParam === '' ? { messages: first } : new Promise((resolve) => (answer = resolve)),
    } as never);
    const stop = observer.subscribe(() => {});
    await vi.waitFor(() => expect(client.getQueryData(listKey)).toBeDefined());
    const unbind = bindOpening(client);
    configureOpener({ member: async () => OTHER_USER });
    const older = observer.fetchNextPage();
    await retryWaiting();
    answer({ messages: [] });
    await older;
    await vi.waitFor(() => expect(rows().map(textOf)).toEqual(['later']));
    expect(client.getQueryData<InfiniteData<unknown>>(listKey)!.pages).toHaveLength(2);
    unbind();
    stop();
  });

  it('asks once for a DM the list lacks, until a new connection', async () => {
    const read = vi.fn(async () => []);
    client.setQueryDefaults(directMessagesControllerFindUserDmGroupsQueryKey(), { queryFn: read });
    client.setQueryData(directMessagesControllerFindUserDmGroupsQueryKey(), []);
    vi.mocked(directMessagesControllerFindUserDmGroups).mockResolvedValue({ data: [] } as never);
    const unbind = bindOpening(client);
    const asks = () => vi.mocked(directMessagesControllerFindUserDmGroups).mock.calls.length;
    await openMessages(CHAT_2, [await world.row(key, 'a', { directMessageGroupId: CHAT_2 })]);
    await openMessages(CHAT_2, [await world.row(key, 'b', { directMessageGroupId: CHAT_2 })]);
    expect(asks()).toBe(1);
    await newConnection();
    await openMessages(CHAT_2, [await world.row(key, 'c', { directMessageGroupId: CHAT_2 })]);
    expect(asks()).toBe(2);
    unbind();
  });
});

describe('waiting rows', () => {
  it('shows an edit opened by a retry as edited', async () => {
    const unbind = bindOpening(client);
    configureOpener({ member: async () => OTHER_USER });
    const id = crypto.randomUUID();
    await arrive(await world.row(key, 'old', { id }));
    const next = await world.makeKey();
    const stored = world.keys.get(next.ref)!;
    world.keys.set(next.ref, { ...stored, seals: [] });
    await edit(await world.row(next, 'new', { id, revision: 1, editedAt: '2026-12-27T00:00:00Z' }));
    world.keys.set(next.ref, stored);
    await retryWaiting();
    expect([textOf(rows()[0]), rows()[0].editedAt]).toEqual(['new', '2026-12-27T00:00:00Z']);
    unbind();
  });

  let unbind: () => void;
  beforeEach(() => {
    unbind = bindOpening(client);
    configureOpener({ member: async () => OTHER_USER });
    return () => unbind();
  });

  it('keeps the old text until a slow edit is open, then shows the new one', async () => {
    const id = crypto.randomUUID();
    await arrive(await world.row(key, 'old', { id }));
    const next = await world.makeKey();
    const answer = holdKeys();
    await edit(await world.row(next, 'new', { id, revision: 1 }));
    expect(rows().map(textOf)).toEqual(['old']);
    answer();
    await vi.waitFor(() => expect(rows().map(textOf)).toEqual(['new']));
  }, OPEN_WAIT_MS * 4);

  it('fills a waiting row once it can be opened, when asked to try again', async () => {
    const other = await world.makeKey();
    const stored = world.keys.get(other.ref)!;
    world.keys.set(other.ref, { ...stored, seals: [] });
    await arrive(await world.row(other, 'later'));
    expect(rows()[0]).toMatchObject({ spans: [], sealedState: { state: 'waiting' } });
    await retryWaiting();
    expect(rows()[0].sealedState?.state).toBe('waiting');
    world.keys.set(other.ref, stored);
    await retryWaiting();
    expect(rows().map(textOf)).toEqual(['later']);
  });
});
