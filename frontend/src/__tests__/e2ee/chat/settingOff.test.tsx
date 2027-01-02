/**
 * With encrypted chats off, a DM, its edits and whatever else goes into it leave as they always did, whatever
 * state this browser and the server's settings are in. The real hook, store and engine.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { renderHook, waitFor } from '@testing-library/react';
import type { Socket } from 'socket.io-client';
import { IDBFactory } from 'fake-indexeddb';
import { getE2eeNeed, setE2eeNeedDefault } from '../../../e2ee/device/need';
import { e2eeHeaders, getE2eeSnapshot } from '../../../e2ee/device';
import { DeviceEngine } from '../../../e2ee/device/engine';
import { DeviceStore } from '../../../e2ee/device/store';
import { useE2eeEngine } from '../../../hooks/useE2eeEngine';
import { clearDmSends, configureDmSend, editDm, guardDm, sendDm } from '../../../data/chat/dmSend';
import { createMessage } from '../../test-utils';
import { fakeLocks, USER } from '../device/fakes';

const h = vi.hoisted(() => ({
  settings: undefined as { encryptedDms?: boolean } | undefined,
  update: vi.fn(),
  records: vi.fn(),
}));
vi.mock('../../../data/auth', () => ({ usePublicSettings: () => h.settings }));
vi.mock('../../../hooks/useSocket', () => ({ useSocket: () => ({ on: () => {}, off: () => {} }) }));
vi.mock('../../../socket-hub/useServerEvent', () => ({ useServerEvent: () => {} }));
vi.mock('../../../utils/tokenService', () => {
  const sub = '11111111-1111-4111-8111-111111111111';
  const token = `x.${btoa(JSON.stringify({ sub, sid: '5e551000-0000-4000-8000-000000000001' }))}.x`;
  return { getAccessToken: () => token, getAccessTokenUserId: () => sub };
});
vi.mock('../../../api-client/sdk.gen', async (o) => ({
  ...(await o<Record<string, unknown>>()),
  messagesControllerUpdate: h.update,
  e2EeRecordsControllerGetRecords: h.records,
  e2EeControllerGetMe: vi.fn(async () => ({ response: { ok: false, status: 503 } })),
}));

const refusing = () => {
  const factory = new IDBFactory();
  factory.open = () => {
    throw new DOMException('no', 'SecurityError');
  };
  factory.databases = () => Promise.reject(new DOMException('no', 'UnknownError'));
  return factory;
};
const silent = () => {
  const factory = new IDBFactory();
  factory.databases = () => new Promise(() => {});
  factory.open = () => ({}) as IDBOpenDBRequest;
  return factory;
};

const BROWSERS: [string, () => IDBFactory | undefined][] = [
  ['a working IndexedDB', () => new IDBFactory()],
  ['no IndexedDB', () => undefined],
  ['IndexedDB that refuses', refusing],
  ['IndexedDB that never answers', silent],
];

/** `before`: what an earlier page heard of this server. */
const SETTINGS: [string, { before?: boolean; now: { encryptedDms?: boolean } | undefined }][] = [
  ['the server says off', { now: { encryptedDms: false } }],
  ['a server without the field', { now: {} }],
  ['the settings request fails, off before', { before: false, now: undefined }],
];

const emit = vi.fn((_e: string, _p: unknown, ack: (v: unknown) => void) => ack({ ok: true, messageId: 's' }));
const socket = { connected: true, emit } as unknown as Socket;
const spans = [{ type: 'PLAINTEXT' as never, text: 'hello' }];
const payload = (n: string) => ({ directMessageGroupId: 'c', spans, clientNonce: n, attachments: [] });
const message = createMessage({ id: 'm1', channelId: null, directMessageGroupId: 'c' });

beforeEach(() => {
  vi.clearAllMocks();
  clearDmSends();
  localStorage.clear();
  h.settings = undefined;
  h.update.mockResolvedValue({ data: { id: 'm1' }, response: new Response(null, { status: 200 }) });
  setE2eeNeedDefault('unknown');
  Object.defineProperty(navigator, 'locks', { configurable: true, value: fakeLocks() });
  configureDmSend(async () => ({ isGroup: false, other: 'them' }));
});
afterEach(() => {
  vi.unstubAllGlobals();
  Reflect.deleteProperty(navigator, 'locks');
});

/** As an earlier page of this browser heard it. */
function heard(on: boolean) {
  h.settings = { encryptedDms: on };
  vi.stubGlobal('indexedDB', new IDBFactory());
  renderHook(() => useE2eeEngine()).unmount();
  h.settings = undefined;
}

describe.each(SETTINGS)('setting off: %s', (_name, setting) => {
  it.each(BROWSERS)('with %s: all as ever', async (_browser, make) => {
    if (setting.before !== undefined) heard(setting.before);
    h.settings = setting.now;
    vi.stubGlobal('indexedDB', make());
    const started = vi.spyOn(DeviceEngine.prototype, 'start');
    const took = vi.spyOn(DeviceEngine.prototype, 'headers');
    const hook = renderHook(() => useE2eeEngine());

    // A send written before the look is done
    expect((await sendDm(socket, payload('n1'))).success).toBe(true);
    expect(getE2eeNeed()).toBe('none');
    // From then on: in the same tick, the same bytes
    void sendDm(socket, payload('n2'));
    expect(emit.mock.calls.map((call) => [call[0], call[1]])).toEqual([
      ['sendDirectMessage', payload('n1')],
      ['sendDirectMessage', payload('n2')],
    ]);
    // A file, a reaction, a clip: nothing to wait for
    expect(guardDm('c')).toBeUndefined();
    expect((await editDm({ message, spans, attachments: ['a1'] })).type).toBe('saved');
    expect(h.update.mock.calls[0][0]).toEqual({
      path: { id: 'm1' },
      body: { spans, attachments: ['a1'] },
      signal: undefined,
    });
    expect(h.records).not.toHaveBeenCalled();
    // A header some screen read goes nowhere: nothing holds it
    e2eeHeaders('c', 'them', ['header']);
    expect(started).not.toHaveBeenCalled();
    expect(took).not.toHaveBeenCalled();
    hook.unmount();
  }, 20_000);
});

describe('nothing heard of the server yet', () => {
  it('a send waits, asks again, and goes when the settings say off', async () => {
    vi.stubGlobal('indexedDB', new IDBFactory());
    const ask = vi.fn();
    configureDmSend(async () => ({ isGroup: false, other: 'them' }), ask);
    const hook = renderHook(() => useE2eeEngine());
    const sent = sendDm(socket, payload('n1'));
    expect(emit).not.toHaveBeenCalled();
    expect(ask).toHaveBeenCalled();
    h.settings = { encryptedDms: false };
    hook.rerender();
    expect((await sent).success).toBe(true);
    hook.unmount();
  });

  it('a remembered "on" stays unknown until the server answers', async () => {
    heard(true);
    vi.stubGlobal('indexedDB', new IDBFactory());
    const hook = renderHook(() => useE2eeEngine());
    await new Promise((resolve) => setTimeout(resolve, 30));
    expect(getE2eeNeed()).toBe('unknown');
    hook.unmount();
  });
});

describe('setting off in a browser that stored chats', () => {
  it.each(BROWSERS.slice(1))('with %s now, the engine still decides', async (_name, make) => {
    const before = new IDBFactory();
    await new DeviceStore(() => before).put(USER, 'not json', 1, 0);
    h.settings = { encryptedDms: false };
    vi.stubGlobal('indexedDB', before);
    const first = renderHook(() => useE2eeEngine());
    await waitFor(() => expect(getE2eeSnapshot().phase).toBe('unreadable'));
    first.unmount();

    vi.stubGlobal('indexedDB', make());
    const hook = renderHook(() => useE2eeEngine());
    await waitFor(() => expect(getE2eeNeed()).toBe('engine'), { timeout: 8_000 });
    hook.unmount();
  }, 20_000);
});
