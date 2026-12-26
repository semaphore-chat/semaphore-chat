/**
 * Slow mode in the chat composer: while the channel is held the line counts down, Enter, Send and a file send
 * do nothing and keep the draft and queued files, and sending works again once the wait ends. A thread reply
 * holds its parent channel, a refusal starts the wait, an attachment send counts, and a DM is unaffected.
 */
import { createRef } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, fireEvent, renderHook, screen } from '@testing-library/react';
import { ErrorCode, type SendAck } from '@semaphore-chat/shared';
import { KitProvider } from '../../../kit';
import { FileCacheProvider } from '../../../contexts/AvatarCacheContext';
import { ChatComposer, type ChatComposerProps } from '../../../shell/lounge/screens/chat/ChatComposer';
import {
  aliasGroupsControllerGetCommunityAliasGroupsQueryKey,
  channelsControllerFindAllForCommunityQueryKey,
  channelsControllerGetMentionableChannelsQueryKey,
  customEmojiControllerListCommunityEmojisQueryKey,
  instanceControllerGetPublicSettingsQueryKey,
  userControllerGetProfileQueryKey,
  userControllerGetUserByIdQueryKey,
} from '../../../api-client/@tanstack/react-query.gen';
import type { ComposerAvailability } from '../../../hooks/useComposerAvailability';
import { useSendMessage } from '../../../hooks/useSendMessage';
import { VoiceSessionType } from '../../../contexts/VoiceContext';
import { clearComposerDrafts } from '../../../hooks/useComposerDraft';
import { beginSlowmodeSend, useSlowmodeWait } from '../../../data/slowmode';
import { useChannelComposer } from '../../../data/chat/useChannelComposer';
import { retryOptimisticMessage } from '../../../hooks/useOptimisticSendMessage';
import { SEND_ACK_TIMEOUT_MS } from '../../../utils/sendAck';
import { resetPendingUploadsForTests } from '../../../utils/pendingUploadStore';
import { resetAttachmentSendsForTests } from '../../../utils/attachmentSend';
import { SpanType } from '../../../types/message.type';
import {
  createChannel,
  createMessage,
  createMockSocket,
  createTestQueryClient,
  createTestWrapper,
  renderWithProviders,
} from '../../test-utils';
import type { MockSocket } from '../../test-utils';

// Uploads never really run here: a pending promise stands in for each.
vi.mock('../../../utils/uploadFileWithProgress', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../../../utils/uploadFileWithProgress')>()),
  uploadFileWithProgress: () => new Promise(() => {}),
}));

const availability = vi.hoisted(() => ({ current: { state: 'ok', channelName: 'lobby', canAttach: true } as ComposerAvailability }));
vi.mock('../../../hooks/useComposerAvailability', () => ({ useComposerAvailability: () => availability.current }));
vi.mock('../../../hooks/useTypingEmitter', () => ({ useTypingEmitter: () => ({ handleKeyPress: vi.fn(), sendTypingStop: vi.fn() }) }));
vi.mock('../../../hooks/useAllCommunityMembers', () => ({
  useAllCommunityMembers: () => ({ data: [{ user: { id: 'u-alice', username: 'alice', displayName: 'Alice' } }], isLoading: false }),
}));
vi.mock('../../../data/touchFirst', () => ({ useTouchFirst: () => false }));

let socket: MockSocket;
let acks: ((answer: SendAck) => void)[];

function setup({
  slowmodeSeconds = 30,
  thread,
}: {
  slowmodeSeconds?: number;
  thread?: { parentMessageId: string; onSent?: () => void };
} = {}) {
  const queryClient = createTestQueryClient();
  queryClient.setQueryData(channelsControllerFindAllForCommunityQueryKey({ path: { communityId: 'c-1' } }), [
    createChannel({ id: 'ch-1', name: 'lobby', communityId: 'c-1', slowmodeSeconds }),
  ]);
  queryClient.setQueryData(aliasGroupsControllerGetCommunityAliasGroupsQueryKey({ path: { communityId: 'c-1' } }), []);
  queryClient.setQueryData(channelsControllerGetMentionableChannelsQueryKey({ path: { communityId: 'c-1' } }), []);
  queryClient.setQueryData(customEmojiControllerListCommunityEmojisQueryKey({ path: { communityId: 'c-1' } }), []);
  queryClient.setQueryData(userControllerGetProfileQueryKey(), { id: 'me', username: 'me' });
  queryClient.setQueryData(userControllerGetUserByIdQueryKey({ path: { id: 'u-aiko' } }), { id: 'u-aiko', username: 'aiko', displayName: 'Aiko' });
  const inputRef = createRef<HTMLTextAreaElement>();
  const props: ChatComposerProps = {
    communityId: 'c-1',
    channelId: 'ch-1',
    me: 'me',
    inputRef,
    replyTo: null,
    onCancelReply: vi.fn(),
    ...(thread ? { thread } : {}),
  };
  const view = renderWithProviders(
    <FileCacheProvider>
      <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
        <ChatComposer {...props} />
      </KitProvider>
    </FileCacheProvider>,
    { queryClient, socket, isSocketConnected: true },
  );
  const field = () => screen.getByRole('textbox', { name: thread ? 'Reply in thread' : 'Message #lobby' }) as HTMLTextAreaElement;
  return { ...view, field, queryClient };
}

/** What the screen reader's live regions say now. */
const announced = () =>
  Array.from(document.querySelectorAll('[aria-live], [role="status"]'), (node) => node.textContent).join(' ');

const slowmodeLine = () => document.querySelector('[data-kit-composer-slowmode]')?.textContent ?? null;

async function answer(ack: SendAck) {
  await act(async () => {
    acks.shift()?.(ack);
    await Promise.resolve();
  });
}

async function settle() {
  await act(async () => {
    await Promise.resolve();
  });
}

beforeEach(() => {
  vi.useFakeTimers();
  vi.setSystemTime(new Date('2026-01-01T00:00:00.000Z'));
  socket = createMockSocket();
  socket.connected = true;
  acks = [];
  socket.emit.mockImplementation((_event, _payload, callback) => {
    acks.push(callback as (answer: SendAck) => void);
  });
  availability.current = { state: 'ok', channelName: 'lobby', canAttach: true };
  clearComposerDrafts();
});

afterEach(() => {
  vi.useRealTimers();
  resetAttachmentSendsForTests();
  resetPendingUploadsForTests();
});

describe('ChatComposer slow mode', () => {
  it('keeps the text and files while waiting and sends after the wait', async () => {
    const { field } = setup();
    fireEvent.change(field(), { target: { value: 'first' } });
    fireEvent.keyDown(field(), { key: 'Enter' });
    await settle();
    expect(socket.emit).toHaveBeenCalledTimes(1);
    await answer({ ok: true, messageId: 'm-1' });
    expect(slowmodeLine()).toBe('Slow mode: you can send again in 30 s');

    await act(async () => {
      await vi.advanceTimersByTimeAsync(1_000);
    });
    expect(slowmodeLine()).toBe('Slow mode: you can send again in 29 s');

    fireEvent.change(field(), { target: { value: 'next one' } });
    const input = screen.getByTestId('chat-composer-file-input') as HTMLInputElement;
    fireEvent.change(input, { target: { files: [new File(['x'], 'notes.txt', { type: 'text/plain' })] } });
    expect(screen.getByText('notes.txt')).toBeInTheDocument();

    fireEvent.keyDown(field(), { key: 'Enter' });
    fireEvent.click(screen.getByRole('button', { name: 'Send message' }));
    await settle();
    expect(socket.emit).toHaveBeenCalledTimes(1);
    expect(field().value).toBe('next one');
    expect(screen.getByText('notes.txt')).toBeInTheDocument();

    await act(async () => {
      await vi.advanceTimersByTimeAsync(29_000);
    });
    expect(slowmodeLine()).toBeNull();

    fireEvent.keyDown(field(), { key: 'Enter' });
    await settle();
    expect(socket.emit).toHaveBeenCalledTimes(2);
    expect(field().value).toBe('');
    expect(screen.queryByText('notes.txt')).toBeNull();
    const payload = socket.emit.mock.calls[1][1] as { channelId: string };
    expect(payload.channelId).toBe('ch-1');
  });

  it('a thread reply holds its parent channel', async () => {
    const { field } = setup({ thread: { parentMessageId: 'p-1' } });
    fireEvent.change(field(), { target: { value: 'in the thread' } });
    fireEvent.keyDown(field(), { key: 'Enter' });
    await settle();
    expect(socket.emit).toHaveBeenCalledTimes(1);
    expect(slowmodeLine()).toBe('Slow mode: you can send again in 30 s');
    expect(field().value).toBe('in the thread');

    await answer({ ok: true, messageId: 'r-1' });
    expect(field().value).toBe('');
    expect(slowmodeLine()).toBe('Slow mode: you can send again in 30 s');
  });

  it('a refusal starts the wait', async () => {
    const { field } = setup();
    fireEvent.change(field(), { target: { value: 'too fast' } });
    fireEvent.keyDown(field(), { key: 'Enter' });
    await settle();
    await answer({
      ok: false,
      error: { errorCode: ErrorCode.SLOWMODE, message: 'Slowmode is on', retryable: true, retryAfterMs: 7_000 },
    });
    expect(slowmodeLine()).toBe('Slow mode: you can send again in 7 s');
    await act(async () => {
      await vi.advanceTimersByTimeAsync(7_000);
    });
    expect(slowmodeLine()).toBeNull();
  });

  it.each([
    ['channel send', undefined],
    ['thread reply', { parentMessageId: 'p-1' }],
  ])('a timed-out refusal of a %s starts no wait', async (_name, thread) => {
    const { field } = setup({ thread });
    fireEvent.change(field(), { target: { value: 'while muted' } });
    fireEvent.keyDown(field(), { key: 'Enter' });
    await settle();
    await answer({
      ok: false,
      error: { errorCode: ErrorCode.TIMED_OUT, message: 'You are timed out', retryable: true, retryAfterMs: 60_000 },
    });
    expect(slowmodeLine()).toBeNull();
  });

  it('a send in the second the wait starts is held, before the screen has redrawn', async () => {
    const { field } = setup();
    fireEvent.change(field(), { target: { value: 'held' } });
    act(() => {
      beginSlowmodeSend('ch-1')({ success: true });
      fireEvent.keyDown(field(), { key: 'Enter' });
    });
    await settle();
    expect(socket.emit).not.toHaveBeenCalled();
    expect(field().value).toBe('held');
  });

  it('a send in the second the wait ends goes through, before the line has gone', async () => {
    const { field } = setup();
    act(() => beginSlowmodeSend('ch-1')({ success: true }));
    fireEvent.change(field(), { target: { value: 'right on time' } });
    vi.setSystemTime(Date.now() + 30_000);
    expect(slowmodeLine()).not.toBeNull();
    fireEvent.keyDown(field(), { key: 'Enter' });
    await settle();
    expect(socket.emit).toHaveBeenCalledTimes(1);
  });

  it('an attachment send counts', async () => {
    const { field } = setup();
    const input = screen.getByTestId('chat-composer-file-input') as HTMLInputElement;
    fireEvent.change(input, { target: { files: [new File(['x'], 'photo.png', { type: 'image/png' })] } });
    fireEvent.click(screen.getByRole('button', { name: 'Send message' }));
    await settle();
    expect(socket.emit).toHaveBeenCalledTimes(1);
    // In flight holds the channel already; the delivery after the ack keeps the same wait.
    expect(slowmodeLine()).toBe('Slow mode: you can send again in 30 s');
    await answer({ ok: true, messageId: 'm-2' });
    expect(field().value).toBe('');
    expect(slowmodeLine()).toBe('Slow mode: you can send again in 30 s');
  });

  it('a DM is unaffected', async () => {
    const queryClient = createTestQueryClient();
    const payload = {
      directMessageGroupId: 'dm-1',
      authorId: 'me',
      spans: [{ type: SpanType.PLAINTEXT, text: 'hello' }],
      attachments: [],
      reactions: [],
      sentAt: new Date().toISOString(),
    };
    const { result } = renderHook(() => useSendMessage(VoiceSessionType.Dm), {
      wrapper: createTestWrapper({ queryClient, socket }),
    });
    // A gap is known under the DM's id, so anything recorded for it would show.
    const wait = renderHook(() => useSlowmodeWait('dm-1', 30));
    act(() => {
      void result.current.sendMessage(payload);
    });
    expect(wait.result.current).toBeNull();
    await answer({ ok: true, messageId: 'dm-message-1' });
    expect(wait.result.current).toBeNull();
  });

  it('Send is unavailable while held, and says the wait when pressed', async () => {
    const { field } = setup();
    fireEvent.change(field(), { target: { value: 'first' } });
    fireEvent.keyDown(field(), { key: 'Enter' });
    await settle();
    // Nothing is announced until the send has settled.
    await act(async () => {
      await vi.advanceTimersByTimeAsync(200);
    });
    expect(announced()).not.toContain('Slow mode');
    await answer({ ok: true, messageId: 'm-1' });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(200);
    });
    expect(announced()).toContain('Slow mode: you can send again in');

    fireEvent.change(field(), { target: { value: 'next' } });
    const send = screen.getByRole('button', { name: 'Send message' });
    expect(send).toHaveAttribute('aria-disabled', 'true');
    expect(send).not.toHaveAttribute('aria-busy', 'true');
    fireEvent.click(send);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(200);
    });
    expect(announced()).toContain('Slow mode: you can send again in');
    expect(socket.emit).toHaveBeenCalledTimes(1);

    await act(async () => {
      await vi.advanceTimersByTimeAsync(30_000);
    });
    expect(send).not.toHaveAttribute('aria-disabled', 'true');
  });

  it('a GIF picked while held says why and is not sent', async () => {
    const onError = vi.fn();
    const send = vi.fn();
    const queryClient = createTestQueryClient();
    queryClient.setQueryData(channelsControllerFindAllForCommunityQueryKey({ path: { communityId: 'c-1' } }), [
      createChannel({ id: 'ch-1', name: 'lobby', communityId: 'c-1', slowmodeSeconds: 30 }),
    ]);
    const { result } = renderHook(
      () => useChannelComposer({ communityId: 'c-1', channelId: 'ch-1', inputRef: createRef(), send, onError, touch: false }),
      { wrapper: createTestWrapper({ queryClient, socket }) },
    );
    act(() => beginSlowmodeSend('ch-1')({ success: true }));
    await act(() => result.current.sendLink('https://example.com/cat.gif'));
    expect(send).not.toHaveBeenCalled();
    expect(onError).toHaveBeenCalledWith('Slow mode: you can send again in 30 s');
  });

  it('the GIF button is unavailable while held', async () => {
    const { queryClient } = setup();
    await act(async () => {
      queryClient.setQueryData(instanceControllerGetPublicSettingsQueryKey(), { gifSearchEnabled: true });
      beginSlowmodeSend('ch-1')({ success: true });
      await vi.advanceTimersByTimeAsync(200);
    });
    const gif = screen.getByRole('button', { name: 'Send a GIF' });
    expect(gif).toHaveAttribute('aria-disabled', 'true');
    await act(async () => {
      await vi.advanceTimersByTimeAsync(30_000);
    });
    expect(gif).not.toHaveAttribute('aria-disabled', 'true');
  });

  it('the hold ends when the reconnect wait times out', async () => {
    socket.connected = false;
    const { field } = setup();
    fireEvent.change(field(), { target: { value: 'offline' } });
    fireEvent.keyDown(field(), { key: 'Enter' });
    await settle();
    expect(slowmodeLine()).toBe('Slow mode: you can send again in 30 s');
    await act(async () => {
      await vi.advanceTimersByTimeAsync(5_000);
    });
    expect(socket.emit).not.toHaveBeenCalled();
    expect(slowmodeLine()).toBeNull();
    expect(announced()).not.toContain('Slow mode');
  });

  it.each([
    ['a refused send is held, and says so', 'refused' as const],
    ['an unanswered send goes through', 'unanswered' as const],
  ])('retry while waiting: %s', async (_name, how) => {
    const queryClient = createTestQueryClient();
    const { result } = renderHook(() => useSendMessage(VoiceSessionType.Channel), {
      wrapper: createTestWrapper({ queryClient, socket }),
    });
    const message = createMessage({
      id: 'optimistic-n-1',
      clientId: 'optimistic-n-1',
      clientNonce: 'n-1',
      channelId: 'ch-1',
      sendStatus: 'failed',
    });
    act(() => {
      void result.current.sendMessage({ ...message, attachments: [] });
    });
    if (how === 'refused') {
      await answer({ ok: false, error: { errorCode: ErrorCode.INTERNAL, message: 'no', retryable: true } });
    } else {
      await act(async () => {
        await vi.advanceTimersByTimeAsync(SEND_ACK_TIMEOUT_MS);
      });
      acks.shift();
    }
    // A composer has seen the gap, and another send starts the wait.
    renderHook(() => useSlowmodeWait('ch-1', 30));
    act(() => beginSlowmodeSend('ch-1')({ success: true }));
    const onHeld = vi.fn();
    act(() => {
      void retryOptimisticMessage(queryClient, result.current.sendMessage, message, onHeld);
    });
    await settle();
    if (how === 'refused') {
      expect(socket.emit).toHaveBeenCalledTimes(1);
      expect(onHeld).toHaveBeenCalledWith('Slow mode: you can send again in 30 s');
    } else {
      expect(socket.emit).toHaveBeenCalledTimes(2);
      expect(onHeld).not.toHaveBeenCalled();
      await answer({ ok: true, messageId: 'm-9' });
    }
  });

  it('a retry counts from the attempt that went unanswered', async () => {
    const queryClient = createTestQueryClient();
    const { result } = renderHook(() => useSendMessage(VoiceSessionType.Channel), {
      wrapper: createTestWrapper({ queryClient, socket }),
    });
    const wait = renderHook(() => useSlowmodeWait('ch-1', 30));
    const message = createMessage({
      id: 'optimistic-n-2',
      clientId: 'optimistic-n-2',
      clientNonce: 'n-2',
      channelId: 'ch-1',
      sendStatus: 'failed',
    });
    act(() => {
      void result.current.sendMessage({ ...message, attachments: [] });
    });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(SEND_ACK_TIMEOUT_MS);
    });
    acks.shift();
    await act(async () => {
      await vi.advanceTimersByTimeAsync(10_000);
    });
    act(() => {
      void retryOptimisticMessage(queryClient, result.current.sendMessage, message);
    });
    // The server answers with the message it stored 20 s ago.
    await answer({ ok: true, messageId: 'm-stored' });
    expect(wait.result.current).toBe('Slow mode: you can send again in 10 s');
  });
});
