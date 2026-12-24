import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { renderHook, act, waitFor } from '@testing-library/react';
import React from 'react';
import { http, HttpResponse } from 'msw';
import { MemoryRouter, useLocation } from 'react-router-dom';
import { NotificationType, ServerEvents } from '@semaphore-chat/shared';
import { createTestQueryClient, createFakeElectronAPI } from '../test-utils';
import { createTestHubWrapper } from '../test-utils/wrappers';
import { createEventBus } from '../../socket-hub/emitter';
import { notificationsControllerGetSettingsQueryKey } from '../../api-client/@tanstack/react-query.gen';
import { setElectronAPIOverride } from '../../utils/electronBridge';
import { useNotificationSideEffects } from '../../hooks/useNotificationSideEffects';
import { server } from '../msw/server';

vi.mock('../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});

const sound = vi.hoisted(() => vi.fn());
vi.mock('../../hooks/useSound', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../../hooks/useSound')>()),
  playSound: sound,
}));

let paged: { title: string; options: NotificationOptions; close: ReturnType<typeof vi.fn> }[] = [];
class FakeNotification {
  static permission = 'granted';
  close = vi.fn();
  onclick: (() => void) | null = null;
  constructor(public title: string, public options: NotificationOptions) {
    paged.push(this);
  }
}

interface Shown {
  tag: string;
  data: unknown;
  silent?: boolean | null;
  close: () => void;
}

/** Whether the browser holds a push subscription for this app. */
let subscribed = false;

/** A registration that keeps what is on screen, replacing by tag as the browser does. */
function fakeWorker() {
  const screen = new Map<string, Shown>();
  const showNotification = vi.fn(async (_title: string, options: NotificationOptions) => {
    const tag = options.tag!;
    screen.set(tag, { tag, data: options.data, silent: options.silent, close: () => screen.delete(tag) });
  });
  const getNotifications = async (filter?: { tag?: string }) =>
    [...screen.values()].filter((n) => !filter?.tag || n.tag === filter.tag);
  const pushManager = { getSubscription: async () => (subscribed ? {} : null) };
  const container = Object.assign(new EventTarget(), {
    getRegistration: async () => ({ showNotification, getNotifications, pushManager }),
  });
  Object.defineProperty(navigator, 'serviceWorker', { configurable: true, value: container });
  return { screen, showNotification, container };
}

const settingsRow = (overrides: Record<string, unknown> = {}) => ({
  desktopEnabled: true,
  playSound: true,
  doNotDisturb: false,
  dndStartTime: null,
  dndEndTime: null,
  ...overrides,
});

let nextId = 0;
const message = (overrides: Record<string, unknown> = {}) => ({
  notificationId: `n-${++nextId}`,
  type: NotificationType.DIRECT_MESSAGE,
  messageId: 'm-1',
  channelId: null,
  communityId: null,
  channelName: null,
  directMessageGroupId: 'g-1',
  authorId: 'u-2',
  author: { id: 'u-2', username: 'mira', avatarUrl: null },
  message: null,
  createdAt: new Date().toISOString(),
  read: false,
  ...overrides,
});

function setup({ settings = settingsRow() as Record<string, unknown> | null } = {}) {
  const queryClient = createTestQueryClient();
  queryClient.setDefaultOptions({ queries: { staleTime: Infinity, retry: false } });
  if (settings) queryClient.setQueryData(notificationsControllerGetSettingsQueryKey(), settings);
  const bus = createEventBus();
  const Hub = createTestHubWrapper({ queryClient, eventBus: bus });
  const wrapper = ({ children }: { children: React.ReactNode }) => (
    <MemoryRouter>
      <Hub>{children}</Hub>
    </MemoryRouter>
  );
  const { result } = renderHook(
    () => {
      useNotificationSideEffects();
      const { pathname, search } = useLocation();
      return pathname + search;
    },
    { wrapper },
  );
  const emit = (event: ServerEvents, payload: unknown) =>
    act(async () => {
      bus.emit(event as never, payload as never);
      await new Promise((resolve) => setTimeout(resolve, 20));
    });
  return { emit, path: () => result.current };
}

/** The settings request, answered when the test says so. */
function slowSettings() {
  let answer!: (row: Record<string, unknown> | null) => void;
  const answered = new Promise<Record<string, unknown> | null>((resolve) => (answer = resolve));
  server.use(
    http.get('http://localhost:3000/api/notifications/settings', async () => {
      const row = await answered;
      return row ? HttpResponse.json(row) : new HttpResponse(null, { status: 500 });
    }),
  );
  return async (row: Record<string, unknown> | null) => {
    await act(async () => {
      answer(row);
      await new Promise((resolve) => setTimeout(resolve, 100));
    });
  };
}

beforeEach(() => {
  paged = [];
  subscribed = false;
  sound.mockReset().mockResolvedValue(true);
  vi.stubGlobal('Notification', FakeNotification);
  Object.defineProperty(window, 'isSecureContext', { configurable: true, value: true });
});

afterEach(() => {
  delete (navigator as { serviceWorker?: unknown }).serviceWorker;
  setElectronAPIOverride(null);
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  vi.useRealTimers();
});

describe('message alerts with a service worker (#1479)', () => {
  it('raises one silent alert through the worker, with what its click needs, and one sound', async () => {
    const worker = fakeWorker();
    const { emit } = setup();
    const payload = message();

    await emit(ServerEvents.NEW_NOTIFICATION, payload);

    expect(paged).toHaveLength(0);
    expect(worker.screen.get(payload.notificationId)).toMatchObject({
      silent: true,
      data: { notificationId: payload.notificationId, directMessageGroupId: 'g-1' },
    });
    expect(sound).toHaveBeenCalledTimes(1);
  });

  it('leaves a push that got there first alone, with no second sound', async () => {
    const worker = fakeWorker();
    const { emit } = setup();
    const payload = message();
    const close = vi.fn();
    worker.screen.set(payload.notificationId, { tag: payload.notificationId, data: {}, close });

    await emit(ServerEvents.NEW_NOTIFICATION, payload);

    expect(worker.showNotification).not.toHaveBeenCalled();
    expect(paged).toHaveLength(0);
    expect(sound).not.toHaveBeenCalled();
  });

  it('falls back to a page notification when the worker cannot show one', async () => {
    fakeWorker().showNotification.mockRejectedValue(new Error('no active worker'));
    const { emit } = setup();

    await emit(ServerEvents.NEW_NOTIFICATION, message());

    expect(paged).toHaveLength(1);
    expect(sound).toHaveBeenCalledTimes(1);
  });

  it.each<[string, (id: string) => [ServerEvents, unknown]]>([
    ['this one read', (id: string) => [ServerEvents.NOTIFICATION_READ, { notificationId: id }]],
    ['it dismissed', (id: string) => [ServerEvents.NOTIFICATION_DISMISSED, { notificationId: id }]],
    ['its DM read', () => [ServerEvents.NOTIFICATIONS_READ, { scope: 'directMessage', directMessageGroupId: 'g-1' }]],
    ['all read', () => [ServerEvents.NOTIFICATIONS_READ, { scope: 'all' }]],
  ])('takes the alert down when another device reports %s', async (_name, event) => {
    const worker = fakeWorker();
    const { emit } = setup();
    const payload = message();
    await emit(ServerEvents.NEW_NOTIFICATION, payload);
    expect(worker.screen.size).toBe(1);

    const [name, body] = event(payload.notificationId);
    await emit(name, body);

    await waitFor(() => expect(worker.screen.size).toBe(0));
  });

  it('keeps a thread reply when its channel is read, and other conversations', async () => {
    const worker = fakeWorker();
    const { emit } = setup();
    const inChannel = { directMessageGroupId: null, channelId: 'ch-1', communityId: 'c-1' };
    await emit(ServerEvents.NEW_NOTIFICATION, message({ ...inChannel, type: NotificationType.THREAD_REPLY }));
    await emit(ServerEvents.NEW_NOTIFICATION, message());

    await emit(ServerEvents.NOTIFICATIONS_READ, { scope: 'channel', channelId: 'ch-1' });

    expect(worker.screen.size).toBe(2);
  });

  // The backend keeps it unread when the DM is read
  it('keeps a thread reply when its DM is read', async () => {
    const worker = fakeWorker();
    const { emit } = setup();
    const reply = message({ type: NotificationType.THREAD_REPLY });
    await emit(ServerEvents.NEW_NOTIFICATION, reply);
    await emit(ServerEvents.NEW_NOTIFICATION, message());

    await emit(ServerEvents.NOTIFICATIONS_READ, { scope: 'directMessage', directMessageGroupId: 'g-1' });

    await waitFor(() => expect([...worker.screen.keys()]).toEqual([reply.notificationId]));
  });

  it('uses the sound of the OS when the app may not play its own', async () => {
    const worker = fakeWorker();
    sound.mockResolvedValue(false);
    const { emit } = setup();
    const payload = message();

    await emit(ServerEvents.NEW_NOTIFICATION, payload);

    expect(worker.screen.get(payload.notificationId)?.silent).toBe(false);
  });

  it('uses the sound of the OS when the app sound is slow to start', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const worker = fakeWorker();
    sound.mockReturnValue(new Promise(() => {}));
    const { emit } = setup();
    const payload = message();
    await emit(ServerEvents.NEW_NOTIFICATION, payload);

    await act(() => vi.advanceTimersByTimeAsync(1100));

    await waitFor(() => expect(worker.screen.get(payload.notificationId)?.silent).toBe(false));
  });

  it('takes the page to the conversation the worker asks for, and answers', async () => {
    const { container } = fakeWorker();
    const { path } = setup();
    const channel = new MessageChannel();
    const answered = new Promise((resolve) => (channel.port1.onmessage = resolve));

    act(() => {
      container.dispatchEvent(
        new MessageEvent('message', {
          data: { type: 'OPEN_NOTIFICATION', hash: '#/community/c-1/channel/ch-1' },
          ports: [channel.port2],
        }),
      );
    });

    await answered;
    expect(path()).toBe('/community/c-1/channel/ch-1');
    channel.port1.close();
  });

  it.each(['rejects', 'never answers'])('raises the alert once when the lock %s', async (how) => {
    const worker = fakeWorker();
    const request = vi.fn((_name: string, options: LockOptions) =>
      how === 'rejects'
        ? Promise.reject(new DOMException('denied', 'SecurityError'))
        : new Promise((_resolve, reject) => {
            options.signal!.addEventListener('abort', () => reject(options.signal!.reason));
          }),
    );
    Object.defineProperty(navigator, 'locks', { configurable: true, value: { request } });
    vi.spyOn(AbortSignal, 'timeout').mockImplementation(() => {
      const abort = new AbortController();
      setTimeout(() => abort.abort(), 0);
      return abort.signal;
    });
    const { emit } = setup();

    await emit(ServerEvents.NEW_NOTIFICATION, message());

    expect(worker.showNotification).toHaveBeenCalledTimes(1);
    expect(sound).toHaveBeenCalledTimes(1);
    delete (navigator as { locks?: unknown }).locks;
  });
});

describe('message alerts on Android (#1479)', () => {
  beforeEach(() => {
    vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue('Mozilla/5.0 (Linux; Android 15) Chrome/140 Mobile');
  });

  it('leaves the OS notification to the push when push is on', async () => {
    const worker = fakeWorker();
    subscribed = true;
    const { emit } = setup();

    await emit(ServerEvents.NEW_NOTIFICATION, message());

    expect(worker.showNotification).not.toHaveBeenCalled();
    expect(paged).toHaveLength(0);
    // The push is held back while the user is active: the app's own sound stays
    expect(sound).toHaveBeenCalledTimes(1);
  });

  it('raises an alert that sounds and vibrates when push is off', async () => {
    const worker = fakeWorker();
    const { emit } = setup();
    const payload = message();

    await emit(ServerEvents.NEW_NOTIFICATION, payload);

    expect(worker.screen.get(payload.notificationId)?.silent).toBe(false);
    expect(sound).not.toHaveBeenCalled();
  });

  it('sounds in the app when no OS notification can be raised', async () => {
    fakeWorker().showNotification.mockRejectedValue(new Error('no active worker'));
    vi.stubGlobal(
      'Notification',
      Object.assign(
        class {
          constructor() {
            throw new TypeError('Illegal constructor');
          }
        },
        { permission: 'granted' },
      ),
    );
    const { emit } = setup();

    await emit(ServerEvents.NEW_NOTIFICATION, message());

    expect(sound).toHaveBeenCalledTimes(1);
  });
});

describe('message alerts without a service worker', () => {
  it('raises one page notification and closes it once read', async () => {
    const { emit } = setup();
    const payload = message();

    await emit(ServerEvents.NEW_NOTIFICATION, payload);
    expect(paged).toHaveLength(1);
    expect(paged[0].options).toMatchObject({ tag: payload.notificationId, silent: true });
    expect(sound).toHaveBeenCalledTimes(1);

    await emit(ServerEvents.NOTIFICATION_READ, { notificationId: payload.notificationId });
    expect(paged[0].close).toHaveBeenCalled();
  });

  it('only sounds without notification permission', async () => {
    vi.stubGlobal('Notification', Object.assign(class extends FakeNotification {}, { permission: 'default' }));
    const { emit } = setup();

    await emit(ServerEvents.NEW_NOTIFICATION, message());

    expect(paged).toHaveLength(0);
    expect(sound).toHaveBeenCalledTimes(1);
  });

  it('alerts once through the desktop app, and clears it once read', async () => {
    const worker = fakeWorker();
    const api = createFakeElectronAPI({ showNotification: vi.fn(), clearNotifications: vi.fn() });
    setElectronAPIOverride(api);
    const { emit } = setup();
    const payload = message();

    await emit(ServerEvents.NEW_NOTIFICATION, payload);
    expect(api.showNotification).toHaveBeenCalledTimes(1);
    expect(worker.showNotification).not.toHaveBeenCalled();

    await emit(ServerEvents.NOTIFICATION_READ, { notificationId: payload.notificationId });
    expect(api.clearNotifications).toHaveBeenCalledWith(payload.notificationId);
  });
});

describe('message alerts and the notification settings (#1487)', () => {
  it('only sounds with desktop notifications off', async () => {
    const { showNotification } = fakeWorker();
    const { emit } = setup({ settings: settingsRow({ desktopEnabled: false }) });

    await emit(ServerEvents.NEW_NOTIFICATION, message());

    expect(showNotification).not.toHaveBeenCalled();
    expect(paged).toHaveLength(0);
    expect(sound).toHaveBeenCalledTimes(1);
  });

  it('shows the notification without any sound with sounds off', async () => {
    const { showNotification } = fakeWorker();
    const { emit } = setup({ settings: settingsRow({ playSound: false }) });

    await emit(ServerEvents.NEW_NOTIFICATION, message());

    expect(sound).not.toHaveBeenCalled();
    expect(showNotification).toHaveBeenCalledTimes(1);
    expect(showNotification).toHaveBeenCalledWith(expect.any(String), expect.objectContaining({ silent: true }));
  });

  it('does nothing with both off', async () => {
    const { showNotification } = fakeWorker();
    const { emit } = setup({ settings: settingsRow({ desktopEnabled: false, playSound: false }) });

    await emit(ServerEvents.NEW_NOTIFICATION, message());

    expect(showNotification).not.toHaveBeenCalled();
    expect(sound).not.toHaveBeenCalled();
  });
});

describe('message alerts before the settings have loaded (#1479)', () => {
  it('stays quiet when they turn out to say Do Not Disturb', async () => {
    const answer = slowSettings();
    const { emit } = setup({ settings: null });
    await emit(ServerEvents.NEW_NOTIFICATION, message());

    await answer(settingsRow({ doNotDisturb: true }));

    expect(paged).toHaveLength(0);
    expect(sound).not.toHaveBeenCalled();
  });

  it('alerts once they arrive without Do Not Disturb', async () => {
    const answer = slowSettings();
    const { emit } = setup({ settings: null });
    await emit(ServerEvents.NEW_NOTIFICATION, message());
    expect(paged).toHaveLength(0);
    expect(sound).not.toHaveBeenCalled();

    await answer(settingsRow());

    await waitFor(() => expect(paged).toHaveLength(1));
    expect(sound).toHaveBeenCalledTimes(1);
  });

  it('drops an alert read while it waited', async () => {
    const answer = slowSettings();
    const { emit } = setup({ settings: null });
    const payload = message();
    await emit(ServerEvents.NEW_NOTIFICATION, payload);
    await emit(ServerEvents.NOTIFICATION_READ, { notificationId: payload.notificationId });

    await answer(settingsRow());

    expect(paged).toHaveLength(0);
    expect(sound).not.toHaveBeenCalled();
  });

  it('raises a silent notification, with no sound, when they cannot be had', async () => {
    const answer = slowSettings();
    const { emit } = setup({ settings: null });
    await emit(ServerEvents.NEW_NOTIFICATION, message());

    await answer(null);

    await waitFor(() => expect(paged).toHaveLength(1));
    expect(paged[0].options.silent).toBe(true);
    expect(sound).not.toHaveBeenCalled();
  });

  it('waits 5 seconds for them at most, then raises it silently', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const answer = slowSettings();
    const { emit } = setup({ settings: null });
    await emit(ServerEvents.NEW_NOTIFICATION, message());
    await act(() => vi.advanceTimersByTimeAsync(4000));
    expect(paged).toHaveLength(0);

    await act(() => vi.advanceTimersByTimeAsync(1100));

    await waitFor(() => expect(paged).toHaveLength(1));
    expect(paged[0].options.silent).toBe(true);
    expect(sound).not.toHaveBeenCalled();
    await answer(null);
  });
});

describe('a click on an alert about a thread reply', () => {
  it('opens the channel with the thread', async () => {
    let click: (id: string) => void = () => {};
    setElectronAPIOverride(
      createFakeElectronAPI({
        onNotificationClick: (callback: (id: string) => void) => {
          click = callback;
          return () => {};
        },
      }),
    );
    const { emit, path } = setup();
    const payload = message({
      type: NotificationType.USER_MENTION,
      channelId: 'c-1',
      communityId: 'co-1',
      directMessageGroupId: null,
      parentMessageId: 'p-1',
    });

    await emit(ServerEvents.NEW_NOTIFICATION, payload);
    act(() => click(payload.notificationId));

    expect(path()).toBe('/community/co-1/channel/c-1?highlight=p-1&thread=p-1');
  });
});

describe('a click on an incoming call alert', () => {
  it('opens the DM of a call from a clicked desktop notification (Electron reports clicks by tag)', () => {
    let click: (id: string) => void = () => {};
    setElectronAPIOverride(
      createFakeElectronAPI({
        onNotificationClick: (callback: (id: string) => void) => {
          click = callback;
          return () => {};
        },
      }),
    );
    const { path } = setup();

    act(() => click('dm-call-dm-9'));

    expect(path()).toBe('/direct-messages?group=dm-9');
  });
});
