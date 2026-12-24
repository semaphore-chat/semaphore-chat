/**
 * Community settings > Roles (#848 C4, U3b), with the real SettingsFrame and the server through MSW: the list in rank
 * order with its member counts and Default tags, create, rename, permission search and toggles, delete and move with
 * their gates, the reset-default question, the role editor's people, and the errors the server's refusal shows.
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
import { PERMISSION_GROUPS } from '../../../constants/rbacActions';
import { RbacAction } from '../../../api-client';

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
const ADMIN = role('r-admin', 'Community Admin', 1, true, ['UPDATE_COMMUNITY', 'CREATE_ROLE', 'UPDATE_ROLE', 'DELETE_ROLE', 'UPDATE_MEMBER', 'BAN_USER']);
const MOD = role('r-mod', 'Moderator', 5, true, ['CREATE_ROLE', 'UPDATE_ROLE', 'KICK_USER']);
const HOST = role('r-host', 'Event host', 10, false, ['CREATE_MESSAGE', 'CREATE_REACTION']);

let requests: { method: string; path: string; body?: unknown }[];
let communityActions: string[];
let roles: ReturnType<typeof role>[];
let roleUsers: Record<string, string[]>;
let createStatus: number;
let failPut: boolean;
let failDelete: boolean;
let failKick: boolean;

const record = async (request: Request, path: string) => {
  const text = request.method === 'GET' || request.method === 'DELETE' ? '' : await request.text();
  requests.push({ method: request.method, path, body: text ? JSON.parse(text) : undefined });
};

const PEOPLE: Record<string, ReturnType<typeof user>> = {
  [ME]: user(ME, 'alexk', 'Alex Kim'),
  'u-samira': user('u-samira', 'samira', 'Samira'),
  'u-zoe': user('u-zoe', 'zoe', 'Zoë'),
};
const memberRow = (id: string, userId: string, roleIds: string[]) => ({
  id: `m-${id}`,
  userId,
  communityId: 'c-1',
  joinedAt: AT,
  user: PEOPLE[userId],
  roles: roleIds.map((roleId) => roles.find((entry) => entry.id === roleId)!).filter(Boolean),
});

beforeEach(() => {
  requests = [];
  communityActions = ['READ_ROLE', 'CREATE_ROLE', 'UPDATE_ROLE', 'DELETE_ROLE', 'UPDATE_MEMBER'];
  createStatus = 201;
  failPut = false;
  failDelete = false;
  failKick = false;
  roles = [ADMIN, MOD, HOST, MEMBER];
  roleUsers = { 'r-admin': [ME], 'r-mod': ['u-zoe'], 'r-host': ['u-zoe'], 'r-member': [ME, 'u-samira', 'u-zoe'] };
  forgetRouteMemory();
  forgetSettingsReturn();
  mockViewport(WIDTH.wide);
  server.use(
    http.get(`${API}/users/profile`, () => HttpResponse.json({ id: ME, username: 'alexk', role: 'USER' })),
    http.get(`${API}/roles/my/community/:id`, () =>
      HttpResponse.json({ userId: ME, resourceId: 'c-1', resourceType: 'COMMUNITY', roles: [{ ...MOD, actions: communityActions }] }),
    ),
    http.get(`${API}/roles/my/instance`, () => HttpResponse.json({ userId: ME, resourceId: null, resourceType: 'INSTANCE', roles: [] })),
    http.get(`${API}/community/c-1`, () => HttpResponse.json({ id: 'c-1', name: 'Couch Co-op', description: null, avatar: null, banner: null, createdAt: AT })),
    http.get(`${API}/roles/community/c-1`, () => HttpResponse.json({ communityId: 'c-1', roles })),
    http.get(`${API}/membership/community/c-1`, () =>
      HttpResponse.json({
        members: [memberRow('me', ME, ['r-admin', 'r-member']), memberRow('samira', 'u-samira', ['r-member']), memberRow('zoe', 'u-zoe', ['r-mod', 'r-host', 'r-member'])],
      }),
    ),
    http.get(`${API}/roles/community/c-1/:roleId/users`, ({ params }) =>
      HttpResponse.json((roleUsers[String(params.roleId)] ?? []).map((userId) => ({ userId, username: PEOPLE[userId].username, displayName: PEOPLE[userId].displayName }))),
    ),
    http.post(`${API}/roles/community/c-1`, async ({ request }) => {
      await record(request, 'roles');
      if (createStatus !== 201) return HttpResponse.json({ statusCode: createStatus, message: 'Role with this name already exists' }, { status: createStatus });
      const body = requests[requests.length - 1].body as { name: string; actions: string[] };
      const created = role('r-new', body.name, 11, false, body.actions);
      roles = [...roles.slice(0, roles.length - 1), created, MEMBER];
      return HttpResponse.json(created, { status: 201 });
    }),
    http.put(`${API}/roles/community/c-1/:roleId`, async ({ request, params }) => {
      await record(request, `roles/${String(params.roleId)}`);
      if (failPut) return HttpResponse.json({ statusCode: 403, message: 'You can only manage roles below your highest role' }, { status: 403 });
      const body = requests[requests.length - 1].body as { name: string; actions: string[] };
      roles = roles.map((entry) => (entry.id === params.roleId ? { ...entry, ...body } : entry));
      return HttpResponse.json(roles.find((entry) => entry.id === params.roleId));
    }),
    http.delete(`${API}/roles/community/c-1/:roleId`, async ({ request, params }) => {
      await record(request, `roles/${String(params.roleId)}`);
      if (failDelete) return HttpResponse.json({}, { status: 500 });
      roles = roles.filter((entry) => entry.id !== params.roleId);
      return new HttpResponse(null, { status: 204 });
    }),
    http.patch(`${API}/roles/community/c-1/reorder`, async ({ request }) => {
      await record(request, 'roles/reorder');
      const body = requests[requests.length - 1].body as { roleIds: string[] };
      roles = [...body.roleIds.map((id) => roles.find((entry) => entry.id === id)!), MEMBER];
      return HttpResponse.json(roles);
    }),
    http.post(`${API}/roles/community/c-1/reset-defaults`, async ({ request }) => {
      await record(request, 'roles/reset-defaults');
      return HttpResponse.json({ communityId: 'c-1', roles });
    }),
    http.post(`${API}/roles/community/c-1/assign`, async ({ request }) => {
      await record(request, 'roles/assign');
      const body = requests[requests.length - 1].body as { userId: string; roleId: string };
      roleUsers[body.roleId] = [...(roleUsers[body.roleId] ?? []), body.userId];
      return new HttpResponse(null, { status: 204 });
    }),
    http.delete(`${API}/roles/community/c-1/users/:userId/roles/:roleId`, async ({ request, params }) => {
      await record(request, `roles/users/${String(params.userId)}/${String(params.roleId)}`);
      roleUsers[String(params.roleId)] = (roleUsers[String(params.roleId)] ?? []).filter((userId) => userId !== params.userId);
      return new HttpResponse(null, { status: 204 });
    }),
    http.get(`${API}/roles/user/:userId/community/c-1`, ({ params }) =>
      HttpResponse.json({
        userId: params.userId,
        resourceId: 'c-1',
        resourceType: 'COMMUNITY',
        roles: roles.filter((entry) => (roleUsers[entry.id] ?? []).includes(String(params.userId))),
      }),
    ),
    http.get(`${API}/users`, () => HttpResponse.json({ users: [PEOPLE[ME], PEOPLE['u-samira'], user('u-diego', 'diego', 'Diego')], continuationToken: undefined })),
    http.post(`${API}/membership`, async ({ request }) => {
      await record(request, 'membership');
      return HttpResponse.json({ id: 'm-diego', ...(requests[requests.length - 1].body as object), joinedAt: AT }, { status: 201 });
    }),
    http.delete(`${API}/membership/community/c-1/user/:userId`, async ({ request, params }) => {
      await record(request, `membership/${String(params.userId)}`);
      return new HttpResponse(null, { status: 204 });
    }),
    http.post(`${API}/moderation/kick/:communityId/:userId`, async ({ request, params }) => {
      await record(request, `kick/${String(params.userId)}`);
      if (failKick) return HttpResponse.json({}, { status: 500 });
      return HttpResponse.json({ success: true });
    }),
    http.post(`${API}/moderation/ban/:communityId/:userId`, async ({ request, params }) => {
      await record(request, `ban/${String(params.userId)}`);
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

const roleList = () => screen.getByRole('list', { name: 'Roles' });
const roleRows = () => within(roleList()).getAllByRole('listitem');

describe('Roles', () => {
  it('lists the roles in rank order with their member counts and Default tags; Member keeps no move or delete', async () => {
    renderAt('/community/c-1/settings/roles');
    expect(await screen.findByRole('heading', { name: 'Roles', level: 2 })).toBeInTheDocument();
    await screen.findByRole('list', { name: 'Roles' });
    const rows = roleRows();
    expect(rows.map((row) => row.textContent)).toEqual([
      expect.stringContaining('Community Admin'),
      expect.stringContaining('Moderator'),
      expect.stringContaining('Event host'),
      expect.stringContaining('Member'),
    ]);
    expect(rows[0]).toHaveTextContent('1 member · 6 permissions');
    expect(rows[1]).toHaveTextContent('1 member · 3 permissions');
    expect(rows[2]).toHaveTextContent('1 member · 2 permissions');
    expect(rows[3]).toHaveTextContent('3 members · 2 permissions');
    expect(rows[0]).toHaveTextContent('Default');
    expect(rows[2]).not.toHaveTextContent('Default');
    expect(screen.getByRole('button', { name: 'Move Community Admin up' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Move Event host down' })).toBeDisabled();
    expect(screen.queryByRole('button', { name: 'Move Member up' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Delete Member' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Delete Community Admin' })).toBeNull();
    expect(screen.getByRole('button', { name: 'Delete Event host' })).toBeInTheDocument();
  });

  it('creates a role from a name and the permissions left after a search; only one count is shown', async () => {
    const { user } = renderAt('/community/c-1/settings/roles');
    await user.click(await screen.findByRole('button', { name: 'Create role' }));
    const sheet = await screen.findByRole('dialog', { name: 'Create role' });
    await user.type(within(sheet).getByRole('textbox', { name: /Role name/ }), 'Event night');
    const search = within(sheet).getByRole('searchbox', { name: 'Search permissions' });
    await user.type(search, 'ban');
    expect(within(sheet).getByRole('switch', { name: 'Ban users' })).toBeInTheDocument();
    expect(within(sheet).queryByRole('switch', { name: 'Send messages' })).toBeNull();
    expect(within(sheet).getByText('Ban people from the community.')).toBeInTheDocument();
    await user.click(within(sheet).getByRole('switch', { name: 'Ban users' }));
    expect(within(sheet).getByText(`1 of ${Object.values(PERMISSION_GROUPS).flat().length} permissions`)).toBeInTheDocument();
    expect(within(sheet).queryAllByText(/selected/i)).toHaveLength(0);
    await user.click(within(sheet).getByRole('button', { name: 'Create role' }));
    await waitFor(() =>
      expect(requests).toContainEqual({ method: 'POST', path: 'roles', body: { name: 'Event night', actions: ['BAN_USER'] } }),
    );
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Create role' })).toBeNull());
    expect(await screen.findByText('Event night')).toBeInTheDocument();
  });

  it('ticking every group sends only actions the server has', async () => {
    const { user } = renderAt('/community/c-1/settings/roles');
    await user.click(await screen.findByRole('button', { name: 'Create role' }));
    const sheet = await screen.findByRole('dialog', { name: 'Create role' });
    await user.type(within(sheet).getByRole('textbox', { name: /Role name/ }), 'Everything');
    for (const box of within(sheet).getAllByRole('checkbox', { name: /^All / })) await user.click(box);
    await user.click(within(sheet).getByRole('button', { name: 'Create role' }));
    await waitFor(() => expect(requests.some((r) => r.method === 'POST')).toBe(true));
    const sent = (requests.find((r) => r.method === 'POST')!.body as { actions: string[] }).actions;
    expect(sent).toContain('ATTACH_FILES');
    // One action outside the server's enum and it refuses the whole save
    const server: string[] = Object.values(RbacAction);
    expect(sent.filter((action) => !server.includes(action))).toEqual([]);
  }, 30_000);

  it('saving a role without touching its permissions leaves them alone, hidden ones too', async () => {
    roles = [ADMIN, MOD, role('r-host', 'Event host', 10, false, ['CREATE_MESSAGE', 'CREATE_COMMUNITY']), MEMBER];
    const { user } = renderAt('/community/c-1/settings/roles');
    await user.click(await screen.findByRole('button', { name: 'Edit Event host' }));
    const sheet = await screen.findByRole('dialog', { name: 'Edit Event host' });
    // The count is of what the editor lists
    expect(within(sheet).getByText(`1 of ${Object.values(PERMISSION_GROUPS).flat().length} permissions`)).toBeInTheDocument();
    const name = within(sheet).getByRole('textbox', { name: /Role name/ });
    await user.clear(name);
    await user.type(name, 'Game night');
    await user.click(within(sheet).getByRole('button', { name: 'Save changes' }));
    // The list goes as it was opened, against itself, so the server has nothing to change
    const held = ['CREATE_MESSAGE', 'CREATE_COMMUNITY'];
    await waitFor(() =>
      expect(requests).toContainEqual({ method: 'PUT', path: 'roles/r-host', body: { name: 'Game night', actions: held, baseActions: held } }),
    );
    expect(roles.find((entry) => entry.id === 'r-host')!.actions).toEqual(['CREATE_MESSAGE', 'CREATE_COMMUNITY']);
  });

  it('a taken name says so and the editor stays open', async () => {
    createStatus = 409;
    const { user } = renderAt('/community/c-1/settings/roles');
    await user.click(await screen.findByRole('button', { name: 'Create role' }));
    const sheet = await screen.findByRole('dialog', { name: 'Create role' });
    await user.type(within(sheet).getByRole('textbox', { name: /Role name/ }), 'Moderator');
    await user.click(within(sheet).getByRole('switch', { name: 'Ban users' }));
    await user.click(within(sheet).getByRole('button', { name: 'Create role' }));
    expect(await within(sheet).findByText('A role with that name already exists. Pick another name.')).toBeInTheDocument();
    expect(screen.getByRole('dialog', { name: 'Create role' })).toBeInTheDocument();
  });

  it('edits a custom role’s name and permissions; a default role keeps its name', async () => {
    const { user } = renderAt('/community/c-1/settings/roles');
    await user.click(await screen.findByRole('button', { name: 'Edit Event host' }));
    const sheet = await screen.findByRole('dialog', { name: 'Edit Event host' });
    const name = within(sheet).getByRole('textbox', { name: /Role name/ });
    await user.clear(name);
    await user.type(name, 'Game night');
    await user.click(within(sheet).getByRole('switch', { name: 'Kick users' }));
    await user.click(within(sheet).getByRole('button', { name: 'Save changes' }));
    await waitFor(() =>
      expect(requests).toContainEqual({
        method: 'PUT',
        path: 'roles/r-host',
        body: { name: 'Game night', actions: ['CREATE_MESSAGE', 'CREATE_REACTION', 'KICK_USER'], baseActions: ['CREATE_MESSAGE', 'CREATE_REACTION'] },
      }),
    );
    await user.click(await screen.findByRole('button', { name: 'Edit Community Admin' }));
    const adminSheet = await screen.findByRole('dialog', { name: 'Edit Community Admin' });
    expect(within(adminSheet).getByRole('textbox', { name: /Role name/ })).toBeDisabled();
    expect(within(adminSheet).getByText("This is a default role. You can change its permissions, but not its name, and it can't be deleted.")).toBeInTheDocument();
  });

  it('omits an unchanged name, and says when another admin’s changes were kept', async () => {
    server.use(
      http.put(`${API}/roles/community/c-1/:roleId`, async ({ request }) => {
        await record(request, 'roles/r-host');
        return HttpResponse.json({ ...HOST, actions: [...HOST.actions, 'KICK_USER', 'BAN_USER'] });
      }),
    );
    const { user } = renderAt('/community/c-1/settings/roles');
    await user.click(await screen.findByRole('button', { name: 'Edit Event host' }));
    const sheet = await screen.findByRole('dialog', { name: 'Edit Event host' });
    await user.click(within(sheet).getByRole('switch', { name: 'Kick users' }));
    await user.click(within(sheet).getByRole('button', { name: 'Save changes' }));
    expect(await screen.findByText("Saved. Changes made in the meantime were kept.")).toBeInTheDocument();
    expect(requests).toContainEqual({
      method: 'PUT',
      path: 'roles/r-host',
      body: { actions: ['CREATE_MESSAGE', 'CREATE_REACTION', 'KICK_USER'], baseActions: ['CREATE_MESSAGE', 'CREATE_REACTION'] },
    });
  });

  it('sends the actions the editor opened with, not the ones a reload brought', async () => {
    const { user, queryClient } = renderAt('/community/c-1/settings/roles');
    await user.click(await screen.findByRole('button', { name: 'Edit Event host' }));
    const sheet = await screen.findByRole('dialog', { name: 'Edit Event host' });
    await user.click(within(sheet).getByRole('switch', { name: 'Kick users' }));
    roles = roles.map((r) => (r.id === HOST.id ? { ...r, actions: [...r.actions, 'BAN_USER'] } : r));
    await queryClient.invalidateQueries();
    await waitFor(() => expect(queryClient.isFetching()).toBe(0));
    await user.click(within(sheet).getByRole('button', { name: 'Save changes' }));
    await waitFor(() =>
      expect(requests).toContainEqual({
        method: 'PUT',
        path: 'roles/r-host',
        body: { actions: ['CREATE_MESSAGE', 'CREATE_REACTION', 'KICK_USER'], baseActions: ['CREATE_MESSAGE', 'CREATE_REACTION'] },
      }),
    );
  });

  it('a refused rename keeps the editor open with the server’s reason; a failed delete keeps its question open', async () => {
    failPut = true;
    const { user } = renderAt('/community/c-1/settings/roles');
    await user.click(await screen.findByRole('button', { name: 'Edit Event host' }));
    const sheet = await screen.findByRole('dialog', { name: 'Edit Event host' });
    await user.clear(within(sheet).getByRole('textbox', { name: /Role name/ }));
    await user.type(within(sheet).getByRole('textbox', { name: /Role name/ }), 'Game night');
    await user.click(within(sheet).getByRole('button', { name: 'Save changes' }));
    expect(await within(sheet).findByText('You can only manage roles below your highest role')).toBeInTheDocument();
    expect(screen.getByRole('dialog', { name: 'Edit Event host' })).toBeInTheDocument();
    await user.click(within(sheet).getByRole('button', { name: 'Cancel' }));

    failDelete = true;
    await user.click(await screen.findByRole('button', { name: 'Delete Event host' }));
    const dialog = await screen.findByRole('dialog', { name: 'Delete Event host?' });
    await user.click(within(dialog).getByRole('button', { name: 'Delete role' }));
    expect(await within(dialog).findByText("Couldn't delete the role. Try again.")).toBeInTheDocument();
    expect(screen.getByRole('dialog', { name: 'Delete Event host?' })).toBeInTheDocument();
  });

  it('moves a role one place, leaving Member last and the server’s reorder list Member-free', async () => {
    const { user } = renderAt('/community/c-1/settings/roles');
    await user.click(await screen.findByRole('button', { name: 'Move Moderator down' }));
    await waitFor(() =>
      expect(requests).toContainEqual({ method: 'PATCH', path: 'roles/reorder', body: { roleIds: ['r-admin', 'r-host', 'r-mod'] } }),
    );
  });

  it('deletes a custom role only after the question; defaults have no Delete', async () => {
    const { user } = renderAt('/community/c-1/settings/roles');
    await user.click(await screen.findByRole('button', { name: 'Delete Event host' }));
    const dialog = await screen.findByRole('dialog', { name: 'Delete Event host?' });
    expect(dialog).toHaveTextContent("Anyone who has it loses its permissions. This can't be undone.");
    await user.click(within(dialog).getByRole('button', { name: 'Delete role' }));
    await waitFor(() => expect(requests).toContainEqual({ method: 'DELETE', path: 'roles/r-host', body: undefined }));
    await waitFor(() => expect(screen.queryByText('Event host')).toBeNull());
  });

  it('resets the default roles only after the question', async () => {
    const { user } = renderAt('/community/c-1/settings/roles');
    await user.click(await screen.findByRole('button', { name: 'Reset defaults' }));
    const dialog = await screen.findByRole('dialog', { name: 'Reset default roles?' });
    await user.click(within(dialog).getByRole('button', { name: 'Reset defaults' }));
    await waitFor(() => expect(requests).toContainEqual({ method: 'POST', path: 'roles/reset-defaults', body: undefined }));
    expect(await screen.findByText('Default roles reset')).toBeInTheDocument();
  });

  it('gates the list on READ_ROLE and each control on its action', async () => {
    communityActions = ['UPDATE_ROLE'];
    const { unmount } = renderAt('/community/c-1/settings/roles');
    expect(await screen.findByText("You don't have permission to view roles in this community.")).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Reset defaults' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Create role' })).toBeNull();
    unmount();
    communityActions = ['READ_ROLE', 'CREATE_ROLE'];
    renderAt('/community/c-1/settings/roles');
    await screen.findByRole('list', { name: 'Roles' });
    expect(screen.getByRole('button', { name: 'Create role' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Reset defaults' })).toBeNull();
    expect(screen.queryByRole('button', { name: /^Edit / })).toBeNull();
    expect(screen.queryByRole('button', { name: /^Delete / })).toBeNull();
    expect(screen.queryByRole('button', { name: /^Move / })).toBeNull();
  });

  it('adds and removes a role’s people when the user may assign it', async () => {
    const { user } = renderAt('/community/c-1/settings/roles');
    await user.click(await screen.findByRole('button', { name: 'Edit Event host' }));
    const sheet = await screen.findByRole('dialog', { name: 'Edit Event host' });
    await user.click(await within(sheet).findByRole('button', { name: 'Remove Zoë from Event host' }));
    await waitFor(() =>
      expect(requests).toContainEqual({ method: 'DELETE', path: 'roles/users/u-zoe/r-host', body: undefined }),
    );
    await user.type(within(sheet).getByRole('searchbox', { name: 'Search members to add' }), 'samira');
    await user.click(await within(sheet).findByRole('button', { name: 'Add' }));
    await waitFor(() => expect(requests).toContainEqual({ method: 'POST', path: 'roles/assign', body: { userId: 'u-samira', roleId: 'r-host' } }));
  });

  it('on a phone a role’s controls are one menu', async () => {
    mockViewport(WIDTH.phone);
    const { user } = renderAt('/community/c-1/settings/roles');
    await user.click(await screen.findByRole('button', { name: 'More for Event host' }));
    const menu = await screen.findByRole('menu', { name: 'More for Event host' });
    expect(within(menu).getAllByRole('menuitem').map((item) => item.textContent)).toEqual(['Move up', 'Move down', 'Edit role', 'Delete role']);
    await user.click(within(menu).getByRole('menuitem', { name: 'Delete role' }));
    expect(await screen.findByRole('dialog', { name: 'Delete Event host?' })).toBeInTheDocument();
  });
});

describe('Role colour and grouping', () => {
  const styled = (entry: typeof HOST, colour: string | null, hoist: boolean) => ({ ...entry, colour, hoist });
  const PUT = 'roles/r-host';
  const withStyles = () => {
    roles = [styled(ADMIN, null, true), styled(MOD, null, true), styled(HOST, null, false), styled(MEMBER, null, false)];
  };
  const openRole = async (name: string) => {
    const view = renderAt('/community/c-1/settings/roles');
    await view.user.click(await screen.findByRole('button', { name: `Edit ${name}` }));
    const sheet = await screen.findByRole('dialog', { name: `Edit ${name}` });
    return { ...view, sheet };
  };
  const hexField = (sheet: HTMLElement) => within(sheet).getByRole('textbox', { name: 'Name colour (hex)' });
  const groupSwitch = (sheet: HTMLElement) => within(sheet).getByRole('switch', { name: 'Show members separately in the member list' });
  const save = (sheet: HTMLElement) => within(sheet).getByRole('button', { name: 'Save changes' });
  const lastPut = () => requests.filter((r) => r.method === 'PUT').slice(-1)[0]?.body;
  const UNCHANGED = { actions: HOST.actions, baseActions: HOST.actions };

  beforeEach(withStyles);

  it('sends only what changed, with what it started from', async () => {
    const { user, sheet } = await openRole('Event host');
    expect(within(sheet).getByRole('radio', { name: 'No colour' })).toBeChecked();
    expect(within(sheet).getByRole('group', { name: 'Name preview' })).toHaveTextContent('Dark themeEvent hostLight themeEvent host');
    await user.click(within(sheet).getByRole('radio', { name: 'Blue' }));
    await user.click(save(sheet));
    await waitFor(() => expect(requests.map((r) => r.path)).toContain(PUT));
    expect(lastPut()).toEqual({ ...UNCHANGED, colour: '#6fb1f5', baseColour: null });
  });

  it('sends neither when neither changed, and grouping alone when only that did', async () => {
    const { user, sheet } = await openRole('Event host');
    await user.click(groupSwitch(sheet));
    await user.click(save(sheet));
    await waitFor(() => expect(requests.map((r) => r.path)).toContain(PUT));
    expect(lastPut()).toEqual({ ...UNCHANGED, hoist: true, baseHoist: false });
    requests = [];
    await user.click(await screen.findByRole('button', { name: 'Edit Moderator' }));
    await user.click(save(await screen.findByRole('dialog', { name: 'Edit Moderator' })));
    await waitFor(() => expect(requests.map((r) => r.path)).toContain('roles/r-mod'));
    expect(lastPut()).toEqual({ actions: MOD.actions, baseActions: MOD.actions });
  });

  it('a typed hex is sent; text that is not a colour holds Save', async () => {
    const { user, sheet } = await openRole('Event host');
    await user.type(hexField(sheet), '#12');
    expect(within(sheet).getByText('Enter a colour like #8e75ff.')).toBeInTheDocument();
    expect(save(sheet)).toBeDisabled();
    await user.clear(hexField(sheet));
    await user.type(hexField(sheet), '#AA00BB');
    await user.click(save(sheet));
    await waitFor(() => expect(requests.map((r) => r.path)).toContain(PUT));
    expect(lastPut()).toEqual({ ...UNCHANGED, colour: '#aa00bb', baseColour: null });
  });

  it('No colour clears it', async () => {
    roles = roles.map((r) => (r.id === HOST.id ? styled(HOST, '#6fb1f5', false) : r));
    const { user, sheet } = await openRole('Event host');
    expect(within(sheet).getByRole('radio', { name: 'Blue' })).toBeChecked();
    await user.click(within(sheet).getByRole('radio', { name: 'No colour' }));
    expect(hexField(sheet)).toHaveValue('');
    await user.click(save(sheet));
    await waitFor(() => expect(requests.map((r) => r.path)).toContain(PUT));
    expect(lastPut()).toEqual({ ...UNCHANGED, colour: null, baseColour: '#6fb1f5' });
  });

  it('creates a role with a colour and grouping', async () => {
    const { user } = renderAt('/community/c-1/settings/roles');
    await user.click(await screen.findByRole('button', { name: 'Create role' }));
    const sheet = await screen.findByRole('dialog', { name: 'Create role' });
    await user.type(within(sheet).getByRole('textbox', { name: /Role name/ }), 'Night');
    await user.click(within(sheet).getByRole('switch', { name: 'Ban users' }));
    await user.click(within(sheet).getByRole('radio', { name: 'Pink' }));
    await user.click(groupSwitch(sheet));
    await user.click(within(sheet).getByRole('button', { name: 'Create role' }));
    await waitFor(() =>
      expect(requests).toContainEqual({ method: 'POST', path: 'roles', body: { name: 'Night', actions: ['BAN_USER'], colour: '#ff8fb8', hoist: true } }),
    );
  });

  /** The server refuses the first save because `theirs` got there first. */
  const conflictOnce = (theirs: { colour: string | null; hoist: boolean }) => {
    let refused = false;
    server.use(
      http.put(`${API}/roles/community/c-1/:roleId`, async ({ request }) => {
        await record(request, PUT);
        if (refused) return HttpResponse.json({ ...styled(HOST, theirs.colour, theirs.hoist), ...(requests[requests.length - 1].body as object) });
        refused = true;
        roles = roles.map((r) => (r.id === HOST.id ? { ...r, ...theirs } : r));
        return HttpResponse.json({ statusCode: 409, message: 'The role changed, reload and try again' }, { status: 409 });
      }),
    );
  };

  it('a 409 keeps the draft, takes what the user did not change, and saving again replaces theirs', async () => {
    conflictOnce({ colour: '#ffa366', hoist: true });
    const { user, sheet } = await openRole('Event host');
    await user.click(within(sheet).getByRole('switch', { name: 'Kick users' }));
    await user.click(within(sheet).getByRole('radio', { name: 'Blue' }));
    await user.click(save(sheet));
    expect(await within(sheet).findByText(/Saving again replaces their change with yours/)).toBeInTheDocument();
    expect(within(sheet).getByText('Now saved: #ffa366, shown separately.')).toBeInTheDocument();
    expect(within(sheet).getByRole('radio', { name: 'Blue' })).toBeChecked();
    expect(within(sheet).getByRole('switch', { name: 'Kick users' })).toBeChecked();
    expect(groupSwitch(sheet)).toBeChecked();
    await user.click(save(sheet));
    await waitFor(() => expect(requests.filter((r) => r.method === 'PUT')).toHaveLength(2));
    expect(lastPut()).toEqual({
      actions: [...HOST.actions, 'KICK_USER'],
      baseActions: HOST.actions,
      colour: '#6fb1f5',
      baseColour: '#ffa366',
    });
  });

  it('Use theirs takes what is saved, and saving then sends no colour', async () => {
    conflictOnce({ colour: '#ffa366', hoist: false });
    const { user, sheet } = await openRole('Event host');
    await user.click(within(sheet).getByRole('radio', { name: 'Blue' }));
    await user.click(save(sheet));
    await user.click(await within(sheet).findByRole('button', { name: 'Use theirs' }));
    expect(within(sheet).getByRole('radio', { name: 'Orange' })).toBeChecked();
    expect(within(sheet).queryByText(/Saving again replaces/)).toBeNull();
    await user.click(save(sheet));
    await waitFor(() => expect(requests.filter((r) => r.method === 'PUT')).toHaveLength(2));
    expect(lastPut()).toEqual(UNCHANGED);
  });

  it('a 409 about something else shows the server’s words', async () => {
    server.use(
      http.put(`${API}/roles/community/c-1/:roleId`, () =>
        HttpResponse.json({ statusCode: 409, message: 'Role with name "Moderator" already exists in this community' }, { status: 409 }),
      ),
    );
    const { user, sheet } = await openRole('Event host');
    await user.click(within(sheet).getByRole('radio', { name: 'Blue' }));
    await user.click(save(sheet));
    expect(await within(sheet).findByText('A role with that name already exists. Pick another name.')).toBeInTheDocument();
    expect(within(sheet).queryByRole('button', { name: 'Use theirs' })).toBeNull();
  });

  it('the Member role has neither', async () => {
    const { sheet } = await openRole('Member');
    expect(within(sheet).queryByRole('group', { name: 'Name colour' })).toBeNull();
    expect(within(sheet).queryByRole('switch', { name: /Show members separately/ })).toBeNull();
  });

  it('an older server without the fields shows neither and is sent neither', async () => {
    roles = [ADMIN, MOD, HOST, MEMBER];
    const { user, sheet } = await openRole('Event host');
    expect(within(sheet).queryByRole('group', { name: 'Name colour' })).toBeNull();
    expect(within(sheet).queryByRole('switch', { name: /Show members separately/ })).toBeNull();
    await user.click(save(sheet));
    await waitFor(() => expect(requests.map((r) => r.path)).toContain(PUT));
    expect(lastPut()).toEqual(UNCHANGED);
  });

  it('the list marks a coloured role with a dot in its colour', async () => {
    roles = roles.map((r) => (r.id === HOST.id ? styled(HOST, '#6fb1f5', false) : r));
    renderAt('/community/c-1/settings/roles');
    await screen.findByRole('list', { name: 'Roles' });
    expect(roleRows()[2].querySelector('[data-colour-dot]')).not.toBeNull();
    expect(roleRows()[1].querySelector('[data-colour-dot]')).toBeNull();
  });
});
