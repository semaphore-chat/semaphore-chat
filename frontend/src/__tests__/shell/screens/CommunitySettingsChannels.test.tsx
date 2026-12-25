/**
 * Community settings > Channels and Private channels, and the channel editor (#848 C4, U3a part 2), with the real
 * SettingsFrame and the server through MSW: the list and its row actions per permission, move, delete, create (with
 * its validation and the server's 409), the editor's rename, privacy, preset and webhooks, a retry after a failed
 * preset, the phone's row menu, and a private channel's members (remove, add from the sheet).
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
const mocks = vi.hoisted(() => ({ copy: vi.fn() }));
vi.mock('../../../utils/clipboard', () => ({ copyToClipboard: mocks.copy }));

const API = 'http://localhost:3000/api';
const ME = 'u-me';
const AT = '2026-01-01T00:00:00.000Z';

const channel = (id: string, name: string, type: 'TEXT' | 'VOICE', position: number, isPrivate = false) => ({
  id,
  name,
  communityId: 'c-1',
  type,
  isPrivate,
  createdAt: AT,
  position,
  slowmodeSeconds: 0,
  preset: 'NORMAL',
});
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

const ROLES = [
  { id: 'r-admin', name: 'Admin', position: 1, isDefault: false, createdAt: AT, actions: ['MANAGE_CHANNEL_PERMISSIONS', 'CREATE_MESSAGE', 'ATTACH_FILES', 'CREATE_REACTION'] },
  { id: 'r-mod', name: 'Moderator', position: 5, isDefault: false, createdAt: AT, actions: ['MANAGE_CHANNEL_PERMISSIONS', 'CREATE_MESSAGE'] },
  { id: 'r-member', name: 'Member', position: 100, isDefault: true, createdAt: AT, actions: ['CREATE_MESSAGE', 'ATTACH_FILES', 'CREATE_REACTION'] },
];

let requests: { method: string; path: string; body?: unknown }[];
let communityActions: string[];
let channels: ReturnType<typeof channel>[];
let members: Record<string, string[]>;
let managePermissions: boolean;
let failPut: boolean;
let createStatus: number;

const record = async (request: Request, path: string) => {
  const text = request.method === 'GET' || request.method === 'DELETE' ? '' : await request.text();
  requests.push({ method: request.method, path, body: text ? JSON.parse(text) : undefined });
};
const PEOPLE: Record<string, ReturnType<typeof user>> = {
  [ME]: user(ME, 'alexk'),
  'u-samira': user('u-samira', 'samira', 'Samira'),
  'u-dropbear': user('u-dropbear', 'dropbear'),
  'u-zoe': user('u-zoe', 'zoe', 'Zoë'),
};

beforeEach(() => {
  requests = [];
  communityActions = ['CREATE_CHANNEL', 'UPDATE_CHANNEL', 'DELETE_CHANNEL', 'CREATE_MEMBER', 'DELETE_MEMBER', 'MANAGE_WEBHOOKS', 'MANAGE_CHANNEL_PERMISSIONS', 'CREATE_MESSAGE', 'ATTACH_FILES', 'CREATE_REACTION'];
  channels = [
    channel('ch-general', 'general', 'TEXT', 0),
    channel('ch-clips', 'clips', 'TEXT', 1),
    channel('ch-mods', 'mod-room', 'TEXT', 2, true),
    channel('vc-squad', 'Squad Up', 'VOICE', 0),
    channel('vc-staff', 'Staff huddle', 'VOICE', 1, true),
  ];
  members = { 'ch-mods': [ME, 'u-samira'], 'vc-staff': [ME] };
  managePermissions = true;
  failPut = false;
  createStatus = 201;
  mocks.copy.mockReset().mockResolvedValue(undefined);
  forgetRouteMemory();
  forgetSettingsReturn();
  mockViewport(WIDTH.wide);
  server.use(
    http.get(`${API}/users/profile`, () => HttpResponse.json({ id: ME, username: 'alexk', role: 'USER' })),
    http.get(`${API}/roles/my/community/:id`, () =>
      HttpResponse.json({ userId: ME, resourceId: 'c-1', resourceType: 'COMMUNITY', roles: [{ ...ROLES[1], actions: communityActions }] }),
    ),
    http.get(`${API}/roles/my/instance`, () => HttpResponse.json({ userId: ME, resourceId: null, resourceType: 'INSTANCE', roles: [] })),
    http.get(`${API}/roles/community/c-1`, () => HttpResponse.json({ communityId: 'c-1', roles: ROLES })),
    http.get(`${API}/community/c-1`, () => HttpResponse.json({ id: 'c-1', name: 'Couch Co-op', description: null, avatar: null, banner: null, createdAt: AT })),
    http.get(`${API}/channels/community/c-1`, () => HttpResponse.json(channels)),
    http.get(`${API}/channels/community/c-1/permissions/me`, () =>
      HttpResponse.json({
        communityId: 'c-1',
        channels: channels.map((c) => ({
          channelId: c.id,
          view: true, post: true, attach: true, react: true, threadReply: true, connect: true, speak: true, video: true, share: true,
          managePermissions, pin: true, deleteAny: true, seeRemoved: true, timedOutUntil: null, postingRoleNames: [],
        })),
      }),
    ),
    http.post(`${API}/channels`, async ({ request }) => {
      await record(request, 'channels');
      if (createStatus !== 201) return HttpResponse.json({ statusCode: createStatus, message: 'nope' }, { status: createStatus });
      const body = requests[requests.length - 1].body as { name: string; type: 'TEXT' | 'VOICE'; isPrivate: boolean };
      const created = { ...channel('ch-new', body.name, body.type, 9, body.isPrivate) };
      channels = [...channels, created];
      return HttpResponse.json(created, { status: 201 });
    }),
    http.patch(`${API}/channels/:id`, async ({ request, params }) => {
      await record(request, `channels/${String(params.id)}`);
      const body = requests[requests.length - 1].body as object;
      channels = channels.map((c) => (c.id === params.id ? { ...c, ...body } : c));
      return HttpResponse.json(channels.find((c) => c.id === params.id));
    }),
    http.delete(`${API}/channels/:id`, async ({ request, params }) => {
      await record(request, `channels/${String(params.id)}`);
      channels = channels.filter((c) => c.id !== params.id);
      return HttpResponse.json({});
    }),
    http.post(`${API}/channels/:id/move-up`, async ({ request, params }) => {
      await record(request, `channels/${String(params.id)}/move-up`);
      return HttpResponse.json(channels);
    }),
    http.post(`${API}/channels/:id/move-down`, async ({ request, params }) => {
      await record(request, `channels/${String(params.id)}/move-down`);
      return HttpResponse.json(channels);
    }),
    http.get(`${API}/channels/:id/overwrites`, ({ params }) => HttpResponse.json({ channelId: params.id, preset: 'NORMAL', overwrites: [], overridableActions: ['READ_CHANNEL', 'CREATE_MESSAGE'] })),
    http.put(`${API}/channels/:id/overwrites`, async ({ request, params }) => {
      await record(request, `channels/${String(params.id)}/overwrites`);
      if (failPut) return HttpResponse.json({ statusCode: 500, message: 'nope' }, { status: 500 });
      return HttpResponse.json({ channelId: params.id, preset: 'READ_ONLY', overwrites: [] });
    }),
    http.get(`${API}/channels/:channelId/webhooks`, () => HttpResponse.json([{ id: 'w-1', name: 'CI bot', channelId: 'ch-general', avatarUrl: null, createdAt: AT }])),
    http.post(`${API}/channels/:channelId/webhooks`, async ({ request }) => {
      await record(request, 'webhooks');
      return HttpResponse.json({ id: 'w-2', name: 'Feed', channelId: 'ch-general', avatarUrl: null, createdAt: AT, url: 'https://chat.example/api/webhooks/w-2/secret' }, { status: 201 });
    }),
    http.delete(`${API}/channels/:channelId/webhooks/:webhookId`, async ({ request, params }) => {
      await record(request, `webhooks/${String(params.webhookId)}`);
      return new HttpResponse(null, { status: 204 });
    }),
    http.get(`${API}/channel-membership/channel/:channelId`, ({ params }) =>
      HttpResponse.json(
        (members[String(params.channelId)] ?? []).map((userId) => ({ id: `cm-${userId}`, userId, channelId: params.channelId, joinedAt: AT, user: PEOPLE[userId] })),
      ),
    ),
    http.post(`${API}/channel-membership`, async ({ request }) => {
      await record(request, 'channel-membership');
      const body = requests[requests.length - 1].body as { channelId: string; userId: string };
      members[body.channelId] = [...(members[body.channelId] ?? []), body.userId];
      return HttpResponse.json({ id: 'cm-new', ...body, joinedAt: AT }, { status: 201 });
    }),
    http.delete(`${API}/channel-membership/channel/:channelId/user/:userId`, async ({ request, params }) => {
      await record(request, `channel-membership/${String(params.channelId)}/${String(params.userId)}`);
      members[String(params.channelId)] = (members[String(params.channelId)] ?? []).filter((id) => id !== params.userId);
      return new HttpResponse(null, { status: 204 });
    }),
    http.get(`${API}/membership/community/c-1`, () =>
      HttpResponse.json({
        members: Object.values(PEOPLE).map((person) => ({ id: `m-${person.id}`, userId: person.id, communityId: 'c-1', joinedAt: AT, user: person })),
      }),
    ),
  );
});

function Where(): React.JSX.Element {
  const { pathname } = useLocation();
  return <p data-testid="where">{pathname}</p>;
}

function Settings({ section }: { section: boolean }): React.JSX.Element {
  const params = useParams();
  const { pathname } = useLocation();
  return (
    <SettingsFrame screen={section ? communitySettingsSectionScreen : communitySettingsListScreen} params={params} resetKey={pathname} title={null} />
  );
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

const where = () => screen.getByTestId('where');
const list = (name: string) => screen.getByRole('list', { name });
/** Each row's text (initials, labels and all) contains the expected parts, in order. */
const expectRows = (rows: HTMLElement[], expected: string[][]) => {
  expect(rows).toHaveLength(expected.length);
  rows.forEach((row, i) => expected[i].forEach((part) => expect(row).toHaveTextContent(part)));
};

describe('Channels', () => {
  it('lists text and voice channels in position order, locks on the private ones; the nav has no classic Channels row', async () => {
    channels = [channels[1], channels[0], channels[2], channels[4], channels[3]];
    renderAt('/community/c-1/settings/channels');
    expect(await screen.findByRole('heading', { name: 'Channels', level: 2 })).toBeInTheDocument();
    await screen.findByRole('list', { name: 'Text channels' });
    expectRows(within(list('Text channels')).getAllByRole('listitem'), [['general'], ['clips'], ['mod-room']]);
    expectRows(within(list('Voice channels')).getAllByRole('listitem'), [['Squad Up'], ['Staff huddle, private']]);
    expect(within(list('Text channels')).getByText('mod-room', { exact: false })).toHaveTextContent('mod-room, private');
    const nav = screen.getByRole('navigation', { name: 'Settings sections' });
    expect(within(nav).queryByRole('button', { name: 'Channels, opens the classic settings page' })).toBeNull();
    expect(within(nav).getByRole('button', { name: /^Channels/ })).toHaveAttribute('aria-current');
  });

  it('every row action for an admin; the general channel keeps no Delete', async () => {
    renderAt('/community/c-1/settings/channels');
    await screen.findByRole('button', { name: 'Edit #clips' });
    expect(screen.getByRole('button', { name: 'Move #general up' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Move #mod-room down' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Delete #clips' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Delete #general' })).toBeNull();
    expect(screen.getByRole('button', { name: 'Delete Squad Up' })).toBeInTheDocument();
  });

  it('without DELETE_CHANNEL there is no Delete; with CREATE_CHANNEL alone no row actions at all', async () => {
    communityActions = ['CREATE_CHANNEL', 'UPDATE_CHANNEL'];
    const { unmount } = renderAt('/community/c-1/settings/channels');
    await screen.findByRole('button', { name: 'Edit #clips' });
    expect(screen.queryByRole('button', { name: /^Delete / })).toBeNull();
    unmount();
    communityActions = ['CREATE_CHANNEL'];
    renderAt('/community/c-1/settings/channels');
    await screen.findByRole('list', { name: 'Text channels' });
    expect(screen.getByRole('button', { name: 'Create channel' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /^(Edit|Move|Delete) / })).toBeNull();
  });

  it('Move up and Move down use the server’s move endpoints for the community', async () => {
    const { user } = renderAt('/community/c-1/settings/channels');
    await user.click(await screen.findByRole('button', { name: 'Move #clips up' }));
    await waitFor(() => expect(requests).toContainEqual({ method: 'POST', path: 'channels/ch-clips/move-up', body: { communityId: 'c-1' } }));
    await user.click(screen.getByRole('button', { name: 'Move Squad Up down' }));
    await waitFor(() => expect(requests).toContainEqual({ method: 'POST', path: 'channels/vc-squad/move-down', body: { communityId: 'c-1' } }));
  });

  it('Delete asks first, then deletes', async () => {
    const { user } = renderAt('/community/c-1/settings/channels');
    await user.click(await screen.findByRole('button', { name: 'Delete #clips' }));
    const dialog = await screen.findByRole('dialog', { name: 'Delete #clips?' });
    expect(dialog).toHaveTextContent('Messages in it will be gone for everyone.');
    await user.click(within(dialog).getByRole('button', { name: 'Delete channel' }));
    await waitFor(() => expect(requests).toContainEqual({ method: 'DELETE', path: 'channels/ch-clips', body: undefined }));
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Delete #clips' })).toBeNull());
  });

  it('Create channel: a name is required; it sends it trimmed and as typed, then opens the new channel', async () => {
    const { user } = renderAt('/community/c-1/settings/channels');
    await user.click(await screen.findByRole('button', { name: 'Create channel' }));
    const dialog = await screen.findByRole('dialog', { name: 'Create channel' });
    await user.click(within(dialog).getByRole('button', { name: 'Create channel' }));
    expect(await within(dialog).findByText('Enter a name for the channel.')).toBeInTheDocument();
    expect(requests).toEqual([]);
    await user.type(within(dialog).getByRole('textbox', { name: /Channel name/ }), '  Game Night  ');
    await user.click(within(dialog).getByRole('radio', { name: /Voice/ }));
    await user.click(within(dialog).getByRole('switch', { name: /Private channel/ }));
    await user.click(within(dialog).getByRole('button', { name: 'Create channel' }));
    await waitFor(() =>
      expect(requests).toContainEqual({ method: 'POST', path: 'channels', body: { name: 'Game Night', type: 'VOICE', isPrivate: true, communityId: 'c-1' } }),
    );
    await waitFor(() => expect(where()).toHaveTextContent('/community/c-1/channel/ch-new'));
  });

  it('Create channel with a name already taken says so and stays open', async () => {
    createStatus = 409;
    const { user } = renderAt('/community/c-1/settings/channels');
    await user.click(await screen.findByRole('button', { name: 'Create channel' }));
    const dialog = await screen.findByRole('dialog', { name: 'Create channel' });
    await user.type(within(dialog).getByRole('textbox', { name: /Channel name/ }), 'clips');
    await user.click(within(dialog).getByRole('button', { name: 'Create channel' }));
    expect(await within(dialog).findByText('A channel with that name already exists. Pick another name.')).toBeInTheDocument();
    expect(where()).toHaveTextContent('/community/c-1/settings/channels');
  });

  it('on a phone a row’s actions are one menu', async () => {
    mockViewport(WIDTH.phone);
    const { user } = renderAt('/community/c-1/settings/channels');
    await user.click(await screen.findByRole('button', { name: 'More for #clips' }));
    const menu = await screen.findByRole('menu', { name: 'More for #clips' });
    expect(within(menu).getAllByRole('menuitem').map((item) => item.textContent)).toEqual(['Move up', 'Move down', 'Edit channel', 'Delete channel']);
    await user.click(within(menu).getByRole('menuitem', { name: 'Delete channel' }));
    expect(await screen.findByRole('dialog', { name: 'Delete #clips?' })).toBeInTheDocument();
  });
});

describe('The channel editor', () => {
  it('renames: Save sends only the name, trimmed', async () => {
    const { user } = renderAt('/community/c-1/settings/channels');
    await user.click(await screen.findByRole('button', { name: 'Edit #clips' }));
    const dialog = await screen.findByRole('dialog', { name: 'Edit #clips' });
    const save = within(dialog).getByRole('button', { name: 'Save changes' });
    expect(save).toBeDisabled();
    const name = within(dialog).getByRole('textbox', { name: /Channel name/ });
    await user.clear(name);
    await user.type(name, ' best-clips ');
    await user.click(save);
    await waitFor(() => expect(requests).toContainEqual({ method: 'PATCH', path: 'channels/ch-clips', body: { name: 'best-clips' } }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Edit #clips' })).toBeNull());
    expect(await screen.findByRole('button', { name: 'Edit #best-clips' })).toBeInTheDocument();
  });

  it('an empty name is refused', async () => {
    const { user } = renderAt('/community/c-1/settings/channels');
    await user.click(await screen.findByRole('button', { name: 'Edit #clips' }));
    const dialog = await screen.findByRole('dialog', { name: 'Edit #clips' });
    await user.clear(within(dialog).getByRole('textbox', { name: /Channel name/ }));
    await user.click(within(dialog).getByRole('button', { name: 'Save changes' }));
    expect(await within(dialog).findByText('Enter a name for the channel.')).toBeInTheDocument();
    expect(requests).toEqual([]);
  });

  it('applies a preset and privacy with one Save; a failed preset retries without sending the channel again', async () => {
    failPut = true;
    const { user } = renderAt('/community/c-1/settings/channels');
    await user.click(await screen.findByRole('button', { name: 'Edit #clips' }));
    const dialog = await screen.findByRole('dialog', { name: 'Edit #clips' });
    await user.type(within(dialog).getByRole('textbox', { name: /Channel name/ }), '-2');
    await user.click(within(dialog).getByRole('tab', { name: 'Permissions' }));
    await user.click(await within(dialog).findByRole('radio', { name: /Read-only/ }));
    // Moderator is the user's own rank: kept automatically; Admin above it too. Member is pickable.
    expect(within(dialog).getByText('Admin, kept automatically')).toBeInTheDocument();
    await user.click(within(dialog).getByRole('checkbox', { name: 'Member' }));
    await user.click(within(dialog).getByRole('switch', { name: /Private channel/ }));
    await user.click(within(dialog).getByRole('button', { name: 'Save changes' }));
    expect(await within(dialog).findByText("The channel was saved, but its permissions weren't. Try again.")).toBeInTheDocument();
    expect(requests.filter((r) => r.method === 'PATCH')).toEqual([{ method: 'PATCH', path: 'channels/ch-clips', body: { name: 'clips-2' } }]);
    const put = requests.find((r) => r.method === 'PUT');
    expect(put?.body).toMatchObject({ preset: 'READ_ONLY', isPrivate: true });
    expect((put?.body as { overwrites: { roleId: string | null }[] }).overwrites.map((o) => o.roleId)).toEqual([null, 'r-admin', 'r-mod', 'r-member']);

    failPut = false;
    await user.click(within(dialog).getByRole('button', { name: 'Save changes' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Edit #clips' })).toBeNull());
    expect(requests.filter((r) => r.method === 'PATCH')).toHaveLength(1);
    expect(requests.filter((r) => r.method === 'PUT')).toHaveLength(2);
  });

  it('without the server’s managePermissions there is no Permissions tab; a voice room has no Webhooks', async () => {
    managePermissions = false;
    const { user } = renderAt('/community/c-1/settings/channels');
    await user.click(await screen.findByRole('button', { name: 'Edit #clips' }));
    let dialog = await screen.findByRole('dialog', { name: 'Edit #clips' });
    await within(dialog).findByRole('tab', { name: 'Webhooks' });
    expect(within(dialog).queryByRole('tab', { name: 'Permissions' })).toBeNull();
    await user.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Edit #clips' })).toBeNull());
    await user.click(screen.getByRole('button', { name: 'Edit Squad Up' }));
    dialog = await screen.findByRole('dialog', { name: 'Edit Squad Up' });
    expect(within(dialog).queryByRole('tab')).toBeNull();
  });

  it('Webhooks: create shows the secret URL once, with Copy; delete asks first', async () => {
    const { user } = renderAt('/community/c-1/settings/channels');
    await user.click(await screen.findByRole('button', { name: 'Edit #general' }));
    const dialog = await screen.findByRole('dialog', { name: 'Edit #general' });
    await user.click(within(dialog).getByRole('tab', { name: 'Webhooks' }));
    expect(await within(dialog).findByText('CI bot')).toBeInTheDocument();
    await user.click(within(dialog).getByRole('button', { name: 'Create webhook' }));
    expect(await within(dialog).findByText('Enter a name for the webhook.')).toBeInTheDocument();
    await user.type(within(dialog).getByRole('textbox', { name: 'Webhook name' }), 'Feed');
    await user.click(within(dialog).getByRole('button', { name: 'Create webhook' }));
    expect(await within(dialog).findByText('https://chat.example/api/webhooks/w-2/secret')).toBeInTheDocument();
    expect(requests).toContainEqual({ method: 'POST', path: 'webhooks', body: { name: 'Feed' } });
    await user.click(within(dialog).getByRole('button', { name: 'Copy URL' }));
    expect(mocks.copy).toHaveBeenCalledWith('https://chat.example/api/webhooks/w-2/secret');

    await user.click(within(dialog).getByRole('button', { name: 'Delete webhook CI bot' }));
    const confirm = await screen.findByRole('dialog', { name: 'Delete CI bot?' });
    await user.click(within(confirm).getByRole('button', { name: 'Delete webhook' }));
    await waitFor(() => expect(requests).toContainEqual({ method: 'DELETE', path: 'webhooks/w-1', body: undefined }));
  });
});

describe('Private channels', () => {
  it('shows the first private channel’s members; another can be picked', async () => {
    const { user } = renderAt('/community/c-1/settings/private-channels');
    expect(await screen.findByRole('heading', { name: 'Private channels', level: 2 })).toBeInTheDocument();
    await screen.findByRole('list', { name: 'Members of #mod-room' });
    expectRows(within(list('Members of #mod-room')).getAllByRole('listitem'), [['alexk'], ['Samira', '@samira']]);
    await user.click(screen.getByRole('combobox', { name: 'Private channel' }));
    await user.click(await screen.findByRole('option', { name: 'Staff huddle' }));
    await screen.findByRole('list', { name: 'Members of Staff huddle' });
    expectRows(within(list('Members of Staff huddle')).getAllByRole('listitem'), [['alexk']]);
  });

  it('Remove asks first, then takes them off', async () => {
    const { user } = renderAt('/community/c-1/settings/private-channels');
    await user.click(await screen.findByRole('button', { name: 'Remove Samira' }));
    const dialog = await screen.findByRole('dialog', { name: 'Remove Samira from #mod-room?' });
    await user.click(within(dialog).getByRole('button', { name: 'Remove' }));
    await waitFor(() => expect(requests).toContainEqual({ method: 'DELETE', path: 'channel-membership/ch-mods/u-samira', body: undefined }));
    await waitFor(() => expect(screen.queryByRole('button', { name: 'Remove Samira' })).toBeNull());
  });

  it('Add members searches the community’s members not in it yet, and adds the picked ones', async () => {
    const { user } = renderAt('/community/c-1/settings/private-channels');
    await user.click(await screen.findByRole('button', { name: 'Add members' }));
    const sheet = await screen.findByRole('dialog', { name: 'Add members to #mod-room' });
    await within(sheet).findByRole('list', { name: 'Community members' });
    expectRows(within(sheet).getAllByRole('listitem'), [['dropbear'], ['Zoë', '@zoe']]);
    await user.type(within(sheet).getByRole('searchbox', { name: 'Search members' }), 'zoe');
    expectRows(within(sheet).getAllByRole('listitem'), [['Zoë', '@zoe']]);
    await user.click(within(sheet).getByRole('checkbox', { name: 'Select Zoë' }));
    await user.click(within(sheet).getByRole('button', { name: 'Add' }));
    await waitFor(() => expect(requests).toContainEqual({ method: 'POST', path: 'channel-membership', body: { channelId: 'ch-mods', userId: 'u-zoe' } }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Add members to #mod-room' })).toBeNull());
    expect(await screen.findByRole('button', { name: 'Remove Zoë' })).toBeInTheDocument();
  });

  it('without CREATE_MEMBER and DELETE_MEMBER: no Add members, no Remove', async () => {
    communityActions = ['CREATE_CHANNEL'];
    renderAt('/community/c-1/settings/private-channels');
    await screen.findByRole('list', { name: 'Members of #mod-room' });
    expect(screen.queryByRole('button', { name: 'Add members' })).toBeNull();
    expect(screen.queryByRole('button', { name: /^Remove / })).toBeNull();
  });

  it('with no private channel it says how to make one', async () => {
    channels = channels.map((c) => ({ ...c, isPrivate: false }));
    renderAt('/community/c-1/settings/private-channels');
    expect(await screen.findByText('No private channels yet. Make a channel private to choose who can see it.')).toBeInTheDocument();
  });
});
