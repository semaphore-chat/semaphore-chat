/**
 * The shell's profile Sheet (#848 C4, U2): `LoungeProfileProvider` answers `UserProfileContext`, so every opener
 * in the Lounge (members rows, message authors, the voice tile menu, the account menu) opens the kit Sheet instead of
 * the old dialog.
 */
import { useContext } from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import { delay, http, HttpResponse } from 'msw';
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
let membershipReads: string[];
let clipReads: string[];
let clips: unknown[];
const chunk = vi.hoisted(() => ({ broken: false }));
// A chunk that could not be loaded reads, to the boundary around it, as a component that throws.
vi.mock('../../../shell/lounge/pieces/replay/PublicClips', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../../shell/lounge/pieces/replay/PublicClips')>();
  return {
    default: (props: Parameters<typeof actual.default>[0]) => {
      if (chunk.broken) throw new Error('Failed to fetch dynamically imported module');
      return <actual.default {...props} />;
    },
  };
});
/** While set, the member entry waits for it. */
let slowMembership: Promise<void> | null;

const role = (name: string, position: number, isDefault = false) => ({
  id: `r-${name}`,
  name,
  position,
  isDefault,
  actions: [],
  createdAt: '2026-01-01T00:00:00.000Z',
});

beforeEach(() => {
  friendRequests = [];
  membershipReads = [];
  clipReads = [];
  clips = [];
  chunk.broken = false;
  slowMembership = null;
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
    http.get(`${API}/membership/community/:communityId/user/:userId`, async ({ params }) => {
      membershipReads.push(`${String(params.communityId)}/${String(params.userId)}`);
      if (slowMembership) await slowMembership;
      if (params.userId !== 'u-aiko') return HttpResponse.json({ statusCode: 404, message: 'Membership not found' }, { status: 404 });
      return HttpResponse.json({
        id: 'm-1',
        userId: 'u-aiko',
        communityId: params.communityId,
        joinedAt: '2025-03-14T12:00:00.000Z',
        // The server's order; the default Member role is never shown.
        roles: [role('Moderator', 5), role('Member', 100, true), role('Admin', 1), role('Community Admin', 10, true)],
      });
    }),
    http.get(`${API}/presence/user/:id`, ({ params }) => HttpResponse.json({ userId: params.id, isOnline: true })),
    http.get(`${API}/livekit/clips/user/:userId`, ({ params }) => {
      clipReads.push(String(params.userId));
      return HttpResponse.json(clips);
    }),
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

function show(id: string, at = '/community/c-1/channel/ch-1') {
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
    { routerProps: { initialEntries: [at] } },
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

  it('shows their public clips under the profile, and none under your own', async () => {
    clips = [
      { id: 'c-1', fileId: 'f-1', durationSeconds: 30, isPublic: true, capturedAt: '2026-03-01T00:00:00Z', sizeBytes: 1, filename: 'boss.mp4', name: 'boss.mp4', hasThumbnail: false, hasVoices: false },
    ];
    const { user, unmount } = show('u-aiko');
    await user.click(screen.getByRole('button', { name: 'open u-aiko' }));
    expect(await within(sheet()).findByRole('heading', { name: 'boss.mp4' })).toBeInTheDocument();
    expect(within(sheet()).getByRole('heading', { name: 'Public clips' })).toBeInTheDocument();
    expect(clipReads).toEqual(['u-aiko']);
    unmount();

    const own = show('current-user-1');
    await own.user.click(screen.getByRole('button', { name: 'open current-user-1' }));
    await within(sheet()).findByRole('button', { name: 'Edit profile' });
    expect(within(sheet()).queryByText('Public clips')).toBeNull();
    expect(clipReads).toEqual(['u-aiko']);
  });

  it('says nothing about clips for someone with no public ones', async () => {
    const { user } = show('u-aiko');
    await user.click(screen.getByRole('button', { name: 'open u-aiko' }));
    await within(sheet()).findByRole('heading', { name: 'Aiko' });
    await waitFor(() => expect(clipReads).toEqual(['u-aiko']));
    await delay(50);
    expect(within(sheet()).queryByText('Public clips')).toBeNull();
    expect(within(sheet()).queryByText(/No clips yet/)).toBeNull();
  });

  it('keeps the profile when the clips could not load, and offers a retry', async () => {
    chunk.broken = true;
    const { user } = show('u-aiko');
    await user.click(screen.getByRole('button', { name: 'open u-aiko' }));
    expect(await within(sheet()).findByText("Couldn't load clips.")).toBeInTheDocument();
    expect(within(sheet()).getByRole('heading', { name: 'Aiko' })).toBeInTheDocument();
    chunk.broken = false;
    await user.click(within(sheet()).getByRole('button', { name: 'Try again' }));
    await waitFor(() => expect(within(sheet()).queryByText("Couldn't load clips.")).toBeNull());
  });

  it('Message opens the conversation and closes the Sheet', async () => {
    const { user } = show('u-aiko');
    await user.click(screen.getByRole('button', { name: 'open u-aiko' }));
    await user.click(await within(sheet()).findByRole('button', { name: 'Message' }));
    await waitFor(() => expect(screen.getByTestId('where')).toHaveTextContent('/direct-messages/dm-7'));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });

  it('says when the conversation cannot be opened, and keeps the Sheet', async () => {
    server.use(http.post(`${API}/direct-messages`, () => HttpResponse.json({ message: 'nope' }, { status: 500 })));
    const { user } = show('u-aiko');
    await user.click(screen.getByRole('button', { name: 'open u-aiko' }));
    await user.click(await within(sheet()).findByRole('button', { name: 'Message' }));
    // Twice: the toast, and its announcement.
    expect((await screen.findAllByText("Couldn't open the conversation. Try again.")).length).toBeGreaterThan(0);
    expect(sheet()).toBeInTheDocument();
    expect(screen.getByTestId('where')).toHaveTextContent('/community/c-1/channel/ch-1');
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

  it('in a community, shows when they joined and every role but the default one, highest first', async () => {
    const { user } = show('u-aiko');
    await user.click(screen.getByRole('button', { name: 'open u-aiko' }));
    const roles = await within(sheet()).findByRole('list', { name: 'Roles' });
    expect(within(roles).getAllByRole('listitem').map((item) => item.textContent)).toEqual(['Admin', 'Moderator', 'Community Admin']);
    expect(within(sheet()).getByRole('heading', { name: 'Roles' })).toBeInTheDocument();
    expect(within(sheet()).getByRole('heading', { name: 'Member since' })).toBeInTheDocument();
    expect(within(sheet()).getByText(new Date('2025-03-14T12:00:00.000Z').toLocaleDateString(undefined, { day: 'numeric', month: 'short', year: 'numeric' }))).toBeInTheDocument();
    expect(membershipReads).toEqual(['c-1/u-aiko']);
  });

  it('holds the skeleton until the member entry is answered too, so nothing moves when it lands', async () => {
    let answer!: () => void;
    slowMembership = new Promise((resolve) => {
      answer = resolve;
    });
    const { user } = show('u-aiko');
    await user.click(screen.getByRole('button', { name: 'open u-aiko' }));
    await waitFor(() => expect(membershipReads).toEqual(['c-1/u-aiko']));
    // The profile itself has answered by now; the Sheet still shows only the skeleton.
    await delay(50);
    expect(within(sheet()).getByRole('status', { name: 'Loading profile' })).toBeInTheDocument();
    expect(within(sheet()).queryByRole('heading', { name: 'Aiko' })).toBeNull();
    answer();
    expect(await within(sheet()).findByRole('heading', { name: 'Aiko' })).toBeInTheDocument();
    expect(within(sheet()).getByRole('heading', { name: 'Roles' })).toBeInTheDocument();
    expect(within(sheet()).queryByRole('status', { name: 'Loading profile' })).toBeNull();
  });

  it('outside a community, and for someone who is not a member, there are no roles and no Member since', async () => {
    const dm = show('u-aiko', '/direct-messages/dm-1');
    await dm.user.click(screen.getByRole('button', { name: 'open u-aiko' }));
    await within(sheet()).findByRole('heading', { name: 'Aiko' });
    expect(within(sheet()).queryByRole('heading', { name: 'Roles' })).toBeNull();
    expect(within(sheet()).queryByRole('heading', { name: 'Member since' })).toBeNull();
    expect(membershipReads).toEqual([]);
    dm.unmount();

    const stranger = show('u-other');
    await stranger.user.click(screen.getByRole('button', { name: 'open u-other' }));
    await within(sheet()).findByRole('heading', { name: 'Aiko' });
    await waitFor(() => expect(membershipReads).toEqual(['c-1/u-other']));
    expect(within(sheet()).queryByRole('heading', { name: 'Roles' })).toBeNull();
    expect(within(sheet()).queryByRole('heading', { name: 'Member since' })).toBeNull();
  });

  it('Close closes it', async () => {
    const { user } = show('u-aiko');
    await user.click(screen.getByRole('button', { name: 'open u-aiko' }));
    await within(sheet()).findByRole('heading', { name: 'Aiko' });
    await user.click(within(sheet()).getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  });
});
