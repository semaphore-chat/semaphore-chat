/**
 * Community settings > Members (#848 C4, U3b), with the real SettingsFrame and the server through MSW: the searchable
 * member list with its role tags, each member's More menu and its actions per permission, changing roles, adding
 * someone, and remove / kick / timeout / ban each asking first and reporting a failure. Who may be moderated follows
 * the server's rank rule; the kick, ban and timeout dialogs are `ModerationDialog`'s.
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
const role = (id: string, name: string, position: number, isDefault: boolean, actions: string[]) => ({ id, name, position, isDefault, actions, createdAt: AT });

const MEMBER = role('r-member', 'Member', 100, true, ['READ_COMMUNITY', 'CREATE_MESSAGE']);
const ADMIN = role('r-admin', 'Community Admin', 1, true, ['UPDATE_MEMBER', 'DELETE_MEMBER', 'KICK_USER', 'BAN_USER', 'TIMEOUT_USER']);
const MOD = role('r-mod', 'Moderator', 5, true, ['CREATE_MESSAGE', 'KICK_USER']);
const HOST = role('r-host', 'Event host', 10, false, ['CREATE_MESSAGE', 'CREATE_REACTION']);

const PEOPLE: Record<string, ReturnType<typeof user>> = {
  [ME]: user(ME, 'alexk', 'Alex Kim'),
  'u-samira': user('u-samira', 'samira', 'Samira'),
  'u-zoe': user('u-zoe', 'zoe', 'Zoë'),
  'u-dropbear': user('u-dropbear', 'dropbear'),
  'u-diego': user('u-diego', 'diego', 'Diego'),
};

let requests: { method: string; path: string; body?: unknown }[];
let communityActions: string[];
let members: { id: string; userId: string; communityId: string; joinedAt: string; user: ReturnType<typeof user>; roles: ReturnType<typeof role>[] }[];
let failKick: boolean;
let failAdd: boolean;
let failSearch: boolean;
let timedOut: string[];
let searches: { q: string | null; communityId: string | null }[];

const record = async (request: Request, path: string) => {
  const text = request.method === 'GET' || request.method === 'DELETE' ? '' : await request.text();
  requests.push({ method: request.method, path, body: text ? JSON.parse(text) : undefined });
};
const memberRow = (id: string, userId: string, roleIds: string[]) => ({
  id: `m-${id}`,
  userId,
  communityId: 'c-1',
  joinedAt: AT,
  user: PEOPLE[userId],
  roles: roleIds.map((roleId) => [MEMBER, ADMIN, MOD, HOST].find((entry) => entry.id === roleId)!).filter(Boolean),
});
const roleIdsOf = (userId: string) => members.find((member) => member.userId === userId)?.roles.map((entry) => entry.id) ?? [];

beforeEach(() => {
  requests = [];
  communityActions = ['UPDATE_MEMBER', 'DELETE_MEMBER', 'KICK_USER', 'BAN_USER', 'TIMEOUT_USER', 'CREATE_MEMBER'];
  failKick = false;
  failAdd = false;
  failSearch = false;
  timedOut = [];
  searches = [];
  members = [
    memberRow('me', ME, ['r-admin', 'r-member']),
    memberRow('samira', 'u-samira', ['r-member']),
    memberRow('zoe', 'u-zoe', ['r-mod', 'r-member']),
    memberRow('dropbear', 'u-dropbear', ['r-host', 'r-member']),
  ];
  forgetRouteMemory();
  forgetSettingsReturn();
  mockViewport(WIDTH.wide);
  server.use(
    http.get(`${API}/users/profile`, () => HttpResponse.json({ id: ME, username: 'alexk', role: 'USER' })),
    http.get(`${API}/roles/my/community/:id`, () =>
      HttpResponse.json({ userId: ME, resourceId: 'c-1', resourceType: 'COMMUNITY', roles: [{ ...ADMIN, actions: communityActions }] }),
    ),
    http.get(`${API}/roles/my/instance`, () => HttpResponse.json({ userId: ME, resourceId: null, resourceType: 'INSTANCE', roles: [] })),
    http.get(`${API}/community/c-1`, () => HttpResponse.json({ id: 'c-1', name: 'Couch Co-op', description: null, avatar: null, banner: null, createdAt: AT })),
    http.get(`${API}/roles/community/c-1`, () => HttpResponse.json({ communityId: 'c-1', roles: [ADMIN, MOD, HOST, MEMBER] })),
    http.get(`${API}/membership/community/c-1`, () => HttpResponse.json({ members })),
    http.get(`${API}/roles/user/:userId/community/c-1`, ({ params }) =>
      HttpResponse.json({
        userId: params.userId,
        resourceId: 'c-1',
        resourceType: 'COMMUNITY',
        roles: [ADMIN, MOD, HOST, MEMBER].filter((entry) => roleIdsOf(String(params.userId)).includes(entry.id)),
      }),
    ),
    http.post(`${API}/roles/community/c-1/assign`, async ({ request }) => {
      await record(request, 'roles/assign');
      const body = requests[requests.length - 1].body as { userId: string; roleId: string };
      const role = [ADMIN, MOD, HOST, MEMBER].find((entry) => entry.id === body.roleId)!;
      members = members.map((member) => (member.userId === body.userId ? { ...member, roles: [...member.roles, role] } : member));
      return new HttpResponse(null, { status: 204 });
    }),
    http.delete(`${API}/roles/community/c-1/users/:userId/roles/:roleId`, async ({ request, params }) => {
      await record(request, `roles/users/${String(params.userId)}/${String(params.roleId)}`);
      members = members.map((member) => (member.userId === params.userId ? { ...member, roles: member.roles.filter((role) => role.id !== params.roleId) } : member));
      return new HttpResponse(null, { status: 204 });
    }),
    // A community admin without an instance role: the full list is refused, search answers non-members.
    http.get(`${API}/users`, () => HttpResponse.json({ message: 'Forbidden resource' }, { status: 403 })),
    http.get(`${API}/users/search`, ({ request }) => {
      const params = new URL(request.url).searchParams;
      searches.push({ q: params.get('q'), communityId: params.get('communityId') });
      if (failSearch) return HttpResponse.json({ message: 'nope' }, { status: 500 });
      const q = (params.get('q') ?? '').toLowerCase();
      const found = q === '' ? [] : Object.values(PEOPLE).filter((person) => person.username.includes(q) && !members.some((member) => member.userId === person.id));
      return HttpResponse.json(found);
    }),
    http.post(`${API}/membership`, async ({ request }) => {
      await record(request, 'membership');
      if (failAdd) return HttpResponse.json({ message: 'This account is banned.' }, { status: 403 });
      const body = requests[requests.length - 1].body as { userId: string; communityId: string };
      members = [...members, memberRow('new', body.userId, ['r-member'])];
      return HttpResponse.json({ id: 'm-new', ...body, joinedAt: AT }, { status: 201 });
    }),
    http.delete(`${API}/membership/community/c-1/user/:userId`, async ({ request, params }) => {
      await record(request, `membership/${String(params.userId)}`);
      members = members.filter((member) => member.userId !== params.userId);
      return new HttpResponse(null, { status: 204 });
    }),
    http.get(`${API}/membership/community/c-1/user/:userId`, ({ params }) => {
      const found = members.find((member) => member.userId === params.userId);
      return found ? HttpResponse.json(found) : HttpResponse.json({ message: 'Membership not found' }, { status: 404 });
    }),
    http.get(`${API}/users/:userId`, ({ params }) => HttpResponse.json(PEOPLE[String(params.userId)])),
    http.get(`${API}/moderation/timeout-status/:communityId/:userId`, ({ params }) =>
      HttpResponse.json({ isTimedOut: timedOut.includes(String(params.userId)) }),
    ),
    http.get(`${API}/moderation/timeouts/c-1`, () => HttpResponse.json(timedOut.map((userId) => ({ id: `t-${userId}`, userId })))),
    http.post(`${API}/moderation/kick/:communityId/:userId`, async ({ request, params }) => {
      await record(request, `kick/${String(params.userId)}`);
      if (failKick) return HttpResponse.json({ statusCode: 403, message: 'Cannot kick a user with equal or higher role' }, { status: 403 });
      members = members.filter((member) => member.userId !== params.userId);
      return HttpResponse.json({ success: true });
    }),
    http.post(`${API}/moderation/ban/:communityId/:userId`, async ({ request, params }) => {
      await record(request, `ban/${String(params.userId)}`);
      members = members.filter((member) => member.userId !== params.userId);
      return HttpResponse.json({ success: true });
    }),
    http.post(`${API}/moderation/timeout/:communityId/:userId`, async ({ request, params }) => {
      await record(request, `timeout/${String(params.userId)}`);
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

const memberList = () => screen.getByRole('list', { name: 'Members' });
const items = (menu: HTMLElement) => within(menu).getAllByRole('menuitem').map((item) => item.textContent);
const openMenu = async (name: string) => {
  const button = await screen.findByRole('button', { name: `More for ${name}` });
  button.click();
  return screen.findByRole('menu', { name: `More for ${name}` });
};

describe('Members', () => {
  it('lists everyone with their handle and role tags; the search filters by name or username, accents included', async () => {
    const { user } = renderAt('/community/c-1/settings/members');
    expect(await screen.findByRole('heading', { name: 'Members', level: 2 })).toBeInTheDocument();
    const rows = within(await screen.findByRole('list', { name: 'Members' })).getAllByRole('listitem');
    expect(rows.map((row) => row.textContent)).toEqual([
      expect.stringContaining('Alex Kim'),
      expect.stringContaining('Samira'),
      expect.stringContaining('Zoë'),
      expect.stringContaining('dropbear'),
    ]);
    expect(rows[0]).toHaveTextContent('@alexk');
    expect(rows[2]).toHaveTextContent('@zoe');
    expect(rows[2]).toHaveTextContent('Moderator');
    expect(rows[2]).toHaveTextContent('+1');
    expect(screen.getByText('4 members')).toBeInTheDocument();

    const search = screen.getByRole('searchbox', { name: 'Search members' });
    await user.type(search, 'zoe');
    expect(within(memberList()).getAllByRole('listitem').map((row) => row.textContent)).toEqual([expect.stringContaining('Zoë')]);
    expect(screen.getByText('1 of 4 members')).toBeInTheDocument();
    await user.clear(search);
    await user.type(search, 'no one');
    expect(screen.getByText('No one called “no one” is in this community.')).toBeInTheDocument();
  });

  it('each row’s menu holds the actions the user’s permissions allow', async () => {
    renderAt('/community/c-1/settings/members');
    const menu = await openMenu('Samira');
    // Who may kick removes by kicking: "Remove from community" is for those who may not.
    await waitFor(() => expect(items(menu)).toEqual(['Change roles', 'Kick', 'Time out', 'Ban']));
  });

  it('Remove from community is only where Kick is not, never on your rank, yourself or the owner', async () => {
    communityActions = ['DELETE_MEMBER', 'BAN_USER'];
    PEOPLE['u-owner'] = { ...user('u-owner', 'olga', 'Olga'), role: 'OWNER' };
    members = [...members, memberRow('diego', 'u-diego', ['r-admin']), memberRow('owner', 'u-owner', ['r-member'])];
    const { user: u } = renderAt('/community/c-1/settings/members');
    const menu = await openMenu('Samira');
    await waitFor(() => expect(items(menu)).toEqual(['Remove from community', 'Ban']));
    await u.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
    for (const name of ['Alex Kim', 'Diego', 'Olga']) {
      expect(screen.queryByRole('button', { name: `More for ${name}` }), name).toBeNull();
    }
  });

  it('someone timed out who has your rank can be released from their row', async () => {
    communityActions = ['TIMEOUT_USER'];
    timedOut = ['u-diego'];
    members = [...members, memberRow('diego', 'u-diego', ['r-admin'])];
    renderAt('/community/c-1/settings/members');
    const menu = await openMenu('Diego');
    await waitFor(() => expect(items(menu)).toEqual(['Remove timeout']));
  });

  it('your own row offers no moderation, and nobody of your rank or above does', async () => {
    members = [...members, memberRow('diego', 'u-diego', ['r-admin'])];
    const { user } = renderAt('/community/c-1/settings/members');
    expect(items(await openMenu('Alex Kim'))).toEqual(['Change roles']);
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
    const menu = await openMenu('Diego');
    await waitFor(() => expect(items(menu)).toEqual(['Change roles']));
  });

  it('someone holding only Time out gets the section’s menu with Time out', async () => {
    communityActions = ['TIMEOUT_USER'];
    renderAt('/community/c-1/settings/members');
    const menu = await openMenu('Samira');
    await waitFor(() => expect(items(menu)).toEqual(['Time out']));
  });

  it('without moderation actions the menu keeps only Change roles and Remove', async () => {
    communityActions = ['UPDATE_MEMBER', 'DELETE_MEMBER'];
    const { unmount } = renderAt('/community/c-1/settings/members');
    let menu = await openMenu('Samira');
    expect(items(menu)).toEqual(['Change roles', 'Remove from community']);
    unmount();
    communityActions = ['DELETE_MEMBER'];
    renderAt('/community/c-1/settings/members');
    menu = await openMenu('Samira');
    expect(items(menu)).toEqual(['Remove from community']);
  });

  it('Change roles assigns what is turned on and removes what is turned off', async () => {
    const { user } = renderAt('/community/c-1/settings/members');
    await user.click(within(await openMenu('Zoë')).getByRole('menuitem', { name: 'Change roles' }));
    const sheet = await screen.findByRole('dialog', { name: 'Change roles for Zoë' });
    await user.click(within(sheet).getByRole('switch', { name: 'Community Admin' }));
    await user.click(within(sheet).getByRole('switch', { name: 'Moderator' }));
    await user.click(within(sheet).getByRole('button', { name: 'Save changes' }));
    await waitFor(() =>
      expect(requests).toEqual([
        { method: 'POST', path: 'roles/assign', body: { userId: 'u-zoe', roleId: 'r-admin' } },
        { method: 'DELETE', path: 'roles/users/u-zoe/r-mod', body: undefined },
      ]),
    );
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Change roles for Zoë' })).toBeNull());
  });

  it('Remove asks first and calls its endpoint', async () => {
    communityActions = ['DELETE_MEMBER'];
    const { user } = renderAt('/community/c-1/settings/members');
    await user.click(within(await openMenu('Samira')).getByRole('menuitem', { name: 'Remove from community' }));
    const dialog = await screen.findByRole('dialog', { name: 'Remove Samira?' });
    await user.click(within(dialog).getByRole('button', { name: 'Remove member' }));
    await waitFor(() => expect(requests).toContainEqual({ method: 'DELETE', path: 'membership/u-samira', body: undefined }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Remove Samira?' })).toBeNull());
  });

  it('Kick, Time out and Ban each ask first and call their endpoint', async () => {
    const { user } = renderAt('/community/c-1/settings/members');
    await user.click(await within(await openMenu('dropbear')).findByRole('menuitem', { name: 'Kick' }));
    let dialog = await screen.findByRole('dialog', { name: 'Kick dropbear' });
    await user.type(within(dialog).getByRole('textbox', { name: 'Reason (optional)' }), '  spamming  ');
    await user.click(within(dialog).getByRole('button', { name: 'Kick user' }));
    await waitFor(() => expect(requests).toContainEqual({ method: 'POST', path: 'kick/u-dropbear', body: { reason: 'spamming' } }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Kick dropbear' })).toBeNull());

    await user.click(await within(await openMenu('Zoë')).findByRole('menuitem', { name: 'Time out' }));
    dialog = await screen.findByRole('dialog', { name: 'Time out Zoë' });
    await user.click(within(dialog).getByRole('radio', { name: '1 hour' }));
    await user.click(within(dialog).getByRole('button', { name: 'Time out user' }));
    await waitFor(() => expect(requests).toContainEqual({ method: 'POST', path: 'timeout/u-zoe', body: { durationSeconds: 3600 } }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Time out Zoë' })).toBeNull());

    await user.click(await within(await openMenu('Zoë')).findByRole('menuitem', { name: 'Ban' }));
    dialog = await screen.findByRole('dialog', { name: 'Ban Zoë' });
    await user.click(within(dialog).getByRole('button', { name: 'Ban user' }));
    await waitFor(() => expect(requests).toContainEqual({ method: 'POST', path: 'ban/u-zoe', body: {} }));
  });

  it('a refused action stays open with the server’s words', async () => {
    failKick = true;
    const { user } = renderAt('/community/c-1/settings/members');
    await user.click(await within(await openMenu('Samira')).findByRole('menuitem', { name: 'Kick' }));
    const dialog = await screen.findByRole('dialog', { name: 'Kick Samira' });
    await user.click(within(dialog).getByRole('button', { name: 'Kick user' }));
    expect(await within(dialog).findByText('Cannot kick a user with equal or higher role')).toBeInTheDocument();
    expect(screen.getByRole('dialog', { name: 'Kick Samira' })).toBeInTheDocument();
  });

  it('a refused add says why and keeps the sheet open', async () => {
    failAdd = true;
    const { user } = renderAt('/community/c-1/settings/members');
    await user.click(await screen.findByRole('button', { name: 'Add member' }));
    const sheet = await screen.findByRole('dialog', { name: 'Add member' });
    await user.type(within(sheet).getByRole('searchbox'), 'die');
    await user.click(await within(sheet).findByRole('button', { name: 'Add' }));
    expect(await within(sheet).findByText('This account is banned.')).toBeInTheDocument();
    expect(screen.getByRole('dialog', { name: 'Add member' })).toBeInTheDocument();
  });

  it('Add member searches for people to add, without the instance’s user list, and adds the one picked', async () => {
    const { user } = renderAt('/community/c-1/settings/members');
    await user.click(await screen.findByRole('button', { name: 'Add member' }));
    const sheet = await screen.findByRole('dialog', { name: 'Add member' });
    expect(await within(sheet).findByText('Search by name or username to find people to add.')).toBeInTheDocument();
    await user.type(within(sheet).getByRole('searchbox'), 'die');
    expect(await within(sheet).findByText('Diego')).toBeInTheDocument();
    expect(searches).toContainEqual({ q: 'die', communityId: 'c-1' });
    expect(searches.map((search) => search.q)).not.toContain('d');
    await user.click(within(sheet).getByRole('button', { name: 'Add' }));
    await waitFor(() => expect(requests).toContainEqual({ method: 'POST', path: 'membership', body: { userId: 'u-diego', communityId: 'c-1' } }));
    expect(await screen.findAllByText('Added Diego')).not.toHaveLength(0);
    await waitFor(() => expect(within(sheet).queryByRole('button', { name: 'Add' })).toBeNull());
  });

  it('Add member says when a search finds no one, and members are not offered', async () => {
    const { user } = renderAt('/community/c-1/settings/members');
    await user.click(await screen.findByRole('button', { name: 'Add member' }));
    const sheet = await screen.findByRole('dialog', { name: 'Add member' });
    await user.type(within(sheet).getByRole('searchbox'), 'samira');
    expect(await within(sheet).findByText('No one called “samira” to add. People already here aren’t listed.')).toBeInTheDocument();
  });

  it('Add member reports a failed search', async () => {
    failSearch = true;
    const { user } = renderAt('/community/c-1/settings/members');
    await user.click(await screen.findByRole('button', { name: 'Add member' }));
    const sheet = await screen.findByRole('dialog', { name: 'Add member' });
    await user.type(within(sheet).getByRole('searchbox'), 'die');
    expect(await within(sheet).findByText('Couldn\'t search for people.', {}, { timeout: 4000 })).toBeInTheDocument();
  });
});
