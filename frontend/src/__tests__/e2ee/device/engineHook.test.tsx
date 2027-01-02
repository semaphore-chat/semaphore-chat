/** The hook and the module around the engine: when it runs, and what reaches the app. */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { renderHook, waitFor } from '@testing-library/react';
import { IDBFactory } from 'fake-indexeddb';
import { ServerEvents } from '@semaphore-chat/shared';
import * as sdk from '../../../api-client/sdk.gen';
import { e2eeKeepsChats, e2eeNudge, e2eeYes, getE2eeSnapshot, startE2ee } from '../../../e2ee/device';
import { useE2eeEngine } from '../../../hooks/useE2eeEngine';
import { DeviceEngine } from '../../../e2ee/device/engine';
import { DeviceStore } from '../../../e2ee/device/store';
import { fakeLocks, USER } from './fakes';

const user = vi.hoisted(() => ({ id: undefined as string | undefined }));
const settings = vi.hoisted(() => ({ value: undefined as { encryptedDms?: boolean } | undefined }));
const events = vi.hoisted(() => new Map<string, (payload: unknown) => void>());
const socket = vi.hoisted(() => {
  const handlers = new Map<string, () => void>();
  return {
    handlers,
    on: (name: string, handler: () => void) => handlers.set(name, handler),
    off: (name: string) => handlers.delete(name),
  };
});

vi.mock('../../../data/auth', () => ({ usePublicSettings: () => settings.value }));
vi.mock('../../../hooks/useSocket', () => ({ useSocket: () => socket }));
vi.mock('../../../socket-hub/useServerEvent', () => ({
  useServerEvent: (name: string, handler: (payload: unknown) => void) => events.set(name, handler),
}));
vi.mock('../../../utils/tokenService', () => {
  const sub = '11111111-1111-4111-8111-111111111111';
  const token = `x.${btoa(JSON.stringify({ sub, sid: '5e551000-0000-4000-8000-000000000001' }))}.x`;
  return { getAccessToken: () => token, getAccessTokenUserId: () => user.id ?? sub };
});
vi.mock('../../../api-client/sdk.gen', () => {
  // The server is down: what counts is that it was asked
  const down = () => vi.fn(async () => ({ response: { ok: false, status: 503 } }));
  return {
    authControllerGetSessions: down(),
    authControllerRevokeSession: down(),
    e2EeControllerAddEntries: down(),
    e2EeControllerCreateList: down(),
    e2EeControllerGetLists: down(),
    e2EeControllerGetMe: down(),
    e2EeControllerRegisterDevice: down(),
    e2EeKeysControllerGetHandover: down(),
    e2EeKeysControllerPutHandover: down(),
    e2EeRecordsControllerGetRecords: down(),
  };
});

const me = vi.mocked(sdk.e2EeControllerGetMe);
let factory: IDBFactory;
let opened: ReturnType<typeof vi.spyOn>;
let locked: ReturnType<typeof vi.fn>;
let locks: LockManager;

beforeEach(() => {
  vi.clearAllMocks();
  localStorage.clear();
  settings.value = undefined;
  factory = new IDBFactory();
  opened = vi.spyOn(factory, 'open');
  locks = fakeLocks();
  locked = vi.fn(locks.request.bind(locks));
  vi.stubGlobal('indexedDB', factory);
  Object.defineProperty(navigator, 'locks', { configurable: true, value: { request: locked } });
});

afterEach(() => {
  vi.unstubAllGlobals();
  Reflect.deleteProperty(navigator, 'locks');
});

describe('useE2eeEngine', () => {
  it.each([
    ['not known yet', undefined],
    ['missing, as from an old server', {}],
    ['off', { encryptedDms: false }],
  ])('makes no request, database or lock while the setting is %s', async (_name, value) => {
    settings.value = value;
    const hook = renderHook(() => useE2eeEngine());
    socket.handlers.get('connect')!();
    window.dispatchEvent(new Event('online'));
    events.get(ServerEvents.E2EE_DEVICE_WAITING)!({});
    await new Promise((resolve) => setTimeout(resolve, 30));
    expect([me.mock.calls.length, opened.mock.calls.length, locked.mock.calls.length]).toEqual([
      0, 0, 0,
    ]);
    expect(getE2eeSnapshot().phase).toBe('off');
    hook.unmount();
  });

  it('reads again on the three events and a reconnect, and stops when switched off', async () => {
    settings.value = { encryptedDms: true };
    const hook = renderHook(() => useE2eeEngine());
    await waitFor(() => expect(me).toHaveBeenCalled());
    const again = async (trigger: () => void) => {
      const before = me.mock.calls.length;
      trigger();
      await waitFor(() => expect(me.mock.calls.length).toBeGreaterThan(before));
    };
    await again(() => socket.handlers.get('connect')!());
    await again(() => window.dispatchEvent(new Event('online')));
    await again(() => events.get(ServerEvents.E2EE_DEVICE_WAITING)!({}));
    await again(() => events.get(ServerEvents.E2EE_DEVICE_ADDED)!({}));
    await again(() => events.get(ServerEvents.E2EE_LIST_CHANGED)!({ userId: USER }));

    settings.value = { encryptedDms: false };
    hook.rerender();
    // Running until the look found nothing to keep
    await waitFor(() => expect(getE2eeSnapshot().phase).toBe('off'));
    // The lock is free again
    await locks.request(`semaphore-e2ee:${USER}`, {}, () => undefined);
    const before = me.mock.calls.length;
    e2eeNudge();
    await new Promise((resolve) => setTimeout(resolve, 30));
    expect(me.mock.calls.length).toBe(before);
    hook.unmount();
  });
});

describe('the socket', () => {
  it('is what the engine asks for the connection it is on', async () => {
    const started = vi.spyOn(DeviceEngine.prototype, 'start');
    settings.value = { encryptedDms: true };
    Object.assign(socket, { connected: true, id: 'one' });
    const hook = renderHook(() => useE2eeEngine());
    await waitFor(() => expect(started).toHaveBeenCalled());
    const { deps } = started.mock.contexts[0] as unknown as { deps: { socket(): string | null } };
    expect(deps.socket()).toBe('one');
    Object.assign(socket, { connected: false });
    expect(deps.socket()).toBeNull();
    Object.assign(socket, { connected: true, id: 'two' });
    expect(deps.socket()).toBe('two');
    hook.unmount();
    expect(deps.socket()).toBeNull();
    Object.assign(socket, { connected: false, id: undefined });
    started.mockRestore();
  });
});

describe('a browser that keeps chats', () => {
  /** A record this app can't read: it may hold encrypted chats. */
  const keep = () => new DeviceStore(() => factory).put(USER, 'not json', 1, 0);

  it('runs the engine although the server says encryption is off', async () => {
    await keep();
    settings.value = { encryptedDms: false };
    const hook = renderHook(() => useE2eeEngine());
    await waitFor(() => expect(getE2eeSnapshot().phase).toBe('unreadable'));
    hook.unmount();
    expect(getE2eeSnapshot().phase).toBe('off');
  });

  it('waits for the setting to be read', async () => {
    await keep();
    opened.mockClear();
    const hook = renderHook(() => useE2eeEngine());
    await new Promise((resolve) => setTimeout(resolve, 30));
    expect([opened.mock.calls.length, getE2eeSnapshot().phase]).toEqual([0, 'off']);
    hook.unmount();
  });

  it('goes on running while the setting is switched off', async () => {
    await keep();
    settings.value = { encryptedDms: true };
    const hook = renderHook(() => useE2eeEngine());
    await waitFor(() => expect(getE2eeSnapshot().phase).toBe('unreadable'));
    const stop = vi.spyOn(DeviceEngine.prototype, 'stop');
    settings.value = { encryptedDms: false };
    hook.rerender();
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect([stop.mock.calls.length, getE2eeSnapshot().phase]).toEqual([0, 'unreadable']);
    stop.mockRestore();
    hook.unmount();
  });

  it('does not run for what was found of another user', async () => {
    await keep();
    settings.value = { encryptedDms: false };
    const hook = renderHook(() => useE2eeEngine());
    await waitFor(() => expect(getE2eeSnapshot().phase).toBe('unreadable'));
    user.id = '22222222-2222-4222-8222-222222222222';
    locked.mockClear();
    hook.rerender();
    await waitFor(() => expect(getE2eeSnapshot().phase).toBe('off'));
    await new Promise((resolve) => setTimeout(resolve, 30));
    // No engine was started for them before the look
    expect(locked).not.toHaveBeenCalled();
    user.id = USER;
    hook.unmount();
  });

  it('answers a failed look by what was stored before', async () => {
    vi.spyOn(DeviceStore.prototype, 'keepsChats').mockRejectedValueOnce(new Error('blocked'));
    // Nothing was ever stored here: a failed look finds nothing
    expect(await e2eeKeepsChats(USER)).toBe('nothing');
    expect(await e2eeKeepsChats(USER)).toBe('nothing');
    await keep();
    expect(await e2eeKeepsChats(USER)).toBe('keeps');
  });

  it('reads a chat again when its records changed, and after a reconnect', async () => {
    settings.value = { encryptedDms: true };
    const changed = vi.spyOn(DeviceEngine.prototype, 'recordsChanged');
    const reconnected = vi.spyOn(DeviceEngine.prototype, 'reconnected');
    const resumed = vi.spyOn(DeviceEngine.prototype, 'resume');
    const hook = renderHook(() => useE2eeEngine());
    events.get(ServerEvents.DM_ENCRYPTION_CHANGED)!({ directMessageGroupId: 'chat' });
    socket.handlers.get('connect')!();
    document.dispatchEvent(new Event('visibilitychange'));
    expect(changed).toHaveBeenCalledWith('chat');
    expect(reconnected).toHaveBeenCalledTimes(1);
    expect(resumed).toHaveBeenCalledTimes(1);
    hook.unmount();
  });
});

describe('an error in the engine', () => {
  it('does not reach the app when it can not be started', () => {
    let stop!: () => void;
    expect(() => (stop = startE2ee('64f0c0ffee00112233445566'))).not.toThrow();
    expect(() => stop()).not.toThrow();
    expect(getE2eeSnapshot().phase).toBe('off');
  });

  it('does not reach the app from the store or the lock', async () => {
    settings.value = { encryptedDms: true };
    opened.mockImplementation(() => {
      throw new Error('blocked');
    });
    const hook = renderHook(() => useE2eeEngine());
    await waitFor(() => expect(getE2eeSnapshot().phase).toBe('unreadable'));
    expect(await e2eeYes('x', '', true)).toBeNull();
    hook.unmount();

    locked.mockRejectedValue(new DOMException('no', 'SecurityError'));
    const other = renderHook(() => useE2eeEngine());
    await waitFor(() => expect(getE2eeSnapshot().phase).toBe('stopped'));
    expect(await e2eeYes('x', '', true)).toBeNull();
    other.unmount();
  });
});
