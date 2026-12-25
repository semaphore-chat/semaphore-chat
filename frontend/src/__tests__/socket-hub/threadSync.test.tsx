/**
 * #839: an open thread catches up after a reconnect. Real `useThreadConversation` and handlers; every read of the
 * replies is held open and answered by the test, so each test names its race.
 */
import React from 'react';
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { act, renderHook } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { useThreadConversation } from '../../data/chat/useThreadConversation';
import { handleNewThreadReply } from '../../socket-hub/handlers/threadHandlers';
import { handleDeleteMessage, handleReactionAdded } from '../../socket-hub/handlers/messageHandlers';
import { handleReconnect, markReconnectGap } from '../../socket-hub/handlers/reconnectHandlers';
import { retryFailedQueries } from '../../socket-hub/messageSync';
import type { Message } from '../../types/message.type';
import { createMessage } from '../test-utils';

interface Call {
  token: string;
  signal: AbortSignal | undefined;
  answer: (replies: Message[], continuationToken?: string) => Promise<void>;
  fail: (error: unknown) => Promise<void>;
}

const calls: Call[] = vi.hoisted(() => []);

/** Lets fetches, notifications and `ms` of timers run. */
const advance = (ms = 0) => act(async () => void (await vi.advanceTimersByTimeAsync(ms)));

vi.mock('../../api-client/sdk.gen', async (importOriginal) => ({
  ...(await importOriginal<object>()),
  threadsControllerGetReplies: vi.fn(
    (options: { query: { continuationToken?: string }; signal?: AbortSignal }) =>
      new Promise((resolve, reject) => {
        calls.push({
          token: options.query.continuationToken ?? '',
          signal: options.signal,
          answer: async (replies, continuationToken) => {
            resolve({ data: { replies, continuationToken } });
            await advance(1);
          },
          fail: async (error) => {
            reject(error);
            await advance(1);
          },
        });
      }),
  ),
}));
vi.mock('../../hooks/useThreadSubscription', () => ({
  useThreadSubscription: () => ({ isSubscribed: false, toggleSubscription: vi.fn() }),
}));

/** Reply `n`; a higher number is newer. */
const reply = (n: number, extra: Partial<Message> = {}) =>
  createMessage({
    id: `r${n}`,
    sentAt: new Date(Date.UTC(2026, 0, 1, 0, 0, n)).toISOString(),
    parentMessageId: 'p1',
    ...extra,
  });

let queryClient: QueryClient;
const parent = createMessage({ id: 'p1' });

function open() {
  const wrapper = ({ children }: { children: React.ReactNode }) => (
    <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
  );
  return renderHook(() => useThreadConversation({ parentMessageId: 'p1', parent }), { wrapper });
}

/** An open thread with these replies loaded. */
async function openLoaded(replies: Message[], token?: string) {
  const hook = open();
  await advance();
  await calls[0].answer(replies, token);
  return hook;
}

type Hook = ReturnType<typeof open>;
const ids = (hook: Hook) => hook.result.current.replies.map((r) => r.id);
const tokens = () => calls.map((c) => c.token);

const reconnect = async () => {
  act(() => {
    markReconnectGap(queryClient, true);
    handleReconnect(queryClient);
  });
  await advance();
};
const emit = async (run: () => unknown) => {
  await act(async () => void (await run()));
  await advance();
};
const newReply = (r: Message) => emit(() => handleNewThreadReply({ parentMessageId: 'p1', reply: r } as never, queryClient));
const react = (messageId: string) =>
  emit(() =>
    handleReactionAdded(
      { messageId, parentMessageId: 'p1', reaction: { emoji: '👍', userIds: ['user-2'] } } as never,
      queryClient,
    ),
  );
const remove = (messageId: string) =>
  emit(() => handleDeleteMessage({ messageId, channelId: 'c1', directMessageGroupId: null } as never, queryClient));
const loadMore = async (hook: Hook) => {
  act(() => void hook.result.current.loadMore());
  await advance();
};

beforeEach(() => {
  vi.useFakeTimers();
  calls.length = 0;
  queryClient = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: 30_000 } } });
});
afterEach(() => vi.useRealTimers());

describe('thread resync after a reconnect (#839)', () => {
  it('10: fills the gap in one read and keeps the replies and reactions that arrived during it', async () => {
    const hook = await openLoaded([reply(1)]);
    await reconnect();
    expect(calls).toHaveLength(2);

    await newReply(reply(5));
    await react('r2'); // a reply only the answer has
    expect(ids(hook)).toEqual(['r1', 'r5']);

    await calls[1].answer([reply(1), reply(2), reply(3)]);

    expect(ids(hook)).toEqual(['r1', 'r2', 'r3', 'r5']);
    expect(hook.result.current.replies[1].reactions).toHaveLength(1);
    await advance(60_000);
    expect(calls).toHaveLength(2);
  });

  it('drops a reply deleted during the gap', async () => {
    const hook = await openLoaded([reply(1), reply(2)]);
    await reconnect();
    await calls[1].answer([reply(1)]);
    expect(ids(hook)).toEqual(['r1']);
  });

  it('a live delete takes the reply out of an open thread', async () => {
    const hook = await openLoaded([reply(1), reply(2)]);
    await remove('r2');
    expect(ids(hook)).toEqual(['r1']);
  });

  it('a delete of something else leaves a thread untouched, age included', async () => {
    const hook = await openLoaded([reply(1)]);
    hook.unmount();
    await advance(31_000);
    await remove('elsewhere');
    open();
    await advance();
    expect(calls).toHaveLength(2);
  });

  it('does not bring back a reply deleted during the read', async () => {
    const hook = await openLoaded([reply(1), reply(2)]);
    await reconnect();
    await remove('r2'); // cached
    await remove('r3'); // only the answer has it
    await calls[1].answer([reply(1), reply(2), reply(3), reply(4)]);
    expect(ids(hook)).toEqual(['r1', 'r4']);
  });

  it('stops reading a thread at 20 pages', async () => {
    const hook = await openLoaded([reply(1)]);
    await reconnect();
    for (let n = 1; n <= 20; n++) await calls[n].answer([reply(n)], `r${n}`);
    expect(calls).toHaveLength(21);
    expect(ids(hook)).toHaveLength(20);
    expect(hook.result.current.continuationToken).toBe('r20');
  });

  it('ignores a next page that lands after the read moved the token on', async () => {
    const hook = await openLoaded([reply(1), reply(2)], 'r2');
    await reconnect(); // calls[1]
    await loadMore(hook); // calls[2]
    await calls[1].answer([reply(1)], 'r1'); // r2 is gone: read on to where it was
    await calls[3].answer([reply(3), reply(4)], 'r4');
    await calls[2].answer([reply(3)], 'r3');
    expect(ids(hook)).toEqual(['r1', 'r3', 'r4']);
    expect(hook.result.current.continuationToken).toBe('r4');
  });

  it('15: a second reconnect restarts the read, and the second read fills both gaps', async () => {
    const hook = await openLoaded([reply(1)]);
    await reconnect();
    await newReply(reply(3));
    await reconnect();
    expect(calls[1].signal?.aborted).toBe(true);

    await calls[1].answer([reply(1)]);
    expect(ids(hook)).toEqual(['r1', 'r3']);
    await calls[2].answer([reply(1), reply(2), reply(3), reply(4)]);
    expect(ids(hook)).toEqual(['r1', 'r2', 'r3', 'r4']);
  });

  it('16: a thread nobody views is read when it is opened, not before, even after an event', async () => {
    const hook = await openLoaded([reply(1)]);
    hook.unmount();
    await reconnect();
    await newReply(reply(3));
    expect(calls).toHaveLength(1);

    const again = open();
    await advance();
    expect(calls).toHaveLength(2);
    await calls[1].answer([reply(1), reply(2), reply(3)]);
    expect(ids(again)).toEqual(['r1', 'r2', 'r3']);
  });

  it('keeps both loaded pages, and reads only as far as was loaded', async () => {
    const hook = await openLoaded([reply(1), reply(2)], 'r2');
    await loadMore(hook);
    await calls[1].answer([reply(4), reply(5)], 'r5');
    await reconnect();
    await calls[2].answer([reply(1), reply(2)], 'r2');
    await calls[3].answer([reply(3), reply(4)], 'r4');
    await calls[4].answer([reply(5), reply(6)], 'r6');

    expect(tokens()).toEqual(['', 'r2', '', 'r2', 'r4']);
    expect(ids(hook)).toEqual(['r1', 'r2', 'r3', 'r4', 'r5', 'r6']);
    expect(hook.result.current.continuationToken).toBe('r6');
  });

  it('keeps a live reply beyond what was read while more replies are to be loaded', async () => {
    const hook = await openLoaded([reply(1), reply(2)], 'r2');
    await newReply(reply(9));
    await reconnect();
    await calls[1].answer([reply(1), reply(2)], 'r2');
    expect(ids(hook)).toEqual(['r1', 'r2', 'r9']);
    expect(hook.result.current.continuationToken).toBe('r2');
  });

  it('reads again when the next page is loaded during the read', async () => {
    const hook = await openLoaded([reply(1), reply(2)], 'r2');
    await reconnect(); // calls[1]
    await loadMore(hook); // calls[2]
    await calls[2].answer([reply(3), reply(4)]);
    await calls[1].answer([reply(1), reply(2)], 'r2');

    expect(tokens()).toEqual(['', '', 'r2', '']);
    expect(ids(hook)).toEqual(['r1', 'r2', 'r3', 'r4']);
    await calls[3].answer([reply(1), reply(2)], 'r2');
    await calls[4].answer([reply(3), reply(4), reply(5)]);
    expect(ids(hook)).toEqual(['r1', 'r2', 'r3', 'r4', 'r5']);
    expect(hook.result.current.continuationToken).toBeUndefined();
  });

  it('starts over when the reply a page starts after is gone', async () => {
    const hook = await openLoaded([reply(1), reply(2), reply(3)]);
    await reconnect();
    await calls[1].answer([reply(1), reply(2)], 'r2');
    await calls[2].answer([]); // r2 was deleted meanwhile
    await calls[3].answer([reply(1), reply(3), reply(4)]);
    expect(ids(hook)).toEqual(['r1', 'r3', 'r4']);
  });

  it('a reconnect during the first load restarts it', async () => {
    const hook = open();
    await advance();
    await reconnect();
    expect(calls).toHaveLength(2);
    await calls[1].answer([reply(1)]);
    expect(ids(hook)).toEqual(['r1']);
  });

  it('reads a reopened thread again only once it is over 30 s old', async () => {
    const hook = await openLoaded([reply(1), reply(2)], 'r2');
    await loadMore(hook);
    await calls[1].answer([reply(3)]);
    hook.unmount();

    open().unmount();
    await advance();
    expect(calls).toHaveLength(2);

    await advance(31_000);
    const again = open();
    await advance();
    expect(calls).toHaveLength(3);
    await calls[2].answer([reply(1), reply(2)], 'r2');
    await calls[3].answer([reply(3, { editedAt: '2026-01-01T00:01:00.000Z' })]);
    expect(ids(again)).toEqual(['r1', 'r2', 'r3']);
    expect(again.result.current.replies[2].editedAt).toBe('2026-01-01T00:01:00.000Z');
  });

  it('keeps the replies when the read fails, and Retry reads them again', async () => {
    const hook = await openLoaded([reply(1)]);
    await reconnect();
    await calls[1].fail(new Error('down'));
    await advance(2000);
    await calls[2].fail(new Error('down'));
    expect(ids(hook)).toEqual(['r1']);
    expect(hook.result.current.error).toBeNull();

    act(() => void hook.result.current.refetch());
    await advance();
    act(() => retryFailedQueries(queryClient));
    await calls[calls.length - 1].answer([reply(1), reply(2)]);
    expect(ids(hook)).toEqual(['r1', 'r2']);
  });

  it('shows the error state when the thread is gone', async () => {
    const hook = await openLoaded([reply(1)]);
    await reconnect();
    await calls[1].fail({ statusCode: 404 });
    await calls[2].fail({ statusCode: 404 });
    expect(hook.result.current.error).toBeTruthy();
    expect(ids(hook)).toEqual([]);
  });
});
