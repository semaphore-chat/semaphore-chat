/** A person's profile by address (`/profile/:userId`, #848 C5): its states, its way back, and your own id. */
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { useLayoutEffect } from 'react';
import { act, screen, waitFor } from '@testing-library/react';
import { delay, http, HttpResponse } from 'msw';
import { HashRouter, Route, Routes, useLocation, useNavigate, type NavigateFunction } from 'react-router-dom';
import { server } from '../../msw/server';
import { createUser, renderWithProviders } from '../../test-utils';
import { KitProvider } from '../../../kit';
import { ToastRegion } from '../../../kit/display/ToastRegion';
import { FileCacheProvider } from '../../../contexts/AvatarCacheContext';
import { ProfileScreenBody } from '../../../shell/lounge/screens/ProfileScreen';
import { forgetRouteMemory, notePathname } from '../../../shell/routeMemory';
import type { ClipResponseDto } from '../../../api-client/types.gen';

vi.mock('../../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});

const API = 'http://localhost:3000/api';
let broken: boolean;

beforeEach(() => {
  forgetRouteMemory();
  window.history.replaceState(null, '', '#/');
  broken = true;
  server.use(
    http.get(`${API}/livekit/clips/user/:userId`, () => HttpResponse.json<ClipResponseDto[]>([])),
    http.get(`${API}/users/profile`, () => HttpResponse.json(createUser({ id: 'current-user-1', username: 'testuser' }))),
    http.get(`${API}/users/:id`, async ({ params }) => {
      if (params.id === 'u-slow') await delay('infinite');
      if (params.id === 'u-gone') return HttpResponse.json({ statusCode: 404, message: 'User not found' }, { status: 404 });
      if (params.id === 'u-broken' && broken) return HttpResponse.json({ message: 'nope' }, { status: 500 });
      return HttpResponse.json(createUser({ id: String(params.id), username: 'aiko', displayName: 'Aiko' }));
    }),
    http.get(`${API}/presence/user/:id`, ({ params }) => HttpResponse.json({ userId: params.id, isOnline: true })),
    http.get(`${API}/friends/status/:id`, () => HttpResponse.json({ status: null, direction: null, friendshipId: null })),
    http.post(`${API}/direct-messages`, () => HttpResponse.json({ id: 'dm-7' }, { status: 201 })),
  );
});

let navigate: NavigateFunction;

function Where() {
  navigate = useNavigate();
  const location = useLocation();
  useLayoutEffect(() => notePathname(location.pathname), [location.pathname]);
  return <output data-testid="where">{location.pathname}</output>;
}

/** On the hash router, as the app: its Back reads the router's index in `history.state`. */
function show(userId: string, from = `/profile/${userId}`) {
  window.history.replaceState(null, '', `#${from}`);
  return renderWithProviders(
    <HashRouter>
      <FileCacheProvider>
        <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
          <Routes>
            <Route path="/profile/:userId" element={<ProfileScreenBody params={{ userId }} />} />
            <Route path="*" element={null} />
          </Routes>
          <ToastRegion />
          <Where />
        </KitProvider>
      </FileCacheProvider>
    </HashRouter>,
    { withRouter: false },
  );
}

const where = () => screen.getByTestId('where').textContent;

describe('the profile screen', () => {
  it('shows the profile and its actions; Message opens the conversation', async () => {
    const { user } = show('u-aiko');
    expect(screen.getByRole('heading', { name: 'Profile', level: 1 })).toBeInTheDocument();
    expect(await screen.findByRole('heading', { name: 'Aiko' })).toBeInTheDocument();
    expect(await screen.findByRole('button', { name: 'Add friend' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Message' }));
    await waitFor(() => expect(where()).toBe('/direct-messages/dm-7'));
  });

  it('while it loads', () => {
    show('u-slow');
    expect(screen.getByRole('status', { name: 'Loading profile' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Back' })).toBeInTheDocument();
  });

  it('a user that does not exist', async () => {
    show('u-gone');
    expect(await screen.findByRole('heading', { name: 'User not found' })).toBeInTheDocument();
  });

  it('a failed load can be tried again', async () => {
    const { user } = show('u-broken');
    const retry = await screen.findByRole('button', { name: 'Try again' });
    broken = false;
    await user.click(retry);
    expect(await screen.findByRole('heading', { name: 'Aiko' })).toBeInTheDocument();
  });

  it('Back with nothing before it goes to the inbox', async () => {
    const { user } = show('u-aiko');
    await user.click(screen.getByRole('button', { name: 'Back' }));
    expect(where()).toBe('/direct-messages');
  });

  it('Back after another screen returns to it', async () => {
    const { user } = show('u-aiko', '/friends');
    await act(() => navigate('/profile/u-aiko'));
    await user.click(screen.getByRole('button', { name: 'Back' }));
    await waitFor(() => expect(where()).toBe('/friends'));
  });

  it('Back after a plain link (an entry the router did not number) returns to the screen before', async () => {
    const { user } = show('u-aiko', '/friends');
    act(() => {
      window.location.hash = '#/profile/u-aiko';
    });
    await waitFor(() => expect(where()).toBe('/profile/u-aiko'));
    await user.click(screen.getByRole('button', { name: 'Back' }));
    await waitFor(() => expect(where()).toBe('/friends'));
  });

  it("Back on the first entry, after the browser's Back, goes to the inbox", async () => {
    const { user } = show('u-aiko');
    await user.click(await screen.findByRole('button', { name: 'Message' }));
    await waitFor(() => expect(where()).toBe('/direct-messages/dm-7'));
    act(() => window.history.back());
    await waitFor(() => expect(where()).toBe('/profile/u-aiko'));
    await user.click(screen.getByRole('button', { name: 'Back' }));
    await waitFor(() => expect(where()).toBe('/direct-messages'));
  });

  it('your own id is Settings > Profile', async () => {
    show('current-user-1');
    await waitFor(() => expect(where()).toBe('/settings/profile'));
    expect(screen.queryByRole('button', { name: 'Edit profile' })).not.toBeInTheDocument();
  });
});
