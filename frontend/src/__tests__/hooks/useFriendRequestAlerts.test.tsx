import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { renderHook, waitFor, act } from '@testing-library/react';
import React from 'react';
import { http, HttpResponse } from 'msw';
import { MemoryRouter, useLocation } from 'react-router-dom';
import { ServerEvents } from '@semaphore-chat/shared';
import { createTestQueryClient, createFakeElectronAPI } from '../test-utils';
import { createTestHubWrapper } from '../test-utils/wrappers';
import { createEventBus } from '../../socket-hub/emitter';
import {
  friendsControllerGetPendingRequestsQueryKey,
  notificationsControllerGetSettingsQueryKey,
} from '../../api-client/@tanstack/react-query.gen';
import { setElectronAPIOverride } from '../../utils/electronBridge';
import { useFriendRequestAlerts } from '../../hooks/useFriendRequestAlerts';
import { server } from '../msw/server';
import { OTHER_WINDOW_WAIT_MS, isAnotherWindowFocused } from '../../utils/friendRequestAlerts';
import { useNotificationSideEffects } from '../../hooks/useNotificationSideEffects';

vi.mock('../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});

const focus = { value: false };
vi.mock('../../hooks/useWindowFocus', () => ({ useWindowFocus: () => focus.value }));

interface Raised {
  title: string;
  options: NotificationOptions;
  close: ReturnType<typeof vi.fn>;
  onclick: (() => void) | null;
}
let shown: Raised[] = [];
class FakeNotification {
  static permission = 'granted';
  close = vi.fn();
  onclick: (() => void) | null = null;
  constructor(public title: string, public options: NotificationOptions) {
    shown.push(this);
  }
}
const pushed: { tag: string; data: { sentAt: number }; close: ReturnType<typeof vi.fn> }[] = [];

const settingsRow = (overrides: Record<string, unknown> = {}) => ({
  desktopEnabled: true,
  doNotDisturb: false,
  dndStartTime: null,
  dndEndTime: null,
  friendRequestNotifications: true,
  ...overrides,
});

let nextId = 0;
const newId = () => `f-${++nextId}`;
const alertFor = (friendshipId: string, sender: Record<string, unknown> = {}) => ({
  friendshipId,
  sender: { id: 'u-2', username: 'mira', displayName: 'Mira', ...sender },
  sentAt: new Date().toISOString(),
});
const ended = (friendshipId: string) => ({ friendshipId, userAId: 'u-2', userBId: 'u-1' });

function setup({ settings = settingsRow() as Record<string, unknown> | null, incoming = [] as string[] } = {}) {
  const queryClient = createTestQueryClient();
  queryClient.setDefaultOptions({ queries: { staleTime: Infinity, retry: false } });
  if (settings) queryClient.setQueryData(notificationsControllerGetSettingsQueryKey(), settings);
  const listed = (ids: string[], updatedAt?: number) =>
    queryClient.setQueryData(friendsControllerGetPendingRequestsQueryKey(), {
      sent: [],
      received: ids.map((id) => ({ id, status: 'PENDING', createdAt: '2026-01-01T00:00:00Z', userA: { id: 'u-2', username: 'mira' } })),
    } as never, { updatedAt });
  listed(incoming);
  const bus = createEventBus();
  const Hub = createTestHubWrapper({ queryClient, eventBus: bus });
  const path = { value: '' };
  function Where() {
    const location = useLocation();
    path.value = location.pathname + location.search;
    return null;
  }
  const wrapper = ({ children }: { children: React.ReactNode }) => (
    <MemoryRouter>
      <Where />
      <Hub>{children}</Hub>
    </MemoryRouter>
  );
  const view = renderHook(
    () => {
      useFriendRequestAlerts();
      useNotificationSideEffects();
    },
    { wrapper },
  );
  const emit = (event: ServerEvents, payload: unknown) =>
    act(async () => {
      bus.emit(event as never, payload as never);
    });
  // Waits out the question to the other tabs
  const notify = async (id: string, sender?: Record<string, unknown>) => {
    await emit(ServerEvents.FRIEND_REQUEST_NOTIFY, alertFor(id, sender));
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, OTHER_WINDOW_WAIT_MS + 50));
    });
  };
  return { emit, listed, path, notify, unmount: view.unmount, queryClient };
}

describe('useFriendRequestAlerts', () => {
  beforeEach(() => {
    shown = [];
    pushed.length = 0;
    focus.value = false;
    vi.stubGlobal('Notification', FakeNotification);
    vi.stubGlobal('isSecureContext', true);
    Object.defineProperty(navigator, 'serviceWorker', {
      value: { getRegistration: async () => ({ getNotifications: async () => pushed }) },
      configurable: true,
    });
  });

  afterEach(() => {
    vi.unstubAllGlobals();
    delete (navigator as { serviceWorker?: unknown }).serviceWorker;
  });

  it('shows a silent alert tagged by the request, with the display name stripped of bidi controls', async () => {
    const { notify } = setup();
    const id = newId();
    await notify(id, { displayName: '\u202eMira' });

    expect(shown).toHaveLength(1);
    expect(shown[0].title).toBe('Mira');
    expect(shown[0].options).toMatchObject({ body: 'Sent you a friend request', tag: `friend-request:${id}`, silent: true });
  });

  it('names the username when there is no display name', async () => {
    const { notify } = setup();
    await notify(newId(), { displayName: null });
    expect(shown[0].title).toBe('mira');
  });

  it.each([
    ['desktop notifications are off', { desktopEnabled: false }],
    ['friend request alerts are off', { friendRequestNotifications: false }],
    ['Do Not Disturb is on', { doNotDisturb: true }],
  ])('shows nothing when %s', async (_name, overrides) => {
    const { notify } = setup({ settings: settingsRow(overrides) });
    await notify(newId());
    expect(shown).toHaveLength(0);
  });

  it('still alerts when the server has no friend request setting', async () => {
    const { notify } = setup({ settings: settingsRow({ friendRequestNotifications: undefined }) });
    await notify(newId());
    expect(shown).toHaveLength(1);
  });

  it('shows nothing while the window is focused', async () => {
    focus.value = true;
    const { notify } = setup();
    await notify(newId());
    expect(shown).toHaveLength(0);
  });

  it('opens the pending requests on a click', async () => {
    const { notify, path } = setup();
    await notify(newId());
    act(() => shown[0].onclick?.());
    expect(path.value).toBe('/friends?tab=pending');
  });

  it.each([
    ServerEvents.FRIEND_REQUEST_ACCEPTED,
    ServerEvents.FRIEND_REQUEST_DECLINED,
    ServerEvents.FRIEND_REQUEST_CANCELLED,
  ])('takes the alert down on %s, and the pushed one with it', async (event) => {
    const { notify, emit } = setup();
    const id = newId();
    const worker = { tag: `friend-request:${id}`, data: { sentAt: 1 }, close: vi.fn() };
    await notify(id);
    pushed.push(worker);

    await emit(event, ended(id));

    expect(shown[0].close).toHaveBeenCalled();
    await waitFor(() => expect(worker.close).toHaveBeenCalled());
  });

  it('drops an alert that arrives after the request ended', async () => {
    const { notify, emit } = setup();
    const id = newId();
    await emit(ServerEvents.FRIEND_REQUEST_CANCELLED, ended(id));
    await notify(id);
    expect(shown).toHaveLength(0);
  });

  it('takes down an alert whose end was missed, once a newer list no longer has the request', async () => {
    const { notify, listed } = setup();
    const gone = newId();
    const still = newId();
    await notify(gone);
    await notify(still);

    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 2));
      listed([still]);
    });

    await waitFor(() => expect(shown[0].close).toHaveBeenCalled());
    expect(shown[1].close).not.toHaveBeenCalled();
  });

  it('closes pushed alerts for requests no longer waiting when the app opens', async () => {
    const gone = { tag: 'friend-request:old', data: { sentAt: 1 }, close: vi.fn() };
    const still = { tag: 'friend-request:kept', data: { sentAt: 1 }, close: vi.fn() };
    const other = { tag: 'notification-1', data: { sentAt: 1 }, close: vi.fn() };
    pushed.push(gone, still, other);

    setup({ incoming: ['kept'] });

    await waitFor(() => expect(gone.close).toHaveBeenCalled());
    expect(still.close).not.toHaveBeenCalled();
    expect(other.close).not.toHaveBeenCalled();
  });

  it('in Electron shows through the bridge, clears by tag, and opens Pending on a click', async () => {
    let click: (tag: string) => void = () => {};
    const api = createFakeElectronAPI({
      showNotification: vi.fn(),
      clearNotifications: vi.fn(),
      onNotificationClick: vi.fn((callback: (tag: string) => void) => {
        click = callback;
        return () => {};
      }),
    });
    setElectronAPIOverride(api);
    const { notify, emit, path } = setup();
    const id = newId();

    await notify(id);
    expect(api.showNotification).toHaveBeenCalledWith(
      expect.objectContaining({ title: 'Mira', tag: `friend-request:${id}`, silent: true }),
    );

    act(() => click(`friend-request:${id}`));
    expect(path.value).toBe('/friends?tab=pending');

    await emit(ServerEvents.FRIEND_REQUEST_ACCEPTED, ended(id));
    expect(api.clearNotifications).toHaveBeenCalledWith(`friend-request:${id}`);
  });

  /** A service worker registration that holds what it is asked to show. */
  function fakeRegistration() {
    const open: { title: string; tag: string; data: { sentAt: number }; close: ReturnType<typeof vi.fn> }[] = [];
    const showNotification = vi.fn(async (title: string, options: NotificationOptions) => {
      open.push({ title, tag: options.tag!, data: options.data as { sentAt: number }, close: vi.fn() });
    });
    Object.defineProperty(navigator, 'serviceWorker', {
      value: { getRegistration: async () => ({ showNotification, getNotifications: async () => open }) },
      configurable: true,
    });
    return { open, showNotification };
  }

  it('raises the alert through the service worker registration, with the push\'s tag and data', async () => {
    const { open, showNotification } = fakeRegistration();
    const { notify, emit } = setup();
    const id = newId();

    await notify(id);

    expect(shown).toHaveLength(0);
    expect(showNotification).toHaveBeenCalledWith(
      'Mira',
      expect.objectContaining({
        body: 'Sent you a friend request',
        tag: `friend-request:${id}`,
        silent: true,
        data: expect.objectContaining({ type: 'FRIEND_REQUEST', v: 1, friendshipId: id, senderId: 'u-2' }),
      }),
    );
    await emit(ServerEvents.FRIEND_REQUEST_ACCEPTED, ended(id));
    await waitFor(() => expect(open[0].close).toHaveBeenCalled());
  });

  it('falls back to a page notification when the registration cannot show one', async () => {
    fakeRegistration().showNotification.mockRejectedValue(new TypeError('no active worker'));
    const { notify } = setup();
    await notify(newId());
    expect(shown).toHaveLength(1);
  });

  it('keeps a newer alert, the page\'s and a pushed one, when an older list arrives', async () => {
    const { notify, listed } = setup();
    const id = newId();
    const now = Date.now();
    const newer = { tag: 'friend-request:pushed-newer', data: { sentAt: now + 60_000 }, close: vi.fn() };
    const older = { tag: 'friend-request:pushed-older', data: { sentAt: 1 }, close: vi.fn() };
    await notify(id);
    pushed.push(newer, older);

    await act(async () => listed([], now - 10_000));

    await waitFor(() => expect(older.close).toHaveBeenCalled());
    expect(shown[0].close).not.toHaveBeenCalled();
    expect(newer.close).not.toHaveBeenCalled();
  });

  it('takes its alerts down when it unmounts, without marking the requests ended', async () => {
    const first = setup();
    const id = newId();
    await first.notify(id);

    first.unmount();
    expect(shown[0].close).toHaveBeenCalled();

    await setup().notify(id);
    expect(shown).toHaveLength(2);
  });

  it('clears its alerts by tag in Electron when it unmounts', async () => {
    const api = createFakeElectronAPI({ showNotification: vi.fn(), clearNotifications: vi.fn() });
    setElectronAPIOverride(api);
    const { notify, unmount } = setup();
    const id = newId();
    await notify(id);
    expect(api.clearNotifications).not.toHaveBeenCalled();

    unmount();

    expect(api.clearNotifications).toHaveBeenCalledWith(`friend-request:${id}`);
  });

  it('shows nothing while another tab of the app has focus', async () => {
    const other = new BroadcastChannel('semaphore:window-focus');
    other.onmessage = () => other.postMessage({ type: 'focused' });
    const { notify } = setup();

    await notify(newId());
    other.close();

    expect(shown).toHaveLength(0);
  });

  it('answers another tab only while this one has focus', async () => {
    const hasFocus = vi.spyOn(document, 'hasFocus').mockReturnValue(false);
    setup();
    expect(await isAnotherWindowFocused()).toBe(false);
    hasFocus.mockReturnValue(true);
    expect(await isAnotherWindowFocused()).toBe(true);
    hasFocus.mockRestore();
  });

  it('waits for the settings before alerting, so Do Not Disturb holds', async () => {
    let answer: () => void = () => {};
    server.use(
      http.get('*/api/notifications/settings', async () => {
        await new Promise<void>((resolve) => (answer = resolve));
        return HttpResponse.json(settingsRow({ doNotDisturb: true }));
      }),
    );
    const { emit, queryClient } = setup({ settings: null });
    await emit(ServerEvents.FRIEND_REQUEST_NOTIFY, alertFor(newId()));
    expect(shown).toHaveLength(0);

    await waitFor(() =>
      expect(queryClient.isFetching({ queryKey: notificationsControllerGetSettingsQueryKey() })).toBe(1),
    );
    await act(async () => {
      answer();
      await new Promise((resolve) => setTimeout(resolve, OTHER_WINDOW_WAIT_MS + 50));
    });

    expect(shown).toHaveLength(0);
  });

  it('asks for the pending list again on window focus, and takes down what it no longer holds', async () => {
    let asked = 0;
    server.use(
      http.get('*/api/friends/requests', () => {
        asked++;
        return HttpResponse.json({ sent: [], received: [] });
      }),
    );
    setup();
    const late = { tag: 'friend-request:late', data: { sentAt: 1 }, close: vi.fn() };
    pushed.push(late);

    act(() => void window.dispatchEvent(new Event('focus')));

    await waitFor(() => expect(late.close).toHaveBeenCalled());
    expect(asked).toBe(1);
  });
});
