/** A message change reaches every loaded cache that holds the message: list, around window, thread replies. */
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { renderHook, act, waitFor } from '@testing-library/react';
import { QueryClientProvider } from '@tanstack/react-query';
import { http, HttpResponse } from 'msw';
import { server } from '../msw/server';
import { handleUpdateMessage, handleDeleteMessage } from '../../socket-hub/handlers/messageHandlers';
import { useMessageActions } from '../../data/chat/useMessageActions';
import { channelMessagesQueryKey, channelAnchoredMessagesQueryKey } from '../../utils/messageQueryKeys';
import { threadsControllerGetRepliesQueryKey } from '../../api-client/@tanstack/react-query.gen';
import { createTestQueryClient, createInfiniteData, createMessage } from '../test-utils';

vi.mock('../../api-client/client.gen', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../api-client/client.gen')>();
  const { createClient, createConfig } = await import('../../api-client/client');
  return { ...actual, client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })) };
});

const listKey = channelMessagesQueryKey('ch-1');
const aroundKey = channelAnchoredMessagesQueryKey('ch-1', 'old-1');
const threadKey = threadsControllerGetRepliesQueryKey({
  path: { parentMessageId: 'parent' },
  query: { limit: 50, continuationToken: '' },
});
const old = createMessage({ id: 'old-1', channelId: 'ch-1', reactions: [] });
const reply = createMessage({ id: 'reply-1', channelId: 'ch-1', parentMessageId: 'parent' });

let queryClient: ReturnType<typeof createTestQueryClient>;
const around = () =>
  queryClient.getQueryData<{ pages: { messages: (typeof old)[] }[] }>(aroundKey)!.pages[0].messages;
const replies = () => queryClient.getQueryData<{ replies: (typeof old)[] }>(threadKey)!.replies;

describe('a message change reaches every cache that holds it', () => {
  beforeEach(() => {
    queryClient = createTestQueryClient();
    queryClient.setQueryData(listKey, createInfiniteData([]));
    queryClient.setQueryData(aroundKey, { pages: [{ messages: [old] }], pageParams: [{}] });
    queryClient.setQueryData(threadKey, { replies: [reply] });
  });

  it("another person's edit of a thread reply shows in the open thread (#1441)", async () => {
    await handleUpdateMessage({ message: { ...reply, editedAt: 'now' } } as never, queryClient);
    expect(replies()[0].editedAt).toBe('now');
  });

  it('an edit and a delete show in the window of a jump', async () => {
    await handleUpdateMessage({ message: { ...old, editedAt: 'now' } } as never, queryClient);
    expect(around()[0].editedAt).toBe('now');
    await handleDeleteMessage({ messageId: 'old-1', channelId: 'ch-1' } as never, queryClient);
    expect(around()).toEqual([]);
  });

  it('loads no cache that was not loaded', async () => {
    queryClient = createTestQueryClient();
    await handleUpdateMessage({ message: { ...reply, editedAt: 'now' } } as never, queryClient);
    expect(queryClient.getQueryCache().getAll()).toEqual([]);
  });

  it("the reader's own reaction and delete after a jump show at once", async () => {
    server.use(
      http.post('http://localhost:3000/api/messages/reactions', () =>
        HttpResponse.json({ id: 'old-1', channelId: 'ch-1', reactions: [{ emoji: 'x', userIds: ['me'] }] }),
      ),
      http.delete('http://localhost:3000/api/messages/old-1', () => new HttpResponse(null, { status: 200 })),
    );
    const { result } = renderHook(() => useMessageActions(old, 'me'), {
      wrapper: ({ children }) => <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>,
    });
    await act(() => result.current.handleEmojiSelect('x'));
    await waitFor(() => expect(around()[0].reactions).toEqual([{ emoji: 'x', userIds: ['me'] }]));
    await act(() => result.current.deleteMessage());
    await waitFor(() => expect(around()).toEqual([]));
  });
});
