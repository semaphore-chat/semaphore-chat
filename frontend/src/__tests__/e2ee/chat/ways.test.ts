// @vitest-environment node
/** Every way a message reaches the cache that this opener stands in front of. */
import { afterAll, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { QueryClient, type InfiniteData } from '@tanstack/react-query';
import { messagesControllerFindAllForGroup } from '../../../api-client/sdk.gen';
import { bindOpening, retryWaiting } from '../../../e2ee/chat/live';
import { configureOpener, openMessages, OPEN_WAIT_MS } from '../../../e2ee/chat/opener';
import { openedOf } from '../../../e2ee/chat/openedStore';
import { SEALED_STAND_IN } from '../../../e2ee/chat/rows';
import {
  handleDeleteMessage,
  handleNewMessage,
  handleReactionAdded,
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
import { CHAT, makeWorld, OTHER_USER, textOf, USER, useWorld, type Key, type World } from './sealedFixture';

vi.mock('../../../api-client/sdk.gen', async (importOriginal) => ({
  ...(await importOriginal<object>()),
  messagesControllerFindAllForGroup: vi.fn(),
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
    expect(shown.preview).toBe('Message');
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

describe('waiting rows', () => {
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
