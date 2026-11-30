/**
 * The new shell's profile Sheet (#848 C4, U2): `LoungeProfileProvider` answers `UserProfileContext`, so every opener
 * in the Lounge (members rows, message authors, the voice tile menu, the account menu) opens the kit Sheet instead of
 * the old dialog.
 */
import { useContext } from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import { http, HttpResponse } from 'msw';
import { useLocation } from 'react-router-dom';
import { server } from '../../msw/server';
import { createUser, renderWithProviders } from '../../test-utils';
import { KitProvider } from '../../../kit';
import { FileCacheProvider } from '../../../contexts/AvatarCacheContext';
import { ToastRegion } from '../../../kit/display/ToastRegion';
import { UserProfileContext } from '../../../contexts/UserProfileContext';
import { LoungeProfileProvider } from '../../../shell/lounge/pieces/profile/LoungeProfileProvider';

vi.mock('../../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});

const API = 'http://localhost:3000/api';
let friendRequests: string[];

beforeEach(() => {
  friendRequests = [];
  let friendship: Record<string, unknown> = { status: null, direction: null, friendshipId: null };
  server.use(
    // `/users/profile` is yours (the current user's); every other id is someone's profile.
    http.get(`${API}/users/profile`, () => HttpResponse.json(createUser({ id: 'current-user-1', username: 'testuser', displayName: 'Test User' }))),
    http.get(`${API}/users/:id`, ({ params }) => {
      if (params.id === 'u-gone') return HttpResponse.json({ statusCode: 404, message: 'User not found' }, { status: 404 });
      if (params.id === 'u-broken') return HttpResponse.json({ message: 'nope' }, { status: 500 });
      const own = params.id === 'current-user-1';
      return HttpResponse.json({
        // Fields the server never sends for someone else; the view must not show them even if it did.
        ...createUser({
          id: String(params.id),
          username: own ? 'testuser' : 'aiko',
          displayName: own ? 'Test User' : 'Aiko',
          status: 'Mixing the new single',
          bio: 'Line one\nLine two',
          email: 'secret@example.com',
        }),
      });
    }),
    http.get(`${API}/presence/user/:id`, ({ params }) => HttpResponse.json({ userId: params.id, isOnline: true })),
    http.get(`${API}/friends/status/:id`, () => HttpResponse.json(friendship)),
    http.post(`${API}/friends/request/:id`, ({ params }) => {
      friendRequests.push(String(params.id));
      friendship = { status: 'PENDING', direction: 'sent', friendshipId: 'f-1' };
      return HttpResponse.json({ id: 'f-1', status: 'PENDING' }, { status: 201 });
    }),
    http.post(`${API}/direct-messages`, () => HttpResponse.json({ id: 'dm-7' }, { status: 201 })),
  );
});

function Opener({ id }: { id: string }) {
  const profile = useContext(UserProfileContext);
  return (
    <button type="button" onClick={() => profile?.openProfile(id)}>
      {`open ${id}`}
    </button>
  );
}

function Where() {
  return <output data-testid="where">{useLocation().pathname}</output>;
}

function show(id: string) {
  return renderWithProviders(
    <FileCacheProvider>
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <LoungeProfileProvider>
        <Opener id={id} />
      </LoungeProfileProvider>
      <Where />
      <ToastRegion />
    </KitProvider>
    </FileCacheProvider>,
    { routerProps: { initialEntries: ['/community/c-1/channel/ch-1'] } },
  );
}

const sheet = () => screen.getByRole('dialog', { name: 'Profile' });

describe('LoungeProfileProvider and ProfileSheet', () => {
  it('opens someone’s profile: name, handle, presence, status and bio, never a private field', async () => {
    const { user } = show('u-aiko');
    expect(screen.queryByRole('dialog')).toBeNull();
    await user.click(screen.getByRole('button', { name: 'open u-aiko' }));
    expect(await within(sheet()).findByRole('heading', { name: 'Aiko' })).toBeInTheDocument();
    expect(within(sheet()).getByText('@aiko')).toBeInTheDocument();
    expect(within(sheet()).getByText('Mixing the new single')).toBeInTheDocument();
    expect(within(sheet()).getByText(/Line one\s+Line two/)).toBeInTheDocument();
    expect(await within(sheet()).findByRole('img', { name: 'Aiko, online' })).toBeInTheDocument();
    expect(sheet()).not.toHaveTextContent('secret@example.com');
  });

  it('Message opens the conversation and closes the Sheet', async () => {
    const { user } = show('u-aiko');
    await user.click(screen.getByRole('button', { name: 'open u-aiko' }));
    await user.click(await within(sheet()).findByRole('button', { name: 'Message' }));
    await waitFor(() => expect(screen.getByTestId('where')).toHaveTextContent('/direct-messages/dm-7'));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });

  it('Add friend sends a request, then offers to cancel it', async () => {
    const { user } = show('u-aiko');
    await user.click(screen.getByRole('button', { name: 'open u-aiko' }));
    await user.click(await within(sheet()).findByRole('button', { name: 'Add friend' }));
    expect(await within(sheet()).findByRole('button', { name: 'Cancel friend request' })).toBeInTheDocument();
    expect(friendRequests).toEqual(['u-aiko']);
  });

  it('your own profile offers Edit profile (to Settings > Profile), not Message or a friend button', async () => {
    const { user } = show('current-user-1');
    await user.click(screen.getByRole('button', { name: 'open current-user-1' }));
    await user.click(await within(sheet()).findByRole('button', { name: 'Edit profile' }));
    expect(screen.queryByRole('button', { name: 'Message' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Add friend' })).toBeNull();
    await waitFor(() => expect(screen.getByTestId('where')).toHaveTextContent('/settings/profile'));
  });

  it('says when the person does not exist, and offers a retry when loading fails', async () => {
    const gone = show('u-gone');
    await gone.user.click(screen.getByRole('button', { name: 'open u-gone' }));
    expect(await within(sheet()).findByRole('heading', { name: 'User not found' })).toBeInTheDocument();
    gone.unmount();

    const broken = show('u-broken');
    await broken.user.click(screen.getByRole('button', { name: 'open u-broken' }));
    expect(await within(sheet()).findByText("Couldn't load this profile.")).toBeInTheDocument();
    expect(within(sheet()).getByRole('button', { name: 'Try again' })).toBeInTheDocument();
  });

  it('Close closes it', async () => {
    const { user } = show('u-aiko');
    await user.click(screen.getByRole('button', { name: 'open u-aiko' }));
    await within(sheet()).findByRole('heading', { name: 'Aiko' });
    await user.click(within(sheet()).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });
});
