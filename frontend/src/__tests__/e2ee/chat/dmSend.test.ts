/** Which way a write to a DM goes, with the engine as mocks. */
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { Socket } from 'socket.io-client';
import type { E2eeSnapshot } from '../../../e2ee/device';
import { setE2eeNeed } from '../../../e2ee/device/need';
import { findLastEditableMessage } from '../../../data/chat/lastEditable';
import { getMessageActionModel, type MessageActionConfig } from '../../../data/chat/messageActionModel';
import { clearOpenedStore, openedOf } from '../../../e2ee/chat/openedStore';
import { RELOAD_TO_SAVE } from '../../../data/chat/encryptionWords';
import { serverErrorMessage } from '../../../utils/serverErrorMessage';
import { createMessage } from '../../test-utils';
import { expectNoWords, WORD } from './noWords';

const CHAT = 'chat-1';
const engine = vi.hoisted(() => ({
  snapshot: null as unknown,
  e2eeSend: vi.fn(),
  e2eeDrop: vi.fn(),
  e2eeOpenChat: vi.fn(),
  update: vi.fn(),
  records: vi.fn(async () => ({ data: { records: [] }, response: new Response(null, { status: 200 }) })),
}));
vi.mock('../../../api-client/sdk.gen', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  messagesControllerUpdate: engine.update,
  e2EeRecordsControllerGetRecords: engine.records,
}));
vi.mock('../../../e2ee/device', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  getE2eeSnapshot: () => engine.snapshot,
  subscribeE2ee: () => () => {},
  e2eeSend: engine.e2eeSend,
  e2eeDrop: engine.e2eeDrop,
  e2eeOpenChat: engine.e2eeOpenChat,
}));
vi.mock('../../../utils/tokenService', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  getAccessTokenUserId: () => 'me',
}));

import { acceptRestarts, clearDmSends, configureDmSend, editDm, guardDm, sendDm, type DmKind } from '../../../data/chat/dmSend';

const chatView = (mode: string, more: object = {}) => ({
  with: 'them',
  mode,
  turning: null,
  finishing: false,
  checked: true,
  seen: { encrypted: mode !== 'readable', restarts: {} },
  ...more,
});
const snapshot = (more: object = {}) =>
  ({ phase: 'listed', why: null, leader: null, chats: {}, finishingUnknown: false, ...more }) as unknown as E2eeSnapshot;

const emit = vi.fn((_event: string, _payload: unknown, ack: (value: unknown) => void) => ack({ ok: true, messageId: 'sent-1' }));
const socket = { connected: true, emit, timeout: () => ({ emit: (e: string, p: unknown, ack: (err: null, v: unknown) => void) => emit(e, p, (v) => ack(null, v)) }) } as unknown as Socket;

const payload = (more: object = {}) => ({
  directMessageGroupId: CHAT,
  spans: [{ type: 'PLAINTEXT' as never, text: WORD }],
  clientNonce: 'nonce-1',
  attachments: [],
  ...more,
});

const dm = (kind: DmKind = { isGroup: false, other: 'them' }) => configureDmSend(async () => kind);

beforeEach(() => {
  clearDmSends();
  localStorage.clear();
  emit.mockClear();
  engine.e2eeSend.mockReset().mockResolvedValue({ type: 'sent', message: { id: 'sent-2' } });
  engine.e2eeDrop.mockReset();
  engine.snapshot = snapshot();
  dm();
});

describe('with encrypted chats off and nothing kept', () => {
  it('the socket event leaves before the call returns, as it was', () => {
    void sendDm(socket, payload());
    expect(emit).toHaveBeenCalledTimes(1);
    expect(emit.mock.calls[0][1]).toEqual(payload());
    expect(engine.e2eeSend).not.toHaveBeenCalled();
  });
});

describe('through the engine', () => {
  beforeEach(() => setE2eeNeed('engine'));

  it('hands the message to the engine and emits nothing', async () => {
    expect(await sendDm(socket, payload())).toMatchObject({ success: true, messageId: 'sent-2' });
    expect(engine.e2eeSend).toHaveBeenCalledWith(expect.objectContaining({ chat: CHAT, with: 'them', id: 'nonce-1' }));
    expect(emit).not.toHaveBeenCalled();
    expectNoWords(emit.mock.calls);
  });

  it('says a message typed into an encrypted chat was to go encrypted', async () => {
    engine.snapshot = snapshot({ chats: { [CHAT]: chatView('encrypted') } });
    await sendDm(socket, payload());
    expect(engine.e2eeSend.mock.calls[0][0].seen.encrypted).toBe(true);
  });

  it('never sends a bound message readable, whatever the server says later', async () => {
    engine.e2eeSend.mockResolvedValue({ type: 'blocked', blocked: { why: 'no_record' }, encrypted: true });
    expect((await sendDm(socket, payload())).success).toBe(false);
    setE2eeNeed('none');
    expect((await sendDm(socket, payload())).success).toBe(false);
    expect(emit).not.toHaveBeenCalled();
    expectNoWords(emit.mock.calls);
  });

  it('a group goes over the socket', async () => {
    dm({ isGroup: true, other: null });
    await sendDm(socket, payload());
    expect(emit).toHaveBeenCalledTimes(1);
    expect(engine.e2eeSend).not.toHaveBeenCalled();
  });

  it('a chat of two said to be a group stays a chat of two', async () => {
    engine.snapshot = snapshot({ chats: { [CHAT]: chatView('encrypted') } });
    dm({ isGroup: true, other: null });
    await sendDm(socket, payload());
    expect(emit).not.toHaveBeenCalled();
    expect(engine.e2eeSend).toHaveBeenCalledTimes(1);
  });

  it('stops when the DM list names somebody else than the device holds', async () => {
    engine.snapshot = snapshot({ chats: { [CHAT]: chatView('encrypted') } });
    dm({ isGroup: false, other: 'somebody' });
    expect((await sendDm(socket, payload())).success).toBe(false);
    expect(engine.e2eeSend).not.toHaveBeenCalled();
    expect(emit).not.toHaveBeenCalled();
    expectNoWords(emit.mock.calls);
  });

  it('with an unreadable store: nothing until writing without encryption was chosen', async () => {
    engine.snapshot = snapshot({ phase: 'unreadable' });
    expect(await sendDm(socket, payload())).toMatchObject({ success: false, error: { blocked: { why: 'no_keys' } } });
    expect(emit).not.toHaveBeenCalled();
    expectNoWords(emit.mock.calls);
  });

  it('an unsent message deleted is dropped from the engine too', async () => {
    engine.e2eeSend.mockResolvedValue({ type: 'post_failed', status: 500, code: null, encrypted: false });
    await sendDm(socket, payload());
    const { forgetDmSend } = await import('../../../data/chat/dmSend');
    forgetDmSend('nonce-1');
    expect(engine.e2eeDrop).toHaveBeenCalledWith('nonce-1');
  });

  it.each([
    ['an encrypted chat', chatView('encrypted')],
    ['a chat being turned on', chatView('readable', { turning: 'on' })],
    ['a chat whose setup is unfinished', chatView('readable', { finishing: true })],
  ])('lets no file, reaction or clip into %s', async (_name, view) => {
    engine.snapshot = snapshot({ chats: { [CHAT]: view } });
    await expect(guardDm(CHAT)).rejects.toThrow("can't be sent in encrypted chats");
  });

  it('lets them into a readable chat, and into none it knows nothing of while that is in doubt', async () => {
    engine.snapshot = snapshot({ chats: { [CHAT]: chatView('readable') } });
    await expect(guardDm(CHAT)).resolves.toBeUndefined();
    engine.snapshot = snapshot({ finishingUnknown: true });
    dm({ isGroup: false, other: null });
    await expect(guardDm(CHAT)).rejects.toThrow();
  });

  it('saves no readable edit of a message of an encrypted chat', async () => {
    engine.snapshot = snapshot({ chats: { [CHAT]: chatView('encrypted') } });
    const message = createMessage({ id: 'm1', channelId: null, directMessageGroupId: CHAT });
    expect((await editDm({ message, spans: [], attachments: [] })).type).toBe('failed');
    expect(engine.e2eeSend).not.toHaveBeenCalled();
  });
});

describe('an edit of a sealed message with files', () => {
  const files = [{ id: 'f1', key: 'k', hash: 'h', name: 'a.png', mime: 'image/png', size: 1 }];
  const message = (more: object = {}) =>
    createMessage({
      id: 'm1',
      channelId: null,
      directMessageGroupId: CHAT,
      sealed: 'x',
      revision: 0,
      sealedState: { state: 'open', keyRef: 'k', revision: 0, device: 'd' },
      ...more,
    });

  beforeEach(() => {
    setE2eeNeed('engine');
    engine.snapshot = snapshot({ chats: { [CHAT]: chatView('encrypted') } });
    engine.e2eeSend.mockResolvedValue({ type: 'post_failed', status: 500, code: null, encrypted: true });
    clearOpenedStore();
  });

  it('keeps the files after the opened store dropped the message', async () => {
    expect(openedOf('m1')).toBeUndefined();
    await editDm({ message: message({ sealedFiles: files }), spans: payload().spans, attachments: [] });
    expect(engine.e2eeSend.mock.calls[0][0].edit.files).toEqual(files);
  });

  it('is refused where the files are not known, with words for the editor', async () => {
    const result = await editDm({ message: message(), spans: payload().spans, attachments: [] });
    expect(result.type).toBe('failed');
    expect(serverErrorMessage(result.type === 'failed' ? result.error : null, '')).toBe(RELOAD_TO_SAVE);
    expect(engine.e2eeSend).not.toHaveBeenCalled();
    expect(engine.update).not.toHaveBeenCalled();
  });
});

describe('a sealed message with encrypted chats off', () => {
  it('is not edited readable', async () => {
    const message = createMessage({ id: 'm1', channelId: null, directMessageGroupId: CHAT, sealed: 'x' });
    expect((await editDm({ message, spans: [], attachments: [] })).type).toBe('failed');
    expect(engine.e2eeSend).not.toHaveBeenCalled();
    expect(engine.update).not.toHaveBeenCalled();
  });
});

describe('what a row that is not open offers', () => {
  const shut = createMessage({ authorId: 'me', sealed: 'x', sealedState: { state: 'no_key' } as never });
  const config = {
    message: shut,
    canEdit: true,
    canThread: true,
    canDelete: true,
    canReact: true,
    canPin: false,
    handlers: { onEdit: () => {}, onQuoteReply: () => {}, onReplyInThread: () => {}, onDelete: () => {} },
  } as unknown as MessageActionConfig;

  it('no edit, reply, thread or copy', () => {
    const ids = getMessageActionModel(config).map((action) => String((action as { id?: string }).id ?? (action as { label: string }).label));
    expect(ids.join(' ')).not.toMatch(/edit|reply|thread|copy/i);
    expect(ids.join(' ')).toMatch(/delete/i);
  });

  it('is not what up-arrow opens, and neither is a readable one in an encrypted chat', () => {
    const open = createMessage({ authorId: 'me' });
    expect(findLastEditableMessage([shut], 'me')).toBeNull();
    expect(findLastEditableMessage([open], 'me')).toBe(open);
    expect(findLastEditableMessage([open], 'me', true)).toBeNull();
  });
});

describe('"Send" under a message of a chat that was started over', () => {
  beforeEach(() => setE2eeNeed('engine'));

  it('accepts only the person the row named, at the count it was drawn with', async () => {
    engine.snapshot = snapshot({ chats: { [CHAT]: chatView('encrypted') } });
    engine.e2eeSend.mockResolvedValue({ type: 'blocked', blocked: { why: 'started_over', user: 'them', count: 1 }, encrypted: true });
    await sendDm(socket, payload());
    // Meanwhile my own list was started over, and theirs a second time
    const seen = { encrypted: true, restarts: { them: 2, me: 1 } };
    engine.snapshot = snapshot({ chats: { [CHAT]: chatView('encrypted', { seen }) } });
    acceptRestarts('nonce-1', 'them', 1);
    await sendDm(socket, payload());
    expect(engine.e2eeSend.mock.calls[1][0]).toMatchObject({ retry: true, seen: { restarts: { them: 1 } } });
    expect(engine.e2eeSend.mock.calls[1][0].seen.restarts).toEqual({ them: 1 });
  });
});
