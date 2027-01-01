/**
 * #839: a loaded message list is re-read after a reconnect by our own resync, which socket events never cancel.
 * Real `useMessages` and handlers; every fetch is held open and answered by the test, so each test names its race.
 */
import React from 'react';
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { act, renderHook } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { useMessages } from '../../hooks/useMessages';
import {
  handleNewMessage,
  handleUpdateMessage,
  handleDeleteMessage,
  handleReactionAdded,
  handleMessagePinned,
} from '../../socket-hub/handlers/messageHandlers';
import { handleReconnect, markReconnectGap } from '../../socket-hub/handlers/reconnectHandlers';
import { retryFailedQueries } from '../../socket-hub/messageSync';
import { prependMessageToInfinite, type MessagesInfiniteData } from '../../utils/messageCacheUpdaters';
import { reconcileAfterSend, messagesQueryKeyFor } from '../../utils/optimisticSend';
import { refOf, rememberFiles } from '../../e2ee/chat/files';
import { VoiceSessionType } from '../../contexts/VoiceContext';
import type { Message } from '../../types/message.type';
import { createMessage } from '../test-utils';

interface Call {
  id: string;
  token: string;
  signal: AbortSignal;
  answer: (messages: Message[], continuationToken?: string) => Promise<void>;
  fail: (error: unknown) => Promise<void>;
}

const calls: Call[] = vi.hoisted(() => []);

/** Lets fetches, notifications and `ms` of timers run. */
const advance = (ms = 0) => act(async () => void (await vi.advanceTimersByTimeAsync(ms)));

vi.mock('../../api-client/sdk.gen', () => {
  const held = (options: { path: Record<string, string>; query: { continuationToken?: string }; signal: AbortSignal }) =>
    new Promise((resolve, reject) => {
      calls.push({
        id: options.path.channelId ?? options.path.groupId,
        token: options.query.continuationToken ?? '',
        signal: options.signal,
        answer: async (messages, continuationToken = '') => {
          resolve({ data: { messages, continuationToken } });
          await advance(1);
        },
        fail: async (error) => {
          reject(error);
          await advance(1);
        },
      });
    });
  return { messagesControllerFindAllForChannel: vi.fn(held), messagesControllerFindAllForGroup: vi.fn(held) };
});

type Kind = 'channel' | 'dm';

/** Message `n`; a higher number is newer. */
function msg(n: number, extra: Partial<Message> = {}, kind: Kind = 'channel'): Message {
  return createMessage({
    id: `m${n}`,
    sentAt: new Date(Date.UTC(2026, 0, 1, 0, 0, n)).toISOString(),
    ...(kind === 'channel' ? { channelId: 'ctx' } : { channelId: null, directMessageGroupId: 'ctx' }),
    ...extra,
  });
}

const context = (kind: Kind) =>
  kind === 'channel'
    ? { channelId: 'ctx', directMessageGroupId: null }
    : { channelId: null, directMessageGroupId: 'ctx' };

const keyFor = (kind: Kind) =>
  messagesQueryKeyFor(kind === 'channel' ? VoiceSessionType.Channel : VoiceSessionType.Dm, 'ctx');

let queryClient: QueryClient;

function open(kind: Kind = 'channel', Mode: React.ElementType = React.Fragment) {
  const wrapper = ({ children }: { children: React.ReactNode }) => (
    <Mode>
      <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
    </Mode>
  );
  return renderHook(() => useMessages(kind, 'ctx'), { wrapper });
}

/** A list on screen with these messages (newest first) as its only page. */
async function openLoaded(messages: Message[], token = '', kind: Kind = 'channel') {
  const hook = open(kind);
  await advance();
  await calls[0].answer(messages, token);
  return hook;
}

const ids = (hook: ReturnType<typeof open>) => hook.result.current.messages.map((m) => m.id);
const byId = (hook: ReturnType<typeof open>, id: string) => hook.result.current.messages.find((m) => m.id === id);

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
const newMessage = (message: Message) => emit(() => handleNewMessage({ message } as never, queryClient));
const editMessage = (message: Message) => emit(() => handleUpdateMessage({ message } as never, queryClient));
const deleteMessage = (messageId: string, kind: Kind = 'channel') =>
  emit(() => handleDeleteMessage({ messageId, ...context(kind) } as never, queryClient));
const react = (messageId: string, kind: Kind = 'channel') =>
  emit(() =>
    handleReactionAdded(
      { messageId, reaction: { emoji: '👍', userIds: ['user-2'] }, ...context(kind) } as never,
      queryClient,
    ),
  );
const pin = (messageId: string) =>
  emit(() =>
    handleMessagePinned(
      { messageId, channelId: 'ctx', pinnedBy: 'user-2', pinnedAt: '2026-01-01T00:01:00.000Z' } as never,
      queryClient,
    ),
  );

beforeEach(() => {
  vi.useFakeTimers();
  calls.length = 0;
  queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
});
afterEach(() => vi.useRealTimers());

/** Gap, then events during the read, for a channel (test 10) or a DM (test 22). */
async function eventsDuringResync(kind: Kind) {
  const m = (n: number, extra: Partial<Message> = {}) => msg(n, extra, kind);
  const hook = await openLoaded([m(2), m(1)], '', kind);
  await reconnect();
  expect(calls).toHaveLength(2);

  await newMessage(m(5));
  await editMessage(m(2, { editedAt: '2026-01-01T00:01:00.000Z' }));
  await deleteMessage('m1', kind);
  await react('m3', kind); // a row only the answer has
  if (kind === 'channel') await pin('m2');
  // The events show at once.
  expect(ids(hook)).toEqual(['m5', 'm2']);

  // The answer predates all of them.
  await calls[1].answer([m(4), m(3), m(2), m(1)]);

  expect(ids(hook)).toEqual(['m5', 'm4', 'm3', 'm2']);
  expect(byId(hook, 'm2')?.editedAt).toBe('2026-01-01T00:01:00.000Z');
  expect(byId(hook, 'm2')?.pinned).toBe(kind === 'channel');
  expect(byId(hook, 'm3')?.reactions).toHaveLength(1);
  await advance(60_000);
  expect(calls).toHaveLength(2);
}

/** A second reconnect while the first read is held (test 15, and 22 for a DM). */
async function secondReconnect(kind: Kind) {
  const m = (n: number) => msg(n, {}, kind);
  const hook = await openLoaded([m(2), m(1)], '', kind);
  await reconnect(); // m3 was missed
  await newMessage(m(4));
  await reconnect(); // then m5
  expect(calls).toHaveLength(3);
  expect(calls[1].signal.aborted).toBe(true);

  await calls[1].answer([m(2), m(1)]);
  expect(ids(hook)).toEqual(['m4', 'm2', 'm1']);

  await calls[2].answer([m(5), m(4), m(3), m(2), m(1)]);
  expect(ids(hook)).toEqual(['m5', 'm4', 'm3', 'm2', 'm1']);
}

describe('message list resync after a reconnect (#839)', () => {
  it('10: keeps every event that arrived during the read and fills the gap in one read', async () => {
    await eventsDuringResync('channel');
  });

  it('11: completes while events keep coming for longer than the read', async () => {
    const hook = await openLoaded([msg(2), msg(1)]);
    await reconnect();
    for (let n = 10; n < 20; n++) {
      await newMessage(msg(n));
      await advance(1000);
    }
    expect(calls).toHaveLength(2);
    await calls[1].answer([msg(4), msg(3), msg(2), msg(1)]);
    expect(ids(hook)).toEqual(['m19', 'm18', 'm17', 'm16', 'm15', 'm14', 'm13', 'm12', 'm11', 'm10', 'm4', 'm3', 'm2', 'm1']);
    await advance(60_000);
    expect(calls).toHaveLength(2);
  });

  it('13: a page load still running when the read is answered is repeated once, after the gap is in', async () => {
    const hook = await openLoaded([msg(20), msg(19)], 'm19');
    await reconnect();
    act(() => void hook.result.current.onLoadMore());
    await advance();
    await calls[1].answer([msg(22), msg(21), msg(20), msg(19)], 'm19');

    expect(ids(hook)).toEqual(['m22', 'm21', 'm20', 'm19']);
    expect(calls.map((c) => c.token)).toEqual(['', '', 'm19', 'm19']);
    expect(calls[2].signal.aborted).toBe(true);
    await calls[2].answer([msg(18)]); // the cancelled load's late answer
    await calls[3].answer([msg(18), msg(17)]);
    expect(ids(hook)).toEqual(['m22', 'm21', 'm20', 'm19', 'm18', 'm17']);
    expect(calls).toHaveLength(4);
  });

  it('13: a page load cancelled by an event is repeated once and keeps the event', async () => {
    const hook = await openLoaded([msg(20), msg(19)], 'm19');
    act(() => void hook.result.current.onLoadMore());
    await advance();
    await newMessage(msg(21));
    expect(calls.map((c) => c.token)).toEqual(['', 'm19', 'm19']);
    await calls[2].answer([msg(18), msg(17)]);
    expect(ids(hook)).toEqual(['m21', 'm20', 'm19', 'm18', 'm17']);
  });

  it('13: a page load cancelled twice is not repeated a third time', async () => {
    const hook = await openLoaded([msg(20), msg(19)], 'm19');
    act(() => void hook.result.current.onLoadMore());
    await advance();
    await newMessage(msg(21));
    await newMessage(msg(22));
    expect(calls).toHaveLength(3);
    expect(ids(hook)).toEqual(['m22', 'm21', 'm20', 'm19']);
  });

  it('15: a second reconnect restarts the read, and the second read fills both gaps', async () => {
    await secondReconnect('channel');
  });

  it('17: events during a first load never restart it', async () => {
    const hook = open();
    await advance();
    await newMessage(msg(3));
    await deleteMessage('m1');
    await react('m2');
    expect(calls).toHaveLength(1);
    expect(calls[0].signal.aborted).toBe(false);

    await calls[0].answer([msg(2), msg(1)]);
    await advance();
    expect(ids(hook)).toEqual(['m3', 'm2']);
    expect(byId(hook, 'm2')?.reactions).toHaveLength(1);
    expect(calls).toHaveLength(1);
  });

  it('18: a reconnect during a first load restarts it once', async () => {
    const hook = open();
    await advance();
    await reconnect();
    expect(calls).toHaveLength(2);
    await calls[0].answer([msg(1)]);
    await calls[1].answer([msg(2), msg(1)]);
    expect(ids(hook)).toEqual(['m2', 'm1']);
    // Asked before the server answered, so it is read once more, with its rows on screen.
    expect(calls).toHaveLength(3);
    await calls[2].answer([msg(2), msg(1)]);
    await advance(60_000);
    expect(ids(hook)).toEqual(['m2', 'm1']);
    expect(calls).toHaveLength(3);
  });

  describe('between the connect and the answer to the subscribe', () => {
    const connect = () => act(() => markReconnectGap(queryClient, true));
    const answer = async () => {
      act(() => handleReconnect(queryClient));
      await advance();
    };
    /** Messages `newest` down to `oldest`. */
    const run = (newest: number, oldest: number) =>
      Array.from({ length: newest - oldest + 1 }, (_, i) => msg(newest - i));

    it('a message that arrives does not hide a gap longer than the read', async () => {
      const hook = await openLoaded(run(25, 1));
      connect();
      // m26 to m199 were missed, and the read stops after five pages.
      await newMessage(msg(200));
      await answer();
      for (let page = 0; page < 5; page++) {
        const newest = 200 - page * 25;
        await calls[1 + page].answer(run(newest, newest - 24), `m${newest - 24}`);
      }
      expect(calls).toHaveLength(6);
      expect(ids(hook)).toEqual(run(200, 76).map((m) => m.id));
    });

    it('a first load that began is not restarted, and is read again once it is in', async () => {
      connect();
      const hook = open();
      await advance();
      await answer();
      expect(calls).toHaveLength(1);
      expect(calls[0].signal.aborted).toBe(false);
      await calls[0].answer([msg(1)]);
      expect(ids(hook)).toEqual(['m1']);
      await calls[1].answer([msg(2), msg(1)]);
      expect(ids(hook)).toEqual(['m2', 'm1']);
    });

    it('a reader who went far up in the history stays there', async () => {
      const hook = await openLoaded([msg(2), msg(1)]);
      connect();
      const history = { pages: [{ messages: [msg(1)], continuationToken: '' }], pageParams: ['m2'] };
      act(() => void queryClient.setQueryData(keyFor('channel'), history));
      await advance();
      await answer();
      expect(ids(hook)).toEqual(['m1']);
      expect(hook.result.current.isDetachedFromPresent).toBe(true);
      expect(calls).toHaveLength(1);
    });
  });

  describe('19: a list that is reset or removed during the read', () => {
    it('ignores the old answer after jumping to the present', async () => {
      const hook = await openLoaded([msg(2), msg(1)]);
      await reconnect();
      act(() => void hook.result.current.resetToPresent());
      await advance();
      expect(calls).toHaveLength(3);
      expect(calls[1].signal.aborted).toBe(true);
      await calls[2].answer([msg(9)]);
      await calls[1].answer([msg(3), msg(2), msg(1)]);
      expect(ids(hook)).toEqual(['m9']);
    });

    it('writes nothing after queryClient.clear(), and leaves no timer', async () => {
      await openLoaded([msg(2), msg(1)]);
      await reconnect();
      await calls[1].fail(new Error('offline'));
      const write = vi.spyOn(queryClient, 'setQueryData');
      act(() => queryClient.clear());
      await advance();
      expect(vi.getTimerCount()).toBe(0);
      expect(write).not.toHaveBeenCalled();
    });

    it('ignores an answer that arrives after queryClient.clear()', async () => {
      await openLoaded([msg(2), msg(1)]);
      await reconnect();
      act(() => queryClient.clear());
      await calls[1].answer([msg(3), msg(2), msg(1)]);
      expect(queryClient.getQueryData(keyFor('channel'))).toBeUndefined();
    });
  });

  describe('20: a read that fails', () => {
    async function failing() {
      const hook = await openLoaded([msg(2), msg(1)]);
      await reconnect();
      await calls[1].fail(new Error('offline'));
      await advance(1998);
      expect(calls).toHaveLength(2);
      await advance(2);
      expect(calls).toHaveLength(3);
      await calls[2].fail(new Error('offline'));
      await advance(10_000);
      expect(calls).toHaveLength(4);
      return hook;
    }

    it('is tried again, and applies the events from the whole time', async () => {
      const hook = await openLoaded([msg(2), msg(1)]);
      await reconnect();
      await calls[1].fail(new Error('offline'));
      await newMessage(msg(9));
      await advance(2000);
      await calls[2].fail(new Error('offline'));
      await deleteMessage('m1');
      await advance(10_000);
      await calls[3].answer([msg(3), msg(2), msg(1)]); // predates both events
      expect(ids(hook)).toEqual(['m9', 'm3', 'm2']);
    });

    it('for good while on screen: is tried every 30 s until it works', async () => {
      const hook = await failing();
      await calls[3].fail(new Error('offline'));
      await advance(29_990);
      expect(calls).toHaveLength(4);
      await advance(20);
      expect(calls).toHaveLength(5);
      await calls[4].fail(new Error('offline'));
      await advance(30_000);
      await calls[5].answer([msg(3), msg(2), msg(1)]);
      expect(ids(hook)).toEqual(['m3', 'm2', 'm1']);
      await advance(60_000);
      expect(calls).toHaveLength(6);
    });

    it('for good: keeps the rows with no error screen, and opening again retries', async () => {
      const hook = await failing();
      await calls[3].fail(new Error('offline'));
      expect(ids(hook)).toEqual(['m2', 'm1']);
      expect(hook.result.current.error).toBeNull();

      hook.unmount();
      await advance(60_000);
      expect(calls).toHaveLength(4);
      await newMessage(msg(9));
      const again = open();
      await advance();
      expect(calls).toHaveLength(5);
      await calls[4].answer([msg(9), msg(3), msg(2), msg(1)]);
      expect(ids(again)).toEqual(['m9', 'm3', 'm2', 'm1']);
    });

    it('with a 403: shows the error state', async () => {
      const hook = await openLoaded([msg(2), msg(1)]);
      await reconnect();
      await calls[1].fail({ statusCode: 403 });
      expect(calls).toHaveLength(3);
      await calls[2].fail({ statusCode: 403 });
      expect(hook.result.current.error).toEqual({ statusCode: 403 });
      expect(hook.result.current.messages).toEqual([]);
    });
  });

  it('21: Retry after a failed page load recovers the list and keeps the failed send', async () => {
    const hook = await openLoaded([msg(2), msg(1)], 'm1');
    const failed = msg(3, { id: 'pending-n1', clientId: 'pending-n1', clientNonce: 'n1', sendStatus: 'failed' });
    act(() =>
      void queryClient.setQueryData<MessagesInfiniteData>(keyFor('channel'), (old) =>
        prependMessageToInfinite(old, failed),
      ),
    );
    act(() => void hook.result.current.onLoadMore());
    await advance();
    await calls[1].fail(new Error('offline'));
    expect(hook.result.current.error).not.toBeNull();

    act(() => retryFailedQueries(queryClient));
    await advance();
    expect(calls).toHaveLength(3);
    await calls[2].answer([msg(2), msg(1)], 'm1');
    expect(hook.result.current.error).toBeNull();
    expect(ids(hook)).toEqual(['pending-n1', 'm2', 'm1']);
  });

  it('keeps a message sent during a page load when the answered read cancels that load', async () => {
    const hook = await openLoaded([msg(20), msg(19)], 'm19');
    await reconnect();
    act(() => void hook.result.current.onLoadMore());
    await advance();
    const sending = msg(30, { id: 'pending-n1', clientId: 'pending-n1', clientNonce: 'n1', sendStatus: 'pending' });
    act(() =>
      void queryClient.setQueryData<MessagesInfiniteData>(keyFor('channel'), (old) =>
        prependMessageToInfinite(old, sending),
      ),
    );
    await calls[1].answer([msg(21), msg(20), msg(19)], 'm19');
    expect(ids(hook)).toEqual(['pending-n1', 'm21', 'm20', 'm19']);
  });

  describe('22: a DM', () => {
    it('keeps every event that arrived during the read', async () => {
      await eventsDuringResync('dm');
    });
    it('fills both gaps after a second reconnect', async () => {
      await secondReconnect('dm');
    });
  });

  it('12: a page load that starts and finishes during the read leaves both the gap and the older page', async () => {
    const hook = await openLoaded([msg(20), msg(19)], 'm19');
    await reconnect();
    act(() => void hook.result.current.onLoadMore());
    await advance();
    expect(calls.map((c) => c.token)).toEqual(['', '', 'm19']);
    await calls[2].answer([msg(18), msg(17)]);
    await calls[1].answer([msg(22), msg(21), msg(20), msg(19)], 'm19');

    expect(ids(hook)).toEqual(['m22', 'm21', 'm20', 'm19', 'm18', 'm17']);
    expect(calls).toHaveLength(3);
  });

  describe('14: a message sent during the read is one row throughout', () => {
    const optimistic = msg(5, { id: 'pending-n1', clientId: 'pending-n1', clientNonce: 'n1', sendStatus: 'pending' });

    async function send() {
      const hook = await openLoaded([msg(2), msg(1)]);
      await reconnect();
      act(() =>
        void queryClient.setQueryData<MessagesInfiniteData>(keyFor('channel'), (old) =>
          prependMessageToInfinite(old, optimistic),
        ),
      );
      await advance();
      expect(ids(hook)).toEqual(['pending-n1', 'm2', 'm1']);
      return hook;
    }
    const settle = async (result: { success: boolean; messageId?: string; error?: Error }) => {
      act(() => reconcileAfterSend(queryClient, keyFor('channel'), 'pending-n1', optimistic, result));
      await advance();
    };

    it('acked, and the answer does not have it yet', async () => {
      const hook = await send();
      await settle({ success: true, messageId: 'm5' });
      await calls[1].answer([msg(3), msg(2), msg(1)]);
      expect(ids(hook)).toEqual(['m5', 'm3', 'm2', 'm1']);
    });

    it('timed out: the failed row stays', async () => {
      const hook = await send();
      await settle({ success: false, error: new Error('timeout') });
      await calls[1].answer([msg(3), msg(2), msg(1)]);
      expect(ids(hook)).toEqual(['pending-n1', 'm3', 'm2', 'm1']);
      expect(byId(hook, 'pending-n1')?.sendStatus).toBe('failed');
    });

    it('the answer has it', async () => {
      const hook = await send();
      await calls[1].answer([msg(5, { clientNonce: 'n1' }), msg(3), msg(2), msg(1)]);
      expect(ids(hook)).toEqual(['m5', 'm3', 'm2', 'm1']);
      expect(byId(hook, 'm5')?.clientId).toBe('pending-n1');
      await settle({ success: true, messageId: 'm5' });
      expect(ids(hook)).toEqual(['m5', 'm3', 'm2', 'm1']);
    });
  });

  it('1: a message that arrived between two gaps and was deleted in the second does not come back', async () => {
    const first = await openLoaded([msg(3), msg(2), msg(1)]);
    first.unmount();
    await reconnect();
    await newMessage(msg(10));
    await reconnect(); // m10 is deleted now, and m11 and m12 are sent
    const hook = open();
    await advance();
    await calls[1].answer([msg(12), msg(11), msg(3), msg(2), msg(1)]);
    expect(ids(hook)).toEqual(['m12', 'm11', 'm3', 'm2', 'm1']);
  });

  it('2: my sent message does not land above newer ones when the second gap is longer than the read', async () => {
    const hook = await openLoaded([msg(3), msg(2), msg(1)]);
    await reconnect();
    const sending = msg(10, { id: 'pending-x', clientId: 'pending-x', clientNonce: 'x', sendStatus: 'pending' });
    act(() =>
      void queryClient.setQueryData<MessagesInfiniteData>(keyFor('channel'), (old) =>
        prependMessageToInfinite(old, sending),
      ),
    );
    act(() => reconcileAfterSend(queryClient, keyFor('channel'), 'pending-x', sending, { success: true, messageId: 'm10' }));
    await advance();
    await reconnect();
    // Five pages are read before it gives up reaching the loaded rows.
    for (let n = 50; n > 40; n -= 2) await calls[calls.length - 1].answer([msg(n), msg(n - 1)], `m${n - 1}`);
    expect(ids(hook)).toEqual(['m50', 'm49', 'm48', 'm47', 'm46', 'm45', 'm44', 'm43', 'm42', 'm41']);
  });

  it('2: an echo then an ack during the read leave one row on top', async () => {
    const hook = await openLoaded([msg(2), msg(1)]);
    await reconnect();
    const sending = msg(5, { id: 'pending-n1', clientId: 'pending-n1', clientNonce: 'n1', sendStatus: 'pending' });
    act(() =>
      void queryClient.setQueryData<MessagesInfiniteData>(keyFor('channel'), (old) =>
        prependMessageToInfinite(old, sending),
      ),
    );
    await newMessage(msg(5, { clientNonce: 'n1' }));
    act(() => reconcileAfterSend(queryClient, keyFor('channel'), 'pending-n1', sending, { success: true, messageId: 'm5' }));
    await advance();
    await calls[1].answer([msg(3), msg(2), msg(1)]);
    expect(ids(hook)).toEqual(['m5', 'm3', 'm2', 'm1']);
    expect(byId(hook, 'm5')?.clientId).toBe('pending-n1');
  });

  describe('3: a read of many pages', () => {
    async function twoPagesLoaded() {
      const hook = await openLoaded([msg(20), msg(19)], 'm19');
      act(() => void hook.result.current.onLoadMore());
      await advance();
      await calls[1].answer([msg(18), msg(17)], 'm17');
      await reconnect();
      await calls[2].answer([msg(21), msg(20), msg(19)], 'm19');
      return hook;
    }

    it('resumes at the page that failed, keeping the ones read', async () => {
      const hook = await twoPagesLoaded();
      await calls[3].fail({ statusCode: 429 });
      await advance(2000);
      expect(calls.map((c) => c.token).slice(2)).toEqual(['', 'm19', 'm19']);
      await calls[4].answer([msg(18), msg(17)], 'm17');
      expect(ids(hook)).toEqual(['m21', 'm20', 'm19', 'm18', 'm17']);
    });

    it('counts attempts from the last page that worked', async () => {
      const hook = await openLoaded([msg(20), msg(19)], 'm19');
      await reconnect();
      // Each page fails twice before it is answered: more failures in all than the quick retries.
      const pages: [Message[], string][] = [[[msg(24), msg(23)], 'm23'], [[msg(22), msg(21)], 'm21'], [[msg(20), msg(19)], 'm19']];
      for (const [rows, token] of pages) {
        await calls[calls.length - 1].fail({ statusCode: 429 });
        await advance(2000);
        await calls[calls.length - 1].fail({ statusCode: 429 });
        await advance(10_000);
        await calls[calls.length - 1].answer(rows, token);
      }
      expect(ids(hook)).toEqual(['m24', 'm23', 'm22', 'm21', 'm20', 'm19']);
    });

    it('starts again from the newest when the row it would resume after is gone', async () => {
      const hook = await twoPagesLoaded();
      await deleteMessage('m19');
      // The server answers a token naming a deleted row with an empty last page.
      await calls[3].answer([]);
      expect(calls[4].token).toBe('');
      await calls[4].answer([msg(21), msg(20), msg(18)], 'm18');
      await calls[5].answer([msg(17)]);
      expect(ids(hook)).toEqual(['m21', 'm20', 'm18', 'm17']);
    });

    it('accepts a second empty page as the end of the history', async () => {
      const hook = await twoPagesLoaded();
      await calls[3].answer([]);
      await calls[4].answer([msg(21), msg(20), msg(19)], 'm19');
      await calls[5].answer([]);
      expect(calls).toHaveLength(6);
      expect(ids(hook)).toEqual(['m21', 'm20', 'm19']);
    });
  });

  it('stops the slow retries when the list is left, and reads again when it is opened', async () => {
    const hook = await openLoaded([msg(2), msg(1)]);
    await reconnect();
    for (const [index, delay] of [[1, 2000], [2, 10_000], [3, 0]]) {
      await calls[index].fail(new Error('offline'));
      await advance(delay);
    }
    hook.unmount();
    await advance(60_000);
    expect(calls).toHaveLength(4);
    open();
    await advance();
    expect(calls).toHaveLength(5);
  });

  it('a second reconnect while nobody views the list drops the read in progress', async () => {
    const first = await openLoaded([msg(2), msg(1)]);
    await reconnect();
    first.unmount();
    await reconnect();
    expect(calls[1].signal.aborted).toBe(true);
    await calls[1].answer([msg(3), msg(2), msg(1)]);
    const hook = open();
    await advance();
    await calls[2].answer([msg(4), msg(3), msg(2), msg(1)]);
    expect(ids(hook)).toEqual(['m4', 'm3', 'm2', 'm1']);
  });

  describe('5: leaving during an older-page load', () => {
    it.each([
      ['', React.Fragment],
      [' under StrictMode', React.StrictMode],
    ])('does not send the load again%s', async (_name, Mode) => {
      const hook = open('channel', Mode);
      await advance();
      await calls[calls.length - 1].answer([msg(20), msg(19)], 'm19');
      act(() => void hook.result.current.onLoadMore());
      await advance();
      const sent = calls.length;
      hook.unmount();
      await advance(1000);
      expect(calls).toHaveLength(sent);
    });

    it('still repeats a cancelled load under StrictMode', async () => {
      const hook = open('channel', React.StrictMode);
      await advance();
      await calls[calls.length - 1].answer([msg(20), msg(19)], 'm19');
      act(() => void hook.result.current.onLoadMore());
      await advance();
      const sent = calls.length;
      await newMessage(msg(21));
      expect(calls).toHaveLength(sent + 1);
    });
  });

  it('16: a list nobody is viewing fetches the gap when opened, not before', async () => {
    const first = await openLoaded([msg(2), msg(1)]);
    first.unmount();
    await reconnect();
    await newMessage(msg(5));
    expect(calls).toHaveLength(1);

    const hook = open();
    await advance();
    expect(calls).toHaveLength(2);
    await calls[1].answer([msg(5), msg(4), msg(3), msg(2), msg(1)]);
    expect(ids(hook)).toEqual(['m5', 'm4', 'm3', 'm2', 'm1']);
  });
});

describe('a message deleted while offline', () => {
  it('has its files forgotten by the catch-up', async () => {
    const ref = { id: 'f', key: 'k', hash: 'h', name: 'a', mime: 'image/png', size: 1 };
    const [gone] = rememberFiles('m1', [ref]);
    const [kept] = rememberFiles('m2', [ref]);
    await openLoaded([msg(2), msg(1)]);
    await reconnect();
    await calls[1].answer([msg(2)]);
    expect(refOf(gone.id)).toBeUndefined();
    expect(refOf(kept.id)).toEqual(ref);
  });
});
