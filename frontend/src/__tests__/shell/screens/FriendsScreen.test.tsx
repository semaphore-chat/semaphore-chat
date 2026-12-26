/**
 * The Friends page (`/friends`, #848 C4 I3) on MSW with the real data hooks: the tabs in the URL, the friends under
 * their instance with presence and their lines, Pending's Incoming and Sent, Blocked, Add friend's search with each
 * match's state, the actions (and their calls), the Block question, and the empty, error and filter faces.
 */
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import { http, HttpResponse } from 'msw';
import { Route, Routes, useLocation } from 'react-router-dom';
import { server } from '../../msw/server';
import { renderWithProviders } from '../../test-utils';
import { KitProvider } from '../../../kit';
import { FriendsBody } from '../../../shell/lounge/screens/FriendsScreen';
import { UserProfileContext } from '../../../contexts/UserProfileContext';

vi.mock('../../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});
vi.mock('../../../hooks/useCurrentUser', () => ({
  useCurrentUser: () => ({ user: { id: 'me', username: 'alexk', displayName: null, avatarUrl: null } }),
}));
vi.mock('../../../hooks/useAuthenticatedImage', () => ({ useAuthenticatedImage: () => ({ blobUrl: null }) }));
vi.mock('../../../utils/logger', () => ({
  logger: { error: vi.fn(), warn: vi.fn(), info: vi.fn(), debug: vi.fn(), log: vi.fn(), dev: vi.fn() },
}));

const API = 'http://localhost:3000/api';
const HOUR = 3_600_000;
const ago = (ms: number) => new Date(Date.now() - ms).toISOString();

const user = (id: string, username: string, extra: Record<string, unknown> = {}) => ({
  id,
  username,
  role: 'USER',
  avatarUrl: null,
  bannerUrl: null,
  lastSeen: ago(60_000),
  displayName: null,
  bio: null,
  status: null,
  ...extra,
});
const ME = user('me', 'alexk');

let friends: unknown[];
let online: string[];
let pending: { received: unknown[]; sent: unknown[] };
let blocked: unknown[];
let search: unknown[];
let friendsStatus: number;
const calls: string[] = [];

function Where(): React.JSX.Element {
  const location = useLocation();
  return <p data-testid="where">{`${location.pathname}${location.search}`}</p>;
}

const openProfile = vi.fn();

function renderFriends(path = '/friends') {
  return renderWithProviders(
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <UserProfileContext.Provider value={{ openProfile, closeProfile: vi.fn() }}>
        <Routes>
          <Route path="/friends" element={<FriendsBody />} />
          <Route path="*" element={null} />
        </Routes>
        <Where />
      </UserProfileContext.Provider>
    </KitProvider>,
    { routerProps: { initialEntries: [path] } },
  );
}

const where = () => screen.getByTestId('where').textContent;

beforeEach(() => {
  calls.length = 0;
  openProfile.mockReset();
  friendsStatus = 200;
  friends = [
    { ...user('u-aiko', 'aiko'), friendshipId: 'f-aiko' },
    { ...user('u-chlo', 'chlo', { status: 'painting minis' }), friendshipId: 'f-chlo' },
    { ...user('u-diego', 'diego', { displayName: 'Diego', lastSeen: ago(2 * HOUR) }), friendshipId: 'f-diego' },
  ];
  online = ['u-aiko', 'u-chlo'];
  pending = {
    received: [{ id: 'r-tom', userAId: 'u-tom', userBId: 'me', status: 'PENDING', createdAt: ago(HOUR), userA: user('u-tom', 'tomatillo'), userB: ME }],
    sent: [{ id: 'r-low', userAId: 'me', userBId: 'u-low', status: 'PENDING', createdAt: ago(72 * HOUR), userA: ME, userB: user('u-low', 'lowpoly') }],
  };
  blocked = [user('u-troll', 'troll')];
  search = [user('u-tom', 'tomatillo'), user('u-tomb', 'tomb.raider'), user('u-low', 'lowpoly'), user('u-aiko', 'aiko'), user('me', 'alexk')];
  const record = (label: string) => () => {
    calls.push(label);
    return HttpResponse.json({});
  };
  server.use(
    http.get(`${API}/friends`, () =>
      friendsStatus === 200 ? HttpResponse.json(friends) : HttpResponse.json({ message: 'nope' }, { status: friendsStatus }),
    ),
    http.get(`${API}/friends/requests`, () => HttpResponse.json(pending)),
    http.get(`${API}/users/blocked`, () => HttpResponse.json(blocked)),
    http.get(`${API}/users/search`, () => HttpResponse.json(search)),
    http.get(`${API}/presence/users/bulk`, () => HttpResponse.json({ presence: Object.fromEntries(online.map((id) => [id, true])) })),
    http.get(`${API}/instance/settings/public`, () => HttpResponse.json({ name: 'moss.social', registrationMode: 'INVITE_ONLY' })),
    http.post(`${API}/friends/request/:userId`, ({ params }) => record(`send ${params.userId}`)()),
    http.post(`${API}/friends/accept/:id`, ({ params }) => record(`accept ${params.id}`)()),
    http.delete(`${API}/friends/decline/:id`, ({ params }) => record(`decline ${params.id}`)()),
    http.delete(`${API}/friends/cancel/:id`, ({ params }) => record(`cancel ${params.id}`)()),
    http.delete(`${API}/friends/:id`, ({ params }) => record(`remove ${params.id}`)()),
    http.post(`${API}/users/block/:userId`, ({ params }) => record(`block ${params.userId}`)()),
    http.delete(`${API}/users/block/:userId`, ({ params }) => record(`unblock ${params.userId}`)()),
    http.post(`${API}/direct-messages`, () => HttpResponse.json({ id: 'dm-new' })),
  );
});

describe('The Friends page', () => {
  it('shows the online friends under the instance, with their lines; idle and offline friends are not there', async () => {
    renderFriends();
    const section = await screen.findByRole('region', { name: 'moss.social' });
    expect(within(section).getByRole('button', { name: /Message aiko.*online/ })).toBeInTheDocument();
    expect(within(section).getByText('Online')).toBeInTheDocument();
    expect(within(section).getByText('painting minis')).toBeInTheDocument();
    expect(screen.queryByText('Diego')).not.toBeInTheDocument();
    expect(screen.getByRole('tab', { name: /Online/ })).toHaveAttribute('aria-selected', 'true');
  });

  it('All lists offline friends too, with when they were last seen', async () => {
    renderFriends('/friends?tab=all');
    expect(await screen.findByText('Diego')).toBeInTheDocument();
    expect(screen.getByText('Seen 2h ago')).toBeInTheDocument();
  });

  it('a tab changes the URL in place', async () => {
    const { user: u } = renderFriends();
    await screen.findByText('aiko');
    await u.click(screen.getByRole('tab', { name: /Pending/ }));
    expect(where()).toBe('/friends?tab=pending');
    await u.click(screen.getByRole('tab', { name: /Blocked/ }));
    expect(where()).toBe('/friends?tab=blocked');
    expect(await screen.findByText('troll')).toBeInTheDocument();
  });

  it('Pending lists Incoming and Sent, and its tab counts incoming only', async () => {
    const { user: u } = renderFriends('/friends?tab=pending');
    const incoming = await screen.findByRole('region', { name: 'Incoming' });
    expect(within(incoming).getByText('tomatillo')).toBeInTheDocument();
    // An hour ago is "yesterday" just after midnight; the day words themselves are tested in data/friends.
    expect(within(incoming).getByText(/^moss\.social · (today|yesterday)$/)).toBeInTheDocument();
    const sent = screen.getByRole('region', { name: 'Sent' });
    expect(within(sent).getByText('moss.social · 3 days ago')).toBeInTheDocument();
    expect(screen.getByRole('tab', { name: /Pending/ })).toHaveTextContent('1');

    await u.click(screen.getByRole('button', { name: 'Accept tomatillo' }));
    await waitFor(() => expect(calls).toContain('accept r-tom'));
    await u.click(screen.getByRole('button', { name: 'Decline tomatillo' }));
    await waitFor(() => expect(calls).toContain('decline r-tom'));
    await u.click(screen.getByRole('button', { name: 'Cancel the request to lowpoly' }));
    await waitFor(() => expect(calls).toContain('cancel r-low'));
  });

  it('Unblock unblocks', async () => {
    const { user: u } = renderFriends('/friends?tab=blocked');
    await u.click(await screen.findByRole('button', { name: 'Unblock troll' }));
    await waitFor(() => expect(calls).toContain('unblock u-troll'));
  });

  it("a friend's row opens the conversation", async () => {
    const { user: u } = renderFriends();
    await u.click(await screen.findByRole('button', { name: 'Message chlo, online' }));
    await waitFor(() => expect(where()).toBe('/direct-messages/dm-new'));
  });

  it('More opens the profile, removes after a question, and blocks after a question that says they leave your friends', async () => {
    const { user: u } = renderFriends();
    await u.click(await screen.findByRole('button', { name: 'More for chlo' }));
    await u.click(await screen.findByRole('menuitem', { name: 'View profile' }));
    expect(openProfile).toHaveBeenCalledWith('u-chlo');

    await u.click(screen.getByRole('button', { name: 'More for chlo' }));
    await u.click(await screen.findByRole('menuitem', { name: 'Remove friend' }));
    const removeDialog = await screen.findByRole('dialog', { name: 'Remove chlo?' });
    await u.click(within(removeDialog).getByRole('button', { name: 'Remove friend' }));
    await waitFor(() => expect(calls).toContain('remove f-chlo'));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    await u.click(screen.getByRole('button', { name: 'More for aiko' }));
    await u.click(await screen.findByRole('menuitem', { name: 'Block' }));
    const blockDialog = await screen.findByRole('dialog', { name: 'Block aiko?' });
    expect(within(blockDialog).getByText(/They'll be removed from your friends\./)).toBeInTheDocument();
    await u.click(within(blockDialog).getByRole('button', { name: 'Block' }));
    // One call: the server ends the friendship with the block.
    await waitFor(() => expect(calls).toContain('block u-aiko'));
    expect(calls).not.toContain('remove f-aiko');
  });

  it('Add friend is pushed, searches, and shows where you stand with each match (yourself left out)', async () => {
    const { user: u } = renderFriends();
    await u.click(await screen.findByRole('button', { name: 'Add friend' }));
    expect(where()).toBe('/friends?add=1');
    expect(screen.getByRole('heading', { name: 'Add friend' })).toBeInTheDocument();
    const field = screen.getByRole('searchbox', { name: 'Search by username' });
    await waitFor(() => expect(field).toHaveFocus());
    await u.type(field, 'tom');

    const results = await screen.findByRole('region', { name: '4 people on moss.social' }, { timeout: 3000 });
    expect(within(results).getByText('Sent you a request')).toBeInTheDocument();
    expect(within(results).getByText('Request sent')).toBeInTheDocument();
    expect(within(results).getByText('Friends')).toBeInTheDocument();
    expect(within(results).queryByText('alexk')).not.toBeInTheDocument();

    await u.click(within(results).getByRole('button', { name: 'Send request to tomb.raider' }));
    await waitFor(() => expect(calls).toContain('send u-tomb'));
    await u.click(within(results).getByRole('button', { name: 'Accept tomatillo' }));
    await waitFor(() => expect(calls).toContain('accept r-tom'));

    // The requests still waiting, below the search.
    expect(within(screen.getByRole('region', { name: 'Waiting for an answer' })).getByText('lowpoly')).toBeInTheDocument();
  });

  it('each tab has its empty state; All offers Add friend', async () => {
    friends = [];
    pending = { received: [], sent: [] };
    blocked = [];
    const { user: u } = renderFriends();
    // With no friends at all, Online says what All says.
    expect(await screen.findByRole('heading', { name: 'No friends yet' })).toBeInTheDocument();
    expect(screen.getAllByRole('button', { name: 'Add friend' })).toHaveLength(2);
    await u.click(screen.getByRole('tab', { name: /All/ }));
    expect(await screen.findByRole('heading', { name: 'No friends yet' })).toBeInTheDocument();
    expect(screen.getAllByRole('button', { name: 'Add friend' })).toHaveLength(2);
    await u.click(screen.getByRole('tab', { name: /Pending/ }));
    expect(await screen.findByRole('heading', { name: 'No pending requests' })).toBeInTheDocument();
    await u.click(screen.getByRole('tab', { name: /Blocked/ }));
    expect(await screen.findByRole('heading', { name: "You haven't blocked anyone" })).toBeInTheDocument();
  });

  it('the filter narrows the list and says when nobody matches', async () => {
    const { user: u } = renderFriends('/friends?tab=all');
    await screen.findByText('Diego');
    await u.type(screen.getByRole('searchbox', { name: 'Search friends' }), 'die');
    expect(screen.queryByText('aiko')).not.toBeInTheDocument();
    expect(screen.getByText('Diego')).toBeInTheDocument();
    await u.type(screen.getByRole('searchbox', { name: 'Search friends' }), 'zzz');
    expect(screen.getByText('No one matches “diezzz”')).toBeInTheDocument();
  });

  it('a failed load says so with Try again', async () => {
    friendsStatus = 500;
    renderFriends();
    expect(await screen.findByText("Couldn't load your friends")).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /Try again/ })).toBeInTheDocument();
  });
});
