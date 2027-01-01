/**
 * Files of a DM that has to be encrypted, from Send to the message: the real encryption, upload requests and send
 * paths, with the engine as mocks. No request body may hold a file's bytes or its name.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Socket } from 'socket.io-client';
import { e2ee } from '@semaphore-chat/shared';
import type { E2eeSnapshot } from '../../../e2ee/device';
import { setE2eeNeed } from '../../../e2ee/device/need';
import { clearDmSends, configureDmSend, sendDm } from '../../../data/chat/dmSend';
import * as words from '../../../data/chat/encryptionWords';
import { bindFiles } from '../../../e2ee/chat/fileUpload';
import { clearFiles, fileState, keepSent, rememberFiles, sealedFileId } from '../../../e2ee/chat/files';
import { CHUNK_LEN, decryptFile } from '../../../e2ee/crypto/file';
import {
  abortAllAttachmentSends,
  releaseAllAttachmentSends,
  removeAttachment,
  resetAttachmentSendsForTests,
  retryAttachment,
  retryEncryptedSend,
  sendMessageWithAttachments,
  startAttachmentUploads,
  type AttachmentSendRuntime,
} from '../../../utils/attachmentSend';
import { listPendingUploads, resetPendingUploadsForTests } from '../../../utils/pendingUploadStore';
import { dmMessagesQueryKey } from '../../../utils/messageQueryKeys';
import { VoiceSessionType } from '../../../contexts/VoiceContext';
import type { NewMessagePayload } from '../../../hooks/useSendMessage';
import type { Message } from '../../../types/message.type';
import { createInfiniteData, createTestQueryClient } from '../../test-utils';

const CHAT = 'chat-1';
const SECRET = 'PLAINTEXT-OF-THE-FILE';
const NAME = 'the-secret-name';

const h = vi.hoisted(() => ({
  snapshot: null as unknown,
  listeners: new Set<() => void>(),
  send: vi.fn(),
  drop: vi.fn(),
  attach: vi.fn(),
  remove: vi.fn(),
}));
vi.mock('../../../e2ee/device', async (o) => ({
  ...(await o<Record<string, unknown>>()),
  getE2eeSnapshot: () => h.snapshot,
  subscribeE2ee: (listener: () => void) => (h.listeners.add(listener), () => h.listeners.delete(listener)),
  e2eeSend: h.send,
  e2eeDrop: h.drop,
  e2eeOpenChat: vi.fn(),
}));
vi.mock('../../../e2ee/chat/opener', () => ({
  openMessages: async (_chat: string, rows: Message[]) => rows,
  clearOpened: () => {},
}));
vi.mock('../../../api-client/sdk.gen', async (o) => ({
  ...(await o<Record<string, unknown>>()),
  messagesControllerAddAttachment: h.attach,
  messagesControllerRemove: h.remove,
}));
vi.mock('../../../utils/tokenService', async (o) => ({
  ...(await o<Record<string, unknown>>()),
  getAccessTokenUserId: () => 'me',
  getAccessToken: () => 'token',
}));

/** An upload request as it left, and the way to answer it. */
interface Upload {
  form: FormData;
  aborted: boolean;
  progress(fraction: number): void;
  ok(id?: string): void;
  refuse(status: number, body: object): void;
}
let uploads: Upload[] = [];
/** Answers each upload as it leaves. */
let auto = true;

class FakeXhr {
  upload: { onprogress?: (event: object) => void } = {};
  status = 0;
  responseText = '';
  responseType = '';
  onload?: () => void;
  onerror?: () => void;
  onabort?: () => void;
  open() {}
  setRequestHeader() {}
  abort() {
    this.request.aborted = true;
    this.onabort?.();
  }
  private request!: Upload;
  send(form: FormData) {
    const answer = (status: number, body: object) => {
      this.status = status;
      this.responseText = JSON.stringify(body);
      this.onload?.();
    };
    this.request = {
      form,
      aborted: false,
      progress: (fraction) => this.upload.onprogress?.({ lengthComputable: true, loaded: fraction, total: 1 }),
      ok: (id = crypto.randomUUID()) => answer(201, { id }),
      refuse: answer,
    };
    uploads.push(this.request);
    if (auto) queueMicrotask(() => this.request.ok());
  }
}

const read = (blob: Blob) =>
  new Promise<Uint8Array>((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(new Uint8Array(reader.result as ArrayBuffer));
    reader.onerror = () => reject(reader.error);
    reader.readAsArrayBuffer(blob);
  });
const asText = (bytes: Uint8Array) => new TextDecoder('latin1').decode(bytes);

/** Every request body that left: uploads, what was handed to the leading tab, and the readable routes. */
async function expectNothingReadable() {
  const parts: string[] = [];
  for (const { form } of uploads) {
    expect(form.get('resourceType')).toBe('ENCRYPTED_ATTACHMENT');
    expect([...form.keys()].sort()).toEqual(['file', 'resourceType']);
    const file = form.get('file') as File;
    expect(file.name).toBe('file');
    expect(file.type).toBe('application/octet-stream');
    parts.push(asText(await read(file)));
  }
  const sent = parts.join('\n') + JSON.stringify([h.attach.mock.calls, emit.mock.calls]);
  expect(sent).not.toContain(SECRET);
  expect(sent).not.toContain(NAME);
}

const view = (mode: string, more: object = {}) => ({
  with: 'them',
  mode,
  turning: null,
  finishing: false,
  checked: true,
  seen: { encrypted: mode !== 'readable', restarts: {} },
  ...more,
});
function chatIs(mode: string, more: object = {}) {
  h.snapshot = {
    phase: 'listed',
    why: null,
    leader: null,
    finishingUnknown: false,
    chats: { [CHAT]: view(mode, more) },
  } as unknown as E2eeSnapshot;
  h.listeners.forEach((listener) => listener());
}

const emit = vi.fn((_event: string, _payload: unknown, ack: (value: unknown) => void) => ack({ success: true, messageId: 'msg-readable' }));
const socket = {
  connected: true,
  emit,
  timeout: () => ({ emit: (e: string, p: unknown, ack: (err: null, v: unknown) => void) => emit(e, p, (v) => ack(null, v)) }),
} as unknown as Socket;
const send = vi.fn((payload: NewMessagePayload) => {
  const wire = { ...payload, attachments: [] as string[] };
  return sendDm(socket, wire);
});

const queryKey = dmMessagesQueryKey(CHAT);
let queryClient: ReturnType<typeof createTestQueryClient>;
const notifyError = vi.fn();
const runtime = (): AttachmentSendRuntime => ({
  queryClient,
  contextType: VoiceSessionType.Dm,
  contextId: CHAT,
  notifyError,
});
const rows = () =>
  (queryClient.getQueryData<{ pages: { messages: Message[] }[] }>(queryKey)?.pages ?? []).flatMap((p) => p.messages);

const secret = (name = `${NAME}.bin`, type = 'application/pdf', size = 0) =>
  new File([SECRET.repeat(3), new Uint8Array(size)], name, { type });

const payload = (text = 'words'): NewMessagePayload => ({
  directMessageGroupId: CHAT,
  authorId: 'me',
  spans: text ? [{ type: 'PLAINTEXT' as never, text }] : [],
  attachments: [],
  reactions: [],
  sentAt: '2026-12-01T10:00:00.000Z',
});
const go = (files: File[], text = 'words', more: Partial<NewMessagePayload> = {}) =>
  sendMessageWithAttachments({ runtime: runtime(), payload: { ...payload(text), ...more }, files, send });

/** What the engine answers with once it has sealed and posted. */
const posted = async (request: { files?: e2ee.MessageFileRef[]; id: string }) => ({
  type: 'sent',
  message: { id: 'msg-1', sealed: 'bytes', clientNonce: request.id, directMessageGroupId: CHAT, spans: [], attachments: [] },
});
const refs = (call = 0) => h.send.mock.calls[call][0].files as e2ee.MessageFileRef[];
const pending = () => listPendingUploads()[0];

beforeEach(() => {
  uploads = [];
  auto = true;
  vi.stubGlobal('XMLHttpRequest', FakeXhr);
  clearDmSends();
  clearFiles();
  resetAttachmentSendsForTests();
  resetPendingUploadsForTests();
  localStorage.clear();
  h.listeners.clear();
  h.send.mockReset().mockImplementation(posted);
  h.attach.mockReset().mockResolvedValue({ data: {} });
  h.remove.mockReset().mockResolvedValue({});
  emit.mockClear();
  send.mockClear();
  notifyError.mockReset();
  configureDmSend(async () => ({ isGroup: false, other: 'them' }));
  setE2eeNeed('engine');
  chatIs('encrypted');
  queryClient = createTestQueryClient();
  queryClient.setQueryData(queryKey, createInfiniteData([]));
});
afterEach(() => {
  abortAllAttachmentSends();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe('a file of an encrypted chat', () => {
  it('goes up encrypted first, and then in the message that names it', async () => {
    const content = secret();
    await go([content]);
    await vi.waitFor(() => expect(listPendingUploads()).toEqual([]));

    expect(h.send).toHaveBeenCalledTimes(1);
    expect(h.send.mock.calls[0][0]).toMatchObject({ pendingAttachments: 0, seen: { encrypted: true } });
    const [ref] = refs();
    expect(ref).toMatchObject({ name: `${NAME}.bin`, mime: 'application/pdf', size: content.size });
    // The stored bytes are the file, under the ref's key
    const plain = await decryptFile(
      e2ee.fileKeyFromBytes(e2ee.base64UrlToBytes(ref.key)!)!,
      e2ee.hashFromBytes(e2ee.base64UrlToBytes(ref.hash)!)!,
      ref.size,
      await read(uploads[0].form.get('file') as File),
    );
    expect(plain).toEqual(await read(content));
    // Refs alone go to the leading tab: plain data, no file
    expect(structuredClone(h.send.mock.calls[0][0].files)).toEqual(refs());
    expect(emit).not.toHaveBeenCalled();
    expect(h.attach).not.toHaveBeenCalled();
    expect(rows()).toEqual([expect.objectContaining({ id: 'msg-1' })]);
    await expectNothingReadable();
  });

  it('is in the cache from the picked file, so it is not downloaded again', async () => {
    let made: e2ee.MessageFileRef[] = [];
    h.send.mockImplementation(async (request) => {
      made = request.files;
      rememberFiles('msg-1', made);
      return posted(request);
    });
    await go([secret()]);
    await vi.waitFor(() => expect(listPendingUploads()).toEqual([]));
    expect(fileState(sealedFileId('msg-1', made[0].id), 'file')).toMatchObject({ status: 'ready' });
  });

  it('shows encrypting without a bar, then the upload, and warns before the page is left', async () => {
    auto = false;
    const states: string[] = [];
    const add = vi.spyOn(window, 'addEventListener');
    const { subscribePendingUploads } = await import('../../../utils/pendingUploadStore');
    const stop = subscribePendingUploads(() => {
      const status = pending()?.files[0]?.status;
      if (status && states[states.length - 1] !== status) states.push(status);
    });
    expect(await go([secret()])).toEqual({ success: true });
    await vi.waitFor(() => expect(uploads).toHaveLength(1));
    expect(states).toEqual(['waiting', 'encrypting', 'uploading']);
    expect(add).toHaveBeenCalledWith('beforeunload', expect.any(Function));
    uploads[0].progress(0.5);
    expect(pending().files[0].progress).toBe(0.5);
    // Nothing is posted while a file is on its way: a reload here leaves no message
    expect(h.send).not.toHaveBeenCalled();
    uploads[0].ok();
    await vi.waitFor(() => expect(listPendingUploads()).toEqual([]));
    stop();
  });

  it('runs two at a time', async () => {
    auto = false;
    await go([secret('a'), secret('b'), secret('c')]);
    await vi.waitFor(() => expect(uploads).toHaveLength(2));
    expect(pending().files.map((f) => f.status)).toEqual(['uploading', 'uploading', 'waiting']);
    uploads[0].ok();
    await vi.waitFor(() => expect(uploads).toHaveLength(3));
    uploads[1].ok();
    uploads[2].ok();
    await vi.waitFor(() => expect(h.send).toHaveBeenCalled());
    expect(refs()).toHaveLength(3);
    await expectNothingReadable();
  });

  it('waits with the message while one failed, and a retry encrypts with a new key and salt', async () => {
    auto = false;
    // The same bytes twice: what differs between the uploads comes from their keys and salts
    await go([secret('a'), secret('b')]);
    await vi.waitFor(() => expect(uploads).toHaveLength(2));
    uploads[0].refuse(413, { message: 'Storage quota exceeded' });
    uploads[1].ok();
    // Which of the two left first is not said
    await vi.waitFor(() => expect(pending().files.map((f) => f.status).sort()).toEqual(['failed', 'ready']));
    const failed = pending().files.find((f) => f.status === 'failed')!;
    expect(failed.error).toBe('Storage quota exceeded');
    expect(h.send).not.toHaveBeenCalled();

    const retried = retryAttachment(pending().clientId, failed.localId);
    await vi.waitFor(() => expect(uploads).toHaveLength(3));
    const [first, second] = await Promise.all([uploads[0], uploads[2]].map((u) => read(u.form.get('file') as File)));
    expect(asText(first.slice(0, 16))).not.toBe(asText(second.slice(0, 16)));
    expect(asText(first)).not.toBe(asText(second));
    uploads[2].ok();
    await retried;
    expect(h.send).toHaveBeenCalledTimes(1);
    await expectNothingReadable();
  });

  it('lets the others go when the failed one is removed', async () => {
    auto = false;
    await go([secret('a'), secret('b')]);
    await vi.waitFor(() => expect(uploads).toHaveLength(2));
    uploads[0].refuse(500, {});
    uploads[1].ok('kept');
    await vi.waitFor(() => expect(pending().files.map((f) => f.status).sort()).toEqual(['failed', 'ready']));
    await removeAttachment(pending().clientId, pending().files.find((f) => f.status === 'failed')!.localId);
    expect(refs().map((ref) => ref.id)).toEqual(['kept']);
    expect(h.attach).not.toHaveBeenCalled();
  });

  it('cancel stops the upload; the text still goes, sealed, whatever the chat is by then', async () => {
    auto = false;
    await go([secret()]);
    await vi.waitFor(() => expect(uploads).toHaveLength(1));
    chatIs('readable');
    await removeAttachment(pending().clientId, 'f0');
    expect(uploads[0].aborted).toBe(true);
    await vi.waitFor(() => expect(h.send).toHaveBeenCalledTimes(1));
    expect(refs()).toEqual([]);
    expect(h.send.mock.calls[0][0].seen.encrypted).toBe(true);
    expect(emit).not.toHaveBeenCalled();
    expect(h.attach).not.toHaveBeenCalled();
  });

  it('cancel of the only file of a message without text takes the row away', async () => {
    auto = false;
    await go([secret()], '');
    await vi.waitFor(() => expect(uploads).toHaveLength(1));
    await removeAttachment(pending().clientId, 'f0');
    expect(rows()).toEqual([]);
    expect(listPendingUploads()).toEqual([]);
    expect(h.send).not.toHaveBeenCalled();
    expect(h.remove).not.toHaveBeenCalled();
    expect(h.attach).not.toHaveBeenCalled();
  });

  it('says a file it can no longer read has to be picked again', async () => {
    const file = secret();
    file.slice = () => ({ arrayBuffer: () => Promise.reject(new DOMException('', 'NotReadableError')) }) as unknown as Blob;
    await go([file]);
    await vi.waitFor(() => expect(pending().files[0].status).toBe('failed'));
    expect(pending().files[0]).toMatchObject({ error: words.FILE_UNREADABLE, errorKind: 'gone' });
    expect(uploads).toEqual([]);
    expect(h.send).not.toHaveBeenCalled();
  });

  it('encrypts a file of several chunks', async () => {
    const content = secret('big', 'application/zip', CHUNK_LEN * 2);
    await go([content]);
    await vi.waitFor(() => expect(h.send).toHaveBeenCalled());
    const stored = uploads[0].form.get('file') as File;
    expect(stored.size).toBe(16 + content.size + 3 * 16);
    await expectNothingReadable();
  });

  it('a post that fails keeps the uploads: Retry posts the same files under the same id', async () => {
    h.send.mockResolvedValueOnce({ type: 'post_failed', status: 500, code: null, message: null, encrypted: true });
    await go([secret()]);
    await vi.waitFor(() => expect(rows()[0].sendStatus).toBe('failed'));
    expect(pending().files[0].status).toBe('ready');

    await retryEncryptedSend(pending().clientId, send);
    expect(uploads).toHaveLength(1);
    expect(refs(1)).toEqual(refs(0));
    expect(h.send.mock.calls[1][0]).toMatchObject({ id: h.send.mock.calls[0][0].id, retry: true });
    expect(listPendingUploads()).toEqual([]);
  });

  it('uploads again, once by itself, where the server no longer has the files', async () => {
    const gone = { type: 'post_failed', status: 403, code: 'FILE_NOT_OWNED', message: null, encrypted: true };
    h.send.mockResolvedValue(gone);
    await go([secret()]);
    await vi.waitFor(() => expect(rows()[0].sendStatus).toBe('failed'));
    expect(uploads).toHaveLength(2);
    expect(h.send).toHaveBeenCalledTimes(2);
    expect(refs(1)[0].key).not.toBe(refs(0)[0].key);
    await expectNothingReadable();
  });

  it('a person who started over blocks it, and Send again uses the same uploads', async () => {
    h.send.mockResolvedValueOnce({ type: 'blocked', blocked: { why: 'started_over', user: 'them', count: 1 }, encrypted: true });
    await go([secret()]);
    await vi.waitFor(() => expect(rows()[0].sendBlocked).toMatchObject({ why: 'started_over' }));
    await retryEncryptedSend(pending().clientId, send);
    expect(uploads).toHaveLength(1);
    expect(refs(1)).toEqual(refs(0));
  });

  it('stays encrypted when encryption is turned off between the upload and the send', async () => {
    h.send.mockResolvedValueOnce({ type: 'blocked', blocked: { why: 'could_not_send' }, encrypted: true });
    await go([secret()]);
    await vi.waitFor(() => expect(rows()[0].sendStatus).toBe('failed'));
    chatIs('readable');
    setE2eeNeed('none');
    await retryEncryptedSend(pending().clientId, send);
    expect(rows()[0].sendStatus).toBe('failed');
    expect(emit).not.toHaveBeenCalled();
    setE2eeNeed('engine');
    await retryEncryptedSend(pending().clientId, send);
    expect(h.send).toHaveBeenCalledTimes(2);
    expect(refs(1)).toEqual(refs(0));
    expect(emit).not.toHaveBeenCalled();
  });

  it('goes encrypted when it was picked for an encrypted chat that is readable by Send', async () => {
    const file = secret();
    bindFiles([file]);
    chatIs('readable');
    await go([file]);
    await vi.waitFor(() => expect(h.send).toHaveBeenCalled());
    expect(h.send.mock.calls[0][0].seen.encrypted).toBe(true);
    expect(emit).not.toHaveBeenCalled();
    await expectNothingReadable();
  });

  it('uploads nothing while encryption is being turned on, and goes once it is on', async () => {
    chatIs('readable', { turning: 'on' });
    await go([secret()]);
    expect(rows()[0]).toMatchObject({ sendStatus: 'failed', sendBlocked: { why: 'turning_on' } });
    expect(uploads).toEqual([]);
    expect(h.send).not.toHaveBeenCalled();
    expect(emit).not.toHaveBeenCalled();

    chatIs('encrypted');
    await retryEncryptedSend(pending().clientId, send);
    await vi.waitFor(() => expect(h.send).toHaveBeenCalledTimes(1));
    expect(uploads).toHaveLength(1);
    await expectNothingReadable();
  });

  it.each([
    ['the leading tab takes no readable files', { type: 'blocked', blocked: { why: 'files' }, encrypted: true }],
    ['the server says the chat is encrypted', { type: 'post_failed', status: 409, code: 'CHAT_ENCRYPTED', message: null, encrypted: true }],
  ])('switches under the same row and id when %s', async (_name, refusal) => {
    chatIs('readable');
    h.send.mockImplementationOnce(async () => {
      chatIs('encrypted');
      return refusal;
    });
    await go([secret()]);
    await vi.waitFor(() => expect(listPendingUploads()).toEqual([]));
    expect(h.send).toHaveBeenCalledTimes(2);
    expect(h.send.mock.calls[0][0]).toMatchObject({ pendingAttachments: 1, files: undefined });
    expect(h.send.mock.calls[1][0]).toMatchObject({ pendingAttachments: 0, id: h.send.mock.calls[0][0].id });
    expect(rows()).toHaveLength(1);
    await expectNothingReadable();
  });

  it('forgets an upload under way at sign-out, and posts nothing', async () => {
    auto = false;
    await go([secret()]);
    await vi.waitFor(() => expect(uploads).toHaveLength(1));
    abortAllAttachmentSends();
    expect(uploads[0].aborted).toBe(true);
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(h.send).not.toHaveBeenCalled();
    expect(listPendingUploads()).toEqual([]);
  });

  it('an echo that shows the message before the answer starts no readable upload', async () => {
    let answer!: (value: unknown) => void;
    h.send.mockImplementation(() => new Promise((resolve) => (answer = resolve)));
    await go([secret()]);
    await vi.waitFor(() => expect(h.send).toHaveBeenCalled());
    chatIs('readable');
    startAttachmentUploads(pending().clientId, 'msg-1');
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(uploads).toHaveLength(1);
    expect(h.attach).not.toHaveBeenCalled();
    expect(listPendingUploads()).toEqual([]);
    answer(await posted({ id: 'n' }));
  });

  it('in a list away from its end, answers with how it ended and drops a failed one', async () => {
    queryClient.setQueryData(queryKey, { pages: [{ messages: [] }], pageParams: [{ token: 'older' }] });
    const client = await import('../../../utils/messageCacheUpdaters');
    vi.spyOn(client, 'isDetachedFromLiveEdge').mockReturnValue(true);
    auto = false;
    const result = go([secret()]);
    await vi.waitFor(() => expect(uploads).toHaveLength(1));
    uploads[0].refuse(500, { message: 'no' });
    expect(await result).toMatchObject({ success: false });
    expect(h.send).not.toHaveBeenCalled();
    expect(listPendingUploads()).toEqual([]);
    expect(notifyError).toHaveBeenCalled();
  });
});

describe('encrypted uploads never go into a readable message', () => {
  const refs1 = [{ id: 'f', key: 'k', hash: 'h', name: NAME, mime: 'text/plain', size: 1 }];
  const withFiles = { directMessageGroupId: CHAT, spans: payload().spans, clientNonce: 'nonce-1', files: refs1 };

  it('not over the socket where encrypted chats are off by then', async () => {
    chatIs('readable');
    setE2eeNeed('none');
    expect((await sendDm(socket, withFiles)).success).toBe(false);
    expect(emit).not.toHaveBeenCalled();
  });

  it('not into what turns out to be a group', async () => {
    h.snapshot = { phase: 'listed', why: null, leader: null, finishingUnknown: false, chats: {} };
    configureDmSend(async () => ({ isGroup: true, other: null }));
    expect((await sendDm(socket, withFiles)).success).toBe(false);
    expect(emit).not.toHaveBeenCalled();
    expect(h.send).not.toHaveBeenCalled();
  });

  it('not where the message the server has proves to be a readable one: its picked files stay here', async () => {
    const file = secret();
    bindFiles([file]);
    chatIs('readable');
    h.send.mockImplementationOnce(async (request) => ({ type: 'sent', message: { id: 'msg-old', clientNonce: request.id } }));
    await go([file]);
    await vi.waitFor(() => expect(pending().files[0].status).toBe('failed'));
    expect(uploads.map((u) => u.form.get('resourceType'))).toEqual(['ENCRYPTED_ATTACHMENT']);
    expect(h.attach).not.toHaveBeenCalled();
    await expectNothingReadable();
  });

  it('posts nothing from under an unsent row until Retry', async () => {
    h.send.mockResolvedValueOnce({ type: 'post_failed', status: 500, code: null, message: null, encrypted: true });
    await go([secret('a'), secret('b')]);
    await vi.waitFor(() => expect(rows()[0].sendStatus).toBe('failed'));
    await removeAttachment(pending().clientId, 'f0');
    expect(h.send).toHaveBeenCalledTimes(1);
    await retryEncryptedSend(pending().clientId, send);
    expect(h.send).toHaveBeenCalledTimes(2);
    expect(refs(1)).toHaveLength(1);
  });

  it('signing out releases no slot and deletes nothing: there is no message yet', async () => {
    auto = false;
    await go([secret()]);
    await vi.waitFor(() => expect(uploads).toHaveLength(1));
    await releaseAllAttachmentSends();
    expect(uploads[0].aborted).toBe(true);
    expect(listPendingUploads()).toEqual([]);
    expect(h.attach).not.toHaveBeenCalled();
    expect(h.send).not.toHaveBeenCalled();
  });

  it('signing out while the message is on its way releases no slot either', async () => {
    let answer!: (value: unknown) => void;
    h.send.mockImplementation(() => new Promise((resolve) => (answer = resolve)));
    await go([secret()]);
    await vi.waitFor(() => expect(h.send).toHaveBeenCalled());
    const released = releaseAllAttachmentSends();
    answer(await posted({ id: 'n' }));
    await released;
    expect(h.attach).not.toHaveBeenCalled();
    expect(h.remove).not.toHaveBeenCalled();
  });

  it('keeps no copy of a sent file once everything was cleared', async () => {
    rememberFiles('msg-9', [refs1[0]]);
    const kept = keepSent(sealedFileId('msg-9', 'f'), 'file', secret());
    clearFiles();
    await kept;
    expect(fileState(sealedFileId('msg-9', 'f'), 'file')).toEqual({ status: 'idle' });
  });
});

describe('a readable message whose chat turns on while its files go up', () => {
  /** The message is stored readable, one file is on its way, and the chat turns on. */
  async function midway(text: string, files = [secret()]) {
    chatIs('readable');
    h.send.mockImplementationOnce(async (request) => ({ type: 'sent', message: { id: 'msg-old', clientNonce: request.id } }));
    auto = false;
    await go(files, text);
    await vi.waitFor(() => expect(uploads).toHaveLength(files.length));
    expect(uploads[0].form.get('resourceType')).toBe('MESSAGE_ATTACHMENT');
    chatIs('encrypted');
    uploads.forEach((upload) => upload.ok());
    await vi.waitFor(() => expect(pending().files.every((f) => f.status === 'failed')).toBe(true));
    expect(h.attach).not.toHaveBeenCalled();
    uploads = [];
    auto = true;
  }

  it('uploads nothing readable where it turns on between the message and its files', async () => {
    chatIs('readable');
    h.send.mockImplementationOnce(async (request) => {
      chatIs('encrypted');
      return { type: 'sent', message: { id: 'msg-old', clientNonce: request.id } };
    });
    await go([secret()]);
    await vi.waitFor(() => expect(pending().files[0].status).toBe('failed'));
    expect(uploads).toEqual([]);
  });

  it('stops them with words of its own', async () => {
    await midway('words');
    expect(pending().files[0]).toMatchObject({ error: words.FILE_CHAT_ENCRYPTED, errorKind: 'plain' });
    expect(notifyError).toHaveBeenCalledWith(words.FILE_CHAT_ENCRYPTED);
  });

  it.each([
    ['keeps the old message with its text', 'words', 0],
    ['deletes the old message left empty', '', 1],
  ])('Retry sends them anew, encrypted, releases the slots and %s', async (_name, text, deleted) => {
    await midway(text, [secret('a'), secret('b')]);
    const old = pending().clientId;
    await retryAttachment(old, 'f0');
    await vi.waitFor(() => expect(listPendingUploads()).toEqual([]));
    expect(uploads).toHaveLength(2);
    expect(refs(1)).toHaveLength(2);
    expect(h.send.mock.calls[1][0].id).not.toBe(h.send.mock.calls[0][0].id);
    expect(h.attach.mock.calls.map(([call]) => call)).toEqual([
      expect.objectContaining({ path: { id: 'msg-old' }, body: {} }),
      expect.objectContaining({ path: { id: 'msg-old' }, body: {} }),
    ]);
    expect(h.remove).toHaveBeenCalledTimes(deleted);
    await expectNothingReadable();
  });
});

describe('a readable chat', () => {
  it('sends its files as ever', async () => {
    chatIs('readable');
    h.send.mockImplementationOnce(async (request) => ({ type: 'sent', message: { id: 'msg-old', clientNonce: request.id } }));
    auto = false;
    void go([secret()]);
    await vi.waitFor(() => expect(uploads).toHaveLength(1));
    expect(h.send.mock.calls[0][0]).toMatchObject({ pendingAttachments: 1, files: undefined });
    expect(uploads[0].form.get('resourceType')).toBe('MESSAGE_ATTACHMENT');
    expect((uploads[0].form.get('file') as File).name).toBe(`${NAME}.bin`);
  });
});
