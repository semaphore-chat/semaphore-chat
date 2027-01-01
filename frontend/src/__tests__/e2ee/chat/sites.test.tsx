/** Every place that puts something else than text into a DM, with an encrypted chat: no request is made. */
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { act, renderHook } from '@testing-library/react';
import { setE2eeNeed } from '../../../e2ee/device/need';
import { clearDmSends, configureDmSend } from '../../../data/chat/dmSend';
import { useShareClip } from '../../../data/clips';
import { useReplayCapture } from '../../../data/replayCapture';
import { useMessageActions } from '../../../data/chat/useMessageActions';
import { resetAttachmentSendsForTests, sendMessageWithAttachments, type AttachmentSendRuntime } from '../../../utils/attachmentSend';
import { listPendingUploads, resetPendingUploadsForTests } from '../../../utils/pendingUploadStore';
import { VoiceSessionType } from '../../../contexts/VoiceContext';
import { createMessage, createTestQueryClient, createTestWrapper } from '../../test-utils';

const CHAT = 'chat-1';
const h = vi.hoisted(() => ({
  snapshot: null as unknown,
  upload: vi.fn(),
  attach: vi.fn(),
  react: vi.fn(),
  share: vi.fn(),
  capture: vi.fn(),
}));
vi.mock('../../../utils/uploadFileWithProgress', async (o) => ({
  ...(await o<Record<string, unknown>>()),
  uploadFileWithProgress: h.upload,
}));
vi.mock('../../../api-client/sdk.gen', async (o) => ({
  ...(await o<Record<string, unknown>>()),
  messagesControllerAddAttachment: h.attach,
  livekitControllerCaptureReplayAsync: h.capture,
  livekitControllerGetMyClips: vi.fn(async () => ({ data: [] })),
  directMessagesControllerFindUserDmGroups: vi.fn(async () => ({ data: [] })),
  communityControllerFindAllMine: vi.fn(async () => ({ data: [] })),
}));
vi.mock('../../../api-client/@tanstack/react-query.gen', async (o) => ({
  ...(await o<Record<string, unknown>>()),
  messagesControllerAddReactionMutation: () => ({ mutationFn: h.react }),
  livekitControllerShareClipMutation: () => ({ mutationFn: h.share }),
  directMessagesControllerFindUserDmGroupsOptions: () => ({ queryKey: ['dms'], queryFn: async () => [] }),
  communityControllerFindAllMineOptions: () => ({ queryKey: ['mine'], queryFn: async () => [] }),
}));
vi.mock('../../../e2ee/device', async (o) => ({
  ...(await o<Record<string, unknown>>()),
  getE2eeSnapshot: () => h.snapshot,
  subscribeE2ee: () => () => {},
  e2eeOpenChat: vi.fn(),
}));
vi.mock('../../../utils/tokenService', async (o) => ({
  ...(await o<Record<string, unknown>>()),
  getAccessTokenUserId: () => 'me',
}));

const snap = (mode: 'readable' | 'encrypted') => ({
  phase: 'listed',
  why: null,
  leader: null,
  finishingUnknown: false,
  chats: {
    [CHAT]: { with: 'them', mode, turning: null, finishing: false, checked: true, seen: { encrypted: mode !== 'readable', restarts: {} } },
  },
});

let queryClient: ReturnType<typeof createTestQueryClient>;
const wrapper = () => createTestWrapper({ queryClient });
const settle = () => new Promise((resolve) => setTimeout(resolve, 20));

beforeEach(() => {
  vi.clearAllMocks();
  clearDmSends();
  resetAttachmentSendsForTests();
  resetPendingUploadsForTests();
  queryClient = createTestQueryClient();
  setE2eeNeed('engine');
  h.snapshot = snap('encrypted');
  configureDmSend(async () => ({ isGroup: false, other: 'them' }));
  h.upload.mockResolvedValue({ id: 'file-1' });
  h.attach.mockResolvedValue({ data: createMessage({ id: 'msg-1' }) });
  h.react.mockResolvedValue({ id: 'm1', reactions: [] });
  h.share.mockResolvedValue({});
  h.capture.mockResolvedValue({ data: { jobId: 'job-1' } });
});

const sendFile = () =>
  sendMessageWithAttachments({
    runtime: { queryClient, contextType: VoiceSessionType.Dm, contextId: CHAT, notifyError: vi.fn(), seedFileBlob: vi.fn() } as AttachmentSendRuntime,
    payload: {
      directMessageGroupId: CHAT,
      authorId: 'me',
      spans: [],
      attachments: [],
      reactions: [],
      sentAt: '2026-09-22T18:30:00.000Z',
    },
    files: [new File(['x'], 'x.png', { type: 'image/png' })],
    send: async () => ({ success: true, messageId: 'msg-1' }),
  });

describe('into an encrypted chat', () => {
  it('a file: nothing readable is uploaded, and nothing is attached', async () => {
    h.upload.mockResolvedValue({ id: 'file-1' });
    await sendFile();
    await settle();
    for (const [file, options] of h.upload.mock.calls) {
      expect(options.resourceType).toBe('ENCRYPTED_ATTACHMENT');
      expect(file.name).toBe('file');
    }
    expect(h.attach).not.toHaveBeenCalled();
  });

  it('a file whose chat turns on while it uploads: not attached', async () => {
    h.snapshot = snap('readable');
    h.upload.mockImplementation(async () => {
      h.snapshot = snap('encrypted');
      return { id: 'file-1' };
    });
    await sendFile();
    await settle();
    expect(h.upload).toHaveBeenCalledTimes(1);
    expect(h.attach).not.toHaveBeenCalled();
  });

  const react = async () => {
    const message = createMessage({ id: 'm1', channelId: null, directMessageGroupId: CHAT, reactions: [] });
    const hook = renderHook(() => useMessageActions(message, 'me'), { wrapper: wrapper() });
    await act(async () => {
      await hook.result.current.handleReactionClick('+1');
      await settle();
    });
  };
  const share = async () => {
    const hook = renderHook(() => useShareClip({ open: true, clipId: 'clip-1', onClose: () => {} }), { wrapper: wrapper() });
    act(() => {
      hook.result.current.setDestination('dm');
      hook.result.current.setDmGroupId(CHAT);
    });
    await act(async () => {
      await hook.result.current.share();
      await settle();
    });
  };
  const capture = async () => {
    const onClose = () => {};
    const hook = renderHook(() => useReplayCapture({ open: true, communityId: undefined, onClose }), { wrapper: wrapper() });
    act(() => {
      hook.result.current.setDestination('dm');
      hook.result.current.setDmGroupId(CHAT);
    });
    await act(async () => {
      await hook.result.current.capture();
      await settle();
    });
  };

  it.each([
    ['a reaction', react, h.react],
    ['a shared clip', share, h.share],
    ['a captured replay', capture, h.capture],
  ])('%s: no request; into a readable chat it goes', async (_name, go, request) => {
    await go();
    expect(request).not.toHaveBeenCalled();
    h.snapshot = snap('readable');
    await go();
    expect(request).toHaveBeenCalledTimes(1);
  });
});
