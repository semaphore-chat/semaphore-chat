/**
 * Community settings > Mention groups (#848 C4, M2), with the real SettingsFrame and MSW: `@group` with its member
 * count, creating one from a searched member list, editing its name and members, delete behind a confirm, the name
 * rules, and what a manager who may only edit sees.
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
const PEOPLE = {
  me: user('u-me', 'alexk', 'Alex Kim'),
  samira: user('u-samira', 'samira', 'Samira'),
  dropbear: user('u-dropbear', 'dropbear'),
};
const member = (key: keyof typeof PEOPLE) => ({
  id: `m-${PEOPLE[key].id}`,
  userId: PEOPLE[key].id,
  communityId: 'c-1',
  joinedAt: AT,
  user: PEOPLE[key],
  roles: [],
});

type Group = { id: string; name: string; communityId: string; memberCount: number };
const group = (id: string, name: string, memberCount: number): Group => ({ id, name, communityId: 'c-1', memberCount });

let requests: { method: string; path: string; body?: unknown }[];
let groups: Group[];
let groupMembers: Record<string, string[]>;
let communityActions: string[];
let conflict: boolean;

const record = async (request: Request, path: string) => {
  const text = await request.text();
  requests.push({ method: request.method, path, body: text ? JSON.parse(text) : undefined });
};

beforeEach(() => {
  requests = [];
  groups = [group('g-designers', 'designers', 2), group('g-mods', 'mods', 1)];
  groupMembers = { 'g-designers': ['u-samira', 'u-dropbear'], 'g-mods': ['u-me'] };
  communityActions = [
    'READ_ALIAS_GROUP',
    'CREATE_ALIAS_GROUP',
    'UPDATE_ALIAS_GROUP',
    'UPDATE_ALIAS_GROUP_MEMBER',
    'DELETE_ALIAS_GROUP',
  ];
  conflict = false;
  forgetRouteMemory();
  forgetSettingsReturn();
  mockViewport(WIDTH.wide);
  const detail = (groupId: string) => ({
    ...(groups.find((entry) => entry.id === groupId) ?? group(groupId, groupId, 0)),
    createdAt: AT,
    members: (groupMembers[groupId] ?? []).map((userId) => {
      const person = Object.values(PEOPLE).find((entry) => entry.id === userId)!;
      return { id: userId, username: person.username, displayName: person.displayName, avatarUrl: null };
    }),
  });
  server.use(
    http.get(`${API}/users/profile`, () => HttpResponse.json({ id: 'u-me', username: 'alexk', role: 'USER' })),
    http.get(`${API}/roles/my/community/:id`, () =>
      HttpResponse.json({ userId: 'u-me', resourceId: 'c-1', resourceType: 'COMMUNITY', roles: [{ id: 'r-1', name: 'Role', actions: communityActions }] }),
    ),
    http.get(`${API}/roles/my/instance`, () => HttpResponse.json({ userId: 'u-me', resourceId: null, resourceType: 'INSTANCE', roles: [] })),
    http.get(`${API}/community/c-1`, () => HttpResponse.json({ id: 'c-1', name: 'Couch Co-op', description: null, avatar: null, banner: null, createdAt: AT })),
    http.get(`${API}/membership/community/c-1`, () =>
      HttpResponse.json({ members: [member('me'), member('samira'), member('dropbear')] }),
    ),
    http.get(`${API}/alias-groups/community/c-1`, () => HttpResponse.json(groups)),
    http.post(`${API}/alias-groups/community/c-1`, async ({ request }) => {
      await record(request, 'alias-groups');
      if (conflict) return HttpResponse.json({ statusCode: 409, message: 'Alias group already exists' }, { status: 409 });
      const body = requests[requests.length - 1].body as { name: string; memberIds: string[] };
      const created = group(`g-${body.name}`, body.name, body.memberIds.length);
      groups = [...groups, created];
      groupMembers[created.id] = body.memberIds;
      return HttpResponse.json(detail(created.id), { status: 201 });
    }),
    http.get(`${API}/alias-groups/:groupId`, ({ params }) => HttpResponse.json(detail(String(params.groupId)))),
    http.put(`${API}/alias-groups/:groupId`, async ({ request, params }) => {
      await record(request, `alias-groups/${String(params.groupId)}`);
      const body = requests[requests.length - 1].body as { name: string };
      groups = groups.map((entry) => (entry.id === params.groupId ? { ...entry, name: body.name } : entry));
      return HttpResponse.json(detail(String(params.groupId)));
    }),
    http.put(`${API}/alias-groups/:groupId/members`, async ({ request, params }) => {
      await record(request, `alias-groups/${String(params.groupId)}/members`);
      const body = requests[requests.length - 1].body as { memberIds: string[] };
      groupMembers[String(params.groupId)] = body.memberIds;
      groups = groups.map((entry) => (entry.id === params.groupId ? { ...entry, memberCount: body.memberIds.length } : entry));
      return HttpResponse.json(detail(String(params.groupId)));
    }),
    http.delete(`${API}/alias-groups/:groupId`, async ({ request, params }) => {
      await record(request, `alias-groups/${String(params.groupId)}`);
      groups = groups.filter((entry) => entry.id !== params.groupId);
      return new HttpResponse(null, { status: 204 });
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

describe('Mention groups', () => {
  it('lists the groups with their mention and member count', async () => {
    renderAt('/community/c-1/settings/mention-groups');
    expect(await screen.findByRole('heading', { name: 'Mention groups', level: 2 })).toBeInTheDocument();
    const list = await screen.findByRole('list', { name: 'Mention groups' });
    const rows = within(list).getAllByRole('listitem');
    expect(rows[0]).toHaveTextContent('@designers');
    expect(rows[0]).toHaveTextContent('2 members');
    expect(rows[1]).toHaveTextContent('@mods');
    expect(rows[1]).toHaveTextContent('1 member');
  });

  it('creates a group with searched members', async () => {
    const { user } = renderAt('/community/c-1/settings/mention-groups');
    await user.click(await screen.findByRole('button', { name: 'Create group' }));
    const sheet = await screen.findByRole('dialog', { name: 'Create mention group' });
    await user.type(within(sheet).getByRole('textbox', { name: 'Group name' }), 'Designers');
    await user.type(within(sheet).getByRole('searchbox', { name: 'Search members' }), 'sam');
    expect(within(sheet).queryByRole('checkbox', { name: /dropbear/ })).toBeNull();
    await user.click(within(sheet).getByRole('checkbox', { name: /Samira/ }));
    expect(within(sheet).getByText('1 member picked')).toBeInTheDocument();
    await user.click(within(sheet).getByRole('button', { name: 'Create group' }));
    await waitFor(() =>
      expect(requests).toEqual([{ method: 'POST', path: 'alias-groups', body: { name: 'Designers', memberIds: ['u-samira'] } }]),
    );
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Create mention group' })).toBeNull());
    expect(screen.getByRole('list', { name: 'Mention groups' })).toHaveTextContent('@Designers');
  });

  it('edits a name and its members, sending each change', async () => {
    const { user } = renderAt('/community/c-1/settings/mention-groups');
    await user.click(await screen.findByRole('button', { name: 'Edit @designers' }));
    const sheet = await screen.findByRole('dialog', { name: 'Edit @designers' });
    const name = within(sheet).getByRole('textbox', { name: 'Group name' });
    expect(name).toHaveValue('designers');
    expect(await within(sheet).findByRole('checkbox', { name: /Samira/ })).toBeChecked();
    await user.clear(name);
    await user.type(name, 'artists');
    await user.click(within(sheet).getByRole('checkbox', { name: /dropbear/ }));
    await user.click(within(sheet).getByRole('button', { name: 'Save changes' }));
    await waitFor(() =>
      expect(requests).toEqual([
        { method: 'PUT', path: 'alias-groups/g-designers', body: { name: 'artists' } },
        { method: 'PUT', path: 'alias-groups/g-designers/members', body: { memberIds: ['u-samira'] } },
      ]),
    );
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Edit @designers' })).toBeNull());
    expect(screen.getByRole('list', { name: 'Mention groups' })).toHaveTextContent('@artists');
  });

  it('a rename sends only the name, not the member list', async () => {
    const { user } = renderAt('/community/c-1/settings/mention-groups');
    await user.click(await screen.findByRole('button', { name: 'Edit @designers' }));
    const sheet = await screen.findByRole('dialog', { name: 'Edit @designers' });
    const name = within(sheet).getByRole('textbox', { name: 'Group name' });
    expect(await within(sheet).findByRole('checkbox', { name: /Samira/ })).toBeChecked();
    await user.clear(name);
    await user.type(name, 'artists');
    await user.click(within(sheet).getByRole('button', { name: 'Save changes' }));
    await waitFor(() =>
      expect(requests).toEqual([{ method: 'PUT', path: 'alias-groups/g-designers', body: { name: 'artists' } }]),
    );
  });

  it('UPDATE_ALIAS_GROUP alone renames but leaves the members read-only', async () => {
    communityActions = ['READ_ALIAS_GROUP', 'UPDATE_ALIAS_GROUP'];
    const { user } = renderAt('/community/c-1/settings/mention-groups');
    await user.click(await screen.findByRole('button', { name: 'Edit @designers' }));
    const sheet = await screen.findByRole('dialog', { name: 'Edit @designers' });
    expect(await within(sheet).findByRole('checkbox', { name: /Samira/ })).toBeDisabled();
    expect(within(sheet).getByRole('checkbox', { name: /dropbear/ })).toBeDisabled();
    const name = within(sheet).getByRole('textbox', { name: 'Group name' });
    expect(name).toBeEnabled();
    await user.clear(name);
    await user.type(name, 'artists');
    await user.click(within(sheet).getByRole('button', { name: 'Save changes' }));
    await waitFor(() =>
      expect(requests).toEqual([{ method: 'PUT', path: 'alias-groups/g-designers', body: { name: 'artists' } }]),
    );
  });

  it('UPDATE_ALIAS_GROUP_MEMBER alone edits the members but leaves the name read-only', async () => {
    communityActions = ['READ_ALIAS_GROUP', 'UPDATE_ALIAS_GROUP_MEMBER'];
    const { user } = renderAt('/community/c-1/settings/mention-groups');
    await user.click(await screen.findByRole('button', { name: 'Edit @designers' }));
    const sheet = await screen.findByRole('dialog', { name: 'Edit @designers' });
    expect(within(sheet).getByRole('textbox', { name: 'Group name' })).toBeDisabled();
    const samira = await within(sheet).findByRole('checkbox', { name: /Samira/ });
    expect(samira).toBeChecked();
    await user.click(samira);
    await user.click(within(sheet).getByRole('button', { name: 'Save changes' }));
    await waitFor(() =>
      expect(requests).toEqual([
        { method: 'PUT', path: 'alias-groups/g-designers/members', body: { memberIds: ['u-dropbear'] } },
      ]),
    );
  });

  it('checks the group name before saving', async () => {
    const { user } = renderAt('/community/c-1/settings/mention-groups');
    await user.click(await screen.findByRole('button', { name: 'Create group' }));
    const sheet = await screen.findByRole('dialog', { name: 'Create mention group' });
    await user.click(within(sheet).getByRole('button', { name: 'Create group' }));
    expect(within(sheet).getByRole('alert')).toHaveTextContent('Enter a name for the group.');
    await user.type(within(sheet).getByRole('textbox', { name: 'Group name' }), 'bad name!');
    expect(within(sheet).getByText('Use letters, numbers, hyphens and underscores only.')).toBeInTheDocument();
    expect(requests).toEqual([]);
  });

  it("says when a group's name is taken", async () => {
    conflict = true;
    const { user } = renderAt('/community/c-1/settings/mention-groups');
    await user.click(await screen.findByRole('button', { name: 'Create group' }));
    const sheet = await screen.findByRole('dialog', { name: 'Create mention group' });
    await user.type(within(sheet).getByRole('textbox', { name: 'Group name' }), 'designers');
    await user.click(within(sheet).getByRole('button', { name: 'Create group' }));
    expect(await within(sheet).findByText('A group with that name already exists. Pick another name.')).toBeInTheDocument();
  });

  it('Delete asks first and removes the group', async () => {
    const { user } = renderAt('/community/c-1/settings/mention-groups');
    await user.click(await screen.findByRole('button', { name: 'Delete @mods' }));
    const dialog = await screen.findByRole('dialog', { name: 'Delete @mods?' });
    await user.click(within(dialog).getByRole('button', { name: 'Delete group' }));
    await waitFor(() => expect(requests).toEqual([{ method: 'DELETE', path: 'alias-groups/g-mods', body: undefined }]));
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Delete @mods' })).toBeNull());
  });

  it('a manager who may only edit sees no Create or Delete', async () => {
    communityActions = ['READ_ALIAS_GROUP', 'UPDATE_ALIAS_GROUP'];
    renderAt('/community/c-1/settings/mention-groups');
    expect(await screen.findByRole('button', { name: 'Edit @designers' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Create group' })).toBeNull();
    expect(screen.queryByRole('button', { name: /^Delete @/ })).toBeNull();
  });

  it('without READ_ALIAS_GROUP the list says so, and an empty or failing list says so', async () => {
    communityActions = ['CREATE_ALIAS_GROUP'];
    const first = renderAt('/community/c-1/settings/mention-groups');
    expect(await screen.findByText(/don't have permission to see/)).toBeInTheDocument();
    first.unmount();

    communityActions = ['READ_ALIAS_GROUP', 'CREATE_ALIAS_GROUP'];
    groups = [];
    const second = renderAt('/community/c-1/settings/mention-groups');
    expect(await screen.findByText(/No mention groups yet/)).toBeInTheDocument();
    second.unmount();

    server.use(http.get(`${API}/alias-groups/community/c-1`, () => HttpResponse.json({ message: 'Server error' }, { status: 500 })));
    renderAt('/community/c-1/settings/mention-groups');
    expect(await screen.findByText("Couldn't load the mention groups.")).toBeInTheDocument();
  });
});
