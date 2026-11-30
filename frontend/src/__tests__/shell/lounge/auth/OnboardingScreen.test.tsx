/**
 * The Lounge's onboarding screen: the page states from OnboardingPage (loading, status
 * error with Retry, the redirect when setup is done, the missing-token message) and the
 * step flow, where Back keeps everything typed.
 */
import { describe, it, expect, vi } from 'vitest';
import { useState } from 'react';
import { screen, waitFor } from '@testing-library/react';
import { useQueryClient } from '@tanstack/react-query';
import { Route, Routes, useLocation } from 'react-router-dom';
import { http, HttpResponse, type HttpHandler } from 'msw';
import { server } from '../../../msw/server';
import { renderWithProviders } from '../../../test-utils';
import { KitProvider } from '../../../../kit';
import { onboardingControllerGetStatusQueryKey } from '../../../../api-client/@tanstack/react-query.gen';
import { OnboardingScreen } from '../../../../shell/lounge/auth/OnboardingScreen';
import type { OnboardingStatusDto } from '../../../../api-client/types.gen';

const BASE_URL = 'http://localhost:3000';

vi.mock('../../../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});

function Here() {
  const location = useLocation();
  return <div data-testid="here">{location.pathname}</div>;
}

/** The app's first render after setup: the cached status as the gate sees it. */
function RootStatus() {
  const queryClient = useQueryClient();
  const [needsSetup] = useState(
    () =>
      queryClient.getQueryData<OnboardingStatusDto>(onboardingControllerGetStatusQueryKey())
        ?.needsSetup,
  );
  return <div data-testid="root-needs-setup">{String(needsSetup)}</div>;
}

const status = (body: Partial<OnboardingStatusDto>): HttpHandler =>
  http.get(`${BASE_URL}/api/onboarding/status`, () =>
    HttpResponse.json({
      needsSetup: true,
      hasUsers: false,
      setupTokenRequired: true,
      ...body,
    } satisfies OnboardingStatusDto),
  );

const statusHanging = http.get(`${BASE_URL}/api/onboarding/status`, async () => {
  await new Promise(() => {});
});

function renderScreen() {
  return renderWithProviders(
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <Routes>
        <Route path="/onboarding" element={<OnboardingScreen />} />
        <Route path="/login" element={<Here />} />
        <Route path="/" element={<RootStatus />} />
        <Route path="*" element={<Here />} />
      </Routes>
    </KitProvider>,
    { routerProps: { initialEntries: ['/onboarding'] } },
  );
}

describe('the page states', () => {
  it('shows a spinner while the status loads', () => {
    server.use(statusHanging);
    renderScreen();
    expect(screen.getByRole('status', { name: 'Loading setup status' })).toBeInTheDocument();
    expect(screen.queryByText(/Step 1 of 5/)).toBeNull();
  });

  it('a failed status shows the message and Retry asks again', async () => {
    let calls = 0;
    server.use(
      http.get(`${BASE_URL}/api/onboarding/status`, () => {
        calls += 1;
        return calls === 1
          ? HttpResponse.json(
              { statusCode: 500, message: 'Internal server error', error: 'Internal Server Error' },
              { status: 500 },
            )
          : HttpResponse.json({
              needsSetup: true,
              hasUsers: false,
              setupTokenRequired: true,
            } satisfies OnboardingStatusDto);
      }),
    );

    const { user } = renderScreen();
    expect(
      await screen.findByText('Failed to load onboarding status. Please refresh the page or contact support.'),
    ).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: 'Retry' }));
    expect(await screen.findByRole('button', { name: "Let's get started" })).toBeInTheDocument();
    expect(calls).toBe(2);
  });

  it('redirects to sign in, replacing the entry, when setup is not needed', async () => {
    server.use(status({ needsSetup: false, hasUsers: true }));
    renderScreen();
    await waitFor(() => expect(screen.getByTestId('here')).toHaveTextContent('/login'));
    expect(screen.queryByText(/Step 1 of 5/)).toBeNull();
  });

  it('reports the classic message when the server neither requires nor sends a token', async () => {
    server.use(status({ setupTokenRequired: false }));
    renderScreen();
    expect(
      await screen.findByText('Setup token is missing. Please refresh the page.'),
    ).toBeInTheDocument();
  });

  it('opens the wizard when the server requires the token and does not send it', async () => {
    server.use(status({ setupTokenRequired: true }));
    renderScreen();
    expect(await screen.findByRole('button', { name: "Let's get started" })).toBeInTheDocument();
    expect(screen.queryByText(/setup token is missing/i)).toBeNull();
  });

  it('opens the wizard for a server that sends the token', async () => {
    server.use(status({ setupTokenRequired: false, setupToken: 'server-token' }));
    renderScreen();
    expect(await screen.findByRole('button', { name: "Let's get started" })).toBeInTheDocument();
  });
});

describe('the step flow', () => {
  it('shows the step and its progress, and Back keeps the entered values', async () => {
    server.use(status({ setupTokenRequired: true }));
    const { user } = renderScreen();

    expect(await screen.findByText('Step 1 of 5')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: "Let's get started" }));
    expect(screen.getByText('Step 2 of 5')).toBeInTheDocument();

    await user.type(screen.getByLabelText('Admin username'), 'admin');
    await user.type(screen.getByLabelText('Password'), 'correct-horse');
    await user.type(screen.getByLabelText('Confirm password'), 'correct-horse');
    await user.click(screen.getByRole('button', { name: 'Continue' }));
    expect(screen.getByText('Step 3 of 5')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: 'Back' }));
    expect(screen.getByText('Step 2 of 5')).toBeInTheDocument();
    expect(screen.getByLabelText('Admin username')).toHaveValue('admin');
    expect(screen.getByLabelText('Password')).toHaveValue('correct-horse');
    expect(screen.getByLabelText('Confirm password')).toHaveValue('correct-horse');
  });

  it('walks from the instance step through the community step to the last one', async () => {
    server.use(status({ setupTokenRequired: true }));
    const { user } = renderScreen();

    await user.click(await screen.findByRole('button', { name: "Let's get started" }));
    await user.type(screen.getByLabelText('Admin username'), 'admin');
    await user.type(screen.getByLabelText('Password'), 'correct-horse');
    await user.type(screen.getByLabelText('Confirm password'), 'correct-horse');
    await user.click(screen.getByRole('button', { name: 'Continue' }));

    await user.type(screen.getByLabelText('Instance name'), 'Acme Corp Chat');
    await user.click(screen.getByRole('button', { name: 'Continue' }));

    expect(screen.getByText('Step 4 of 5')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Continue' }));

    expect(screen.getByText('Step 5 of 5')).toBeInTheDocument();
    expect(screen.getByLabelText('Setup token')).toBeInTheDocument();
  });

  it('refreshes the status before opening the app, so the gate does not send the admin back', async () => {
    let created = false;
    server.use(
      http.get(`${BASE_URL}/api/onboarding/status`, () =>
        HttpResponse.json({
          needsSetup: !created,
          hasUsers: created,
          setupTokenRequired: true,
        } satisfies OnboardingStatusDto),
      ),
      http.post(`${BASE_URL}/api/onboarding/setup`, () => {
        created = true;
        return HttpResponse.json({
          success: true,
          message: 'Instance setup completed successfully',
          adminUserId: 'u1',
        });
      }),
    );
    const { user } = renderScreen();

    await user.click(await screen.findByRole('button', { name: "Let's get started" }));
    await user.type(screen.getByLabelText('Admin username'), 'admin');
    await user.type(screen.getByLabelText('Password'), 'correct-horse');
    await user.type(screen.getByLabelText('Confirm password'), 'correct-horse');
    await user.click(screen.getByRole('button', { name: 'Continue' }));

    await user.type(screen.getByLabelText('Instance name'), 'Acme Corp Chat');
    await user.click(screen.getByRole('button', { name: 'Continue' }));
    await user.click(screen.getByRole('button', { name: 'Continue' }));

    await user.type(screen.getByLabelText('Setup token'), 'secret-token');
    await user.click(screen.getByRole('button', { name: 'Complete setup' }));

    // Setup, the 2 s success pause, the sign-in and the status refresh: slow on a loaded CI runner.
    const root = await screen.findByTestId('root-needs-setup', {}, { timeout: 10_000 });
    expect(root).toHaveTextContent('false');
  });
});
