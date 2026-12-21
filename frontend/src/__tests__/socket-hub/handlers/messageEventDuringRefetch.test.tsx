/**
 * Issue #839: a socket event that arrives during a refetch of a loaded list
 * cancels that refetch. The cancelled refetch must start again once the
 * event's write is done, so messages missed while disconnected (the gap the
 * refetch was fetching) land alongside the event. A first load keeps the
 * reset-based behaviour (see messageEventDuringFirstLoad).
 */
import React from 'react';
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { act, renderHook, waitFor } from '@testing-library/react';
import { QueryClientProvider, QueryObserver } from '@tanstack/react-query';
import type { QueryClient } from '@tanstack/react-query';
import { useMessages } from '../../../hooks/useMessages';
import { handleNewMessage } from '../../../socket-hub/handlers/messageHandlers';
import { handleNewThreadReply } from '../../../socket-hub/handlers/threadHandlers';
import { messagesControllerFindAllForChannel } from '../../../api-client/sdk.gen';
import { threadsControllerGetRepliesQueryKey } from '../../../api-client/@tanstack/react-query.gen';
import type { ThreadRepliesResponseDto } from '../../../api-client';
import { channelMessagesQueryKey } from '../../../utils/messageQueryKeys';
import { createMessage, createTestQueryClient } from '../../test-utils';

vi.mock('../../../api-client/sdk.gen', () => ({
  messagesControllerFindAllForChannel: vi.fn(),
  messagesControllerFindAllForGroup: vi.fn(),
}));

const fetchPage = vi.mocked(messagesControllerFindAllForChannel);
const history = createMessage({ id: 'history-1', channelId: 'chan-1' });
const gap1 = createMessage({ id: 'gap-1', channelId: 'chan-1' });
const gap2 = createMessage({ id: 'gap-2', channelId: 'chan-1' });
const live = createMessage({ id: 'live-1', channelId: 'chan-1' });

function page(messages: unknown[]) {
  return { data: { messages, continuationToken: '' } } as never;
}

interface Deferred<T> {
  promise: Promise<T>;
  resolve: (value: T) => void;
}

function deferred<T>(): Deferred<T> {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((r) => (resolve = r));
  return { promise, resolve };
}

function renderChannelMessages(queryClient: QueryClient) {
  const wrapper = ({ children }: { children: React.ReactNode }) => (
    <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
  );
  return renderHook(() => useMessages('channel', 'chan-1'), { wrapper });
}

describe('a channel event during a refetch of loaded messages (#839)', () => {
  beforeEach(() => {
    fetchPage.mockReset();
  });

  it('restarts the cancelled refetch after the event write and includes the gap and the event', async () => {
    const held = deferred<never>();
    let calls = 0;
    fetchPage.mockImplementation(async () => {
      calls += 1;
      if (calls === 1) return page([history]);
      if (calls === 2) return held.promise;
      return page([live, gap2, gap1, history]);
    });
    const queryClient = createTestQueryClient();
    const hook = renderChannelMessages(queryClient);
    await waitFor(() => expect(hook.result.current.messages.map((m) => m.id)).toEqual(['history-1']));

    // A refetch of the loaded list is in flight.
    void queryClient.invalidateQueries({
      queryKey: channelMessagesQueryKey('chan-1'),
      exact: true,
    });
    await waitFor(() => expect(calls).toBe(2));

    // An event arrives while that refetch is still open.
    await handleNewMessage({ message: live as never }, queryClient);

    await waitFor(() =>
      expect(hook.result.current.messages.map((m) => m.id)).toEqual([
        'live-1',
        'gap-2',
        'gap-1',
        'history-1',
      ]),
    );
    expect(calls).toBe(3);

    // The cancelled refetch's late answer is ignored.
    held.resolve(page([history]));
    await act(async () => {
      await Promise.resolve();
    });
    expect(hook.result.current.messages.map((m) => m.id)).toEqual([
      'live-1',
      'gap-2',
      'gap-1',
      'history-1',
    ]);
  });

  it('does not reload every page when the event interrupts loading an older page', async () => {
    const older = deferred<never>();
    let calls = 0;
    fetchPage.mockImplementation(async () => {
      calls += 1;
      if (calls === 1) return { data: { messages: [history], continuationToken: 'older' } } as never;
      return older.promise;
    });
    const queryClient = createTestQueryClient();
    const hook = renderChannelMessages(queryClient);
    await waitFor(() => expect(hook.result.current.messages.map((m) => m.id)).toEqual(['history-1']));

    const query = queryClient.getQueryCache().find({ queryKey: channelMessagesQueryKey('chan-1'), exact: true });
    void (query?.observers[0] as unknown as { fetchNextPage: () => Promise<unknown> }).fetchNextPage();
    await waitFor(() => expect(calls).toBe(2));

    await handleNewMessage({ message: live as never }, queryClient);
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 0));
    });

    expect(calls).toBe(2);
    expect(hook.result.current.messages.map((m) => m.id)).toEqual(['live-1', 'history-1']);
  });

  it('collapses rapid events into one final refetch with no loop', async () => {
    const held: Deferred<never>[] = [];
    let calls = 0;
    fetchPage.mockImplementation(() => {
      calls += 1;
      if (calls === 1) return Promise.resolve(page([history])) as never;
      const next = deferred<never>();
      held.push(next);
      return next.promise;
    });
    const queryClient = createTestQueryClient();
    const hook = renderChannelMessages(queryClient);
    await waitFor(() => expect(hook.result.current.messages.map((m) => m.id)).toEqual(['history-1']));

    void queryClient.invalidateQueries({
      queryKey: channelMessagesQueryKey('chan-1'),
      exact: true,
    });
    await waitFor(() => expect(held).toHaveLength(1));

    const live2 = createMessage({ id: 'live-2', channelId: 'chan-1' });
    await handleNewMessage({ message: live as never }, queryClient);
    await waitFor(() => expect(held).toHaveLength(2));
    await handleNewMessage({ message: live2 as never }, queryClient);
    await waitFor(() => expect(held).toHaveLength(3));

    // Events stop: the last refetch is the one that completes.
    held[2].resolve(page([live2, live, gap1, history]));
    await waitFor(() =>
      expect(hook.result.current.messages.map((m) => m.id)).toEqual([
        'live-2',
        'live-1',
        'gap-1',
        'history-1',
      ]),
    );
    // Earlier cancelled refetches resolving late do not overwrite or restart.
    held[0].resolve(page([history]));
    held[1].resolve(page([history]));
    await act(async () => {
      await Promise.resolve();
    });
    expect(calls).toBe(4);
    expect(hook.result.current.messages.map((m) => m.id)).toEqual([
      'live-2',
      'live-1',
      'gap-1',
      'history-1',
    ]);
  });
});

describe('a thread reply during a refetch of loaded replies (#839)', () => {
  const key = threadsControllerGetRepliesQueryKey({
    path: { parentMessageId: 'parent-1' },
    query: { limit: 50, continuationToken: '' },
  });
  const reply = (id: string) => ({ id, content: id, spans: [], reactions: [], attachments: [] }) as never;

  it('restarts the cancelled refetch and keeps the event reply and the gap', async () => {
    let calls = 0;
    let heldResolve!: (value: ThreadRepliesResponseDto) => void;
    const queryClient = createTestQueryClient();
    queryClient.setQueryData<ThreadRepliesResponseDto>(key, {
      replies: [reply('r1')],
      continuationToken: undefined,
    });
    const observer = new QueryObserver<ThreadRepliesResponseDto>(queryClient, {
      queryKey: key,
      queryFn: () => {
        calls += 1;
        if (calls === 1) {
          return new Promise<ThreadRepliesResponseDto>((resolve) => (heldResolve = resolve));
        }
        return Promise.resolve({
          replies: [reply('gap-reply'), reply('event-reply'), reply('r1')],
          continuationToken: undefined,
        });
      },
      staleTime: Infinity,
    });
    const unsubscribe = observer.subscribe(() => {});
    try {
      void observer.refetch();
      await waitFor(() => expect(calls).toBe(1));

      await handleNewThreadReply(
        { reply: reply('event-reply'), parentMessageId: 'parent-1' },
        queryClient,
      );

      await waitFor(() =>
        expect(
          queryClient.getQueryData<ThreadRepliesResponseDto>(key)?.replies.map((r) => r.id),
        ).toEqual(['gap-reply', 'event-reply', 'r1']),
      );
      expect(calls).toBe(2);

      heldResolve({ replies: [reply('r1')], continuationToken: undefined });
      await act(async () => {
        await Promise.resolve();
      });
      expect(
        queryClient.getQueryData<ThreadRepliesResponseDto>(key)?.replies.map((r) => r.id),
      ).toEqual(['gap-reply', 'event-reply', 'r1']);
    } finally {
      unsubscribe();
    }
  });
});
