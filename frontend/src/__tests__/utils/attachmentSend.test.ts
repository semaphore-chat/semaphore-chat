import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';
import type { InfiniteData } from '@tanstack/react-query';

// Uploads and the REST calls are faked; everything else (cache updaters,
// store, reconciliation) is the real code.
const uploads: {
  file: File;
  resourceId: string | null | undefined;
  onProgress?: (fraction: number) => void;
  signal?: AbortSignal;
  resolve: (value: { id: string }) => void;
  reject: (error: unknown) => void;
}[] = [];

vi.mock('../../utils/uploadFileWithProgress', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../utils/uploadFileWithProgress')>();
  return {
    ...actual,
    uploadFileWithProgress: vi.fn(
      (file: File, options: { resourceId?: string | null; onProgress?: (f: number) => void; signal?: AbortSignal }) =>
        new Promise((resolve, reject) => {
          uploads.push({ file, resourceId: options.resourceId, onProgress: options.onProgress, signal: options.signal, resolve, reject });
          options.signal?.addEventListener('abort', () => reject(new actual.UploadAbortedError()));
        }),
    ),
  };
});

const addAttachment = vi.fn();
const removeMessage = vi.fn();
vi.mock('../../api-client/sdk.gen', () => ({
  messagesControllerAddAttachment: (...args: unknown[]) => addAttachment(...args),
  messagesControllerRemove: (...args: unknown[]) => removeMessage(...args),
}));

import {
  sendMessageWithAttachments,
  sendUnlistedWithAttachments,
  retryAttachment,
  removeAttachment,
  startAttachmentUploads,
  discardAttachmentSend,
  abortAllAttachmentSends,
  releaseAllAttachmentSends,
  resetAttachmentSendsForTests,
  type AttachmentSendRuntime,
} from '../../utils/attachmentSend';
import { getPendingUpload, listPendingUploads, resetPendingUploadsForTests } from '../../utils/pendingUploadStore';
import { setElectronAPIOverride } from '../../utils/electronBridge';
import { clearSessionCaches } from '../../utils/clearSessionCaches';
import { uploadFileWithProgress, UploadHttpError } from '../../utils/uploadFileWithProgress';
import { shouldShowUpdate, setUpdateAvailable, _resetSwUpdateForTests } from '../../utils/swUpdate';
import { threadsControllerGetRepliesQueryKey } from '../../api-client/@tanstack/react-query.gen';
import { VoiceSessionType } from '../../contexts/VoiceContext';
import { channelMessagesQueryKey, dmMessagesQueryKey } from '../../utils/messageQueryKeys';
import { handleNewMessage } from '../../socket-hub/handlers/messageHandlers';
import type { PaginatedMessagesResponseDto } from '../../api-client';
import {
  createTestQueryClient,
  createInfiniteData,
  createMessage,
  createFileMetadata,
  createFakeElectronAPI,
} from '../test-utils';
import type { Message } from '../../types/message.type';
import type { NewMessagePayload, SendMessageResult } from '../../hooks/useSendMessage';

let queryClient: ReturnType<typeof createTestQueryClient>;
const notifyError = vi.fn();
const seedFileBlob = vi.fn();

const channelKey = channelMessagesQueryKey('ch-1');

function runtime(contextType = VoiceSessionType.Channel, contextId = 'ch-1'): AttachmentSendRuntime {
  return { queryClient, contextType, contextId, notifyError, seedFileBlob };
}

function payload(text = 'look at these', extra: Partial<NewMessagePayload> = {}): NewMessagePayload {
  return {
    channelId: 'ch-1',
    authorId: 'me',
    spans: [{ type: 'PLAINTEXT' as never, text }],
    attachments: [],
    reactions: [],
    sentAt: '2026-09-22T18:30:00.000Z',
    ...extra,
  };
}

function files(): File[] {
  return [
    new File(['png-bytes'], 'photo.png', { type: 'image/png' }),
    new File(['pdf-bytes-longer'], 'report.pdf', { type: 'application/pdf' }),
  ];
}

function cacheMessages(key: readonly unknown[] = channelKey): Message[] {
  const data = queryClient.getQueryData<InfiniteData<PaginatedMessagesResponseDto>>(key);
  return (data?.pages.flatMap((p) => p.messages) ?? []) as unknown as Message[];
}

const ack = (messageId: string) => vi.fn(async (): Promise<SendMessageResult> => ({ success: true, messageId }));

/** Server copy of msg-1 with the given files attached (what POST /attachments answers). */
function serverMessage(attached: { id: string; filename: string; mimeType: string }[], pendingAttachments = 0): Message {
  return createMessage({
    id: 'msg-1',
    channelId: 'ch-1',
    authorId: 'me',
    spans: [{ type: 'PLAINTEXT' as never, text: 'look at these' }],
    attachments: attached.map((a) => createFileMetadata(a)),
    pendingAttachments,
  });
}

async function flush() {
  for (let i = 0; i < 5; i++) await Promise.resolve();
}

beforeEach(() => {
  uploads.length = 0;
  vi.clearAllMocks();
  queryClient = createTestQueryClient();
  queryClient.setQueryData(channelKey, createInfiniteData([]));
  addAttachment.mockImplementation(async ({ body }: { body: { fileId?: string } }) => ({
    data: serverMessage(body.fileId ? [{ id: body.fileId, filename: 'x', mimeType: 'image/png' }] : []),
  }));
  removeMessage.mockResolvedValue({ data: undefined });
  URL.createObjectURL = vi.fn(() => 'blob:preview');
  URL.revokeObjectURL = vi.fn();
});

afterEach(() => {
  resetAttachmentSendsForTests();
  resetPendingUploadsForTests();
});

describe('sendMessageWithAttachments', () => {
  it('shows a pending row with the files waiting before the server acks', async () => {
    const send = vi.fn(() => new Promise<SendMessageResult>(() => {}));
    void sendMessageWithAttachments({ runtime: runtime(), payload: payload(), files: files(), send });

    const [row] = cacheMessages();
    expect(row.sendStatus).toBe('pending');
    expect(row.clientId).toBe(row.id);
    expect(row.pendingAttachments).toBe(2);
    expect(row.attachments).toEqual([]);
    expect(send).toHaveBeenCalledWith(expect.objectContaining({ pendingAttachments: 2, attachments: [] }));

    const entry = getPendingUpload(row.clientId);
    expect(entry?.messageId).toBeNull();
    expect(entry?.files.map((f) => [f.name, f.status])).toEqual([
      ['photo.png', 'waiting'],
      ['report.pdf', 'waiting'],
    ]);
    // Thumbnail URL for the image only.
    expect(entry?.files[0].previewUrl).toBe('blob:preview');
    expect(entry?.files[1].previewUrl).toBeNull();
    expect(uploadFileWithProgress).not.toHaveBeenCalled();
  });

  it('works the same in a DM', async () => {
    const dmKey = dmMessagesQueryKey('dm-1');
    queryClient.setQueryData(dmKey, createInfiniteData([]));
    const send = ack('msg-1');
    await sendMessageWithAttachments({
      runtime: runtime(VoiceSessionType.Dm, 'dm-1'),
      payload: payload('hi', { channelId: undefined, directMessageGroupId: 'dm-1' }),
      files: files(),
      send,
    });
    const [row] = cacheMessages(dmKey);
    expect(row.id).toBe('msg-1');
    expect(row.directMessageGroupId).toBe('dm-1');
    expect(uploads.map((u) => u.resourceId)).toEqual(['msg-1', 'msg-1']);
  });

  it('uploads every file once acked, tracks progress, attaches and reconciles without losing the clientId', async () => {
    const result = await sendMessageWithAttachments({ runtime: runtime(), payload: payload(), files: files(), send: ack('msg-1') });
    expect(result).toEqual({ success: true, messageId: 'msg-1' });

    const [row] = cacheMessages();
    const clientId = row.clientId!;
    expect(row.id).toBe('msg-1');
    expect(row.sendStatus).toBeUndefined();
    expect(getPendingUpload('msg-1')?.clientId).toBe(clientId);

    expect(uploads).toHaveLength(2);
    expect(uploads[0].resourceId).toBe('msg-1');
    uploads[0].onProgress?.(0.426);
    expect(getPendingUpload(clientId)?.files[0]).toMatchObject({ status: 'uploading', progress: 0.42 });

    uploads[0].resolve({ id: 'file-a' });
    await flush();
    expect(addAttachment).toHaveBeenCalledWith(expect.objectContaining({ path: { id: 'msg-1' }, body: { fileId: 'file-a' } }));
    expect(seedFileBlob).toHaveBeenCalledWith('file-a', expect.any(File));
    const afterFirst = cacheMessages()[0];
    expect(afterFirst.attachments.map((a) => a.id)).toEqual(['file-a']);
    expect(afterFirst.clientId).toBe(clientId);
    expect(getPendingUpload(clientId)?.files.map((f) => f.status)).toEqual(['done', 'uploading']);

    uploads[1].resolve({ id: 'file-b' });
    await flush();
    // Every file attached: the entry is gone and its thumbnail URLs revoked.
    expect(getPendingUpload(clientId)).toBeUndefined();
    expect(URL.revokeObjectURL).toHaveBeenCalledWith('blob:preview');
  });

  it('attaches one file at a time per message', async () => {
    let releaseFirst: () => void = () => {};
    addAttachment.mockImplementationOnce(
      ({ body }: { body: { fileId: string } }) =>
        new Promise((resolve) => {
          releaseFirst = () => resolve({ data: serverMessage([{ id: body.fileId, filename: 'a', mimeType: 'image/png' }]) });
        }),
    );
    await sendMessageWithAttachments({ runtime: runtime(), payload: payload(), files: files(), send: ack('msg-1') });
    uploads[0].resolve({ id: 'file-a' });
    uploads[1].resolve({ id: 'file-b' });
    await flush();
    expect(addAttachment).toHaveBeenCalledTimes(1);
    releaseFirst();
    await flush();
    expect(addAttachment).toHaveBeenCalledTimes(2);
  });

  it('a failed send marks the row failed and keeps its files waiting', async () => {
    const send = vi.fn(async (): Promise<SendMessageResult> => ({ success: false, error: new Error('timed out') }));
    await sendMessageWithAttachments({ runtime: runtime(), payload: payload(), files: files(), send });
    const [row] = cacheMessages();
    expect(row.sendStatus).toBe('failed');
    expect(getPendingUpload(row.clientId)?.files.every((f) => f.status === 'waiting')).toBe(true);
    expect(uploadFileWithProgress).not.toHaveBeenCalled();
    expect(notifyError).not.toHaveBeenCalled();

    // A resend that succeeds starts the uploads (see useOptimisticMessageRetry).
    startAttachmentUploads(row.clientId!, 'msg-1');
    expect(uploads).toHaveLength(2);
  });

  it('in a window detached from the live edge: no row; a failure is a toast and the files are dropped', async () => {
    queryClient.setQueryData(channelKey, { pages: [{ messages: [] }], pageParams: ['older-cursor'] });
    const send = vi.fn(async (): Promise<SendMessageResult> => ({ success: false, error: new Error('Socket not connected') }));
    await sendMessageWithAttachments({ runtime: runtime(), payload: payload(), files: files(), send });
    expect(cacheMessages()).toHaveLength(0);
    expect(notifyError).toHaveBeenCalledWith('Socket not connected');
  });

  it('reconciles with an echo that beats the ack, and a late echo can start the uploads', async () => {
    let resolveSend: (r: SendMessageResult) => void = () => {};
    const send = vi.fn(() => new Promise<SendMessageResult>((r) => { resolveSend = r; }));
    void sendMessageWithAttachments({ runtime: runtime(), payload: payload(), files: files(), send });
    const { clientId, clientNonce } = cacheMessages()[0];

    await handleNewMessage({ message: { ...serverMessage([], 2), clientNonce } as never }, queryClient);
    const [row] = cacheMessages();
    expect(row.id).toBe('msg-1');
    expect(row.clientId).toBe(clientId);

    resolveSend({ success: true, messageId: 'msg-1' });
    await flush();
    expect(cacheMessages()).toHaveLength(1);
    expect(uploads).toHaveLength(2);
  });
});

describe('failures, retry, remove and cancel', () => {
  async function sendAndFailFirstUpload() {
    await sendMessageWithAttachments({ runtime: runtime(), payload: payload(), files: files(), send: ack('msg-1') });
    const clientId = cacheMessages()[0].clientId!;
    uploads[0].reject(new Error('Network error while uploading'));
    await flush();
    return clientId;
  }

  it('a failed upload marks that file failed and says so', async () => {
    const clientId = await sendAndFailFirstUpload();
    expect(getPendingUpload(clientId)?.files[0]).toMatchObject({ status: 'failed', error: 'Network error while uploading' });
    expect(notifyError).toHaveBeenCalledWith("Couldn't upload photo.png: Network error while uploading");
  });

  it('Retry re-uploads just that file and completes the message', async () => {
    const clientId = await sendAndFailFirstUpload();
    uploads[1].resolve({ id: 'file-b' });
    await flush();

    void retryAttachment(clientId, 'f0');
    expect(uploads).toHaveLength(3);
    expect(uploads[2].file.name).toBe('photo.png');
    expect(getPendingUpload(clientId)?.files[0].status).toBe('uploading');
    uploads[2].resolve({ id: 'file-a' });
    await flush();
    expect(addAttachment).toHaveBeenLastCalledWith(expect.objectContaining({ body: { fileId: 'file-a' } }));
    expect(getPendingUpload(clientId)).toBeUndefined();
  });

  it('Retry after a failed attach only re-attaches (no second upload)', async () => {
    addAttachment.mockRejectedValueOnce({ statusCode: 500, message: 'Internal server error' });
    await sendMessageWithAttachments({ runtime: runtime(), payload: payload(), files: files().slice(0, 1), send: ack('msg-1') });
    const clientId = cacheMessages()[0].clientId!;
    uploads[0].resolve({ id: 'file-a' });
    await flush();
    expect(getPendingUpload(clientId)?.files[0]).toMatchObject({ status: 'failed', fileId: 'file-a', error: 'Internal server error' });

    await retryAttachment(clientId, 'f0');
    expect(uploads).toHaveLength(1);
    expect(addAttachment).toHaveBeenCalledTimes(2);
    expect(getPendingUpload(clientId)).toBeUndefined();
  });

  it('Retry after the server released the upload uploads it again', async () => {
    addAttachment.mockRejectedValueOnce({ statusCode: 403, errorCode: 'FILE_NOT_OWNED', message: 'You can only attach files you uploaded' });
    await sendMessageWithAttachments({ runtime: runtime(), payload: payload(), files: files().slice(0, 1), send: ack('msg-1') });
    const clientId = cacheMessages()[0].clientId!;
    uploads[0].resolve({ id: 'file-a' });
    await flush();

    void retryAttachment(clientId, 'f0');
    expect(uploads).toHaveLength(2);
    uploads[1].resolve({ id: 'file-b' });
    await flush();
    expect(addAttachment).toHaveBeenLastCalledWith(expect.objectContaining({ body: { fileId: 'file-b' } }));
    expect(getPendingUpload(clientId)).toBeUndefined();
  });

  it('Remove drops the failed file and releases its slot; the message keeps its text', async () => {
    const clientId = await sendAndFailFirstUpload();
    await removeAttachment(clientId, 'f0');
    expect(addAttachment).toHaveBeenCalledWith(expect.objectContaining({ path: { id: 'msg-1' }, body: {} }));
    expect(getPendingUpload(clientId)?.files.map((f) => f.name)).toEqual(['report.pdf']);
    expect(removeMessage).not.toHaveBeenCalled();
    expect(cacheMessages()).toHaveLength(1);
  });

  it('removing the only file of a message without text deletes the message', async () => {
    await sendMessageWithAttachments({ runtime: runtime(), payload: payload(''), files: files().slice(0, 1), send: ack('msg-1') });
    const clientId = cacheMessages()[0].clientId!;
    uploads[0].reject(new Error('File too large'));
    await flush();

    await removeAttachment(clientId, 'f0');
    expect(removeMessage).toHaveBeenCalledWith(expect.objectContaining({ path: { id: 'msg-1' } }));
    expect(cacheMessages()).toHaveLength(0);
    expect(getPendingUpload(clientId)).toBeUndefined();
  });

  it('Cancel aborts an upload in progress and drops the file', async () => {
    await sendMessageWithAttachments({ runtime: runtime(), payload: payload(), files: files(), send: ack('msg-1') });
    const clientId = cacheMessages()[0].clientId!;
    uploads[1].onProgress?.(0.3);

    await removeAttachment(clientId, 'f1');
    expect(uploads[1].signal?.aborted).toBe(true);
    expect(addAttachment).toHaveBeenCalledWith(expect.objectContaining({ body: {} }));
    await flush();
    // Aborting isn't reported as a failure.
    expect(notifyError).not.toHaveBeenCalled();
    expect(getPendingUpload(clientId)?.files.map((f) => f.name)).toEqual(['photo.png']);

    uploads[0].resolve({ id: 'file-a' });
    await flush();
    expect(getPendingUpload(clientId)).toBeUndefined();
  });

  it('forgets the uploads when the message was deleted meanwhile (attach answers 404)', async () => {
    addAttachment.mockRejectedValueOnce({ statusCode: 404, message: 'Not Found' });
    await sendMessageWithAttachments({ runtime: runtime(), payload: payload(), files: files().slice(0, 1), send: ack('msg-1') });
    const clientId = cacheMessages()[0].clientId!;
    uploads[0].resolve({ id: 'file-a' });
    await flush();
    expect(getPendingUpload(clientId)).toBeUndefined();
    expect(notifyError).not.toHaveBeenCalled();
  });

  it('discardAttachmentSend aborts and forgets everything', async () => {
    await sendMessageWithAttachments({ runtime: runtime(), payload: payload(), files: files(), send: ack('msg-1') });
    const clientId = cacheMessages()[0].clientId!;
    discardAttachmentSend(clientId);
    expect(uploads.every((u) => u.signal?.aborted)).toBe(true);
    expect(getPendingUpload(clientId)).toBeUndefined();
  });

  it('keeps uploading after the conversation is left (nothing depends on a mounted component)', async () => {
    await sendMessageWithAttachments({ runtime: runtime(), payload: payload(), files: files().slice(0, 1), send: ack('msg-1') });
    const clientId = cacheMessages()[0].clientId!;
    // The query is gone (left the channel and it was garbage-collected).
    queryClient.removeQueries({ queryKey: channelKey });
    uploads[0].resolve({ id: 'file-a' });
    await flush();
    expect(addAttachment).toHaveBeenCalledWith(expect.objectContaining({ body: { fileId: 'file-a' } }));
    expect(getPendingUpload(clientId)).toBeUndefined();
  });

  describe('on sign-out', () => {
    it('abortAllAttachmentSends aborts every upload of every message and empties the store', async () => {
      await sendMessageWithAttachments({ runtime: runtime(), payload: payload(), files: files(), send: ack('msg-1') });
      await sendMessageWithAttachments({ runtime: runtime(), payload: payload('again'), files: files().slice(0, 1), send: ack('msg-2') });
      expect(uploads).toHaveLength(3);
      expect(listPendingUploads()).toHaveLength(2);

      abortAllAttachmentSends();

      expect(uploads.every((u) => u.signal?.aborted)).toBe(true);
      expect(listPendingUploads()).toEqual([]);
    });

    it('clearSessionCaches drops the pending uploads and shows no failure for the aborted ones', async () => {
      await sendMessageWithAttachments({ runtime: runtime(), payload: payload(), files: files(), send: ack('msg-1') });

      clearSessionCaches(queryClient);
      await flush();

      expect(uploads.every((u) => u.signal?.aborted)).toBe(true);
      expect(listPendingUploads()).toEqual([]);
      expect(notifyError).not.toHaveBeenCalled();
    });

    it('an upload that finishes after sign-out is not attached to the message', async () => {
      await sendMessageWithAttachments({ runtime: runtime(), payload: payload(), files: files().slice(0, 1), send: ack('msg-1') });

      clearSessionCaches(queryClient);
      uploads[0].resolve({ id: 'file-a' });
      await flush();

      expect(addAttachment).not.toHaveBeenCalled();
      expect(listPendingUploads()).toEqual([]);
    });
  });
});

describe('sendUnlistedWithAttachments (a thread reply)', () => {
  it('sends with the pending count, writes no row, and uploads to the reply found by its server id', async () => {
    const send = vi.fn(async (_pending: number) => 'reply-1');
    const id = await sendUnlistedWithAttachments({ runtime: runtime(), files: files(), hasText: true, send });
    expect(id).toBe('reply-1');
    expect(send).toHaveBeenCalledWith(2);
    expect(cacheMessages()).toEqual([]);
    const entry = getPendingUpload('reply-1');
    expect(entry?.messageId).toBe('reply-1');
    expect(entry?.files.map((f) => f.status)).toEqual(['uploading', 'uploading']);
    expect(uploads.map((u) => u.resourceId)).toEqual(['reply-1', 'reply-1']);
  });

  it('a reply that was not sent forgets its files', async () => {
    const id = await sendUnlistedWithAttachments({ runtime: runtime(), files: files(), hasText: true, send: async () => null });
    expect(id).toBeNull();
    expect(listPendingUploads()).toEqual([]);
    expect(uploads).toEqual([]);
  });
});

describe('leaving while files upload', () => {
  const leaveWarns = () => {
    const event = new Event('beforeunload', { cancelable: true });
    window.dispatchEvent(event);
    return event.defaultPrevented;
  };

  it('warns and holds the web update while files are uploading, and not otherwise', async () => {
    _resetSwUpdateForTests();
    setUpdateAvailable(true);
    expect(leaveWarns()).toBe(false);
    await sendMessageWithAttachments({ runtime: runtime(), payload: payload(), files: files().slice(0, 1), send: ack('msg-1') });
    expect(leaveWarns()).toBe(true);
    expect(shouldShowUpdate()).toBe(false);
    uploads[0].resolve({ id: 'file-a' });
    await flush();
    expect(leaveWarns()).toBe(false);
    expect(shouldShowUpdate()).toBe(true);
  });

  it('on desktop, where the warning would silently block quitting, only holds the web update', async () => {
    setElectronAPIOverride(createFakeElectronAPI());
    _resetSwUpdateForTests();
    setUpdateAvailable(true);
    await sendMessageWithAttachments({ runtime: runtime(), payload: payload(), files: files(), send: ack('msg-1') });
    expect(leaveWarns()).toBe(false);
    expect(shouldShowUpdate()).toBe(false);
  });

  it('does not warn for files of a send that failed', async () => {
    await sendMessageWithAttachments({
      runtime: runtime(), payload: payload(), files: files(), send: async () => ({ success: false }),
    });
    expect(leaveWarns()).toBe(false);
  });

  it('sign-out releases the slots and deletes a message left empty', async () => {
    await sendMessageWithAttachments({ runtime: runtime(), payload: payload(''), files: files(), send: ack('msg-1') });
    await releaseAllAttachmentSends();
    expect(addAttachment.mock.calls.map(([o]) => o.body)).toEqual([{}, {}]);
    expect(removeMessage).toHaveBeenCalledWith(expect.objectContaining({ path: { id: 'msg-1' } }));
    expect(uploads.every((u) => u.signal?.aborted)).toBe(true);
    expect(listPendingUploads()).toEqual([]);
  });

  describe('sign-out while the send is unanswered', () => {
    afterEach(() => vi.useRealTimers());

    const unanswered = (text = '') => {
      let answer: (result: SendMessageResult) => void = () => {};
      const send = () => new Promise<SendMessageResult>((resolve) => (answer = resolve));
      const sent = sendMessageWithAttachments({ runtime: runtime(), payload: payload(text), files: files(), send });
      return { sent, answer: (result: SendMessageResult) => answer(result) };
    };

    it('waits for the answer, then releases by its id, uploading nothing', async () => {
      const { sent, answer } = unanswered();
      const released = releaseAllAttachmentSends();
      await flush();
      expect(addAttachment).not.toHaveBeenCalled();

      answer({ success: true, messageId: 'msg-1' });
      await Promise.all([sent, released]);
      expect(uploads).toEqual([]);
      expect(addAttachment.mock.calls.map(([o]) => [o.path.id, o.body])).toEqual([['msg-1', {}], ['msg-1', {}]]);
      expect(removeMessage).toHaveBeenCalledWith(expect.objectContaining({ path: { id: 'msg-1' } }));
      expect(listPendingUploads()).toEqual([]);
    });

    it('does the same for a thread reply', async () => {
      let answer: (id: string) => void = () => {};
      const sent = sendUnlistedWithAttachments({
        runtime: runtime(), files: files().slice(0, 1), hasText: true, send: () => new Promise((r) => (answer = r)),
      });
      const released = releaseAllAttachmentSends();
      answer('reply-1');
      await Promise.all([sent, released]);
      expect(uploads).toEqual([]);
      expect(addAttachment.mock.calls.map(([o]) => [o.path.id, o.body])).toEqual([['reply-1', {}]]);
      expect(removeMessage).not.toHaveBeenCalled();
    });

    it('releases a message whose echo came but whose ack did not', async () => {
      const { sent, answer } = unanswered('words');
      const clientId = listPendingUploads()[0].clientId;
      const released = releaseAllAttachmentSends();
      startAttachmentUploads(clientId, 'msg-1'); // the row turned real
      answer({ success: false, error: new Error('timed out') });
      await Promise.all([sent, released]);
      expect(uploads).toEqual([]);
      expect(addAttachment).toHaveBeenCalledTimes(2);
    });

    it('has nothing to release when the send is refused', async () => {
      const { sent, answer } = unanswered();
      const released = releaseAllAttachmentSends();
      answer({ success: false, error: new Error('refused') });
      await Promise.all([sent, released]);
      expect(addAttachment).not.toHaveBeenCalled();
      expect(listPendingUploads()).toEqual([]);
    });

    it('gives up after 5 s without an answer', async () => {
      vi.useFakeTimers();
      unanswered();
      let done = false;
      void releaseAllAttachmentSends().then(() => (done = true));
      await vi.advanceTimersByTimeAsync(4900);
      expect(done).toBe(false);
      await vi.advanceTimersByTimeAsync(200);
      expect(done).toBe(true);
    });
  });

  it('sign-out keeps a message with text, and says why an empty one could not be deleted', async () => {
    await sendMessageWithAttachments({ runtime: runtime(), payload: payload('words'), files: files(), send: ack('msg-1') });
    await releaseAllAttachmentSends();
    expect(removeMessage).not.toHaveBeenCalled();

    removeMessage.mockRejectedValue({ statusCode: 500, message: 'server busy' });
    await sendMessageWithAttachments({ runtime: runtime(), payload: payload(''), files: files(), send: ack('msg-2') });
    await releaseAllAttachmentSends();
    expect(notifyError).toHaveBeenCalledWith("Couldn't delete the empty message: server busy");
  });

  it('a refused upload target means the message is gone: no failed tile, no toast', async () => {
    await sendMessageWithAttachments({ runtime: runtime(), payload: payload(), files: files(), send: ack('msg-1') });
    uploads[0].reject(
      new UploadHttpError('You cannot upload a file for this resource', 403, 'UPLOAD_TARGET_NOT_ALLOWED'),
    );
    await flush();
    expect(listPendingUploads()).toEqual([]);
    expect(notifyError).not.toHaveBeenCalled();
  });

  it.each([403, 404])('a plain %i while uploading is a failure like any other, with Retry', async (status) => {
    await sendMessageWithAttachments({ runtime: runtime(), payload: payload(), files: files(), send: ack('msg-1') });
    uploads[0].reject(new UploadHttpError('Refused', status));
    await flush();
    expect(listPendingUploads()[0].files[0]).toMatchObject({ status: 'failed', error: 'Refused' });
    expect(notifyError).toHaveBeenCalledTimes(1);
  });
});

describe('a thread reply with a file', () => {
  it('shows the file on the reply when its upload finishes', async () => {
    const threadKey = threadsControllerGetRepliesQueryKey({
      path: { parentMessageId: 'parent' },
      query: { limit: 50, continuationToken: '' },
    });
    queryClient.setQueryData(threadKey, { replies: [{ ...serverMessage([], 1), id: 'reply-1', parentMessageId: 'parent' }] });
    addAttachment.mockImplementation(async () => ({
      data: {
        ...serverMessage([{ id: 'file-a', filename: 'x', mimeType: 'image/png' }]),
        id: 'reply-1',
        parentMessageId: 'parent',
      },
    }));
    await sendUnlistedWithAttachments({ runtime: runtime(), files: files().slice(0, 1), hasText: true, send: async () => 'reply-1' });
    uploads[0].resolve({ id: 'file-a' });
    await flush();
    const data = queryClient.getQueryData<{ replies: Message[] }>(threadKey);
    expect(data?.replies[0].attachments.map((a) => a.id)).toEqual(['file-a']);
  });
});
