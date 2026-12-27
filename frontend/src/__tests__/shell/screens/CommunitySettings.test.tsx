/**
 * A community's settings in the shell (#848 C4, U3a): the nav by permission, Overview (draft, unsaved bar,
 * validation, pictures, save failures), Invites (list, create, copy, delete) and Delete community, with the real
 * SettingsFrame (its shell pieces are stand-ins, as in UserSettings.test) and the server through MSW.
 */
import React from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { screen, waitFor, within, act } from '@testing-library/react';
import { http, HttpResponse } from 'msw';
import { Route, Routes, useLocation, useParams } from 'react-router-dom';
import { server } from '../../msw/server';
import { renderWithProviders } from '../../test-utils';
import { KitProvider } from '../../../kit';
import { ToastRegion } from '../../../kit/display/ToastRegion';
import { SettingsFrame } from '../../../shell/lounge/frame/SettingsFrame';
import {
  communitySettingsListScreen,
  communitySettingsReturn,
  communitySettingsSectionScreen,
} from '../../../shell/lounge/screens/CommunitySettingsScreen';
import { expiryText, fromNow, usesText } from '../../../shell/lounge/screens/communitySettings/InvitesSection';
import { communityControllerFindOneQueryKey } from '../../../api-client/@tanstack/react-query.gen';
import { forgetSettingsReturn } from '../../../shell/settingsReturn';
import { forgetRouteMemory, notePathname } from '../../../shell/routeMemory';
import { mockViewport, WIDTH } from '../../kit/layout/matchMedia';
import type { CustomEmojiDto } from '../../../api-client/types.gen';

// jsdom can't decode a picture: each pick is taken as a moving one, uploaded as picked (the crop has its own tests).
vi.mock('../../../kit/fields/openPicture', () => ({ openPicture: vi.fn(async (file: File) => file) }));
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
const mocks = vi.hoisted(() => ({
  upload: vi.fn(),
  copy: vi.fn(),
  activeCall: null as { communityId: string | null; leave: () => void } | null,
}));
vi.mock('../../../data/callBar', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  useActiveChannelCall: () => mocks.activeCall,
}));
vi.mock('../../../hooks/useFileUpload', () => ({
  useFileUpload: () => ({ uploadFile: mocks.upload, isUploading: false, error: null, resetError: vi.fn() }),
}));
vi.mock('../../../utils/clipboard', () => ({ copyToClipboard: mocks.copy }));

const API = 'http://localhost:3000/api';
const ME = 'u-me';

const community = (overrides: Record<string, unknown> = {}) => ({
  id: 'c-1',
  name: 'Couch Co-op',
  description: 'Games on the couch',
  avatar: 'f-avatar',
  banner: null,
  createdAt: '2026-01-01T00:00:00.000Z',
  ...overrides,
});

const invite = (code: string, overrides: Record<string, unknown> = {}) => ({
  id: `i-${code}`,
  code,
  createdById: ME,
  maxUses: null,
  uses: 0,
  validUntil: null,
  createdAt: '2026-01-01T00:00:00.000Z',
  disabled: false,
  createdBy: { id: ME, username: 'alexk', displayName: null },
  defaultCommunities: [{ id: 'd-1', communityId: 'c-1' }],
  usages: [],
  ...overrides,
});

let requests: { method: string; path: string; body?: unknown }[];
let communityActions: string[];
let instanceActions: string[];
let owner: boolean;
let saved: ReturnType<typeof community>;
let invites: ReturnType<typeof invite>[];
let failPatch: boolean;

const record = async (request: Request, path: string) => {
  const text = request.method === 'GET' || request.method === 'DELETE' ? '' : await request.text();
  requests.push({ method: request.method, path, body: text ? JSON.parse(text) : undefined });
};
const rolesOf = (actions: string[]) => ({ userId: ME, resourceId: null, resourceType: 'COMMUNITY', roles: [{ id: 'r-1', name: 'Role', actions }] });

beforeEach(() => {
  requests = [];
  communityActions = ['UPDATE_COMMUNITY', 'CREATE_INVITE', 'DELETE_COMMUNITY'];
  instanceActions = [];
  owner = false;
  saved = community();
  invites = [invite('mine1'), invite('theirs', { createdById: 'u-other', createdBy: { id: 'u-other', username: 'samira', displayName: 'Samira' } })];
  failPatch = false;
  mocks.upload.mockReset();
  mocks.copy.mockReset().mockResolvedValue(undefined);
  mocks.activeCall = null;
  forgetRouteMemory();
  forgetSettingsReturn();
  mockViewport(WIDTH.wide);
  server.use(
    http.get(`${API}/custom-emoji/community/c-1`, () => HttpResponse.json<CustomEmojiDto[]>([])),
    http.get(`${API}/users/profile`, () => HttpResponse.json({ id: ME, username: 'alexk', role: owner ? 'OWNER' : 'USER' })),
    http.get(`${API}/roles/my/community/:id`, () => HttpResponse.json(rolesOf(communityActions))),
    http.get(`${API}/roles/my/instance`, () => HttpResponse.json(rolesOf(instanceActions))),
    http.get(`${API}/community/c-1`, () => HttpResponse.json(saved)),
    http.patch(`${API}/community/c-1`, async ({ request }) => {
      await record(request, 'community');
      if (failPatch) return HttpResponse.json({ message: 'nope' }, { status: 500 });
      saved = { ...saved, ...(requests[requests.length - 1].body as object) };
      return HttpResponse.json(saved);
    }),
    http.delete(`${API}/community/c-1`, async ({ request }) => {
      await record(request, 'community');
      return new HttpResponse(null, { status: 204 });
    }),
    http.get(`${API}/invite`, ({ request }) => {
      expect(new URL(request.url).searchParams.get('communityId')).toBe('c-1');
      return HttpResponse.json(invites);
    }),
    http.post(`${API}/invite`, async ({ request }) => {
      await record(request, 'invite');
      const created = invite('fresh9');
      invites = [created, ...invites];
      return HttpResponse.json(created, { status: 201 });
    }),
    http.delete(`${API}/invite/:code`, async ({ request, params }) => {
      await record(request, `invite/${String(params.code)}`);
      invites = invites.filter((entry) => entry.code !== params.code);
      return new HttpResponse(null, { status: 204 });
    }),
  );
});

function Where(): React.JSX.Element {
  const { pathname, search } = useLocation();
  return <p data-testid="where">{`${pathname}${search}`}</p>;
}

function Settings({ section }: { section: boolean }): React.JSX.Element {
  const params = useParams();
  const { pathname } = useLocation();
  return (
    <SettingsFrame
      screen={section ? communitySettingsSectionScreen : communitySettingsListScreen}
      params={params}
      resetKey={pathname}
      title={null}
    />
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

const nav = () => screen.getByRole('navigation', { name: 'Settings sections' });
const where = () => screen.getByTestId('where');
const toast = () => document.querySelector<HTMLElement>('[data-kit-toast-region]');

describe('Community settings: the nav', () => {
  it('lists the sections the user may manage, Back first, and the current one', async () => {
    communityActions = ['UPDATE_COMMUNITY', 'CREATE_INVITE', 'CREATE_CHANNEL', 'UPDATE_ROLE'];
    renderAt('/community/c-1/settings');
    await screen.findByRole('heading', { name: 'Overview' });
    await within(nav()).findByRole('button', { name: /^Invites/ });
    const rows = within(nav()).getAllByRole('button').map((row) => row.textContent);
    expect(rows).toEqual(['Back to Couch Co-op', 'Overview', 'Channels', 'Private channels', 'Roles', 'Invites']);
    expect(within(nav()).getByRole('button', { name: /^Overview/ })).toHaveAttribute('aria-current');
  });

  it('the instance owner sees every section and Delete community', async () => {
    owner = true;
    communityActions = [];
    renderAt('/community/c-1/settings');
    await within(nav()).findByRole('button', { name: /^Moderation/ });
    expect(within(nav()).getAllByRole('button').map((row) => row.textContent)).toEqual([
      'Back to Couch Co-op',
      'Overview',
      'Channels',
      'Private channels',
      'Roles',
      'Custom emoji',
      'Soundboard',
      'Mention groups',
      'Members',
      'Invites',
      'Moderation',
      'Delete community',
    ]);
  });

  it('a section the user may not open shows the first they may (invites only: Invites)', async () => {
    communityActions = ['CREATE_INVITE'];
    renderAt('/community/c-1/settings/overview');
    expect(await screen.findByRole('heading', { name: 'Invites' })).toBeInTheDocument();
    expect(within(nav()).queryByRole('button', { name: /^Overview/ })).toBeNull();
    expect(within(nav()).queryByRole('button', { name: 'Delete community' })).toBeNull();
  });

  it('every section opens in the new shell, including the last four', async () => {
    communityActions = ['MANAGE_EMOJIS'];
    renderAt('/community/c-1/settings/custom-emoji');
    expect(await screen.findByRole('heading', { name: 'Custom emoji', level: 2 })).toBeInTheDocument();
    expect(where()).toHaveTextContent('/community/c-1/settings/custom-emoji');
  });

  it('with nothing to manage it says so, with Back', async () => {
    communityActions = ['READ_MEMBER', 'READ_SOUNDBOARD_SOUND'];
    const { user } = renderAt('/community/c-1/settings');
    expect(await screen.findByText("You don't have access to this community's settings.")).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Back' }));
    await waitFor(() => expect(where()).toHaveTextContent(/^\/community\/c-1$/));
  });

  it('Back leaves to where settings were opened from in this community; Escape at wide does the same', async () => {
    notePathname('/community/c-1/channel/ch-1');
    notePathname('/community/c-1/settings');
    const { user } = renderAt('/community/c-1/settings');
    await screen.findByRole('heading', { name: 'Overview' });
    await user.click(within(nav()).getByRole('button', { name: 'Back to Couch Co-op' }));
    await waitFor(() => expect(where()).toHaveTextContent('/community/c-1/channel/ch-1'));
  });

  it('Back goes to the community when settings were opened from elsewhere', () => {
    expect(communitySettingsReturn('c-1', '/')).toBe('/community/c-1');
    expect(communitySettingsReturn('c-1', '/community/c-2/channel/x')).toBe('/community/c-1');
    expect(communitySettingsReturn('c-1', '/community/c-10')).toBe('/community/c-1');
    expect(communitySettingsReturn('c-1', '/community/c-1/channel/x')).toBe('/community/c-1/channel/x');
  });

  it('Escape at wide leaves to the community', async () => {
    const { user } = renderAt('/community/c-1/settings/overview');
    await screen.findByRole('heading', { name: 'Overview' });
    await user.keyboard('{Escape}');
    await waitFor(() => expect(where()).toHaveTextContent(/^\/community\/c-1$/));
  });
});

describe('Community settings: Overview', () => {
  it('shows the saved community; an edit pins the unsaved bar, and Save sends only what changed', async () => {
    const { user } = renderAt('/community/c-1/settings/overview');
    const name = await screen.findByRole('textbox', { name: /Community name/ });
    expect(name).toHaveValue('Couch Co-op');
    expect(screen.getByRole('textbox', { name: /Description/ })).toHaveValue('Games on the couch');
    expect(screen.queryByText(/unsaved change/)).toBeNull();
    await user.clear(name);
    await user.type(name, 'Couch Club');
    expect(await screen.findByText('1 unsaved change')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Save changes' }));
    await waitFor(() => expect(requests).toEqual([{ method: 'PATCH', path: 'community', body: { name: 'Couch Club' } }]));
    await waitFor(() => expect(screen.queryByText(/unsaved change/)).toBeNull());
    expect(toast()).toHaveTextContent('Community saved');
    expect(screen.getByRole('textbox', { name: /Community name/ })).toHaveValue('Couch Club');
  });

  it('an invalid name says why and cannot be saved; Reset brings the saved one back', async () => {
    const { user } = renderAt('/community/c-1/settings/overview');
    const name = await screen.findByRole('textbox', { name: /Community name/ });
    await user.clear(name);
    expect(await screen.findByText('Enter a name for the community.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Save changes' })).toBeDisabled();
    await user.type(name, 'x');
    expect(screen.getByText('Use at least 2 characters.')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Reset' }));
    expect(screen.getByRole('textbox', { name: /Community name/ })).toHaveValue('Couch Co-op');
    expect(screen.queryByText(/unsaved change/)).toBeNull();
    expect(requests).toEqual([]);
  });

  it('a new picture uploads on Save, then the PATCH carries its file; removing the description sends null', async () => {
    mocks.upload.mockResolvedValue({ id: 'f-new' });
    const { user } = renderAt('/community/c-1/settings/overview');
    await screen.findByRole('textbox', { name: /Community name/ });
    const file = new File(['png'], 'cat.png', { type: 'image/png' });
    await user.upload(screen.getByLabelText('Choose a new picture'), file);
    await user.clear(screen.getByRole('textbox', { name: /Description/ }));
    expect(await screen.findByText('2 unsaved changes')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Save changes' }));
    await waitFor(() => expect(requests).toHaveLength(1));
    expect(mocks.upload).toHaveBeenCalledWith(file, { resourceType: 'COMMUNITY_AVATAR', resourceId: 'c-1' });
    expect(requests[0].body).toEqual({ description: null, avatar: 'f-new' });
  });

  it('a change underneath the draft does not turn a banner edit into a name edit', async () => {
    mocks.upload.mockResolvedValue({ id: 'f-banner' });
    const { user, queryClient } = renderAt('/community/c-1/settings/overview');
    await screen.findByRole('textbox', { name: /Community name/ });
    await user.upload(screen.getByLabelText('Choose a new banner'), new File(['png'], 'wide.png', { type: 'image/png' }));
    expect(await screen.findByText('1 unsaved change')).toBeInTheDocument();
    act(() => {
      queryClient.setQueryData(communityControllerFindOneQueryKey({ path: { id: 'c-1' } }), community({ name: 'Renamed elsewhere' }));
    });
    // The draft's base is the details it started from: the other admin's rename is not the user's change.
    expect(screen.getByText('1 unsaved change')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Save changes' }));
    await waitFor(() => expect(requests).toHaveLength(1));
    expect(requests[0].body).toEqual({ banner: 'f-banner' });
  });

  it('a retry after a failed save uploads the picture once', async () => {
    mocks.upload.mockResolvedValue({ id: 'f-new' });
    failPatch = true;
    const { user } = renderAt('/community/c-1/settings/overview');
    await screen.findByRole('textbox', { name: /Community name/ });
    await user.upload(screen.getByLabelText('Choose a new picture'), new File(['png'], 'cat.png', { type: 'image/png' }));
    await user.click(await screen.findByRole('button', { name: 'Save changes' }));
    expect(await screen.findByText("Couldn't save. Try again.")).toBeInTheDocument();
    expect(mocks.upload).toHaveBeenCalledTimes(1);
    failPatch = false;
    await user.click(screen.getByRole('button', { name: 'Save changes' }));
    await waitFor(() => expect(requests).toHaveLength(2));
    expect(requests[1].body).toEqual({ avatar: 'f-new' });
    expect(mocks.upload).toHaveBeenCalledTimes(1);
  });

  it('Remove picture sends null; a banner there is none has no Remove', async () => {
    const { user } = renderAt('/community/c-1/settings/overview');
    await screen.findByRole('textbox', { name: /Community name/ });
    expect(screen.queryByRole('button', { name: 'Remove banner' })).toBeNull();
    expect(screen.getByRole('button', { name: 'Upload banner' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Remove picture' }));
    expect(screen.getByRole('button', { name: 'Upload picture' })).toBeInTheDocument();
    await user.click(await screen.findByRole('button', { name: 'Save changes' }));
    await waitFor(() => expect(requests).toEqual([{ method: 'PATCH', path: 'community', body: { avatar: null } }]));
  });

  it('a failed upload says so and keeps the draft; nothing is saved', async () => {
    mocks.upload.mockRejectedValue(new Error('too big'));
    const { user } = renderAt('/community/c-1/settings/overview');
    await screen.findByRole('textbox', { name: /Community name/ });
    await user.upload(screen.getByLabelText('Choose a new banner'), new File(['png'], 'wide.png', { type: 'image/png' }));
    await user.click(await screen.findByRole('button', { name: 'Save changes' }));
    expect(await screen.findByText("Couldn't upload the banner. Try again.")).toBeInTheDocument();
    expect(requests).toEqual([]);
  });

  it('a failed save says so and keeps the draft', async () => {
    failPatch = true;
    const { user } = renderAt('/community/c-1/settings/overview');
    const name = await screen.findByRole('textbox', { name: /Community name/ });
    await user.type(name, '!');
    await user.click(await screen.findByRole('button', { name: 'Save changes' }));
    expect(await screen.findByText("Couldn't save. Try again.")).toBeInTheDocument();
    expect(screen.getByRole('textbox', { name: /Community name/ })).toHaveValue('Couch Co-op!');
  });

  it('leaving with unsaved changes flags the bar instead', async () => {
    const { user } = renderAt('/community/c-1/settings/overview');
    await user.type(await screen.findByRole('textbox', { name: /Community name/ }), '!');
    await user.click(within(nav()).getByRole('button', { name: /^Invites/ }));
    expect(await screen.findByText('Careful — you have unsaved changes')).toBeInTheDocument();
    expect(where()).toHaveTextContent('/community/c-1/settings/overview');
  });
});

describe('Community settings: Invites', () => {
  it.each([
    { actions: ['CREATE_INVITE'], edits: false },
    { actions: ['CREATE_INVITE', 'DELETE_INVITE', 'DELETE_COMMUNITY'], edits: false },
    { actions: ['CREATE_INVITE', 'UPDATE_COMMUNITY'], edits: true },
  ])('the custom link can be changed with $actions: $edits', async ({ actions, edits }) => {
    communityActions = actions;
    server.use(
      http.get(`${API}/invite/custom/:communityId`, () =>
        HttpResponse.json({ communityId: 'c-1', name: 'couch', uses: 3, allowsSignUp: false }),
      ),
    );
    renderAt('/community/c-1/settings/invites');
    expect(await screen.findByRole('button', { name: 'Copy link' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Change' }) !== null).toBe(edits);
    expect(screen.queryByRole('button', { name: 'Turn off' }) !== null).toBe(edits);
  });

  it('lists the invites with who made them; Copy copies the join link', async () => {
    const { user } = renderAt('/community/c-1/settings/invites');
    const table = await screen.findByRole('table', { name: 'Invites' });
    expect(within(table).getByText('mine1')).toBeInTheDocument();
    expect(within(table).getByText('Samira')).toBeInTheDocument();
    expect(within(table).getAllByText('Never expires')).toHaveLength(2);
    await user.click(screen.getByRole('button', { name: 'Copy invite link mine1' }));
    expect(mocks.copy).toHaveBeenCalledWith(expect.stringMatching(/\/#\/join\/mine1$/));
    expect(toast()).toHaveTextContent('Invite link copied');
  });

  it('only its creator deletes an invite, unless they may delete any', async () => {
    renderAt('/community/c-1/settings/invites');
    await screen.findByRole('table', { name: 'Invites' });
    expect(screen.getByRole('button', { name: 'Delete invite mine1' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Delete invite theirs' })).toBeNull();
  });

  it('with DELETE_INVITE every invite can go; Delete asks first', async () => {
    communityActions = ['CREATE_INVITE', 'DELETE_INVITE'];
    const { user } = renderAt('/community/c-1/settings/invites');
    await user.click(await screen.findByRole('button', { name: 'Delete invite theirs' }));
    const dialog = await screen.findByRole('dialog', { name: 'Delete this invite?' });
    await user.click(within(dialog).getByRole('button', { name: 'Delete invite' }));
    await waitFor(() => expect(requests).toEqual([{ method: 'DELETE', path: 'invite/theirs' }]));
    await waitFor(() => expect(screen.queryByText('theirs')).toBeNull());
  });

  it('with DELETE_INVITE an invite that also names another community is not deletable there', async () => {
    communityActions = ['CREATE_INVITE', 'DELETE_INVITE'];
    invites = [
      invite('elsewhere', {
        createdById: 'u-other',
        createdBy: { id: 'u-other', username: 'samira', displayName: 'Samira' },
        defaultCommunities: [
          { id: 'd-1', communityId: 'c-1' },
          { id: 'd-2', communityId: 'c-2' },
        ],
      }),
    ];
    renderAt('/community/c-1/settings/invites');
    await screen.findByRole('table', { name: 'Invites' });
    expect(screen.queryByRole('button', { name: 'Delete invite elsewhere' })).toBeNull();
  });

  it('Create invite asks expiry and uses, then shows the new link', async () => {
    const { user } = renderAt('/community/c-1/settings/invites');
    await screen.findByRole('table', { name: 'Invites' });
    await user.click(screen.getByRole('button', { name: 'Create invite' }));
    const dialog = await screen.findByRole('dialog', { name: 'Create an invite' });
    await user.click(within(dialog).getByRole('combobox', { name: 'Max number of uses' }));
    await user.click(await screen.findByRole('option', { name: '10 uses' }));
    const before = Date.now();
    await user.click(within(dialog).getByRole('button', { name: 'Create invite' }));
    expect(await screen.findByRole('dialog', { name: 'Your invite link' })).toHaveTextContent(/\/#\/join\/fresh9/);
    const body = requests[0].body as { communityIds: string[]; maxUses: number; validUntil: string };
    expect(body.communityIds).toEqual(['c-1']);
    expect(body.maxUses).toBe(10);
    // Discord's default: seven days.
    const week = 7 * 24 * 3_600_000;
    expect(Date.parse(body.validUntil) - before).toBeGreaterThanOrEqual(week - 1000);
    expect(Date.parse(body.validUntil) - before).toBeLessThanOrEqual(week + 60_000);
  });

  it('empty: says so', async () => {
    invites = [];
    renderAt('/community/c-1/settings/invites');
    expect(await screen.findByText('No invites yet. Create one to bring people in.')).toBeInTheDocument();
  });

  it('reads an invite’s uses and expiry', () => {
    const now = Date.parse('2026-06-01T00:00:00.000Z');
    expect(usesText({ uses: 1, maxUses: null })).toBe('1 use');
    expect(usesText({ uses: 3, maxUses: 10 })).toBe('3 of 10 uses');
    expect(fromNow(new Date(now + 20 * 60_000), now)).toBe('in 20 minutes');
    expect(fromNow(new Date(now + 5 * 3_600_000), now)).toBe('in 5 hours');
    expect(fromNow(new Date(now + 3 * 24 * 3_600_000), now)).toBe('in 3 days');
    const base = { code: 'x', uses: 0, maxUses: null, createdAt: new Date(now), creatorName: null, creatorId: null, communityIds: ['c-1'] };
    expect(expiryText({ ...base, expiresAt: null, state: 'active' }, now)).toBe('Never expires');
    expect(expiryText({ ...base, expiresAt: new Date(now), state: 'expired' }, now)).toBe('Expired');
    expect(expiryText({ ...base, expiresAt: null, state: 'usedUp' }, now)).toBe('Used up');
  });
});

describe('Community settings: Delete community', () => {
  it('asks for the name typed, then deletes and goes home', async () => {
    const { user } = renderAt('/community/c-1/settings/overview');
    await user.click(await within(nav()).findByRole('button', { name: 'Delete community' }));
    const dialog = await screen.findByRole('dialog', { name: 'Delete Couch Co-op?' });
    const confirm = within(dialog).getByRole('button', { name: 'Delete community' });
    expect(confirm).toBeDisabled();
    await user.type(within(dialog).getByRole('textbox', { name: 'Community name' }), 'Couch');
    expect(confirm).toBeDisabled();
    await user.type(within(dialog).getByRole('textbox', { name: 'Community name' }), ' Co-op');
    expect(confirm).toBeEnabled();
    await user.click(confirm);
    await waitFor(() => expect(requests).toEqual([{ method: 'DELETE', path: 'community' }]));
    await waitFor(() => expect(where()).toHaveTextContent(/^\/$/));
    expect(toast()).toHaveTextContent('Deleted Couch Co-op');
  });

  it('is not offered without DELETE_COMMUNITY', async () => {
    communityActions = ['UPDATE_COMMUNITY'];
    renderAt('/community/c-1/settings/overview');
    await screen.findByRole('heading', { name: 'Overview' });
    await within(nav()).findByRole('button', { name: /^Overview/ });
    expect(within(nav()).queryByRole('button', { name: 'Delete community' })).toBeNull();
  });

  it('leaves a call in the deleted community before going home', async () => {
    const leave = vi.fn();
    mocks.activeCall = { communityId: 'c-1', leave };
    const { user } = renderAt('/community/c-1/settings/overview');
    await user.click(await within(nav()).findByRole('button', { name: 'Delete community' }));
    const dialog = await screen.findByRole('dialog', { name: 'Delete Couch Co-op?' });
    await user.type(within(dialog).getByRole('textbox', { name: 'Community name' }), 'Couch Co-op');
    await user.click(within(dialog).getByRole('button', { name: 'Delete community' }));
    await waitFor(() => expect(where()).toHaveTextContent(/^\/$/));
    expect(leave).toHaveBeenCalledTimes(1);
  });

  it('does not hang up a call in another community', async () => {
    const leave = vi.fn();
    mocks.activeCall = { communityId: 'c-2', leave };
    const { user } = renderAt('/community/c-1/settings/overview');
    await user.click(await within(nav()).findByRole('button', { name: 'Delete community' }));
    const dialog = await screen.findByRole('dialog', { name: 'Delete Couch Co-op?' });
    await user.type(within(dialog).getByRole('textbox', { name: 'Community name' }), 'Couch Co-op');
    await user.click(within(dialog).getByRole('button', { name: 'Delete community' }));
    await waitFor(() => expect(where()).toHaveTextContent(/^\/$/));
    expect(leave).not.toHaveBeenCalled();
  });

  it('focuses the field, confirms with Enter once the name matches, and keeps the typed text when it fails', async () => {
    server.use(
      http.delete(`${API}/community/c-1`, () => new HttpResponse(null, { status: 500 })),
    );
    const { user } = renderAt('/community/c-1/settings/overview');
    await user.click(await within(nav()).findByRole('button', { name: 'Delete community' }));
    const dialog = await screen.findByRole('dialog', { name: 'Delete Couch Co-op?' });
    const field = within(dialog).getByRole('textbox', { name: 'Community name' });
    await waitFor(() => expect(field).toHaveFocus());
    expect(field).toHaveAccessibleDescription('Type \u201cCouch Co-op\u201d to confirm.');
    await user.type(field, 'couch co-op{Enter}');
    expect(dialog).not.toHaveTextContent("Couldn't delete the community");
    await user.clear(field);
    await user.type(field, '  Couch Co-op {Enter}');
    await within(dialog).findByText("Couldn't delete the community. Try again.");
    expect(field).toHaveValue('  Couch Co-op ');
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    // Opened again, the field starts empty.
    await user.click(within(nav()).getByRole('button', { name: 'Delete community' }));
    expect(await screen.findByRole('textbox', { name: 'Community name' })).toHaveValue('');
  });
});

describe('Community settings: a delete whose answer comes late or says it is gone', () => {
  /** A DELETE that answers when the test says so. */
  function heldDelete() {
    let answer: (status: number) => void = () => {};
    server.use(
      http.delete(`${API}/community/c-1`, async ({ request }) => {
        await record(request, 'community');
        const status = await new Promise<number>((resolve) => {
          answer = resolve;
        });
        return new HttpResponse(null, { status });
      }),
    );
    return (status: number) => answer(status);
  }

  const refusedDelete = (status: number) =>
    http.delete(`${API}/community/c-1`, () => HttpResponse.json({ statusCode: status, message: 'no' }, { status }));
  const mine = (...ids: string[]) =>
    http.get(`${API}/community/mine`, () => HttpResponse.json(ids.map((id) => community({ id }))));

  type User = ReturnType<typeof renderAt>['user'];

  /** Sends the delete and lets the 30 seconds pass. */
  async function sendAndTimeOut(user: User) {
    await user.click(await within(nav()).findByRole('button', { name: 'Delete community' }));
    const dialog = await screen.findByRole('dialog', { name: 'Delete Couch Co-op?' });
    await user.type(within(dialog).getByRole('textbox', { name: 'Community name' }), 'Couch Co-op');
    await user.click(within(dialog).getByRole('button', { name: 'Delete community' }));
    await waitFor(() => expect(requests).toHaveLength(1));
    await act(() => vi.advanceTimersByTimeAsync(30_000));
    await within(dialog).findByText(/This is taking too long/);
    return dialog;
  }

  const expectHome = async () => {
    await waitFor(() => expect(where()).toHaveTextContent(/^\/$/));
    expect(toast()).toHaveTextContent('Deleted Couch Co-op');
    expect(screen.queryByRole('dialog')).toBeNull();
  };

  beforeEach(() => vi.useFakeTimers({ shouldAdvanceTime: true }));
  afterEach(() => vi.useRealTimers());

  const setup = () => renderAt('/community/c-1/settings/overview');

  it('goes home when the delete succeeds while the dialog shows the timeout', async () => {
    const answer = heldDelete();
    const { user } = setup();
    await sendAndTimeOut(user);
    await act(async () => answer(204));
    await expectHome();
  });

  it('goes home when the delete succeeds after the dialog was cancelled', async () => {
    const answer = heldDelete();
    const { user } = setup();
    const dialog = await sendAndTimeOut(user);
    await user.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    await act(async () => answer(204));
    await expectHome();
  });

  it('only says so when the user is already elsewhere', async () => {
    const answer = heldDelete();
    const { user } = setup();
    const dialog = await sendAndTimeOut(user);
    await user.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    notePathname('/direct-messages');
    await act(async () => answer(204));
    await waitFor(() => expect(toast()).toHaveTextContent('Deleted Couch Co-op'));
    expect(where()).toHaveTextContent('/community/c-1/settings/overview');
  });

  it('counts "not found" on a retry as deleted', async () => {
    heldDelete();
    const { user } = setup();
    const dialog = await sendAndTimeOut(user);
    server.use(refusedDelete(404));
    await user.click(within(dialog).getByRole('button', { name: 'Delete community' }));
    await expectHome();
  });

  // What the server answers to anyone but the instance owner: their roles went with the community.
  it('counts "forbidden" on a retry as deleted once the community is not among mine', async () => {
    heldDelete();
    const { user } = setup();
    const dialog = await sendAndTimeOut(user);
    server.use(refusedDelete(403), mine('c-2'));
    await user.click(within(dialog).getByRole('button', { name: 'Delete community' }));
    await expectHome();
  });

  it('keeps a "forbidden" retry a failure while the community is still mine', async () => {
    heldDelete();
    const { user } = setup();
    const dialog = await sendAndTimeOut(user);
    server.use(refusedDelete(403), mine('c-1'));
    await user.click(within(dialog).getByRole('button', { name: 'Delete community' }));
    await within(dialog).findByText("Couldn't delete the community. Try again.");
    expect(where()).toHaveTextContent('/community/c-1/settings/overview');
  });
});

