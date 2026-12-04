/**
 * Community settings > Moderation (#848 C4, M2), with the real SettingsFrame and the server through MSW: the ban list,
 * the active timeouts and the log in plain words, the action filter, unban and remove-timeout each asking first with an
 * optional reason, the failure staying in the dialog, and what a moderator who lacks a permission does not see.
 */
import React from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import { http, HttpResponse } from 'msw';
import { Route, Routes, useLocation, useParams } from 'react-router-dom';
import { server } from '../../msw/server';
import { renderWithProviders } from '../../test-utils';
import { KitProvider } from '../../../kit';
import { ToastRegion } from '../../../kit/display/ToastRegion';
import { SettingsFrame } from '../../../shell/lounge/frame/SettingsFrame';
import { communitySettingsListScreen, communitySettingsSectionScreen } from '../../../shell/lounge/screens/CommunitySettingsScreen';
import { forgetSettingsReturn } from '../../../shell/settingsReturn';
import { forgetRouteMemory } from '../../../shell/routeMemory';
import { mockViewport, WIDTH } from '../../kit/layout/matchMedia';

vi.mock('../../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});
vi.mock('../../../utils/logger', () => ({
  logger: { error: vi.fn(), warn: vi.fn(), info: vi.fn(), debug: vi.fn(), log: vi.fn(), dev: vi.fn() },
}));
vi.mock('../../../shell/lounge/pieces/ShellDock', () => ({ ShellDockConnected: () => <div data-testid="dock" /> }));
vi.mock('../../../shell/lounge/pieces/call/ShellCall', () => ({ ShellCall: () => null }));
vi.mock('../../../shell/lounge/pieces/community/UserCard', () => ({ UserCardConnected: () => <p>your card</p> }));
vi.mock('../../../shell/lounge/pieces/AllCommunitiesSheet', () => ({ AllCommunitiesSheetConnected: () => null }));
vi.mock('../../../shell/lounge/pieces/signOutConfirm', () => ({
  SignOutConfirmHost: ({ children }: { children: React.ReactNode }) => <>{children}</>,
}));
vi.mock('../../../data/callSlot', () => ({ useCallSlotShown: () => false }));
vi.mock('../../../hooks/useAuthenticatedImage', () => ({
  useAuthenticatedImage: (id: string | null) => ({ blobUrl: id ? `blob:${id}` : null }),
}));

const API = 'http://localhost:3000/api';
const ME = 'u-me';
const AT = '2026-01-01T00:00:00.000Z';

const user = (id: string, username: string, displayName: string | null = null) => ({
  id,
  username,
  displayName,
  avatarUrl: null,
  bannerUrl: null,
  lastSeen: null,
  bio: null,
  status: null,
  role: 'USER',
});
const PEOPLE: Record<string, ReturnType<typeof user>> = {
  [ME]: user(ME, 'alexk', 'Alex Kim'),
  'u-samira': user('u-samira', 'samira', 'Samira'),
  'u-dropbear': user('u-dropbear', 'dropbear'),
};

type Ban = {
  id: string;
  communityId: string;
  userId: string;
  moderatorId: string;
  reason: string | null;
  createdAt: string;
  expiresAt: string | null;
  active: boolean;
  user: ReturnType<typeof user> | null;
  moderator: ReturnType<typeof user> | null;
};
type Timeout = Omit<Ban, 'expiresAt' | 'active'> & { expiresAt: string };
type Log = {
  id: string;
  communityId: string;
  moderatorId: string;
  targetUserId: string | null;
  targetMessageId?: string | null;
  action: string;
  reason: string | null;
  createdAt: string;
  moderator: ReturnType<typeof user> | null;
  targetUser: ReturnType<typeof user> | null;
};

const ban = (userId: string, overrides: Partial<Ban> = {}): Ban => ({
  id: `b-${userId}`,
  communityId: 'c-1',
  userId,
  moderatorId: ME,
  reason: 'Spam',
  createdAt: AT,
  expiresAt: null,
  active: true,
  user: PEOPLE[userId] ?? null,
  moderator: PEOPLE[ME],
  ...overrides,
});
const timeout = (userId: string, overrides: Partial<Timeout> = {}): Timeout => ({
  id: `t-${userId}`,
  communityId: 'c-1',
  userId,
  moderatorId: ME,
  reason: 'Cooling off',
  createdAt: AT,
  expiresAt: new Date(Date.now() + 2 * 3_600_000).toISOString(),
  user: PEOPLE[userId] ?? null,
  moderator: PEOPLE[ME],
  ...overrides,
});
const log = (id: string, action: string, overrides: Partial<Log> = {}): Log => ({
  id,
  communityId: 'c-1',
  moderatorId: ME,
  targetUserId: 'u-samira',
  action,
  reason: 'Raiding',
  createdAt: AT,
  moderator: PEOPLE[ME],
  targetUser: PEOPLE['u-samira'],
  ...overrides,
});

let requests: { method: string; path: string; body?: unknown }[];
let bans: Ban[];
let timeouts: Timeout[];
let logs: Log[];
let communityActions: string[];
let failUnban: boolean;

const record = async (request: Request, path: string) => {
  const text = request.method === 'GET' || request.method === 'DELETE' ? await request.text() : await request.text();
  requests.push({ method: request.method, path, body: text ? JSON.parse(text) : undefined });
};

beforeEach(() => {
  requests = [];
  communityActions = ['VIEW_BAN_LIST', 'UNBAN_USER', 'TIMEOUT_USER', 'VIEW_MODERATION_LOGS'];
  failUnban = false;
  bans = [ban('u-samira'), ban('u-dropbear', { reason: null, user: null })];
  timeouts = [timeout('u-dropbear')];
  logs = [
    log('l-1', 'BAN_USER', { reason: 'Spam' }),
    log('l-2', 'DELETE_MESSAGE', { targetUser: null, targetUserId: null, targetMessageId: 'm-1', reason: null }),
  ];
  forgetRouteMemory();
  forgetSettingsReturn();
  mockViewport(WIDTH.wide);
  server.use(
    http.get(`${API}/users/profile`, () => HttpResponse.json({ id: ME, username: 'alexk', role: 'USER' })),
    http.get(`${API}/roles/my/community/:id`, () =>
      HttpResponse.json({ userId: ME, resourceId: 'c-1', resourceType: 'COMMUNITY', roles: [{ id: 'r-1', name: 'Role', actions: communityActions }] }),
    ),
    http.get(`${API}/roles/my/instance`, () => HttpResponse.json({ userId: ME, resourceId: null, resourceType: 'INSTANCE', roles: [] })),
    http.get(`${API}/community/c-1`, () => HttpResponse.json({ id: 'c-1', name: 'Couch Co-op', description: null, avatar: null, banner: null, createdAt: AT })),
    http.get(`${API}/moderation/bans/c-1`, () => HttpResponse.json(bans)),
    http.get(`${API}/moderation/timeouts/c-1`, () => HttpResponse.json(timeouts)),
    http.get(`${API}/moderation/logs/c-1`, ({ request }) => {
      const url = new URL(request.url);
      const action = url.searchParams.get('action');
      const matching = action ? logs.filter((entry) => entry.action === action) : logs;
      const limit = Number(url.searchParams.get('limit') ?? matching.length);
      const offset = Number(url.searchParams.get('offset') ?? 0);
      return HttpResponse.json({ logs: matching.slice(offset, offset + limit), total: matching.length });
    }),
    http.delete(`${API}/moderation/ban/c-1/:userId`, async ({ request, params }) => {
      await record(request, `unban/${String(params.userId)}`);
      if (failUnban) return HttpResponse.json({}, { status: 500 });
      bans = bans.filter((entry) => entry.userId !== params.userId);
      return HttpResponse.json({ success: true });
    }),
    http.delete(`${API}/moderation/timeout/c-1/:userId`, async ({ request, params }) => {
      await record(request, `remove-timeout/${String(params.userId)}`);
      timeouts = timeouts.filter((entry) => entry.userId !== params.userId);
      return HttpResponse.json({ success: true });
    }),
  );
});

function Where(): React.JSX.Element {
  const { pathname } = useLocation();
  return <p data-testid="where">{pathname}</p>;
}

function Settings({ section }: { section: boolean }): React.JSX.Element {
  const params = useParams();
  const { pathname } = useLocation();
  return <SettingsFrame screen={section ? communitySettingsSectionScreen : communitySettingsListScreen} params={params} resetKey={pathname} title={null} />;
}

function renderAt(path: string) {
  return renderWithProviders(
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <Routes>
        <Route path="/community/:communityId/settings" element={<Settings section={false} />} />
        <Route path="/community/:communityId/settings/:section" element={<Settings section />} />
        <Route path="*" element={null} />
      </Routes>
      <Where />
      <ToastRegion />
    </KitProvider>,
    { routerProps: { initialEntries: [path] } },
  );
}

describe('Moderation', () => {
  it('lists the active bans and timeouts with reason, who and when, and the log in plain words', async () => {
    renderAt('/community/c-1/settings/moderation');
    expect(await screen.findByRole('heading', { name: 'Moderation', level: 2 })).toBeInTheDocument();

    const banned = await screen.findByRole('list', { name: 'Banned people' });
    const banRows = within(banned).getAllByRole('listitem');
    expect(banRows[0]).toHaveTextContent('Samira');
    expect(banRows[0]).toHaveTextContent('Reason: Spam');
    expect(banRows[0]).toHaveTextContent('Banned by Alex Kim');
    expect(banRows[0]).toHaveTextContent('Permanent');
    expect(banRows[1]).toHaveTextContent('Deleted user');
    expect(banRows[1]).toHaveTextContent('No reason given');

    const timedOut = screen.getByRole('list', { name: 'Timed out people' });
    expect(timedOut).toHaveTextContent('dropbear');
    expect(timedOut).toHaveTextContent('Reason: Cooling off');
    expect(timedOut).toHaveTextContent('left');
    expect(within(timedOut).getByRole('button', { name: 'Remove' })).toBeInTheDocument();

    const logList = screen.getByRole('list', { name: 'Moderation log' });
    const logRows = within(logList).getAllByRole('listitem');
    expect(logRows[0]).toHaveTextContent('Ban: Samira');
    expect(logRows[0]).toHaveTextContent('Reason: Spam');
    expect(logRows[1]).toHaveTextContent('Message deleted');
    expect(logRows[1]).toHaveTextContent('A message');
  });

  it('the action filter narrows the log, and Previous/Next page through it', async () => {
    logs = Array.from({ length: 21 }, (_, index) => log(`l-${index}`, 'KICK_USER', { reason: null }));
    const { user } = renderAt('/community/c-1/settings/moderation');
    const logList = await screen.findByRole('list', { name: 'Moderation log' });
    expect(within(logList).getAllByRole('listitem')).toHaveLength(20);
    expect(screen.getByText('Page 1 of 2')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: 'Next' }));
    await waitFor(() => expect(within(screen.getByRole('list', { name: 'Moderation log' })).getAllByRole('listitem')).toHaveLength(1));
    expect(screen.getByText('Page 2 of 2')).toBeInTheDocument();

    await user.click(screen.getByRole('combobox', { name: 'Filter by action' }));
    await user.click(screen.getByRole('option', { name: 'Message deleted' }));
    expect(await screen.findByText('No entries for that action.')).toBeInTheDocument();
    expect(screen.queryByText(/Page 1 of/)).toBeNull();
  });

  it('Unban asks first, sends the optional reason and removes the row', async () => {
    const { user } = renderAt('/community/c-1/settings/moderation');
    await user.click((await screen.findAllByRole('button', { name: 'Unban' }))[0]);
    const dialog = await screen.findByRole('dialog', { name: 'Unban Samira?' });
    await user.type(within(dialog).getByRole('textbox', { name: 'Reason (optional)' }), 'appeal accepted');
    await user.click(within(dialog).getByRole('button', { name: 'Unban' }));
    await waitFor(() => expect(requests).toEqual([{ method: 'DELETE', path: 'unban/u-samira', body: { reason: 'appeal accepted' } }]));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Unban Samira?' })).toBeNull());
    expect(screen.getByRole('list', { name: 'Banned people' })).not.toHaveTextContent('Samira');
  });

  it('Remove timeout asks first and ends the timeout', async () => {
    const { user } = renderAt('/community/c-1/settings/moderation');
    await user.click(await screen.findByRole('button', { name: 'Remove' }));
    const dialog = await screen.findByRole('dialog', { name: "Remove dropbear's timeout?" });
    await user.click(within(dialog).getByRole('button', { name: 'Remove timeout' }));
    await waitFor(() => expect(requests).toEqual([{ method: 'DELETE', path: 'remove-timeout/u-dropbear', body: {} }]));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: "Remove dropbear's timeout?" })).toBeNull());
    expect(screen.getByText('No active timeouts.')).toBeInTheDocument();
  });

  it('a refused unban stays open with the error', async () => {
    failUnban = true;
    const { user } = renderAt('/community/c-1/settings/moderation');
    await user.click((await screen.findAllByRole('button', { name: 'Unban' }))[0]);
    const dialog = await screen.findByRole('dialog', { name: 'Unban Samira?' });
    await user.click(within(dialog).getByRole('button', { name: 'Unban' }));
    expect(await within(dialog).findByText("Couldn't unban. Try again.")).toBeInTheDocument();
    expect(screen.getByRole('dialog', { name: 'Unban Samira?' })).toBeInTheDocument();
  });

  it('a ban-list viewer without UNBAN_USER sees no Unban; a timeout-only moderator sees no bans or log', async () => {
    communityActions = ['VIEW_BAN_LIST'];
    const first = renderAt('/community/c-1/settings/moderation');
    await screen.findByRole('list', { name: 'Banned people' });
    expect(screen.queryByRole('button', { name: 'Unban' })).toBeNull();
    expect(await screen.findByRole('heading', { name: 'Timeouts', level: 3 })).toBeInTheDocument();
    expect(screen.queryByRole('heading', { name: 'Moderation log', level: 3 })).toBeNull();
    first.unmount();

    communityActions = ['TIMEOUT_USER'];
    renderAt('/community/c-1/settings/moderation');
    expect(await screen.findByRole('list', { name: 'Timed out people' })).toBeInTheDocument();
    expect(screen.queryByRole('heading', { name: 'Bans', level: 3 })).toBeNull();
    expect(screen.queryByRole('heading', { name: 'Moderation log', level: 3 })).toBeNull();
  });

  it('empty lists and a failing list each say so', async () => {
    bans = [];
    timeouts = [];
    logs = [];
    const { unmount } = renderAt('/community/c-1/settings/moderation');
    expect(await screen.findByText('No one is banned.')).toBeInTheDocument();
    expect(screen.getByText('No active timeouts.')).toBeInTheDocument();
    expect(screen.getByText('Nothing has been moderated yet.')).toBeInTheDocument();
    unmount();

    server.use(http.get(`${API}/moderation/bans/c-1`, () => HttpResponse.json({ message: 'Server error' }, { status: 500 })));
    renderAt('/community/c-1/settings/moderation');
    expect(await screen.findByText("Couldn't load the ban list.")).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Try again' })).toBeInTheDocument();
  });
});
