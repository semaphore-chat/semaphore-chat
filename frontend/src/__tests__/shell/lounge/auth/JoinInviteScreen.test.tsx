/**
 * The Lounge's invite screen (shell/lounge/auth/JoinInviteScreen.tsx): the
 * lookup still loading, a code that cannot be used, a signed-in member
 * accepting (and being refused), and a signed-out visitor registering through
 * the code or leaving for sign-in with the way back.
 */
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { screen, waitFor } from '@testing-library/react';
import type { UserEvent } from '@testing-library/user-event';
import { Route, Routes, useLocation } from 'react-router-dom';
import { http, HttpResponse } from 'msw';
import { ErrorCode } from '@semaphore-chat/shared';
import { server } from '../../../msw/server';
import { renderWithProviders } from '../../../test-utils';
import { KitProvider } from '../../../../kit';
import { JoinInviteScreen } from '../../../../shell/lounge/auth/JoinInviteScreen';
import { getAccessToken, clearTokens, setAccessToken } from '../../../../utils/tokenService';

const BASE_URL = 'http://localhost:3000';

vi.mock('../../../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});

const INVITE_URL = `${BASE_URL}/api/invite/public/:code`;
const ACCEPT_URL = `${BASE_URL}/api/invite/:code/accept`;

const usableInvite = {
  code: 'abc123',
  uses: 2,
  maxUses: 10,
  validUntil: '2999-01-01T00:00:00.000Z',
  disabled: false,
  createdBy: { username: 'owner' },
};

function Here() {
  const location = useLocation();
  const state = location.state as { returnTo?: string } | null;
  return <div data-testid="here">{`${location.pathname}|${state?.returnTo ?? ''}`}</div>;
}

const signedOutRefresh = http.post(`${BASE_URL}/api/auth/refresh`, () =>
  HttpResponse.json({ message: 'Unauthorized' }, { status: 401 }),
);

const inviteLookup = (body: Record<string, unknown>, status = 200) =>
  http.get(INVITE_URL, () => HttpResponse.json(body, { status }));

function renderJoin() {
  return renderWithProviders(
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <Routes>
        <Route path="/join/:inviteCode" element={<JoinInviteScreen />} />
        <Route path="/community/:communityId" element={<Here />} />
        <Route path="/login" element={<Here />} />
        <Route path="/" element={<Here />} />
        <Route path="*" element={<Here />} />
      </Routes>
    </KitProvider>,
    { routerProps: { initialEntries: ['/join/abc123'] } },
  );
}

async function fillRegister(user: UserEvent) {
  await user.type(await screen.findByLabelText('Username'), 'newcomer');
  await user.type(screen.getByLabelText('Email'), 'newcomer@example.com');
  await user.type(screen.getByLabelText('Password'), 'long-enough-password');
  await user.type(screen.getByLabelText('Confirm password'), 'long-enough-password');
  await user.click(screen.getByRole('button', { name: 'Join the community' }));
}

beforeEach(() => {
  clearTokens();
  localStorage.clear();
  server.use(signedOutRefresh);
});

describe('the invite lookup', () => {
  it('shows a skeleton card while it loads, and no form', async () => {
    server.use(
      http.get(INVITE_URL, async () => {
        await new Promise(() => {});
      }),
    );
    renderJoin();

    expect(screen.getByRole('status', { name: 'Loading invite' })).toBeInTheDocument();
    expect(screen.queryByLabelText('Username')).toBeNull();
    expect(screen.queryByRole('button', { name: 'Accept invite' })).toBeNull();
  });

  it('an unknown code shows the invalid invite with a way home', async () => {
    server.use(
      inviteLookup(
        { statusCode: 404, message: 'This invite link is invalid.', errorCode: ErrorCode.INVITE_NOT_FOUND },
        404,
      ),
    );
    const { user } = renderJoin();

    expect(await screen.findByText('This invite link is invalid or has expired.')).toBeInTheDocument();
    expect(screen.queryByLabelText('Username')).toBeNull();
    await user.click(screen.getByRole('button', { name: 'Go to Semaphore' }));
    expect(screen.getByTestId('here')).toHaveTextContent('/|');
  });

  it('an expired invite says it expired', async () => {
    server.use(
      inviteLookup(
        { statusCode: 404, message: 'This invite has expired.', errorCode: ErrorCode.INVITE_EXPIRED },
        404,
      ),
    );
    renderJoin();

    expect(await screen.findByText('This invite has expired.')).toBeInTheDocument();
  });

  it('an exhausted invite says it ran out of uses', async () => {
    server.use(
      inviteLookup(
        {
          statusCode: 404,
          message: 'This invite has reached its maximum number of uses.',
          errorCode: ErrorCode.INVITE_EXHAUSTED,
        },
        404,
      ),
    );
    renderJoin();

    expect(
      await screen.findByText('This invite has reached its maximum number of uses.'),
    ).toBeInTheDocument();
  });

  it.each([
    ['disabled', { disabled: true }, 'This invite has been disabled.'],
    [
      'used up',
      { uses: 10, maxUses: 10 },
      'This invite has reached its maximum number of uses.',
    ],
  ])(
    'an invite that is %s is unusable even when the server answers',
    async (_label, overrides, reason) => {
      server.use(inviteLookup({ ...usableInvite, ...overrides }));
      renderJoin();

      expect(await screen.findByText(reason)).toBeInTheDocument();
    },
  );
});

describe('signed in', () => {
  it('shows who invited you, the uses and the expiry, then accepts into the first community', async () => {
    setAccessToken('access-token');
    server.use(
      inviteLookup(usableInvite),
      http.post(ACCEPT_URL, () =>
        HttpResponse.json({
          joined: [{ id: 'community-1', name: 'One' }],
          skipped: [],
        }),
      ),
    );
    const { user } = renderJoin();

    expect(await screen.findByText("You've been invited by @owner")).toBeInTheDocument();
    expect(screen.getByText('2 of 10 uses')).toBeInTheDocument();
    expect(screen.getByText(/^Expires /)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Accept invite' }));
    await waitFor(() => expect(screen.getByTestId('here')).toHaveTextContent('/community/community-1|'));
  });

  it("shows the server's message when the accept is refused", async () => {
    setAccessToken('access-token');
    server.use(
      inviteLookup(usableInvite),
      http.post(ACCEPT_URL, () =>
        HttpResponse.json(
          { statusCode: 404, message: 'No invite found for the provided code.' },
          { status: 404 },
        ),
      ),
    );
    const { user } = renderJoin();

    await user.click(await screen.findByRole('button', { name: 'Accept invite' }));
    expect(await screen.findByRole('alert')).toHaveTextContent(
      'No invite found for the provided code.',
    );
    expect(screen.queryByTestId('here')).toBeNull();
  });
});

describe('signed out', () => {
  it('registers through the code in the link, which is never a field, and lands home', async () => {
    const bodies: Record<string, unknown>[] = [];
    server.use(
      inviteLookup(usableInvite),
      http.post(`${BASE_URL}/api/users`, async ({ request }) => {
        bodies.push((await request.json()) as Record<string, unknown>);
        return HttpResponse.json({ id: 'u1', username: 'newcomer' });
      }),
    );
    const { user } = renderJoin();

    expect(await screen.findByText("You've been invited by @owner")).toBeInTheDocument();
    expect(screen.queryByLabelText(/^Invite code/)).toBeNull();
    await fillRegister(user);

    await waitFor(() => expect(screen.getByTestId('here')).toHaveTextContent('/|'));
    expect(bodies[0]).toMatchObject({ code: 'abc123' });
    expect(getAccessToken()).toBe('mock-access-token');
  });

  it('sends the sign-in link with the way back to the invite', async () => {
    server.use(inviteLookup(usableInvite));
    const { user } = renderJoin();

    await user.click(
      await screen.findByRole('button', { name: 'Already have an account? Sign in' }),
    );
    expect(screen.getByTestId('here')).toHaveTextContent('/login|/join/abc123');
  });
});

describe('a custom link that cannot make an account', () => {
  const link = { code: 'our-name', uses: 4, maxUses: null, validUntil: null, disabled: false, createdBy: null, allowsSignUp: false };
  const settings = (extra: Record<string, unknown>) =>
    http.get(`${BASE_URL}/api/instance/settings/public`, () =>
      HttpResponse.json({ name: 'Couch', registrationMode: 'INVITE_ONLY', passwordSignIn: true, oidc: null, ...extra }),
    );
  const provider = { buttonText: 'Sign in with Company', startUrl: '/api/auth/oidc/start' };

  it.each([
    ['INVITE_ONLY', 'No account yet? Ask someone on this server for an invite link.'],
    ['CLOSED', "This server isn't taking new accounts."],
  ])('on a %s server offers sign-in and no register form', async (registrationMode, below) => {
    server.use(inviteLookup(link), settings({ registrationMode }));
    const { user } = renderJoin();

    expect(await screen.findByText('Sign in to join with your account on this server.')).toBeInTheDocument();
    expect(await screen.findByText(below)).toBeInTheDocument();
    expect(screen.getByText("You've been invited to join Couch.")).toBeInTheDocument();
    expect(screen.queryByLabelText('Username')).toBeNull();
    expect(screen.queryByRole('button', { name: 'Join the community' })).toBeNull();
    await user.click(screen.getByRole('button', { name: 'Sign in' }));
    expect(screen.getByTestId('here')).toHaveTextContent('/login|/join/abc123');
  });

  it.each(['INVITE_ONLY', 'CLOSED'])('on a %s server with a provider says it may create an account', async (registrationMode) => {
    server.use(inviteLookup(link), settings({ registrationMode, oidc: provider }));
    renderJoin();

    expect(await screen.findByText('No account yet? “Sign in with Company” may create one.')).toBeInTheDocument();
    expect(screen.queryByText("This server isn't taking new accounts.")).toBeNull();
  });

  it('keeps the provider button above Sign in', async () => {
    server.use(inviteLookup(link), settings({ oidc: provider }));
    renderJoin();

    const external = await screen.findByRole('button', { name: 'Sign in with Company' });
    const local = screen.getByRole('button', { name: 'Sign in' });
    expect(external.compareDocumentPosition(local) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });

  it('with passwords off, the provider button is the only button', async () => {
    server.use(inviteLookup(link), settings({ oidc: provider, passwordSignIn: false }));
    renderJoin();

    await screen.findByRole('button', { name: 'Sign in with Company' });
    expect(screen.getAllByRole('button')).toHaveLength(1);
  });

  it('on an open server registers as with any invite', async () => {
    server.use(inviteLookup({ ...link, allowsSignUp: true }), settings({ registrationMode: 'OPEN' }));
    renderJoin();

    expect(await screen.findByRole('button', { name: 'Join the community' })).toBeInTheDocument();
    expect(screen.queryByText('Sign in to join with your account on this server.')).toBeNull();
  });

  it('a signed-in member accepts it as any invite', async () => {
    setAccessToken('access-token');
    server.use(inviteLookup(link), settings({}));
    renderJoin();

    expect(await screen.findByRole('button', { name: 'Accept invite' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Sign in' })).toBeNull();
  });
});
