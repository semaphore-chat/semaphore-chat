/**
 * Issue #833: a text-only send in a list detached from the live edge has no
 * optimistic row. A failed send must not disappear: it reports through the
 * same onError path attachments use and puts the text back into the composer,
 * ahead of anything typed since (never overwriting it).
 */
import { describe, it, expect, beforeEach, afterEach, vi, type Mock } from 'vitest';
import React from 'react';
import { renderHook, act } from '@testing-library/react';
import { QueryClientProvider, type InfiniteData, type QueryClient } from '@tanstack/react-query';

vi.mock('../../api-client/client.gen', () => ({
  client: {
    getConfig: () => ({ baseUrl: 'http://localhost:3000' }),
  },
}));

vi.mock('../../hooks/useCurrentUser', () => ({
  useCurrentUser: () => ({ user: { id: 'me', username: 'me' }, isLoading: false, isError: false, error: null }),
}));

import { useMessageFileUpload } from '../../hooks/useMessageFileUpload';
import { useReplyAndEdit } from '../../data/chat/useReplyAndEdit';
import { useComposerDraft, composerDraftStorageKey } from '../../hooks/useComposerDraft';
import { VoiceSessionType } from '../../contexts/VoiceContext';
import { FileCacheProvider } from '../../contexts/AvatarCacheContext';
import { SocketContext } from '../../utils/SocketContext';
import { channelMessagesQueryKey } from '../../utils/messageQueryKeys';
import type { PaginatedMessagesResponseDto } from '../../api-client';
import { createTestQueryClient, createMockSocket, createInfiniteData, createMessage } from '../test-utils';
import type { MockSocket } from '../test-utils';
import { SpanType, type Message } from '../../types/message.type';

let queryClient: QueryClient;
let mockSocket: MockSocket;

const queryKey = channelMessagesQueryKey('ch-1');
const spans = [{ type: SpanType.PLAINTEXT, text: 'hello' }];

function wrapper({ children }: { children: React.ReactNode }) {
  return (
    <QueryClientProvider client={queryClient}>
      <SocketContext.Provider value={{ socket: mockSocket as never, isConnected: true }}>
        <FileCacheProvider>{children}</FileCacheProvider>
      </SocketContext.Provider>
    </QueryClientProvider>
  );
}

function cacheMessages(): Message[] {
  const data = queryClient.getQueryData<InfiniteData<PaginatedMessagesResponseDto>>(queryKey);
  return (data?.pages.flatMap((p) => p.messages) ?? []) as unknown as Message[];
}

function renderComposer() {
  return renderHook(
    () => {
      const [text, setText, clearDraft] = useComposerDraft('channel:ch-1');
      const { handleSendMessage } = useMessageFileUpload({
        contextType: VoiceSessionType.Channel,
        contextId: 'ch-1',
        authorId: 'me',
        onError: onErrorSpy,
      });
      return { text, setText, clearDraft, handleSendMessage };
    },
    { wrapper },
  );
}

let onErrorSpy: Mock;

beforeEach(() => {
  queryClient = createTestQueryClient();
  mockSocket = createMockSocket();
  onErrorSpy = vi.fn();
  sessionStorage.clear();
});

afterEach(() => {
  sessionStorage.clear();
});

function seedDetached() {
  queryClient.setQueryData(queryKey, {
    ...createInfiniteData([createMessage({ id: 'stale-1', channelId: 'ch-1' })]),
    pageParams: ['cursor-uuid'],
  });
}

describe('useMessageFileUpload — failed text-only send in a detached list', () => {
  it('reports the failure through onError and puts the text back into the empty composer', async () => {
    seedDetached();
    mockSocket.emit.mockImplementation((_event, _payload, ack) => {
      (ack as (answer: unknown) => void)({
        ok: false,
        error: { errorCode: 'INTERNAL', message: 'Server down' },
      });
    });
    const { result } = renderComposer();

    await act(async () => {
      result.current.clearDraft();
      await result.current.handleSendMessage('hello', spans);
    });

    expect(onErrorSpy).toHaveBeenCalledWith('Server down');
    expect(result.current.text).toBe('hello');
    expect(cacheMessages().map((m) => m.id)).toEqual(['stale-1']);
  });

  it('puts the text before newer text typed while the failed send was in flight', async () => {
    seedDetached();
    let ack!: (answer: unknown) => void;
    mockSocket.emit.mockImplementation((_event, _payload, ackFn) => {
      ack = ackFn as (answer: unknown) => void;
    });
    const { result } = renderComposer();

    let sendPromise!: Promise<unknown>;
    act(() => {
      result.current.clearDraft();
      sendPromise = result.current.handleSendMessage('hello', spans);
    });
    act(() => {
      result.current.setText('a newer draft');
    });
    await act(async () => {
      ack({ ok: false, error: { errorCode: 'INTERNAL', message: 'Server down' } });
      await sendPromise;
    });

    expect(onErrorSpy).toHaveBeenCalledWith('Server down');
    expect(result.current.text).toBe('hello\na newer draft');
  });

  it('brings back every failed text, in the order sent, whichever fails first', async () => {
    seedDetached();
    const acks: ((answer: unknown) => void)[] = [];
    mockSocket.emit.mockImplementation((_event, _payload, ack) => {
      acks.push(ack as (answer: unknown) => void);
    });
    const { result } = renderComposer();
    const refused = { ok: false, error: { errorCode: 'INTERNAL', message: 'Server down' } };

    let first!: Promise<unknown>;
    let second!: Promise<unknown>;
    act(() => {
      first = result.current.handleSendMessage('one', spans);
      second = result.current.handleSendMessage('two', spans);
    });
    await act(async () => {
      acks[1](refused);
      await second;
      acks[0](refused);
      await first;
    });

    expect(result.current.text).toBe('one\ntwo');
  });

  it('a live-edge failure keeps its failed row with Retry, with no toast and no restored draft', async () => {
    mockSocket.emit.mockImplementation((_event, _payload, ack) => {
      (ack as (answer: unknown) => void)({
        ok: false,
        error: { errorCode: 'INTERNAL', message: 'Server down' },
      });
    });
    queryClient.setQueryData(queryKey, createInfiniteData([]));
    const { result } = renderComposer();

    await act(async () => {
      result.current.clearDraft();
      await result.current.handleSendMessage('hello', spans);
    });

    // No toast: the failed row is the error affordance.
    expect(onErrorSpy).not.toHaveBeenCalled();
    const messages = cacheMessages();
    expect(messages).toHaveLength(1);
    expect(messages[0]).toMatchObject({ sendStatus: 'failed', clientId: expect.stringMatching(/^pending-/) });
    expect(result.current.text).toBe('');
  });
});

describe('useMessageFileUpload — a failed reply in a detached list (#1420)', () => {
  const target = createMessage({ id: 'm-target', channelId: 'ch-1' });
  const other = createMessage({ id: 'm-other', channelId: 'ch-1' });
  const refused = { ok: false, error: { errorCode: 'INTERNAL', message: 'Server down' } };

  function renderReplying(answer: unknown = refused) {
    let ack!: (answer: unknown) => void;
    mockSocket.emit.mockImplementation((_event, _payload, ackFn) => {
      ack = ackFn as (answer: unknown) => void;
    });
    seedDetached();
    const view = renderHook(
      () => {
        const { handleSendMessage } = useMessageFileUpload({
          contextType: VoiceSessionType.Channel,
          contextId: 'ch-1',
          authorId: 'me',
          onError: onErrorSpy,
        });
        return {
          ...useReplyAndEdit({ contextType: VoiceSessionType.Channel, contextId: 'ch-1' }),
          handleSendMessage,
        };
      },
      { wrapper },
    );
    act(() => view.result.current.handleQuoteReply(target));
    // As the composer does: send with the reply's id, then drop the reply.
    act(() => {
      view.result.current.handleSendMessage('hello', spans, undefined, target.id);
      view.result.current.handleCancelReply();
    });
    expect(view.result.current.replyToMessage).toBeNull();
    return { ...view, refuse: () => act(async () => ack(answer)) };
  }

  it('brings the reply target back', async () => {
    const { result, refuse } = renderReplying();
    await refuse();
    expect(result.current.replyToMessage).toBe(target);
  });

  it('does not bring back a target that was deleted, only the text', async () => {
    const { result, refuse } = renderReplying({
      ok: false,
      error: { errorCode: 'QUOTE_NOT_FOUND', message: 'That message was deleted' },
    });
    await refuse();
    expect(result.current.replyToMessage).toBeNull();
    expect(onErrorSpy).toHaveBeenCalledWith('That message was deleted');
    expect(sessionStorage.getItem(composerDraftStorageKey('channel:ch-1'))).toBe('hello');
  });

  it('leaves a reply target picked meanwhile', async () => {
    const { result, refuse } = renderReplying();
    act(() => result.current.handleQuoteReply(other));
    await refuse();
    expect(result.current.replyToMessage).toBe(other);
  });
});
