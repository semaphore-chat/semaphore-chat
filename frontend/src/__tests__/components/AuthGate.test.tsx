import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import { http, HttpResponse } from 'msw';
import { server } from '../msw/server';
import { renderWithProviders, createTestQueryClient } from '../test-utils';
import { AuthGate } from '../../components/AuthGate';
import {
  notifyAuthFailure,
  setAccessToken,
  getAccessToken,
  clearTokens,
  endRefreshCooldown,
  markServerSignOutOwed,
  isServerSignOutOwed,
} from '../../utils/tokenService';
import { useQuery } from '@tanstack/react-query';
import {
  MAX_SESSION_REFRESH_ATTEMPTS,
  PAGE_LOAD_REFRESH_ROUNDS,
} from '../../utils/sessionRefreshPolicy';
import { stashDeepLinkRoute, takeStashedDeepLinkRoute } from '../../utils/deepLinkStash';
import { Route, Routes, useLocation } from 'react-router-dom';
import { STORAGE_KEY } from '../../theme/constants';
import { readDesktopSignInNotice, showDesktopSignInNotice } from '../../data/signInNotice';
import { appearanceSettingsControllerGetSettingsQueryKey } from '../../api-client/@tanstack/react-query.gen';

vi.mock('../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});

let mockSigningOut = false;
vi.mock('../../utils/signOutSession', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  isSigningOut: () => mockSigningOut,
}));

const mockReleasePush = vi.hoisted(() => vi.fn());
vi.mock('../../utils/pushSession', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  releasePushSubscription: mockReleasePush,
}));

// Mock disconnectSocket so we can verify it's called on auth failure
const mockDisconnectSocket = vi.fn();
vi.mock('../../utils/socketSingleton', () => ({
  disconnectSocket: (...args: unknown[]) => mockDisconnectSocket(...args),
}));

// Track whether SocketProvider mounted — this is the key invariant
// (no socket connection should happen without validated auth)
let socketProviderMounted = false;

vi.mock('../../utils/SocketProvider', () => ({
  SocketProvider: ({ children }: { children: React.ReactNode }) => {
    socketProviderMounted = true;
    return <div data-testid="socket-provider">{children}</div>;
  },
}));

// Mock remaining providers to simplify tests
vi.mock('../../contexts/AvatarCacheContext', () => ({
  AvatarCacheProvider: ({ children }: { children: React.ReactNode }) => <>{children}</>,
}));
vi.mock('../../contexts/VoiceProvider', () => ({
  VoiceProvider: ({ children }: { children: React.ReactNode }) => <>{children}</>,
}));
vi.mock('../../contexts/RoomContext', () => ({
  RoomProvider: ({ children }: { children: React.ReactNode }) => <>{children}</>,
}));
vi.mock('../../contexts/SpeakingContext', () => ({
  SpeakingProvider: ({ children }: { children: React.ReactNode }) => <>{children}</>,
}));
vi.mock('../../contexts/ThreadPanelProvider', () => ({
  ThreadPanelProvider: ({ children }: { children: React.ReactNode }) => <>{children}</>,
}));
vi.mock('../../contexts/UserProfileProvider', () => ({
  UserProfileProvider: ({ children }: { children: React.ReactNode }) => <>{children}</>,
}));
vi.mock('../../components/ConnectionStatusBanner', () => ({
  ConnectionStatusBanner: () => null,
}));

const BASE_URL = 'http://localhost:3000';

/** Helper: create a fake JWT with a given exp */
function makeJwt(exp: number): string {
  const header = btoa(JSON.stringify({ alg: 'HS256', typ: 'JWT' }));
  const body = btoa(JSON.stringify({ exp, sub: 'user1' }));
  return `${header}.${body}.fakesig`;
}

function validToken() {
  return makeJwt(Math.floor(Date.now() / 1000) + 3600);
}

function expiredToken() {
  return makeJwt(Math.floor(Date.now() / 1000) - 60);
}

/** Standard: onboarding check passes, no setup needed */
function mockOnboardingOk() {
  server.use(
    http.get(`${BASE_URL}/api/onboarding/status`, () =>
      HttpResponse.json({ needsSetup: false }),
    ),
  );
}

/** Mock profile endpoint to return 401 (token rejected by server) */
function mockProfileUnauthorized() {
  server.use(
    http.get(`${BASE_URL}/api/users/profile`, () =>
      HttpResponse.json({ message: 'Unauthorized' }, { status: 401 }),
    ),
  );
}

/** The login route: shows the sign-out reason AuthGate passed, if any. */
function LoginProbe() {
  const state = useLocation().state as { signOutReason?: string; returnTo?: string } | null;
  return (
    <div data-testid="login" data-return-to={state?.returnTo ?? ''}>
      Login Page{state?.signOutReason ? ` (${state.signOutReason})` : ''}
    </div>
  );
}

function renderAuthGate(initialRoute = '/', queryClient = createTestQueryClient()) {
  return renderWithProviders(
    <Routes>
      <Route element={<AuthGate />}>
        <Route path="/" element={<div data-testid="home">Home</div>} />
        <Route path="/community/:communityId/channel/:channelId" element={<div data-testid="channel">Channel Page</div>} />
        <Route path="/settings" element={<div data-testid="settings">Settings</div>} />
        <Route path="/desktop-login" element={<div data-testid="desktop-login">Desktop login</div>} />
      </Route>
      <Route path="/login" element={<LoginProbe />} />
      <Route path="/onboarding" element={<div data-testid="onboarding">Onboarding Page</div>} />
    </Routes>,
    { routerProps: { initialEntries: [initialRoute] }, queryClient },
  );
}

/** The user data a signed-in session caches (not AuthGate's own onboarding query). */
function seedAccountQueries(queryClient: ReturnType<typeof createTestQueryClient>) {
  queryClient.setQueryData(['userControllerGetProfile'], { id: 'u1', username: 'alice' });
  queryClient.setQueryData(['communities'], [{ id: 'c1' }]);
}

function accountQueryKeys(queryClient: ReturnType<typeof createTestQueryClient>) {
  return queryClient
    .getQueryCache()
    .getAll()
    .map((q) => JSON.stringify(q.queryKey))
    .filter((k) => !k.includes('onboarding'));
}

describe('AuthGate', () => {
  beforeEach(() => {
    clearTokens();
    localStorage.clear();
    vi.clearAllMocks();
    socketProviderMounted = false;
    mockSigningOut = false;
    sessionStorage.clear();
    mockDisconnectSocket.mockReset();
    takeStashedDeepLinkRoute(); // discard any leftover stash from a prior test
    // tokenService is shared by every test: no pause left by a failed one
    endRefreshCooldown();
    // No session to refresh unless a test says otherwise (the server's
    // answer without a refresh cookie)
    server.use(
      http.post(`${BASE_URL}/api/auth/refresh`, () =>
        HttpResponse.json({ message: 'No refresh token provided' }, { status: 401 }),
      ),
    );
  });

  // ─── Loading State ─────────────────────────────────────────────

  describe('loading state', () => {
    it('shows loading spinner with "Connecting..." text while onboarding check is in flight', () => {
      server.use(
        http.get(`${BASE_URL}/api/onboarding/status`, () => new Promise(() => {})),
      );

      renderAuthGate();

      expect(screen.getByRole('progressbar')).toBeInTheDocument();
      expect(screen.getByText('Connecting...')).toBeInTheDocument();
    });

    it('does not render authenticated content while loading', () => {
      server.use(
        http.get(`${BASE_URL}/api/onboarding/status`, () => new Promise(() => {})),
      );

      setAccessToken(validToken());
      renderAuthGate();

      expect(screen.queryByTestId('home')).not.toBeInTheDocument();
    });

    it('does not mount SocketProvider while loading', () => {
      server.use(
        http.get(`${BASE_URL}/api/onboarding/status`, () => new Promise(() => {})),
      );

      setAccessToken(validToken());
      renderAuthGate();

      expect(socketProviderMounted).toBe(false);
    });
  });

  // ─── Onboarding ────────────────────────────────────────────────

  describe('onboarding redirect', () => {
    it('redirects to /onboarding when setup is needed', async () => {
      server.use(
        http.get(`${BASE_URL}/api/onboarding/status`, () =>
          HttpResponse.json({ needsSetup: true }),
        ),
      );

      renderAuthGate();

      await waitFor(() => {
        expect(screen.getByTestId('onboarding')).toBeInTheDocument();
      });
    });

    it('redirects to /onboarding even if a valid token exists', async () => {
      setAccessToken(validToken());

      server.use(
        http.get(`${BASE_URL}/api/onboarding/status`, () =>
          HttpResponse.json({ needsSetup: true }),
        ),
      );

      renderAuthGate();

      await waitFor(() => {
        expect(screen.getByTestId('onboarding')).toBeInTheDocument();
      });
    });

    it('does not mount SocketProvider when redirecting to onboarding', async () => {
      server.use(
        http.get(`${BASE_URL}/api/onboarding/status`, () =>
          HttpResponse.json({ needsSetup: true }),
        ),
      );

      renderAuthGate();

      await waitFor(() => {
        expect(screen.getByTestId('onboarding')).toBeInTheDocument();
      });
      expect(socketProviderMounted).toBe(false);
    });

    it('falls through to token check when onboarding API returns a network error', async () => {
      server.use(
        http.get(`${BASE_URL}/api/onboarding/status`, () => HttpResponse.error()),
      );

      // No token → should end up at login, not stuck loading
      renderAuthGate();

      await waitFor(() => {
        expect(screen.getByTestId('login')).toBeInTheDocument();
      });
    });

    it('falls through to authenticated state when onboarding API returns 500 but token is valid', async () => {
      setAccessToken(validToken());

      server.use(
        http.get(`${BASE_URL}/api/onboarding/status`, () =>
          HttpResponse.json({ error: 'Internal Server Error' }, { status: 500 }),
        ),
      );

      renderAuthGate();

      await waitFor(() => {
        expect(screen.getByTestId('home')).toBeInTheDocument();
      });
    });
  });

  // ─── Unauthenticated ──────────────────────────────────────────

  describe('unauthenticated redirect', () => {
    it('redirects to /login when no token is present', async () => {
      mockOnboardingOk();
      renderAuthGate();

      await waitFor(() => {
        expect(screen.getByTestId('login')).toBeInTheDocument();
      });
    });

    it('does not mount SocketProvider when redirecting to login', async () => {
      mockOnboardingOk();
      renderAuthGate();

      await waitFor(() => {
        expect(screen.getByTestId('login')).toBeInTheDocument();
      });
      expect(socketProviderMounted).toBe(false);
    });

    it('redirects deep routes (e.g. /community/.../channel/...) to /login when no token', async () => {
      mockOnboardingOk();
      renderAuthGate('/community/abc/channel/xyz');

      await waitFor(() => {
        expect(screen.getByTestId('login')).toBeInTheDocument();
      });
    });

    it('sends the desktop sign-in page to /login with a way back', async () => {
      mockOnboardingOk();
      renderAuthGate('/desktop-login?challenge=abc&state=def&port=51234');

      await waitFor(() => {
        expect(screen.getByTestId('login')).toHaveAttribute(
          'data-return-to',
          '/desktop-login?challenge=abc&state=def&port=51234',
        );
      });
    });

    it('sends a deep page to /login with a way back to it', async () => {
      mockOnboardingOk();
      renderAuthGate('/community/abc/channel/xyz');

      await waitFor(() => {
        expect(screen.getByTestId('login')).toHaveAttribute(
          'data-return-to',
          '/community/abc/channel/xyz',
        );
      });
    });

    it('keeps the query in the way back', async () => {
      mockOnboardingOk();
      renderAuthGate('/settings?tab=x');

      await waitFor(() => {
        expect(screen.getByTestId('login')).toHaveAttribute('data-return-to', '/settings?tab=x');
      });
    });

    it('gives the home page no return path', async () => {
      mockOnboardingOk();
      renderAuthGate('/');

      await waitFor(() => {
        expect(screen.getByTestId('login')).toHaveAttribute('data-return-to', '');
      });
    });

    it('gives a server-signed-out page no return path, so the next account does not inherit it', async () => {
      setAccessToken(validToken());
      mockOnboardingOk();
      renderAuthGate('/settings');

      await waitFor(() => {
        expect(screen.getByTestId('settings')).toBeInTheDocument();
      });

      act(() => {
        notifyAuthFailure('ACCOUNT_BANNED');
      });

      await waitFor(() => {
        expect(screen.getByTestId('login')).toHaveTextContent('Login Page (ACCOUNT_BANNED)');
      });
      expect(screen.getByTestId('login')).toHaveAttribute('data-return-to', '');
    });

    it('redirects /settings to /login when no token', async () => {
      mockOnboardingOk();
      renderAuthGate('/settings');

      await waitFor(() => {
        expect(screen.getByTestId('login')).toBeInTheDocument();
      });
    });
  });

  // ─── Valid Token ───────────────────────────────────────────────

  describe('valid token', () => {
    it('renders authenticated content when server accepts token', async () => {
      setAccessToken(validToken());
      mockOnboardingOk();

      renderAuthGate();

      await waitFor(() => {
        expect(screen.getByTestId('home')).toBeInTheDocument();
      });
    });

    it('mounts SocketProvider when authenticated', async () => {
      setAccessToken(validToken());
      mockOnboardingOk();

      renderAuthGate();

      await waitFor(() => {
        expect(screen.getByTestId('home')).toBeInTheDocument();
      });
      expect(socketProviderMounted).toBe(true);
      expect(screen.getByTestId('socket-provider')).toBeInTheDocument();
    });

    it('gates nested child routes — /community/:id/channel/:id', async () => {
      setAccessToken(validToken());
      mockOnboardingOk();

      renderAuthGate('/community/abc/channel/xyz');

      await waitFor(() => {
        expect(screen.getByTestId('channel')).toBeInTheDocument();
      });
    });

    it('gates /settings route', async () => {
      setAccessToken(validToken());
      mockOnboardingOk();

      renderAuthGate('/settings');

      await waitFor(() => {
        expect(screen.getByTestId('settings')).toBeInTheDocument();
      });
    });

    it('does not trigger token refresh when server accepts the token', async () => {
      setAccessToken(validToken());
      mockOnboardingOk();

      let refreshCalled = false;
      server.use(
        http.post(`${BASE_URL}/api/auth/refresh`, () => {
          refreshCalled = true;
          return HttpResponse.json({ accessToken: validToken() });
        }),
      );

      renderAuthGate();

      await waitFor(() => {
        expect(screen.getByTestId('home')).toBeInTheDocument();
      });
      expect(refreshCalled).toBe(false);
    });
  });

  // ─── Server-Rejected Token + Refresh ───────────────────────────

  describe('server-rejected token refresh flow', () => {
    it('refreshes when server rejects token and authenticates on success', async () => {
      setAccessToken(expiredToken());

      const freshToken = validToken();
      mockOnboardingOk();
      mockProfileUnauthorized();
      server.use(
        http.post(`${BASE_URL}/api/auth/refresh`, () =>
          HttpResponse.json({ accessToken: freshToken }),
        ),
      );

      renderAuthGate();

      await waitFor(() => {
        expect(screen.getByTestId('home')).toBeInTheDocument();
      });
      expect(getAccessToken()).toBe(freshToken);
    });

    it('redirects to /login when refresh returns 401', async () => {
      setAccessToken(expiredToken());

      mockOnboardingOk();
      mockProfileUnauthorized();
      server.use(
        http.post(`${BASE_URL}/api/auth/refresh`, () =>
          HttpResponse.json({ message: 'Invalid' }, { status: 401 }),
        ),
      );

      renderAuthGate();

      await waitFor(() => {
        expect(screen.getByTestId('login')).toBeInTheDocument();
      });
    });

    it('redirects to /login when the page-load refresh gets a 401 (e.g. an expired or foreign-secret refresh token)', async () => {
      let attempts = 0;
      mockOnboardingOk();
      server.use(
        http.post(`${BASE_URL}/api/auth/refresh`, () => {
          attempts++;
          return HttpResponse.json(
            { message: 'Invalid refresh token', statusCode: 401 },
            { status: 401 },
          );
        }),
      );

      renderAuthGate();

      await waitFor(() => {
        expect(screen.getByTestId('login')).toBeInTheDocument();
      });
      // Refused, not unavailable: no retries
      expect(attempts).toBe(1);
      expect(screen.queryByText('Connecting...')).not.toBeInTheDocument();
      // The session ended between visits: its push subscription goes too
      expect(mockReleasePush).toHaveBeenCalled();
    });

    it('clears both access and refresh tokens on failed refresh', async () => {
      setAccessToken(expiredToken());
      localStorage.setItem('refreshToken', 'old-refresh-token');
      localStorage.setItem('semaphore_voice_connection', JSON.stringify({ userId: 'user1', contextType: 'channel', channelId: 'ch-a', timestamp: Date.now() }));
      sessionStorage.setItem('semaphore:composerDraft:channel:c1', 'draft');

      mockOnboardingOk();
      mockProfileUnauthorized();
      server.use(
        http.post(`${BASE_URL}/api/auth/refresh`, () =>
          HttpResponse.json({ message: 'Expired' }, { status: 401 }),
        ),
      );

      renderAuthGate();

      await waitFor(() => {
        expect(screen.getByTestId('login')).toBeInTheDocument();
      });
      expect(getAccessToken()).toBeNull();
      expect(localStorage.getItem('refreshToken')).toBeNull();
      // The rest of the per-user teardown runs on this path too
      expect(localStorage.getItem('semaphore_voice_connection')).toBeNull();
      expect(sessionStorage.getItem('semaphore:composerDraft:channel:c1')).toBe('draft');
    });

    it('clears the query cache when the refresh is rejected', async () => {
      setAccessToken(expiredToken());
      mockOnboardingOk();
      mockProfileUnauthorized();
      server.use(
        http.post(`${BASE_URL}/api/auth/refresh`, () =>
          HttpResponse.json({ message: 'Expired' }, { status: 401 }),
        ),
      );
      const queryClient = createTestQueryClient();
      seedAccountQueries(queryClient);

      renderAuthGate('/', queryClient);

      await waitFor(() => {
        expect(screen.getByTestId('login')).toBeInTheDocument();
      });
      expect(accountQueryKeys(queryClient)).toEqual([]);
    });

    it('calls disconnectSocket when refresh fails', async () => {
      setAccessToken(expiredToken());

      mockOnboardingOk();
      mockProfileUnauthorized();
      server.use(
        http.post(`${BASE_URL}/api/auth/refresh`, () =>
          HttpResponse.json({ message: 'Expired' }, { status: 401 }),
        ),
      );

      renderAuthGate();

      await waitFor(() => {
        expect(screen.getByTestId('login')).toBeInTheDocument();
      });
      expect(mockDisconnectSocket).toHaveBeenCalled();
    });

    it.each([
      ['a network error', () => HttpResponse.error()],
      ['a 503', () => HttpResponse.json({ message: 'Unavailable' }, { status: 503 })],
      ['a 429', () => HttpResponse.json({ message: 'Too Many Requests' }, { status: 429 })],
    ])(
      'keeps connecting instead of showing the login page when the refresh gets %s',
      async (_, failure) => {
        setAccessToken(expiredToken());
        const freshToken = validToken();
        let attempts = 0;
        mockOnboardingOk();
        mockProfileUnauthorized();
        server.use(
          http.post(`${BASE_URL}/api/auth/refresh`, () => {
            attempts++;
            // The interceptor's refresh (profile 401) and AuthGate's first
            // one fail; the server answers again after that
            return attempts <= 2 ? failure() : HttpResponse.json({ accessToken: freshToken });
          }),
        );

        renderAuthGate();

        await waitFor(() => expect(attempts).toBeGreaterThanOrEqual(1));
        expect(screen.queryByTestId('login')).not.toBeInTheDocument();
        expect(screen.getByText('Connecting...')).toBeInTheDocument();
        await waitFor(
          () => {
            expect(screen.getByTestId('home')).toBeInTheDocument();
          },
          { timeout: 8000 },
        );
        expect(getAccessToken()).toBe(freshToken);
      },
      15_000,
    );

    it('keeps connecting on a page load (no token yet) while the server is unavailable', async () => {
      const freshToken = validToken();
      let attempts = 0;
      mockOnboardingOk();
      server.use(
        http.post(`${BASE_URL}/api/auth/refresh`, () => {
          attempts++;
          return attempts === 1
            ? HttpResponse.json({ message: 'Unavailable' }, { status: 503 })
            : HttpResponse.json({ accessToken: freshToken });
        }),
      );

      renderAuthGate();

      await waitFor(() => expect(attempts).toBe(1));
      expect(screen.queryByTestId('login')).not.toBeInTheDocument();
      await waitFor(
        () => {
          expect(screen.getByTestId('home')).toBeInTheDocument();
        },
        { timeout: 4000 },
      );
    });

    /**
     * Retrying while the server can't answer is right for a restart, but a
     * server that keeps failing (a persistent 5xx) must not trap the user on
     * "Connecting..." forever: after a few rounds, AuthGate says so and
     * offers to try again or to sign in again.
     */
    describe('when the server keeps failing', () => {
      const unavailableText = "Can't reach the server";
      let attempts = 0;
      let serverBack = false;
      let freshToken: string;

      beforeEach(() => {
        attempts = 0;
        serverBack = false;
        freshToken = validToken();
        vi.useFakeTimers({
          shouldAdvanceTime: true,
          toFake: ['setTimeout', 'clearTimeout', 'Date'],
        });
        mockOnboardingOk();
        server.use(
          http.post(`${BASE_URL}/api/auth/refresh`, () => {
            attempts++;
            return serverBack
              ? HttpResponse.json({ accessToken: freshToken })
              : HttpResponse.json({ message: 'Internal server error' }, { status: 500 });
          }),
        );
      });

      afterEach(() => {
        vi.useRealTimers();
      });

      /** Let the retries and pauses run until AuthGate gives up. */
      async function renderUntilUnavailable(queryClient = createTestQueryClient()) {
        const result = renderAuthGate('/', queryClient);
        for (let i = 0; i < 40 && !screen.queryByText(unavailableText); i++) {
          await act(() => vi.advanceTimersByTimeAsync(2_000));
        }
        return result;
      }

      it('keeps connecting for a while, then offers to try again or sign in again', async () => {
        renderAuthGate();
        await act(() => vi.advanceTimersByTimeAsync(5_000));
        expect(screen.getByText('Connecting...')).toBeInTheDocument();
        expect(screen.queryByText(unavailableText)).not.toBeInTheDocument();

        for (let i = 0; i < 40 && !screen.queryByText(unavailableText); i++) {
          await act(() => vi.advanceTimersByTimeAsync(2_000));
        }

        expect(screen.getByText(unavailableText)).toBeInTheDocument();
        expect(screen.getByRole('button', { name: 'Try again' })).toBeInTheDocument();
        expect(screen.getByRole('button', { name: 'Sign in again' })).toBeInTheDocument();
        expect(screen.queryByText('Connecting...')).not.toBeInTheDocument();
        expect(screen.queryByTestId('login')).not.toBeInTheDocument();
        expect(attempts).toBe(PAGE_LOAD_REFRESH_ROUNDS * MAX_SESSION_REFRESH_ATTEMPTS);

        // It stops asking the server meanwhile
        await act(() => vi.advanceTimersByTimeAsync(120_000));
        expect(attempts).toBe(PAGE_LOAD_REFRESH_ROUNDS * MAX_SESSION_REFRESH_ATTEMPTS);
      }, 20_000);

      it('"Try again" refreshes at once and signs in once the server answers', async () => {
        await renderUntilUnavailable();
        const before = attempts;
        serverBack = true;

        fireEvent.click(screen.getByRole('button', { name: 'Try again' }));

        await waitFor(() => {
          expect(screen.getByTestId('home')).toBeInTheDocument();
        });
        expect(attempts).toBe(before + 1);
        expect(getAccessToken()).toBe(freshToken);
      }, 20_000);

      it('"Try again" shows "Connecting..." and gives up again if the server still fails', async () => {
        await renderUntilUnavailable();

        fireEvent.click(screen.getByRole('button', { name: 'Try again' }));

        expect(await screen.findByText('Connecting...')).toBeInTheDocument();
        for (let i = 0; i < 40 && !screen.queryByText(unavailableText); i++) {
          await act(() => vi.advanceTimersByTimeAsync(2_000));
        }
        expect(screen.getByText(unavailableText)).toBeInTheDocument();
      }, 20_000);

      it('"Sign in again" goes to the login page and forgets the stored session', async () => {
        localStorage.setItem('refreshToken', 'stored-refresh-token');
        await renderUntilUnavailable();

        sessionStorage.setItem('semaphore-design-preview', 'lounge');
        localStorage.setItem('semaphore_voice_connection', JSON.stringify({ userId: 'user1', contextType: 'channel', channelId: 'ch-a', timestamp: Date.now() }));
        sessionStorage.setItem('semaphore:composerDraft:channel:c1', 'draft');
        fireEvent.click(screen.getByRole('button', { name: 'Sign in again' }));

        await waitFor(() => {
          expect(screen.getByTestId('login')).toBeInTheDocument();
        });
        expect(sessionStorage.getItem('semaphore-design-preview')).toBeNull();
        expect(localStorage.getItem('semaphore_voice_connection')).toBeNull();
        expect(sessionStorage.getItem('semaphore:composerDraft:channel:c1')).toBe('draft');
        expect(localStorage.getItem('refreshToken')).toBeNull();
        expect(getAccessToken()).toBeNull();
      }, 20_000);

      it('"Sign in again" clears the query cache', async () => {
        localStorage.setItem('refreshToken', 'stored-refresh-token');
        const queryClient = createTestQueryClient();
        await renderUntilUnavailable(queryClient);
        seedAccountQueries(queryClient);

        fireEvent.click(screen.getByRole('button', { name: 'Sign in again' }));

        await waitFor(() => {
          expect(screen.getByTestId('login')).toBeInTheDocument();
        });
        expect(accountQueryKeys(queryClient)).toEqual([]);
      }, 20_000);

      it('"Sign in again" also forgets the new design state of the session (I5)', async () => {
        await renderUntilUnavailable();
        localStorage.setItem(STORAGE_KEY, JSON.stringify({ mode: 'light', newDesign: false, newDesignVersion: 2 }));
        act(() => showDesktopSignInNotice());

        fireEvent.click(screen.getByRole('button', { name: 'Sign in again' }));

        await waitFor(() => {
          expect(screen.getByTestId('login')).toBeInTheDocument();
        });
        expect(JSON.parse(localStorage.getItem(STORAGE_KEY) ?? '{}')).toMatchObject({ newDesign: true });
        expect(readDesktopSignInNotice()).toBe(false);
      }, 20_000);
    });

    it('does not mount SocketProvider during refresh attempt', async () => {
      setAccessToken(expiredToken());

      // Use a delayed response so we can assert during the in-flight state
      let refreshStarted = false;
      mockOnboardingOk();
      mockProfileUnauthorized();
      server.use(
        http.post(`${BASE_URL}/api/auth/refresh`, async () => {
          refreshStarted = true;
          await new Promise((r) => setTimeout(r, 200));
          return HttpResponse.json({ accessToken: validToken() });
        }),
      );

      renderAuthGate();

      // Wait for refresh to start, then check loading state
      await waitFor(() => {
        expect(refreshStarted).toBe(true);
      });
      // During refresh, SocketProvider should not be mounted
      expect(socketProviderMounted).toBe(false);
      expect(screen.getByText('Connecting...')).toBeInTheDocument();

      // After refresh completes, should be authenticated
      await waitFor(() => {
        expect(screen.getByTestId('home')).toBeInTheDocument();
      });
      expect(socketProviderMounted).toBe(true);
    });

    it('does not mount SocketProvider when refresh fails', async () => {
      setAccessToken(expiredToken());

      mockOnboardingOk();
      mockProfileUnauthorized();
      server.use(
        http.post(`${BASE_URL}/api/auth/refresh`, () =>
          HttpResponse.json({ message: 'Expired' }, { status: 401 }),
        ),
      );

      renderAuthGate();

      await waitFor(() => {
        expect(screen.getByTestId('login')).toBeInTheDocument();
      });
      expect(socketProviderMounted).toBe(false);
    });
  });

  // ─── Mid-Session Auth Failure (event-driven) ──────────────────

  describe('mid-session auth failure via notifyAuthFailure', () => {
    it('redirects to /login when notifyAuthFailure is called', async () => {
      setAccessToken(validToken());
      mockOnboardingOk();

      renderAuthGate();

      await waitFor(() => {
        expect(screen.getByTestId('home')).toBeInTheDocument();
      });

      // Simulate the interceptor detecting an unrecoverable 401
      act(() => {
        notifyAuthFailure();
      });

      await waitFor(() => {
        expect(screen.getByTestId('login')).toBeInTheDocument();
      });
    });

    it('calls disconnectSocket and clears tokens on notifyAuthFailure', async () => {
      setAccessToken(validToken());
      mockOnboardingOk();

      renderAuthGate();

      await waitFor(() => {
        expect(screen.getByTestId('home')).toBeInTheDocument();
      });

      localStorage.setItem('semaphore_voice_connection', JSON.stringify({ userId: 'user1', contextType: 'channel', channelId: 'ch-a', timestamp: Date.now() }));
      sessionStorage.setItem('semaphore:composerDraft:channel:c1', 'draft');

      act(() => {
        notifyAuthFailure();
      });

      await waitFor(() => {
        expect(screen.getByTestId('login')).toBeInTheDocument();
      });
      expect(mockDisconnectSocket).toHaveBeenCalled();
      expect(getAccessToken()).toBeNull();
      // No rejoin into this voice call; the draft waits for its owner
      expect(localStorage.getItem('semaphore_voice_connection')).toBeNull();
      expect(sessionStorage.getItem('semaphore:composerDraft:channel:c1')).toBe('draft');
    });

    it('clears the query cache when the server ends the session, after tokens and socket', async () => {
      setAccessToken(validToken());
      mockOnboardingOk();
      const queryClient = createTestQueryClient();
      renderAuthGate('/', queryClient);
      await waitFor(() => {
        expect(screen.getByTestId('home')).toBeInTheDocument();
      });
      seedAccountQueries(queryClient);
      let tokenWhenCleared: string | null | undefined;
      let socketDisconnectedWhenCleared = false;
      const clear = queryClient.clear.bind(queryClient);
      vi.spyOn(queryClient, 'clear').mockImplementation(() => {
        tokenWhenCleared = getAccessToken();
        socketDisconnectedWhenCleared = mockDisconnectSocket.mock.calls.length > 0;
        clear();
      });

      act(() => {
        notifyAuthFailure();
      });

      await waitFor(() => {
        expect(screen.getByTestId('login')).toBeInTheDocument();
      });
      expect(accountQueryKeys(queryClient)).toEqual([]);
      expect(queryClient.getQueryData(['userControllerGetProfile'])).toBeUndefined();
      expect(queryClient.getQueryData(['communities'])).toBeUndefined();
      expect(tokenWhenCleared).toBeNull();
      expect(socketDisconnectedWhenCleared).toBe(true);
    });

    it('does not let an in-flight query repopulate the cache after the session ends', async () => {
      setAccessToken(validToken());
      mockOnboardingOk();
      const queryClient = createTestQueryClient();
      renderAuthGate('/', queryClient);
      await waitFor(() => {
        expect(screen.getByTestId('home')).toBeInTheDocument();
      });
      let resolveFetch!: (value: unknown) => void;
      const inFlight = queryClient
        .fetchQuery({
          queryKey: ['userControllerGetProfile'],
          queryFn: () => new Promise((resolve) => { resolveFetch = resolve; }),
        })
        .catch(() => undefined);

      act(() => {
        notifyAuthFailure();
      });
      await waitFor(() => {
        expect(screen.getByTestId('login')).toBeInTheDocument();
      });
      resolveFetch({ id: 'u1' });
      await inFlight;

      expect(queryClient.getQueryData(['userControllerGetProfile'])).toBeUndefined();
    });

    it("clears this tab's design preview when the server ends the session", async () => {
      setAccessToken(validToken());
      mockOnboardingOk();
      renderAuthGate();
      await waitFor(() => {
        expect(screen.getByTestId('home')).toBeInTheDocument();
      });
      sessionStorage.setItem('semaphore-design-preview', 'lounge');

      act(() => {
        notifyAuthFailure();
      });

      await waitFor(() => {
        expect(screen.getByTestId('login')).toBeInTheDocument();
      });
      expect(sessionStorage.getItem('semaphore-design-preview')).toBeNull();
    });

    it("forgets this browser's copy of the new design setting when the server ends the session (M4)", async () => {
      setAccessToken(validToken());
      mockOnboardingOk();
      localStorage.setItem(STORAGE_KEY, JSON.stringify({ mode: 'light', newDesign: false, newDesignVersion: 2 }));
      const { queryClient } = renderAuthGate();
      await waitFor(() => {
        expect(screen.getByTestId('home')).toBeInTheDocument();
      });
      queryClient.setQueryData(appearanceSettingsControllerGetSettingsQueryKey(), { newDesign: true } as never);

      act(() => {
        notifyAuthFailure();
      });

      await waitFor(() => {
        expect(screen.getByTestId('login')).toBeInTheDocument();
      });
      expect(JSON.parse(localStorage.getItem(STORAGE_KEY) ?? '{}')).toEqual({ mode: 'light', newDesign: true, newDesignVersion: 2, newDesignKnown: false });
      expect(queryClient.getQueryData(appearanceSettingsControllerGetSettingsQueryKey())).toBeUndefined();
    });

    it('dismisses a desktop sign-in notice still showing when the server ends the session (I5)', async () => {
      setAccessToken(validToken());
      mockOnboardingOk();
      renderAuthGate();
      await waitFor(() => {
        expect(screen.getByTestId('home')).toBeInTheDocument();
      });
      act(() => showDesktopSignInNotice());

      act(() => {
        notifyAuthFailure();
      });

      await waitFor(() => {
        expect(screen.getByTestId('login')).toBeInTheDocument();
      });
      expect(readDesktopSignInNotice()).toBe(false);
    });

    it('passes the reason the server gave to the login page', async () => {
      setAccessToken(validToken());
      mockOnboardingOk();

      renderAuthGate();

      await waitFor(() => {
        expect(screen.getByTestId('home')).toBeInTheDocument();
      });

      act(() => {
        notifyAuthFailure('ACCOUNT_BANNED');
      });

      await waitFor(() => {
        expect(screen.getByTestId('login')).toHaveTextContent(
          'Login Page (ACCOUNT_BANNED)',
        );
      });
    });

    it('passes no reason when the server gave none', async () => {
      setAccessToken(validToken());
      mockOnboardingOk();

      renderAuthGate();

      await waitFor(() => {
        expect(screen.getByTestId('home')).toBeInTheDocument();
      });

      act(() => {
        notifyAuthFailure();
      });

      await waitFor(() => {
        expect(screen.getByTestId('login')).toHaveTextContent(/^Login Page$/);
      });
    });

    it('unmounts SocketProvider on notifyAuthFailure', async () => {
      setAccessToken(validToken());
      mockOnboardingOk();

      renderAuthGate();

      await waitFor(() => {
        expect(screen.getByTestId('socket-provider')).toBeInTheDocument();
      });

      act(() => {
        notifyAuthFailure();
      });

      await waitFor(() => {
        expect(screen.queryByTestId('socket-provider')).not.toBeInTheDocument();
      });
    });
  });

  // ─── Deep Link Flush (useDeepLinks integration) ────────────────
  // useDeepLinks (mounted in App.tsx) stashes routes that need auth via
  // utils/deepLinkStash when the user isn't signed in yet. AuthGate is
  // responsible for flushing that stash once its own state reaches
  // Authenticated, regardless of how auth was reached (see AuthGate.tsx).

  describe('deep link stash flush', () => {
    it('navigates to a stashed route once authentication completes', async () => {
      stashDeepLinkRoute({ type: 'channel', communityId: 'commA', channelId: 'chanA' });
      setAccessToken(validToken());
      mockOnboardingOk();

      renderAuthGate();

      await waitFor(() => {
        expect(screen.getByTestId('channel')).toBeInTheDocument();
      });
    });

    it('clears the stash after flushing so it is not replayed', async () => {
      stashDeepLinkRoute({ type: 'channel', communityId: 'commA', channelId: 'chanA' });
      setAccessToken(validToken());
      mockOnboardingOk();

      renderAuthGate();

      await waitFor(() => {
        expect(screen.getByTestId('channel')).toBeInTheDocument();
      });
      expect(takeStashedDeepLinkRoute()).toBeNull();
    });

    it('does not navigate anywhere when nothing is stashed', async () => {
      setAccessToken(validToken());
      mockOnboardingOk();

      renderAuthGate();

      await waitFor(() => {
        expect(screen.getByTestId('home')).toBeInTheDocument();
      });
      expect(screen.queryByTestId('channel')).not.toBeInTheDocument();
    });

    it('does not flush a stashed route while still unauthenticated', async () => {
      stashDeepLinkRoute({ type: 'channel', communityId: 'commA', channelId: 'chanA' });
      mockOnboardingOk();

      renderAuthGate();

      await waitFor(() => {
        expect(screen.getByTestId('login')).toBeInTheDocument();
      });
      // Stash survives the (failed) auth attempt — still there for the
      // eventual sign-in.
      expect(takeStashedDeepLinkRoute()).toEqual({
        type: 'channel',
        communityId: 'commA',
        channelId: 'chanA',
      });
    });
  });

  // ─── Re-entry and the window before unmount (I4) ───────────────

  describe('while and after the session ends', () => {
    it('a second auth failure (a request fired during the teardown) neither reruns it nor drops the reason', async () => {
      setAccessToken(validToken());
      mockOnboardingOk();
      const queryClient = createTestQueryClient();
      renderAuthGate('/', queryClient);
      await screen.findByTestId('home');
      const clear = vi.spyOn(queryClient, 'clear');

      act(() => {
        notifyAuthFailure('ACCOUNT_BANNED');
        notifyAuthFailure();
      });

      await waitFor(() => {
        expect(screen.getByTestId('login')).toHaveTextContent('Login Page (ACCOUNT_BANNED)');
      });
      expect(clear).toHaveBeenCalledTimes(1);
    });

    it('ignores auth failures while a manual sign-out runs (no "session ended" on the login page)', async () => {
      setAccessToken(validToken());
      mockOnboardingOk();
      renderAuthGate();
      await screen.findByTestId('home');
      mockSigningOut = true;

      act(() => {
        notifyAuthFailure('LOGGED_OUT');
      });

      expect(screen.getByTestId('home')).toBeInTheDocument();
      expect(getAccessToken()).not.toBeNull();
    });

    it('drops queries the signed-in screens rebuilt before they unmounted, keeps the login page\'s own', async () => {
      setAccessToken(validToken());
      mockOnboardingOk();
      const queryClient = createTestQueryClient();
      function LoginWithSettings() {
        const { data } = useQuery({ queryKey: ['publicSettings'], queryFn: async () => ({ ok: true }) });
        return <div data-testid="login">{data ? 'settings loaded' : 'loading'}</div>;
      }
      renderWithProviders(
        <Routes>
          <Route element={<AuthGate />}>
            <Route path="/" element={<div data-testid="home">Home</div>} />
          </Route>
          <Route path="/login" element={<LoginWithSettings />} />
        </Routes>,
        { routerProps: { initialEntries: ['/'] }, queryClient },
      );
      await screen.findByTestId('home');
      // A still-mounted signed-in screen re-renders right after the clear
      // and rebuilds its query (getOptimisticResult) before it unmounts
      const clear = queryClient.clear.bind(queryClient);
      vi.spyOn(queryClient, 'clear').mockImplementation(() => {
        clear();
        queryClient.setQueryData(['communities'], [{ id: 'c1' }]);
      });

      act(() => {
        notifyAuthFailure();
      });

      await waitFor(() => {
        expect(screen.getByTestId('login')).toHaveTextContent('settings loaded');
      });
      await waitFor(() => {
        expect(queryClient.getQueryData(['communities'])).toBeUndefined();
      });
      expect(queryClient.getQueryData(['publicSettings'])).toEqual({ ok: true });
    });
  });

  // ─── A web sign-out the server never confirmed (I3) ─────────────

  describe('when a server sign-out is still owed', () => {
    let refreshes = 0;
    let logouts = 0;

    beforeEach(() => {
      refreshes = 0;
      logouts = 0;
      mockOnboardingOk();
      // The refresh cookie still holds the signed-out session
      server.use(
        http.post(`${BASE_URL}/api/auth/refresh`, () => {
          refreshes++;
          return HttpResponse.json({ accessToken: validToken() });
        }),
      );
      markServerSignOutOwed();
    });

    function logoutAnswers(status: number) {
      server.use(
        http.post(`${BASE_URL}/api/auth/logout`, () => {
          logouts++;
          return HttpResponse.json({ message: 'x' }, { status });
        }),
      );
    }

    it('a reload does not sign back in: it retries the logout, then shows the login page', async () => {
      logoutAnswers(201);
      renderAuthGate();

      await screen.findByTestId('login');
      expect(logouts).toBe(1);
      expect(refreshes).toBe(0);
      expect(getAccessToken()).toBeNull();
      expect(socketProviderMounted).toBe(false);
      // The server confirmed: nothing owed any more
      expect(isServerSignOutOwed()).toBe(false);
    });

    it('still shows the login page (never the old session) when the retry fails, and keeps the flag', async () => {
      logoutAnswers(503);
      renderAuthGate();

      await screen.findByTestId('login');
      expect(logouts).toBe(1);
      expect(refreshes).toBe(0);
      expect(isServerSignOutOwed()).toBe(true);
    });

    it('signing in deliberately afterwards works', async () => {
      logoutAnswers(503);
      // The login page's sign-in sets the new session's token
      setAccessToken(validToken());
      expect(isServerSignOutOwed()).toBe(false);

      renderAuthGate();

      await screen.findByTestId('home');
      expect(logouts).toBe(0);
    });
  });
});

describe('AuthGate: a page load that finds the session gone (I5)', () => {
  beforeEach(() => {
    clearTokens();
    localStorage.clear();
    sessionStorage.clear();
    endRefreshCooldown();
    mockOnboardingOk();
    server.use(
      http.post(`${BASE_URL}/api/auth/refresh`, () =>
        HttpResponse.json({ message: 'Invalid' }, { status: 401 }),
      ),
    );
  });

  function arrangeShellState() {
    localStorage.setItem(STORAGE_KEY, JSON.stringify({ mode: 'light', newDesign: false, newDesignVersion: 2 }));
    sessionStorage.setItem('semaphore-design-preview', 'lounge');
    act(() => showDesktopSignInNotice());
  }

  it('a token the server rejects, then a refused refresh: the shared teardown forgets it all, the preview too', async () => {
    setAccessToken(expiredToken());
    mockProfileUnauthorized();
    arrangeShellState();

    renderAuthGate();
    await waitFor(() => {
      expect(screen.getByTestId('login')).toBeInTheDocument();
    });
    expect(JSON.parse(localStorage.getItem(STORAGE_KEY) ?? '{}')).toMatchObject({ newDesign: true });
    expect(readDesktopSignInNotice()).toBe(false);
    // A session was held on this page: endLocalSession drops its preview with the rest
    expect(sessionStorage.getItem('semaphore-design-preview')).toBeNull();
  });

  it('no token in memory (the refresh is refused): forgets the new design state, keeps a preview link opened now', async () => {
    arrangeShellState();

    renderAuthGate();
    await waitFor(() => {
      expect(screen.getByTestId('login')).toBeInTheDocument();
    });
    expect(JSON.parse(localStorage.getItem(STORAGE_KEY) ?? '{}')).toMatchObject({ newDesign: true });
    expect(readDesktopSignInNotice()).toBe(false);
    expect(sessionStorage.getItem('semaphore-design-preview')).toBe('lounge');
  });
});
