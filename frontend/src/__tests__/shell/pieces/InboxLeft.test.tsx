/**
 * The inbox's left island (shell/lounge/pieces/InboxLeft.tsx) on MSW with the real data hooks: the tabs and their
 * counts (data/unread's inbox count), the rows and their links, a tab in the URL, a mention marked read when opened,
 * Mark all read, and the empty and error faces. The pure parts (inboxModel.ts) at the end.
 *
 * Fake: the voice connection, the current user and authenticated images.
 */
import { describe, it, expect, vi, beforeEach } from 'vitest';
import type { ReactNode } from 'react';
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { ThemeProvider, createTheme } from '@mui/material/styles';
import { MemoryRouter, useLocation } from 'react-router-dom';
import { http, HttpResponse } from 'msw';
import { server } from '../../msw/server';
import { createTestQueryClient } from '../../test-utils';
import {
  notificationsControllerGetNotificationsQueryKey,
  notificationsControllerGetUnreadCountQueryKey,
} from '../../../api-client/@tanstack/react-query.gen';
import type { NotificationListResponseDto } from '../../../api-client/types.gen';
import { handleNotificationRead } from '../../../socket-hub/handlers/notificationHandlers';
import { createTestHubWrapper } from '../../test-utils/wrappers';
import { createEventBus } from '../../../socket-hub/emitter';
import { mockViewport, WIDTH } from '../../kit/layout/matchMedia';

vi.mock('../../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});

const mocks = vi.hoisted(() => ({ voiceState: {} as Record<string, unknown> }));
vi.mock('../../../hooks/useVoiceConnection', () => ({ useVoiceConnection: () => ({ state: mocks.voiceState, actions: {} }) }));
vi.mock('../../../hooks/useCurrentUser', () => ({
  useCurrentUser: () => ({ user: { id: 'me', username: 'alexk', displayName: null, avatarUrl: null } }),
}));
vi.mock('../../../hooks/useAuthenticatedImage', () => ({ useAuthenticatedImage: () => ({ blobUrl: null }) }));
vi.mock('../../../utils/logger', () => ({
  logger: { dev: vi.fn(), info: vi.fn(), warn: vi.fn(), error: vi.fn(), debug: vi.fn() },
}));

import { AppFrame, KitProvider, type LoadController } from '../../../kit';
import { InboxLeft } from '../../../shell/lounge/pieces/InboxLeft';
import { combineLoads, dmTrailingLabel, inboxRowHref } from '../../../shell/lounge/pieces/inbox/inboxModel';
import type { DmConversation } from '../../../data/inbox';
import type { CommunityResponseDto, UserRolesResponseDto } from '../../../api-client/types.gen';

const BASE = 'http://localhost:3000';
const NOW = Date.now();
const ago = (minutes: number) => new Date(NOW - minutes * 60_000).toISOString();

const member = (id: string, username: string) => ({ id: `m-${id}`, userId: id, joinedAt: ago(9999), user: { id, username, displayName: null, avatarUrl: null } });
const ME = member('me', 'alexk');
const dmGracie = {
  id: 'dm-gracie',
  isGroup: false,
  name: null,
  createdAt: ago(9999),
  members: [ME, member('u-gracie', 'gracie')],
  lastMessage: { id: 'x1', authorId: 'u-gracie', sentAt: ago(1), spans: [{ type: 'PLAINTEXT', text: 'bringing the good snacks friday' }] },
};
const dmSquad = {
  id: 'dm-squad',
  isGroup: true,
  name: null,
  createdAt: ago(9999),
  members: [ME, member('u-db', 'dropbear'), member('u-pri', 'pri')],
  lastMessage: { id: 'x2', authorId: 'u-pri', sentAt: ago(30), spans: [{ type: 'PLAINTEXT', text: 'squad up in 10' }] },
};
const mentionAiko = {
  id: 'n-aiko',
  type: 'USER_MENTION',
  channelName: 'general',
  userId: 'me',
  messageId: 'msg-1',
  channelId: 'ch-general',
  directMessageGroupId: null,
  communityId: 'c-1',
  authorId: 'u-aiko',
  parentMessageId: null,
  read: false,
  dismissed: false,
  createdAt: ago(10),
  author: { id: 'u-aiko', username: 'aiko', displayName: null, avatarUrl: null },
  message: { id: 'msg-1', spans: [{ type: 'PLAINTEXT', text: '@alexk did you see the clip' }] },
};
const dmNotification = { ...mentionAiko, id: 'n-dm', type: 'DIRECT_MESSAGE', channelId: null, channelName: null, communityId: null, directMessageGroupId: 'dm-gracie' };

interface Setup {
  dms?: unknown[] | 'error';
  notifications?: unknown[] | 'error';
  counts?: unknown[];
}

const calls = { markRead: [] as string[], markAll: 0, dismissed: [] as string[] };

function serve({ dms = [dmGracie, dmSquad], notifications = [mentionAiko, dmNotification], counts }: Setup = {}) {
  server.use(
    http.get(`${BASE}/api/community/mine`, () => HttpResponse.json<CommunityResponseDto[]>([])),
    http.get(`${BASE}/api/roles/my/instance`, () =>
      HttpResponse.json<UserRolesResponseDto>({ userId: 'me', resourceId: null, resourceType: null, roles: [] }),
    ),
    http.get(`${BASE}/api/direct-messages`, () =>
      dms === 'error' ? HttpResponse.json({ message: 'nope' }, { status: 500 }) : HttpResponse.json(dms),
    ),
    http.get(`${BASE}/api/notifications`, () =>
      notifications === 'error'
        ? HttpResponse.json({ message: 'nope' }, { status: 500 })
        : HttpResponse.json({ notifications, total: notifications.length, unreadCount: notifications.filter((n) => !(n as { read: boolean }).read).length }),
    ),
    http.get(`${BASE}/api/read-receipts/unread-counts`, () =>
      HttpResponse.json(
        counts ?? [
          { directMessageGroupId: 'dm-gracie', unreadCount: 1, mentionCount: 0 },
          { directMessageGroupId: 'dm-squad', unreadCount: 4, mentionCount: 0 },
          { channelId: 'ch-general', communityId: 'c-1', channelType: 'TEXT', unreadCount: 3, mentionCount: 2 },
        ],
      ),
    ),
    http.get(`${BASE}/api/presence/users/bulk`, () => HttpResponse.json({ presence: { 'u-gracie': true } })),
    http.get(`${BASE}/api/friends`, () =>
      HttpResponse.json([{ id: 'u-gracie', username: 'gracie', displayName: null, avatarUrl: null, friendshipId: 'f-1' }]),
    ),
    http.get(`${BASE}/api/friends/requests`, () =>
      HttpResponse.json({ sent: [], received: [{ id: 'r-1', userAId: 'u-x', userBId: 'me', status: 'PENDING', createdAt: ago(5), userA: { id: 'u-x', username: 'x' }, userB: { id: 'me', username: 'alexk' } }] }),
    ),
    http.post(`${BASE}/api/notifications/:id/read`, ({ params }) => {
      calls.markRead.push(String(params.id));
      return HttpResponse.json({ success: true });
    }),
    http.post(`${BASE}/api/notifications/read-all`, () => {
      calls.markAll += 1;
      return HttpResponse.json({ success: true });
    }),
  );
}

let location = '';
function LocationProbe(): null {
  const { pathname, search } = useLocation();
  location = `${pathname}${search}`;
  return null;
}

function Kit({ children }: { children: ReactNode }) {
  return (
    <ThemeProvider theme={createTheme()}>
      <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
        {children}
      </KitProvider>
    </ThemeProvider>
  );
}

function renderInbox(path = '/direct-messages') {
  const queryClient = createTestQueryClient();
  const Hub = createTestHubWrapper({ queryClient, eventBus: createEventBus() });
  const user = userEvent.setup();
  render(
    <Hub>
      <MemoryRouter initialEntries={[path]}>
        <Kit>
          <AppFrame>
            <nav aria-label="Inbox">
              <InboxLeft />
            </nav>
          </AppFrame>
          <LocationProbe />
        </Kit>
      </MemoryRouter>
    </Hub>,
  );
  return { user, queryClient };
}

const inbox = () => screen.getByRole('navigation', { name: 'Inbox' });
/** The list's rows: every link but the Friends entry above the tabs. */
const rows = () => within(inbox()).getAllByRole('link').filter((link) => link.getAttribute('href') !== '#/friends');
const rowLinks = async () => {
  let found: HTMLElement[] = [];
  await waitFor(() => {
    found = rows();
    expect(found.length).toBeGreaterThan(0);
  });
  return found;
};
const tab = (name: RegExp) => within(inbox()).getByRole('tab', { name });

beforeEach(() => {
  mocks.voiceState = {};
  calls.markRead = [];
  calls.markAll = 0;
  calls.dismissed = [];
  location = '';
});

describe('InboxLeft', () => {
  describe('a mention’s actions', () => {
    /** The server answers `status`, after the caller has looked at the page. */
    function hold(path: 'read' | 'dismiss', status = 200) {
      let release = () => {};
      const gate = new Promise<void>((resolve) => (release = resolve));
      server.use(
        http.post(`${BASE}/api/notifications/:id/${path}`, async ({ params }) => {
          calls[path === 'read' ? 'markRead' : 'dismissed'].push(String(params.id));
          await gate;
          return HttpResponse.json({}, { status });
        }),
      );
      return () => release();
    }
    const mentionLink = () => within(inbox()).queryByRole('link', { name: /aiko in #general/ });

    it('Mark as read: the row is read and the counts drop at once, without opening it', async () => {
      serve();
      const release = hold('read');
      const { user } = renderInbox('/notifications');
      await rowLinks();
      expect(tab(/^Mentions/)).toHaveTextContent('2');
      await user.click(within(inbox()).getByRole('button', { name: 'Mark as read' }));
      await waitFor(() => expect(mentionLink()).not.toHaveAccessibleName(/unread/));
      expect(tab(/^Mentions/)).toHaveTextContent('1');
      expect(calls.markRead).toEqual(['n-aiko']);
      expect(location).toBe('/notifications');
      release();
    });

    it('Dismiss: the row goes and the counts drop at once', async () => {
      serve();
      const release = hold('dismiss');
      const { user } = renderInbox('/notifications');
      await rowLinks();
      await user.click(within(inbox()).getByRole('button', { name: 'Dismiss' }));
      await waitFor(() => expect(mentionLink()).toBeNull());
      expect(tab(/^Mentions/)).toHaveTextContent('1');
      expect(calls.dismissed).toEqual(['n-aiko']);
      release();
    });

    it('a refused dismiss puts the row and the count back and says so', async () => {
      serve();
      const release = hold('dismiss', 500);
      const { user } = renderInbox('/notifications');
      await rowLinks();
      await user.click(within(inbox()).getByRole('button', { name: 'Dismiss' }));
      await waitFor(() => expect(mentionLink()).toBeNull());
      release();
      expect(await screen.findByText("Couldn't dismiss it")).toBeInTheDocument();
      await waitFor(() => expect(mentionLink()).toHaveAccessibleName(/unread/));
      expect(tab(/^Mentions/)).toHaveTextContent('2');
    });

    it('a refused dismiss puts back only its own row and counts, not what changed meanwhile', async () => {
      const b = { ...mentionAiko, id: 'n-b', createdAt: ago(20), author: { ...mentionAiko.author, id: 'u-b', username: 'bo' } };
      serve({ notifications: [mentionAiko, b] });
      const release = hold('dismiss', 500);
      const { user, queryClient } = renderInbox('/notifications');
      await rowLinks();
      act(() => void queryClient.setQueryData(notificationsControllerGetUnreadCountQueryKey(), { count: 2 }));
      await user.click(within(inbox()).getAllByRole('button', { name: 'Dismiss' })[0]);
      await waitFor(() => expect(mentionLink()).toBeNull());
      // Meanwhile B is read and C arrives; then the server is gone, so no refetch can tidy up after the refusal.
      const listKey = notificationsControllerGetNotificationsQueryKey();
      const countKey = notificationsControllerGetUnreadCountQueryKey();
      const c = { ...mentionAiko, id: 'n-c', createdAt: ago(1), author: { ...mentionAiko.author, id: 'u-c', username: 'cy' } };
      act(() => {
        handleNotificationRead({ notificationId: 'n-b' }, queryClient);
        queryClient.setQueriesData<NotificationListResponseDto>({ queryKey: listKey }, (old) =>
          old && { ...old, notifications: [c as never, ...old.notifications], total: old.total + 1, unreadCount: old.unreadCount + 1 },
        );
        queryClient.setQueryData(countKey, { count: 1 });
      });
      server.use(http.get(`${BASE}/api/notifications`, () => HttpResponse.json({}, { status: 500 })));
      release();
      expect(await screen.findByText("Couldn't dismiss it")).toBeInTheDocument();
      const [list] = queryClient.getQueriesData<NotificationListResponseDto>({ queryKey: listKey }).map(([, data]) => data);
      expect(list?.notifications.map((n) => [n.id, n.read])).toEqual([
        ['n-c', false],
        ['n-aiko', false],
        ['n-b', true],
      ]);
      expect(list?.unreadCount).toBe(2);
      expect(queryClient.getQueryData(countKey)).toEqual({ count: 2 });
    });

    it('a refused mark as read unreads only its own row', async () => {
      const b = { ...mentionAiko, id: 'n-b', createdAt: ago(20), author: { ...mentionAiko.author, id: 'u-b', username: 'bo' } };
      serve({ notifications: [mentionAiko, b] });
      const release = hold('read', 500);
      const { user, queryClient } = renderInbox('/notifications');
      await rowLinks();
      await user.click(within(inbox()).getAllByRole('button', { name: 'Mark as read' })[0]);
      const listKey = notificationsControllerGetNotificationsQueryKey();
      await waitFor(() => expect(mentionLink()).not.toHaveAccessibleName(/unread/));
      act(() => handleNotificationRead({ notificationId: 'n-b' }, queryClient));
      server.use(http.get(`${BASE}/api/notifications`, () => HttpResponse.json({}, { status: 500 })));
      release();
      expect(await screen.findByText("Couldn't mark it as read")).toBeInTheDocument();
      const [list] = queryClient.getQueriesData<NotificationListResponseDto>({ queryKey: listKey }).map(([, data]) => data);
      expect(list?.notifications.map((n) => [n.id, n.read])).toEqual([
        ['n-aiko', false],
        ['n-b', true],
      ]);
      expect(list?.unreadCount).toBe(1);
    });

    it('dismissing a mention already read leaves the counts alone', async () => {
      serve({ notifications: [{ ...mentionAiko, read: true }] });
      const release = hold('dismiss');
      const { user } = renderInbox('/notifications');
      await rowLinks();
      expect(tab(/^Mentions/)).toHaveTextContent('2');
      await user.click(within(inbox()).getByRole('button', { name: 'Dismiss' }));
      await waitFor(() => expect(mentionLink()).toBeNull());
      expect(tab(/^Mentions/)).toHaveTextContent('2');
      release();
    });

    it('dismissing the last mention from the keyboard leaves focus on the tab', async () => {
      serve();
      const release = hold('dismiss');
      const { user } = renderInbox('/notifications');
      await rowLinks();
      within(inbox()).getByRole('button', { name: 'Dismiss' }).focus();
      await user.keyboard('{Enter}');
      await waitFor(() => expect(mentionLink()).toBeNull());
      await waitFor(() => expect(tab(/^Mentions/)).toHaveFocus());
      release();
    });

    it('dismissing the last mention from its menu leaves focus on the tab', async () => {
      serve();
      const release = hold('dismiss');
      const { user } = renderInbox('/notifications');
      const [link] = await rowLinks();
      link.focus();
      await user.keyboard('{Shift>}{F10}{/Shift}');
      await user.click(within(await screen.findByRole('menu')).getByRole('menuitem', { name: 'Dismiss' }));
      await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
      await waitFor(() => expect(tab(/^Mentions/)).toHaveFocus());
      release();
    });

    it('with another mention left, focus goes to it', async () => {
      const b = { ...mentionAiko, id: 'n-b', createdAt: ago(20), author: { ...mentionAiko.author, id: 'u-b', username: 'bo' } };
      serve({ notifications: [mentionAiko, b] });
      const release = hold('dismiss');
      const { user } = renderInbox('/notifications');
      await rowLinks();
      within(inbox()).getAllByRole('button', { name: 'Dismiss' })[0].focus();
      await user.keyboard('{Enter}');
      await waitFor(() => expect(within(inbox()).getByRole('link', { name: /bo in #general/ })).toHaveFocus());
      release();
    });

    it('Shift+F10 on the row opens a menu with both actions', async () => {
      serve();
      const release = hold('dismiss');
      const { user } = renderInbox('/notifications');
      const [link] = await rowLinks();
      link.focus();
      await user.keyboard('{Shift>}{F10}{/Shift}');
      const menu = await screen.findByRole('menu', { name: 'Actions for aiko in #general' });
      expect(within(menu).getAllByRole('menuitem').map((item) => item.textContent)).toEqual(['Mark as read', 'Dismiss']);
      await user.click(within(menu).getByRole('menuitem', { name: 'Dismiss' }));
      await waitFor(() => expect(mentionLink()).toBeNull());
      release();
    });

    it('touch-first: no buttons on the row; a long press opens a sheet', async () => {
      mockViewport(WIDTH.phone);
      serve();
      const release = hold('read');
      const { user } = renderInbox('/notifications');
      const [link] = await rowLinks();
      expect(within(inbox()).queryByRole('button', { name: 'Dismiss' })).toBeNull();
      fireEvent.pointerDown(link, { pointerType: 'touch', clientX: 5, clientY: 5 });
      const sheet = await screen.findByRole('dialog', { name: 'aiko in #general' });
      fireEvent.pointerUp(link, { pointerType: 'touch' });
      await user.click(within(sheet).getByRole('button', { name: 'Mark as read' }));
      await waitFor(() => expect(calls.markRead).toEqual(['n-aiko']));
      expect(location).toBe('/notifications');
      release();
    });
  });

  it('All: the tabs with the inbox counts, and conversations and mentions newest first', async () => {
    serve();
    renderInbox();
    const links = await rowLinks();
    expect(links.map((link) => link.getAttribute('href'))).toEqual([
      '#/direct-messages/dm-gracie',
      '#/community/c-1/channel/ch-general?highlight=msg-1',
      '#/direct-messages/dm-squad',
    ]);
    // DM unread (1 + 4) plus channel mentions (2): data/unread's inbox count.
    expect(tab(/^All/)).toHaveAttribute('aria-selected', 'true');
    expect(tab(/^All/)).toHaveTextContent('7');
    expect(tab(/^Messages/)).toHaveTextContent('5');
    expect(tab(/^Mentions/)).toHaveTextContent('2');
    // Each row names what it shows; the DM notification is the Messages tab's conversation, not a mention row.
    expect(links[0]).toHaveAccessibleName(/^gracie/);
    expect(links[0]).toHaveAccessibleName(/^gracie, unread, 1 new message/);
    // Presence loads once there are conversations to show it for.
    await waitFor(() => expect(links[0]).toHaveAccessibleName(/online/));
    expect(links[1]).toHaveAccessibleName(/aiko in #general/);
    expect(links[1]).toHaveAccessibleName(/^aiko in #general, unread, @alexk did you see the clip$/);
    expect(links[2]).toHaveAccessibleName(/^dropbear, pri/);
    expect(within(inbox()).getByText('pri: squad up in 10')).toBeInTheDocument();
  });

  it('the conversation open beside the list is the current row', async () => {
    serve();
    renderInbox('/direct-messages/dm-squad');
    const links = await rowLinks();
    const squad = links.find((link) => link.getAttribute('href') === '#/direct-messages/dm-squad');
    const gracie = links.find((link) => link.getAttribute('href') === '#/direct-messages/dm-gracie');
    expect(squad).toHaveAttribute('aria-current', 'page');
    expect(gracie).not.toHaveAttribute('aria-current');
  });

  it('a tab is in the URL: Messages is ?tab=messages, Mentions is /notifications, both replacing the entry', async () => {
    serve();
    const { user } = renderInbox();
    await rowLinks();
    await user.click(tab(/^Messages/));
    await waitFor(() => expect(location).toBe('/direct-messages?tab=messages'));
    await waitFor(() => expect(rows()).toHaveLength(2));
    await user.click(tab(/^Mentions/));
    await waitFor(() => expect(location).toBe('/notifications'));
    await waitFor(() => expect(rows()).toHaveLength(1));
    expect(rows()[0]).toHaveAccessibleName(/aiko in #general/);
    await user.click(tab(/^All/));
    await waitFor(() => expect(location).toBe('/direct-messages'));
  });

  it('/notifications opens on Mentions; opening a mention marks it read; Mark all read', async () => {
    serve({ notifications: [mentionAiko, { ...mentionAiko, id: 'n-2', read: true, createdAt: ago(60) }] });
    const { user } = renderInbox('/notifications');
    const [first] = await rowLinks();
    expect(tab(/^Mentions/)).toHaveAttribute('aria-selected', 'true');
    await user.click(first);
    await waitFor(() => expect(calls.markRead).toEqual(['n-aiko']));
    await user.click(within(inbox()).getByRole('button', { name: 'Mark all read' }));
    await waitFor(() => expect(calls.markAll).toBe(1));
  });

  it('a read mention is not marked again; Mark all read is off with nothing unread', async () => {
    serve({ notifications: [{ ...mentionAiko, read: true }] });
    const { user } = renderInbox('/notifications');
    const [row] = await rowLinks();
    expect(row).not.toHaveAccessibleName(/unread/);
    await user.click(row);
    expect(calls.markRead).toEqual([]);
    expect(within(inbox()).getByRole('button', { name: 'Mark all read' })).toBeDisabled();
  });

  it('the call mark on the conversation your call is in', async () => {
    mocks.voiceState = { isConnected: true, contextType: 'dm', currentDmGroupId: 'dm-squad' };
    serve();
    renderInbox('/direct-messages?tab=messages');
    const links = await rowLinks();
    expect(links[1]).toHaveAccessibleName(/in call/);
  });

  it('each tab has its own empty face', async () => {
    serve({ dms: [], notifications: [] });
    const { user } = renderInbox('/direct-messages?tab=messages');
    expect(await within(inbox()).findByText('No messages yet')).toBeInTheDocument();
    await user.click(tab(/^Mentions/));
    expect(await within(inbox()).findByText('No mentions yet')).toBeInTheDocument();
    // Nothing to mark on an empty tab.
    expect(within(inbox()).queryByRole('button', { name: 'Mark all read' })).not.toBeInTheDocument();
    await user.click(tab(/^All/));
    expect(await within(inbox()).findByText('Nothing here yet')).toBeInTheDocument();
  });

  it('on a phone, a new user in no community has the first step in place of the empty face', async () => {
    const original = window.matchMedia;
    // A 390 px window: of the kit's width queries only "below a width" holds.
    window.matchMedia = ((query: string) => ({
      matches: query.startsWith('not all and (min-width') || query.startsWith('(max-width'),
      media: query,
      addEventListener: () => undefined,
      removeEventListener: () => undefined,
      addListener: () => undefined,
      removeListener: () => undefined,
    })) as unknown as typeof window.matchMedia;
    try {
      serve({ dms: [], notifications: [] });
      server.use(http.get(`${BASE}/api/community/mine`, () => HttpResponse.json([])));
      renderInbox();
      expect(
        await within(inbox()).findByRole('heading', { level: 3, name: "You're not in any communities yet" }),
      ).toBeInTheDocument();
      expect(within(inbox()).getByRole('button', { name: 'Open communities' })).toBeInTheDocument();
      expect(within(inbox()).queryByText('Nothing here yet')).toBeNull();
    } finally {
      window.matchMedia = original;
    }
  });

  it('the header has a New message button that opens the picker; Escape returns focus to it', async () => {
    serve();
    const { user } = renderInbox();
    await rowLinks();
    const opener = within(inbox()).getByRole('button', { name: 'New message' });
    await user.click(opener);
    expect(await screen.findByRole('dialog', { name: 'New message' })).toBeInTheDocument();
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'New message' })).not.toBeInTheDocument());
    await waitFor(() => expect(opener).toHaveFocus());
  });

  it('a list that fails to load says so with Try again; the other tab still shows', async () => {
    serve({ notifications: 'error' });
    const { user } = renderInbox('/notifications');
    expect(await within(inbox()).findByText("Couldn't load mentions", {}, { timeout: 5000 })).toBeInTheDocument();
    expect(within(inbox()).getByRole('button', { name: 'Try again' })).toBeInTheDocument();
    await user.click(tab(/^Messages/));
    expect(await rowLinks()).toHaveLength(2);
  });
});

describe('InboxLeft Friends entry', () => {
  it('above the tabs: friends online and the requests waiting on you; it leads to /friends', async () => {
    serve();
    renderInbox();
    const entry = await within(inbox()).findByRole('link', { name: /^Friends/ });
    expect(entry).toHaveAttribute('href', '#/friends');
    await waitFor(() => expect(entry).toHaveAccessibleName(/1 online, 1 friend request/));
    expect(entry).not.toHaveAttribute('aria-current');
  });

  it('is the current row on the Friends page', async () => {
    serve();
    renderInbox('/friends');
    const entry = await within(inbox()).findByRole('link', { name: /^Friends/ });
    expect(entry).toHaveAttribute('aria-current');
  });
});

describe('inboxModel', () => {
  const state = (status: LoadController['status'], retry = vi.fn(), refresh = vi.fn()): LoadController => ({
    status,
    error: null,
    retryable: true,
    refreshByUser: false,
    refresh,
    retry,
  });

  it('combineLoads: an error wins and Try again retries every failed load', () => {
    const a = state('error');
    const b = state('error');
    const combined = combineLoads([a, state('ready'), b], true);
    expect(combined.status).toBe('error');
    combined.retry();
    expect(a.retry).toHaveBeenCalledTimes(1);
    expect(b.retry).toHaveBeenCalledTimes(1);
  });

  it('combineLoads: loading until every load settles, then the rows decide', () => {
    expect(combineLoads([state('ready'), state('loading')], true).status).toBe('loading');
    expect(combineLoads([state('empty'), state('empty')], false).status).toBe('empty');
    expect(combineLoads([state('empty'), state('ready')], true).status).toBe('ready');
    expect(combineLoads([state('refreshing'), state('ready')], true).status).toBe('refreshing');
  });

  it('a row link: the conversation route, or the chat; none for a mention with no channel', () => {
    expect(inboxRowHref({ kind: 'dm', key: 'dm:1', dm: { id: '1' } as DmConversation })).toBe('#/direct-messages/1');
    const mention = { id: 'n', title: '', preview: '', author: null, at: '', read: true, isMention: true };
    expect(inboxRowHref({ kind: 'mention', key: 'm', mention: { ...mention, path: '/community/c/channel/ch' } })).toBe('#/community/c/channel/ch');
    expect(inboxRowHref({ kind: 'mention', key: 'm', mention: { ...mention, path: null } })).toBeUndefined();
  });

  it('dmTrailingLabel says the unread count, the call and the presence', () => {
    const dm = { unread: 2, inCall: true, presence: 'offline' } as DmConversation;
    expect(dmTrailingLabel(dm)).toBe('2 new messages, in call, offline');
    expect(dmTrailingLabel({ unread: 1, inCall: false, presence: 'online' } as DmConversation)).toBe('1 new message, online');
    expect(dmTrailingLabel({ unread: 1, inCall: false, presence: 'away' } as DmConversation)).toBe('1 new message, idle');
    expect(dmTrailingLabel({ unread: 0, inCall: false, presence: null } as DmConversation)).toBeUndefined();
  });
});
