/**
 * Issue #839: a socket event that arrives during a refetch of a loaded list
 * cancels that refetch. The cancelled refetch must start again once the
 * event's write is done, so messages missed while disconnected (the gap the
 * refetch was fetching) land alongside the event. A first load keeps the
 * reset-based behaviour (see messageEventDuringFirstLoad).
 */
import React from 'react';
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { act, renderHook } from '@testing-library/react';
import { QueryClientProvider, QueryObserver } from '@tanstack/react-query';
import type { QueryClient } from '@tanstack/react-query';
import { useMessages } from '../../../hooks/useMessages';
import { handleNewMessage } from '../../../socket-hub/handlers/messageHandlers';
import { RESTART_MAX_WAIT_MS, RESTART_QUIET_MS } from '../../../socket-hub/handlers/cancelBeforeWrite';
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

/** Lets fetches and notifications run, and `ms` of debounce pass. */
const advance = (ms = 0) => act(async () => void (await vi.advanceTimersByTimeAsync(ms)));

function renderChannelMessages(queryClient: QueryClient) {
  const wrapper = ({ children }: { children: React.ReactNode }) => (
    <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
  );
  return renderHook(() => useMessages('channel', 'chan-1'), { wrapper });
}

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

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
    await advance();
    expect(hook.result.current.messages.map((m) => m.id)).toEqual(['history-1']);

    // A refetch of the loaded list is in flight.
    void queryClient.invalidateQueries({
      queryKey: channelMessagesQueryKey('chan-1'),
      exact: true,
    });
    await advance();
    expect(calls).toBe(2);

    // An event arrives while that refetch is still open.
    await handleNewMessage({ message: live as never }, queryClient);
    await advance(RESTART_QUIET_MS - 1);
    expect(calls).toBe(2);
    await advance(1);
    await advance(10);

    expect(hook.result.current.messages.map((m) => m.id)).toEqual([
        'live-1',
        'gap-2',
        'gap-1',
        'history-1',
      ]);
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
    await advance();
    expect(hook.result.current.messages.map((m) => m.id)).toEqual(['history-1']);

    const query = queryClient.getQueryCache().find({ queryKey: channelMessagesQueryKey('chan-1'), exact: true });
    void (query?.observers[0] as unknown as { fetchNextPage: () => Promise<unknown> }).fetchNextPage();
    await advance();
    expect(calls).toBe(2);

    await handleNewMessage({ message: live as never }, queryClient);
    await advance(RESTART_MAX_WAIT_MS);

    expect(calls).toBe(2);
    expect(hook.result.current.messages.map((m) => m.id)).toEqual(['live-1', 'history-1']);
  });

  function holdRefetches() {
    const held: Deferred<never>[] = [];
    let calls = 0;
    fetchPage.mockImplementation(() => {
      calls += 1;
      if (calls === 1) return Promise.resolve(page([history])) as never;
      const next = deferred<never>();
      held.push(next);
      return next.promise;
    });
    return held;
  }

  const ids = (hook: ReturnType<typeof renderChannelMessages>) => hook.result.current.messages.map((m) => m.id);
  const liveMessage = (n: number) => createMessage({ id: `live-${n}`, channelId: 'chan-1' });
  const send = (queryClient: QueryClient, n: number) =>
    act(() => handleNewMessage({ message: liveMessage(n) as never }, queryClient) as Promise<void>);

  it('completes one refetch in a conversation that never pauses, keeping the newer events', async () => {
    const held = holdRefetches();
    const queryClient = createTestQueryClient();
    const hook = renderChannelMessages(queryClient);
    await advance();
    void queryClient.invalidateQueries({ queryKey: channelMessagesQueryKey('chan-1'), exact: true });
    await advance();
    expect(held).toHaveLength(1);

    // An event every half second: no quiet second, so the refetch waits for the maximum, and only once.
    let n = 0;
    for (let at = 0; at < RESTART_MAX_WAIT_MS; at += 500) {
      await send(queryClient, ++n);
      expect(held).toHaveLength(1);
      await advance(500);
    }
    expect(held).toHaveLength(2);

    // Events during that refetch neither cancel it nor wait for it to show.
    await send(queryClient, ++n);
    await advance(RESTART_QUIET_MS * 2);
    expect(held).toHaveLength(2);
    expect(ids(hook)[0]).toBe(`live-${n}`);

    // Its answer was read before that last event.
    const answered = Array.from({ length: n - 1 }, (_, i) => liveMessage(n - 1 - i));
    held[1].resolve(page([...answered, gap1, history]));
    await advance();
    expect(ids(hook)).toEqual([`live-${n}`, ...answered.map((m) => m.id), 'gap-1', 'history-1']);
    expect(held).toHaveLength(2);
  });

  it('keeps a list nobody views marked stale without fetching it', async () => {
    holdRefetches();
    const queryClient = createTestQueryClient();
    const viewed = renderChannelMessages(queryClient);
    await advance();
    viewed.unmount();
    const key = channelMessagesQueryKey('chan-1');
    // What a reconnect does to it.
    await queryClient.invalidateQueries({ queryKey: key });
    expect(fetchPage).toHaveBeenCalledTimes(1);

    await send(queryClient, 1);
    await send(queryClient, 2);
    await advance(RESTART_MAX_WAIT_MS * 2);

    expect(queryClient.getQueryState(key)?.isInvalidated).toBe(true);
    expect(fetchPage).toHaveBeenCalledTimes(1);
    renderChannelMessages(queryClient);
    await advance();
    expect(fetchPage).toHaveBeenCalledTimes(2);
  });

  it('drops the waiting restart when the client is cleared', async () => {
    holdRefetches();
    const queryClient = createTestQueryClient();
    const hook = renderChannelMessages(queryClient);
    await advance();
    void queryClient.invalidateQueries({ queryKey: channelMessagesQueryKey('chan-1'), exact: true });
    await advance();
    await send(queryClient, 1);
    hook.unmount();
    queryClient.clear();
    await advance();

    expect(vi.getTimerCount()).toBe(0);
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
      await advance();
      expect(calls).toBe(1);

      await handleNewThreadReply(
        { reply: reply('event-reply'), parentMessageId: 'parent-1' },
        queryClient,
      );
      await advance(RESTART_QUIET_MS);

      await advance();
      expect(
          queryClient.getQueryData<ThreadRepliesResponseDto>(key)?.replies.map((r) => r.id),
        ).toEqual(['gap-reply', 'event-reply', 'r1']);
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
