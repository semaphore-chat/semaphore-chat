import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { renderHook, waitFor, act } from '@testing-library/react';
import React from 'react';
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
import { useNotificationSideEffects } from '../../hooks/useNotificationSideEffects';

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

function setup({ settings = settingsRow() as Record<string, unknown>, incoming = [] as string[] } = {}) {
  const queryClient = createTestQueryClient();
  queryClient.setDefaultOptions({ queries: { staleTime: Infinity, retry: false } });
  queryClient.setQueryData(notificationsControllerGetSettingsQueryKey(), settings);
  const listed = (ids: string[]) =>
    queryClient.setQueryData(friendsControllerGetPendingRequestsQueryKey(), {
      sent: [],
      received: ids.map((id) => ({ id, status: 'PENDING', createdAt: '2026-01-01T00:00:00Z', userA: { id: 'u-2', username: 'mira' } })),
    } as never);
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
  renderHook(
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
  return { emit, listed, path, notify: (id: string, sender?: Record<string, unknown>) => emit(ServerEvents.FRIEND_REQUEST_NOTIFY, alertFor(id, sender)) };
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
});
