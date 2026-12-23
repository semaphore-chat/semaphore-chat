/**
 * "Which conversation is on screen" (web sweep 2026-12-23, findings 1 and 7), with the app's real router: a
 * HashRouter, so `window.location.pathname` stays '/' as in production. Set by the router, read by the alerts,
 * the unread bump and the auto-mark-read of notifications.
 */
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import React from 'react';
import { render, act, waitFor } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { HashRouter } from 'react-router-dom';
import { http, HttpResponse } from 'msw';
import { NotificationType, ServerEvents } from '@semaphore-chat/shared';
import { server } from '../msw/server';
import { createTestQueryClient } from '../test-utils';
import { createTestHubWrapper } from '../test-utils/wrappers';
import { createEventBus } from '../../socket-hub/emitter';
import {
  notificationsControllerGetNotificationsQueryKey,
  notificationsControllerGetSettingsQueryKey,
  readReceiptsControllerGetUnreadCountsQueryKey,
  userControllerGetProfileQueryKey,
} from '../../api-client/@tanstack/react-query.gen';
import { useNotificationSideEffects } from '../../hooks/useNotificationSideEffects';
import { useAutoMarkNotificationsRead } from '../../hooks/useAutoMarkNotificationsRead';
import { useTrackViewedConversation } from '../../shell/useTrackViewedConversation';
import { setListAtPresent } from '../../utils/activeContextTracking';
import { handleNewMessage } from '../../socket-hub/handlers/messageHandlers';
import { handleNewNotification } from '../../socket-hub/handlers/notificationHandlers';
import { VoiceSessionType } from '../../contexts/VoiceContext';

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
const width = vi.hoisted(() => ({ value: 'wide' }));
vi.mock('../../shell/widthRange', () => ({ useShellWidthRange: () => width.value }));

let focused = true;

function mount(hash: string, children?: React.ReactNode) {
  window.location.hash = hash;
  const queryClient = createTestQueryClient();
  queryClient.setDefaultOptions({ queries: { staleTime: Infinity, retry: false } });
  queryClient.setQueryData(notificationsControllerGetSettingsQueryKey(), {
    desktopEnabled: true,
    playSound: true,
    doNotDisturb: false,
  });
  const bus = createEventBus();
  const Hub = createTestHubWrapper({ queryClient, eventBus: bus });
  const App = () => {
    useTrackViewedConversation();
    useNotificationSideEffects();
    return <>{children}</>;
  };
  render(
    <QueryClientProvider client={queryClient}>
      <HashRouter>
        <Hub>
          <App />
        </Hub>
      </HashRouter>
    </QueryClientProvider>,
  );
  const notify = (payload: Record<string, unknown>) =>
    act(async () => {
      bus.emit(ServerEvents.NEW_NOTIFICATION as never, payload as never);
      await new Promise((resolve) => setTimeout(resolve, 20));
    });
  return { notify };
}

let nextId = 0;
const notification = (overrides: Record<string, unknown>) => ({
  notificationId: `v-${++nextId}`,
  type: NotificationType.DIRECT_MESSAGE,
  messageId: 'm-1',
  channelId: null,
  communityId: null,
  directMessageGroupId: null,
  author: { id: 'u-2', username: 'mira', avatarUrl: null },
  message: null,
  ...overrides,
});
const inDm = (id = 'g-1') => notification({ directMessageGroupId: id });
const inChannel = (overrides: Record<string, unknown> = {}) =>
  notification({ type: NotificationType.USER_MENTION, communityId: 'c-1', channelId: 'ch-1', ...overrides });
const reply = (parentMessageId: string) => inChannel({ type: NotificationType.THREAD_REPLY, parentMessageId });

async function unreadAfterMessage(context: { channelId?: string; directMessageGroupId?: string }) {
  const queryClient = new QueryClient();
  queryClient.setQueryData(userControllerGetProfileQueryKey(), { id: 'me' });
  queryClient.setQueryData(readReceiptsControllerGetUnreadCountsQueryKey(), [
    { ...context, unreadCount: 0, mentionCount: 0 },
  ]);
  await handleNewMessage(
    { message: { id: 'new', authorId: 'other', spans: [], ...context } as never },
    queryClient,
  );
  return queryClient.getQueryData<{ unreadCount: number }[]>(readReceiptsControllerGetUnreadCountsQueryKey())![0]
    .unreadCount;
}

beforeEach(() => {
  // The lists are at their live bottom unless a test says otherwise
  ['g-1', 'g-2', 'ch-1', 'ch-10'].forEach((id) => setListAtPresent(id, true));
  focused = true;
  width.value = 'wide';
  sound.mockReset().mockResolvedValue(true);
  vi.spyOn(document, 'hasFocus').mockImplementation(() => focused);
});

afterEach(() => {
  vi.restoreAllMocks();
  window.location.hash = '';
});

describe('the conversation on screen', () => {
  it('runs under a hash router: the pathname never names the conversation', () => {
    mount('#/community/c-1/channel/ch-1');
    expect(window.location.pathname).toBe('/');
  });

  it('raises no alert for the DM on screen, and one for another DM', async () => {
    const { notify } = mount('#/direct-messages/g-1');
    await notify(inDm('g-1'));
    expect(sound).not.toHaveBeenCalled();
    expect(await unreadAfterMessage({ directMessageGroupId: 'g-1' })).toBe(0);
    await notify(inDm('g-2'));
    expect(sound).toHaveBeenCalledTimes(1);
    expect(await unreadAfterMessage({ directMessageGroupId: 'g-2' })).toBe(1);
  });

  it('raises no alert and no unread bump for the channel on screen', async () => {
    const { notify } = mount('#/community/c-1/channel/ch-1');
    await notify(inChannel());
    expect(sound).not.toHaveBeenCalled();
    expect(await unreadAfterMessage({ channelId: 'ch-1' })).toBe(0);
    expect(await unreadAfterMessage({ channelId: 'ch-10' })).toBe(1);
  });

  it.each([
    ['#/direct-messages/g-1', { directMessageGroupId: 'g-1' }],
    ['#/community/c-1/channel/ch-1', { channelId: 'ch-1' }],
  ])('still alerts and counts at %s in a tab or window without focus', async (hash, context) => {
    focused = false;
    const { notify } = mount(hash);
    await notify('channelId' in context ? inChannel() : inDm());
    expect(sound).toHaveBeenCalledTimes(1);
    expect(await unreadAfterMessage(context)).toBe(1);
  });

  it.each([
    ['#/direct-messages/g-1', { directMessageGroupId: 'g-1' }, 'g-1'],
    ['#/community/c-1/channel/ch-1', { channelId: 'ch-1' }, 'ch-1'],
  ])('at %s scrolled up in the history counts the message, and stays quiet', async (hash, context, id) => {
    const { notify } = mount(hash);
    setListAtPresent(id, false);
    await notify('channelId' in context ? inChannel() : inDm());
    expect(sound).not.toHaveBeenCalled();
    expect(await unreadAfterMessage(context)).toBe(1);
    setListAtPresent(id, true);
    expect(await unreadAfterMessage(context)).toBe(0);
  });

  it('keeps the channel on screen beside an open thread panel', async () => {
    const { notify } = mount('#/community/c-1/channel/ch-1?thread=p-1');
    await notify(inChannel());
    await notify(reply('p-1'));
    expect(sound).not.toHaveBeenCalled();
    expect(await unreadAfterMessage({ channelId: 'ch-1' })).toBe(0);
  });

  it('alerts for a reply in a thread that is not open', async () => {
    const { notify } = mount('#/community/c-1/channel/ch-1');
    await notify(reply('p-1'));
    expect(sound).toHaveBeenCalledTimes(1);
  });

  it.each(['phone', 'compact'])('at %s the thread covers the channel: only its own replies are on screen', async (range) => {
    width.value = range;
    const { notify } = mount('#/community/c-1/channel/ch-1?thread=p-1');
    await notify(reply('p-1'));
    expect(sound).not.toHaveBeenCalled();
    await notify(inChannel());
    expect(sound).toHaveBeenCalledTimes(1);
    expect(await unreadAfterMessage({ channelId: 'ch-1' })).toBe(1);
  });

  it('follows the router to another conversation', async () => {
    const { notify } = mount('#/direct-messages/g-1');
    await act(async () => {
      window.location.hash = '#/direct-messages';
      await new Promise((resolve) => setTimeout(resolve, 20));
    });
    await notify(inDm('g-1'));
    expect(sound).toHaveBeenCalledTimes(1);
  });
});

describe('marking notifications read on the conversation on screen', () => {
  const Dm = () => {
    useAutoMarkNotificationsRead({ contextType: VoiceSessionType.Dm, contextId: 'g-1' });
    return null;
  };

  function serveOneUnread() {
    const marked = vi.fn();
    server.use(
      http.get('http://localhost:3000/api/notifications', () =>
        HttpResponse.json({
          total: 1,
          unreadCount: 1,
          notifications: [{ id: 'n-1', directMessageGroupId: 'g-1', read: false, dismissed: false }],
        }),
      ),
      http.post('http://localhost:3000/api/notifications/:id/read', () => {
        marked();
        return HttpResponse.json({});
      }),
    );
    return marked;
  }

  const Channel = () => {
    useAutoMarkNotificationsRead({ contextType: VoiceSessionType.Channel, contextId: 'ch-1' });
    return null;
  };

  /** One channel mention, and one reply in each of two threads. */
  function serveChannel() {
    const marked: string[] = [];
    server.use(
      http.get('http://localhost:3000/api/notifications', () =>
        HttpResponse.json({
          total: 3,
          unreadCount: 3,
          notifications: [
            { id: 'n-channel', channelId: 'ch-1', parentMessageId: null, read: false, dismissed: false },
            { id: 'n-p1', channelId: 'ch-1', parentMessageId: 'p-1', read: false, dismissed: false },
            { id: 'n-p2', channelId: 'ch-1', parentMessageId: 'p-2', read: false, dismissed: false },
          ],
        }),
      ),
      http.post('http://localhost:3000/api/notifications/:id/read', ({ params }) => {
        marked.push(params.id as string);
        return HttpResponse.json({});
      }),
    );
    return marked;
  }

  async function goTo(hash: string) {
    await act(async () => {
      window.location.hash = hash;
      await new Promise((resolve) => setTimeout(resolve, 50));
    });
  }

  it.each([
    ['wide', 'beside the channel', ['n-channel']],
    ['phone', 'covering it', ['n-channel']],
  ])('at %s, opening a thread %s reads its replies and no other thread’s', async (range, _where, before) => {
    width.value = range;
    const marked = serveChannel();
    mount('#/community/c-1/channel/ch-1', <Channel />);
    await waitFor(() => expect(marked).toEqual(before));
    await goTo('#/community/c-1/channel/ch-1?thread=p-1');
    await waitFor(() => expect(marked).toEqual(['n-channel', 'n-p1']));
  });

  it('caches a live notification with its thread, so the reply in the thread being read is read', () => {
    const queryClient = new QueryClient();
    const key = notificationsControllerGetNotificationsQueryKey();
    queryClient.setQueryData(key, { notifications: [], total: 0, unreadCount: 0 });
    handleNewNotification(reply('p-1') as never, queryClient);
    expect(queryClient.getQueryData<{ notifications: { parentMessageId: string }[] }>(key)!.notifications[0])
      .toMatchObject({ parentMessageId: 'p-1' });
  });

  it('waits for the focus: a DM in a background tab is not read', async () => {
    focused = false;
    const marked = serveOneUnread();
    mount('#/direct-messages/g-1', <Dm />);
    await act(() => new Promise((resolve) => setTimeout(resolve, 100)));
    expect(marked).not.toHaveBeenCalled();

    focused = true;
    act(() => {
      window.dispatchEvent(new Event('focus'));
    });
    await waitFor(() => expect(marked).toHaveBeenCalledTimes(1));
  });
});
