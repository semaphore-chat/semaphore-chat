/**
 * The member list's row actions (`pieces/moderation`): what each menu holds per permission and rank, on your own row,
 * on the owner and on someone already timed out; the dialogs' bodies as sent; and a refusal. The server is MSW.
 */
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { act, screen, waitFor, within } from '@testing-library/react';
import { useState } from 'react';
import { useNavigate } from 'react-router-dom';
import { http, HttpResponse } from 'msw';
import { server } from '../../msw/server';
import { renderWithProviders } from '../../test-utils';
import { KitProvider } from '../../../kit';
import { ToastRegion } from '../../../kit/display/ToastRegion';
import { UserProfileContext } from '../../../contexts/UserProfileContext';
import { ModerationHost } from '../../../shell/lounge/pieces/moderation/ModerationHost';
import { MembersIslandConnected } from '../../../shell/lounge/pieces/MembersIsland';
import { mockViewport, WIDTH } from '../../kit/layout/matchMedia';
import type { ChannelVoicePresenceResponseDto, CommunityResponseDto } from '../../../api-client/types.gen';

vi.mock('../../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});
vi.mock('../../../hooks/useAuthenticatedImage', () => ({ useAuthenticatedImage: () => ({ blobUrl: null }) }));
vi.mock('../../../hooks/useVoiceConnection', () => ({
  useVoiceConnection: () => ({ state: { isConnected: false, currentChannelId: null }, actions: {} }),
}));
vi.mock('../../../utils/logger', () => ({
  logger: { error: vi.fn(), warn: vi.fn(), info: vi.fn(), debug: vi.fn(), log: vi.fn(), dev: vi.fn() },
}));

const API = 'http://localhost:3000/api';
const AT = '2026-01-01T00:00:00.000Z';
const user = (id: string, name: string, instanceRole = 'USER') => ({
  id,
  username: name.toLowerCase(),
  displayName: name,
  avatarUrl: null,
  bannerUrl: null,
  lastSeen: null,
  bio: null,
  status: null,
  role: instanceRole,
});
const role = (id: string, position: number, actions: string[] = []) => ({
  id,
  name: id,
  position,
  isDefault: id === 'Member',
  actions,
  createdAt: AT,
});
const MEMBER = role('Member', 100);
const ALL = ['KICK_USER', 'TIMEOUT_USER', 'BAN_USER', 'READ_MEMBER'];

const PEOPLE = {
  me: user('me', 'Mel'),
  plain: user('plain', 'Priya'),
  peer: user('peer', 'Pat'),
  owner: user('owner', 'Olga', 'OWNER'),
  quiet: user('quiet', 'Quinn'),
};
const ROLES: Record<string, ReturnType<typeof role>[]> = {
  me: [role('Mods', 5), MEMBER],
  plain: [MEMBER],
  peer: [role('Mods', 5), MEMBER],
  owner: [MEMBER],
  quiet: [MEMBER],
};

let myActions: string[];
let requests: { method: string; path: string; body: unknown }[];
let refuse: boolean;

beforeEach(() => {
  myActions = ALL;
  requests = [];
  refuse = false;
  mockViewport(WIDTH.wide);
  const membership = (id: keyof typeof PEOPLE) => ({ id: `m-${id}`, userId: id, communityId: 'c-1', joinedAt: AT, user: PEOPLE[id], roles: ROLES[id] });
  const moderate = async ({ request, params }: { request: Request; params: Record<string, string | readonly string[] | undefined> }) => {
    const text = await request.text();
    const path = new URL(request.url).pathname.replace('/api/moderation/', '').replace(`c-1/`, '');
    requests.push({ method: request.method, path, body: text ? JSON.parse(text) : undefined });
    if (refuse) return HttpResponse.json({ statusCode: 403, message: `Cannot moderate ${String(params.userId)}` }, { status: 403 });
    return HttpResponse.json({ success: true });
  };
  server.use(
    http.get(`${API}/community/c-1`, () =>
      HttpResponse.json<CommunityResponseDto>({ id: 'c-1', name: 'Couch Co-op', description: null, avatar: null, banner: null, createdAt: AT }),
    ),
    http.get(`${API}/channels/ch-2/voice-presence`, () =>
      HttpResponse.json<ChannelVoicePresenceResponseDto>({ channelId: 'ch-2', users: [], count: 0 }),
    ),
    http.get(`${API}/users/profile`, () => HttpResponse.json(PEOPLE.me)),
    http.get(`${API}/roles/my/community/c-1`, () =>
      HttpResponse.json({ userId: 'me', resourceId: 'c-1', resourceType: 'COMMUNITY', roles: [role('Mods', 5, myActions)] }),
    ),
    http.get(`${API}/membership/community/c-1`, () =>
      HttpResponse.json({ members: (Object.keys(PEOPLE) as (keyof typeof PEOPLE)[]).map(membership) }),
    ),
    http.get(`${API}/membership/community/c-1/user/:userId`, ({ params }) => HttpResponse.json(membership(params.userId as keyof typeof PEOPLE))),
    http.get(`${API}/users/:userId`, ({ params }) => HttpResponse.json(PEOPLE[params.userId as keyof typeof PEOPLE])),
    http.get(`${API}/moderation/timeout-status/c-1/:userId`, ({ params }) => HttpResponse.json({ isTimedOut: params.userId === 'quiet' })),
    http.get(`${API}/presence/users`, () => HttpResponse.json({ presence: [] })),
    http.post(`${API}/moderation/kick/:communityId/:userId`, moderate),
    http.post(`${API}/moderation/ban/:communityId/:userId`, moderate),
    http.post(`${API}/moderation/timeout/:communityId/:userId`, moderate),
    http.delete(`${API}/moderation/timeout/:communityId/:userId`, moderate),
  );
});

const openProfile = vi.fn();
function renderList() {
  return renderWithProviders(
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <UserProfileContext value={{ openProfile, closeProfile: vi.fn() }}>
        <ModerationHost>
          <MembersIslandConnected communityId="c-1" />
        </ModerationHost>
        <ToastRegion />
      </UserProfileContext>
    </KitProvider>,
  );
}

type User = ReturnType<typeof renderList>['user'];
async function open(u: User, name: string) {
  const row = await screen.findByRole('button', { name: new RegExp(`^${name}`) });
  await u.pointer({ keys: '[MouseRight]', target: row });
  return screen.findByRole('menu', { name: `Options for ${name}` });
}
const items = (menu: HTMLElement) => within(menu).getAllByRole('menuitem').map((item) => item.textContent);
const settled = (menu: HTMLElement, expected: string[]) => waitFor(() => expect(items(menu)).toEqual(expected));

describe('member row actions', () => {
  it('someone below you: profile, message, then kick, time out and ban', async () => {
    const { user: u } = renderList();
    await settled(await open(u, 'Priya'), ['View profile', 'Message', 'Kick', 'Time out', 'Ban']);
  });

  it('only the permissions you hold', async () => {
    myActions = ['TIMEOUT_USER', 'READ_MEMBER'];
    const { user: u } = renderList();
    await settled(await open(u, 'Priya'), ['View profile', 'Message', 'Time out']);
  });

  it('a member without moderation permissions gets profile and message', async () => {
    myActions = [];
    const { user: u } = renderList();
    await settled(await open(u, 'Priya'), ['View profile', 'Message']);
  });

  it.each([
    ['yourself', 'Mel', ['View profile']],
    ['someone of your rank', 'Pat', ['View profile', 'Message']],
    ['the instance owner', 'Olga', ['View profile', 'Message']],
  ])('%s: no moderation', async (_, name, expected) => {
    const { user: u } = renderList();
    await settled(await open(u, name), expected);
  });

  it('someone timed out: Remove timeout stands in for Time out, and lifts it', async () => {
    const { user: u } = renderList();
    const menu = await open(u, 'Quinn');
    await settled(menu, ['View profile', 'Message', 'Kick', 'Remove timeout', 'Ban']);
    await u.click(within(menu).getByRole('menuitem', { name: 'Remove timeout' }));
    const dialog = await screen.findByRole('dialog', { name: 'Remove timeout for Quinn' });
    await u.click(within(dialog).getByRole('button', { name: 'Remove timeout' }));
    await waitFor(() => expect(requests).toEqual([{ method: 'DELETE', path: 'timeout/quiet', body: {} }]));
  });

  it('the keyboard opens the menu', async () => {
    const { user: u } = renderList();
    const row = await screen.findByRole('button', { name: /^Priya/ });
    row.focus();
    await u.keyboard('{Shift>}{F10}{/Shift}');
    expect(await screen.findByRole('menu', { name: 'Options for Priya' })).toBeInTheDocument();
  });

  it('a temporary ban sends the reason and when it ends', async () => {
    const { user: u } = renderList();
    const menu = await open(u, 'Priya');
    await u.click(await within(menu).findByRole('menuitem', { name: 'Ban' }));
    const dialog = await screen.findByRole('dialog', { name: 'Ban Priya' });
    await u.type(within(dialog).getByRole('textbox', { name: 'Reason (optional)' }), 'spam');
    await u.click(within(dialog).getByRole('radio', { name: 'Temporary' }));
    await u.click(within(dialog).getByRole('radio', { name: '1 week' }));
    const before = Date.now();
    await u.click(within(dialog).getByRole('button', { name: 'Ban user' }));
    await waitFor(() => expect(requests).toHaveLength(1));
    const body = requests[0].body as { reason: string; expiresAt: string };
    expect(body.reason).toBe('spam');
    const week = 7 * 24 * 3600 * 1000;
    expect(Date.parse(body.expiresAt)).toBeGreaterThanOrEqual(before + week);
    expect(Date.parse(body.expiresAt)).toBeLessThanOrEqual(Date.now() + week);
    expect(await screen.findAllByText('Banned Priya')).not.toHaveLength(0);
  });

  it('a timeout is ten minutes unless another length is picked, and a long reason cannot be sent', async () => {
    const { user: u } = renderList();
    await u.click(await within(await open(u, 'Priya')).findByRole('menuitem', { name: 'Time out' }));
    const dialog = await screen.findByRole('dialog', { name: 'Time out Priya' });
    expect(within(dialog).getByRole('radio', { name: '10 minutes' })).toBeChecked();
    const reason = within(dialog).getByRole('textbox', { name: 'Reason (optional)' });
    await u.click(reason);
    await u.paste('x'.repeat(513));
    expect(within(dialog).getByRole('button', { name: 'Time out user' })).toBeDisabled();
    await u.clear(reason);
    await u.click(within(dialog).getByRole('button', { name: 'Time out user' }));
    await waitFor(() => expect(requests).toEqual([{ method: 'POST', path: 'timeout/plain', body: { durationSeconds: 600 } }]));
  });

  it('a refusal is shown in the dialog, which stays open', async () => {
    refuse = true;
    const { user: u } = renderList();
    await u.click(await within(await open(u, 'Priya')).findByRole('menuitem', { name: 'Kick' }));
    const dialog = await screen.findByRole('dialog', { name: 'Kick Priya' });
    await u.click(within(dialog).getByRole('button', { name: 'Kick user' }));
    expect(await within(dialog).findByText('Cannot moderate plain')).toBeInTheDocument();
    expect(screen.getByRole('dialog', { name: 'Kick Priya' })).toBeInTheDocument();
  });

  it('on a phone the actions are a sheet', async () => {
    mockViewport(WIDTH.phone);
    const { user: u } = renderList();
    const row = await screen.findByRole('button', { name: /^Priya/ });
    await u.pointer({ keys: '[MouseRight]', target: row });
    const sheet = await screen.findByRole('dialog', { name: 'Priya' });
    expect(await within(sheet).findByRole('button', { name: 'Ban' })).toBeInTheDocument();
    expect(within(sheet).getByRole('button', { name: 'View profile' })).toBeInTheDocument();
  });
});

let go: (community: string) => void;
let navigateTo: (path: string) => void;
/** The frame's part: the route and the member list's community can change under an open menu. */
function Frame() {
  const [community, setCommunity] = useState('c-1');
  const navigate = useNavigate();
  go = setCommunity;
  navigateTo = (path) => void navigate(path);
  return <MembersIslandConnected communityId={community} />;
}

function renderFrame() {
  server.use(
    http.get(`${API}/community/c-1`, () => HttpResponse.json({ id: 'c-1', name: 'Couch Co-op', avatar: null })),
    http.get(`${API}/roles/my/community/c-2`, () => HttpResponse.json({ roles: [role('Mods', 5, ALL)] })),
    http.get(`${API}/membership/community/c-2`, () => HttpResponse.json({ members: [] })),
    http.get(`${API}/membership/community/c-2/user/:userId`, () => HttpResponse.json({ userId: 'plain', roles: [MEMBER] })),
    http.get(`${API}/moderation/timeout-status/c-2/:userId`, () => HttpResponse.json({ isTimedOut: false })),
  );
  return renderWithProviders(
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <UserProfileContext value={{ openProfile, closeProfile: vi.fn() }}>
        <ModerationHost>
          <Frame />
        </ModerationHost>
        <ToastRegion />
      </UserProfileContext>
    </KitProvider>,
  );
}

describe('a row menu and the community it was opened in', () => {
  it('keeps its community when the list behind it shows another', async () => {
    const { user: u } = renderFrame();
    const menu = await open(u, 'Priya');
    await settled(menu, ['View profile', 'Message', 'Kick', 'Time out', 'Ban']);
    act(() => go('c-2'));
    await u.click(within(menu).getByRole('menuitem', { name: 'Kick' }));
    const dialog = await screen.findByRole('dialog', { name: 'Kick Priya' });
    expect(await within(dialog).findByText(/removed from Couch Co-op/)).toBeInTheDocument();
    await u.click(within(dialog).getByRole('button', { name: 'Kick user' }));
    await waitFor(() => expect(requests).toEqual([{ method: 'POST', path: 'kick/plain', body: {} }]));
  });

  it('closes when the route changes', async () => {
    const { user: u } = renderFrame();
    await open(u, 'Priya');
    act(() => navigateTo('/community/c-2/channel/x'));
    await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
  });

  it.each([
    ['Ban', 'Ban Priya', /removed from Couch Co-op and prevented/],
    ['Time out', 'Time out Priya', /send messages in Couch Co-op/],
  ])('the %s dialog names the community', async (item, title, words) => {
    const { user: u } = renderFrame();
    const menu = await open(u, 'Priya');
    await u.click(await within(menu).findByRole('menuitem', { name: item }));
    const dialog = await screen.findByRole('dialog', { name: title });
    expect(await within(dialog).findByText(words)).toBeInTheDocument();
  });

  it('gives the row focus back after every dialog, not only the first', async () => {
    const { user: u } = renderList();
    for (let round = 0; round < 3; round++) {
      const row = await screen.findByRole('button', { name: /^Priya/ });
      row.focus();
      await u.keyboard('{Shift>}{F10}{/Shift}');
      const menu = await screen.findByRole('menu', { name: 'Options for Priya' });
      await u.click(await within(menu).findByRole('menuitem', { name: 'Time out' }));
      const dialog = await screen.findByRole('dialog', { name: 'Time out Priya' });
      await u.click(within(dialog).getByRole('button', { name: 'Cancel' }));
      await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
      await waitFor(() => expect(row, `round ${round + 1}`).toHaveFocus());
    }
  });
});

describe('Remove timeout', () => {
  it('is offered for someone timed out who now has your rank; a refusal shows the server’s words', async () => {
    refuse = true;
    server.use(http.get(`${API}/moderation/timeout-status/c-1/:userId`, () => HttpResponse.json({ isTimedOut: true })));
    const { user: u } = renderList();
    const menu = await open(u, 'Pat');
    await settled(menu, ['View profile', 'Message', 'Remove timeout']);
    await u.click(within(menu).getByRole('menuitem', { name: 'Remove timeout' }));
    const dialog = await screen.findByRole('dialog', { name: 'Remove timeout for Pat' });
    await u.click(within(dialog).getByRole('button', { name: 'Remove timeout' }));
    expect(await within(dialog).findByText('Cannot moderate peer')).toBeInTheDocument();
  });
});
