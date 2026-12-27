/**
 * The Lounge's forgot-password screen (shell/lounge/auth/ForgotPasswordScreen.tsx): the form, the
 * one "Check your email" state the server's answer about an address always leads to, the throttle,
 * a failed request, and a server with password reset off.
 */
import { describe, it, expect, vi } from 'vitest';
import { screen } from '@testing-library/react';
import type { UserEvent } from '@testing-library/user-event';
import { Route, Routes, useLocation } from 'react-router-dom';
import { http, HttpResponse, type HttpHandler } from 'msw';
import type { PublicSettingsResponseDto } from '../../../../api-client/types.gen';
import { MAX_MESSAGE_LENGTH } from '@semaphore-chat/shared';
import { server } from '../../../msw/server';
import { renderWithProviders } from '../../../test-utils';
import { KitProvider } from '../../../../kit';
import { ForgotPasswordScreen } from '../../../../shell/lounge/auth/ForgotPasswordScreen';

const BASE_URL = 'http://localhost:3000';

vi.mock('../../../../api-client/client.gen', async (importOriginal) => {
  const { createClient, createConfig } = await import('../../../../api-client/client');
  return {
    ...(await importOriginal<Record<string, unknown>>()),
    client: createClient(createConfig({ baseUrl: 'http://localhost:3000' })),
  };
});

const DEFAULT_SETTINGS: PublicSettingsResponseDto = {
  name: 'Semaphore Chat',
  registrationMode: 'OPEN',
  maxFileSizeBytes: 524288000,
  attachmentTypeCaps: {
    imageBytes: 25 * 1024 * 1024,
    videoBytes: 500 * 1024 * 1024,
    audioBytes: 50 * 1024 * 1024,
    documentBytes: 100 * 1024 * 1024,
  },
  maxMessageLength: MAX_MESSAGE_LENGTH,
  gifSearchEnabled: false,
  passwordResetEnabled: true,
  desktopBrowserLogin: true,
  appBrowserLogin: true,
  deviceLinkNotes: true,
  apiLevel: 1,
  passwordSignIn: true,
  deviceLinkSignIn: true,
  encryptedDms: false,
  oidc: null,
};

function Here() {
  const location = useLocation();
  return <div data-testid="here">{location.pathname}</div>;
}

interface RenderOptions {
  settings?: Partial<PublicSettingsResponseDto>;
  forgot?: HttpHandler;
}

function renderForgot({ settings, forgot }: RenderOptions = {}) {
  server.use(
    http.get(`${BASE_URL}/api/instance/settings/public`, () =>
      HttpResponse.json({ ...DEFAULT_SETTINGS, ...settings }),
    ),
  );
  if (forgot) server.use(forgot);
  return renderWithProviders(
    <KitProvider base="#8E75FF" mode="dark" intensity="minimal">
      <Routes>
        <Route path="/forgot-password" element={<ForgotPasswordScreen />} />
        <Route path="/login" element={<Here />} />
      </Routes>
    </KitProvider>,
    { routerProps: { initialEntries: ['/forgot-password'] } },
  );
}

async function submit(user: UserEvent, email = 'someone@example.com') {
  await user.type(await screen.findByLabelText('Email'), email);
  await user.click(screen.getByRole('button', { name: 'Send reset link' }));
}

describe('the form', () => {
  it('asks for the email, posts, and offers a way back to sign in', async () => {
    renderForgot();
    expect(await screen.findByRole('heading', { name: 'Forgot your password?' })).toBeInTheDocument();
    expect(screen.getByLabelText('Email')).toHaveAttribute('autocomplete', 'email');
    expect(screen.getByRole('button', { name: 'Back to sign in' })).toBeInTheDocument();
    const form = screen.getByRole('button', { name: 'Send reset link' }).closest('form');
    expect(form).toHaveAttribute('method', 'post');
  });

  it('goes back to sign in', async () => {
    const { user } = renderForgot();
    await user.click(await screen.findByRole('button', { name: 'Back to sign in' }));
    expect(screen.getByTestId('here')).toHaveTextContent('/login');
  });
});

describe('the answer', () => {
  it.each(['someone@example.com', 'nobody@example.com'])(
    'always says "Check your email" for %s',
    async (email) => {
      let body: unknown;
      const { user } = renderForgot({
        forgot: http.post(`${BASE_URL}/api/auth/forgot-password`, async ({ request }) => {
          body = await request.json();
          return HttpResponse.json({ message: 'If an account exists, a link was sent.' });
        }),
      });
      await submit(user, email);

      expect(await screen.findByRole('heading', { name: 'Check your email' })).toBeInTheDocument();
      expect(
        screen.getByText("If an account with that email exists, we've sent a reset link."),
      ).toBeInTheDocument();
      expect(screen.queryByLabelText('Email')).toBeNull();
      expect(body).toEqual({ email });
    },
  );

  it('says too many requests, and keeps the form', async () => {
    const { user } = renderForgot({
      forgot: http.post(`${BASE_URL}/api/auth/forgot-password`, () =>
        HttpResponse.json({ statusCode: 429, message: 'slow down' }, { status: 429 }),
      ),
    });
    await submit(user);

    expect(await screen.findByRole('alert')).toHaveTextContent('Too many requests. Try again later.');
    expect(screen.getByLabelText('Email')).toBeInTheDocument();
    expect(screen.queryByRole('heading', { name: 'Check your email' })).toBeNull();
  });

  it('says the request failed when the server cannot be reached', async () => {
    const { user } = renderForgot({
      forgot: http.post(`${BASE_URL}/api/auth/forgot-password`, () => HttpResponse.error()),
    });
    await submit(user);

    expect(await screen.findByRole('alert')).toHaveTextContent('Something went wrong. Try again.');
    expect(screen.getByLabelText('Email')).toBeInTheDocument();
  });
});

describe('a server without password reset', () => {
  it('says an admin has to set it up, and shows no form', async () => {
    renderForgot({ settings: { passwordResetEnabled: false } });
    expect(
      await screen.findByText("Password reset isn't set up on this server. Ask an admin."),
    ).toBeInTheDocument();
    expect(screen.queryByLabelText('Email')).toBeNull();
    expect(screen.getByRole('button', { name: 'Back to sign in' })).toBeInTheDocument();
  });
});
