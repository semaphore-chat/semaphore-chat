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
  userControllerGetProfileQueryKey,
  userControllerGetUserByIdQueryKey,
} from '../../../api-client/@tanstack/react-query.gen';
import type { ComposerAvailability } from '../../../hooks/useComposerAvailability';
import { useSendMessage } from '../../../hooks/useSendMessage';
import { VoiceSessionType } from '../../../contexts/VoiceContext';
import { clearComposerDrafts } from '../../../hooks/useComposerDraft';
import { beginSlowmodeSend, slowmodeWaitNow } from '../../../data/slowmode';
import { resetPendingUploadsForTests } from '../../../utils/pendingUploadStore';
import { resetAttachmentSendsForTests } from '../../../utils/attachmentSend';
import { SpanType } from '../../../types/message.type';
import {
  createChannel,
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
    act(() => {
      void result.current.sendMessage(payload);
    });
    await answer({ ok: true, messageId: 'dm-message-1' });
    expect(slowmodeWaitNow('dm-1', Date.now())).toBeNull();
  });
});
