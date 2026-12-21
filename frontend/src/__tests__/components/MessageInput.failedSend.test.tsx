/**
 * A send that fails with no optimistic row (a list detached from the live
 * edge, #833), through the real path: MessageInput, useMessageFileUpload and
 * the socket's ack.
 */
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { act, screen, waitFor } from '@testing-library/react';
import { createInfiniteData, createMessage, createMockSocket, createTestQueryClient, renderWithProviders } from '../test-utils';
import MessageInput from '../../components/Message/MessageInput';
import { useMessageFileUpload } from '../../hooks/useMessageFileUpload';
import { FileCacheProvider } from '../../contexts/AvatarCacheContext';
import { VoiceSessionType } from '../../contexts/VoiceContext';
import { channelMessagesQueryKey } from '../../utils/messageQueryKeys';
import { endLocalSession } from '../../utils/endLocalSession';
import { composerDraftStorageKey } from '../../hooks/useComposerDraft';
import { getPendingUpload, clearPendingUploads } from '../../utils/pendingUploadStore';

vi.mock('../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});
vi.mock('../../hooks/useCurrentUser', () => ({
  useCurrentUser: () => ({ user: { id: 'me', username: 'me' }, isLoading: false, isError: false, error: null }),
}));
vi.mock('../../utils/uploadFileWithProgress', () => ({
  UploadAbortedError: class extends Error {},
  uploadFileWithProgress: vi.fn(() => new Promise(() => {})),
}));
vi.mock('../../components/Message/EmojiPicker', () => ({ EmojiPickerPopover: () => null }));
vi.mock('../../components/Message/GifPicker', () => ({ GifPickerPopover: () => null }));
vi.mock('../../hooks/useResponsive', () => ({
  useResponsive: () => ({
    isTouchDevice: false,
    shouldUseTouchUI: false,
    isMobile: false,
    isTablet: false,
    isDesktop: true,
    deviceType: 'desktop',
  }),
}));

const queryKey = channelMessagesQueryKey('ch-1');
const refused = { ok: false, error: { errorCode: 'INTERNAL', message: 'Server down' } };
const onError = vi.fn();

interface Sent {
  payload: { clientNonce: string };
  ack: (answer: unknown) => void;
}

function Composer() {
  const { handleSendMessage } = useMessageFileUpload({
    contextType: VoiceSessionType.Channel,
    contextId: 'ch-1',
    authorId: 'me',
    onError,
  });
  return (
    <MessageInput
      contextType={VoiceSessionType.Channel}
      contextId="ch-1"
      userMentions={[]}
      onSendMessage={handleSendMessage}
    />
  );
}

const detachedData = (messages = [createMessage({ id: 'stale-1', channelId: 'ch-1' })]) => ({
  ...createInfiniteData(messages),
  pageParams: ['cursor-uuid'],
});

function setup() {
  const sent: Sent[] = [];
  const socket = createMockSocket();
  socket.emit.mockImplementation((event: string, ...[payload, ack]: unknown[]) => {
    if (ack && event.startsWith('send')) sent.push({ payload, ack } as Sent);
  });
  const queryClient = createTestQueryClient();
  queryClient.setQueryData(queryKey, detachedData());
  const view = renderWithProviders(
    <FileCacheProvider>
      <Composer />
    </FileCacheProvider>,
    { queryClient, socket },
  );
  const attach = (name: string) =>
    view.user.upload(
      view.container.querySelector('input[type="file"]') as HTMLInputElement,
      new File(['x'], name, { type: 'application/pdf' }),
    );
  return { ...view, sent, attach };
}

const input = () => screen.getByPlaceholderText('Type a message...') as HTMLTextAreaElement;
const answer = (send: Sent, value: unknown) => act(async () => send.ack(value));

describe('MessageInput — a failed send in a detached list', () => {
  beforeEach(() => {
    sessionStorage.clear();
    clearPendingUploads();
    onError.mockReset();
  });

  it('gives the caption and the files back', async () => {
    const { user, sent, attach } = setup();
    await attach('notes.pdf');
    await user.type(input(), 'keep me{Enter}');
    await waitFor(() => expect(sent).toHaveLength(1));
    expect(screen.queryByTitle('notes.pdf')).not.toBeInTheDocument();

    await answer(sent[0], refused);

    expect(input()).toHaveValue('keep me');
    expect(await screen.findByTitle('notes.pdf')).toBeInTheDocument();
    expect(onError).toHaveBeenCalledWith('Server down');
  });

  it('puts failed text before what was typed meanwhile', async () => {
    const { user, sent } = setup();
    await user.type(input(), 'first{Enter}');
    await waitFor(() => expect(sent).toHaveLength(1));
    await user.type(input(), 'typing');

    await answer(sent[0], refused);

    expect(input()).toHaveValue('first\ntyping');
  });

  it('neither restores nor reports a send the loaded list shows was saved', async () => {
    const { user, sent, attach, queryClient } = setup();
    await attach('notes.pdf');
    await user.type(input(), 'saved{Enter}');
    await waitFor(() => expect(sent).toHaveLength(1));
    // The echo reset the window to the live edge, and the refetched page has the message.
    const saved = createMessage({ id: 'real-1', channelId: 'ch-1', clientNonce: sent[0].payload.clientNonce });
    act(() => void queryClient.setQueryData(queryKey, createInfiniteData([saved])));

    await answer(sent[0], refused);

    expect(input()).toHaveValue('');
    expect(screen.queryByTitle('notes.pdf')).not.toBeInTheDocument();
    expect(onError).not.toHaveBeenCalled();
    // Its files still go up, to the saved message.
    expect(getPendingUpload('real-1') ?? getPendingUpload(`pending-${sent[0].payload.clientNonce}`)).toMatchObject({
      messageId: 'real-1',
    });
  });

  it('does the same for a text-only send', async () => {
    const { user, sent, queryClient } = setup();
    await user.type(input(), 'saved{Enter}');
    await waitFor(() => expect(sent).toHaveLength(1));
    const saved = createMessage({ id: 'real-1', channelId: 'ch-1', clientNonce: sent[0].payload.clientNonce });
    act(() => void queryClient.setQueryData(queryKey, createInfiniteData([saved])));

    await answer(sent[0], refused);

    expect(input()).toHaveValue('');
    expect(onError).not.toHaveBeenCalled();
  });

  it('resends unchanged restored text and files with the same nonce, changed text with a new one', async () => {
    const { user, sent, attach } = setup();
    await attach('notes.pdf');
    await user.type(input(), 'again{Enter}');
    await waitFor(() => expect(sent).toHaveLength(1));
    await answer(sent[0], refused);

    await user.type(input(), '{Enter}');
    await waitFor(() => expect(sent).toHaveLength(2));
    expect(sent[1].payload.clientNonce).toBe(sent[0].payload.clientNonce);
    await answer(sent[1], refused);

    await user.type(input(), '!{Enter}');
    await waitFor(() => expect(sent).toHaveLength(3));
    expect(sent[2].payload.clientNonce).not.toBe(sent[0].payload.clientNonce);
  });

  it('writes nothing back once the session that sent it has ended', async () => {
    const { user, sent, queryClient, unmount } = setup();
    await user.type(input(), 'private{Enter}');
    await waitFor(() => expect(sent).toHaveLength(1));
    unmount();
    endLocalSession(queryClient);

    await answer(sent[0], refused);

    expect(sessionStorage.getItem(composerDraftStorageKey('channel:ch-1'))).toBeNull();
  });
});
